//! Anti-corruption layer between the memory subsystem and the retrieval-
//! evaluation binary: an opaque store handle plus this module's OWN border
//! types, never the internal ones.
//!
//! Re-exporting the store's internal types directly was tried first and
//! rejected: the moment any of them crosses this boundary, the store's
//! entire method surface rides along with it — a publicly reachable type
//! drags every one of its public methods into scope, whether this module
//! calls them or not, and their own parameter types then have to widen too.
//! An internal refactor of the store must not be able to break this offline
//! tool, and this tool must not be able to reach store methods it has no
//! business calling. Wrapping the store in an opaque newtype and defining
//! `EvalScope`/`EvalHit` as this module's own shapes means the
//! tooling only ever depends on what is explicitly mapped here — nothing
//! more.
//!
//! Compiled only when the `eval` feature is enabled, so the shipped
//! application's public surface is unchanged by this module's existence.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusqlite::OptionalExtension;
use serde::Serialize;
use tokio::sync::mpsc::Sender;
use tokio::task::JoinHandle;

use crate::memory::domain::record::StoredType;
use crate::memory::retrieval::access::AccessTracker;
use crate::memory::store::backup::{check_restorable, known_migrations, open_for_probe, wal_with_commits, BackupError, SchemaPlan};
use crate::memory::upkeep::bootstrap::is_pooling_upgrade;
use crate::memory::store::db::{differing_fields, ContractStatus, EmbeddingIdentity, MemoryStore, StoredContract};
use crate::memory::embedding::chunker::token_splitter::TokenSplitter;
use crate::memory::embedding::embedder::{E5Embedder, Embedder, FakeEmbedder};

/// Re-exported so the `rag-eval` and `golden-mine` binaries can name a role
/// without reaching into the private `memory` module tree.
pub use crate::memory::embedding::embedder::EmbedRole;
use crate::memory::domain::events::{MemoryEvent, MemorySource};
use crate::memory::retrieval::language;
use crate::memory::projects::merge::{canonical, canonical_in};
use crate::memory::embedding::model_download;
use crate::memory::retrieval::pieces::read_links;
use crate::memory::project_docs;
use crate::memory::retrieval::prompt_builder::LAST_SESSION_SQL;
use crate::memory::projects::registry::{
    resolve_project, Refusal as ResolveRefusal, ResolveError as RegistryResolveError, ResolveOptions,
};
use crate::memory::retrieval::score::{ImportanceFactor, ScoringConfig};
use crate::memory::retrieval::search::{lexical_channel_only, search_all_memories_with_scoring, SearchScope};
use crate::memory::ingest::store_insert::{CreatedByType, MemoryType, NewMemoryRecord};
use crate::memory::store::store_lock::StoreHolder;
use crate::memory::ingest::worker::{memory_worker, resolve_tokenizer_and_chunker, ChunkOutcome, IngestRequest};
use crate::metrics::Recorder;
use crate::models::chat::Role;
use crate::runtime::{MemoryRuntime, INGEST_QUEUE_CAPACITY};

mod vector_memo;
pub use vector_memo::{EvalMemo, EvalMemoReport};

/// Opaque handle to a memory store. Every operation available on it is a
/// method below — the wrapped store itself is never reachable.
pub struct EvalStore(
    MemoryStore,
    /// The directory it was opened in, where `sharing.json` is read for a
    /// search.
    PathBuf,
);

/// The lexical-channel candidate budget the shipped application searches
/// with, read off the production default itself rather than restated.
///
/// `rag-eval` exists to measure the retrieval configuration users actually
/// run. A second, independently-edited copy of this number would let the two
/// drift apart silently, and every committed measurement would then describe
/// a configuration nobody ships — the failure mode is invisible precisely
/// because both numbers look deliberate.
pub fn production_lexical_budget() -> Option<usize> {
    SearchScope::all_default().lexical
}

/// The pieces of at most `max_tokens` the chunker cuts `text` into when no
/// tokenizer is loaded (four bytes per token). It is the coarsest count a
/// cap gives, so a text that reaches some number of pieces here reaches at
/// least as many with the real tokenizer, whose tokens average fewer bytes.
/// The cap is the caller's: a golden set sized against one must not change
/// when production splits at another.
pub fn fallback_pieces(text: &str, max_tokens: usize) -> Vec<String> {
    crate::memory::embedding::chunker::ChatChunker::from_tokenizer(None)
        .chunk(text, max_tokens)
        .into_iter()
        .map(|c| c.text)
        .collect()
}

/// The tokenizer `memory_fts` carries when nothing swaps it — the value the
/// migration itself writes. Named here so a run that never passed
/// `--fts-tokenizer` can still record which tokenizer produced its numbers,
/// instead of recording the absence of a flag.
pub const MIGRATION_FTS_TOKENIZER: &str = "unicode61 remove_diacritics 2";

/// Per-table result-pool sizes for a search call — this module's own copy of
/// the store's scope shape, so a change to the internal one cannot silently
/// change what this tool asks for.
#[derive(Debug, Clone, Copy)]
pub struct EvalScope {
    pub memory: Option<usize>,
    /// Candidate budget for the lexical (FTS5) channel — `None` keeps the
    /// channel off, same meaning as `SearchScope::lexical`. This module's own
    /// copy so a change to the internal field cannot silently change what
    /// this tool asks for, the same "mirror only what's used" discipline
    /// every other field on this struct already follows.
    pub lexical: Option<usize>,
}

impl EvalScope {
    /// The pools alone: the project and the reach are the search's, which
    /// [`EvalStore::search`] sets as the daemon does.
    fn into_search_scope(self) -> SearchScope {
        SearchScope {
            memory: self.memory,
            projects: None,
            lexical: self.lexical,
            reach: crate::memory::domain::sharing::Reach::Own,
        }
    }
}

/// This module's own copy of the scoring knobs `rag-eval`'s sweep varies —
/// everything else in `ScoringConfig` stays at `ScoringConfig::DEFAULT`, the
/// same "mirror only what's used" discipline [`EvalScope`] already follows
/// for `SearchScope` (which also carries a `project_id` this module never
/// sets). `Serialize` derives here, not on `ScoringConfig`: a scoring config
/// is only ever written out from this border copy, the same way `EvalScope`
/// rather than `SearchScope` would be if a report ever needed to record it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EvalScoringConfig {
    pub importance_base: f64,
    pub importance_divisor: f64,
    pub importance_clamp_lo: f64,
    pub importance_clamp_hi: f64,
    pub cosine_floor: Option<f64>,
    pub bm25_weight: f64,
    pub common_term_ratio: f64,
    pub stem_terms: bool,
}

impl EvalScoringConfig {
    pub(crate) fn into_scoring_config(self) -> ScoringConfig {
        ScoringConfig {
            importance: ImportanceFactor {
                base: self.importance_base,
                divisor: self.importance_divisor,
                clamp_lo: self.importance_clamp_lo,
                clamp_hi: self.importance_clamp_hi,
            },
            cosine_floor: self.cosine_floor,
            bm25_weight: self.bm25_weight,
            common_term_ratio: self.common_term_ratio,
            stem_terms: self.stem_terms,
            ..ScoringConfig::DEFAULT
        }
    }
}

impl EvalScoringConfig {
    /// Builds a sweep point whose importance range is derived through
    /// `ImportanceFactor::spanning`. Lives here, not in `main.rs`, because
    /// `ImportanceFactor` is `pub(crate)` inside this library — the binary
    /// crate can never name it directly, only cross the border through a
    /// method this mirror type exposes, the same anti-corruption discipline
    /// `into_scoring_config`/`into_search_scope` already follow.
    pub fn with_importance_span(mut self, min: f64, max: f64) -> Self {
        let f = ImportanceFactor::spanning(min, max);
        self.importance_base = f.base;
        self.importance_divisor = f.divisor;
        self.importance_clamp_lo = f.clamp_lo;
        self.importance_clamp_hi = f.clamp_hi;
        self
    }

    /// Sets the cosine re-scale floor for a sweep point.
    pub fn with_cosine_floor(mut self, floor: f64) -> Self {
        self.cosine_floor = Some(floor);
        self
    }

    /// Sets the share of relevance the normalized bm25 takes, for a sweep point.
    pub fn with_bm25_weight(mut self, weight: f64) -> Self {
        self.bm25_weight = weight;
        self
    }

    /// Sets the share of indexed rows past which a query term no longer
    /// proposes lexical candidates, for a sweep point.
    pub fn with_common_term_ratio(mut self, ratio: f64) -> Self {
        self.common_term_ratio = ratio;
        self
    }

    /// Sets whether each rare query term also brings its stems to the
    /// lexical channel, for a sweep point.
    pub fn with_stem_terms(mut self, stem_terms: bool) -> Self {
        self.stem_terms = stem_terms;
        self
    }
}

impl Default for EvalScoringConfig {
    fn default() -> Self {
        let imp = ScoringConfig::DEFAULT.importance;
        Self {
            importance_base: imp.base,
            importance_divisor: imp.divisor,
            importance_clamp_lo: imp.clamp_lo,
            importance_clamp_hi: imp.clamp_hi,
            cosine_floor: ScoringConfig::DEFAULT.cosine_floor,
            bm25_weight: ScoringConfig::DEFAULT.bm25_weight,
            common_term_ratio: ScoringConfig::DEFAULT.common_term_ratio,
            stem_terms: ScoringConfig::DEFAULT.stem_terms,
        }
    }
}

/// One ranked search result, translated out of the store's internal shape.
#[derive(Debug, Clone)]
pub struct EvalHit {
    pub id: i64,
    /// Carried through deliberately: the harness uses it to tell a row the
    /// KNN pool structurally excludes (tier <= 1 never reaches search) apart
    /// from one that was simply outranked.
    pub tier: i64,
    pub score: f64,
    pub distance: f64,
    pub memory_type: String,
    /// It holds every identifier of the query.
    pub exact: bool,
}

/// What the `memory` KNN of a search asked for and handed to the ranking,
/// before the collapse to one hit per save and the cut.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalPool {
    pub requested: usize,
    pub rows: usize,
    pub saves: usize,
    pub passes: usize,
    /// The eligible rows, counted up to the window when the first one came
    /// back short; none when it came back full.
    pub eligible: Option<usize>,
    pub ids: Vec<i64>,
}

/// A search's hits, best first, and its `memory` pool.
#[derive(Debug, Clone)]
pub struct EvalSearch {
    pub hits: Vec<EvalHit>,
    pub pool: EvalPool,
}

/// The cosine a search reads from the L2 distance of two unit vectors, the
/// function the score itself uses, so a measurement never reads a copy.
pub fn cosine_from_distance(distance: f64) -> f64 {
    crate::memory::retrieval::score::cosine_from_l2_unit(distance)
}

/// Errors surfaced by [`EvalStore`]. Its own type rather than a re-export of
/// the store's internal error enums: those are shaped around the production
/// insert/search call sites, and a variant added there for a case this tool
/// can never hit would otherwise force an unrelated match arm here.
#[derive(Debug, thiserror::Error)]
pub enum EvalError {
    #[error("failed to open the store: {0}")]
    Open(String),
    #[error("insert failed: {0}")]
    Insert(String),
    #[error("search failed: {0}")]
    Search(String),
    #[error("unknown memory_type: {0}")]
    UnknownMemoryType(String),
    #[error("invalid topic_key: {0}")]
    TopicKey(String),
    #[error("embedding failed: {0}")]
    Embed(String),
    #[error("model load failed: {0}")]
    ModelLoad(String),
    #[error("unrecognized FTS5 tokenizer '{0}'; allowed: 'unicode61 remove_diacritics 2', 'trigram'")]
    UnknownTokenizer(String),
    #[error("failed to recreate memory_fts: {0}")]
    RecreateFts(String),
    #[error("failed to read the store: {0}")]
    Read(String),
    #[error("cannot split the doc {0}")]
    Doc(String),
    #[error("failed to close the store: {0}")]
    Close(String),
    #[error("cannot measure over the snapshot: {0}")]
    Background(#[from] BackgroundRefusal),
}

/// Tokenizer strings [`EvalStore::recreate_fts_with_tokenizer`] accepts — an
/// allowlist, never interpolation of caller text into DDL. This is also what
/// keeps the `sqlite_master` byte-diff guard test finite: every tokenizer
/// this binary can ever request is enumerated here, not typed at a call site.
const ALLOWED_FTS_TOKENIZERS: &[&str] = &[MIGRATION_FTS_TOKENIZER, "trigram"];

/// The `memory_fts` virtual table's CREATE statement, character-for-character
/// identical to `migrations/V8__memory_fts.sql`'s own CREATE VIRTUAL TABLE
/// statement except for the `tokenize=` value. That exactness is not
/// cosmetic: SQLite stores a virtual table's `sqlite_master.sql` verbatim as
/// submitted, so this is what makes the guard test's byte-diff meaningful —
/// any other formatting divergence here would show up as a spurious
/// difference that has nothing to do with the tokenizer.
const FTS_CREATE_SQL_TEMPLATE: &str = "CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(\n    content,\n    agent_id UNINDEXED,\n    project_id UNINDEXED,\n    memory_type UNINDEXED,\n    content='memory',\n    content_rowid='id',\n    tokenize='__TOKENIZER__'\n)";

impl EvalStore {
    /// Opens (creating if absent) a store rooted at `base_dir`, migrations
    /// included — the same path production startup takes.
    pub async fn open(base_dir: &Path) -> Result<Self, EvalError> {
        MemoryStore::open(base_dir, StoreHolder::Eval)
            .await
            .map(|store| EvalStore(store, base_dir.to_path_buf()))
            .map_err(|e| EvalError::Open(e.to_string()))
    }

    /// Inserts one row plus its embedding atomically, the same path
    /// production ingest uses. `memory_type` is the on-disk spelling
    /// (`"chat_message"`, `"user_preference"`, …); an unrecognized value is
    /// an error rather than a silent fallback, because a typo'd golden-set
    /// row must not seed a row the tier gate never meant to accept.
    /// `age_ms` backdates the row from now, so a set can say which of two
    /// rows is older without pinning a date that ages with the set.
    pub async fn insert(
        &self,
        agent_id: &str,
        content: &str,
        memory_type: &str,
        importance: f64,
        embedding: Vec<f32>,
        age_ms: u64,
    ) -> Result<i64, EvalError> {
        let memory_type = parse_memory_type(memory_type)?;
        let created_at_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
            .saturating_sub(age_ms);
        let record = NewMemoryRecord {
            scope: "agent",
            agent_id: Some(agent_id.to_string()),
            project_id: None,
            content: content.to_string(),
            memory_type,
            source: MemorySource::Chat,
            created_by_type: CreatedByType::System,
            created_by_ref: "rag-eval".to_string(),
            importance,
            created_at_ms,
            candidates: Vec::new(),
            derived_from: Vec::new(),
            topic_key: None,
            source_session_id: None,
        };
        self.0
            .insert_memory_with_vector(record, embedding)
            .await
            .map_err(|e| EvalError::Insert(e.to_string()))
    }

    /// KNN search across all three tables, translated into this module's own
    /// hit shape. `query_text` is the lexical half of the question — fed
    /// through untouched to `search_all_memories_with_scoring`, mirroring
    /// production's own `embedding`/`query_text` pairing (`search.rs`).
    ///
    /// The scope is the daemon's: `agent_id` reaches what the sharing policy
    /// of the store's directory lets it (every agent without one), and
    /// `project`, followed past its merges, reads its own rows, the rows
    /// without one and every `user_preference`. One agent's corpus without a
    /// project ranks as it did under the agent's own reach.
    #[expect(clippy::too_many_arguments, reason = "the parameters have no type that groups them; adding one is a refactor of its own")]
    pub async fn search(
        &self,
        embedding: &[f32],
        agent_id: &str,
        scope: EvalScope,
        project: Option<&str>,
        k_final: usize,
        scoring: EvalScoringConfig,
        query_text: Option<&str>,
    ) -> Result<EvalSearch, EvalError> {
        let project = match project {
            Some(id) => Some(canonical(&self.0, id).await.map_err(|e| EvalError::Search(e.to_string()))?),
            None => None,
        };
        let scope = scope
            .into_search_scope()
            .with_project(project.as_deref())
            .with_reach(crate::memory::domain::sharing::reader_from(Some(&self.1), agent_id).reach);
        let (hits, pool) = search_all_memories_with_scoring(
            &self.0,
            embedding,
            query_text,
            agent_id,
            scope,
            k_final,
            &scoring.into_scoring_config(),
        )
        .await
        .map_err(|e| EvalError::Search(e.to_string()))?;

        Ok(EvalSearch {
            hits: hits
                .into_iter()
                .map(|h| EvalHit {
                    id: h.id,
                    tier: h.tier,
                    score: h.score,
                    distance: h.distance,
                    memory_type: h.memory_type.to_string(),
                    exact: h.exact,
                })
                .collect(),
            pool: EvalPool {
                requested: pool.requested,
                rows: pool.rows,
                saves: pool.saves,
                passes: pool.passes,
                eligible: pool.eligible,
                ids: pool.ids,
            },
        })
    }

    /// `last_accessed_at` of each of the `memory` rows `ids` that exists, in
    /// the order of `ids`: the instant the decay of a hit is measured from.
    pub async fn last_accessed(&self, ids: Vec<i64>) -> Result<Vec<(i64, i64)>, EvalError> {
        self.0
            .conn
            .call(move |c| -> rusqlite::Result<Vec<(i64, i64)>> {
                let mut stmt = c.prepare_cached("SELECT last_accessed_at FROM memory WHERE id = ?1")?;
                let mut out = Vec::with_capacity(ids.len());
                for id in ids {
                    if let Some(at) = stmt.query_row([id], |r| r.get::<_, i64>(0)).optional()? {
                        out.push((id, at));
                    }
                }
                Ok(out)
            })
            .await
            .map_err(|e| EvalError::Read(e.to_string()))
    }

    /// What the live rows of the store are, in counts and names.
    pub async fn composition(&self) -> Result<EvalComposition, EvalError> {
        self.0.conn.call(|c| composition_in(c)).await.map_err(|e| EvalError::Read(e.to_string()))
    }

    /// Of the rows `seeded`, those whose text a live row outside them also
    /// holds, by `content_hash`.
    pub async fn twins(&self, seeded: Vec<i64>) -> Result<Vec<i64>, EvalError> {
        let seeded = serde_json::to_string(&seeded).map_err(|e| EvalError::Read(e.to_string()))?;
        self.0
            .conn
            .call(move |c| -> rusqlite::Result<Vec<i64>> {
                let mut stmt = c.prepare(
                    "SELECT DISTINCT a.id FROM memory a JOIN memory b ON b.content_hash = a.content_hash \
                     WHERE a.id IN (SELECT value FROM json_each(?1)) \
                       AND b.id NOT IN (SELECT value FROM json_each(?1)) \
                       AND b.deleted_at IS NULL AND b.status IN ('active', 'disputed') \
                     ORDER BY a.id",
                )?;
                let ids = stmt.query_map([&seeded], |r| r.get(0))?.collect();
                ids
            })
            .await
            .map_err(|e| EvalError::Read(e.to_string()))
    }

