//! Compaction of the `vec0` tables.
//!
//! sqlite-vec 0.1.9 inserts only into the newest chunk of a partition and
//! frees a chunk only once every slot of it is empty, so the slot a delete
//! leaves in an older chunk is never used again. Moving the live rows of such
//! a chunk into the newest one empties it, and sqlite-vec frees it: its pages
//! go to SQLite's free list, which the writes after it reuse.
//!
//! The chunks are read from the shadow tables sqlite-vec 0.1.9 keeps for
//! every `vec0` table (`<table>_chunks`, `<table>_rowids`). A version that
//! lays them out otherwise fails the tests below before it reaches a store.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};

use crate::memory::store::error::MemoryError;
use crate::memory::upkeep::secrets::{leave_no_old_copy, open_to_rewrite};

/// A `vec0` table a compaction works on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VectorTable {
    /// `memory_vectors`, with no partition key.
    Memories,
    /// `project_doc_vectors`, partitioned by `project_id`.
    Docs,
}

impl VectorTable {
    pub(crate) const ALL: [VectorTable; 2] = [VectorTable::Memories, VectorTable::Docs];

    fn name(self) -> &'static str {
        match self {
            VectorTable::Memories => "memory_vectors",
            VectorTable::Docs => "project_doc_vectors",
        }
    }

    /// The partition of a row of `<table>_chunks`, as SQL.
    fn partition(self) -> &'static str {
        match self {
            VectorTable::Memories => "NULL",
            VectorTable::Docs => "partition00",
        }
    }
}

/// What a compaction moved: the chunks it emptied and the rows in them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Compacted {
    pub chunks: usize,
    pub rows: usize,
}

impl Compacted {
    pub(crate) fn add(&mut self, rows: usize) {
        if rows > 0 {
            self.chunks += 1;
            self.rows += rows;
        }
    }
}

/// The chunks of `table` a compaction moves, partition by partition, or none
/// when a chunk's vectors are not stored under its id. sqlite-vec reads a
/// chunk's vectors by the hidden rowid of `<table>_vector_chunks00` and frees
/// them by its `rowid` column; a store written only by 0.1.9 keeps the two
/// equal, and where they differ a move would free a blob it never read.
pub(crate) fn plan(c: &Connection, table: VectorTable) -> rusqlite::Result<Vec<i64>> {
    let name = table.name();
    let misplaced: i64 =
        c.query_row(&format!("SELECT count(*) FROM {name}_vector_chunks00 WHERE _rowid_ <> rowid"), [], |r| r.get(0))?;
    if misplaced > 0 {
        log::warn!("compaction: {misplaced} chunks of {name} are not stored under their id; {name} is left as it is");
        return Ok(Vec::new());
    }
    let live: HashMap<i64, i64> = c
        .prepare(&format!("SELECT chunk_id, count(*) FROM {name}_rowids GROUP BY chunk_id"))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut partitions: BTreeMap<Option<String>, Vec<Chunk>> = BTreeMap::new();
    let mut stmt = c.prepare(&format!("SELECT chunk_id, size, {} FROM {name}_chunks", table.partition()))?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?)))?;
    for row in rows {
        let (id, size, partition) = row?;
        let live = live.get(&id).copied().unwrap_or(0);
        partitions.entry(partition).or_default().push(Chunk { id, size, live });
    }
    Ok(partitions.values().flat_map(|chunks| chunks_to_move(chunks)).collect())
}

