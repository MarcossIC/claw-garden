//! Maintenance job — periodic inactivity-based tier demotion.
//!
//! Wires [`crate::memory::store::tier::demote_inactive`] (pure, previously unused)
//! into a bulk `UPDATE` against `memory` ONLY, on a timer (`maintenance`
//! module).

use std::sync::Arc;
use std::time::Duration;

use crate::memory::store::error::{ClosedAs, failed_call};
use crate::memory::upkeep::compaction::{move_chunk, plan, Compacted, VectorTable};
use crate::memory::embedding::chunker::embedding_text;
use crate::memory::domain::clock::TimestampMs;
use crate::memory::store::db::{EmbeddingIdentity, MemoryStore};
use crate::memory::revision::dispute::settle_disputed;
use crate::memory::embedding::embedder::{EmbedRole, Embedder};
use crate::memory::revision::revival::revive_hidden;
use crate::memory::domain::vector::to_unit;
use crate::memory::store::error::MemoryError;
use crate::metrics::EventKind;
use serde::Serialize;

/// Startup delay before the first maintenance pass: long enough to let the
/// initial-ingest burst (embedder model download + `memory_worker` draining
/// the first session) drain off the single-writer `tokio_rusqlite` connection
/// without contending for disk/writer, and short enough (<< a typical
/// multi-hour session) that the first pass reliably fires.
pub const STARTUP_DELAY: Duration = Duration::from_secs(5 * 60);

/// Steady-state period between maintenance passes.
pub const MAINTENANCE_PERIOD: Duration = Duration::from_secs(24 * 60 * 60);

/// SQL for the bulk demotion pass.
///
/// `?1` is `now_ms`, computed in Rust (see [`run_maintenance_once`]) and
/// bound here — NEVER via `strftime`. All producers (`access.rs::flush`,
/// `worker.rs`) store `last_accessed_at` in
/// MILLISECONDS since UNIX epoch, and this pass divides that stamp by the
/// same millisecond day constant the retrieval queries use, so this pass
/// and retrieval agree on the unit.
///
/// The `WHERE tier < 3 AND demote_tier(...) <> tier` guard means only rows
/// that actually change tier get their `last_modified_at` bumped — avoids
/// stamping every tier<3 row (and the WAL churn that would cause) on every
/// pass.
const DEMOTE_SQL: &str = "UPDATE memory \
     SET tier = demote_tier(tier, (?1 - last_accessed_at) / 86400000.0, importance), \
         last_modified_at = ?1 \
     WHERE tier < 3 \
       AND demote_tier(tier, (?1 - last_accessed_at) / 86400000.0, importance) <> tier";

/// Runs one bulk inactivity-demotion pass against `memory`.
///
/// `now_ms` is computed HERE, once, in Rust (mirrors `access.rs::flush:121`)
/// and handed to [`run_maintenance_once_at`] — a single consistent "now"
/// per pass.
pub(crate) async fn run_maintenance_once(store: &MemoryStore) {
    let now_ms = TimestampMs::now();

    run_maintenance_once_at(store, now_ms).await;
}

/// Clock-injected core of [`run_maintenance_once`]: `now_ms` is bound as
/// `?1` for both the `days_since_last_access` calculation and the
/// `last_modified_at` stamp. Injectable so boundary tests can seed rows and
/// run the pass against the SAME instant — the just-under-boundary cases
/// (90d/180d minus 1ms) are only deterministic when seed and pass share
/// one "now"; with two wall-clock reads any >1ms scheduling gap crosses
/// the boundary and demotes spuriously.
///
/// Never panics: a recoverable DB error is logged via `log::warn!` and the
/// call returns — the caller (the maintenance loop) keeps ticking.
pub(crate) async fn run_maintenance_once_at(store: &MemoryStore, now_ms: TimestampMs) {
    let started = std::time::Instant::now();
    // A failure is logged and the pass goes on: the steps below do not need
    // the demotion to have run.
    if let Err(e) = store.conn.call(move |c| c.execute(DEMOTE_SQL, rusqlite::params![now_ms])).await {
        log::warn!("maintenance: bulk tier demotion failed: {e}");
    }

    // Placed after the demotion pass (which can't orphan a vector — it never
    // touches deleted_at) and before the corpus-size log below, so that log
    // line reports the post-sweep state. Soft-deleting a row prunes its
    // vector inline (`delete_memory_core`), but rows deleted before that
    // code existed are still sitting on an orphaned vector row nothing will
    // ever reference again — this sweep is the backfill for those.
    let swept = sweep_orphaned_vectors(store).await;
    if swept > 0 {
        log::info!("maintenance: dropped {swept} vector rows left behind by soft-deleted rows");
    }

    let released = release_orphaned_disputes(store, now_ms).await;
    if released > 0 {
        log::info!("maintenance: released {released} disputes whose other side was deleted");
    }

    let revived = revive_hidden_revisions(store, now_ms).await;
    if revived > 0 {
        log::info!("maintenance: brought back {revived} rows a delete of the current version of their topic left hidden");
    }

    let dropped = drop_orphaned_pairs(store).await;
    if dropped > 0 {
        log::info!("maintenance: dropped {dropped} conflict pairs that name a row no longer stored");
    }

    let classified = classify_languages(store).await;
    if classified > 0 {
        log::info!("maintenance: recorded the language of {classified} rows saved before it was recorded");
    }

    let (moved, longest_ms) = compact_vectors(store).await;
    if moved.rows > 0 {
        log::info!(
            "maintenance: moved {} vector rows out of {} chunks with empty slots, the longest chunk in {longest_ms} ms",
            moved.rows,
            moved.chunks
        );
    }
    merge_docs_text_index(store).await;
    let (returned, longest_batch_ms) = give_pages_back(store).await;
    if returned > 0 {
        log::info!("maintenance: gave {returned} free pages of memory.db back to the disk, the longest batch in {longest_batch_ms} ms");
    }

    let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    store.metrics().event(
        EventKind::Maintenance,
        &[
            ("ms", ms.into()),
            ("swept", swept.into()),
            ("released", released.into()),
            ("revived", revived.into()),
            ("dropped_pairs", dropped.into()),
            ("classified", classified.into()),
            ("moved_chunks", moved.chunks.into()),
            ("moved_rows", moved.rows.into()),
            ("returned_pages", returned.into()),
        ],
    );

    // Placed after the demotion pass so the counts describe the post-pass
    // state. A query failure here logs and returns like the demotion above —
    // losing one day's corpus-size log line is not worth stopping the loop.
    match count_rows(store).await {
        Ok(counts) => {
            log::info!("corpus live/total memory={}/{}", counts.live, counts.total);
        }
        Err(e) => log::warn!("maintenance: row count query failed: {e}"),
    }
}