    /// Closes the store and returns once its connection let the files go:
    /// dropping it only signals the connection's thread, and on Windows a
    /// file still open cannot be deleted.
    pub async fn close(self) -> Result<(), EvalError> {
        self.0.conn.clone().close().await.map_err(|e| EvalError::Close(e.to_string()))
    }

    /// The project and the expected saves of each case in this store, read
    /// once before anything is measured.
    pub async fn resolve_cases(&self, cases: &[EvalCaseRef]) -> Result<Vec<EvalResolved>, EvalResolveError> {
        resolve_cases_in(&self.0, cases).await
    }

    /// Row ids for `query_text` ranked by the lexical channel alone (bm25 over
    /// `memory_fts`), never consulting a vector, with the query's common terms
    /// left out past `common_term_ratio` and, with `stem_terms`, each rare
    /// term's stems searched as prefixes. Empty when no row matches.
    pub async fn lexical_search(
        &self,
        query_text: &str,
        agent_id: &str,
        k: usize,
        common_term_ratio: f64,
        stem_terms: bool,
    ) -> Vec<i64> {
        lexical_channel_only(&self.0, query_text, agent_id, k, common_term_ratio, stem_terms).await
    }

    /// Drops and recreates `memory_fts` with a different tokenizer. Eval-only
    /// — no production call site ever needs to swap a live index's
    /// tokenizer, which is why this lives beside `search`/`insert` rather
    /// than on `MemoryStore` itself.
    ///
    /// Issues no backfill statement. This is called from `seed()`, before
    /// the insert loop, so the `AFTER INSERT` trigger — which survives the
    /// `DROP TABLE`, since it names `memory_fts` but lives on `memory` —
    /// indexes every row as it lands. Duplicating the migration's backfill
    /// `INSERT..SELECT` here would be a second copy of it to keep in sync.
    pub async fn recreate_fts_with_tokenizer(&self, tokenizer: &str) -> Result<(), EvalError> {
        if !ALLOWED_FTS_TOKENIZERS.contains(&tokenizer) {
            return Err(EvalError::UnknownTokenizer(tokenizer.to_string()));
        }
        let create_sql = FTS_CREATE_SQL_TEMPLATE.replace("__TOKENIZER__", tokenizer);
        self.0
            .conn
            .call(move |c| -> rusqlite::Result<()> {
                c.execute("DROP TABLE memory_fts", [])?;
                c.execute(&create_sql, [])?;
                Ok(())
            })
            .await
            .map_err(|e| EvalError::RecreateFts(e.to_string()))
    }

    /// The exact `sqlite_master.sql` text for `memory_fts` — used only by the
    /// tokenizer-swap guard test to compare a migrated table's stored CREATE
    /// statement against a rebuilt one, byte for byte.
    #[cfg(test)]
    async fn fts_schema_sql(&self) -> String {
        self.0
            .conn
            .call(|c| {
                c.query_row(
                    "SELECT sql FROM sqlite_master WHERE name = 'memory_fts'",
                    [],
                    |r| r.get::<_, String>(0),
                )
            })
            .await
            .expect("memory_fts must exist in sqlite_master")
    }
}

fn parse_memory_type(raw: &str) -> Result<MemoryType, EvalError> {
    match raw {
        "chat_message" => Ok(MemoryType::ChatMessage),
        "tool_error" => Ok(MemoryType::ToolError),
        "code_block" => Ok(MemoryType::CodeBlock),
        "session_summary" => Ok(MemoryType::SessionSummary),
        "user_preference" => Ok(MemoryType::UserPreference),
        "architectural_decision" => Ok(MemoryType::ArchitecturalDecision),
        "semantic_fact" => Ok(MemoryType::SemanticFact),
        other => Err(EvalError::UnknownMemoryType(other.to_string())),
    }
}

/// Opaque handle to whichever embedder is backing a run. Same wrapper
/// discipline as [`EvalStore`]: the concrete implementation is boxed behind
/// this module's own type, so neither the `Embedder` trait nor either of its
/// implementations is ever named outside this file.
pub struct EvalEmbedder {
    inner: Arc<dyn Embedder>,
    metrics: Arc<Recorder>,
}

impl EvalEmbedder {
    fn of(inner: Arc<dyn Embedder>, metrics: Arc<Recorder>) -> Self {
        EvalEmbedder { inner, metrics }
    }

    /// A deterministic double: the same text always yields the same vector,
    /// with no model to load and no network involved. Its vectors are NOT
    /// L2-normalized (`‖v‖ ≈ 11.3` rather than 1.0), so distances measured
    /// against it are not on the same scale as distances measured against
    /// the real model — a run against this embedder validates plumbing and
    /// metric code, not retrieval quality.
    pub fn fake() -> Self {
        EvalEmbedder::of(Arc::new(FakeEmbedder::default()), Arc::default())
    }

    /// Loads the real embedding model rooted at `base_dir`, downloading it
    /// first if it is not already cached. See [`model_is_cached`] to check
    /// readiness without paying for a download.
    pub async fn real(base_dir: &Path) -> Result<Self, EvalError> {
        let files = model_download::ensure_model(base_dir, None, &model_download::CacheLock::new())
            .await
            .map_err(|e| EvalError::ModelLoad(e.to_string()))?;
        // The evaluation tools are not the daemon: they parse their own copy.
        let tokenizer = model_download::parse_verified_tokenizer(&files.tokenizer.tokenizer_file)
            .map_err(EvalError::ModelLoad)?;
        let metrics = Arc::<Recorder>::default();
        let inner = E5Embedder::from_parts(&files.onnx, Arc::new(tokenizer), &files.tokenizer, metrics.clone())
            .map_err(|e| EvalError::ModelLoad(e.to_string()))?;
        Ok(EvalEmbedder::of(Arc::new(inner), metrics))
    }

    pub async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, EvalError> {
        self.inner
            .embed_with_role(text, role)
            .await
            .map_err(|e| EvalError::Embed(e.to_string()))
    }

    /// One vector per text, in input order, through the embedder's batch path:
    /// a real model cuts the texts into the batches production cuts.
    pub async fn embed_batch(&self, texts: &[String], role: EmbedRole) -> Result<Vec<Vec<f32>>, EvalError> {
        self.inner
            .embed_batch(texts, role)
            .await
            .map_err(|e| EvalError::Embed(e.to_string()))
    }

    pub fn dimensions(&self) -> usize {
        self.inner.dimensions()
    }

    pub fn model_id(&self) -> &str {
        self.inner.model_id()
    }

    pub fn query_prefix(&self) -> &str {
        self.inner.query_prefix()
    }

    pub fn passage_prefix(&self) -> &str {
        self.inner.passage_prefix()
    }

    /// The tokens, padding included, that the session has run over for
    /// passages since this handle was made. The recorder stays a private
    /// field so a caller can read this one number and nothing else of it.
    pub fn passage_tokens_ran(&self) -> f64 {
        self.metrics
            .minute()
            .gauges
            .iter()
            .filter(|(key, _)| key.name == "embedder.batch_tokens" && key.label_pairs().contains(&("role", "passage")))
            .map(|(_, gauge)| gauge.sum)
            .sum()
    }
}

/// What decides which kernels ONNX Runtime picks, so whether another machine
/// can be expected to give the same bits. The system counts too: ONNX Runtime
/// is built apart for each one, and on Linux a CPU with the same features as
/// the Windows one that made a fixture moved the last bits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct EvalCpu {
    pub os: String,
    pub arch: String,
    pub avx2: bool,
    pub avx512f: bool,
    pub fma: bool,
}

impl EvalCpu {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    pub fn this() -> Self {
        EvalCpu {
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            avx2: is_x86_feature_detected!("avx2"),
            avx512f: is_x86_feature_detected!("avx512f"),
            fma: is_x86_feature_detected!("fma"),
        }
    }

    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    pub fn this() -> Self {
        EvalCpu {
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            avx2: false,
            avx512f: false,
            fma: false,
        }
    }
}

/// The intra-op threads the embedding session is built with.
pub fn session_threads() -> usize {
    crate::memory::embedding::embedder::session_threads()
}

/// One save for [`EvalIngest::save`].
pub struct EvalSave<'a> {
    pub agent_id: &'a str,
    pub project_id: Option<&'a str>,
    pub content: &'a str,
    pub memory_type: &'a str,
    pub importance: f64,
    pub topic_key: Option<&'a str>,
}

/// What a save did, as the daemon would answer it.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalSaved {
    /// Every row of the save, in order, with whether it was inserted rather
    /// than absorbed into an existing one.
    pub rows: Vec<(i64, bool)>,
    pub related: Vec<EvalCandidate>,
    /// The rows of the save's topic key it superseded.
    pub replaced: Vec<i64>,
}

/// An earlier row the detector paired with a save.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalCandidate {
    pub id: i64,
    pub distance: f64,
    /// Put to the user rather than only to the agent.
    pub escalated: bool,
}

/// The event an explicit save enters the worker as, `age_ms` before now: the
/// worker stores a save at the instant of its event.
fn explicit_event(
    agent_id: &str,
    project_id: Option<&str>,
    content: &str,
    memory_type: &str,
    importance: f64,
    topic_key: Option<&str>,
    age_ms: u64,
) -> MemoryEvent {
    let timestamp_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
        .saturating_sub(age_ms);
    MemoryEvent {
        agent_id: agent_id.to_string(),
        project_id: project_id.map(str::to_string),
        role: Role::User,
        content: content.to_string(),
        is_error: None,
        source: MemorySource::Explicit,
        timestamp_ms,
        memory_type: Some(StoredType::read(memory_type)),
        importance: Some(importance),
        derived_from: Vec::new(),
        topic_key: topic_key.map(str::to_string),
        // Sealed as every save was before provenance, so what the
        // agent view reads matches the recorded baselines.
        user_stated: true,
        session_id: None,
    }
}

/// The production ingest pipeline running over an isolated store, for
/// measuring what an agent actually sees after a save — chunking, the dedup
/// gate, contradiction detection and tiering all included, none of which the
/// direct [`EvalStore::insert`] path goes through.
///
/// Events enter exactly as the daemon's `save_memory` handler queues them
/// (`MemorySource::Explicit`, user role), and the same `memory_worker`
/// drains them.
pub struct EvalIngest {
    tx: Sender<IngestRequest>,
    worker: JoinHandle<Vec<MemoryEvent>>,
    runtime: MemoryRuntime,
}

impl EvalIngest {
    /// Opens a store rooted at `base_dir` and starts the ingest worker on it.
    /// `tokenizer_dir` is where the worker looks for `tokenizer.json`: the
    /// profile directory under `--real`, so chunk boundaries match the ones a
    /// real daemon cuts, and any directory without one under `--fake`, which
    /// leaves the worker on its byte-splitting fallback.
    pub async fn open(
        base_dir: &Path,
        embedder: &EvalEmbedder,
        tokenizer_dir: &Path,
    ) -> Result<Self, EvalError> {
        let (mut runtime, _) = MemoryRuntime::open(base_dir.to_path_buf(), StoreHolder::Eval)
            .await
            .map_err(|e| EvalError::Open(e.to_string()))?;
        let _ = runtime.embedder.set(embedder.inner.clone());
        // Written as the daemon writes it when its model loads, so a store
        // made here serves as a snapshot; one of another model is refused.
        // A refusal closes the store first: the runtime's workers hold it open
        // until the process ends otherwise.
        let refusal = match runtime.store.ensure_embedding_contract(EmbeddingIdentity::of(embedder.inner.as_ref())).await {
            Err(e) => Some(EvalError::Open(e.to_string())),
            Ok(ContractStatus::Mismatch { stored, actual }) => Some(EvalError::Open(format!(
                "its vectors are of another model ({})",
                differing_fields(&stored, &actual).join("; ")
            ))),
            Ok(_) => None,
        };
        if let Some(refusal) = refusal {
            // The answer is the error below, whatever the close says.
            let _ = runtime.close().await;
            return Err(refusal);
        }
        runtime.access_tracker = Arc::new(AccessTracker::inert());

        let (tx, rx) = tokio::sync::mpsc::channel(INGEST_QUEUE_CAPACITY);
        let chat_chunker = resolve_tokenizer_and_chunker(tokenizer_dir, &runtime.tokenizer, model_download::load_tokenizer);
        let worker = tokio::spawn(memory_worker(
            rx,
            tokio::sync::watch::channel(None).1,
            crate::memory::ingest::worker::Replay::none(),
            runtime.store.clone(),
            runtime.embedder.clone(),
            chat_chunker,
            Some(runtime.base_dir.clone()),
        ));

        Ok(Self { tx, worker, runtime })
    }

    /// Queues one explicit save. `memory_type` is validated here, up front: the
    /// worker would quietly fall back to `semantic_fact` for a typo, and a
    /// golden-set row must not be measured as something it never declared.
    ///
    /// Waits for room when the queue is full: a measurement loads its whole
    /// set before reading, and refusing a row would measure a smaller set.
    /// `age_ms` backdates the save from now, as [`EvalStore::insert`] does.
    pub async fn send(
        &self,
        agent_id: &str,
        content: &str,
        memory_type: &str,
        importance: f64,
        age_ms: u64,
    ) -> Result<(), EvalError> {
        parse_memory_type(memory_type)?;
        self.tx
            .send(explicit_event(agent_id, None, content, memory_type, importance, None, age_ms).into())
            .await
            .map_err(|_| EvalError::Insert("the ingest worker has stopped".to_string()))
    }

    /// Stores one explicit save under the project and topic key it names and
    /// waits for the report the daemon would answer it with: the rows it
    /// wrote, the earlier rows the detector paired it with and the rows of its
    /// key it replaced. Type and key are validated first, as the daemon does
    /// before its outbox.
    pub async fn save(&self, save: EvalSave<'_>) -> Result<EvalSaved, EvalError> {
        parse_memory_type(save.memory_type)?;
        if let Some(key) = save.topic_key {
            crate::memory::revision::topic::validate_topic_key(key).map_err(|e| EvalError::TopicKey(e.to_string()))?;
        }
        let (reply, report) = tokio::sync::oneshot::channel();
        let event = explicit_event(
            save.agent_id,
            save.project_id,
            save.content,
            save.memory_type,
            save.importance,
            save.topic_key,
            0,
        );
        self.tx
            .send(IngestRequest { event, reply: Some(reply), outbox: None })
            .await
            .map_err(|_| EvalError::Insert("the ingest worker has stopped".to_string()))?;
        let report = report
            .await
            .map_err(|_| EvalError::Insert("the ingest worker dropped the report".to_string()))?;
        if let Some(failure) = report.failure {
            return Err(EvalError::Insert(failure.to_string()));
        }
        Ok(EvalSaved {
            rows: report.memories.iter().map(|m| (m.id, m.outcome == ChunkOutcome::Inserted)).collect(),
            related: report
                .related
                .iter()
                .map(|c| EvalCandidate { id: c.id, distance: c.distance, escalated: c.escalated })
                .collect(),
            replaced: report.replaced.iter().map(|r| r.id).collect(),
        })
    }

    /// [`EvalStore::resolve_cases`] over this store.
    pub async fn resolve_cases(&self, cases: &[EvalCaseRef]) -> Result<Vec<EvalResolved>, EvalResolveError> {
        resolve_cases_in(&self.runtime.store, cases).await
    }

    /// [`EvalStore::composition`] over this store.
    pub async fn composition(&self) -> Result<EvalComposition, EvalError> {
        self.runtime.store.conn.call(|c| composition_in(c)).await.map_err(|e| EvalError::Read(e.to_string()))
    }

    /// The positions in `texts` of those a live row already holds, hashed as a
    /// save of each would hash it: asked before a corpus goes in, the texts
    /// the ingest would merge into a row that was there.
    pub async fn holding(&self, texts: Vec<String>) -> Result<Vec<usize>, EvalError> {
        let hashes: Vec<String> = texts
            .iter()
            .map(|t| crate::memory::store::dedup::content_hash(&crate::memory::domain::redact::redact(t).text))
            .collect();
        self.runtime
            .store
            .conn
            .call(move |c| -> rusqlite::Result<Vec<usize>> {
                let mut stmt = c.prepare(
                    "SELECT EXISTS (SELECT 1 FROM memory WHERE content_hash = ?1 \
                     AND deleted_at IS NULL AND status IN ('active', 'disputed'))",
                )?;
                let mut held = Vec::new();
                for (i, hash) in hashes.iter().enumerate() {
                    if stmt.query_row([hash], |r| r.get::<_, bool>(0))? {
                        held.push(i);
                    }
                }
                Ok(held)
            })
            .await
            .map_err(|e| EvalError::Read(e.to_string()))
    }

    /// Closes the queue and waits for the worker to finish it. The worker only
    /// ends once every sender is gone, so this is the one "everything queued
    /// is now stored" signal the pipeline has.
    ///
    /// Hands back the runtime the daemon's router is built around. Its access
    /// tracker is inert: retrieval during a measurement must not bump
    /// `access_count` or promote tiers, or each query would be answered from a
    /// store the previous query had already changed.
    pub async fn finish(self) -> Result<MemoryRuntime, EvalError> {
        let Self { tx, worker, runtime } = self;
        drop(tx);
        if let Err(e) = worker.await {
            // The answer is the error below, whatever the close says.
            let _ = runtime.close().await;
            return Err(EvalError::Insert(format!("the ingest worker failed: {e}")));
        }
        Ok(runtime)
    }

    /// Stops the worker and closes the store, for a run that ends before
    /// [`finish`](Self::finish) hands the runtime on: dropping it only signals
    /// the connection's thread, and on Windows a file still open cannot be
    /// deleted.
    pub async fn close(self) {
        if let Ok(runtime) = self.finish().await {
            // The caller is already answering with its own error.
            let _ = runtime.close().await;
        }
    }
}

/// One pair the contradiction detector wrote, as `conflict-eval` reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalConflictPair {
    pub new_id: i64,
    pub old_id: i64,
    pub distance: Option<f64>,
    /// Put to the user rather than only to the agent.
    pub escalated: bool,
}