/// Moves the live rows of chunk `chunk_id` of `table` into the newest chunk
/// of its partition, in one transaction, and returns how many it moved. Each
/// row keeps its rowid, its vector and its partition. A chunk freed since it
/// was planned, or that is now the newest of its partition, is left alone.
pub(crate) fn move_chunk(c: &mut Connection, table: VectorTable, chunk_id: i64) -> rusqlite::Result<usize> {
    let name = table.name();
    let partition_of = table.partition();
    let tx = c.transaction()?;
    let Some(partition) = tx
        .query_row(&format!("SELECT {partition_of} FROM {name}_chunks WHERE chunk_id = ?1"), [chunk_id], |r| {
            r.get::<_, Option<String>>(0)
        })
        .optional()?
    else {
        return Ok(0);
    };
    let newest: i64 = tx.query_row(
        &format!("SELECT max(chunk_id) FROM {name}_chunks WHERE {partition_of} IS ?1"),
        [&partition],
        |r| r.get(0),
    )?;
    if newest == chunk_id {
        return Ok(0);
    }
    let rows: Vec<(i64, Vec<u8>)> = {
        let ids: Vec<i64> = tx
            .prepare(&format!("SELECT rowid FROM {name}_rowids WHERE chunk_id = ?1 ORDER BY rowid"))?
            .query_map([chunk_id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut vector = tx.prepare(&format!("SELECT embedding FROM {name} WHERE rowid = ?1"))?;
        ids.into_iter().map(|id| Ok((id, vector.query_row([id], |r| r.get(0))?))).collect::<rusqlite::Result<_>>()?
    };
    for (id, _) in &rows {
        tx.execute(&format!("DELETE FROM {name} WHERE rowid = ?1"), [id])?;
    }
    for (id, vector) in &rows {
        match table {
            VectorTable::Memories => {
                tx.execute("INSERT INTO memory_vectors (rowid, embedding) VALUES (?1, ?2)", rusqlite::params![id, vector])?
            }
            VectorTable::Docs => tx.execute(
                "INSERT INTO project_doc_vectors (rowid, project_id, embedding) VALUES (?1, ?2, ?3)",
                rusqlite::params![id, partition, vector],
            )?,
        };
    }
    tx.commit()?;
    Ok(rows.len())
}

/// Compacts every `vec0` table, one chunk per transaction.
pub(crate) fn compact_tables(c: &mut Connection) -> rusqlite::Result<Compacted> {
    let mut done = Compacted::default();
    for table in VectorTable::ALL {
        for chunk in plan(c, table)? {
            done.add(move_chunk(c, table, chunk)?);
        }
    }
    Ok(done)
}

/// Compacts the store in `base_dir` and gives the pages that frees back to
/// the disk: every `vec0` table, a merge of both text indexes, then a
/// `VACUUM` and a checkpoint that empties the WAL.
///
/// Only on a stopped store that is up to date, as `clawg purge`: the lock is
/// taken first, and nothing is written before every check passes. No snapshot
/// is taken first: no memory, vector or passage changes, each chunk moves in
/// its own transaction and the `VACUUM` is atomic, while a snapshot would add
/// a copy the size of the store when the point is to make it smaller.
pub fn compact(base_dir: &Path) -> Result<Compacted, MemoryError> {
    let Some((_lock, mut c)) = open_to_rewrite(base_dir)? else {
        return Ok(Compacted::default());
    };
    let done = compact_tables(&mut c)?;
    c.execute("INSERT INTO project_doc_fts(project_doc_fts) VALUES ('optimize')", [])?;
    c.execute("INSERT INTO memory_fts(memory_fts) VALUES ('optimize')", [])?;
    leave_no_old_copy(c)?;
    Ok(done)
}

/// One chunk of a `vec0` partition: its id in `<table>_chunks`, how many
/// slots it has and how many of them hold a live row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chunk {
    pub id: i64,
    pub size: i64,
    pub live: i64,
}

/// The chunks of one partition whose rows a compaction moves, oldest first:
/// every chunk with an empty slot except the newest, which is where the rows
/// go, and only once the empty slots outside the newest add up to a whole
/// chunk, the least a compaction can give back.
pub(crate) fn chunks_to_move(chunks: &[Chunk]) -> Vec<i64> {
    let Some(newest) = chunks.iter().max_by_key(|c| c.id) else {
        return Vec::new();
    };
    let mut older: Vec<&Chunk> = chunks.iter().filter(|c| c.id != newest.id).collect();
    let holes: i64 = older.iter().map(|c| c.size - c.live).sum();
    if holes < newest.size {
        return Vec::new();
    }
    older.retain(|c| c.live < c.size);
    older.sort_by_key(|c| c.id);
    older.iter().map(|c| c.id).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(id: i64, live: i64) -> Chunk {
        Chunk { id, size: 1024, live }
    }

    #[test]
    fn fewer_holes_than_a_chunk_move_nothing() {
        let chunks = [chunk(1, 1000), chunk(2, 600), chunk(3, 10)];
        assert_eq!(chunks_to_move(&chunks), Vec::<i64>::new());
    }

    #[test]
    fn a_chunk_of_holes_moves_every_chunk_with_holes_but_the_newest() {
        let chunks = [chunk(7, 400), chunk(2, 1024), chunk(9, 3), chunk(4, 400)];
        assert_eq!(chunks_to_move(&chunks), [4, 7]);
    }

    #[test]
    fn a_full_chunk_stays() {
        let chunks = [chunk(1, 1024), chunk(2, 0), chunk(3, 1024), chunk(4, 500)];
        assert_eq!(chunks_to_move(&chunks), [2]);
    }

    #[test]
    fn a_partition_of_one_chunk_moves_nothing() {
        assert_eq!(chunks_to_move(&[chunk(1, 3)]), Vec::<i64>::new());
        assert_eq!(chunks_to_move(&[]), Vec::<i64>::new());
    }

    use crate::memory::store::db::MemoryStore;

    /// A vector of its own for each `n`, so a moved row that came back with
    /// another row's vector shows and no two rows tie in a search.
    fn vector(n: i64) -> Vec<u8> {
        (0..384i64).flat_map(|i| (((n * 2_654_435_761 + i * 40_503) % 1_000_003) as f32).to_le_bytes()).collect()
    }

    /// Inserts rows `ids` into `table` (into partition `p` for the docs),
    /// each with [`vector`] of its id, the way a save or an index writes them.
    fn insert(c: &Connection, table: VectorTable, p: &str, ids: impl IntoIterator<Item = i64>) {
        for id in ids {
            match table {
                VectorTable::Memories => c
                    .execute("INSERT INTO memory_vectors (rowid, embedding) VALUES (?1, ?2)", rusqlite::params![id, vector(id)])
                    .unwrap(),
                VectorTable::Docs => c
                    .execute(
                        "INSERT INTO project_doc_vectors (rowid, project_id, embedding) VALUES (?1, ?2, ?3)",
                        rusqlite::params![id, p, vector(id)],
                    )
                    .unwrap(),
            };
        }
    }

    /// Deletes rows `ids` of `table`, as a delete of a memory or a reindex of
    /// a file does.
    fn delete(c: &Connection, table: VectorTable, ids: impl IntoIterator<Item = i64>) {
        for id in ids {
            c.execute(&format!("DELETE FROM {} WHERE rowid = ?1", table.name()), [id]).unwrap();
        }
    }

    fn chunk_count(c: &Connection, table: VectorTable, p: Option<&str>) -> i64 {
        c.query_row(&format!("SELECT count(*) FROM {}_chunks WHERE {} IS ?1", table.name(), table.partition()), [p], |r| {
            r.get(0)
        })
        .unwrap()
    }

    fn chunk_ids(c: &Connection, table: VectorTable, p: Option<&str>) -> Vec<i64> {
        c.prepare(&format!("SELECT chunk_id FROM {}_chunks WHERE {} IS ?1 ORDER BY chunk_id", table.name(), table.partition()))
            .unwrap()
            .query_map([p], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn vectors(c: &Connection, table: VectorTable) -> Vec<(i64, Vec<u8>)> {
        c.prepare(&format!("SELECT rowid, embedding FROM {} ORDER BY rowid", table.name()))
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    /// The passages [`docs_with_holes`] writes first.
    const DOCS_WRITTEN: i64 = 3000;

    /// Partition `a` of the docs: 3.000 passages written, then every one
    /// whose id is not a multiple of 3 rewritten as a reindex does, with new
    /// ids, which leaves two thirds of the chunks of the first write empty
    /// but its last, which the rewritten passages fill.
    fn docs_with_holes(c: &Connection) {
        insert(c, VectorTable::Docs, "a", 1..=DOCS_WRITTEN);
        let rewritten: Vec<i64> = (1..=DOCS_WRITTEN).filter(|id| id % 3 != 0).collect();
        delete(c, VectorTable::Docs, rewritten.iter().copied());
        insert(c, VectorTable::Docs, "a", rewritten.iter().map(|id| id + 10_000));
    }

    /// How many slots a chunk of `table` has, read from its first chunk.
    fn chunk_size(c: &Connection, table: VectorTable) -> i64 {
        c.query_row(&format!("SELECT size FROM {}_chunks ORDER BY chunk_id LIMIT 1", table.name()), [], |r| r.get(0))
            .unwrap()
    }

    /// The chunks of `size` slots that `rows` rows fill.
    fn chunks_for(rows: i64, size: i64) -> i64 {
        (rows as u64).div_ceil(size as u64) as i64
    }

    /// The chunks of [`docs_with_holes`] left with holes, for chunks of
    /// `size`: those of the first write but its last.
    fn holed_chunks(size: i64) -> i64 {
        chunks_for(DOCS_WRITTEN, size) - 1
    }

    /// The live rows of the [`holed_chunks`]: the multiples of 3 among them.
    fn rows_in_holed_chunks(size: i64) -> i64 {
        holed_chunks(size) * size / 3
    }

    /// The chunks [`docs_with_holes`] leaves, for chunks of `size`: its
    /// first write, then the rewritten passages, which fill the free slots of
    /// the newest chunk before they open new ones.
    fn chunks_with_holes(size: i64) -> i64 {
        let written = chunks_for(DOCS_WRITTEN, size);
        let before_last = (written - 1) * size;
        let live_in_last = DOCS_WRITTEN / 3 - before_last / 3;
        let rewritten = DOCS_WRITTEN - DOCS_WRITTEN / 3;
        written + chunks_for(rewritten - (size - live_in_last), size)
    }

    async fn on<T: Send + 'static>(
        store: &MemoryStore,
        f: impl FnOnce(&mut Connection) -> T + Send + 'static,
    ) -> T {
        store.conn.call(move |c| Ok::<_, rusqlite::Error>(f(c))).await.unwrap()
    }

    #[tokio::test]
    async fn a_compacted_partition_holds_no_more_chunks_than_it_needs() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (size, before, after) = on(&store, |c| {
            docs_with_holes(c);
            let before = chunk_count(c, VectorTable::Docs, Some("a"));
            compact_tables(c).unwrap();
            (chunk_size(c, VectorTable::Docs), before, chunk_count(c, VectorTable::Docs, Some("a")))
        })
        .await;
        let needed = chunks_for(DOCS_WRITTEN, size);
        assert_eq!(before, chunks_with_holes(size), "3.000 written and 2.000 rewritten in chunks of {size}");
        assert_eq!(after, needed, "3.000 live passages need {needed} chunks of {size}");
    }

    #[tokio::test]
    async fn every_live_row_keeps_its_vector() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (before, after) = on(&store, |c| {
            docs_with_holes(c);
            let before = vectors(c, VectorTable::Docs);
            let moved = compact_tables(c).unwrap();
            assert!(moved.rows > 0, "{moved:?}");
            (before, vectors(c, VectorTable::Docs))
        })
        .await;
        assert_eq!(before.len(), 3000);
        assert_eq!(after, before);
        assert!(after.iter().all(|(id, v)| *v == vector(*id)));
    }

    #[tokio::test]
    async fn a_search_answers_the_same_after_a_compaction() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (before, after) = on(&store, |c| {
            docs_with_holes(c);
            insert(c, VectorTable::Memories, "", 1..=3000);
            delete(c, VectorTable::Memories, (1..=3000).filter(|id| id % 2 == 0));
            let search = |c: &Connection| -> Vec<Vec<i64>> {
                (0..10i64)
                    .flat_map(|n| {
                        let query = vector(n * 97);
                        let docs: Vec<i64> = c
                            .prepare(
                                "SELECT rowid FROM project_doc_vectors \
                                 WHERE embedding MATCH ?1 AND k = 20 AND project_id = 'a' ORDER BY distance",
                            )
                            .unwrap()
                            .query_map(rusqlite::params![query], |r| r.get(0))
                            .unwrap()
                            .collect::<rusqlite::Result<_>>()
                            .unwrap();
                        let memories: Vec<i64> = c
                            .prepare("SELECT rowid FROM memory_vectors WHERE embedding MATCH ?1 AND k = 20 ORDER BY distance")
                            .unwrap()
                            .query_map(rusqlite::params![query], |r| r.get(0))
                            .unwrap()
                            .collect::<rusqlite::Result<_>>()
                            .unwrap();
                        [docs, memories]
                    })
                    .collect()
            };
            let before = search(c);
            let moved = compact_tables(c).unwrap();
            assert!(moved.chunks >= 2, "both tables had holes: {moved:?}");
            (before, search(c))
        })
        .await;
        assert!(before.iter().all(|hits| hits.len() == 20));
        assert_eq!(after, before);
    }

    #[tokio::test]
    async fn a_partition_without_holes_is_left_as_it_is() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (size, before, after) = on(&store, |c| {
            insert(c, VectorTable::Docs, "b", 20_001..=22_500);
            let size = chunk_size(c, VectorTable::Docs);
            delete(c, VectorTable::Docs, 20_001..20_000 + size);
            docs_with_holes(c);
            let before = chunk_ids(c, VectorTable::Docs, Some("b"));
            compact_tables(c).unwrap();
            let compacted = chunk_count(c, VectorTable::Docs, Some("a"));
            assert_eq!(compacted, chunks_for(DOCS_WRITTEN, size), "the partition with holes is compacted");
            (size, before, chunk_ids(c, VectorTable::Docs, Some("b")))
        })
        .await;
        assert_eq!(before.len() as i64, chunks_for(2500, size));
        assert_eq!(after, before, "one empty slot fewer than a chunk of {size} moves nothing");
    }

    #[tokio::test]
    async fn the_memory_vectors_compact_too() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (before, after, kept) = on(&store, |c| {
            insert(c, VectorTable::Memories, "", 1..=4096);
            delete(c, VectorTable::Memories, (1..=3072).filter(|id| id % 4 != 0));
            let live = vectors(c, VectorTable::Memories);
            let before = chunk_count(c, VectorTable::Memories, None);
            compact_tables(c).unwrap();
            (before, chunk_count(c, VectorTable::Memories, None), vectors(c, VectorTable::Memories) == live)
        })
        .await;
        assert_eq!(before, 4);
        assert_eq!(after, 2, "1.792 live memories need two chunks");
        assert!(kept);
    }

    #[tokio::test]
    async fn compact_gives_the_holes_back_to_the_disk() {
        let dir = crate::test_dir::test_dir();
        crate::memory::store::db::seed_on_disk(dir.path(), None).await;
        let db = dir.path().join("memory.db");
        let read = |db: &std::path::Path| {
            let c = Connection::open(db).unwrap();
            let rows = (vectors(&c, VectorTable::Docs), vectors(&c, VectorTable::Memories));
            let text = |sql: &str| -> Vec<(i64, String)> {
                c.prepare(sql).unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
            };
            let memories = text("SELECT id, content FROM memory ORDER BY id");
            let passages = text("SELECT id, body FROM project_doc_chunk ORDER BY id");
            let found = |sql: &str| -> Vec<i64> {
                c.prepare(sql).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
            };
            let searches = (
                found("SELECT rowid FROM memory_fts WHERE memory_fts MATCH 'quokka' ORDER BY rank, rowid"),
                found("SELECT rowid FROM project_doc_fts WHERE project_doc_fts MATCH 'compaction' ORDER BY rank, rowid"),
            );
            (rows, memories, passages, searches)
        };
        {
            let mut c = Connection::open(&db).unwrap();
            let tx = c.transaction().unwrap();
            docs_with_holes(&tx);
            insert(&tx, VectorTable::Memories, "", 1..=3000);
            delete(&tx, VectorTable::Memories, (1..=3000).filter(|id| id % 2 == 0));
            for n in 0..200i64 {
                tx.execute(
                    "INSERT INTO memory (scope, agent_id, content, memory_type, tier, importance, created_at, \
                     last_modified_at, last_accessed_at, created_by_type, created_by_ref) \
                     VALUES ('agent', 'seed', ?1, 'semantic_fact', 1, 5.0, 0, 0, 0, 'agent', '')",
                    [format!("memory {n} about a quokka and chunk {}", n % 7)],
                )
                .unwrap();
                tx.execute(
                    "INSERT INTO project_doc_chunk (project_id, path, ordinal, breadcrumb, body) VALUES ('a', ?1, 0, '', ?2)",
                    rusqlite::params![format!("docs/{n}.md"), format!("passage {n} on compaction, part {}", n % 5)],
                )
                .unwrap();
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO project_doc_fts (rowid, text, project_id) VALUES (?1, ?2, 'a')",
                    rusqlite::params![id, format!("passage {n} on compaction, part {}", n % 5)],
                )
                .unwrap();
            }
            tx.commit().unwrap();
            // A reindex of every other passage, in transactions of its own,
            // as the docs index leaves its text index.
            for n in (0..200i64).step_by(2) {
                let id: i64 = c
                    .query_row("SELECT id FROM project_doc_chunk WHERE path = ?1", [format!("docs/{n}.md")], |r| r.get(0))
                    .unwrap();
                c.execute("DELETE FROM project_doc_fts WHERE rowid = ?1", [id]).unwrap();
                c.execute(
                    "INSERT INTO project_doc_fts (rowid, text, project_id) VALUES (?1, ?2, 'a')",
                    rusqlite::params![id, format!("passage {n} on compaction, part {}", n % 5)],
                )
                .unwrap();
            }
        }
        let before = read(&db);
        assert_eq!((before.1.len(), before.2.len()), (201, 200), "the seeded memory, and the memories and passages above");
        assert!(!before.3 .0.is_empty() && !before.3 .1.is_empty());
        let size_before = std::fs::metadata(&db).unwrap().len();

        let size = chunk_size(&Connection::open(&db).unwrap(), VectorTable::Docs);

        let moved = compact(dir.path()).unwrap();

        let docs = Compacted { chunks: holed_chunks(size) as usize, rows: rows_in_holed_chunks(size) as usize };
        assert_eq!(moved, Compacted { chunks: docs.chunks + 2, rows: docs.rows + 1024 });
        let size_after = std::fs::metadata(&db).unwrap().len();
        assert!(size_after + 2 * 1024 * 1536 < size_before, "{size_before} bytes before, {size_after} after");
        let wal = std::fs::metadata(dir.path().join("memory.db-wal")).map(|m| m.len()).unwrap_or(0);
        assert_eq!(wal, 0, "nothing left in the WAL");
        assert_eq!(read(&db), before);
    }

    #[tokio::test]
    async fn a_failed_move_leaves_the_chunk_as_it_was() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (failed, before, after) = on(&store, |c| {
            insert(c, VectorTable::Memories, "", 1..=3000);
            delete(c, VectorTable::Memories, (1..=3000).filter(|id| id % 2 == 0));
            let chunk = plan(c, VectorTable::Memories).unwrap()[0];
            let last: i64 = c
                .query_row("SELECT max(rowid) FROM memory_vectors_rowids WHERE chunk_id = ?1", [chunk], |r| r.get(0))
                .unwrap();
            // The insert of the chunk's last row fails, after every row of it
            // was deleted and the chunk freed.
            c.execute_batch(&format!(
                "CREATE TEMP TRIGGER cut BEFORE INSERT ON memory_vectors_rowids WHEN NEW.rowid = {last} \
                 BEGIN SELECT RAISE(ABORT, 'cut'); END"
            ))
            .unwrap();
            let state = |c: &Connection| (chunk_ids(c, VectorTable::Memories, None), vectors(c, VectorTable::Memories));
            let before = state(c);
            let failed = move_chunk(c, VectorTable::Memories, chunk).is_err();
            c.execute_batch("DROP TRIGGER cut").unwrap();
            (failed, before, state(c))
        })
        .await;
        assert!(failed, "the move was cut");
        assert_eq!(after, before);
    }

    #[tokio::test]
    async fn a_table_whose_chunks_lost_their_rowids_is_left_alone() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (planned, docs, size) = on(&store, |c| {
            insert(c, VectorTable::Memories, "", 1..=3000);
            delete(c, VectorTable::Memories, (1..=3000).filter(|id| id % 2 == 0));
            docs_with_holes(c);
            // sqlite-vec reads a chunk's vectors by the table's hidden rowid
            // and frees it by the `rowid` column; once they differ, a move
            // would free a blob it did not read.
            c.execute("UPDATE memory_vectors_vector_chunks00 SET rowid = rowid + 1000", []).unwrap();
            (plan(c, VectorTable::Memories).unwrap(), plan(c, VectorTable::Docs).unwrap(), chunk_size(c, VectorTable::Docs))
        })
        .await;
        assert_eq!(planned, Vec::<i64>::new());
        assert_eq!(docs.len() as i64, holed_chunks(size), "the other table is compacted as before");
    }

    #[tokio::test]
    async fn a_second_compaction_moves_nothing() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (first, second) = on(&store, |c| {
            docs_with_holes(c);
            insert(c, VectorTable::Memories, "", 1..=3000);
            delete(c, VectorTable::Memories, 1..=2000);
            (compact_tables(c).unwrap(), compact_tables(c).unwrap())
        })
        .await;
        assert!(first.rows > 0, "{first:?}");
        assert_eq!(second, Compacted::default());
    }
}