/// Compacts the `vec0` tables one chunk per call, so a save or a search
/// waiting for the single connection waits for one chunk at most, and
/// returns what moved and how long the longest chunk took, in milliseconds.
/// A failure is logged and ends the table it happened in: the chunks already
/// moved stay moved, and the next pass plans again.
async fn compact_vectors(store: &MemoryStore) -> (Compacted, u64) {
    let mut done = Compacted::default();
    let mut longest_ms = 0u64;
    for table in VectorTable::ALL {
        let chunks = match store.conn.call(move |c| plan(c, table)).await {
            Ok(chunks) => chunks,
            Err(e) => {
                log::warn!("maintenance: reading the chunks of {table:?} failed: {e}");
                continue;
            }
        };
        for chunk in chunks {
            let started = std::time::Instant::now();
            match store.conn.call(move |c| move_chunk(c, table, chunk)).await {
                Ok(rows) => done.add(rows),
                Err(e) => {
                    log::warn!("maintenance: moving chunk {chunk} of {table:?} failed: {e}");
                    break;
                }
            }
            longest_ms = longest_ms.max(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        }
    }
    (done, longest_ms)
}

/// Merges the segments of the docs text index into one. Every reindex of a
/// file deletes and inserts its passages, and the index keeps what they
/// replaced until a merge.
async fn merge_docs_text_index(store: &MemoryStore) {
    let merged = store.conn.call(|c| c.execute("INSERT INTO project_doc_fts(project_doc_fts) VALUES ('optimize')", [])).await;
    if let Err(e) = merged {
        log::warn!("maintenance: merging the docs text index failed: {e}");
    }
}

/// Pages [`give_pages_back`] returns to the disk per call, 8 MiB at 4 KiB a
/// page, so a save or a search waits for one batch at most.
const PAGES_PER_CALL: i64 = 2048;

/// Gives the free pages of an `auto_vacuum = INCREMENTAL` store back to the
/// disk, a batch per call, then folds the WAL into the file, and returns by
/// how many pages the file shrank (a page of SQLite's own pointer map can go
/// with them) and how long the longest batch took, in milliseconds. In WAL
/// mode the file only shrinks at a checkpoint. A store in another mode is
/// left to its next open, which converts it. A failure is logged and ends
/// the pass: the pages stay free inside the file, where writes reuse them.
async fn give_pages_back(store: &MemoryStore) -> (u64, u64) {
    let size_before = store.conn.call(|c| Ok::<_, rusqlite::Error>(file_size(c))).await.ok().flatten();
    let mut gave_back = false;
    let mut longest_ms = 0u64;
    loop {
        let started = std::time::Instant::now();
        let batch = store
            .conn
            .call(|c| -> rusqlite::Result<i64> {
                let mode: i64 = c.query_row("PRAGMA auto_vacuum", [], |r| r.get(0))?;
                let free: i64 = c.query_row("PRAGMA freelist_count", [], |r| r.get(0))?;
                if mode != 2 || free == 0 {
                    return Ok(0);
                }
                let pages = |c: &rusqlite::Connection| c.query_row("PRAGMA page_count", [], |r| r.get::<_, i64>(0));
                let before = pages(c)?;
                // Every step gives one page back and yields a row, so the
                // statement runs until it has no more rows.
                let mut stmt = c.prepare(&format!("PRAGMA incremental_vacuum({PAGES_PER_CALL})"))?;
                let mut rows = stmt.query([])?;
                while rows.next()?.is_some() {}
                Ok(before - pages(c)?)
            })
            .await;
        match batch {
            Ok(n) if n > 0 => {
                gave_back = true;
                longest_ms = longest_ms.max(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
            }
            Ok(_) => break,
            Err(e) => {
                log::warn!("maintenance: giving the free pages back to the disk failed: {e}");
                break;
            }
        }
    }
    if !gave_back {
        return (0, longest_ms);
    }
    let after = store
        .conn
        .call(|c| -> rusqlite::Result<(Option<u64>, i64)> {
            let busy: i64 = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
            if busy != 0 {
                log::warn!("maintenance: a reader kept the WAL from being folded into memory.db; a later checkpoint shrinks the file");
            }
            Ok((file_size(c), c.query_row("PRAGMA page_size", [], |r| r.get(0))?))
        })
        .await;
    let returned = match (size_before, after) {
        (Some(before), Ok((Some(after), page_size))) => before.saturating_sub(after) / u64::try_from(page_size).unwrap_or(1).max(1),
        (_, Err(e)) => {
            log::warn!("maintenance: folding the WAL into memory.db after giving its free pages back failed: {e}");
            0
        }
        _ => 0,
    };
    (returned, longest_ms)
}

/// The size of the file behind `c`, in bytes, or `None` for a store in
/// memory or a file that cannot be read.
fn file_size(c: &rusqlite::Connection) -> Option<u64> {
    let path = c.path().filter(|p| !p.is_empty())?;
    std::fs::metadata(path).ok().map(|m| m.len())
}

/// Rows [`classify_languages`] reads and writes per transaction, so a save
/// waiting for the single connection waits for one short batch at most.
const LANG_BATCH: i64 = 500;

/// Records the language of every `memory` row that has none, deleted and
/// superseded rows included since they can come back, and returns how many.
/// Only `lang` changes: no trigger reads it, so the text index, the content,
/// its hash and the modification stamps stay as they were. The text is read
/// in batches and classified off the connection's thread. A failure is
/// logged and ends the pass; the next one picks up what is left.
async fn classify_languages(store: &MemoryStore) -> usize {
    let mut classified = 0usize;
    loop {
        let batch = store
            .conn
            .call(|c| {
                let mut stmt = c.prepare_cached("SELECT id, content FROM memory WHERE lang IS NULL ORDER BY id LIMIT ?1")?;
                let rows = stmt.query_map([LANG_BATCH], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await;
        let batch = match batch {
            Ok(batch) if batch.is_empty() => return classified,
            Ok(batch) => batch,
            Err(e) => {
                log::warn!("maintenance: reading rows without a language failed: {e}");
                return classified;
            }
        };
        let langs: Vec<(i64, &'static str)> = batch
            .iter()
            .map(|(id, content)| (*id, crate::memory::retrieval::language::column_value(crate::memory::retrieval::language::detect(content))))
            .collect();
        let written = store
            .conn
            .call(move |c| {
                let tx = c.transaction()?;
                let mut written = 0usize;
                {
                    let mut stmt = tx.prepare_cached("UPDATE memory SET lang = ?2 WHERE id = ?1 AND lang IS NULL")?;
                    for (id, lang) in &langs {
                        written += stmt.execute(rusqlite::params![id, lang])?;
                    }
                }
                tx.commit()?;
                Ok::<_, rusqlite::Error>(written)
            })
            .await;
        match written {
            Ok(n) => classified += n,
            Err(e) => {
                log::warn!("maintenance: recording the language of {} rows failed: {e}", batch.len());
                return classified;
            }
        }
    }
}

/// Deletes the vector row of every soft-deleted row of `memory`, and reports
/// how many it found. Two steps — select the orphans, then one
/// `DELETE FROM memory_vectors WHERE rowid = ?1` per id — rather
/// than `DELETE ... WHERE rowid IN (subquery)`: a bare `rowid = ?` is the
/// point-lookup plan the vector virtual table supports directly, while the
/// `IN (subquery)` form drops to a full scan plus a per-row update on the
/// whole vector table.
///
/// The selection joins the parent to its vector rather than listing every
/// soft-deleted id, and that join is what makes a repeated pass free. Only
/// `clawg purge` removes a parent row, so "soft-deleted" is a set that keeps
/// growing: selecting on it alone would hand the loop below a longer
/// list every single day and spend a point delete on each one to discover the
/// vector had already been dropped years ago. Joining to the vector table
/// means the list IS the orphans — once they are gone the select returns
/// nothing and the loop runs zero statements, which is the property
/// `maintenance_sweep_idempotent` pins down.
///
/// What the join costs is a walk of the vector table's rowid list, with one
/// primary-key lookup per row (`SCAN v VIRTUAL TABLE INDEX 0:1` + `SEARCH p
/// USING INTEGER PRIMARY KEY`, read off `EXPLAIN QUERY PLAN` against this
/// schema). That walk touches no embedding blob and computes no distance, and
/// it is bounded by how many vectors are live — a number that shrinks as rows
/// are deleted instead of growing with every tombstone the parent table keeps.
///
/// A query failure is logged and reported as 0 — the sweep failing must not
/// abort the demotion pass already committed above.
async fn sweep_orphaned_vectors(store: &MemoryStore) -> usize {
    let result = store
        .conn
        .call(|c| -> rusqlite::Result<usize> {
            let ids: Vec<i64> = {
                let mut stmt = c.prepare(
                    "SELECT p.id FROM memory p JOIN memory_vectors v ON v.rowid = p.id WHERE p.deleted_at IS NOT NULL",
                )?;
                let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
                rows.collect::<rusqlite::Result<Vec<i64>>>()?
            };
            let n = ids.len();
            for id in ids {
                c.execute("DELETE FROM memory_vectors WHERE rowid = ?1", rusqlite::params![id])?;
            }
            Ok(n)
        })
        .await;
    match result {
        Ok(n) => n,
        Err(e) => {
            log::warn!("maintenance: orphaned-vector sweep failed: {e}");
            0
        }
    }
}

/// Returns every `disputed` row with no live row left to dispute to
/// `active`, and reports how many it changed. A failure is logged and
/// reported as 0, like the vector sweep above.
async fn release_orphaned_disputes(store: &MemoryStore, now_ms: TimestampMs) -> usize {
    match store.conn.call(move |c| settle_disputed(c, now_ms)).await {
        Ok(n) => n,
        Err(e) => {
            log::warn!("maintenance: orphaned-dispute release failed: {e}");
            0
        }
    }
}

/// Brings back the versions a delete that predates revivals left superseded
/// by the deleted current version of their topic (`revival.rs`). A failure is
/// logged and reported as 0, like the passes above.
async fn revive_hidden_revisions(store: &MemoryStore, now_ms: TimestampMs) -> usize {
    match store.conn.call(move |c| revive_hidden(c, now_ms)).await {
        Ok(n) => n,
        Err(e) => {
            log::warn!("maintenance: reviving hidden revisions failed: {e}");
            0
        }
    }
}

/// Deletes the conflict pairs that name a row the store no longer holds,
/// which only a purge by a version that predates the pairs leaves behind. A
/// failure is logged and reported as 0, like the passes above.
async fn drop_orphaned_pairs(store: &MemoryStore) -> usize {
    let sql = "DELETE FROM memory_conflict \
               WHERE NOT EXISTS (SELECT 1 FROM memory WHERE id = new_id) \
                  OR NOT EXISTS (SELECT 1 FROM memory WHERE id = old_id)";
    match store.conn.call(move |c| c.execute(sql, [])).await {
        Ok(n) => n,
        Err(e) => {
            log::warn!("maintenance: orphaned-pair drop failed: {e}");
            0
        }
    }
}

/// Total vs. live (`deleted_at IS NULL`) row count of `memory`, queried once
/// per maintenance pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowCounts {
    pub(crate) total: i64,
    pub(crate) live: i64,
}

/// Two narrow `SELECT COUNT(*)` statements rather than one
/// `SUM(deleted_at IS NULL)`: the bare count rides `idx_memory_last_accessed`
/// (`V1__init.sql`, the only non-partial index on `memory`) as a
/// covering-index scan, and the live count rides the partial
/// `idx_memory_agent_active` (`WHERE deleted_at IS NULL`) exactly. Folding
/// both into one `SUM` expression forces a full table scan instead, because
/// `deleted_at` sits in neither index's payload — verified with `EXPLAIN
/// QUERY PLAN` against this schema: the two-statement form scans via
/// `COVERING INDEX idx_memory_last_accessed` and `INDEX
/// idx_memory_agent_active` respectively, while the folded `SUM` form falls
/// back to a bare `SCAN memory`.
///
/// Reporting only the live count would hide how much of the table is
/// soft-deleted. Those rows stay until `clawg purge` removes one, so the gap
/// between `total` and `live` is accumulated tombstone weight. Their vectors no longer sit in that gap: a delete drops
/// the vector row inline and [`sweep_orphaned_vectors`] backfills the ones
/// deleted before that existed, so the gap no longer inflates the vec0 scan.
/// What it still measures is parent-table growth, which is what decides when
/// a real purge becomes necessary.
pub(crate) async fn count_rows(store: &MemoryStore) -> Result<RowCounts, MemoryError> {
    store
        .conn
        .call(|c| -> rusqlite::Result<RowCounts> {
            let count = |sql: &str| -> rusqlite::Result<i64> { c.query_row(sql, [], |r| r.get(0)) };
            Ok(RowCounts {
                total: count("SELECT COUNT(*) FROM memory")?,
                live: count("SELECT COUNT(*) FROM memory WHERE deleted_at IS NULL")?,
            })
        })
        .await
        .map_err(failed_call(ClosedAs::During("count_rows")))
}

/// Drives [`run_maintenance_once`] on a timer: fires the first pass
/// `startup_delay` after being spawned (NOT at t=0 — `interval_at`'s first
/// tick is at `Instant::now() + startup_delay`), then every `period`
/// thereafter. `startup_delay`/`period` are injectable so tests can drive
/// this deterministically with a paused mock clock (`#[tokio::test(start_paused
/// = true)]` + `tokio::time::advance`), mirroring the `AccessTracker` flush
/// worker's `interval_at` discipline (`access.rs`).
///
/// Runs for the app lifetime — never returns. `Arc<MemoryStore>` derefs to
/// `&MemoryStore` for [`run_maintenance_once`] (no explicit deref needed).
pub async fn run_maintenance_loop(
    store: Arc<MemoryStore>,
    startup_delay: Duration,
    period: Duration,
) {
    let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + startup_delay, period);
    loop {
        interval.tick().await;
        run_maintenance_once(&store).await;
    }
}


// ---------------------------------------------------------------------------
// reembed_all — operator-invoked E5-prefix backfill
// ---------------------------------------------------------------------------

/// Rows per batch for [`reembed_table`]. Unlike [`sweep_orphaned_vectors`],
/// which loads every candidate id unbounded, this cannot: each row carries
/// full TEXT and pays ONNX inference, so an unbounded load would hold the
/// whole corpus's text in memory at once and never surface partial progress.
/// Keyset-paginated (`id > last_id`, never `OFFSET`) — ids are stable and
/// never rewritten, so the cursor needs no re-scan of rows already passed.
const REEMBED_BATCH: i64 = 200;

/// One row read by [`select_reembed_batch`]: its id, the text a `ReInfer`
/// pass would embed, and the raw bytes currently sitting in its vector row
/// (what a `Normalize` pass renormalizes).
struct ReembedRow {
    id: i64,
    text: String,
    #[cfg(test)]
    existing: Vec<u8>,
}

/// Two modes as types: which operation [`reembed_all`] performs against the
/// store's vectors.
///
/// `Normalize` carries no embedder and no identity — structurally, not by
/// convention, it cannot reach the arm in [`reembed_all`] that writes
/// `embedding_contract`. That makes the contract row a receipt readable
/// without opening this file: old prefixes in the row means no
/// re-inference ever ran. It is idempotent AND cheap — [`to_unit`] is
/// proven idempotent (`vector.rs::to_unit_is_idempotent`), so a repeated
/// pass writes byte-identical bytes.
///
/// `ReInfer` pays for real inference on every row. It is idempotent in
/// RESULT — the model is deterministic, so a re-run produces the same
/// bytes — but NOT in cost: a re-run pays for every row's inference again.
/// Because a failed pass leaves `embedding_contract` untouched (see
/// [`reembed_all`]'s failure semantics), re-running IS the recovery path,
/// and it converges: rows already written get the same bytes back, rows
/// that were skipped get done, and the contract flips only once the table
/// comes back clean.
pub enum ReembedMode {
    /// Only the tests run it: no command asks for a renormalization.
    #[cfg(test)]
    Normalize,
    ReInfer(ReInferPlan),
}

/// The embedder driving a [`ReembedMode::ReInfer`] pass, plus the identity
/// that will be written to `embedding_contract` if the pass fully succeeds.
///
/// Both fields are PRIVATE and [`ReInferPlan::new`] is the only
/// constructor: it derives `identity` FROM `embedder` via
/// `EmbeddingIdentity::of`, so there is no way to construct a plan whose
/// `identity` describes a different embedder than the one that will
/// actually produce every vector. A public two-field variant would let a
/// caller pair embedder A with identity B and write a contract for vectors
/// that embedder never made.
pub struct ReInferPlan {
    embedder: Arc<dyn Embedder>,
    identity: EmbeddingIdentity,
}

impl ReInferPlan {
    pub fn new(embedder: Arc<dyn Embedder>) -> Self {
        let identity = EmbeddingIdentity::of(embedder.as_ref());
        Self { embedder, identity }
    }
}

/// Attempted/updated/failed/aborted counts for a pass over `memory`. The unit
/// [`reembed_all`]'s caller reads to learn what actually happened, since
/// [`reembed_all`] itself never returns `Err`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct TableOutcome {
    pub(crate) table: &'static str,
    pub(crate) attempted: usize,
    pub(crate) updated: usize,
    pub(crate) failed: usize,
    pub(crate) aborted: bool,
}

/// Outcome of a full [`reembed_all`] pass.
#[derive(Debug, Clone, Serialize)]
pub struct ReembedReport {
    pub(crate) memory: TableOutcome,
    pub(crate) contract_updated: bool,
}

/// Backfill for the vectors of `memory`. The only automatic caller is the
/// pooling upgrade in [`crate::memory::upkeep::bootstrap::verify_or_reembed`], a
/// mismatch this binary itself introduced and can name exactly; any other
/// mismatch stays the embedding contract's loud, safe stop (an empty cell,
/// an `error` event), because re-inferring the whole store whenever a config
/// changed would be a CPU-heavy migration nobody asked for.
///
/// Never returns `Err` — fail-soft like [`sweep_orphaned_vectors`]. A batch's
/// `UPDATE` transaction failing rolls the whole batch back and aborts the
/// rest of the pass; [`ReembedReport`] is how the caller finds out what
/// actually happened.
///
/// The `embedding_contract` row is written LAST, and only when `mode` is
/// `ReInfer` AND the pass came back with `failed == 0` and
/// `aborted == false`. After a partial `ReInfer` failure the store holds
/// vectors from BOTH the old and the new embedding space, and no value
/// written to the contract can describe that truthfully — so the choice is
/// between two lies. Leaving the OLD prefixes in place produces a
/// `Mismatch` the next time the app boots with the new embedder: the cell
/// stays empty, memory is degraded, chat keeps working — the loud, safe
/// stop doing exactly its job. Writing the NEW prefixes would produce a
/// `Match`, and the store would silently serve half its rows out of a
/// space the active embedder never produced them in, forever, with
/// nothing left to detect it. The old value is the only one that stays
/// honest, so leaving the contract untouched on any failure is not an
/// omission — it is the whole point of writing it last.
pub async fn reembed_all(store: &MemoryStore, mode: ReembedMode) -> ReembedReport {
    let memory = reembed_table(store, &mode).await;

    let contract_updated = match &mode {
        #[cfg(test)]
        ReembedMode::Normalize => false,
        ReembedMode::ReInfer(plan) => {
            if memory.failed > 0 || memory.aborted {
                false
            } else {
                match write_embedding_contract(store, &plan.identity).await {
                    Ok(()) => true,
                    Err(e) => {
                        log::warn!(
                            "reembed_all: every vector migrated cleanly but the contract write \
                             failed: {e} — embedding_contract still holds the OLD identity, so \
                             the next boot will report Mismatch rather than trust a migration \
                             that never got its receipt written"
                        );
                        false
                    }
                }
            }
        }
    };

    ReembedReport { memory, contract_updated }
}

/// Walks `memory` to completion via keyset pagination. Three steps per
/// batch, in this order and no other: (1) SELECT the batch inside
/// `conn.call`, connection released immediately after; (2) OUTSIDE the
/// connection, compute every row's new vector (`embed_with_role` is async
/// and the writer connection's closure is sync, so inference cannot happen
/// inside `conn.call`); (3) one `conn.call` transaction that `UPDATE`s
/// every successfully-computed row and commits — the writer is held only
/// for SQL, and the batch is all-or-nothing.
async fn reembed_table(store: &MemoryStore, mode: &ReembedMode) -> TableOutcome {
    let mut attempted = 0usize;
    let mut updated = 0usize;
    let mut failed = 0usize;
    let mut after_id: i64 = 0;

    loop {
        let batch = match select_reembed_batch(store, after_id, REEMBED_BATCH).await {
            Ok(rows) => rows,
            Err(e) => {
                log::warn!("reembed_all: batch select failed: {e}");
                return TableOutcome { table: "memory", attempted, updated, failed, aborted: true };
            }
        };
        if batch.is_empty() {
            break;
        }
        let batch_len = batch.len();
        after_id = batch.last().map(|r| r.id).unwrap_or(after_id);
        attempted += batch_len;

        // Outside the connection: one un-embeddable row must not deny every
        // other row in the batch its migration, so a per-row failure is
        // logged, counted, and left out of this batch's write — its old
        // vector stays exactly as it was.
        let mut writes = Vec::with_capacity(batch_len);
        for row in &batch {
            match compute_new_embedding(mode, row).await {
                Ok(v) => writes.push((row.id, serialize_f32_vec(&v))),
                Err(e) => {
                    log::warn!("reembed_all: embed failed for id={}: {e} — row keeps its old vector", row.id);
                    failed += 1;
                }
            }
        }

        if !writes.is_empty() {
            let n = writes.len();
            match write_reembed_batch(store, writes).await {
                Ok(()) => updated += n,
                Err(e) => {
                    // A write failure here is about the STORE refusing a
                    // write, not about any one row's content — burning
                    // inference against more batches would not change
                    // that, so the pass stops here.
                    log::warn!("reembed_all: batch UPDATE failed: {e}");
                    return TableOutcome { table: "memory", attempted, updated, failed, aborted: true };
                }
            }
        }

        if batch_len < REEMBED_BATCH as usize {
            break;
        }
    }

    TableOutcome { table: "memory", attempted, updated, failed, aborted: false }
}

/// Computes one row's new vector. `ReInfer` re-runs inference — always
/// [`EmbedRole::Passage`], since every reembedded row is something searched
/// THROUGH, never a query — then [`to_unit`]s the result. `Normalize`
/// deserializes the vector already sitting in the store and [`to_unit`]s
/// THAT — no embedder call, which is also why `Normalize` cannot fail on
/// inference, only on a corrupt stored blob.
async fn compute_new_embedding(mode: &ReembedMode, row: &ReembedRow) -> Result<Vec<f32>, String> {
    match mode {
        #[cfg(test)]
        ReembedMode::Normalize => {
            let existing = deserialize_f32_vec(&row.existing);
            to_unit(&existing).map_err(|e| e.to_string())
        }
        ReembedMode::ReInfer(plan) => {
            let raw = plan
                .embedder
                .embed_with_role(&row.text, EmbedRole::Passage)
                .await
                .map_err(|e| e.to_string())?;
            to_unit(&raw).map_err(|e| e.to_string())
        }
    }
}

/// One batch's SELECT, joined to `memory_vectors` so the currently-stored
/// bytes ride along with the text in a single point-lookup pass (same
/// `rowid = p.id` join shape as [`sweep_orphaned_vectors`]) — `Normalize`
/// needs those bytes and `ReInfer` needs the text, and fetching both
/// unconditionally is cheaper than a second round trip to find out which
/// one the caller actually wanted.
async fn select_reembed_batch(
    store: &MemoryStore,
    after_id: i64,
    limit: i64,
) -> Result<Vec<ReembedRow>, tokio_rusqlite::Error> {
    store
        .conn
        .call(move |c| -> rusqlite::Result<Vec<ReembedRow>> {
            // A piece of a long save was embedded behind the save's head; its
            // link keeps that head so the vector rebuilt here is the one the
            // piece was saved with.
            let mut stmt = c.prepare(
                "SELECT p.id, p.content, v.embedding, \
                        (SELECT mp.context FROM memory_piece mp \
                         WHERE mp.memory_id = p.id AND mp.context <> '' \
                         ORDER BY mp.save_id LIMIT 1) \
                 FROM memory p JOIN memory_vectors v ON v.rowid = p.id \
                 WHERE p.deleted_at IS NULL AND p.id > ?1 ORDER BY p.id LIMIT ?2",
            )?;
            let rows = stmt
                .query_map(rusqlite::params![after_id, limit], |r| {
                    let id: i64 = r.get(0)?;
                    let content: String = r.get(1)?;
                    let context: Option<String> = r.get(3)?;
                    let text = embedding_text(context.as_deref().unwrap_or(""), &content).into_owned();
                    Ok(ReembedRow {
                        id,
                        text,
                        #[cfg(test)]
                        existing: r.get(2)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await
}

/// One batch's write: a single transaction, one `UPDATE ... WHERE rowid = ?`
/// per row, then commit. vec0 in-place `UPDATE` is correct for this
/// schema — verified in vendored `sqlite-vec.c` (`vec0Update` →
/// `vec0Update_Update` → `vec0Update_UpdateVectorColumn`); `V2__vectors.sql`
/// declares only `embedding float[384]` with no partition/auxiliary/metadata
/// columns, so the "not supported yet" rejection those functions guard
/// against is unreachable against this schema. No DELETE+INSERT dance, and
/// no `rowid IN (subquery)` either — a bare `rowid = ?` is the point-lookup
/// plan the vector virtual table supports directly.
async fn write_reembed_batch(store: &MemoryStore, updates: Vec<(i64, Vec<u8>)>) -> Result<(), tokio_rusqlite::Error> {
    store
        .conn
        .call(move |c| -> rusqlite::Result<()> {
            let tx = c.transaction()?;
            for (id, bytes) in &updates {
                tx.execute("UPDATE memory_vectors SET embedding = ?1 WHERE rowid = ?2", rusqlite::params![bytes, id])?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
}

/// Unconditionally writes `identity` to the single-row `embedding_contract`
/// table — an UPSERT, unlike [`MemoryStore::ensure_embedding_contract`]'s
/// write-if-absent/verify-if-present semantics. By the time `reembed_all`
/// reaches this call a row already exists (the app booted with SOME
/// embedder), and the whole point is to REPLACE it with the identity that
/// just finished producing every vector in the store.
async fn write_embedding_contract(
    store: &MemoryStore,
    identity: &EmbeddingIdentity,
) -> Result<(), tokio_rusqlite::Error> {
    let identity = identity.clone();
    store
        .conn
        .call(move |c| -> rusqlite::Result<()> {
            let created_at = crate::memory::domain::clock::TimestampMs::now();
            c.execute(
                "INSERT INTO embedding_contract \
                 (id, model_id, dim, metric, normalized, query_prefix, passage_prefix, created_at) \
                 VALUES (1, ?1, ?2, 'l2_unit', 1, ?3, ?4, ?5) \
                 ON CONFLICT(id) DO UPDATE SET \
                   model_id = excluded.model_id, \
                   dim = excluded.dim, \
                   query_prefix = excluded.query_prefix, \
                   passage_prefix = excluded.passage_prefix, \
                   created_at = excluded.created_at",
                rusqlite::params![
                    identity.model_id,
                    identity.dim as i64,
                    identity.query_prefix,
                    identity.passage_prefix,
                    created_at,
                ],
            )?;
            Ok(())
        })
        .await
}

/// Little-endian `f32` -> bytes, matching every vector column's encoding in
/// this schema (`store_insert.rs`'s producer, `db.rs`'s test-side reader).
fn serialize_f32_vec(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 4);
    for &f in v {
        out.extend_from_slice(&f.to_le_bytes());
    }
    out
}

/// Inverse of [`serialize_f32_vec`].
#[cfg(test)]
fn deserialize_f32_vec(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect()
}

#[cfg(test)]
mod tests {
    use crate::memory::domain::clock::TimestampMs;
    use crate::memory::store::db::MemoryStore;
    use crate::memory::embedding::embedder::{EmbedRole, Embedder};

    // ── Test helpers ──────────────────────────────────────────────────────

    #[tokio::test]
    async fn a_maintenance_pass_is_an_event_with_what_it_did() {
        let store = MemoryStore::new_for_test().await.unwrap();
        super::run_maintenance_once(&store).await;
        let events = store.metrics().take_events();
        assert_eq!(events.iter().map(|e| e.kind).collect::<Vec<_>>(), [crate::metrics::EventKind::Maintenance]);
        let keys: Vec<&str> = events[0].detail.keys().copied().collect();
        assert_eq!(keys, ["classified", "dropped_pairs", "moved_chunks", "moved_rows", "ms", "released", "returned_pages", "revived", "swept"]);
    }

    async fn count(store: &MemoryStore, sql: &'static str) -> i64 {
        store.conn.call(move |c| c.query_row(sql, [], |r| r.get(0))).await.unwrap()
    }

    #[tokio::test]
    async fn a_pass_compacts_the_vector_tables() {
        let store = MemoryStore::new_for_test().await.unwrap();
        store
            .conn
            .call(|c| -> rusqlite::Result<()> {
                for id in 1..=3000i64 {
                    let v: Vec<u8> = (0..384i64).flat_map(|i| ((id * 384 + i) as f32).to_le_bytes()).collect();
                    c.execute("INSERT INTO memory_vectors (rowid, embedding) VALUES (?1, ?2)", rusqlite::params![id, v])?;
                    c.execute(
                        "INSERT INTO project_doc_vectors (rowid, project_id, embedding) VALUES (?1, 'p', ?2)",
                        rusqlite::params![id, v],
                    )?;
                }
                for id in (2..=3000i64).step_by(2) {
                    c.execute("DELETE FROM memory_vectors WHERE rowid = ?1", [id])?;
                    c.execute("DELETE FROM project_doc_vectors WHERE rowid = ?1", [id])?;
                }
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(count(&store, "SELECT count(*) FROM memory_vectors_chunks").await, 3);
        let size = count(&store, "SELECT size FROM project_doc_vectors_chunks ORDER BY chunk_id LIMIT 1").await;
        let chunks_for = |rows: u64| rows.div_ceil(size as u64) as i64;
        let docs_chunks = chunks_for(3000);
        assert_eq!(count(&store, "SELECT count(*) FROM project_doc_vectors_chunks").await, docs_chunks);
        super::run_maintenance_once(&store).await;
        assert_eq!(count(&store, "SELECT count(*) FROM memory_vectors_chunks").await, 2, "1.500 live rows need two chunks");
        let needed = chunks_for(1500);
        assert_eq!(count(&store, "SELECT count(*) FROM project_doc_vectors_chunks").await, needed);
        assert_eq!(count(&store, "SELECT count(*) FROM memory_vectors").await, 1500);
        let events = store.metrics().take_events();
        let detail = &events[0].detail;
        use crate::metrics::DetailValue::Number;
        // Every chunk but the newest keeps half its rows, and moves them.
        let (chunks, rows) = (2 + docs_chunks - 1, 1024 + (docs_chunks - 1) * size / 2);
        let moved = (&Number(chunks as f64), &Number(rows as f64));
        assert_eq!((&detail["moved_chunks"], &detail["moved_rows"]), moved, "{detail:?}");
    }

    #[tokio::test]
    async fn a_pass_gives_the_free_pages_back_to_the_disk() {
        let dir = crate::test_dir::test_dir();
        let store = MemoryStore::open(dir.path(), crate::memory::store::store_lock::StoreHolder::Eval).await.unwrap();
        store
            .conn
            .call(|c| -> rusqlite::Result<()> {
                let tx = c.transaction()?;
                for id in 1..=4096i64 {
                    let v: Vec<u8> = (0..384i64).flat_map(|i| ((id * 384 + i) as f32).to_le_bytes()).collect();
                    tx.execute("INSERT INTO memory_vectors (rowid, embedding) VALUES (?1, ?2)", rusqlite::params![id, v])?;
                }
                tx.execute("DELETE FROM memory_vectors WHERE rowid <= 3072 AND rowid % 4 <> 0", [])?;
                tx.commit()
            })
            .await
            .unwrap();
        let page_size = count(&store, "SELECT page_size FROM pragma_page_size()").await;
        // Before the pass the file holds every page the WAL had: a closing
        // checkpoint can then not pass for a shrink the pass left undone.
        assert_eq!(count(&store, "PRAGMA wal_checkpoint(TRUNCATE)").await, 0);
        let file_pages = || {
            let len = std::fs::metadata(dir.path().join("memory.db")).unwrap().len();
            i64::try_from(len).unwrap() / page_size
        };
        let before = file_pages();

        super::run_maintenance_once(&store).await;

        let after = file_pages();
        let free = count(&store, "SELECT freelist_count FROM pragma_freelist_count()").await;
        let events = store.metrics().take_events();
        store.conn.clone().close().await.unwrap();
        assert_eq!(free, 0, "no free page left in the file");
        assert!(after + 700 < before, "two chunks of 1,5 MiB (384 pages each) went back: {before} pages before, {after} after");
        let crate::metrics::DetailValue::Number(returned) = events[0].detail["returned_pages"] else { panic!("{events:?}") };
        assert_eq!(returned as i64, before - after);
    }

    #[tokio::test]
    async fn a_pass_merges_the_docs_text_index() {
        let store = MemoryStore::new_for_test().await.unwrap();
        for n in 0..24i64 {
            store
                .conn
                .call(move |c| {
                    c.execute(
                        "INSERT INTO project_doc_fts (rowid, text, project_id) VALUES (?1, ?2, 'p')",
                        rusqlite::params![n + 1, format!("passage {n} about compaction and chunk {}", n % 5)],
                    )
                })
                .await
                .unwrap();
        }
        async fn hits(store: &MemoryStore) -> Vec<i64> {
            store
                .conn
                .call(|c| {
                    c.prepare("SELECT rowid FROM project_doc_fts WHERE project_doc_fts MATCH 'chunk' ORDER BY rowid")?
                        .query_map([], |r| r.get::<_, i64>(0))?
                        .collect::<rusqlite::Result<Vec<i64>>>()
                })
                .await
                .unwrap()
        }
        // Every segment with a leaf has a row in `%_idx`.
        let segments = "SELECT count(DISTINCT segid) FROM project_doc_fts_idx";
        let before = (count(&store, segments).await, hits(&store).await);
        super::run_maintenance_once(&store).await;
        let after = (count(&store, segments).await, hits(&store).await);
        assert!(before.0 > 1, "{} segments before", before.0);
        assert_eq!(after.0, 1);
        assert_eq!(after.1, before.1);
    }

    /// Current wall-clock time in milliseconds since UNIX epoch — same
    /// formula used in production (`run_maintenance_once`, `access.rs::flush`).
    fn now_ms() -> TimestampMs {
        TimestampMs::now()
    }

    /// Seeds one row of `memory` with the given `tier`/`importance`, and
    /// `last_accessed_at = now + offset_ms` (so a NEGATIVE `offset_ms`
    /// places the row that many milliseconds in the PAST — matching the
    /// boundary offsets, e.g. `-7_776_000_001` for "just over
    /// 90 days ago"). `now` is passed in (not read here) so a test can run
    /// `run_maintenance_once_at` against the SAME instant it seeded with —
    /// the 1ms-under-boundary offsets are racy otherwise.
    /// `last_modified_at`/`created_at` are seeded at `0` so tests can
    /// assert "untouched" by checking they stay `0`.
    async fn seed_row(store: &MemoryStore, tier: i64, importance: f64, now: TimestampMs, offset_ms: i64) -> i64 {
        // Adding a millisecond offset to an instant leaves the type, because the
        // instant deliberately exposes no arithmetic — every value enters it through a
        // named constructor so the unit is written at each construction site.
        let last_accessed_at = now.as_millis_i64() + offset_ms;
        store
            .conn
            .call(move |c| -> rusqlite::Result<i64> {
                c.execute(
                    "INSERT INTO memory \
                     (scope, agent_id, content, memory_type, tier, importance, \
                      created_at, last_modified_at, last_accessed_at, \
                      created_by_type, created_by_ref) \
                     VALUES ('agent', 'test-agent', 'seed content', 'chat_message', \
                             ?1, ?2, 0, 0, ?3, 'agent', '')",
                    rusqlite::params![tier, importance, last_accessed_at],
                )?;
                Ok(c.last_insert_rowid())
            })
            .await
            .expect("seed_row failed")
    }

    /// Seeds one row already soft-deleted (`deleted_at = 1`), plus its
    /// vector row, via a raw transaction that bypasses `delete_memory_core`
    /// entirely — the vector is never pruned, exactly like a row that was
    /// soft-deleted before vector pruning existed. Returns the row's id; the
    /// vector's rowid is the same value.
    async fn seed_orphaned_deleted_row(store: &MemoryStore) -> i64 {
        let embedding = vec![0u8; 384 * 4];
        store
            .conn
            .call(move |c| -> rusqlite::Result<i64> {
                let tx = c.transaction()?;
                tx.execute(
                    "INSERT INTO memory \
                     (scope, agent_id, content, memory_type, tier, importance, \
                      created_at, last_modified_at, last_accessed_at, \
                      created_by_type, created_by_ref, deleted_at) \
                     VALUES ('agent', 'test-agent', 'seed content', 'chat_message', \
                             3, 5.0, 0, 0, 0, 'agent', '', 1)",
                    [],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute("INSERT INTO memory_vectors(rowid, embedding) VALUES (?, ?)", rusqlite::params![id, embedding])?;
                tx.commit()?;
                Ok(id)
            })
            .await
            .expect("seed_orphaned_deleted_row failed")
    }

    async fn vector_row_count(store: &MemoryStore, id: i64) -> i64 {
        store
            .conn
            .call(move |c| c.query_row("SELECT COUNT(*) FROM memory_vectors WHERE rowid = ?1", [id], |r| r.get(0)))
            .await
            .unwrap()
    }

    async fn tier_of(store: &MemoryStore, id: i64) -> i64 {
        store.conn.call(move |c| c.query_row("SELECT tier FROM memory WHERE id = ?1", [id], |r| r.get(0))).await.unwrap()
    }

    async fn last_modified_at_of(store: &MemoryStore, id: i64) -> i64 {
        store
            .conn
            .call(move |c| c.query_row("SELECT last_modified_at FROM memory WHERE id = ?1", [id], |r| r.get(0)))
            .await
            .unwrap()
    }

    /// Polls `tier_of(store, id)` until it equals `want`, bounded by
    /// `budget` of REAL wall-clock time (`std::time::Instant`, never
    /// `tokio::time`). These loop tests run under a PAUSED tokio clock
    /// (`#[tokio::test(start_paused = true)]`); `tokio::time::sleep` auto-advances
    /// that virtual clock while paused, which would fire additional scheduled
    /// `interval` ticks the test is deliberately trying to hold still — so this
    /// polls with `tokio::task::yield_now()` (never touches the clock) and times
    /// the budget against the OS clock instead. `run_maintenance_loop` drives its
    /// pass through `store.conn` (`tokio_rusqlite`), which dispatches to a real
    /// background OS thread — a fixed `yield_now` count is not a synchronization
    /// primitive for that hop, so this bounds the wait instead of guessing a
    /// count.
    async fn await_tier(
        store: &MemoryStore,
        id: i64,
        want: i64,
        budget: std::time::Duration,
    ) -> Result<(), String> {
        let deadline = std::time::Instant::now() + budget;
        loop {
            let got = tier_of(store, id).await;
            if got == want {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "tier stayed at {got}, expected {want}, after {budget:?} of real time"
                ));
            }
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn tier1_low_importance_over_90_days_demotes_to_2() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let now = now_ms();
        let id = seed_row(&store, 1, 5.0, now, -7_776_000_001).await;

        super::run_maintenance_once_at(&store, now).await;

        assert_eq!(tier_of(&store, id).await, 2);
    }

    #[tokio::test]
    async fn tier1_low_importance_under_90_days_unchanged_last_modified_intact() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let now = now_ms();
        // 90 days minus exactly 1ms — deterministic ONLY because the pass
        // below runs against the same `now` the row was seeded with.
        let id = seed_row(&store, 1, 5.0, now, -7_775_999_999).await;

        super::run_maintenance_once_at(&store, now).await;

        assert_eq!(tier_of(&store, id).await, 1, "must NOT demote before 90 days");
        assert_eq!(
            last_modified_at_of(&store, id).await,
            0,
            "last_modified_at must stay untouched (0) when the guard skips the row"
        );
    }

    #[tokio::test]
    async fn tier2_over_180_days_demotes_to_3() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let now = now_ms();
        let id = seed_row(&store, 2, 5.0, now, -15_552_000_001).await;

        super::run_maintenance_once_at(&store, now).await;

        assert_eq!(tier_of(&store, id).await, 3);
    }

    // ── tier2, <180 days → unchanged ─────────────────────────────────────────

    #[tokio::test]
    async fn tier2_under_180_days_unchanged() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let now = now_ms();
        // 180 days minus exactly 1ms — same shared-now discipline as the
        // 90-day under-boundary test above.
        let id = seed_row(&store, 2, 5.0, now, -15_551_999_999).await;

        super::run_maintenance_once_at(&store, now).await;

        assert_eq!(tier_of(&store, id).await, 2, "must NOT demote before 180 days");
    }

    #[tokio::test]
    async fn tier1_pivotal_importance_never_demotes() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let now = now_ms();
        let id = seed_row(&store, 1, 9.5, now, -31_536_000_000).await;

        super::run_maintenance_once_at(&store, now).await;

        assert_eq!(tier_of(&store, id).await, 1, "importance >= 9.0 must never demote");
    }

    #[tokio::test]
    async fn tier3_row_untouched() {
        let store = MemoryStore::new_for_test().await.unwrap();
        // Same offset as the tier2->3 case — if the WHERE tier<3 guard were
        // missing this would still be a no-op (demote_inactive(3, ..) = 3
        // unconditionally), so this test specifically pins tier staying 3
        // AND last_modified_at staying untouched (proving the row was never
        // part of the UPDATE's matched set).
        let id = seed_row(&store, 3, 5.0, now_ms(), -15_552_000_001).await;

        super::run_maintenance_once(&store).await;

        assert_eq!(tier_of(&store, id).await, 3);
        assert_eq!(last_modified_at_of(&store, id).await, 0);
    }

    #[tokio::test]
    async fn inactivity_demotion_lowers_a_stale_row() {
        let store = MemoryStore::new_for_test().await.unwrap();

        let now = now_ms();
        let mem_id = seed_row(&store, 1, 5.0, now, -7_776_000_001).await;

        super::run_maintenance_once_at(&store, now).await;

        assert_eq!(tier_of(&store, mem_id).await, 2, "memory row must demote");
    }

    use std::sync::Arc;
    use std::time::Duration;

    // interval_at's first tick fires at now+startup_delay, NOT at t=0:
    // asserts NO change before any clock advance (anti false-green), then
    // asserts the first pass DOES fire once startup_delay elapses.
    #[tokio::test(start_paused = true)]
    async fn loop_does_not_fire_before_startup_delay_then_fires_first_pass_after_delay() {
        let store = MemoryStore::new_for_test().await.unwrap();
        // The loop reads the real wall clock per pass, so the seed uses a
        // fresh now_ms(): the over-boundary offset only grows staler as
        // real time advances — safe direction, no shared-now needed.
        let id = seed_row(&store, 1, 5.0, now_ms(), -7_776_000_001).await;
        let store = Arc::new(store);

        let handle = tokio::spawn(super::run_maintenance_loop(
            Arc::clone(&store),
            Duration::from_secs(1),
            Duration::from_secs(60),
        ));

        // Anti false-green: BEFORE any clock advance, nothing must have fired.
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            tier_of(&store, id).await,
            1,
            "must NOT fire before startup_delay elapses (t=0 must be a no-op)"
        );

        // Advance past startup_delay=1s.
        tokio::time::advance(Duration::from_secs(2)).await;
        await_tier(&store, id, 2, Duration::from_secs(5))
            .await
            .expect("first pass must fire once startup_delay elapses");

        handle.abort();
    }

    // A second pass fires ONLY after a full `period` has elapsed since the
    // first tick, not before.
    //
    // Strategy: ONE row, seeded ONCE before spawning (no `conn.call` is ever
    // interleaved between `advance()` calls while the loop task is
    // concurrently parked on its own timer — doing so was observed to make
    // Tokio's paused clock auto-advance PAST the intended checkpoint to
    // avoid a runtime stall, since a real cross-thread channel await and a
    // pending timer look "stalled" to the executor). The row is seeded
    // >180 days stale (`-15_552_000_001`) so `demote_inactive` fires TWICE
    // for the SAME row against the SAME (real-clock) "now": tier 1→2 at
    // tick 1, then 2→3 at tick 2 — `demote_inactive` only steps down ONE
    // tier per call (see `tier.rs`), so this needs exactly two passes.
    #[tokio::test(start_paused = true)]
    async fn loop_second_pass_fires_only_after_full_period_not_before() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let id = seed_row(&store, 1, 5.0, now_ms(), -15_552_000_001).await;
        let store = Arc::new(store);

        let handle = tokio::spawn(super::run_maintenance_loop(
            Arc::clone(&store),
            Duration::from_secs(1),
            Duration::from_secs(60),
        ));

        // Anti false-green: before ANY clock advance, nothing must have fired.
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert_eq!(tier_of(&store, id).await, 1, "must NOT fire before startup_delay elapses");

        // ONE jump past startup_delay (1s) but well below the next deadline
        // (startup_delay + period = 61s) — tick 1 fires, tick 2 must NOT.
        // Polling until tier==2 here is still sound as an anti-false-green
        // check for tick 2: the virtual clock only sits at t=32s (advance()
        // moved it, yield_now never does), so tick 2 — scheduled at t=61s —
        // cannot structurally have fired yet, regardless of how long this
        // poll takes in real time.
        tokio::time::advance(Duration::from_secs(32)).await;
        await_tier(&store, id, 2, Duration::from_secs(5))
            .await
            .expect("only tick 1 must have fired by t=32s (tier 1→2), tick 2 (t=61s) must NOT fire yet");

        // Complete the period (total elapsed since spawn now > 61s) → tick 2
        // fires → tier 2→3.
        tokio::time::advance(Duration::from_secs(35)).await;
        await_tier(&store, id, 3, Duration::from_secs(5))
            .await
            .expect("second pass must fire once the full period elapses");

        handle.abort();
    }


    // ── count_rows ────────────────────────────────────────────────────────
    //
    // Asserts the struct directly, matching the pure-formatter convention
    // used elsewhere in this codebase (e.g. `format_tier_distribution`) — no
    // log capture needed.

    #[tokio::test]
    async fn count_rows_reports_live_and_total_separately() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let now = now_ms();

        // 2 memory rows, one soft-deleted -> total 2, live 1.
        let live_id = seed_row(&store, 3, 5.0, now, 0).await;
        let deleted_id = seed_row(&store, 3, 5.0, now, 0).await;
        store
            .conn
            .call(move |c| {
                c.execute(
                    "UPDATE memory SET deleted_at = 1 WHERE id = ?1",
                    rusqlite::params![deleted_id],
                )
            })
            .await
            .unwrap();
        let _ = live_id;

        let counts = super::count_rows(&store).await.unwrap();

        assert_eq!((counts.total, counts.live), (2, 1));
    }

    // ── orphaned-vector sweep ─────────────────────────────────────────────

    #[tokio::test]
    async fn maintenance_sweeps_orphan_vectors() {
        let store = MemoryStore::new_for_test().await.unwrap();

        let mem_id = seed_orphaned_deleted_row(&store).await;

        assert_eq!(vector_row_count(&store, mem_id).await, 1, "test setup: orphan must exist before the sweep");

        super::run_maintenance_once_at(&store, now_ms()).await;

        assert_eq!(vector_row_count(&store, mem_id).await, 0, "memory vector orphan must be swept");
    }

    #[tokio::test]
    async fn maintenance_sweep_idempotent() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let id = seed_orphaned_deleted_row(&store).await;

        let first = super::sweep_orphaned_vectors(&store).await;
        assert_eq!(first, 1, "first pass must find and drop the one orphan");
        assert_eq!(vector_row_count(&store, id).await, 0, "first pass must sweep the orphan");

        // The parent row is still there and still soft-deleted — nothing in
        // this codebase hard-deletes it. So "no work left" cannot mean "no
        // soft-deleted rows left"; it has to mean the second pass finds no
        // vector to drop and issues no statement at all. Asserting the count
        // stayed 0 would not distinguish that from re-issuing a delete for
        // every tombstone the table has ever accumulated, which is the same
        // observable state at a cost that grows forever.
        let second = super::sweep_orphaned_vectors(&store).await;
        assert_eq!(second, 0, "an already-swept corpus must give the second pass nothing to do");
        assert_eq!(vector_row_count(&store, id).await, 0, "second pass must stay a no-op, not error or re-delete");
    }

    // ── orphaned-dispute release ──────────────────────────────────────────

    /// A row as the detector writes it: `disputed`, naming `against`.
    async fn seed_dispute(store: &MemoryStore, content: &str, status: &str, against: Option<i64>) -> i64 {
        let (content, status) = (content.to_string(), status.to_string());
        let against = against.map(|id| format!("[{id}]"));
        store
            .conn
            .call(move |c| -> rusqlite::Result<i64> {
                c.execute(
                    "INSERT INTO memory (scope, agent_id, content, memory_type, source, created_at, \
                     created_by_type, created_by_ref, last_modified_at, last_accessed_at, importance, \
                     tier, status, disputed_against, last_disputed_at) \
                     VALUES ('agent', 'agent-m', ?1, 'semantic_fact', 'explicit', 0, 'user', 'agent-m', \
                     0, 0, 5.0, 3, ?2, ?3, CASE WHEN ?3 IS NULL THEN NULL ELSE 0 END)",
                    rusqlite::params![content, status, against],
                )?;
                Ok(c.last_insert_rowid())
            })
            .await
            .unwrap()
    }

    async fn status_of(store: &MemoryStore, id: i64) -> (String, i64) {
        store
            .conn
            .call(move |c| {
                c.query_row("SELECT status, last_modified_at FROM memory WHERE id = ?1", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn maintenance_releases_disputes_left_by_an_earlier_delete() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let gone = seed_dispute(&store, "gone", "active", None).await;
        let orphan = seed_dispute(&store, "orphan", "disputed", Some(gone)).await;
        let live = seed_dispute(&store, "live", "active", None).await;
        let open = seed_dispute(&store, "open", "disputed", Some(live)).await;
        store
            .conn
            .call(move |c| c.execute("UPDATE memory SET deleted_at = 1 WHERE id = ?1", [gone]))
            .await
            .unwrap();

        super::run_maintenance_once_at(&store, now_ms()).await;

        assert_eq!(status_of(&store, orphan).await.0, "active");
        assert_eq!(status_of(&store, open).await, ("disputed".to_string(), 0), "an open dispute is not touched");
    }

    #[tokio::test]
    async fn maintenance_release_is_idempotent() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let gone = seed_dispute(&store, "gone", "active", None).await;
        seed_dispute(&store, "orphan", "disputed", Some(gone)).await;
        store
            .conn
            .call(move |c| c.execute("UPDATE memory SET deleted_at = 1 WHERE id = ?1", [gone]))
            .await
            .unwrap();

        assert_eq!(super::release_orphaned_disputes(&store, now_ms()).await, 1);
        assert_eq!(super::release_orphaned_disputes(&store, now_ms()).await, 0);
    }

    #[tokio::test]
    async fn maintenance_revives_what_an_earlier_delete_left_hidden() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let v1 = seed_dispute(&store, "storage engine is sqlite", "active", None).await;
        let v2 = seed_dispute(&store, "storage engine is postgres", "active", None).await;
        let loser = seed_dispute(&store, "the api listens on 8080", "active", None).await;
        let winner = seed_dispute(&store, "the api listens on 9090", "active", None).await;
        // What a delete by the previous version left: the current version of
        // a topic deleted, the one it replaced still superseded by it.
        store
            .conn
            .call(move |c| {
                c.execute("UPDATE memory SET topic_key = 'storage/engine' WHERE id IN (?1, ?2)", [v1, v2])?;
                c.execute(
                    "UPDATE memory SET status = 'superseded', superseded_by = ?2, supersede_cause = 'revision' WHERE id = ?1",
                    [v1, v2],
                )?;
                c.execute(
                    "UPDATE memory SET status = 'superseded', superseded_by = ?2, supersede_cause = 'verdict' WHERE id = ?1",
                    [loser, winner],
                )?;
                c.execute("UPDATE memory SET deleted_at = 1 WHERE id IN (?1, ?2)", [v2, winner])
            })
            .await
            .unwrap();

        assert_eq!(super::revive_hidden_revisions(&store, now_ms()).await, 1);
        assert_eq!(super::revive_hidden_revisions(&store, now_ms()).await, 0, "idempotent");

        let revived: (String, Option<i64>) = store
            .conn
            .call(move |c| c.query_row("SELECT status, revived_from FROM memory WHERE id = ?1", [v1], |r| Ok((r.get(0)?, r.get(1)?))))
            .await
            .unwrap();
        assert_eq!(revived, ("active".to_string(), Some(v2)));
        assert_eq!(status_of(&store, loser).await.0, "superseded", "a verdict stands");
    }

    #[tokio::test]
    async fn maintenance_drops_pairs_of_missing_rows() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let old = seed_dispute(&store, "old", "active", None).await;
        let new = seed_dispute(&store, "new", "active", None).await;
        store
            .conn
            .call(move |c| {
                c.execute(
                    "INSERT INTO memory_conflict (new_id, old_id, distance, state, created_at) \
                     VALUES (?1, ?2, 0.3, 'pending', 0), (?3, ?1, 0.3, 'pending', 0), (?1, 999999, 0.3, 'pending', 0)",
                    [new, old, new + 1000],
                )
            })
            .await
            .unwrap();

        super::run_maintenance_once_at(&store, now_ms()).await;

        let left: Vec<(i64, i64)> = store
            .conn
            .call(|c| {
                let mut stmt = c.prepare("SELECT new_id, old_id FROM memory_conflict")?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
                rows
            })
            .await
            .unwrap();
        assert_eq!(left, vec![(new, old)]);
        assert_eq!(super::drop_orphaned_pairs(&store).await, 0, "a second pass finds nothing");
    }

    // ── reembed_all ──────────────────────────────────────────────────────

    async fn seed_reembed_memory(store: &MemoryStore, content: &str, raw_vector: Vec<f32>) -> i64 {
        let bytes = super::serialize_f32_vec(&raw_vector);
        let content = content.to_string();
        store
            .conn
            .call(move |c| -> rusqlite::Result<i64> {
                let tx = c.transaction()?;
                tx.execute(
                    "INSERT INTO memory \
                     (scope, agent_id, content, memory_type, tier, importance, \
                      created_at, last_modified_at, last_accessed_at, \
                      created_by_type, created_by_ref) \
                     VALUES ('agent', 'test-agent', ?1, 'chat_message', 3, 5.0, 0, 0, 0, 'agent', '')",
                    rusqlite::params![content],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO memory_vectors(rowid, embedding) VALUES (?, ?)",
                    rusqlite::params![id, bytes],
                )?;
                tx.commit()?;
                Ok(id)
            })
            .await
            .expect("seed_reembed_memory failed")
    }

    async fn read_vector_bytes(store: &MemoryStore, vectors_table: &'static str, id: i64) -> Vec<u8> {
        let sql = format!("SELECT embedding FROM {vectors_table} WHERE rowid = ?1");
        store.conn.call(move |c| c.query_row(&sql, [id], |r| r.get(0))).await.unwrap()
    }

    async fn read_contract_row(store: &MemoryStore) -> Option<(String, i64, String, String)> {
        use rusqlite::OptionalExtension;
        store
            .conn
            .call(|c| -> rusqlite::Result<Option<(String, i64, String, String)>> {
                c.query_row(
                    "SELECT model_id, dim, query_prefix, passage_prefix FROM embedding_contract WHERE id = 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
            })
            .await
            .unwrap()
    }

    /// Records `(role, text)` for every call, to pin which role and which text
    /// `reembed_all` embeds.
    struct RecordingEmbedder {
        calls: std::sync::Mutex<Vec<(EmbedRole, String)>>,
    }

    impl RecordingEmbedder {
        fn new() -> Self {
            Self { calls: std::sync::Mutex::new(Vec::new()) }
        }
    }

    #[async_trait::async_trait]
    impl Embedder for RecordingEmbedder {
        async fn embed_with_role(
            &self,
            text: &str,
            role: EmbedRole,
        ) -> Result<Vec<f32>, crate::memory::embedding::embedder::EmbedError> {
            self.calls.lock().unwrap().push((role, text.to_string()));
            Ok(vec![1.0f32; 384])
        }
        fn dimensions(&self) -> usize {
            384
        }
        fn model_id(&self) -> &str {
            "recording-embedder"
        }
        fn query_prefix(&self) -> &str {
            ""
        }
        fn passage_prefix(&self) -> &str {
            ""
        }
    }

    /// Fails on exactly the Nth call (1-indexed), succeeds deterministically
    /// on every other call — the seam for the "one row's embed fails, batch
    /// continues" failure-semantics test.
    struct FlakyEmbedder {
        fail_on_call: usize,
        calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl Embedder for FlakyEmbedder {
        async fn embed_with_role(
            &self,
            text: &str,
            _role: EmbedRole,
        ) -> Result<Vec<f32>, crate::memory::embedding::embedder::EmbedError> {
            let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            if n == self.fail_on_call {
                return Err(crate::memory::embedding::embedder::EmbedError::InferenceFailed(
                    "simulated failure".into(),
                ));
            }
            Ok(vec![(text.len() as f32) + 1.0; 384])
        }
        fn dimensions(&self) -> usize {
            384
        }
        fn model_id(&self) -> &str {
            "flaky-embedder"
        }
        fn query_prefix(&self) -> &str {
            ""
        }
        fn passage_prefix(&self) -> &str {
            ""
        }
    }

    #[tokio::test]
    async fn reembed_normalize_leaves_contract_row_byte_identical() {
        let store = MemoryStore::new_for_test().await.unwrap();
        store
            .ensure_embedding_contract(crate::memory::store::db::EmbeddingIdentity {
                model_id: "multilingual-e5-small".into(),
                dim: 384,
                query_prefix: "query: ".into(),
                passage_prefix: "passage: ".into(),
            })
            .await
            .unwrap();
        let before = read_contract_row(&store).await;

        let report = super::reembed_all(&store, super::ReembedMode::Normalize).await;

        let after = read_contract_row(&store).await;
        assert_eq!(before, after, "Normalize must never touch the embedding_contract row");
        assert!(!report.contract_updated, "Normalize's report must say contract_updated=false");
    }

    #[tokio::test]
    async fn reembed_normalize_renormalizes_and_is_idempotent() {
        let store = MemoryStore::new_for_test().await.unwrap();
        // Deliberately non-unit: ||v|| = sqrt(384 * 4) ≈ 39.2.
        let raw: Vec<f32> = vec![2.0; 384];
        let id = seed_reembed_memory(&store, "needs renormalizing", raw).await;

        super::reembed_all(&store, super::ReembedMode::Normalize).await;
        let once = read_vector_bytes(&store, "memory_vectors", id).await;
        let once_f = super::deserialize_f32_vec(&once);
        let norm: f32 = once_f.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4, "Normalize must renormalize to unit length, got norm={norm}");

        super::reembed_all(&store, super::ReembedMode::Normalize).await;
        let twice = read_vector_bytes(&store, "memory_vectors", id).await;
        assert_eq!(once, twice, "a second Normalize pass must write byte-identical bytes (idempotent)");
    }

    #[tokio::test]
    async fn reembed_rebuilds_a_pieces_context() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let first = seed_reembed_memory(&store, "Notes on clawg-ledger. The first piece", vec![0.3; 384]).await;
        let second = seed_reembed_memory(&store, "the second piece", vec![0.3; 384]).await;
        let absorbed = seed_reembed_memory(&store, "a row an earlier save held", vec![0.3; 384]).await;
        store
            .link_pieces(vec![
                crate::memory::retrieval::pieces::StoredPiece { memory_id: first, context: String::new() },
                crate::memory::retrieval::pieces::StoredPiece { memory_id: second, context: "Notes on clawg-ledger.".into() },
                crate::memory::retrieval::pieces::StoredPiece { memory_id: absorbed, context: String::new() },
            ])
            .await
            .unwrap();

        let recorder = std::sync::Arc::new(RecordingEmbedder::new());
        let embedder: std::sync::Arc<dyn Embedder> = recorder.clone();
        super::reembed_all(&store, super::ReembedMode::ReInfer(super::ReInferPlan::new(embedder))).await;

        let calls = recorder.calls.lock().unwrap();
        let texts: Vec<&str> = calls.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(
            texts,
            vec![
                "Notes on clawg-ledger. The first piece",
                "Notes on clawg-ledger.\n…\nthe second piece",
                "a row an earlier save held",
            ]
        );
    }

    #[tokio::test]
    async fn reembed_reinfer_uses_passage_role_and_the_content() {
        let store = MemoryStore::new_for_test().await.unwrap();
        seed_reembed_memory(&store, "hello world", vec![0.3; 384]).await;

        let recorder = std::sync::Arc::new(RecordingEmbedder::new());
        let embedder: std::sync::Arc<dyn Embedder> = recorder.clone();
        let plan = super::ReInferPlan::new(embedder);

        super::reembed_all(&store, super::ReembedMode::ReInfer(plan)).await;

        let calls = recorder.calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "expected exactly one embed call per seeded row");
        for (role, _) in calls.iter() {
            assert_eq!(*role, EmbedRole::Passage, "reembed_all must always embed with role Passage");
        }
        let texts: std::collections::HashSet<&str> = calls.iter().map(|(_, t)| t.as_str()).collect();
        assert!(texts.contains("hello world"), "memory.content must reach the embedder verbatim");
    }

    #[tokio::test]
    async fn reembed_reinfer_skips_failed_row_keeps_old_vector_and_continues_batch() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let _id1 = seed_reembed_memory(&store, "row one", vec![1.0f32; 384]).await;
        let id2 = seed_reembed_memory(&store, "row two", vec![1.0f32; 384]).await;
        let _id3 = seed_reembed_memory(&store, "row three", vec![1.0f32; 384]).await;
        let before2 = read_vector_bytes(&store, "memory_vectors", id2).await;

        let embedder: std::sync::Arc<dyn Embedder> = std::sync::Arc::new(FlakyEmbedder {
            fail_on_call: 2,
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let plan = super::ReInferPlan::new(embedder);
        let report = super::reembed_all(&store, super::ReembedMode::ReInfer(plan)).await;

        let memory_outcome = &report.memory;
        assert_eq!(memory_outcome.attempted, 3);
        assert_eq!(memory_outcome.updated, 2);
        assert_eq!(memory_outcome.failed, 1);
        assert!(!memory_outcome.aborted, "a per-row embed failure must not abort the table");

        let after2 = read_vector_bytes(&store, "memory_vectors", id2).await;
        assert_eq!(before2, after2, "the failed row must keep its old vector, byte-for-byte");
        assert!(!report.contract_updated, "a partial failure must never write the contract");
    }

    #[tokio::test]
    async fn reembed_reinfer_update_failure_aborts_the_pass() {
        let store = MemoryStore::new_for_test().await.unwrap();
        seed_reembed_memory(&store, "will not survive the write", vec![1.0; 384]).await;

        // Force every write to fail (reads still work) so the failure lands
        // in the batch's UPDATE transaction, not the SELECT — a failure
        // mode distinct from a per-row embed failure.
        store.conn.call(|c| c.execute("PRAGMA query_only = ON", [])).await.unwrap();

        let embedder: std::sync::Arc<dyn Embedder> =
            std::sync::Arc::new(crate::memory::embedding::embedder::FakeEmbedder::default());
        let plan = super::ReInferPlan::new(embedder);
        let report = super::reembed_all(&store, super::ReembedMode::ReInfer(plan)).await;

        let memory_outcome = &report.memory;
        assert!(memory_outcome.aborted, "a failing UPDATE transaction must abort the table");
        assert_eq!(memory_outcome.updated, 0, "no row can have been written if the UPDATE tx failed");
        assert!(!report.contract_updated);
    }

    #[tokio::test]
    async fn reembed_reinfer_writes_contract_only_after_total_success() {
        let store = MemoryStore::new_for_test().await.unwrap();
        seed_reembed_memory(&store, "one row is enough", vec![1.0; 384]).await;

        let embedder: std::sync::Arc<dyn Embedder> =
            std::sync::Arc::new(crate::memory::embedding::embedder::FakeEmbedder::default());
        let plan = super::ReInferPlan::new(embedder);
        let report = super::reembed_all(&store, super::ReembedMode::ReInfer(plan)).await;

        assert!(report.memory.failed == 0 && !report.memory.aborted);
        assert!(report.contract_updated, "a fully clean ReInfer pass must write the contract");

        let (model_id, dim, query_prefix, passage_prefix) =
            read_contract_row(&store).await.expect("contract row must exist after a clean ReInfer pass");
        assert_eq!(model_id, "fake-embedder");
        assert_eq!(dim, 384);
        assert_eq!(query_prefix, "");
        assert_eq!(passage_prefix, "");
    }

    #[tokio::test]
    async fn reembed_reinfer_partial_failure_leaves_old_contract_row_untouched() {
        let store = MemoryStore::new_for_test().await.unwrap();
        store
            .ensure_embedding_contract(crate::memory::store::db::EmbeddingIdentity {
                model_id: "old-model".into(),
                dim: 384,
                query_prefix: "".into(),
                passage_prefix: "".into(),
            })
            .await
            .unwrap();

        seed_reembed_memory(&store, "row A", vec![1.0; 384]).await;
        seed_reembed_memory(&store, "row B", vec![1.0; 384]).await;

        let embedder: std::sync::Arc<dyn Embedder> = std::sync::Arc::new(FlakyEmbedder {
            fail_on_call: 1,
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let plan = super::ReInferPlan::new(embedder);
        let report = super::reembed_all(&store, super::ReembedMode::ReInfer(plan)).await;

        assert!(!report.contract_updated, "any failed row must block the contract write entirely");
        let (model_id, ..) = read_contract_row(&store).await.unwrap();
        assert_eq!(
            model_id, "old-model",
            "after a partial failure the store still holds the OLD identity — a mismatch on next \
             boot is the honest signal; a rewritten contract would silently claim the whole store \
             was migrated when it was not"
        );
    }

    #[tokio::test]
    async fn reembed_keyset_pagination_processes_every_row_past_one_batch_boundary() {
        let store = MemoryStore::new_for_test().await.unwrap();
        // REEMBED_BATCH is 200; seed comfortably past two full batches so an
        // off-by-one on the `id > last_id` cursor (`>=` would drop the
        // boundary row; a cursor that never advances would spin forever) is
        // forced to show up as a wrong `attempted` count.
        for i in 0..450 {
            seed_reembed_memory(&store, &format!("row {i}"), vec![1.0; 384]).await;
        }

        let report = super::reembed_all(&store, super::ReembedMode::Normalize).await;

        let memory_outcome = &report.memory;
        assert_eq!(memory_outcome.attempted, 450);
        assert_eq!(memory_outcome.updated, 450);
        assert_eq!(memory_outcome.failed, 0);
        assert!(!memory_outcome.aborted);
    }

    #[tokio::test]
    async fn reembed_reinfer_is_idempotent_in_result_across_two_runs() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let id = seed_reembed_memory(&store, "stable content", vec![1.0; 384]).await;

        let embedder1: std::sync::Arc<dyn Embedder> =
            std::sync::Arc::new(crate::memory::embedding::embedder::FakeEmbedder::default());
        super::reembed_all(&store, super::ReembedMode::ReInfer(super::ReInferPlan::new(embedder1))).await;
        let first = read_vector_bytes(&store, "memory_vectors", id).await;

        let embedder2: std::sync::Arc<dyn Embedder> =
            std::sync::Arc::new(crate::memory::embedding::embedder::FakeEmbedder::default());
        super::reembed_all(&store, super::ReembedMode::ReInfer(super::ReInferPlan::new(embedder2))).await;
        let second = read_vector_bytes(&store, "memory_vectors", id).await;

        assert_eq!(
            first, second,
            "re-running ReInfer over unchanged text must produce byte-identical vectors — \
             same bytes, but NOT free: it pays for inference again"
        );
    }

    // ── classifying the language of older rows ────────────────────────────

    /// `n` rows without a language, as a store from before the column has
    /// them: every third one Spanish, every third English, the rest code; the
    /// last one deleted.
    async fn seed_unclassified(store: &MemoryStore, n: i64) {
        store
            .conn
            .call(move |c| {
                c.execute(
                    "WITH RECURSIVE k(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM k WHERE i < ?1) \
                     INSERT INTO memory (scope, agent_id, content, memory_type, source, created_at, created_by_type, \
                      created_by_ref, last_modified_at, last_accessed_at, importance, tier, status, content_hash, \
                      update_count, deleted_at) \
                     SELECT 'agent', 'a', CASE i % 3 \
                       WHEN 0 THEN 'La fila ' || i || ' se guardó en español para que la búsqueda la encuentre.' \
                       WHEN 1 THEN 'Row ' || i || ' was saved in English so that the search finds it.' \
                       ELSE '`fn row_' || i || '()`' END, \
                      'semantic_fact', 'explicit', i, 'agent', 'a', 7, 7, 5.0, 3, 'active', 'h' || i, 2, \
                      CASE WHEN i = ?1 THEN 9 END \
                     FROM k",
                    [n],
                )
            })
            .await
            .unwrap();
    }

    type Untouched = (Vec<(i64, String, String, i64, i64)>, i64);

    /// What classifying must leave as it was: each row's text, hash,
    /// modification and update count, and the text index.
    async fn untouched(store: &MemoryStore) -> Untouched {
        store
            .conn
            .call(|c| {
                let mut stmt =
                    c.prepare("SELECT id, content, content_hash, last_modified_at, update_count FROM memory ORDER BY id")?;
                let rows = stmt
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let indexed = c.query_row("SELECT count(*) FROM memory_fts WHERE memory_fts MATCH 'search'", [], |r| r.get(0))?;
                Ok::<_, rusqlite::Error>((rows, indexed))
            })
            .await
            .unwrap()
    }

    async fn langs(store: &MemoryStore) -> Vec<(i64, Option<String>)> {
        store
            .conn
            .call(|c| {
                let mut stmt = c.prepare("SELECT id, lang FROM memory ORDER BY id")?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
                Ok::<_, rusqlite::Error>(rows)
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_maintenance_pass_classifies_rows_without_a_language() {
        let store = MemoryStore::new_for_test().await.unwrap();
        seed_unclassified(&store, 1203).await;

        super::run_maintenance_once_at(&store, TimestampMs::now()).await;

        let langs = langs(&store).await;
        assert_eq!(langs.len(), 1203);
        assert!(langs.iter().all(|(_, l)| l.is_some()), "every row is classified, past one batch");
        let expected = |id: i64| match id % 3 {
            0 => "es",
            1 => "en",
            _ => "und",
        };
        for (id, lang) in &langs {
            assert_eq!(lang.as_deref(), Some(expected(*id)), "row {id}");
        }
        assert_eq!(langs.last().unwrap().1.as_deref(), Some("es"), "a deleted row is classified too");
    }

    #[tokio::test]
    async fn classifying_leaves_content_and_modification_alone() {
        let store = MemoryStore::new_for_test().await.unwrap();
        seed_unclassified(&store, 6).await;
        store.conn.call(|c| c.execute("UPDATE memory SET lang = 'en' WHERE id = 3", [])).await.unwrap();
        let before = untouched(&store).await;
        assert!(before.1 > 0, "the English rows are indexed");

        super::run_maintenance_once_at(&store, TimestampMs::now()).await;

        assert_eq!(untouched(&store).await, before);
        let langs = langs(&store).await;
        assert_eq!(langs[2], (3, Some("en".to_string())), "a classified row is never classified again");
    }
}