/// Every pair in `runtime`'s store, in id order.
pub async fn conflict_pairs(runtime: &MemoryRuntime) -> Result<Vec<EvalConflictPair>, EvalError> {
    runtime
        .store
        .conn
        .call(|c| {
            let mut stmt =
                c.prepare("SELECT new_id, old_id, distance, state FROM memory_conflict ORDER BY new_id, old_id")?;
            let pairs = stmt
                .query_map([], |r| {
                    Ok(EvalConflictPair {
                        new_id: r.get(0)?,
                        old_id: r.get(1)?,
                        distance: r.get(2)?,
                        escalated: r.get::<_, String>(3)? == "escalated",
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(pairs)
        })
        .await
        .map_err(|e: tokio_rusqlite::Error| EvalError::Search(e.to_string()))
}

/// The distance of each stored vector in `from` to each in `to`, as
/// `(from, to, distance)`. The scalar `vec_distance_l2` gives the values the
/// KNN reports for the same pair, which no KNN can be asked for a named row
/// outside its pool. A row without a vector (deleted ones lose theirs) is left
/// out.
pub async fn row_distances(
    runtime: &MemoryRuntime,
    from: &[i64],
    to: &[i64],
) -> Result<Vec<(i64, i64, f64)>, EvalError> {
    let (from, to) = (from.to_vec(), to.to_vec());
    runtime
        .store
        .conn
        .call(move |c| -> rusqlite::Result<Vec<(i64, i64, f64)>> {
            let mut vector = c.prepare("SELECT embedding FROM memory_vectors WHERE rowid = ?1")?;
            let mut load = |ids: &[i64]| -> rusqlite::Result<Vec<(i64, Vec<u8>)>> {
                let mut found = Vec::new();
                for &id in ids {
                    let mut rows = vector.query([id])?;
                    if let Some(row) = rows.next()? {
                        found.push((id, row.get(0)?));
                    }
                }
                Ok(found)
            };
            let (from, to) = (load(&from)?, load(&to)?);
            let mut distance = c.prepare("SELECT vec_distance_l2(?1, ?2)")?;
            let mut out = Vec::with_capacity(from.len() * to.len());
            for (a, va) in &from {
                for (b, vb) in &to {
                    out.push((*a, *b, distance.query_row(rusqlite::params![va, vb], |r| r.get(0))?));
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e: tokio_rusqlite::Error| EvalError::Search(e.to_string()))
}

/// Removes the vector of every `superseded` row and returns how many it
/// removed. vec0 cuts its window before the status filter, so those vectors
/// take places a live row could have had; without them the window holds what
/// a filter inside the scan would leave. The rows, their text index and their
/// links stay.
pub async fn drop_superseded_vectors(runtime: &MemoryRuntime) -> Result<usize, EvalError> {
    runtime
        .store
        .conn
        .call(|c| -> rusqlite::Result<usize> {
            let tx = c.transaction()?;
            let ids: Vec<i64> = tx
                .prepare("SELECT id FROM memory WHERE status = 'superseded'")?
                .query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let mut dropped = 0;
            {
                let mut delete = tx.prepare(crate::memory::upkeep::admin::DELETE_VEC_MEMORY)?;
                for id in ids {
                    dropped += delete.execute([id])?;
                }
            }
            tx.commit()?;
            Ok(dropped)
        })
        .await
        .map_err(|e: tokio_rusqlite::Error| EvalError::Search(e.to_string()))
}

/// Takes every `superseded` row out of `memory_fts` and returns how many it
/// took. bm25 weighs a term by how many indexed rows hold it, and those rows
/// stay indexed until they are deleted, so they change which live rows the
/// lexical channel proposes. Uses the `'delete'` command of the table's own
/// triggers (`V8__memory_fts.sql`). Run it once per store, and delete none of
/// those rows afterwards: their trigger would take them out a second time.
pub async fn drop_superseded_text(runtime: &MemoryRuntime) -> Result<usize, EvalError> {
    runtime
        .store
        .conn
        .call(|c| -> rusqlite::Result<usize> {
            let tx = c.transaction()?;
            let superseded: usize = tx.query_row(
                "SELECT COUNT(*) FROM memory WHERE status = 'superseded' AND deleted_at IS NULL",
                [],
                |r| r.get(0),
            )?;
            tx.execute(
                "INSERT INTO memory_fts(memory_fts, rowid, content, agent_id, project_id, memory_type)
                 SELECT 'delete', id, content, agent_id, project_id, memory_type
                 FROM memory WHERE status = 'superseded' AND deleted_at IS NULL",
                [],
            )?;
            tx.commit()?;
            Ok(superseded)
        })
        .await
        .map_err(|e: tokio_rusqlite::Error| EvalError::Search(e.to_string()))
}

/// Joins the pieces of one save into its text the way `read_memory` does.
pub fn join_pieces(pieces: &[&str]) -> String {
    crate::memory::retrieval::pieces::join_pieces(pieces)
}

/// The tier a row inserted at tier 3 earns from its importance, accesses and
/// type, the promotion the store applies: a seeded row lands where the store
/// would have put it.
pub fn earned_tier(importance: f64, access_count: i64, memory_type: &str) -> i64 {
    crate::memory::store::tier::compute_tier(3, importance, access_count, MemoryType::from_db_str(memory_type))
}

/// Whether a memory type asserts something the detector can pair; a name that
/// is no memory type does not.
pub fn is_claim_type(memory_type: &str) -> bool {
    parse_memory_type(memory_type).is_ok_and(|t| t.is_claim_bearing())
}

/// The detector's band, `[NEAR_DUPLICATE_FLOOR, CONTRADICTION_THRESHOLD)`:
/// re-exported so a measurement reads the shipped numbers, not copies.
pub const NEAR_DUPLICATE_FLOOR: f32 = crate::memory::revision::contradiction::NEAR_DUPLICATE_FLOOR;
pub const CONTRADICTION_THRESHOLD: f32 = crate::memory::revision::contradiction::CONTRADICTION_THRESHOLD;

/// The most texts one inference run embeds: a doc's passages are embedded in
/// runs of this many, each padded to its longest.
pub const EMBED_BATCH: usize = crate::memory::embedding::embedder::EMBED_BATCH;

/// The indices of `tokens` from the largest count to the smallest, equal
/// counts in the order they came: the order an import embeds its rows in.
pub fn longest_first(tokens: &[usize]) -> Vec<usize> {
    crate::memory::embedding::embedder::longest_first(tokens)
}

/// The token window the live embedder truncates to — re-exported so the eval
/// binary's `--follow-up` budget reads the exact same number production's
/// embedder enforces, rather than a second copy that could drift from it.
pub const EMBED_MAX_TOKENS: usize = crate::memory::embedding::embedder::EMBED_MAX_TOKENS;
/// Special-token headroom the query-context budget reserves — see
/// `EMBED_MAX_TOKENS`'s doc comment for why this is a re-export, not a copy.
pub const SPECIAL_TOKEN_RESERVE: usize = crate::memory::embedding::embedder::SPECIAL_TOKEN_RESERVE;

/// Delegates to `memory::query_context::compose_query_context` — one source
/// of truth for both production and this harness, so the `--follow-up`
/// treatment arm composes its query exactly the way production does, never a
/// reimplementation that could quietly diverge from it.
pub fn compose_query_context(
    current: &str,
    prior_turns_newest_first: &[String],
    budget_tokens: usize,
    count_tokens: &dyn Fn(&str) -> usize,
) -> String {
    crate::memory::retrieval::query_context::compose_query_context(
        current,
        prior_turns_newest_first,
        budget_tokens,
        count_tokens,
    )
}

/// Delegates to `memory::query_context::query_budget_tokens` — same
/// one-source-of-truth reasoning as [`compose_query_context`].
pub fn query_budget_tokens(max_tokens: usize, reserve: usize, prefix_tokens: usize) -> usize {
    crate::memory::retrieval::query_context::query_budget_tokens(max_tokens, reserve, prefix_tokens)
}

/// A token counter for the eval binary's own query-context composition —
/// the same role the counter closure plays inside `compute_memory_prefix` in
/// production, wrapped in a named type so callers outside this module never
/// need to name `tokenizers::Tokenizer` directly (this module's whole reason
/// to exist — see the module doc comment).
pub struct EvalTokenCounter(EvalTokenCounterInner);

enum EvalTokenCounterInner {
    Real(std::sync::Arc<tokenizers::Tokenizer>),
    Fake,
}

impl EvalTokenCounter {
    /// Loads the SAME `tokenizer.json` production loads
    /// (`model_download::tokenizer_path`, via `model_download::load_tokenizer`),
    /// so a `--real --follow-up` run's budget matches exactly what a real
    /// chat turn would compute — never a second, independently-loaded copy.
    pub fn real(base_dir: &Path) -> Result<Self, EvalError> {
        model_download::load_tokenizer(base_dir)
            .map(|tok| Self(EvalTokenCounterInner::Real(tok)))
            .ok_or_else(|| {
                EvalError::ModelLoad(format!(
                    "tokenizer.json not loadable under {}",
                    base_dir.display()
                ))
            })
    }

    /// Whitespace-word counting — documented as plumbing-only, the same
    /// caveat [`EvalEmbedder::fake`] already carries: no learned
    /// tokenization, just enough of a counter shape to exercise the
    /// composition code path without downloading the real model.
    pub fn fake() -> Self {
        Self(EvalTokenCounterInner::Fake)
    }

    /// Counts `s`. Encode failure on the real path admits nothing
    /// (`usize::MAX`) — the same fail-toward-"no extra context" rule
    /// production's own counter closure follows.
    pub fn count(&self, s: &str) -> usize {
        match &self.0 {
            EvalTokenCounterInner::Real(tok) => {
                tok.encode(s, false).map(|e| e.len()).unwrap_or(usize::MAX)
            }
            EvalTokenCounterInner::Fake => s.split_whitespace().count(),
        }
    }

    /// The pieces the worker stores a save of `text` as, and the head each
    /// piece after the first is embedded behind (`None` for a save of one
    /// piece), cut by this counter's tokenizer; the fake one cuts by bytes,
    /// as the worker does before the tokenizer loads.
    pub fn split_save(&self, text: &str) -> (Vec<String>, Option<String>) {
        let tokenizer = match &self.0 {
            EvalTokenCounterInner::Real(tok) => Some(tok.clone()),
            EvalTokenCounterInner::Fake => None,
        };
        let split = crate::memory::embedding::chunker::ChatChunker::from_tokenizer(tokenizer).split_save(text);
        (split.pieces.into_iter().map(|c| c.text).collect(), split.head)
    }
}

/// The order in which a docs refresh hands `texts` (the `indexed_text` of the
/// passages it embeds) to the embedder, as indices into them: the order of
/// production's own `passage_order`, counted by `counter`'s tokenizer under
/// `embedder`'s passage prefix, and the identity where production leaves the
/// passages as they are (`EMBED_BATCH` texts or fewer, or a counter with no
/// tokenizer).
pub fn passage_order(embedder: &EvalEmbedder, counter: &EvalTokenCounter, texts: &[String]) -> Vec<usize> {
    let tokenizer = match &counter.0 {
        EvalTokenCounterInner::Real(tok) => Some(tok.as_ref()),
        EvalTokenCounterInner::Fake => None,
    };
    project_docs::passage_order(tokenizer, embedder.inner.as_ref(), texts).unwrap_or_else(|| (0..texts.len()).collect())
}

/// The docs, by position, that share each call a docs refresh makes to the
/// embedder when `passages_per_doc` are the passages of the docs it indexes, in
/// the order of the plan: the flushes of production's own queue, with its cap.
pub fn queue_groups(passages_per_doc: &[usize]) -> Vec<Vec<usize>> {
    project_docs::queue_groups(project_docs::QUEUE_PASSAGES, passages_per_doc)
}

/// True iff the real embedding model is already cached at `base_dir` —
/// never triggers a download. Delegates to the module that owns the
/// cache-dir layout and the on-disk verification, so this check can never
/// drift from what a real load would accept.
pub fn model_is_cached(base_dir: &Path) -> bool {
    model_download::model_is_cached(base_dir)
}

/// How the model file reaches the ONNX session: the arms `load-eval` compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadArm {
    /// Read into a `Vec`, hashed, built with `commit_from_memory`.
    Vec,
    /// Hashed in blocks through a handle that stays open, built by path.
    File,
    /// The read-only view production loads from.
    View,
}

/// Where one load spent its time, in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LoadTiming {
    /// Reading and hashing `model.onnx`.
    pub verify_ms: u64,
    /// Building the session from it.
    pub session_ms: u64,
}

/// The size of the blocks the `File` arm hashes in.
const HASH_BLOCK: usize = 1024 * 1024;

/// Loads the model under `model_dir` once, by `arm`, and drops the session.
/// The files must already be there ([`fetch_model`]); nothing is downloaded.
/// The caller measures the process, so a measured load runs in a process of
/// its own.
pub fn load_once(model_dir: &Path, arm: LoadArm) -> Result<LoadTiming, EvalError> {
    use std::time::Instant;

    let failed = |e: String| EvalError::ModelLoad(e);
    let path = model_download::cache_dir_of(model_dir).join("onnx").join("model.onnx");
    let mismatch = || EvalError::ModelLoad(format!("{} does not verify", path.display()));
    let built = |at: Instant| at.elapsed().as_millis() as u64;
    let start = Instant::now();
    match arm {
        LoadArm::Vec => {
            let bytes = std::fs::read(&path).map_err(|e| failed(e.to_string()))?;
            if model_download::sha256_hex(&bytes) != model_download::MODEL_SHA256 {
                return Err(mismatch());
            }
            let verify_ms = built(start);
            let start = Instant::now();
            crate::memory::embedding::embedder::build_session(&bytes).map_err(|e| failed(e.to_string()))?;
            Ok(LoadTiming { verify_ms, session_ms: built(start) })
        }
        LoadArm::File => {
            use sha2::Digest;
            use std::io::Read;
            let mut options = std::fs::OpenOptions::new();
            options.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                const FILE_SHARE_READ: u32 = 0x1;
                options.share_mode(FILE_SHARE_READ);
            }
            let mut file = options.open(&path).map_err(|e| failed(e.to_string()))?;
            let mut hasher = sha2::Sha256::new();
            let mut block = vec![0u8; HASH_BLOCK];
            loop {
                let n = file.read(&mut block).map_err(|e| failed(e.to_string()))?;
                if n == 0 {
                    break;
                }
                hasher.update(&block[..n]);
            }
            drop(block);
            if model_download::hex_digest(hasher.finalize().as_slice()) != model_download::MODEL_SHA256 {
                return Err(mismatch());
            }
            let verify_ms = built(start);
            let start = Instant::now();
            // `file` is still open: the handle outlives the build, as a held view would.
            crate::memory::embedding::embedder::session_builder()
                .map_err(|e| failed(e.to_string()))?
                .commit_from_file(&path)
                .map_err(|e| failed(e.to_string()))?;
            drop(file);
            Ok(LoadTiming { verify_ms, session_ms: built(start) })
        }
        LoadArm::View => {
            let guard = model_download::CacheLock::new().read_now();
            let view = model_download::verified_onnx(&path, model_download::MODEL_SHA256, guard)
                .map_err(|e| failed(format!("{}: {e:?}", path.display())))?;
            let verify_ms = built(start);
            let start = Instant::now();
            crate::memory::embedding::embedder::build_session(&view).map_err(|e| failed(e.to_string()))?;
            Ok(LoadTiming { verify_ms, session_ms: built(start) })
        }
    }
}

/// Downloads the model into `dir` (`models/multilingual-e5-small` under it)
/// unless it is already there and verifies. `CLAWG_HF_BASE_URL` names a mirror.
pub async fn fetch_model(dir: &Path) -> Result<(), EvalError> {
    model_download::ensure_model(dir, None, &model_download::CacheLock::new())
        .await
        .map(drop)
        .map_err(|e| EvalError::ModelLoad(e.to_string()))
}

/// Cosine similarity of two vectors, computed directly rather than recovered
/// from an L2 distance. The single definition shared by every binary that
/// compares embeddings offline: `golden-mine` uses it to mine hard
/// distractors, `rag-eval` uses it to rank candidates for the similarity
/// measurement block, and a statistic quoted from one is only comparable to a
/// statistic quoted from the other because both ran through this exact
/// function.
pub fn cosine(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut norm_a = 0.0f64;
    let mut norm_b = 0.0f64;
    for (x, y) in a.iter().zip(b.iter()) {
        dot += f64::from(*x) * f64::from(*y);
        norm_a += f64::from(*x) * f64::from(*x);
        norm_b += f64::from(*y) * f64::from(*y);
    }
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    dot / (norm_a.sqrt() * norm_b.sqrt())
}

/// A project's documentation index over a store of its own, with no daemon
/// and no registered project: it measures the index, not the plumbing.
pub struct EvalDocIndex {
    store: MemoryStore,
    embedder: Arc<dyn Embedder>,
    splitter: TokenSplitter,
    tokenizer: Option<Arc<tokenizers::Tokenizer>>,
}

/// What indexing a root found and wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EvalDocReport {
    pub docs: usize,
    pub passages: usize,
    pub skipped: usize,
}

/// Where one doc spent its time in a refresh.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EvalPhases {
    pub read: std::time::Duration,
    pub mask: std::time::Duration,
    pub split: std::time::Duration,
    pub lookup: std::time::Duration,
    pub embed: std::time::Duration,
    pub write: std::time::Duration,
}

/// One doc a refresh went through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalDocTiming {
    /// Relative to the root, `/`-separated. It stays with the caller: the
    /// results never carry it.
    pub path: String,
    pub code: bool,
    pub passages: usize,
    pub phases: EvalPhases,
}

/// What indexing a root found and wrote, and where it spent its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalIndexRun {
    pub report: EvalDocReport,
    /// Walking, reading and hashing the whole tree and planning the refresh.
    pub scan: std::time::Duration,
    /// Dropping the docs that are gone.
    pub remove: std::time::Duration,
    pub docs: Vec<EvalDocTiming>,
}

/// The tokens of each passage of one doc, in the order of its passages, not
/// in the one they were embedded in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalDocLengths {
    pub path: String,
    pub lengths: Vec<usize>,
}

/// The tokens of the passages an index holds.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalPassageLengths {
    pub docs: Vec<EvalDocLengths>,
    /// What the calls to the tokenizer took, apart from reading the store.
    pub count_seconds: f64,
}

/// The tokens of each text as the model receives it, grouped by doc (a doc's
/// texts come together) and counted in runs of [`EMBED_BATCH`], as the
/// embedder takes them, with the time counting took.
fn lengths_by_doc(
    tokenizer: &tokenizers::Tokenizer,
    embedder: &dyn Embedder,
    texts: &[(String, String)],
) -> Result<(Vec<EvalDocLengths>, std::time::Duration), EvalError> {
    let mut docs: Vec<EvalDocLengths> = Vec::new();
    let mut took = std::time::Duration::ZERO;
    let mut start = 0;
    while start < texts.len() {
        let end = texts[start..].iter().position(|(path, _)| *path != texts[start].0).map_or(texts.len(), |n| start + n);
        let mut lengths = Vec::with_capacity(end - start);
        for run in texts[start..end].chunks(EMBED_BATCH) {
            let run: Vec<&str> = run.iter().map(|(_, text)| text.as_str()).collect();
            let counting = std::time::Instant::now();
            let counts = crate::memory::embedding::embedder::passage_token_counts(tokenizer, embedder, &run)
                .map_err(|e| EvalError::Embed(e.to_string()))?;
            took += counting.elapsed();
            lengths.extend(counts);
        }
        docs.push(EvalDocLengths { path: texts[start].0.clone(), lengths });
        start = end;
    }
    Ok((docs, took))
}

/// One passage a doc search returned, ranked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalDocHit {
    pub path: String,
    pub breadcrumb: String,
}

const EVAL_DOCS_PROJECT: &str = "rag-eval-docs";

impl EvalDocIndex {
    /// Opens a store rooted at `base_dir`. `tokenizer_dir` plays the same
    /// part as in [`EvalIngest::open`]: passages are capped by the real
    /// tokenizer when it holds one, by bytes otherwise.
    pub async fn open(base_dir: &Path, embedder: &EvalEmbedder, tokenizer_dir: &Path) -> Result<Self, EvalError> {
        let store = MemoryStore::open(base_dir, StoreHolder::Eval)
            .await
            .map_err(|e| EvalError::Open(e.to_string()))?;
        let tokenizer = model_download::load_tokenizer(tokenizer_dir);
        let splitter = match &tokenizer {
            Some(tok) => TokenSplitter::with_tokenizer(tok.clone()),
            None => TokenSplitter::fallback(),
        };
        Ok(Self { store, embedder: embedder.inner.clone(), splitter, tokenizer })
    }

    /// Counts with `tokenizer`, which a test sets where the model's goes.
    #[cfg(test)]
    fn with_tokenizer(mut self, tokenizer: Arc<tokenizers::Tokenizer>) -> Self {
        self.tokenizer = Some(tokenizer);
        self
    }

    /// The tokens of every passage the index holds, as the model receives
    /// them: the text of the stored passage under the embedder's passage
    /// prefix, cut to the model's window, by doc in path order and within a
    /// doc in the order of its passages, which is not the order a refresh
    /// embedded them in. `None` without a tokenizer, which only the real model
    /// brings.
    pub async fn passage_lengths(&self) -> Result<Option<EvalPassageLengths>, EvalError> {
        let Some(tokenizer) = &self.tokenizer else { return Ok(None) };
        let rows = self
            .store
            .conn
            .call(|c| -> rusqlite::Result<Vec<(String, project_docs::chunk::Passage)>> {
                c.prepare(
                    "SELECT path, ordinal, breadcrumb, body FROM project_doc_chunk \
                     WHERE project_id = ?1 ORDER BY path, ordinal",
                )?
                .query_map([EVAL_DOCS_PROJECT], |r| {
                    Ok((
                        r.get(0)?,
                        project_docs::chunk::Passage { ordinal: r.get(1)?, breadcrumb: r.get(2)?, body: r.get(3)? },
                    ))
                })?
                .collect()
            })
            .await
            .map_err(|e| EvalError::Doc(e.to_string()))?;
        let texts: Vec<(String, String)> = rows
            .into_iter()
            .map(|(path, passage)| (path, passage.indexed_text()))
            .collect();
        let (docs, took) = lengths_by_doc(tokenizer, self.embedder.as_ref(), &texts)?;
        Ok(Some(EvalPassageLengths { docs, count_seconds: took.as_secs_f64() }))
    }

    /// Indexes the docs under `root` but those at the relative paths in
    /// `left_out`, which the index never sees.
    pub async fn index(&self, root: &Path, left_out: &[String]) -> Result<EvalIndexRun, EvalError> {
        let left_out: std::collections::HashSet<String> = left_out.iter().cloned().collect();
        let run = project_docs::refresh(&self.store, self.embedder.as_ref(), &self.splitter, EVAL_DOCS_PROJECT, root, &left_out, &|_| {})
            .await
            .map_err(|e| EvalError::Insert(e.to_string()))?;
        let r = run.report;
        // A measurement without a doc measures another corpus, so a doc the
        // daemon would skip and retry fails the run here.
        if let Some(f) = r.failed.first() {
            return Err(EvalError::Insert(format!("{} could not be indexed: {}", f.path, f.reason)));
        }
        let docs = run
            .timing
            .docs
            .into_iter()
            .map(|d| EvalDocTiming {
                code: matches!(d.kind, project_docs::corpus::DocKind::Code(_)),
                path: d.path,
                passages: d.passages,
                phases: EvalPhases {
                    read: d.phases.read,
                    mask: d.phases.mask,
                    split: d.phases.split,
                    lookup: d.phases.lookup,
                    embed: d.phases.embed,
                    write: d.phases.write,
                },
            })
            .collect();
        Ok(EvalIndexRun {
            report: EvalDocReport { docs: r.docs, passages: r.passages, skipped: r.skipped },
            scan: run.timing.scan,
            remove: run.timing.remove,
            docs,
        })
    }

    pub async fn search(&self, query: &str, limit: usize) -> Result<Vec<EvalDocHit>, EvalError> {
        let hits = project_docs::search(&self.store, self.embedder.as_ref(), EVAL_DOCS_PROJECT, query, limit)
            .await
            .map_err(|e| EvalError::Search(e.to_string()))?;
        Ok(hits.into_iter().map(|h| EvalDocHit { path: h.path, breadcrumb: h.breadcrumb }).collect())
    }

    /// The breadcrumbs of the passages a refresh would make of the doc at
    /// `path` under `root`, read, masked and split as it does, without
    /// embedding or storing anything.
    pub fn breadcrumbs(&self, root: &Path, path: &str) -> Result<Vec<String>, EvalError> {
        let kind = project_docs::corpus::classify(path).ok_or_else(|| EvalError::Doc(format!("{path}: not a doc")))?;
        let text = std::fs::read_to_string(root.join(path)).map_err(|e| EvalError::Doc(format!("{path}: {e}")))?;
        let masked = crate::memory::domain::redact::redact(&text).text;
        Ok(project_docs::passages(kind, path, &masked, &self.splitter).into_iter().map(|p| p.breadcrumb).collect())
    }

    /// Closes the index's store as [`EvalStore::close`] does, so its
    /// directory can be removed on Windows.
    pub async fn close(self) -> Result<(), EvalError> {
        self.store.conn.clone().close().await.map_err(|e| EvalError::Close(e.to_string()))
    }
}

/// Whether the index takes the file at `path` as source code.
pub fn is_code_path(path: &str) -> bool {
    matches!(project_docs::corpus::classify(path), Some(project_docs::corpus::DocKind::Code(_)))
}

/// The relative paths of the docs `root` holds, as the index would take them.
pub fn doc_paths(root: &Path) -> Result<Vec<String>, EvalError> {
    let walk = project_docs::corpus::walk(root).map_err(|e| EvalError::Open(e.to_string()))?;
    Ok(walk.docs.into_iter().map(|d| d.path).collect())
}

/// Hex-lowercase SHA-256 of `bytes`. Shared by every binary that needs to
/// stamp a file's exact content into a report: hashing the same bytes twice
/// through two separate implementations would make "do these two runs agree
/// on which golden set they scored" a question about two unverified digest
/// functions instead of one.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(bytes);
    hex(&h.finalize())
}

fn hex(digest: &[u8]) -> String {
    let mut s = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// Why a snapshot cannot be measured over. Each is decided before anything
/// opens its copy for writing, so neither the snapshot nor the copy changed.
#[derive(Debug, thiserror::Error)]
pub enum BackgroundRefusal {
    #[error(
        "{} beside it holds commits the file alone does not have; measure a snapshot `clawg backup` wrote",
        .0.display()
    )]
    WalWithCommits(PathBuf),
    #[error("{0}")]
    Unusable(String),
    #[error("it has no embedding contract, so nothing says which model made its vectors")]
    NoContract,
    #[error("{}", contract_refusal(.differing, *.pooling_upgrade))]
    Contract { differing: Vec<String>, pooling_upgrade: bool },
}

fn contract_refusal(differing: &[String], pooling_upgrade: bool) -> String {
    if pooling_upgrade {
        "its vectors were pooled by CLS; open it once with the daemon, which embeds them again by mean, \
         and back it up again"
            .to_string()
    } else {
        format!("its vectors are of another model ({})", differing.join("; "))
    }
}

/// The embedding contract a snapshot was written under.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvalContract {
    pub model_id: String,
    pub dim: i64,
    pub query_prefix: String,
    pub passage_prefix: String,
}

/// A snapshot copied for a measurement: its digest, the schema opening the
/// copy migrates it from and to, and the contract of its vectors.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvalBackground {
    pub sha256: String,
    pub schema_from: i32,
    pub schema_to: i32,
    pub contract: EvalContract,
}

/// Copies the snapshot `snapshot` to `dir/memory.db` and decides, before
/// anything opens the copy for writing, whether it can be measured over: no
/// `-wal` with commits beside it, a whole clawg store this binary opens (the
/// rule of `clawg restore`) and vectors of `embedder`'s model. The snapshot
/// itself is only read as a file, since a read-only connection still creates
/// files beside a store in WAL mode. Nothing refused is repaired or embedded
/// again; a store of an older schema is migrated when the copy is opened, as
/// the daemon would migrate it.
pub fn copy_background(snapshot: &Path, dir: &Path, embedder: &EvalEmbedder) -> Result<EvalBackground, EvalError> {
    if let Some(wal) = wal_with_commits(snapshot) {
        return Err(BackgroundRefusal::WalWithCommits(wal).into());
    }
    let copy = dir.join("memory.db");
    let sha256 =
        copy_hashing(snapshot, &copy).map_err(|e| BackgroundRefusal::Unusable(format!("it could not be copied: {e}")))?;
    let plan = check_restorable(&copy).map_err(|e| {
        BackgroundRefusal::Unusable(match e {
            BackupError::Unusable { reason, .. } => reason,
            other => other.to_string(),
        })
    })?;
    let binary = known_migrations().iter().map(|m| m.version).max().unwrap_or(0);
    let (schema_from, schema_to) = match plan {
        SchemaPlan::Pending { from, to } => (from, to),
        _ => (binary, binary),
    };
    let stored = stored_contract(&copy).map_err(|e| BackgroundRefusal::Unusable(e.to_string()))?;
    let contract = background_contract(stored.as_ref(), &EmbeddingIdentity::of(embedder.inner.as_ref()))?;
    Ok(EvalBackground {
        sha256,
        schema_from,
        schema_to,
        contract: EvalContract {
            model_id: contract.model_id.clone(),
            dim: contract.dim,
            query_prefix: contract.query_prefix.clone(),
            passage_prefix: contract.passage_prefix.clone(),
        },
    })
}

/// Copies `from` to the new file `to` in one read, hashing what it copies.
fn copy_hashing(from: &Path, to: &Path) -> std::io::Result<String> {
    use sha2::Digest;
    use std::io::{Read, Write};
    let mut input = std::fs::File::open(from)?;
    let mut output = std::fs::File::create_new(to)?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        output.write_all(&buf[..n])?;
    }
    output.sync_all()?;
    Ok(hex(&hasher.finalize()))
}

/// The contract of the store at `path`, read without writing; none for a
/// store from before the table.
fn stored_contract(path: &Path) -> rusqlite::Result<Option<StoredContract>> {
    let c = open_for_probe(path)?;
    let has_table: bool = c.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'embedding_contract')",
        [],
        |r| r.get(0),
    )?;
    if has_table {
        crate::memory::projects::inspect::contract(&c)
    } else {
        Ok(None)
    }
}

/// Whether vectors stored under `stored` are `actual`'s. A store the daemon
/// would embed again by mean is named as such, since opening it once with the
/// daemon is the way to measure it.
fn background_contract<'a>(
    stored: Option<&'a StoredContract>,
    actual: &EmbeddingIdentity,
) -> Result<&'a StoredContract, BackgroundRefusal> {
    let stored = stored.ok_or(BackgroundRefusal::NoContract)?;
    let differing = differing_fields(stored, actual);
    if differing.is_empty() {
        Ok(stored)
    } else {
        Err(BackgroundRefusal::Contract { pooling_upgrade: is_pooling_upgrade(stored, actual), differing })
    }
}

/// How many live rows of a store hold one value of a column, NULL first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvalCount {
    pub value: Option<String>,
    pub rows: u64,
}

/// Where the live rows another tool's project gave are: the name of the
/// project they are in, none for the rows without one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvalPlacement {
    pub origin_project: String,
    pub project: Option<String>,
    pub rows: u64,
}

/// The live rows of a store (those a search can return) in counts and names
/// alone, never a text, a row id or a key.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EvalComposition {
    pub rows: u64,
    pub by_type: Vec<EvalCount>,
    pub by_agent: Vec<EvalCount>,
    pub by_lang: Vec<EvalCount>,
    pub by_source: Vec<EvalCount>,
    /// By the name of the project, the rows without one under none.
    pub by_project: Vec<EvalCount>,
    pub placement: Vec<EvalPlacement>,
}

const LIVE_ROW: &str = "m.deleted_at IS NULL AND m.status IN ('active', 'disputed')";
const PROJECT_NAME: &str = "CASE WHEN m.project_id IS NULL THEN NULL ELSE COALESCE(p.name, m.project_id) END";

fn composition_in(c: &rusqlite::Connection) -> rusqlite::Result<EvalComposition> {
    let by = |column: &str| -> rusqlite::Result<Vec<EvalCount>> {
        let mut stmt = c.prepare(&format!(
            "SELECT {column}, COUNT(*) FROM memory m LEFT JOIN project p ON p.id = m.project_id \
             WHERE {LIVE_ROW} GROUP BY 1 ORDER BY 1"
        ))?;
        let counts = stmt.query_map([], |r| Ok(EvalCount { value: r.get(0)?, rows: r.get::<_, i64>(1)? as u64 }))?;
        counts.collect()
    };
    let by_type = by("m.memory_type")?;
    let mut stmt = c.prepare(&format!(
        "SELECT m.origin_project, {PROJECT_NAME}, COUNT(*) FROM memory m LEFT JOIN project p ON p.id = m.project_id \
         WHERE {LIVE_ROW} AND m.origin_project IS NOT NULL GROUP BY 1, 2 ORDER BY 1, 2"
    ))?;
    let placement = stmt
        .query_map([], |r| {
            Ok(EvalPlacement { origin_project: r.get(0)?, project: r.get(1)?, rows: r.get::<_, i64>(2)? as u64 })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(EvalComposition {
        rows: by_type.iter().map(|c| c.rows).sum(),
        by_type,
        by_agent: by("m.agent_id")?,
        by_lang: by("m.lang")?,
        by_source: by("m.source")?,
        by_project: by(PROJECT_NAME)?,
        placement,
    })
}

/// A case of a golden set as a store reads it: the project it names, by id
/// or by the name of one live project, and the saves it expects, by the
/// origin an import recorded in `created_by_ref`. Ids and pieces change from
/// one import of an export to the next; the origin and the name do not.
#[derive(Debug, Clone)]
pub struct EvalCaseRef {
    pub id: String,
    pub project: Option<String>,
    pub origins: Vec<String>,
}

/// What a case's references are in one store.
#[derive(Debug, Clone)]
pub struct EvalResolved {
    /// This store's own id of the project the case names, past its merges.
    pub project_id: Option<String>,
    /// One per origin, in the case's order.
    pub expected: Vec<EvalExpectedSave>,
}

/// The live rows an import of one origin wrote. A hit on any of them finds
/// the save.
#[derive(Debug, Clone)]
pub struct EvalExpectedSave {
    pub origin: String,
    /// By save, then by piece.
    pub rows: Vec<i64>,
    pub memory_type: String,
    /// `memory.lang` of its first piece, or what the detector reads in its
    /// text when the maintenance pass has not classified it yet.
    pub lang: String,
    /// Its pieces joined as `read_memory` joins them.
    pub text: String,
    /// Whether it is the summary LAST SESSION opens a context of the case's
    /// project with.
    pub is_last_summary: bool,
}

/// Why a golden set does not hold over a store.
#[derive(Debug, thiserror::Error)]
pub enum EvalResolveError {
    #[error("case {case}: no live project is named {name:?}")]
    UnknownProject { case: String, name: String },
    #[error("case {case}: {name:?} names more than one live project ({})", .candidates.join(", "))]
    AmbiguousProject { case: String, name: String, candidates: Vec<String> },
    #[error("case {case}: {name:?} leads to a deleted project")]
    DeletedProject { case: String, name: String },
    #[error("case {case}: no live row was imported from {origin}")]
    NoLiveRow { case: String, origin: String },
    #[error("case {case}: rows imported from {origin} are outside the project {project}")]
    OutsideProject { case: String, origin: String, project: String },
    #[error("failed to read the store: {0}")]
    Store(String),
}

async fn resolve_cases_in(store: &MemoryStore, cases: &[EvalCaseRef]) -> Result<Vec<EvalResolved>, EvalResolveError> {
    let mut resolved = Vec::with_capacity(cases.len());
    for case in cases {
        let project_id = match &case.project {
            Some(name) => Some(case_project(store, &case.id, name).await?),
            None => None,
        };
        let mut expected = Vec::with_capacity(case.origins.len());
        for origin in &case.origins {
            let (id, origin, project) = (case.id.clone(), origin.clone(), project_id.clone());
            let save = store
                .conn
                .call(move |c| Ok(expected_save_in(c, &id, &origin, project.as_deref())))
                .await
                .map_err(|e: tokio_rusqlite::Error<rusqlite::Error>| EvalResolveError::Store(e.to_string()))??;
            expected.push(save);
        }
        resolved.push(EvalResolved { project_id, expected });
    }
    Ok(resolved)
}

/// The project `name` leads to, as the `project` argument of a tool reads it,
/// without creating one.
async fn case_project(store: &MemoryStore, case: &str, name: &str) -> Result<String, EvalResolveError> {
    let unknown = || EvalResolveError::UnknownProject { case: case.to_string(), name: name.to_string() };
    let resolution = match resolve_project(store, name, ResolveOptions::default()).await {
        Ok(resolution) => resolution,
        Err(RegistryResolveError::Name(_)) => return Err(unknown()),
        Err(e) => return Err(EvalResolveError::Store(e.to_string())),
    };
    match (resolution.refused, resolution.project_id) {
        (Some(ResolveRefusal::Ambiguous), _) => Err(EvalResolveError::AmbiguousProject {
            case: case.to_string(),
            name: name.to_string(),
            candidates: resolution.candidates.into_iter().map(|c| c.id).collect(),
        }),
        (Some(_), _) | (None, None) => Err(unknown()),
        (None, Some(_)) if resolution.deleted => {
            Err(EvalResolveError::DeletedProject { case: case.to_string(), name: name.to_string() })
        }
        (None, Some(id)) => Ok(id),
    }
}

/// The live rows an import of `origin` wrote, which a search can return, and
/// whether they are within what a search under `project` reads: its own
/// rows, the rows without one and every `user_preference`.
fn expected_save_in(
    c: &rusqlite::Connection,
    case: &str,
    origin: &str,
    project: Option<&str>,
) -> Result<EvalExpectedSave, EvalResolveError> {
    let store = |e: rusqlite::Error| EvalResolveError::Store(e.to_string());
    type Row = (i64, Option<String>, String, Option<String>, String);
    let mut stmt = c
        .prepare(
            "SELECT id, project_id, memory_type, lang, content FROM memory \
             WHERE source = 'import' AND created_by_ref = ?1 \
               AND deleted_at IS NULL AND status IN ('active', 'disputed')",
        )
        .map_err(store)?;
    let mut rows: Vec<Row> = stmt
        .query_map([origin], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .map_err(store)?
        .collect::<rusqlite::Result<_>>()
        .map_err(store)?;
    if rows.is_empty() {
        return Err(EvalResolveError::NoLiveRow { case: case.to_string(), origin: origin.to_string() });
    }
    if let Some(project) = project {
        for (_, row_project, memory_type, ..) in &rows {
            let Some(row_project) = row_project else { continue };
            if memory_type != "user_preference" && canonical_in(c, row_project).map_err(store)? != project {
                return Err(EvalResolveError::OutsideProject {
                    case: case.to_string(),
                    origin: origin.to_string(),
                    project: project.to_string(),
                });
            }
        }
    }

    let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let links = read_links(c, &ids).map_err(store)?;
    let save = |id: i64| links.get(&id).map_or((false, id), |l| (true, l.save_id));
    rows.sort_by_key(|r| (save(r.0), links.get(&r.0).map_or(1, |l| l.position.piece)));
    let text = rows
        .chunk_by(|a, b| save(a.0) == save(b.0))
        .map(|pieces| crate::memory::retrieval::pieces::join_pieces(&pieces.iter().map(|r| r.4.as_str()).collect::<Vec<_>>()))
        .collect::<Vec<_>>()
        .join("\n");
    let memory_type = rows[0].2.clone();
    let lang = rows[0].3.clone().unwrap_or_else(|| language::column_value(language::detect(&text)).to_string());
    let is_last_summary = memory_type == "session_summary"
        && c.query_row(LAST_SESSION_SQL, [project], |r| r.get::<_, i64>(0))
            .optional()
            .map_err(store)?
            .is_some_and(|last| ids.contains(&last));
    Ok(EvalExpectedSave {
        origin: origin.to_string(),
        rows: rows.iter().map(|r| r.0).collect(),
        memory_type,
        lang,
        text,
        is_last_summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::store::backup::{latest_known, read_history};
    use crate::memory::store::db::{seed_on_disk, StoredContract};
    use crate::memory::embedding::embedder::{E5_MODEL_ID, LEGACY_CLS_MODEL_ID};
    use crate::memory::retrieval::pieces::StoredPiece;

    #[test]
    fn a_seeded_row_earns_the_tier_the_store_promotes_it_to() {
        assert_eq!(earned_tier(5.0, 1, "semantic_fact"), 3);
        assert_eq!(earned_tier(9.0, 1, "semantic_fact"), 1);
        assert_eq!(earned_tier(5.0, 1, "user_preference"), 1);
        assert_eq!(earned_tier(5.0, 2, "architectural_decision"), 2);
        assert_eq!(earned_tier(5.0, 3, "architectural_decision"), 1);
    }

    #[test]
    fn eval_cpu_names_this_machine() {
        let cpu = EvalCpu::this();
        assert_eq!(cpu.os, std::env::consts::OS);
        assert_eq!(cpu.arch, std::env::consts::ARCH);
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        {
            assert_eq!(cpu.avx2, is_x86_feature_detected!("avx2"));
            assert_eq!(cpu.avx512f, is_x86_feature_detected!("avx512f"));
            assert_eq!(cpu.fma, is_x86_feature_detected!("fma"));
        }
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        assert!(!cpu.avx2 && !cpu.avx512f && !cpu.fma);
    }

    #[test]
    fn session_threads_is_the_count_the_session_builds_with() {
        assert_eq!(session_threads(), std::thread::available_parallelism().unwrap().get());
    }

    struct Measuring(Arc<crate::metrics::Recorder>);

    #[async_trait::async_trait]
    impl Embedder for Measuring {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, crate::memory::embedding::embedder::EmbedError> {
            FakeEmbedder::default().embed_with_role(text, role).await
        }
        async fn embed_batch(&self, texts: &[String], role: EmbedRole) -> Result<Vec<Vec<f32>>, crate::memory::embedding::embedder::EmbedError> {
            let label = match role {
                EmbedRole::Passage => "passage",
                EmbedRole::Query => "query",
            };
            self.0.gauge("embedder.batch_tokens", &[("role", label)], 10.0 * texts.len() as f64);
            let mut out = Vec::new();
            for text in texts {
                out.push(self.embed_with_role(text, role).await?);
            }
            Ok(out)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "measuring" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    #[tokio::test]
    async fn padded_ran_sums_only_passage_batches() {
        let recorder = Arc::new(crate::metrics::Recorder::default());
        let embedder = EvalEmbedder::of(Arc::new(Measuring(recorder.clone())), recorder);
        let texts = vec!["a".to_string(), "b".to_string(), "c".to_string()];

        embedder.embed_batch(&texts, EmbedRole::Passage).await.unwrap();
        embedder.embed_batch(&texts[..2], EmbedRole::Query).await.unwrap();
        embedder.embed_batch(&texts[..1], EmbedRole::Passage).await.unwrap();

        assert_eq!(embedder.passage_tokens_ran(), 40.0);
    }

    #[test]
    fn the_real_embedder_keeps_its_recorder() {
        let recorder = Arc::new(crate::metrics::Recorder::default());
        let embedder = EvalEmbedder::of(Arc::new(FakeEmbedder::default()), recorder.clone());
        assert_eq!(embedder.passage_tokens_ran(), 0.0);

        recorder.gauge("embedder.batch_tokens", &[("role", "passage")], 7.0);
        assert_eq!(embedder.passage_tokens_ran(), 7.0, "what the session writes is what the handle reads");
        assert_eq!(EvalEmbedder::fake().passage_tokens_ran(), 0.0);
    }

    #[test]
    fn into_search_scope_maps_lexical_through_unchanged() {
        // Guards the last border crossing before `SearchScope`: a mapping
        // hardcoded to `None` here would switch the lexical channel off for
        // every eval run while the whole sweep plumbing upstream kept
        // carrying its value correctly. Nothing else in the eval binary
        // observes `SearchScope.lexical` directly, so this is the only place
        // that can catch it.
        let on = EvalScope { memory: Some(30), lexical: Some(20) };
        assert_eq!(on.into_search_scope().lexical, Some(20));

        let off = EvalScope { memory: Some(30), lexical: None };
        assert_eq!(off.into_search_scope().lexical, None);
    }

    /// `EvalScope.lexical` reaching `SearchScope` is only half of what the
    /// eval instrument needs: the channel also has to be handed the query
    /// TEXT, which travels as a separate argument. Dropping that argument on
    /// the floor here leaves every scope-mapping assertion above green while
    /// making `--sweep-lexical 0` and `--sweep-lexical 20` produce identical
    /// numbers — a measuring instrument that reports the same reading for
    /// both settings of the thing it measures.
    ///
    /// The fixture makes the lexical channel the ONLY way M can be returned:
    /// 30 rows sit exactly on the query vector and fill the memory pool, so M
    /// (cosine 0.995) is rank 31 and never enters the dense pool; M then wins
    /// its way into the top 10 on importance, which the 30 fillers give up.
    #[tokio::test]
    async fn search_feeds_query_text_to_the_lexical_channel() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.expect("open must succeed");
        let agent = "agent-query-text-wiring";

        let mut on_axis = vec![0.0_f32; 384];
        on_axis[0] = 1.0;
        // cosine 0.995 to the query: outside the pool the 30 exact matches
        // fill, but well above `cosine_floor` (0.8793), so the similarity term
        // survives the rescale with room to be outweighed by importance.
        let mut off_axis = vec![0.0_f32; 384];
        off_axis[0] = 0.995;
        off_axis[1] = (1.0_f32 - 0.995 * 0.995).sqrt();

        for i in 0..30 {
            store
                .insert(agent, &format!("filler row {i}"), "chat_message", 1.0, on_axis.clone(), 0)
                .await
                .unwrap();
        }
        let m_id = store
            .insert(
                agent,
                "the rollout checklist lives under ZQXIDENT42",
                "chat_message",
                10.0,
                off_axis,
                0,
            )
            .await
            .unwrap();

        let scope = EvalScope {
            memory: Some(30),
            lexical: Some(20),
        };
        let scoring = EvalScoringConfig::default();

        let with_text = store
            .search(&on_axis, agent, scope, None, 10, scoring, Some("ZQXIDENT42"))
            .await
            .unwrap();
        assert!(
            with_text.hits.iter().any(|h| h.id == m_id),
            "M is reachable only through the lexical channel, so its absence means the query \
             text never reached it: {:?}",
            with_text.hits.iter().map(|h| h.id).collect::<Vec<_>>()
        );

        let without_text = store.search(&on_axis, agent, scope, None, 10, scoring, None).await.unwrap();
        assert!(
            !without_text.hits.iter().any(|h| h.id == m_id),
            "the control must miss M — otherwise the assertion above proves nothing about the \
             lexical channel"
        );
        store.close().await.unwrap();
    }

    // --- recreate_fts_with_tokenizer / tokenizer-diff guard -----------------

    #[tokio::test]
    async fn recreate_fts_with_tokenizer_same_tokenizer_matches_the_migrated_schema_byte_for_byte() {
        let dir_a = crate::test_dir::test_dir();
        let store_a = EvalStore::open(dir_a.path()).await.expect("open must succeed");
        let migrated_sql = store_a.fts_schema_sql().await;

        let dir_b = crate::test_dir::test_dir();
        let store_b = EvalStore::open(dir_b.path()).await.expect("open must succeed");
        store_b
            .recreate_fts_with_tokenizer("unicode61 remove_diacritics 2")
            .await
            .expect("recreate with the migration's own tokenizer must succeed");
        let rebuilt_same_sql = store_b.fts_schema_sql().await;

        assert_eq!(
            migrated_sql, rebuilt_same_sql,
            "rebuilding with the exact tokenizer the migration used must produce byte-identical DDL"
        );
        store_a.close().await.unwrap();
        store_b.close().await.unwrap();
    }

    #[tokio::test]
    async fn recreate_fts_with_tokenizer_trigram_differs_only_in_the_tokenize_clause() {
        let dir_a = crate::test_dir::test_dir();
        let store_a = EvalStore::open(dir_a.path()).await.expect("open must succeed");
        let migrated_sql = store_a.fts_schema_sql().await;

        let dir_c = crate::test_dir::test_dir();
        let store_c = EvalStore::open(dir_c.path()).await.expect("open must succeed");
        store_c.recreate_fts_with_tokenizer("trigram").await.expect("recreate with trigram must succeed");
        let rebuilt_trigram_sql = store_c.fts_schema_sql().await;

        assert_eq!(
            migrated_sql.replace("unicode61 remove_diacritics 2", "trigram"),
            rebuilt_trigram_sql,
            "a direct substring substitution of the tokenizer clause must reproduce the rebuilt DDL exactly — \
             any other divergence means the rebuild's formatting drifted from the migration's"
        );
        store_a.close().await.unwrap();
        store_c.close().await.unwrap();
    }

    #[tokio::test]
    async fn recreate_fts_with_tokenizer_rejects_an_unlisted_tokenizer() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.expect("open must succeed");
        match store.recreate_fts_with_tokenizer("porter").await {
            Err(EvalError::UnknownTokenizer(t)) => assert_eq!(t, "porter"),
            other => panic!("expected UnknownTokenizer, got {other:?}"),
        }
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn recreate_fts_with_tokenizer_indexes_rows_inserted_after_the_swap() {
        // Confirms no backfill is needed: the AFTER INSERT
        // trigger must survive the DROP TABLE, so a row inserted after the
        // swap is still lexically findable with no extra step.
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.expect("open must succeed");
        store.recreate_fts_with_tokenizer("trigram").await.expect("recreate must succeed");

        let mut embedding = vec![0.0; 384];
        embedding[0] = 1.0;
        let id = store
            .insert("agent-1", "unique_token_after_tokenizer_swap", "chat_message", 3.0, embedding, 0)
            .await
            .expect("insert must succeed");

        let found: i64 = store
            .0
            .conn
            .call(|c| {
                c.query_row(
                    "SELECT rowid FROM memory_fts WHERE memory_fts MATCH 'uni' LIMIT 1",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .expect("trigram tokenizer must find a 3-char substring of the inserted content");
        assert_eq!(found, id);
        store.close().await.unwrap();
    }

    #[test]
    fn eval_scoring_config_default_matches_scoring_config_default_field_for_field() {
        assert_eq!(
            EvalScoringConfig::default().into_scoring_config(),
            crate::memory::retrieval::score::ScoringConfig::DEFAULT,
            "the sweep's implicit zero point must reproduce today's baseline exactly"
        );
    }

    #[test]
    fn with_importance_span_overrides_only_the_importance_fields() {
        let base = EvalScoringConfig::default();
        let spanned = base.with_importance_span(0.7, 1.0);
        assert_ne!(spanned.importance_base, base.importance_base);
        assert_ne!(spanned.importance_divisor, base.importance_divisor);
        assert_eq!(spanned.importance_clamp_lo, base.importance_clamp_lo);
        assert_eq!(spanned.importance_clamp_hi, base.importance_clamp_hi);
        assert_eq!(spanned.cosine_floor, base.cosine_floor, "must not touch the unrelated axis");
    }

    #[test]
    fn with_common_term_ratio_overrides_only_the_common_term_ratio() {
        let base = EvalScoringConfig::default();
        let narrowed = base.with_common_term_ratio(0.1);
        assert_eq!(narrowed.common_term_ratio, 0.1);
        assert_eq!(EvalScoringConfig { common_term_ratio: base.common_term_ratio, ..narrowed }, base);
        assert_eq!(narrowed.into_scoring_config().common_term_ratio, 0.1);
    }

    #[test]
    fn with_stem_terms_overrides_only_stem_terms() {
        let base = EvalScoringConfig::default();
        let stemmed = base.with_stem_terms(true);
        assert!(stemmed.stem_terms);
        assert_eq!(EvalScoringConfig { stem_terms: base.stem_terms, ..stemmed }, base);
        assert!(stemmed.into_scoring_config().stem_terms);
    }

    #[test]
    fn with_bm25_weight_overrides_only_the_bm25_weight() {
        let base = EvalScoringConfig::default();
        let weighted = base.with_bm25_weight(0.3);
        assert_eq!(weighted.bm25_weight, 0.3);
        assert_eq!(weighted.cosine_floor, base.cosine_floor, "must not touch the unrelated axis");
        assert_eq!(weighted.into_scoring_config().bm25_weight, 0.3);
        assert_eq!(base.into_scoring_config(), ScoringConfig::DEFAULT);
    }

    #[test]
    fn with_cosine_floor_overrides_only_the_cosine_floor() {
        let base = EvalScoringConfig::default();
        let floored = base.with_cosine_floor(0.8625);
        assert_eq!(floored.cosine_floor, Some(0.8625));
        assert_eq!(floored.importance_base, base.importance_base, "must not touch the unrelated axis");
    }

    #[test]
    fn cosine_of_identical_vectors_is_one() {
        assert!((cosine(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0]) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn cosine_of_orthogonal_vectors_is_zero() {
        assert!(cosine(&[1.0, 0.0], &[0.0, 1.0]).abs() < 1e-12);
    }

    /// `EvalEmbedder::embed_with_role` must dispatch straight through to the
    /// production trait's `embed_with_role` — mechanical pass-through, no
    /// logic of its own to get wrong beyond wiring the role through.
    #[tokio::test]
    async fn embed_with_role_dispatches_role_to_the_inner_embedder() {
        let e = EvalEmbedder::fake();
        let q = e.embed_with_role("hola", EmbedRole::Query).await.unwrap();
        let p = e.embed_with_role("hola", EmbedRole::Passage).await.unwrap();
        assert_eq!(
            q, p,
            "FakeEmbedder ignores role deterministically; both roles must pass through identically"
        );
        assert_eq!(q.len(), e.dimensions());
    }

    #[tokio::test]
    async fn embed_batch_returns_one_vector_per_text_in_input_order() {
        let e = EvalEmbedder::fake();
        let texts: Vec<String> = (0..2 * crate::memory::embedding::embedder::EMBED_BATCH + 1)
            .map(|i| format!("text number {i}"))
            .collect();

        let batch = e.embed_batch(&texts, EmbedRole::Passage).await.unwrap();

        assert_eq!(batch.len(), texts.len());
        for (text, vector) in texts.iter().zip(&batch) {
            assert_eq!(vector, &e.embed_with_role(text, EmbedRole::Passage).await.unwrap());
        }
    }

    #[tokio::test]
    async fn embed_batch_of_nothing_is_nothing() {
        let e = EvalEmbedder::fake();
        assert!(e.embed_batch(&[], EmbedRole::Query).await.unwrap().is_empty());
    }

    // --- compose_query_context / query_budget_tokens: delegation, not reimplementation ---

    #[test]
    fn compose_query_context_delegates_to_the_memory_module() {
        // A case sensitive to ordering AND to the separator being charged —
        // if this module ever grew its own reimplementation instead of
        // delegating, drifting on either detail would leave this test the
        // only place that would notice.
        let counter = |s: &str| s.split_whitespace().count();
        let out = compose_query_context(
            "current message",
            &["prior turn text".to_string()],
            100,
            &counter,
        );
        assert_eq!(out, "current message\nprior turn text");
    }

    #[test]
    fn compose_query_context_empty_prior_turns_is_the_current_message_unchanged() {
        let counter = |s: &str| s.split_whitespace().count();
        assert_eq!(compose_query_context("hello world", &[], 100, &counter), "hello world");
    }

    #[test]
    fn query_budget_tokens_delegates_and_subtracts_both_terms() {
        assert_eq!(query_budget_tokens(512, 4, 2), 506);
    }

    /// The two constants are re-exports, not copies — the whole point is that
    /// a `--follow-up` run's budget reads the SAME number the live embedder
    /// truncates to. The delegating FUNCTIONS above are covered by their own
    /// behavior; nothing else would notice these two silently becoming
    /// hardcoded literals that drift from `memory::embedder`.
    #[test]
    fn the_embedder_window_constants_are_re_exports_not_second_copies() {
        assert_eq!(EMBED_MAX_TOKENS, crate::memory::embedding::embedder::EMBED_MAX_TOKENS);
        assert_eq!(SPECIAL_TOKEN_RESERVE, crate::memory::embedding::embedder::SPECIAL_TOKEN_RESERVE);
    }

    // --- EvalTokenCounter ----------------------------------------------------

    #[test]
    fn eval_token_counter_fake_counts_whitespace_words() {
        let counter = EvalTokenCounter::fake();
        assert_eq!(counter.count("hello world"), 2);
        assert_eq!(counter.count(""), 0);
        assert_eq!(counter.count("one two three four"), 4);
    }

    /// `real` must load the exact file `model_download::tokenizer_path`
    /// resolves to — proven by writing a real, minimal tokenizer there and
    /// confirming `count` genuinely tokenizes (not falls back to a word
    /// heuristic under a different name).
    #[test]
    fn eval_token_counter_real_loads_the_same_file_production_loads() {
        use tokenizers::models::wordlevel::WordLevel;
        use tokenizers::pre_tokenizers::whitespace::Whitespace;

        let base_dir = std::env::temp_dir().join(format!(
            "clawg-eval-token-counter-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let target = crate::memory::embedding::model_download::tokenizer_path(&base_dir);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        let vocab_path = target.parent().unwrap().join("vocab.json");
        std::fs::write(&vocab_path, r#"{"[UNK]":0,"hello":1,"world":2}"#).unwrap();
        let model = WordLevel::from_file(vocab_path.to_str().unwrap(), "[UNK]".to_string()).unwrap();
        let mut tok = tokenizers::Tokenizer::new(model);
        tok.with_pre_tokenizer(Some(Whitespace));
        tok.save(&target, false).unwrap();

        let counter = EvalTokenCounter::real(&base_dir).expect("tokenizer.json is present at the exact path expected");
        assert_eq!(counter.count("hello world"), 2, "must genuinely tokenize via the loaded file, not fall back silently");

        std::fs::remove_dir_all(&base_dir).ok();
    }

    #[test]
    fn eval_token_counter_real_errs_when_no_tokenizer_is_present() {
        let base_dir = std::env::temp_dir().join(format!(
            "clawg-eval-token-counter-test-absent-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        assert!(EvalTokenCounter::real(&base_dir).is_err());
    }

    // --- EvalIngest ----------------------------------------------------------

    /// `(content, memory_type, importance, tier, access_count)`.
    type StoredRow = (String, String, f64, i64, i64);

    async fn stored_rows(runtime: &MemoryRuntime) -> Vec<StoredRow> {
        runtime
            .store
            .conn
            .call(|c| -> rusqlite::Result<Vec<StoredRow>> {
                let mut stmt = c.prepare(
                    "SELECT content, memory_type, importance, tier, access_count FROM memory ORDER BY id",
                )?;
                let rows = stmt
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .await
            .expect("select rows")
    }

    #[tokio::test]
    async fn ingest_finish_returns_only_after_every_event_is_stored() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        for i in 0..5 {
            ingest
                .send("agent-ingest", &format!("distinct memory number {i} about the ingest drain"), "chat_message", 3.0, 0)
                .await
                .unwrap();
        }

        let runtime = ingest.finish().await.expect("finish must drain the worker");

        assert_eq!(
            stored_rows(&runtime).await.len(),
            5,
            "finish() is the drained signal: every queued event must already be a row when it returns"
        );
        runtime.close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn eval_ingest_backdates_created_at() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        const DAY_MS: u64 = 86_400_000;
        ingest.send("agent-ingest", "a fresh note about the ferry", "semantic_fact", 3.0, 0).await.unwrap();
        ingest.send("agent-ingest", "an old note about the harbour", "semantic_fact", 3.0, 300 * DAY_MS).await.unwrap();

        let runtime = ingest.finish().await.unwrap();

        let created: Vec<i64> = runtime
            .store
            .conn
            .call(|c| -> rusqlite::Result<Vec<i64>> {
                let mut stmt = c.prepare("SELECT created_at FROM memory ORDER BY id")?;
                let rows = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<i64>>>()?;
                Ok(rows)
            })
            .await
            .unwrap();
        assert_eq!(created.len(), 2);
        let gap = created[0] - created[1];
        assert!((gap - (300 * DAY_MS) as i64).abs() < 60_000, "gap was {gap} ms");
        runtime.close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn an_ingest_names_the_texts_a_live_row_already_holds() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        ingest.save(keyed("a note already in the store", None)).await.unwrap();

        let held = ingest
            .holding(vec!["a new note".to_string(), "  a note already in the store ".to_string()])
            .await
            .unwrap();

        assert_eq!(held, vec![1], "a text is held as a save of it would hash it");
        assert!(ingest.composition().await.unwrap().rows >= 1);
        assert!(ingest.resolve_cases(&[]).await.unwrap().is_empty());
        ingest.finish().await.unwrap().close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn ingest_honours_the_declared_type_and_importance() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        ingest.send("agent-ingest", "always answer in rioplatense spanish", "user_preference", 9.5, 0).await.unwrap();

        let runtime = ingest.finish().await.unwrap();

        let rows = stored_rows(&runtime).await;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, "user_preference");
        assert_eq!(rows[0].2, 9.5);
        assert_eq!(rows[0].3, 1, "importance >= 9 on a user_preference is the tier-1 fast track");
        runtime.close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn ingest_rejects_an_unknown_memory_type_before_queueing_anything() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();

        match ingest.send("agent-ingest", "content", "not_a_real_type", 3.0, 0).await {
            Err(EvalError::UnknownMemoryType(t)) => assert_eq!(t, "not_a_real_type"),
            other => panic!("expected UnknownMemoryType, got {other:?}"),
        }
        ingest.finish().await.unwrap().close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn conflict_pairs_reads_the_table() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        let runtime = ingest.finish().await.unwrap();
        assert!(conflict_pairs(&runtime).await.unwrap().is_empty());
        runtime
            .store
            .conn
            .call(|c| {
                c.execute(
                    "INSERT INTO memory_conflict (new_id, old_id, distance, state, created_at) \
                     VALUES (2, 1, 0.31, 'pending', 0), (3, 1, NULL, 'escalated', 0)",
                    [],
                )
            })
            .await
            .unwrap();

        let pairs = conflict_pairs(&runtime).await.unwrap();

        assert_eq!(
            pairs,
            vec![
                EvalConflictPair { new_id: 2, old_id: 1, distance: Some(0.31), escalated: false },
                EvalConflictPair { new_id: 3, old_id: 1, distance: None, escalated: true },
            ]
        );
        runtime.close().await.expect("the store closes");
    }

    /// Puts a text where its first word says: `base` and `near` land 0.2
    /// apart, inside the detector's band; anything else is the fake's own
    /// vector, far from both.
    struct PlacedByFirstWord;

    #[async_trait::async_trait]
    impl Embedder for PlacedByFirstWord {
        async fn embed_with_role(
            &self,
            text: &str,
            role: EmbedRole,
        ) -> Result<Vec<f32>, crate::memory::embedding::embedder::EmbedError> {
            let turned = |toward: usize, angle: f32| {
                let mut v = vec![0.0_f32; 384];
                v[0] = angle.cos();
                v[toward] = angle.sin();
                v
            };
            match text.split_whitespace().next() {
                Some("base") => Ok(turned(2, 0.2)),
                Some("near") => Ok(turned(1, 0.0)),
                _ => FakeEmbedder::default().embed_with_role(text, role).await,
            }
        }
        fn dimensions(&self) -> usize {
            384
        }
        fn model_id(&self) -> &str {
            "placed-by-first-word"
        }
        fn query_prefix(&self) -> &str {
            ""
        }
        fn passage_prefix(&self) -> &str {
            ""
        }
    }

    fn placed_embedder() -> EvalEmbedder {
        EvalEmbedder::of(Arc::new(PlacedByFirstWord), Arc::default())
    }

    fn keyed<'a>(content: &'a str, key: Option<&'a str>) -> EvalSave<'a> {
        EvalSave {
            agent_id: "agent-save",
            project_id: Some("project-save"),
            content,
            memory_type: "semantic_fact",
            importance: 5.0,
            topic_key: key,
        }
    }

    #[tokio::test]
    async fn save_stores_under_the_agent_project_and_key_it_is_given() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();

        let saved = ingest.save(keyed("the build runs on cargo", Some("build/tool"))).await.unwrap();

        assert_eq!(saved.rows.len(), 1);
        assert!(saved.rows[0].1, "a first save inserts its row");
        let runtime = ingest.finish().await.unwrap();
        let stored: (i64, String, Option<String>, Option<String>) = runtime
            .store
            .conn
            .call(|c| {
                c.query_row("SELECT id, agent_id, project_id, topic_key FROM memory", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
            })
            .await
            .unwrap();
        assert_eq!(stored.0, saved.rows[0].0);
        assert_eq!(stored.1, "agent-save");
        assert_eq!(stored.2.as_deref(), Some("project-save"));
        assert_eq!(stored.3.as_deref(), Some("build/tool"));
        runtime.close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn a_second_save_under_the_same_key_reports_the_first_as_replaced() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();

        let first = ingest.save(keyed("the build runs on cargo", Some("build/tool"))).await.unwrap();
        let second = ingest.save(keyed("the build runs on make", Some("build/tool"))).await.unwrap();

        assert!(first.replaced.is_empty());
        assert_eq!(second.replaced, vec![first.rows[0].0]);
        ingest.finish().await.unwrap().close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn save_reports_the_candidates_the_detector_paired() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &placed_embedder(), dir.path()).await.unwrap();

        let older = ingest.save(keyed("base the build runs on cargo", None)).await.unwrap();
        let newer = ingest.save(keyed("near the build runs on make", None)).await.unwrap();

        assert!(older.related.is_empty());
        assert_eq!(newer.related.len(), 1);
        let candidate = &newer.related[0];
        assert_eq!(candidate.id, older.rows[0].0);
        assert!((candidate.distance - 0.2).abs() < 0.01, "distance was {}", candidate.distance);
        assert!(!candidate.escalated, "two facts are never put to the user");
        ingest.finish().await.unwrap().close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn save_with_an_invalid_key_fails() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();

        match ingest.save(keyed("content", Some("Not A Key"))).await {
            Err(EvalError::TopicKey(_)) => {}
            other => panic!("expected TopicKey, got {other:?}"),
        }
        let runtime = ingest.finish().await.unwrap();
        assert!(stored_rows(&runtime).await.is_empty(), "nothing is queued for an invalid key");
        runtime.close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn joined_pieces_equal_the_text_read_memory_returns() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        let text: String = (0..900).map(|i| format!("word{i} ")).collect();
        let saved = ingest.save(keyed(&text, None)).await.unwrap();
        assert!(saved.rows.len() > 2, "the fixture is a long save");
        let runtime = ingest.finish().await.unwrap();

        let pieces: Vec<String> = runtime
            .store
            .conn
            .call(|c| -> rusqlite::Result<Vec<String>> {
                let mut stmt = c.prepare(
                    "SELECT m.content FROM memory_piece p JOIN memory m ON m.id = p.memory_id ORDER BY p.piece",
                )?;
                let rows = stmt.query_map([], |r| r.get(0))?.collect();
                rows
            })
            .await
            .unwrap();

        let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
        assert_eq!(join_pieces(&pieces), text);
        runtime.close().await.expect("the store closes");
    }

    #[test]
    fn the_band_constants_are_the_detectors() {
        assert_eq!(NEAR_DUPLICATE_FLOOR, crate::memory::revision::contradiction::NEAR_DUPLICATE_FLOOR);
        assert_eq!(CONTRADICTION_THRESHOLD, crate::memory::revision::contradiction::CONTRADICTION_THRESHOLD);
    }

    #[test]
    fn is_claim_type_follows_the_memory_type() {
        assert!(is_claim_type("semantic_fact"));
        assert!(is_claim_type("user_preference"));
        assert!(!is_claim_type("session_summary"));
        assert!(!is_claim_type("not_a_real_type"));
    }

    #[tokio::test]
    async fn row_distances_equal_the_knn_distance() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &placed_embedder(), dir.path()).await.unwrap();
        let base = ingest.save(keyed("base the build runs on cargo", None)).await.unwrap().rows[0].0;
        let near = ingest.save(keyed("near the build runs on make", None)).await.unwrap().rows[0].0;
        let runtime = ingest.finish().await.unwrap();

        let from_base = row_distances(&runtime, &[base], &[near, base]).await.unwrap();

        let knn: std::collections::HashMap<i64, f64> = runtime
            .store
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let query: Vec<u8> =
                    c.query_row("SELECT embedding FROM memory_vectors WHERE rowid = ?1", [base], |r| r.get(0))?;
                let mut stmt = c.prepare(
                    "SELECT knn.rowid, knn.distance FROM memory_vectors knn WHERE knn.embedding MATCH ?1 AND knn.k = 10",
                )?;
                let rows = stmt.query_map([query], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
                rows
            })
            .await
            .unwrap();
        assert_eq!(from_base.len(), 2);
        for (from, to, distance) in from_base {
            assert_eq!(from, base);
            assert_eq!(distance.to_bits(), knn[&to].to_bits(), "row {to}");
        }
        runtime.close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn row_distances_of_nothing_is_nothing() {
        let dir = crate::test_dir::test_dir();
        let runtime = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path())
            .await
            .unwrap()
            .finish()
            .await
            .unwrap();
        assert!(row_distances(&runtime, &[], &[1]).await.unwrap().is_empty());
        assert!(row_distances(&runtime, &[1], &[]).await.unwrap().is_empty());
        runtime.close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn dropping_the_superseded_vectors_leaves_every_live_row_its_own() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        let old = ingest.save(keyed("the build runs on cargo", Some("build/tool"))).await.unwrap().rows[0].0;
        let new = ingest.save(keyed("the build runs on make", Some("build/tool"))).await.unwrap().rows[0].0;
        let other = ingest.save(keyed("the tests run on nextest", None)).await.unwrap().rows[0].0;
        let runtime = ingest.finish().await.unwrap();

        assert_eq!(drop_superseded_vectors(&runtime).await.unwrap(), 1);

        let with_vector: Vec<i64> = row_distances(&runtime, &[old, new, other], &[new])
            .await
            .unwrap()
            .into_iter()
            .map(|(from, _, _)| from)
            .collect();
        assert_eq!(with_vector, vec![new, other], "only the superseded row lost its vector");
        assert_eq!(drop_superseded_vectors(&runtime).await.unwrap(), 0, "nothing is left to drop");
        runtime.close().await.expect("the store closes");
    }

    async fn fts_rows(runtime: &MemoryRuntime, word: &'static str) -> Vec<i64> {
        runtime
            .store
            .conn
            .call(move |c| -> rusqlite::Result<Vec<i64>> {
                let mut stmt = c.prepare("SELECT rowid FROM memory_fts WHERE memory_fts MATCH ?1 ORDER BY rowid")?;
                let rows = stmt.query_map([word], |r| r.get(0))?.collect();
                rows
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn dropping_the_superseded_text_leaves_the_live_rows_matchable() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        ingest.save(keyed("the build runs on cargo", Some("build/tool"))).await.unwrap();
        let new = ingest.save(keyed("the build runs on make", Some("build/tool"))).await.unwrap().rows[0].0;
        let runtime = ingest.finish().await.unwrap();

        assert_eq!(drop_superseded_text(&runtime).await.unwrap(), 1);

        assert!(fts_rows(&runtime, "cargo").await.is_empty(), "the superseded row is out of the index");
        assert_eq!(fts_rows(&runtime, "make").await, vec![new]);
        assert_eq!(fts_rows(&runtime, "build").await, vec![new], "a word both rows hold finds only the live one");
        runtime.close().await.expect("the store closes");
    }

    #[tokio::test]
    async fn ingest_runtime_is_rooted_at_the_given_base_dir() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();

        let runtime = ingest.finish().await.unwrap();

        assert_eq!(
            runtime.base_dir,
            dir.path(),
            "the workspace tree hangs off this directory, so it is what keeps every write inside the caller's temp dir"
        );
        assert!(runtime.embedder_ready(), "the query side needs the same embedder that stored the rows");
        runtime.close().await.expect("the store closes");
    }

    /// 600 ids is past the tracker's 500-entry size trigger, so a LIVE tracker
    /// flushes at once and bumps `access_count` on the spot — no 30 s wait
    /// needed to tell the two apart.
    #[tokio::test]
    async fn ingest_runtime_never_records_access() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        ingest.send("agent-ingest", "a single row whose access count must not move", "chat_message", 3.0, 0).await.unwrap();
        let runtime = ingest.finish().await.unwrap();
        let id: i64 = runtime
            .store
            .conn
            .call(|c| c.query_row("SELECT id FROM memory LIMIT 1", [], |r| r.get(0)))
            .await
            .unwrap();

        let before = stored_rows(&runtime).await;
        runtime.access_tracker.record(vec![id; 600]);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        assert_eq!(
            stored_rows(&runtime).await,
            before,
            "a measurement run must not move the rows it measures"
        );
        runtime.close().await.expect("the store closes");
    }

    #[test]
    fn sha256_hex_of_a_known_fixture_matches_the_pinned_digest() {
        // sha256("hello world") — the canonical example digest, so this test
        // fails loudly (a wrong-but-plausible hex string) if the hashing or
        // hex-encoding ever regresses, rather than only failing when nothing
        // else can compute the reference value.
        assert_eq!(
            sha256_hex(b"hello world"),
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
    }

    #[tokio::test]
    async fn a_doc_index_answers_from_the_root_it_indexed() {
        let store_dir = crate::test_dir::test_dir();
        let root = crate::test_dir::test_dir();
        std::fs::write(root.path().join("README.md"), "# Guía\n## Instalación\nCompilá con cargo build.\n## Uso\nArrancá el daemon.\n").unwrap();
        std::fs::write(root.path().join("notes.txt"), "not a doc").unwrap();

        let index = EvalDocIndex::open(store_dir.path(), &EvalEmbedder::fake(), store_dir.path()).await.unwrap();
        let report = index.index(root.path(), &[]).await.unwrap().report;
        let hits = index.search("daemon", 5).await.unwrap();

        assert_eq!(report, EvalDocReport { docs: 1, passages: 2, skipped: 0 });
        assert_eq!(doc_paths(root.path()).unwrap(), ["README.md"]);
        assert!(is_code_path("src/lib.rs") && !is_code_path("README.md"));
        assert_eq!(hits[0], EvalDocHit { path: "README.md".into(), breadcrumb: "README.md > Guía > Uso".into() });
        index.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_index_run_carries_the_timings_of_the_refresh() {
        let store_dir = crate::test_dir::test_dir();
        let root = crate::test_dir::test_dir();
        std::fs::write(root.path().join("a.md"), "# A
alpha passage
").unwrap();
        std::fs::write(root.path().join("b.md"), "# B
## One
first
## Two
second
").unwrap();
        std::fs::write(root.path().join("c.rs"), "fn main() {}
").unwrap();

        let index = EvalDocIndex::open(store_dir.path(), &EvalEmbedder::fake(), store_dir.path()).await.unwrap();
        let run = index.index(root.path(), &[]).await.unwrap();
        index.close().await.unwrap();

        let mut docs: Vec<(&str, bool)> = run.docs.iter().map(|d| (d.path.as_str(), d.code)).collect();
        docs.sort();
        assert_eq!(docs, [("a.md", false), ("b.md", false), ("c.rs", true)]);
        assert_eq!(run.docs.iter().map(|d| d.passages).sum::<usize>(), run.report.passages);
        assert_eq!(run.report.docs, 3);
        assert!(run.scan > std::time::Duration::ZERO, "the walk of the tree is measured");
        assert!(run.docs.iter().all(|d| d.phases.embed > std::time::Duration::ZERO || d.passages == 0));
    }

    /// `FakeEmbedder` with a one-word prefix on passages.
    struct Prefixed;

    #[async_trait::async_trait]
    impl Embedder for Prefixed {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, crate::memory::embedding::embedder::EmbedError> {
            FakeEmbedder::default().embed_with_role(text, role).await
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "prefixed" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "pfx " }
    }

    /// `FakeEmbedder` that notes how many texts each call holds.
    #[derive(Default)]
    struct CallSizes {
        sizes: std::sync::Mutex<Vec<usize>>,
    }

    #[async_trait::async_trait]
    impl Embedder for CallSizes {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, crate::memory::embedding::embedder::EmbedError> {
            FakeEmbedder::default().embed_with_role(text, role).await
        }
        async fn embed_batch(&self, texts: &[String], role: EmbedRole) -> Result<Vec<Vec<f32>>, crate::memory::embedding::embedder::EmbedError> {
            self.sizes.lock().unwrap().push(texts.len());
            let mut out = Vec::with_capacity(texts.len());
            for text in texts {
                out.push(self.embed_with_role(text, role).await?);
            }
            Ok(out)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "call-sizes" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    #[tokio::test]
    async fn queue_groups_are_the_calls_a_refresh_makes() {
        let store_dir = crate::test_dir::test_dir();
        let root = crate::test_dir::test_dir();
        for (name, passages) in [("a.md", 3), ("b.md", 20), ("c.md", 5), ("d.md", 0), ("e.md", 5)] {
            let doc = if passages == 0 { "# Empty
".to_string() } else { format!("# T
{}", ladder(passages)) };
            std::fs::write(root.path().join(name), doc).unwrap();
        }
        let recording = Arc::new(CallSizes::default());
        let embedder = EvalEmbedder::of(recording.clone(), Arc::default());
        let index = EvalDocIndex::open(store_dir.path(), &embedder, store_dir.path()).await.unwrap();

        let run = index.index(root.path(), &[]).await.unwrap();
        index.close().await.unwrap();

        let mut docs: Vec<(&str, usize)> = run.docs.iter().map(|d| (d.path.as_str(), d.passages)).collect();
        docs.sort();
        let per_doc: Vec<usize> = docs.iter().map(|d| d.1).collect();
        assert_eq!(per_doc, [3, 20, 5, 0, 5]);
        let groups = queue_groups(&per_doc);
        assert_eq!(groups.concat(), [0, 1, 2, 3, 4], "every doc is in a group, in the order of the plan");
        let sizes: Vec<usize> = groups.iter().map(|g| g.iter().map(|&k| per_doc[k]).sum()).collect();
        assert_eq!(sizes, [3, 30]);
        assert_eq!(*recording.sizes.lock().unwrap(), sizes, "the calls the refresh made");
    }

    /// A doc of `n` sections whose section `i` has `i` words.
    fn ladder(n: usize) -> String {
        (1..=n).map(|i| format!("## S{i}\n{}\n", vec!["w"; i].join(" "))).collect()
    }

    async fn lengths_of_ladder(embedder: EvalEmbedder) -> EvalPassageLengths {
        let store_dir = crate::test_dir::test_dir();
        let root = crate::test_dir::test_dir();
        std::fs::write(root.path().join("a.md"), format!("# A\n{}", ladder(20))).unwrap();
        std::fs::write(root.path().join("b.md"), "# B\nsolo\n").unwrap();
        let index = EvalDocIndex::open(store_dir.path(), &embedder, store_dir.path())
            .await
            .unwrap()
            .with_tokenizer(crate::memory::embedding::chunker::word_tokenizer());
        index.index(root.path(), &[]).await.unwrap();
        let lengths = index.passage_lengths().await.unwrap().expect("a tokenizer is set");
        index.close().await.unwrap();
        lengths
    }

    #[tokio::test]
    async fn passage_lengths_follow_the_stored_passages_in_ordinal_order() {
        let plain = lengths_of_ladder(EvalEmbedder::fake()).await;
        let prefixed = lengths_of_ladder(EvalEmbedder::of(Arc::new(Prefixed), Arc::default())).await;

        let paths: Vec<&str> = plain.docs.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(paths, ["a.md", "b.md"], "by path");
        let a = &plain.docs[0].lengths;
        assert_eq!(a.len(), 20, "one length per stored passage, past one batch");
        assert!(a.windows(2).all(|w| w[1] == w[0] + 1), "in ordinal order, one more word each: {a:?}");
        let with_prefix = &prefixed.docs[0].lengths;
        assert!(
            a.iter().zip(with_prefix).all(|(plain, prefixed)| *prefixed == plain + 1),
            "the prefix of the embedder is part of the text: {a:?} {with_prefix:?}"
        );
        assert_eq!(plain.docs[1].lengths.len(), 1);
        assert!(plain.count_seconds >= 0.0);
    }

    #[test]
    fn lengths_are_counted_in_batches_of_the_embedder() {
        let tokenizer = crate::memory::embedding::chunker::word_tokenizer();
        let texts: Vec<(String, String)> = (0..19)
            .map(|i| ("a.md".to_string(), vec!["w"; i + 1].join(" ")))
            .chain([("b.md".to_string(), "x y".to_string())])
            .collect();

        let (docs, _) = lengths_by_doc(&tokenizer, &FakeEmbedder::default(), &texts).unwrap();

        assert_eq!(docs.len(), 2);
        assert_eq!(docs[0].path, "a.md");
        assert_eq!(docs[0].lengths, (1..=19).collect::<Vec<usize>>());
        assert_eq!((docs[1].path.as_str(), docs[1].lengths.clone()), ("b.md", vec![2]));
        assert_eq!(lengths_by_doc(&tokenizer, &FakeEmbedder::default(), &[]).unwrap().0, Vec::<EvalDocLengths>::new());
    }

    #[test]
    fn a_passage_longer_than_the_window_counts_the_window() {
        let tokenizer = crate::memory::embedding::chunker::word_tokenizer();
        let long = vec!["w"; EMBED_MAX_TOKENS + 188].join(" ");
        let texts = vec![("a.md".to_string(), long), ("a.md".to_string(), "x y".to_string())];

        let (docs, _) = lengths_by_doc(&tokenizer, &FakeEmbedder::default(), &texts).unwrap();

        assert_eq!(docs[0].lengths, vec![EMBED_MAX_TOKENS, 2]);
    }

    #[test]
    fn passage_order_is_the_order_a_refresh_embeds_in() {
        let tokenizer = crate::memory::embedding::chunker::word_tokenizer();
        let counter = EvalTokenCounter(EvalTokenCounterInner::Real(tokenizer.clone()));
        let embedder = EvalEmbedder::of(Arc::new(Prefixed), Arc::default());
        let texts = |lengths: &[usize]| -> Vec<String> { lengths.iter().map(|&n| vec!["w"; n].join(" ")).collect() };
        let seventeen = texts(&[2, 5, 2, 9, 1, 5, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 8]);

        let order = passage_order(&embedder, &counter, &seventeen);

        assert_eq!(Some(order.clone()), project_docs::passage_order(Some(&tokenizer), &Prefixed, &seventeen));
        assert_eq!(order[..5], [3, 16, 1, 5, 6]);
        assert_eq!(passage_order(&embedder, &EvalTokenCounter::fake(), &seventeen), (0..17).collect::<Vec<_>>());
        let sixteen = texts(&[1; 16]);
        assert_eq!(passage_order(&embedder, &counter, &sixteen), (0..16).collect::<Vec<_>>());
    }

    #[test]
    fn longest_first_is_stable_and_descending() {
        assert_eq!(longest_first(&[3, 9, 3, 1, 9]), vec![1, 4, 0, 2, 3]);
        assert_eq!(longest_first(&[]), Vec::<usize>::new());
        assert_eq!(longest_first(&[5, 5, 5]), vec![0, 1, 2]);
    }

    #[tokio::test]
    async fn passage_lengths_are_none_without_a_tokenizer() {
        let store_dir = crate::test_dir::test_dir();
        let root = crate::test_dir::test_dir();
        std::fs::write(root.path().join("a.md"), "# A\nalpha\n").unwrap();
        let index = EvalDocIndex::open(store_dir.path(), &EvalEmbedder::fake(), store_dir.path()).await.unwrap();
        index.index(root.path(), &[]).await.unwrap();

        let lengths = index.passage_lengths().await.unwrap();
        index.close().await.unwrap();

        assert!(lengths.is_none());
        assert_eq!(EMBED_BATCH, crate::memory::embedding::embedder::EMBED_BATCH);
    }

    #[tokio::test]
    async fn a_doc_index_names_a_docs_breadcrumbs_without_indexing_it() {
        let store_dir = crate::test_dir::test_dir();
        let root = crate::test_dir::test_dir();
        std::fs::write(
            root.path().join("README.md"),
            "# Guía\n## Instalación\n### Windows\nUsá el instalador.\n## Uso\nArrancá el daemon.\n",
        )
        .unwrap();
        std::fs::write(root.path().join("notes.txt"), "not a doc").unwrap();

        let index = EvalDocIndex::open(store_dir.path(), &EvalEmbedder::fake(), store_dir.path()).await.unwrap();
        let crumbs = index.breadcrumbs(root.path(), "README.md");
        let not_a_doc = index.breadcrumbs(root.path(), "notes.txt");
        let missing = index.breadcrumbs(root.path(), "gone.md");
        let hits = index.search("daemon", 5).await.unwrap();
        index.close().await.unwrap();

        assert_eq!(crumbs.unwrap(), ["README.md > Guía > Instalación > Windows", "README.md > Guía > Uso"]);
        assert!(matches!(not_a_doc, Err(EvalError::Doc(ref e)) if e.contains("notes.txt")), "{not_a_doc:?}");
        assert!(matches!(missing, Err(EvalError::Doc(ref e)) if e.contains("gone.md")), "{missing:?}");
        assert!(hits.is_empty(), "naming the breadcrumbs indexes nothing");
    }

    /// `FakeEmbedder`, except that a text holding `BROKEN` embeds to a
    /// vector with a NaN in it.
    struct Unusable;

    #[async_trait::async_trait]
    impl Embedder for Unusable {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, crate::memory::embedding::embedder::EmbedError> {
            let mut v = FakeEmbedder::default().embed_with_role(text, role).await?;
            if text.contains("BROKEN") {
                v[0] = f32::NAN;
            }
            Ok(v)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "unusable" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    #[tokio::test]
    async fn a_doc_the_index_could_not_embed_fails_the_measurement() {
        let store_dir = crate::test_dir::test_dir();
        let root = crate::test_dir::test_dir();
        std::fs::write(root.path().join("a.md"), "# A\nBROKEN passage\n").unwrap();
        std::fs::write(root.path().join("b.md"), "# B\nsound passage\n").unwrap();

        let embedder = EvalEmbedder::of(Arc::new(Unusable), Arc::default());
        let index = EvalDocIndex::open(store_dir.path(), &embedder, store_dir.path()).await.unwrap();
        let result = index.index(root.path(), &[]).await;

        assert!(matches!(result, Err(EvalError::Insert(ref e)) if e.contains("a.md")), "{result:?}");
        index.close().await.unwrap();
    }

    #[tokio::test]
    async fn eval_insert_backdates_created_at() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.expect("open must succeed");
        let mut embedding = vec![0.0; 384];
        embedding[0] = 1.0;
        const DAY_MS: u64 = 86_400_000;
        let fresh = store.insert("a", "fresh row", "chat_message", 3.0, embedding.clone(), 0).await.unwrap();
        let old = store.insert("a", "old row", "chat_message", 3.0, embedding, 30 * DAY_MS).await.unwrap();

        let created = |id: i64| {
            let store = &store;
            async move {
                store
                    .0
                    .conn
                    .call(move |c| c.query_row("SELECT created_at FROM memory WHERE id = ?1", [id], |r| r.get::<_, i64>(0)))
                    .await
                    .unwrap()
            }
        };
        let gap = created(fresh).await - created(old).await;
        assert!((gap - (30 * DAY_MS) as i64).abs() < 60_000, "gap was {gap} ms");
        store.close().await.unwrap();
    }

    /// A row of `agent` (none for a row no agent saved) in `project`.
    async fn put_row(
        store: &EvalStore,
        agent: Option<&str>,
        project: Option<&str>,
        memory_type: MemoryType,
        content: &str,
        embedding: Vec<f32>,
    ) -> i64 {
        let record = NewMemoryRecord {
            scope: match (agent, project) {
                (Some(_), _) => "agent",
                (None, Some(_)) => "project",
                (None, None) => "global",
            },
            agent_id: agent.map(str::to_string),
            project_id: project.map(str::to_string),
            content: content.to_string(),
            memory_type,
            source: MemorySource::Chat,
            created_by_type: CreatedByType::System,
            created_by_ref: "rag-eval".to_string(),
            importance: 5.0,
            created_at_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as u64,
            candidates: Vec::new(),
            derived_from: Vec::new(),
            topic_key: None,
            source_session_id: None,
        };
        store.0.insert_memory_with_vector(record, embedding).await.unwrap()
    }

    fn at_cosine(cos: f32) -> Vec<f32> {
        let mut v = vec![0.0_f32; 384];
        v[0] = cos;
        v[1] = (1.0 - cos * cos).sqrt();
        v
    }

    const MEMORY_ONLY: EvalScope = EvalScope { memory: Some(30), lexical: None };

    #[tokio::test]
    async fn production_reach_reads_other_agents_and_unowned_rows() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        let own = put_row(&store, Some("a"), None, MemoryType::SemanticFact, "own row", at_cosine(0.99)).await;
        let other = put_row(&store, Some("b"), None, MemoryType::SemanticFact, "other row", at_cosine(0.98)).await;
        let unowned = put_row(&store, None, None, MemoryType::SemanticFact, "unowned row", at_cosine(0.97)).await;

        let hits = store.search(&at_cosine(1.0), "a", MEMORY_ONLY, None, 10, EvalScoringConfig::default(), None).await;
        let mut ids: Vec<i64> = hits.unwrap().hits.iter().map(|h| h.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![own, other, unowned]);

        let (own_reach, _) = search_all_memories_with_scoring(
            &store.0, &at_cosine(1.0), None, "a", MEMORY_ONLY.into_search_scope(), 10, &ScoringConfig::DEFAULT,
        )
        .await
        .unwrap();
        assert!(!own_reach.iter().any(|h| h.id == other), "the agent's own reach must not read b's row");
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_project_search_reads_its_own_unowned_and_every_preference() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        let fact = MemoryType::SemanticFact;
        let in_p = put_row(&store, Some("a"), Some("p"), fact, "row of p", at_cosine(0.99)).await;
        let in_q = put_row(&store, Some("a"), Some("q"), fact, "row of q", at_cosine(0.98)).await;
        let unscoped = put_row(&store, Some("a"), None, fact, "row of none", at_cosine(0.97)).await;
        let preference =
            put_row(&store, Some("a"), Some("q"), MemoryType::UserPreference, "preference of q", at_cosine(0.96)).await;

        let hits =
            store.search(&at_cosine(1.0), "a", MEMORY_ONLY, Some("p"), 10, EvalScoringConfig::default(), None).await;
        let mut ids: Vec<i64> = hits.unwrap().hits.iter().map(|h| h.id).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![in_p, unscoped, preference]);
        assert!(!ids.contains(&in_q));
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_one_agent_store_ranks_the_same_under_the_daemons_reach() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        for i in 0..12 {
            let cos = 0.99 - i as f32 * 0.01;
            put_row(&store, Some("a"), None, MemoryType::SemanticFact, &format!("row {i}"), at_cosine(cos)).await;
        }
        let scope = EvalScope { lexical: Some(20), ..MEMORY_ONLY };

        let daemons = store
            .search(&at_cosine(1.0), "a", scope, None, 10, EvalScoringConfig::default(), Some("row"))
            .await
            .unwrap();
        let (own, _) = search_all_memories_with_scoring(
            &store.0, &at_cosine(1.0), Some("row"), "a", scope.into_search_scope(), 10, &ScoringConfig::DEFAULT,
        )
        .await
        .unwrap();

        assert_eq!(daemons.hits.iter().map(|h| h.id).collect::<Vec<_>>(), own.iter().map(|h| h.id).collect::<Vec<_>>());
        for (d, o) in daemons.hits.iter().zip(&own) {
            assert!((d.score - o.score).abs() < 1e-9, "{} scored {} and {}", d.id, d.score, o.score);
        }
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_search_hands_back_its_pool_with_each_hits_type_and_last_access() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        let fact = put_row(&store, Some("a"), None, MemoryType::SemanticFact, "a fact", at_cosine(0.99)).await;
        let summary = put_row(&store, Some("a"), None, MemoryType::SessionSummary, "a summary", at_cosine(0.98)).await;

        let found = store.search(&at_cosine(1.0), "a", MEMORY_ONLY, None, 10, EvalScoringConfig::default(), None).await.unwrap();

        assert_eq!(found.hits.iter().map(|h| (h.id, h.memory_type.as_str())).collect::<Vec<_>>(), [
            (fact, "semantic_fact"),
            (summary, "session_summary")
        ]);
        assert!(found.hits.iter().all(|h| !h.exact));
        let pool = &found.pool;
        assert_eq!((pool.requested, pool.rows, pool.saves, pool.passes, pool.eligible), (30, 2, 2, 1, Some(2)));
        let accessed = store.last_accessed(vec![fact, summary]).await.unwrap();
        assert_eq!(accessed.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [fact, summary]);
        assert!((cosine_from_distance(0.0) - 1.0).abs() < 1e-12);
        assert!((cosine_from_distance(found.hits[0].distance) - 0.99).abs() < 1e-3);
        store.close().await.unwrap();
    }

    // --- copy_background --------------------------------------------------

    fn fake_identity() -> EmbeddingIdentity {
        EmbeddingIdentity::of(EvalEmbedder::fake().inner.as_ref())
    }

    /// `memory.db` in `dir`, migrated up to `target` with one row and the
    /// embedding contract of `identity`, standing alone as a snapshot does.
    async fn snapshot_in(dir: &Path, target: Option<i32>, identity: Option<&EmbeddingIdentity>) -> PathBuf {
        seed_on_disk(dir, target).await;
        let path = dir.join("memory.db");
        if let Some(id) = identity {
            rusqlite::Connection::open(&path)
                .unwrap()
                .execute(
                    "INSERT INTO embedding_contract \
                     (id, model_id, dim, metric, normalized, query_prefix, passage_prefix, created_at) \
                     VALUES (1, ?1, ?2, 'cosine', 1, ?3, ?4, 0)",
                    rusqlite::params![id.model_id, id.dim as i64, id.query_prefix, id.passage_prefix],
                )
                .unwrap();
        }
        path
    }

    #[tokio::test]
    async fn a_snapshot_with_a_nonempty_wal_is_refused_untouched() {
        let at = crate::test_dir::test_dir();
        let snapshot = snapshot_in(at.path(), None, Some(&fake_identity())).await;
        let wal = at.path().join("memory.db-wal");
        std::fs::write(&wal, b"commits the file alone does not have").unwrap();
        let before = (std::fs::read(&snapshot).unwrap(), std::fs::read(&wal).unwrap());
        let copy = crate::test_dir::test_dir();

        let refused = copy_background(&snapshot, copy.path(), &EvalEmbedder::fake()).unwrap_err();

        assert!(
            matches!(&refused, EvalError::Background(BackgroundRefusal::WalWithCommits(p)) if *p == wal),
            "{refused:?}"
        );
        assert!(refused.to_string().contains("memory.db-wal"), "{refused}");
        assert_eq!((std::fs::read(&snapshot).unwrap(), std::fs::read(&wal).unwrap()), before);
        assert!(!copy.path().join("memory.db").exists());
    }

    #[tokio::test]
    async fn a_snapshot_of_another_embedding_contract_is_refused_untouched() {
        let other = EmbeddingIdentity { model_id: "another-model".to_string(), ..fake_identity() };
        for (identity, cause) in [(Some(other), "another-model"), (None, "no embedding contract")] {
            let at = crate::test_dir::test_dir();
            let snapshot = snapshot_in(at.path(), None, identity.as_ref()).await;
            let before = std::fs::read(&snapshot).unwrap();
            let copy = crate::test_dir::test_dir();

            let refused = copy_background(&snapshot, copy.path(), &EvalEmbedder::fake()).unwrap_err();

            assert!(matches!(refused, EvalError::Background(_)), "{refused:?}");
            assert!(refused.to_string().contains(cause), "{refused}");
            assert_eq!(std::fs::read(&snapshot).unwrap(), before);
            assert_eq!(std::fs::read(copy.path().join("memory.db")).unwrap(), before, "the copy was written to");
        }
    }

    #[test]
    fn background_contract_names_a_cls_store_and_what_differs() {
        let actual = EmbeddingIdentity {
            model_id: E5_MODEL_ID.to_string(),
            dim: 384,
            query_prefix: "query: ".to_string(),
            passage_prefix: "passage: ".to_string(),
        };
        let stored = |model_id: &str, dim: i64| StoredContract {
            model_id: model_id.to_string(),
            dim,
            query_prefix: "query: ".to_string(),
            passage_prefix: "passage: ".to_string(),
        };

        assert!(background_contract(Some(&stored(E5_MODEL_ID, 384)), &actual).is_ok());
        let cls = background_contract(Some(&stored(LEGACY_CLS_MODEL_ID, 384)), &actual).unwrap_err();
        assert!(matches!(cls, BackgroundRefusal::Contract { pooling_upgrade: true, .. }), "{cls:?}");
        assert!(cls.to_string().contains("CLS") && cls.to_string().contains("daemon"), "{cls}");
        let other = background_contract(Some(&stored("another", 768)), &actual).unwrap_err();
        assert!(
            matches!(&other, BackgroundRefusal::Contract { pooling_upgrade: false, differing } if differing.len() == 2),
            "{other:?}"
        );
        assert!(matches!(background_contract(None, &actual), Err(BackgroundRefusal::NoContract)));
    }

    #[tokio::test]
    async fn a_newer_schema_snapshot_is_refused() {
        let elsewhere = crate::test_dir::test_dir();
        let damaged = elsewhere.path().join("notes.db");
        std::fs::write(&damaged, "not a database at all, just some words").unwrap();
        let foreign = elsewhere.path().join("foreign.db");
        rusqlite::Connection::open(&foreign).unwrap().execute_batch("CREATE TABLE x (y)").unwrap();
        let newer_dir = crate::test_dir::test_dir();
        let newer = snapshot_in(newer_dir.path(), None, Some(&fake_identity())).await;
        rusqlite::Connection::open(&newer)
            .unwrap()
            .execute_batch(&format!(
                "INSERT INTO refinery_schema_history (version, name, applied_on, checksum) \
                 VALUES ({}, 'from_the_future', '2026-10-12T00:00:00Z', '1')",
                latest_known() + 1
            ))
            .unwrap();

        for (file, cause) in [(&damaged, "not a database"), (&foreign, "no clawg migration history"), (&newer, "newer than")] {
            let before = std::fs::read(file).unwrap();
            let copy = crate::test_dir::test_dir();

            let refused = copy_background(file, copy.path(), &EvalEmbedder::fake()).unwrap_err();

            assert!(matches!(refused, EvalError::Background(BackgroundRefusal::Unusable(_))), "{refused:?}");
            assert!(refused.to_string().contains(cause), "{refused}");
            assert_eq!(std::fs::read(file).unwrap(), before);
        }
    }

    #[tokio::test]
    async fn an_older_schema_snapshot_is_migrated_in_the_copy() {
        let at = crate::test_dir::test_dir();
        let snapshot = snapshot_in(at.path(), Some(26), Some(&fake_identity())).await;
        let before = std::fs::read(&snapshot).unwrap();
        let copy = crate::test_dir::test_dir();

        let background = copy_background(&snapshot, copy.path(), &EvalEmbedder::fake()).unwrap();

        assert_eq!((background.schema_from, background.schema_to), (26, latest_known()));
        assert_eq!(background.sha256, sha256_hex(&before));
        assert_eq!(background.contract.model_id, fake_identity().model_id);
        let store = EvalStore::open(copy.path()).await.unwrap();
        let applied = store.0.conn.call(|c| -> rusqlite::Result<_> { read_history(c) }).await.unwrap();
        assert_eq!(applied.iter().map(|m| m.version).max(), Some(latest_known()));
        assert_eq!(store.composition().await.unwrap().rows, 1);
        assert_eq!(std::fs::read(&snapshot).unwrap(), before);
        store.close().await.unwrap();
    }

    fn counts(of: &[EvalCount]) -> Vec<(Option<&str>, u64)> {
        of.iter().map(|c| (c.value.as_deref(), c.rows)).collect()
    }

    #[tokio::test]
    async fn the_composition_counts_rows_without_text() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        let fact = MemoryType::SemanticFact;
        put_row(&store, Some("a"), Some("p"), fact, "private alpha", at_cosine(0.9)).await;
        put_row(&store, Some("a"), None, MemoryType::SessionSummary, "private beta", at_cosine(0.8)).await;
        let placed = put_row(&store, Some("migrated"), Some("p"), fact, "private gamma", at_cosine(0.7)).await;
        let unplaced = put_row(&store, Some("migrated"), None, fact, "private delta", at_cosine(0.6)).await;
        let deleted = put_row(&store, None, None, fact, "private epsilon", at_cosine(0.5)).await;
        store
            .0
            .conn
            .call(move |c| -> rusqlite::Result<()> {
                c.execute(
                    "UPDATE memory SET source = 'import', origin_project = 'engram-app' WHERE id IN (?1, ?2)",
                    [placed, unplaced],
                )?;
                c.execute("UPDATE memory SET deleted_at = 1 WHERE id = ?1", [deleted])?;
                c.execute("UPDATE project SET name = 'App' WHERE id = 'p'", [])?;
                Ok(())
            })
            .await
            .unwrap();

        let composition = store.composition().await.unwrap();

        let json = serde_json::to_string(&composition).unwrap();
        assert!(!json.contains("private"), "{json}");
        assert_eq!(composition.rows, 4);
        assert_eq!(counts(&composition.by_type), vec![(Some("semantic_fact"), 3), (Some("session_summary"), 1)]);
        assert_eq!(counts(&composition.by_agent), vec![(Some("a"), 2), (Some("migrated"), 2)]);
        assert_eq!(counts(&composition.by_source), vec![(Some("chat"), 2), (Some("import"), 2)]);
        assert_eq!(counts(&composition.by_project), vec![(None, 2), (Some("App"), 2)]);
        assert_eq!(composition.by_lang.iter().map(|c| c.rows).sum::<u64>(), 4);
        assert_eq!(
            composition.placement,
            vec![
                EvalPlacement { origin_project: "engram-app".to_string(), project: None, rows: 1 },
                EvalPlacement { origin_project: "engram-app".to_string(), project: Some("App".to_string()), rows: 1 },
            ]
        );
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_evaluation_ingest_records_and_checks_its_embedding_contract() {
        let dir = crate::test_dir::test_dir();
        let ingest = EvalIngest::open(dir.path(), &EvalEmbedder::fake(), dir.path()).await.unwrap();
        let runtime = ingest.finish().await.unwrap();
        let stored = runtime
            .store
            .conn
            .call(|c| -> rusqlite::Result<_> { crate::memory::projects::inspect::contract(c) })
            .await
            .unwrap();
        assert_eq!(stored.map(|s| s.model_id), Some(fake_identity().model_id));
        runtime.close().await.expect("the store closes");
        drop(runtime);

        let refused = EvalIngest::open(dir.path(), &placed_embedder(), dir.path()).await;

        assert!(matches!(&refused, Err(EvalError::Open(e)) if e.contains("placed-by-first-word")), "{:?}", refused.err());
    }

    // --- resolve_cases ----------------------------------------------------

    fn case(project: Option<&str>, origins: &[&str]) -> EvalCaseRef {
        EvalCaseRef {
            id: "c1".to_string(),
            project: project.map(str::to_string),
            origins: origins.iter().map(|o| o.to_string()).collect(),
        }
    }

    async fn run_sql(store: &EvalStore, statements: String) {
        store.0.conn.call(move |c| c.execute_batch(&statements)).await.unwrap();
    }

    /// Marks `ids` as the rows an import of `origin` wrote.
    async fn imported_from(store: &EvalStore, origin: &str, ids: &[i64]) {
        let ids = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(", ");
        run_sql(store, format!("UPDATE memory SET source = 'import', created_by_ref = '{origin}' WHERE id IN ({ids})"))
            .await;
    }

    #[tokio::test]
    async fn a_project_name_resolves_to_each_backgrounds_own_id() {
        for id in ["app-1111", "app-2222"] {
            let dir = crate::test_dir::test_dir();
            let store = EvalStore::open(dir.path()).await.unwrap();
            put_row(&store, Some("a"), Some(id), MemoryType::SemanticFact, "a row of the app", at_cosine(0.9)).await;
            run_sql(&store, format!("UPDATE project SET name = 'App' WHERE id = '{id}'")).await;

            let resolved = store.resolve_cases(&[case(Some("app"), &[])]).await.unwrap();

            assert_eq!(resolved[0].project_id.as_deref(), Some(id));
            store.close().await.unwrap();
        }
    }

    #[tokio::test]
    async fn an_ambiguous_or_unknown_project_name_is_refused() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        for id in ["app-1111", "app-2222", "gone-3333"] {
            put_row(&store, Some("a"), Some(id), MemoryType::SemanticFact, &format!("a row of {id}"), at_cosine(0.9)).await;
        }
        run_sql(
            &store,
            "UPDATE project SET name = 'App' WHERE id IN ('app-1111', 'app-2222'); \
             UPDATE project SET deleted_at = 1 WHERE id = 'gone-3333';"
                .to_string(),
        )
        .await;

        let ambiguous = store.resolve_cases(&[case(Some("APP"), &[])]).await.unwrap_err();
        assert!(matches!(&ambiguous, EvalResolveError::AmbiguousProject { case, .. } if case == "c1"), "{ambiguous:?}");
        let unknown = store.resolve_cases(&[case(Some("nowhere"), &[])]).await.unwrap_err();
        assert!(matches!(unknown, EvalResolveError::UnknownProject { .. }), "{unknown:?}");
        let deleted = store.resolve_cases(&[case(Some("gone-3333"), &[])]).await.unwrap_err();
        assert!(matches!(deleted, EvalResolveError::DeletedProject { .. }), "{deleted:?}");
        assert!(deleted.to_string().contains("c1"), "{deleted}");
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_origin_resolves_to_every_live_piece_of_its_save() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        let texts = [
            "The ferry to the island leaves at nine in the morning from the north pier, and the return is at six.",
            "and the return is at six in the evening, but on the weekends there is a second one that leaves at noon.",
            "that leaves at noon and comes back with the last of the tourists who stayed for the market in the square.",
        ];
        let mut pieces = Vec::new();
        for text in texts {
            pieces.push(put_row(&store, Some("migrated"), Some("p"), MemoryType::SemanticFact, text, at_cosine(0.9)).await);
        }
        store
            .0
            .link_pieces(pieces.iter().map(|&memory_id| StoredPiece { memory_id, context: String::new() }).collect())
            .await
            .unwrap();
        imported_from(&store, "engram:ferry", &pieces).await;
        let native = put_row(&store, Some("claude-code"), Some("p"), MemoryType::SemanticFact, "a native row", at_cosine(0.8)).await;
        run_sql(&store, format!("UPDATE memory SET created_by_ref = 'engram:ferry' WHERE id = {native}")).await;

        let resolved = store.resolve_cases(&[case(Some("p"), &["engram:ferry"])]).await.unwrap();

        let save = &resolved[0].expected[0];
        assert_eq!(save.rows, pieces);
        assert_eq!(save.memory_type, "semantic_fact");
        assert_eq!(save.text, join_pieces(&texts));
        assert_eq!(save.lang, "en");
        assert!(!save.is_last_summary);
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_origin_without_a_live_row_is_refused() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        let replaced = put_row(&store, Some("migrated"), None, MemoryType::SemanticFact, "an older note", at_cosine(0.9)).await;
        imported_from(&store, "engram:old", &[replaced]).await;
        run_sql(&store, format!("UPDATE memory SET status = 'superseded' WHERE id = {replaced}")).await;

        for origin in ["engram:missing", "engram:old"] {
            let refused = store.resolve_cases(&[case(None, &[origin])]).await.unwrap_err();

            assert!(matches!(&refused, EvalResolveError::NoLiveRow { origin: o, .. } if o == origin), "{refused:?}");
        }
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn an_expected_save_outside_the_case_project_is_refused() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        let fact = MemoryType::SemanticFact;
        put_row(&store, Some("a"), Some("p"), fact, "a row of p", at_cosine(0.9)).await;
        let in_q = put_row(&store, Some("migrated"), Some("q"), fact, "a row of q", at_cosine(0.9)).await;
        let preference =
            put_row(&store, Some("migrated"), Some("q"), MemoryType::UserPreference, "a preference of q", at_cosine(0.9)).await;
        let unscoped = put_row(&store, Some("migrated"), None, fact, "a row of none", at_cosine(0.9)).await;
        imported_from(&store, "engram:q", &[in_q]).await;
        imported_from(&store, "engram:preference", &[preference]).await;
        imported_from(&store, "engram:none", &[unscoped]).await;

        let refused = store.resolve_cases(&[case(Some("p"), &["engram:q"])]).await.unwrap_err();
        assert!(matches!(refused, EvalResolveError::OutsideProject { .. }), "{refused:?}");

        let read = store.resolve_cases(&[case(Some("p"), &["engram:preference", "engram:none"])]).await.unwrap();
        assert_eq!(read[0].expected.len(), 2);
        assert!(store.resolve_cases(&[case(None, &["engram:q"])]).await.is_ok());
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn a_resolved_save_says_whether_it_is_the_last_summary_of_its_project() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.unwrap();
        let summary = MemoryType::SessionSummary;
        let older = put_row(&store, Some("migrated"), Some("p"), summary, "the older session", at_cosine(0.9)).await;
        let newer = put_row(&store, Some("migrated"), Some("p"), summary, "the newer session", at_cosine(0.9)).await;
        imported_from(&store, "engram:older", &[older]).await;
        imported_from(&store, "engram:newer", &[newer]).await;
        run_sql(&store, format!("UPDATE memory SET created_at = created_at - 86400000 WHERE id = {older}")).await;

        let resolved = store.resolve_cases(&[case(Some("p"), &["engram:older", "engram:newer"])]).await.unwrap();

        assert_eq!(resolved[0].expected.iter().map(|s| s.is_last_summary).collect::<Vec<_>>(), vec![false, true]);
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn lexical_search_ranks_by_bm25_without_vectors() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.expect("open must succeed");
        let mut query = vec![0.0_f32; 384];
        query[0] = 1.0;
        let mut far = vec![0.0_f32; 384];
        far[1] = 1.0;
        let word = store.insert("a", "the ferry schedule for zanzibar", "chat_message", 3.0, far, 0).await.unwrap();
        let near = store.insert("a", "the ferry schedule for the island", "chat_message", 3.0, query.clone(), 0).await.unwrap();

        assert_eq!(store.lexical_search("zanzibar", "a", 10, 1.0, false).await, vec![word]);
        let both = store.lexical_search("ferry schedule", "a", 10, 1.0, false).await;
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(both.contains(&near));
        assert!(store.lexical_search("zanzibar", "someone-else", 10, 1.0, false).await.is_empty());
        store.close().await.unwrap();
    }

    #[tokio::test]
    async fn lexical_search_brings_another_inflection_with_stem_terms() {
        let dir = crate::test_dir::test_dir();
        let store = EvalStore::open(dir.path()).await.expect("open must succeed");
        let mut v = vec![0.0_f32; 384];
        v[0] = 1.0;
        let row = store.insert("a", "the deployment of the ferry", "chat_message", 3.0, v.clone(), 0).await.unwrap();
        store.insert("a", "nothing about it", "chat_message", 3.0, v, 0).await.unwrap();

        assert!(store.lexical_search("deployed", "a", 10, 1.0, false).await.is_empty());
        assert_eq!(store.lexical_search("deployed", "a", 10, 1.0, true).await, vec![row]);
        store.close().await.unwrap();
    }
}
