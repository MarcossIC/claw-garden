//! An index of each registered project's documentation and code: its Markdown
//! files and manifests split by heading, its source split along its syntax
//! tree, embedded and searchable by meaning and by term.
//!
//! Derived from the files on disk and rebuilt from them at will. Nothing here
//! reads or writes a memory.

pub(crate) mod chunk;
pub(crate) mod code;
pub mod corpus;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::memory::chunker::token_splitter::TokenSplitter;
use crate::memory::clock::TimestampMs;
use crate::memory::embedder::{longest_first, passage_token_counts, EmbedError, EmbedRole, Embedder, EMBED_BATCH};
use crate::memory::redact::redact;
use crate::memory::search::{fts_match_expression, MAX_LEXICAL_TOKENS};
use crate::memory::vector::to_unit;
use crate::memory::{MemoryStore, StorageError};

use tokenizers::Tokenizer;

use chunk::{chunk_manifest, chunk_markdown, Passage};
use code::chunk_code;
use corpus::{CorpusError, DocFile, DocKind};

/// How old the last refresh of a project may be before a search refreshes it
/// again. Long enough that a burst of searches walks the tree once; short
/// enough that a doc edited during a session is found in its new form.
pub(crate) const REFRESH_INTERVAL: Duration = Duration::from_secs(60);

/// Passages each channel of a search proposes before fusion. With a top of 20
/// at most, 50 per channel leaves room for a passage that only one channel
/// ranks high.
pub(crate) const CANDIDATES_PER_CHANNEL: usize = 50;

/// The constant of reciprocal rank fusion. 60 is the value the method was
/// published with; it flattens the gap between the first ranks so that two
/// channels agreeing on a passage outweigh one channel's favourite.
const RRF_K: f64 = 60.0;

#[derive(Debug, thiserror::Error)]
pub enum DocIndexError {
    #[error("project {0} has no registered root")]
    UnknownProject(String),
    /// Registered, but only as a label for memories: the user never let the
    /// daemon read its files.
    #[error("{} is not a project the daemon may read", .0.display())]
    NotAccepted(PathBuf),
    #[error(transparent)]
    Corpus(#[from] CorpusError),
    #[error("embedding {path} failed: {source}")]
    Embed {
        path: String,
        #[source]
        source: EmbedError,
    },
    /// One vector of the doc was not usable: of the doc, not of the embedder,
    /// so a refresh skips the doc and goes on.
    #[error("the embedder returned an unusable vector for {path}: {reason}")]
    Vector { path: String, reason: String },
    #[error("the embedder returned {vectors} vectors for the {passages} passages of {path}")]
    VectorCount { path: String, vectors: usize, passages: usize },
    #[error("embedding the query failed: {0}")]
    Query(String),
    #[error("documentation index store error: {0}")]
    Store(StorageError),
}

impl From<tokio_rusqlite::Error> for DocIndexError {
    fn from(e: tokio_rusqlite::Error) -> Self {
        DocIndexError::Store(e.into())
    }
}

/// What one refresh did, counted in docs except for `passages` and `reused`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefreshReport {
    /// Docs on disk that were read.
    pub docs: usize,
    pub indexed: usize,
    pub unchanged: usize,
    pub removed: usize,
    /// Too large, past the cap, or not UTF-8.
    pub skipped: usize,
    /// Passages written by this refresh.
    pub passages: usize,
    /// Of `passages`, those whose vector was kept from the doc's earlier
    /// version instead of embedded again.
    pub reused: usize,
    /// Docs left as they were because a vector of theirs was unusable; the
    /// next refresh tries them again.
    pub failed: Vec<FailedDoc>,
}

/// What a refresh spent in each phase of one doc.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DocPhases {
    pub read: Duration,
    pub mask: Duration,
    pub split: Duration,
    pub lookup: Duration,
    pub embed: Duration,
    pub write: Duration,
}

impl DocPhases {
    fn plus(self, other: Self) -> Self {
        Self {
            read: self.read + other.read,
            mask: self.mask + other.mask,
            split: self.split + other.split,
            lookup: self.lookup + other.lookup,
            embed: self.embed + other.embed,
            write: self.write + other.write,
        }
    }
}

/// The phases of one doc a refresh went through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocTiming {
    /// Relative to the project root, `/`-separated.
    pub path: String,
    pub kind: DocKind,
    /// Passages the doc wrote: none for a doc that was not read or was left
    /// as it was.
    pub passages: usize,
    pub phases: DocPhases,
}

/// Where a refresh spent its time. Kept apart from [`RefreshReport`], which
/// tests compare for equality and so cannot depend on the clock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RefreshTiming {
    /// Walking, reading and hashing the whole tree, the stored fingerprints
    /// and the plan: once per refresh, not per doc.
    pub scan: Duration,
    pub docs: Vec<DocTiming>,
    /// Dropping the docs that are gone.
    pub remove: Duration,
}

impl RefreshTiming {
    /// The phases summed over the docs, with the removal counted as a write.
    pub fn phases(&self) -> DocPhases {
        let mut sum = self.docs.iter().fold(DocPhases::default(), |acc, d| acc.plus(d.phases));
        sum.write += self.remove;
        sum
    }
}

/// A finished refresh: what it did and where it spent its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshRun {
    pub report: RefreshReport,
    pub timing: RefreshTiming,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedDoc {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(any(test, feature = "testing"))]
pub enum RefreshOutcome {
    Refreshed(RefreshReport),
    /// Another refresh of the project was running; this one did nothing.
    AlreadyRunning,
}

/// What the index holds for one doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    pub path: String,
    pub hash: String,
    pub model_id: String,
}

/// Which docs a refresh rewrites, leaves alone and drops.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Plan {
    pub index: Vec<String>,
    pub keep: usize,
    pub remove: Vec<String>,
}

/// Decides a refresh from the `(path, sha256)` of every doc on disk and what
/// the index holds. A doc is rewritten when it is new, its bytes changed, or
/// its vectors came from another model.
pub(crate) fn plan_refresh(disk: &[(String, String)], stored: &[Fingerprint], model_id: &str) -> Plan {
    let stored_by_path: HashMap<&str, &Fingerprint> =
        stored.iter().map(|f| (f.path.as_str(), f)).collect();
    let mut plan = Plan::default();
    for (path, hash) in disk {
        match stored_by_path.get(path.as_str()) {
            Some(f) if f.hash == *hash && f.model_id == model_id => plan.keep += 1,
            _ => plan.index.push(path.clone()),
        }
    }
    let on_disk: HashSet<&str> = disk.iter().map(|(p, _)| p.as_str()).collect();
    plan.remove = stored.iter().filter(|f| !on_disk.contains(f.path.as_str())).map(|f| f.path.clone()).collect();
    plan
}

/// Whether a project whose last refresh started at `last_started` is due for
/// another at `now`.
pub(crate) fn needs_refresh(last_started: Option<Instant>, now: Instant, interval: Duration) -> bool {
    last_started.is_none_or(|t| now.saturating_duration_since(t) >= interval)
}

/// Who started a refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshTrigger {
    /// A registration of the project that asked for its index.
    Registration,
    /// A search over an index whose last refresh was [`REFRESH_INTERVAL`] ago.
    Search,
}

impl RefreshTrigger {
    pub fn as_str(self) -> &'static str {
        match self {
            RefreshTrigger::Registration => "registration",
            RefreshTrigger::Search => "search",
        }
    }
}

/// What a refresh found it has to do, in files, once it walked the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedRefresh {
    pub index: usize,
    pub unchanged: usize,
    pub remove: usize,
}

/// What a refresh tells whoever watches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefreshStep {
    /// Once, before the first file of the plan.
    Planned(PlannedRefresh),
    /// A file of the plan was written, or left as it was because it could
    /// not be read or a vector of its was unusable.
    FileDone,
}

/// A refresh that runs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RunningRefresh {
    pub trigger: RefreshTrigger,
    pub started_at_ms: i64,
    /// Files of the plan already written or left as they were.
    pub files_done: usize,
    /// Files the plan indexes; `None` while the tree is still being walked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_total: Option<usize>,
}

/// A [`RefreshReport`] in counts alone.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RefreshCounts {
    pub docs: usize,
    pub indexed: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub passages: usize,
    pub reused: usize,
}

impl From<&RefreshReport> for RefreshCounts {
    fn from(r: &RefreshReport) -> Self {
        RefreshCounts {
            docs: r.docs,
            indexed: r.indexed,
            unchanged: r.unchanged,
            removed: r.removed,
            skipped: r.skipped,
            failed: r.failed.len(),
            passages: r.passages,
            reused: r.reused,
        }
    }
}

/// A refresh that ran to its end: `report` when it succeeded, `error` when
/// it failed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct FinishedRefresh {
    pub trigger: RefreshTrigger,
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<RefreshCounts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// A project's index as the daemon's health shows it: the refresh that runs
/// and the last one that ended, both since the daemon started.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct IndexStatus {
    pub project_id: String,
    pub indexing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<RunningRefresh>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<FinishedRefresh>,
}

#[derive(Debug, Default, Clone)]
struct Progress {
    /// Decides when the next refresh is due; `current` and `last` carry the
    /// times that are shown.
    last_started: Option<Instant>,
    /// The claimed refresh, until its guard is dropped.
    current: Option<RunningRefresh>,
    /// The last refresh that ran to its end; one that fails keeps its cause
    /// here until another ends.
    last: Option<FinishedRefresh>,
}

impl Progress {
    fn claim(&mut self, trigger: RefreshTrigger) -> i64 {
        let started_at_ms = TimestampMs::now().as_millis_i64();
        self.last_started = Some(Instant::now());
        self.current = Some(RunningRefresh { trigger, started_at_ms, files_done: 0, files_total: None });
        started_at_ms
    }
}

/// Which projects are being refreshed, how far each is and how its last
/// refresh ended, so one project is never refreshed twice at once, a search
/// knows whether to refresh first and the daemon can show the work.
#[derive(Debug, Default)]
pub struct DocIndex {
    projects: Mutex<HashMap<String, Progress>>,
    /// Woken whenever any project's refresh ends.
    finished: tokio::sync::Notify,
}

/// Marks a project's refresh as running for as long as it lives, also when
/// the refresh fails or its task is dropped.
pub struct RefreshGuard {
    index: Arc<DocIndex>,
    project_id: String,
    trigger: RefreshTrigger,
    started_at_ms: i64,
}

impl Drop for RefreshGuard {
    fn drop(&mut self) {
        let mut projects = self.index.projects.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = projects.get_mut(&self.project_id) {
            p.current = None;
        }
        drop(projects);
        self.index.finished.notify_waiters();
    }
}

impl RefreshGuard {
    pub fn trigger(&self) -> RefreshTrigger {
        self.trigger
    }

    /// Brings the project's index in step with its registered root, calling
    /// `planned` once the refresh knows its plan, and keeps how far it is and
    /// how it ended for [`DocIndex::statuses`] and [`DocIndex::last_error`].
    /// The end is written before the claim is released, so whoever waited
    /// for it reads it already there.
    pub async fn run(
        self,
        store: &MemoryStore,
        embedder: &dyn Embedder,
        tokenizer: Option<Arc<tokenizers::Tokenizer>>,
        planned: &(dyn Fn(PlannedRefresh) + Sync),
    ) -> Result<RefreshRun, DocIndexError> {
        let watch = |step: RefreshStep| {
            self.note(step);
            if let RefreshStep::Planned(plan) = step {
                planned(plan);
            }
        };
        let result = async {
            let root = root_of(store, &self.project_id).await?;
            let splitter = match tokenizer {
                Some(tok) => TokenSplitter::with_tokenizer(tok),
                None => TokenSplitter::fallback(),
            };
            refresh(store, embedder, &splitter, &self.project_id, &root, &HashSet::new(), &watch).await
        }
        .await;
        let finished = FinishedRefresh {
            trigger: self.trigger,
            started_at_ms: self.started_at_ms,
            finished_at_ms: TimestampMs::now().as_millis_i64(),
            report: result.as_ref().ok().map(|run| RefreshCounts::from(&run.report)),
            error: result.as_ref().err().map(ToString::to_string),
        };
        let mut projects = self.index.projects.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = projects.get_mut(&self.project_id) {
            p.last = Some(finished);
        }
        drop(projects);
        result
    }

    fn note(&self, step: RefreshStep) {
        let mut projects = self.index.projects.lock().unwrap_or_else(|e| e.into_inner());
        let Some(current) = projects.get_mut(&self.project_id).and_then(|p| p.current.as_mut()) else {
            return;
        };
        match step {
            RefreshStep::Planned(plan) => current.files_total = Some(plan.index),
            RefreshStep::FileDone => current.files_done += 1,
        }
    }
}

impl DocIndex {
    /// Claims the refresh a registration of the project asks for, or `None`
    /// if one is already running.
    pub fn begin(self: &Arc<Self>, project_id: &str) -> Option<RefreshGuard> {
        let mut projects = self.projects.lock().unwrap_or_else(|e| e.into_inner());
        let progress = projects.entry(project_id.to_string()).or_default();
        if progress.current.is_some() {
            return None;
        }
        Some(self.guard(project_id, progress, RefreshTrigger::Registration))
    }

    fn guard(self: &Arc<Self>, project_id: &str, progress: &mut Progress, trigger: RefreshTrigger) -> RefreshGuard {
        let started_at_ms = progress.claim(trigger);
        RefreshGuard { index: self.clone(), project_id: project_id.to_string(), trigger, started_at_ms }
    }

    /// Claims the project's refresh if a search at `now` should start one
    /// (see [`DocIndex::is_due`]), checked and claimed under one lock so two
    /// searches never both start it.
    pub fn begin_if_due(self: &Arc<Self>, project_id: &str, now: Instant) -> Option<RefreshGuard> {
        let mut projects = self.projects.lock().unwrap_or_else(|e| e.into_inner());
        let progress = projects.entry(project_id.to_string()).or_default();
        if progress.current.is_some() || !needs_refresh(progress.last_started, now, REFRESH_INTERVAL) {
            return None;
        }
        Some(self.guard(project_id, progress, RefreshTrigger::Search))
    }

    pub fn is_running(&self, project_id: &str) -> bool {
        self.progress(project_id).current.is_some()
    }

    /// Every project a refresh was claimed for since the daemon started, by
    /// id. Read from memory alone: health calls it without touching the store.
    pub fn statuses(&self) -> Vec<IndexStatus> {
        let projects = self.projects.lock().unwrap_or_else(|e| e.into_inner());
        let mut all: Vec<IndexStatus> = projects
            .iter()
            .map(|(id, p)| IndexStatus {
                project_id: id.clone(),
                indexing: p.current.is_some(),
                current: p.current.clone(),
                last: p.last.clone(),
            })
            .collect();
        drop(projects);
        all.sort_by(|a, b| a.project_id.cmp(&b.project_id));
        all
    }

    /// Whether a search at `now` should refresh the project first: none is
    /// running and the last one started [`REFRESH_INTERVAL`] ago, or never.
    #[cfg(any(test, feature = "testing"))]
    pub fn is_due(&self, project_id: &str, now: Instant) -> bool {
        let p = self.progress(project_id);
        p.current.is_none() && needs_refresh(p.last_started, now, REFRESH_INTERVAL)
    }

    /// Waits until no refresh of the project is running, or `limit` passed.
    /// Returns whether it is idle.
    pub async fn wait_idle(&self, project_id: &str, limit: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            // Registered before the check, so an end that lands between the
            // check and the await still wakes this waiter.
            let finished = self.finished.notified();
            tokio::pin!(finished);
            finished.as_mut().enable();
            if !self.is_running(project_id) {
                return true;
            }
            if tokio::time::timeout_at(deadline, finished).await.is_err() {
                return !self.is_running(project_id);
            }
        }
    }

    /// Why the project's last finished refresh failed, until one succeeds.
    pub fn last_error(&self, project_id: &str) -> Option<String> {
        self.progress(project_id).last.and_then(|last| last.error)
    }

    fn progress(&self, project_id: &str) -> Progress {
        let projects = self.projects.lock().unwrap_or_else(|e| e.into_inner());
        projects.get(project_id).cloned().unwrap_or_default()
    }

    /// Brings the project's index in step with its registered root, unless a
    /// refresh of it is already running. `tokenizer` is the ingest's, so a
    /// passage is capped by the same count a memory is; without it passages
    /// are capped by bytes.
    #[cfg(any(test, feature = "testing"))]
    pub async fn try_refresh(
        self: &Arc<Self>,
        store: &MemoryStore,
        embedder: &dyn Embedder,
        tokenizer: Option<Arc<tokenizers::Tokenizer>>,
        project_id: &str,
    ) -> Result<RefreshOutcome, DocIndexError> {
        let Some(guard) = self.begin(project_id) else {
            return Ok(RefreshOutcome::AlreadyRunning);
        };
        guard.run(store, embedder, tokenizer, &|_| {}).await.map(|run| RefreshOutcome::Refreshed(run.report))
    }
}

/// One passage a search found.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DocHit {
    pub path: String,
    pub breadcrumb: String,
    /// The passage's body, without the breadcrumb.
    pub text: String,
    pub score: f64,
}

/// The passages of the doc at `path`, from its masked text, split as its
/// kind is.
pub(crate) fn passages(kind: DocKind, path: &str, masked: &str, splitter: &TokenSplitter) -> Vec<Passage> {
    match kind {
        DocKind::Markdown => chunk_markdown(path, masked, splitter),
        DocKind::Manifest => chunk_manifest(path, masked, splitter),
        DocKind::Code(lang) => chunk_code(path, masked, lang, splitter),
    }
}

/// Reciprocal rank fusion of two ranked id lists: each list adds
/// `1 / (RRF_K + rank)` to an id, rank from 1. Highest total first, ties by
/// lower id, at most `limit`.
pub(crate) fn fuse(dense: &[i64], lexical: &[i64], limit: usize) -> Vec<(i64, f64)> {
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for list in [dense, lexical] {
        for (rank, id) in list.iter().enumerate() {
            *scores.entry(*id).or_default() += 1.0 / (RRF_K + (rank + 1) as f64);
        }
    }
    let mut fused: Vec<(i64, f64)> = scores.into_iter().collect();
    fused.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    fused.truncate(limit);
    fused
}

/// The passages of `project_id` that best answer `query`, by meaning (the
/// nearest vectors) and by term (BM25), fused by rank.
pub async fn search(
    store: &MemoryStore,
    embedder: &dyn Embedder,
    project_id: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<DocHit>, DocIndexError> {
    let vector = embedder
        .embed_with_role(query, EmbedRole::Query)
        .await
        .map_err(|e| DocIndexError::Query(e.to_string()))?;
    let vector = to_unit(&vector).map_err(|e| DocIndexError::Query(e.to_string()))?;
    let bytes = le_bytes(&vector);
    let expression = fts_match_expression(query, MAX_LEXICAL_TOKENS);
    let project_id = project_id.to_string();
    Ok(store
        .conn
        .call(move |c| -> rusqlite::Result<Vec<DocHit>> {
            let k = CANDIDATES_PER_CHANNEL as i64;
            let dense: Vec<i64> = c
                .prepare(
                    "SELECT rowid FROM project_doc_vectors \
                     WHERE embedding MATCH ?1 AND k = ?2 AND project_id = ?3 ORDER BY distance",
                )?
                .query_map(rusqlite::params![bytes, k, project_id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            let lexical: Vec<i64> = match &expression {
                Some(expression) => c
                    .prepare(
                        "SELECT rowid FROM project_doc_fts \
                         WHERE project_doc_fts MATCH ?1 AND project_id = ?2 ORDER BY rank LIMIT ?3",
                    )?
                    .query_map(rusqlite::params![expression, project_id, k], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?,
                None => Vec::new(),
            };
            let mut stmt = c.prepare("SELECT path, breadcrumb, body FROM project_doc_chunk WHERE id = ?1")?;
            fuse(&dense, &lexical, limit)
                .into_iter()
                .map(|(id, score)| {
                    stmt.query_row([id], |r| {
                        Ok(DocHit { path: r.get(0)?, breadcrumb: r.get(1)?, text: r.get(2)?, score })
                    })
                })
                .collect()
        })
        .await?)
}

/// How many docs the project's index holds.
pub async fn doc_count(store: &MemoryStore, project_id: &str) -> Result<usize, DocIndexError> {
    let id = project_id.to_string();
    let n: i64 = store
        .conn
        .call(move |c| c.query_row("SELECT COUNT(*) FROM project_doc_file WHERE project_id = ?1", [id], |r| r.get(0)))
        .await?;
    Ok(n as usize)
}

struct ScannedDoc {
    file: DocFile,
    hash: String,
}

struct Scan {
    docs: Vec<ScannedDoc>,
    skipped: usize,
}

fn scan(root: &Path, left_out: &HashSet<String>) -> Result<Scan, CorpusError> {
    let walk = corpus::walk(root)?;
    let mut scan = Scan { docs: Vec::with_capacity(walk.docs.len()), skipped: walk.skipped };
    for file in walk.docs.into_iter().filter(|f| !left_out.contains(&f.path)) {
        match corpus::read(&file) {
            Some((_, hash)) => scan.docs.push(ScannedDoc { file, hash }),
            None => scan.skipped += 1,
        }
    }
    Ok(scan)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f)
        .await
        .unwrap_or_else(|e| std::panic::resume_unwind(e.into_panic()))
}

/// Brings the index of `project_id` up to the docs under `root`, treating the
/// relative paths in `left_out` as absent. The daemon leaves none out. `watch`
/// hears the plan and each of its files as it is done.
pub(crate) async fn refresh(
    store: &MemoryStore,
    embedder: &dyn Embedder,
    splitter: &TokenSplitter,
    project_id: &str,
    root: &Path,
    left_out: &HashSet<String>,
    watch: &(dyn Fn(RefreshStep) + Sync),
) -> Result<RefreshRun, DocIndexError> {
    let mut mark = Instant::now();
    // Walked before anything is read from the index: a root that is gone must
    // fail here, not read as an empty tree whose plan drops every doc.
    let (root_buf, left_out) = (root.to_path_buf(), left_out.clone());
    let scan = blocking(move || scan(&root_buf, &left_out)).await?;
    let stored = fingerprints(store, project_id).await?;
    let disk: Vec<(String, String)> = scan.docs.iter().map(|d| (d.file.path.clone(), d.hash.clone())).collect();
    let model_id = embedder.model_id().to_string();
    let plan = plan_refresh(&disk, &stored, &model_id);
    watch(RefreshStep::Planned(PlannedRefresh { index: plan.index.len(), unchanged: plan.keep, remove: plan.remove.len() }));

    let mut report = RefreshReport {
        docs: disk.len(),
        unchanged: plan.keep,
        skipped: scan.skipped,
        ..Default::default()
    };
    let files: HashMap<&str, &DocFile> = scan.docs.iter().map(|d| (d.file.path.as_str(), &d.file)).collect();
    let indexed_before: HashSet<&str> = stored.iter().map(|f| f.path.as_str()).collect();
    let mut timing = RefreshTiming { scan: lap(&mut mark), ..Default::default() };
    let target = Target { store, embedder, tokenizer: splitter.tokenizer(), project_id, model_id: &model_id, watch };
    let mut queue = Queue::new(QUEUE_PASSAGES);
    let mut waiting: Vec<QueuedDoc> = Vec::new();
    for path in &plan.index {
        let file = files[path.as_str()].clone();
        let kind = file.kind;
        // Read again rather than kept from the scan, so a refresh holds only
        // the docs of its queue, which `QUEUE_PASSAGES` bounds (a doc past it
        // goes alone), not the whole tree. The hash stored is the one of the
        // bytes actually indexed.
        let read = blocking(move || corpus::read(&file)).await;
        let mut phases = DocPhases { read: lap(&mut mark), ..Default::default() };
        let Some((text, hash)) = read else {
            report.skipped += 1;
            timing.docs.push(DocTiming { path: path.clone(), kind, passages: 0, phases });
            watch(RefreshStep::FileDone);
            continue;
        };
        let masked = redact(&text).text;
        phases.mask = lap(&mut mark);
        let passages = passages(kind, path, &masked, splitter);
        phases.split = lap(&mut mark);
        // A new doc has nothing stored to reuse, so it does not ask.
        let kept = if indexed_before.contains(path.as_str()) {
            stored_vectors(store, project_id, path, &model_id).await?
        } else {
            HashMap::new()
        };
        let reuse = reuse_plan(&passages, &kept);
        let to_embed: Vec<String> = reuse.to_embed.iter().map(|&i| passages[i].indexed_text()).collect();
        let reused = passages.len() - to_embed.len();
        phases.lookup = lap(&mut mark);
        let flush = queue.admit(passages.len());
        if flush.before {
            write_queued(&target, std::mem::take(&mut waiting), &mut report, &mut timing, &mut mark).await?;
        }
        waiting.push(QueuedDoc { path: path.clone(), kind, hash, passages, reuse, to_embed, reused, phases });
        if flush.after {
            write_queued(&target, std::mem::take(&mut waiting), &mut report, &mut timing, &mut mark).await?;
        }
    }
    write_queued(&target, waiting, &mut report, &mut timing, &mut mark).await?;
    remove_docs(store, project_id, plan.remove.clone()).await?;
    report.removed = plan.remove.len();
    timing.remove = lap(&mut mark);
    Ok(RefreshRun { report, timing })
}

/// The most passages the queue of a refresh holds before it embeds them. A
/// doc with more passages than the limit goes in a flush of its own, except
/// while the limit still grows and the queue was not empty: the flush before
/// the doc doubles the limit, and if the doc is still under the new limit the
/// docs after it join it. At this cap a doc past it is always alone.
pub(crate) const QUEUE_PASSAGES: usize = 512;

/// What the queue of a refresh decides about a doc that arrives.
#[derive(Debug, PartialEq, Eq)]
struct Flush {
    before: bool,
    after: bool,
}

/// The passages a queue holds and the flushes it has made: all it needs to
/// say when to flush. Its limit starts at one batch and doubles with each
/// flush up to `cap`, so the first docs of a first index become searchable
/// after one batch instead of after the first `cap` passages.
struct Queue {
    cap: usize,
    held: usize,
    flushes: usize,
}

impl Queue {
    fn new(cap: usize) -> Self {
        Queue { cap, held: 0, flushes: 0 }
    }

    fn limit(&self) -> usize {
        (EMBED_BATCH << self.flushes.min(16)).min(self.cap)
    }

    fn flush(&mut self) {
        self.held = 0;
        self.flushes += 1;
    }

    fn admit(&mut self, passages: usize) -> Flush {
        if passages == 0 {
            return Flush { before: false, after: false };
        }
        let before = self.held > 0 && self.held + passages > self.limit();
        if before {
            self.flush();
        }
        self.held += passages;
        let after = self.held >= self.limit();
        if after {
            self.flush();
        }
        Flush { before, after }
    }
}

/// The docs, by position, that share each call of a queue with `cap`.
#[cfg(any(test, feature = "eval"))]
pub(crate) fn queue_groups(cap: usize, passages_per_doc: &[usize]) -> Vec<Vec<usize>> {
    let mut queue = Queue::new(cap);
    let (mut groups, mut open) = (Vec::new(), Vec::new());
    for (k, &n) in passages_per_doc.iter().enumerate() {
        let flush = queue.admit(n);
        if flush.before {
            groups.push(std::mem::take(&mut open));
        }
        open.push(k);
        if flush.after {
            groups.push(std::mem::take(&mut open));
        }
    }
    if !open.is_empty() {
        groups.push(open);
    }
    groups
}

/// The time since `mark`, which moves to now: consecutive laps leave no work
/// between them unmeasured.
fn lap(mark: &mut Instant) -> Duration {
    let now = Instant::now();
    now.duration_since(std::mem::replace(mark, now))
}

/// Which vectors of a doc's new passages come from its stored version and
/// which passages are left to embed.
#[derive(Debug, PartialEq, Eq)]
struct Reuse {
    /// Per passage, the stored blob of its text, if there is one.
    vectors: Vec<Option<Vec<u8>>>,
    /// The passages with no stored blob, in order.
    to_embed: Vec<usize>,
}

/// Matches each passage to the vector stored for its whole `indexed_text`, so a
/// text that repeats takes the same blob in every passage that has it.
fn reuse_plan(passages: &[Passage], stored: &HashMap<String, Vec<u8>>) -> Reuse {
    let mut reuse = Reuse { vectors: Vec::with_capacity(passages.len()), to_embed: Vec::new() };
    for (i, passage) in passages.iter().enumerate() {
        let blob = stored.get(&passage.indexed_text()).cloned();
        if blob.is_none() {
            reuse.to_embed.push(i);
        }
        reuse.vectors.push(blob);
    }
    reuse
}

/// The vectors of a doc in the order of its passages: the reused ones where
/// they were, `new` (one per `to_embed`, in order) in the rest.
fn fill(reuse: Reuse, new: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut slots = reuse.vectors;
    for (i, vector) in reuse.to_embed.into_iter().zip(new) {
        slots[i] = Some(vector);
    }
    slots.into_iter().flatten().collect()
}

/// The vector of each passage a doc has in the index, by its `indexed_text`,
/// when the doc was embedded by `model_id`; nothing otherwise. Read by value:
/// `replace_doc` gives the passages new row ids.
async fn stored_vectors(
    store: &MemoryStore,
    project_id: &str,
    path: &str,
    model_id: &str,
) -> Result<HashMap<String, Vec<u8>>, DocIndexError> {
    let (project_id, path, model_id) = (project_id.to_string(), path.to_string(), model_id.to_string());
    Ok(store
        .conn
        .call(move |c| -> rusqlite::Result<_> {
            let mut stmt = c.prepare(
                "SELECT c.breadcrumb, c.body, v.embedding \
                 FROM project_doc_chunk c JOIN project_doc_vectors v ON v.rowid = c.id \
                 WHERE c.project_id = ?1 AND c.path = ?2 \
                   AND EXISTS (SELECT 1 FROM project_doc_file f \
                               WHERE f.project_id = ?1 AND f.path = ?2 AND f.model_id = ?3) \
                 ORDER BY c.ordinal",
            )?;
            let rows = stmt.query_map(rusqlite::params![project_id, path, model_id], |r| {
                Ok((Passage { ordinal: 0, breadcrumb: r.get(0)?, body: r.get(1)? }, r.get::<_, Vec<u8>>(2)?))
            })?;
            let mut by_text = HashMap::new();
            for row in rows {
                let (passage, blob) = row?;
                by_text.entry(passage.indexed_text()).or_insert(blob);
            }
            Ok(by_text)
        })
        .await?)
}

/// What a refresh writes to and embeds with, apart from its docs.
struct Target<'a> {
    store: &'a MemoryStore,
    embedder: &'a dyn Embedder,
    tokenizer: Option<&'a Tokenizer>,
    project_id: &'a str,
    model_id: &'a str,
    watch: &'a (dyn Fn(RefreshStep) + Sync),
}

/// A doc read, split and matched with its stored vectors, waiting in the queue
/// for the embedder.
struct QueuedDoc {
    path: String,
    kind: DocKind,
    hash: String,
    passages: Vec<Passage>,
    reuse: Reuse,
    /// The texts of `reuse.to_embed`; the flush takes them.
    to_embed: Vec<String>,
    reused: usize,
    /// Everything but `embed` and `write`, which come with the flush.
    phases: DocPhases,
}

/// Embeds the texts of the queued docs in one call, then writes each doc in
/// the order it was queued, so row ids and the report come out as if each doc
/// had been written on its own. A doc with an unusable vector goes to
/// `report.failed`; an embedder error ends the refresh with none of these docs
/// written.
async fn write_queued(
    target: &Target<'_>,
    mut docs: Vec<QueuedDoc>,
    report: &mut RefreshReport,
    timing: &mut RefreshTiming,
    mark: &mut Instant,
) -> Result<(), DocIndexError> {
    if docs.is_empty() {
        return Ok(());
    }
    let counts: Vec<usize> = docs.iter().map(|d| d.to_embed.len()).collect();
    let texts: Vec<String> = docs.iter_mut().flat_map(|d| std::mem::take(&mut d.to_embed)).collect();
    let owners: Vec<(&str, usize)> = docs.iter().map(|d| d.path.as_str()).zip(counts.iter().copied()).collect();
    let results = embed_passages(target.embedder, target.tokenizer, &owners, texts).await?;
    // With nothing embedded there is nothing to charge: the time stays in the
    // mark for the next lap.
    let shares = if counts.iter().any(|&n| n > 0) { embed_shares(lap(mark), &counts) } else { vec![Duration::ZERO; docs.len()] };
    for ((mut doc, result), share) in docs.into_iter().zip(results).zip(shares) {
        doc.phases.embed = share;
        let new = match result {
            Ok(vectors) => vectors,
            Err(DocIndexError::Vector { path, reason }) => {
                report.failed.push(FailedDoc { path, reason });
                timing.docs.push(DocTiming { path: doc.path, kind: doc.kind, passages: 0, phases: doc.phases });
                (target.watch)(RefreshStep::FileDone);
                continue;
            }
            Err(e) => return Err(e),
        };
        let vectors = fill(doc.reuse, new);
        let written = doc.passages.len();
        report.passages += written;
        report.reused += doc.reused;
        let indexed = IndexedDoc {
            path: doc.path.clone(),
            hash: doc.hash,
            model_id: target.model_id.to_string(),
            passages: doc.passages,
            vectors,
        };
        replace_doc(target.store, target.project_id, indexed).await?;
        report.indexed += 1;
        doc.phases.write = lap(mark);
        timing.docs.push(DocTiming { path: doc.path, kind: doc.kind, passages: written, phases: doc.phases });
        (target.watch)(RefreshStep::FileDone);
    }
    Ok(())
}

/// `total` split among docs by how many texts each had to embed, in whole
/// nanoseconds, so the shares add up to `total`: the rest goes to the last doc
/// with texts, and a doc with none gets nothing. Nothing is split when no doc
/// has texts.
fn embed_shares(total: Duration, texts: &[usize]) -> Vec<Duration> {
    let all: u128 = texts.iter().map(|&n| n as u128).sum();
    let mut shares = vec![0u128; texts.len()];
    if let Some(last) = texts.iter().rposition(|&n| n > 0) {
        let nanos = total.as_nanos();
        for (share, &n) in shares.iter_mut().zip(texts) {
            *share = nanos * n as u128 / all;
        }
        shares[last] += nanos - shares.iter().sum::<u128>();
    }
    shares.into_iter().map(|n| Duration::new((n / 1_000_000_000) as u64, (n % 1_000_000_000) as u32)).collect()
}

/// Embeds `texts`, which are the texts of `owners` one after the other (each
/// owner is a path and how many texts it has), in one call: one blob per
/// text, handed back per owner, or the owner's unusable-vector error. Without
/// texts the embedder is not called. More than one batch of them go to the
/// embedder longest first (see [`passage_order`]). An embedder error, or
/// another number of vectors, fails the whole call, and names the first owner.
async fn embed_passages(
    embedder: &dyn Embedder,
    tokenizer: Option<&Tokenizer>,
    owners: &[(&str, usize)],
    texts: Vec<String>,
) -> Result<Vec<Result<Vec<Vec<u8>>, DocIndexError>>, DocIndexError> {
    if texts.is_empty() {
        return Ok(owners.iter().map(|_| Ok(Vec::new())).collect());
    }
    let first = owners.first().map_or_else(String::new, |(path, _)| path.to_string());
    let count = texts.len();
    let order = passage_order(tokenizer, embedder, &texts);
    let sent = match &order {
        Some(order) => {
            let mut slots: Vec<Option<String>> = texts.into_iter().map(Some).collect();
            order.iter().map(|&k| slots[k].take().expect("each text is sent once")).collect()
        }
        None => texts,
    };
    let vectors = embedder
        .embed_batch(&sent, EmbedRole::Passage)
        .await
        .map_err(|source| DocIndexError::Embed { path: first.clone(), source })?;
    if vectors.len() != count {
        return Err(DocIndexError::VectorCount { path: first, vectors: vectors.len(), passages: count });
    }
    let vectors = match order {
        Some(order) => in_passage_order(&order, vectors),
        None => vectors,
    };
    let mut units = vectors.into_iter().map(|v| to_unit(&v).map(|u| le_bytes(&u)).map_err(|e| e.to_string()));
    Ok(owners
        .iter()
        .map(|&(path, n)| {
            // Taken whole before collecting, so a bad vector does not leave
            // the rest of its doc to the next one.
            let own: Vec<_> = units.by_ref().take(n).collect();
            own.into_iter()
                .collect::<Result<Vec<_>, String>>()
                .map_err(|reason| DocIndexError::Vector { path: path.to_string(), reason })
        })
        .collect())
}

/// The order in which to hand `texts` to the embedder, as indices into them,
/// when they come in more than one batch: from the one with the most tokens to
/// the one with the fewest, so a batch pads its texts to about the same length.
/// Tokens are counted as the model receives them, under the passage prefix and
/// cut to its window. `None` leaves them as they are: one batch pads the same
/// in any order, without a tokenizer there is nothing to count by, and a text
/// that cannot be counted fails in the embedder, which reports it.
pub(crate) fn passage_order(tokenizer: Option<&Tokenizer>, embedder: &dyn Embedder, texts: &[String]) -> Option<Vec<usize>> {
    if texts.len() <= EMBED_BATCH {
        return None;
    }
    let lengths = passage_token_counts(tokenizer?, embedder, texts).ok()?;
    Some(longest_first(&lengths))
}

/// `sorted`, which holds the item of passage `order[j]` at `j`, back in the
/// order of the passages.
fn in_passage_order<T>(order: &[usize], sorted: Vec<T>) -> Vec<T> {
    let mut slots: Vec<Option<T>> = std::iter::repeat_with(|| None).take(sorted.len()).collect();
    for (item, &at) in sorted.into_iter().zip(order) {
        slots[at] = Some(item);
    }
    slots.into_iter().flatten().collect()
}

fn le_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

/// The root `project_id` was registered with, if the daemon may read it.
///
/// Every read of a project's files starts here, so a root that was not
/// accepted is refused before anything walks it.
pub async fn root_of(store: &MemoryStore, project_id: &str) -> Result<PathBuf, DocIndexError> {
    let id = project_id.to_string();
    let row: Option<(String, bool)> = store
        .conn
        .call(move |c| -> rusqlite::Result<_> {
            use rusqlite::OptionalExtension;
            c.query_row("SELECT root_path, index_docs FROM project_path WHERE id = ?1", [&id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
        })
        .await?;
    match row {
        Some((root, true)) => Ok(PathBuf::from(root)),
        Some((root, false)) => Err(DocIndexError::NotAccepted(PathBuf::from(root))),
        None => Err(DocIndexError::UnknownProject(project_id.to_string())),
    }
}

async fn fingerprints(store: &MemoryStore, project_id: &str) -> Result<Vec<Fingerprint>, DocIndexError> {
    let id = project_id.to_string();
    Ok(store
        .conn
        .call(move |c| -> rusqlite::Result<_> {
            let mut stmt = c.prepare(
                "SELECT path, content_hash, model_id FROM project_doc_file WHERE project_id = ?1",
            )?;
            let rows = stmt
                .query_map([&id], |r| Ok(Fingerprint { path: r.get(0)?, hash: r.get(1)?, model_id: r.get(2)? }))?
                .collect::<rusqlite::Result<Vec<_>>>();
            rows
        })
        .await?)
}

struct IndexedDoc {
    path: String,
    hash: String,
    model_id: String,
    passages: Vec<Passage>,
    vectors: Vec<Vec<u8>>,
}

/// Swaps a doc's passages for new ones in one transaction, so a search sees
/// the old doc or the new one, never half of each.
async fn replace_doc(store: &MemoryStore, project_id: &str, doc: IndexedDoc) -> Result<(), DocIndexError> {
    let project_id = project_id.to_string();
    let now = TimestampMs::now().as_millis_i64();
    store
        .conn
        .call(move |c| -> rusqlite::Result<()> {
            let tx = c.transaction()?;
            delete_doc(&tx, &project_id, &doc.path)?;
            for (passage, vector) in doc.passages.iter().zip(&doc.vectors) {
                tx.execute(
                    "INSERT INTO project_doc_chunk (project_id, path, ordinal, breadcrumb, body) \
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![project_id, doc.path, passage.ordinal as i64, passage.breadcrumb, passage.body],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO project_doc_vectors (rowid, project_id, embedding) VALUES (?1, ?2, ?3)",
                    rusqlite::params![id, project_id, vector],
                )?;
                tx.execute(
                    "INSERT INTO project_doc_fts (rowid, text, project_id) VALUES (?1, ?2, ?3)",
                    rusqlite::params![id, passage.indexed_text(), project_id],
                )?;
            }
            tx.execute(
                "INSERT INTO project_doc_file (project_id, path, content_hash, model_id, chunks, indexed_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![project_id, doc.path, doc.hash, doc.model_id, doc.passages.len() as i64, now],
            )?;
            tx.commit()
        })
        .await?;
    Ok(())
}

async fn remove_docs(store: &MemoryStore, project_id: &str, paths: Vec<String>) -> Result<(), DocIndexError> {
    if paths.is_empty() {
        return Ok(());
    }
    let project_id = project_id.to_string();
    store
        .conn
        .call(move |c| -> rusqlite::Result<()> {
            let tx = c.transaction()?;
            for path in &paths {
                delete_doc(&tx, &project_id, path)?;
            }
            tx.commit()
        })
        .await?;
    Ok(())
}

/// Takes everything indexed under the root `root_id` out of the index, in the
/// caller's transaction.
pub(crate) fn drop_root_index_in(c: &rusqlite::Connection, root_id: &str) -> rusqlite::Result<()> {
    let paths: Vec<String> = c
        .prepare("SELECT path FROM project_doc_file WHERE project_id = ?1")?
        .query_map([root_id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for path in paths {
        delete_doc(c, root_id, &path)?;
    }
    Ok(())
}

fn delete_doc(tx: &rusqlite::Connection, project_id: &str, path: &str) -> rusqlite::Result<()> {
    let ids: Vec<i64> = tx
        .prepare("SELECT id FROM project_doc_chunk WHERE project_id = ?1 AND path = ?2")?
        .query_map([project_id, path], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in ids {
        tx.execute("DELETE FROM project_doc_vectors WHERE rowid = ?1", [id])?;
        tx.execute("DELETE FROM project_doc_fts WHERE rowid = ?1", [id])?;
    }
    tx.execute("DELETE FROM project_doc_chunk WHERE project_id = ?1 AND path = ?2", [project_id, path])?;
    tx.execute("DELETE FROM project_doc_file WHERE project_id = ?1 AND path = ?2", [project_id, path])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::memory::embedder::{FakeEmbedder, EMBED_MAX_TOKENS};

    #[test]
    fn a_store_error_of_the_docs_index_keeps_its_text() {
        let closed = DocIndexError::from(tokio_rusqlite::Error::ConnectionClosed);
        assert_eq!(closed.to_string(), "documentation index store error: ConnectionClosed");
        let sqlite = DocIndexError::from(tokio_rusqlite::Error::Error(rusqlite::Error::InvalidQuery));
        assert_eq!(sqlite.to_string(), "documentation index store error: Error(\"Query is not read-only\")");
    }

    #[test]
    fn production_never_names_the_archive() {
        let needle = concat!("archive", "/");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/memory/project_docs");
        let mut checked = 0;

        for entry in std::fs::read_dir(&dir).expect("the sources of the docs index") {
            let path = entry.expect("a directory entry").path();
            if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).expect("a readable source");
                assert!(!text.contains(needle), "{} names the archive", path.display());
                checked += 1;
            }
        }

        assert!(checked >= 4, "the sources were found: {checked}");
    }

    /// `FakeEmbedder` under another model id, counting every text it embeds.
    struct Counting {
        model: &'static str,
        texts: AtomicUsize,
    }

    impl Counting {
        fn new(model: &'static str) -> Self {
            Self { model, texts: AtomicUsize::new(0) }
        }
        fn embedded(&self) -> usize {
            self.texts.load(Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl Embedder for Counting {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, EmbedError> {
            self.texts.fetch_add(1, Ordering::SeqCst);
            FakeEmbedder::default().embed_with_role(text, role).await
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { self.model }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    struct Failing;

    #[async_trait::async_trait]
    impl Embedder for Failing {
        async fn embed_with_role(&self, _: &str, _: EmbedRole) -> Result<Vec<f32>, EmbedError> {
            Err(EmbedError::InferenceFailed("boom".into()))
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "m1" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    fn fp(path: &str, hash: &str, model: &str) -> Fingerprint {
        Fingerprint { path: path.into(), hash: hash.into(), model_id: model.into() }
    }

    fn on_disk(docs: &[(&str, &str)]) -> Vec<(String, String)> {
        docs.iter().map(|(p, h)| (p.to_string(), h.to_string())).collect()
    }

    #[test]
    fn plan_keeps_what_did_not_change_and_rewrites_what_did() {
        let disk = on_disk(&[("a.md", "h1"), ("b.md", "h2-new"), ("c.md", "h3")]);
        let stored = [fp("a.md", "h1", "m1"), fp("b.md", "h2", "m1"), fp("gone.md", "h4", "m1")];

        let plan = plan_refresh(&disk, &stored, "m1");

        assert_eq!(
            plan,
            Plan { index: vec!["b.md".into(), "c.md".into()], keep: 1, remove: vec!["gone.md".into()] }
        );
    }

    #[test]
    fn plan_rewrites_every_doc_embedded_by_another_model() {
        let disk = on_disk(&[("a.md", "h1"), ("b.md", "h2")]);
        let stored = [fp("a.md", "h1", "m1"), fp("b.md", "h2", "m1")];

        let plan = plan_refresh(&disk, &stored, "m2");

        assert_eq!(plan.index, ["a.md", "b.md"]);
        assert_eq!((plan.keep, plan.remove.len()), (0, 0));
    }

    #[test]
    fn plan_of_an_empty_tree_drops_everything() {
        let plan = plan_refresh(&[], &[fp("a.md", "h1", "m1")], "m1");
        assert_eq!(plan.remove, ["a.md"]);
    }

    #[test]
    fn a_refresh_is_due_when_never_run_or_old_enough() {
        let now = Instant::now();
        let interval = Duration::from_secs(60);
        assert!(needs_refresh(None, now, interval));
        assert!(!needs_refresh(Some(now), now, interval));
        assert!(needs_refresh(now.checked_sub(Duration::from_secs(61)), now, interval));
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    async fn store_with_project(project_id: &str, root: &Path) -> MemoryStore {
        let store = MemoryStore::new_for_test().await.unwrap();
        let (id, root) = (project_id.to_string(), root.display().to_string());
        store
            .conn
            .call(move |c| c.execute("INSERT INTO project_path (id, root_path, created_at) VALUES (?1, ?2, 0)", [id, root]))
            .await
            .unwrap();
        store
    }

    async fn passages(store: &MemoryStore, project_id: &str) -> Vec<(String, String, String)> {
        let id = project_id.to_string();
        store
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare(
                    "SELECT path, breadcrumb, body FROM project_doc_chunk WHERE project_id = ?1 \
                     ORDER BY path, ordinal",
                )?;
                let rows = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect();
                rows
            })
            .await
            .unwrap()
    }

    /// Rows in each table of the index, across every project.
    async fn index_sizes(store: &MemoryStore) -> (i64, i64, i64, i64) {
        store
            .conn
            .call(|c| {
                c.query_row(
                    "SELECT (SELECT COUNT(*) FROM project_doc_file), (SELECT COUNT(*) FROM project_doc_chunk), \
                            (SELECT COUNT(*) FROM project_doc_vectors), (SELECT COUNT(*) FROM project_doc_fts)",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
            })
            .await
            .unwrap()
    }

    async fn refreshed(
        index: &Arc<DocIndex>,
        store: &MemoryStore,
        embedder: &dyn Embedder,
        project_id: &str,
    ) -> RefreshReport {
        match index.try_refresh(store, embedder, None, project_id).await.unwrap() {
            RefreshOutcome::Refreshed(report) => report,
            RefreshOutcome::AlreadyRunning => panic!("nothing else was refreshing"),
        }
    }

    #[tokio::test]
    async fn an_unchanged_project_embeds_nothing() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "README.md", "# Readme\nhello\n## Usage\nrun it\n");
        write(dir.path(), "Cargo.toml", "[package]\nname = \"x\"\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Counting::new("m1");

        let first = refreshed(&index, &store, &embedder, "p").await;
        let embedded = embedder.embedded();
        let second = refreshed(&index, &store, &embedder, "p").await;

        assert_eq!(first, RefreshReport { docs: 2, indexed: 2, passages: 3, ..Default::default() });
        assert_eq!(embedded, 3);
        assert_eq!(second, RefreshReport { docs: 2, unchanged: 2, ..Default::default() });
        assert_eq!(embedder.embedded(), embedded, "nothing changed, so nothing is embedded");
        assert_eq!(index_sizes(&store).await, (2, 3, 3, 3));
    }

    #[tokio::test]
    async fn a_changed_doc_replaces_its_passages_and_a_deleted_one_loses_them() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\nold text\n## Two\nmore old text\n");
        write(dir.path(), "b.md", "# B\nb text\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Counting::new("m1");
        refreshed(&index, &store, &embedder, "p").await;

        write(dir.path(), "a.md", "# A\nnew text\n");
        std::fs::remove_file(dir.path().join("b.md")).unwrap();
        let report = refreshed(&index, &store, &embedder, "p").await;

        assert_eq!(report, RefreshReport { docs: 1, indexed: 1, removed: 1, passages: 1, ..Default::default() });
        assert_eq!(passages(&store, "p").await, [("a.md".into(), "a.md > A".into(), "new text".into())]);
        assert_eq!(index_sizes(&store).await, (1, 1, 1, 1));
    }

    #[tokio::test]
    async fn another_model_reindexes_every_doc() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\na\n");
        write(dir.path(), "b.md", "# B\nb\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        refreshed(&index, &store, &Counting::new("m1"), "p").await;

        let report = refreshed(&index, &store, &Counting::new("m2"), "p").await;

        assert_eq!((report.indexed, report.unchanged), (2, 0));
        assert_eq!(index_sizes(&store).await, (2, 2, 2, 2));
    }

    #[tokio::test]
    async fn a_doc_left_out_is_neither_indexed_nor_counted() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\na\n");
        write(dir.path(), "notes/b.md", "# B\nb\n");
        let store = store_with_project("p", dir.path()).await;
        let left_out = HashSet::from(["notes/b.md".to_string()]);

        let report = refresh(&store, &Counting::new("m1"), &TokenSplitter::fallback(), "p", dir.path(), &left_out, &|_| {})
            .await
            .unwrap()
            .report;

        assert_eq!(report, RefreshReport { docs: 1, indexed: 1, passages: 1, ..Default::default() });
        assert_eq!(passages(&store, "p").await, [("a.md".into(), "a.md > A".into(), "a".into())]);
    }

    async fn vector_blobs(store: &MemoryStore, project_id: &str) -> Vec<(String, Vec<u8>)> {
        let id = project_id.to_string();
        store
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare(
                    "SELECT c.path, v.embedding FROM project_doc_chunk c                      JOIN project_doc_vectors v ON v.rowid = c.id                      WHERE c.project_id = ?1 ORDER BY c.path, c.ordinal",
                )?;
                let rows = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
                rows
            })
            .await
            .unwrap()
    }

    async fn run_refresh(store: &MemoryStore, root: &Path) -> RefreshRun {
        refresh(store, &Counting::new("m1"), &TokenSplitter::fallback(), "p", root, &HashSet::new(), &|_| {})
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn a_refresh_times_each_phase_of_every_doc() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A
a
## Two
more
");
        write(dir.path(), "b.md", "# B
b
");
        write(dir.path(), "c.rs", "fn one() {}
");
        let store = store_with_project("p", dir.path()).await;

        let run = run_refresh(&store, dir.path()).await;

        let mut docs: Vec<(&str, DocKind, usize)> =
            run.timing.docs.iter().map(|d| (d.path.as_str(), d.kind, d.passages)).collect();
        docs.sort_by_key(|d| d.0);
        let code = docs[2].1;
        assert!(matches!(code, DocKind::Code(_)), "{code:?}");
        assert_eq!(docs[0], ("a.md", DocKind::Markdown, 2));
        assert_eq!(docs[1], ("b.md", DocKind::Markdown, 1));
        assert_eq!((docs[2].0, docs[2].2), ("c.rs", 1));
        assert_eq!(run.timing.docs.iter().map(|d| d.passages).sum::<usize>(), run.report.passages);
        assert!(run.timing.scan > Duration::ZERO, "the walk of the tree is measured once");
    }

    #[tokio::test]
    async fn timing_does_not_change_what_a_refresh_writes() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A
a
## Two
more
");
        write(dir.path(), "c.rs", "fn one() {}
");
        let timed = store_with_project("p", dir.path()).await;
        let plain = store_with_project("p", dir.path()).await;

        let run = run_refresh(&timed, dir.path()).await;
        let report = refreshed(&Arc::new(DocIndex::default()), &plain, &Counting::new("m1"), "p").await;

        assert_eq!(run.report, report);
        assert_eq!(passages(&timed, "p").await, passages(&plain, "p").await);
        assert_eq!(vector_blobs(&timed, "p").await, vector_blobs(&plain, "p").await);
    }

    #[tokio::test]
    async fn an_unchanged_refresh_has_no_doc_timings() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A
a
");
        let store = store_with_project("p", dir.path()).await;
        run_refresh(&store, dir.path()).await;

        let run = run_refresh(&store, dir.path()).await;

        assert!(run.timing.docs.is_empty());
        assert_eq!(run.timing.phases().embed, Duration::ZERO);
        assert!(run.timing.scan > Duration::ZERO);
    }

    #[test]
    fn a_doc_that_was_not_read_still_counts_its_read_time() {
        let ms = Duration::from_millis;
        let unread = DocTiming {
            path: "gone.md".into(),
            kind: DocKind::Markdown,
            passages: 0,
            phases: DocPhases { read: ms(7), ..DocPhases::default() },
        };
        let read = DocTiming {
            path: "a.md".into(),
            kind: DocKind::Markdown,
            passages: 2,
            phases: DocPhases { read: ms(1), mask: ms(2), split: ms(3), lookup: ms(4), embed: ms(5), write: ms(6) },
        };
        let timing = RefreshTiming { scan: ms(100), docs: vec![unread, read], remove: ms(9) };

        assert_eq!(
            timing.phases(),
            DocPhases { read: ms(8), mask: ms(2), split: ms(3), lookup: ms(4), embed: ms(5), write: ms(15) }
        );
    }

    #[tokio::test]
    async fn a_missing_root_deletes_nothing() {
        let dir = crate::test_dir::test_dir();
        let root = dir.path().join("repo");
        write(&root, "a.md", "# A\na\n");
        let store = store_with_project("p", &root).await;
        let index = Arc::new(DocIndex::default());
        refreshed(&index, &store, &Counting::new("m1"), "p").await;

        std::fs::remove_dir_all(&root).unwrap();
        let result = index.try_refresh(&store, &Counting::new("m1"), None, "p").await;

        assert!(matches!(result, Err(DocIndexError::Corpus(CorpusError::NotADirectory(_)))), "{result:?}");
        assert_eq!(index_sizes(&store).await, (1, 1, 1, 1));
    }

    #[tokio::test]
    async fn a_failed_embedding_keeps_the_doc_as_it_was() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\nfirst\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        refreshed(&index, &store, &Counting::new("m1"), "p").await;
        let before = passages(&store, "p").await;

        write(dir.path(), "a.md", "# A\nsecond\n");
        let failed = index.try_refresh(&store, &Failing, None, "p").await;

        assert!(matches!(failed, Err(DocIndexError::Embed { ref path, .. }) if path == "a.md"), "{failed:?}");
        assert_eq!(passages(&store, "p").await, before);
        let retried = refreshed(&index, &store, &Counting::new("m1"), "p").await;
        assert_eq!(retried.indexed, 1, "the next refresh picks the doc up again");
        assert_eq!(passages(&store, "p").await[0].2, "second");
    }

    /// `FakeEmbedder`, except that a text holding `BROKEN` embeds to a
    /// vector with a NaN in it.
    struct Unusable;

    #[async_trait::async_trait]
    impl Embedder for Unusable {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, EmbedError> {
            let mut v = FakeEmbedder::default().embed_with_role(text, role).await?;
            if text.contains("BROKEN") {
                v[0] = f32::NAN;
            }
            Ok(v)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "m1" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    /// Answers a batch with one vector fewer than it was given texts.
    struct ShortBatch;

    #[async_trait::async_trait]
    impl Embedder for ShortBatch {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, EmbedError> {
            FakeEmbedder::default().embed_with_role(text, role).await
        }
        async fn embed_batch(&self, texts: &[String], role: EmbedRole) -> Result<Vec<Vec<f32>>, EmbedError> {
            let mut out = Vec::new();
            for text in texts.iter().skip(1) {
                out.push(self.embed_with_role(text, role).await?);
            }
            Ok(out)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "m1" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    #[tokio::test]
    async fn an_unusable_vector_skips_its_doc_and_the_rest_go_on() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "gone.md", "# Gone\nsoon deleted\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        refreshed(&index, &store, &Counting::new("m1"), "p").await;

        std::fs::remove_file(dir.path().join("gone.md")).unwrap();
        write(dir.path(), "a.md", "# A\nBROKEN passage\n");
        write(dir.path(), "b.md", "# B\nsound passage\n");
        let report = refreshed(&index, &store, &Unusable, "p").await;

        assert_eq!(report.indexed, 1, "{report:?}");
        assert_eq!(report.removed, 1, "{report:?}");
        assert_eq!(report.failed.len(), 1, "{report:?}");
        assert_eq!(report.failed[0].path, "a.md");
        assert!(report.failed[0].reason.contains("finite"), "{report:?}");
        assert_eq!(passages(&store, "p").await, [("b.md".into(), "b.md > B".into(), "sound passage".into())]);

        let retried = refreshed(&index, &store, &Counting::new("m1"), "p").await;
        assert_eq!((retried.indexed, retried.failed.len()), (1, 0), "the next refresh picks the doc up again");
    }

    #[tokio::test]
    async fn a_refresh_times_a_doc_whose_vector_is_unusable() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\nBROKEN passage\n");
        write(dir.path(), "b.md", "# B\nsound passage\n");
        let store = store_with_project("p", dir.path()).await;

        let run = refresh(&store, &Unusable, &TokenSplitter::fallback(), "p", dir.path(), &HashSet::new(), &|_| {})
            .await
            .unwrap();

        assert_eq!(run.report.failed.len(), 1, "{:?}", run.report);
        let mut docs: Vec<(&str, usize)> = run.timing.docs.iter().map(|d| (d.path.as_str(), d.passages)).collect();
        docs.sort();
        assert_eq!(docs, [("a.md", 0), ("b.md", 1)]);
        let failed = run.timing.docs.iter().find(|d| d.path == "a.md").unwrap();
        assert!(failed.phases.read > Duration::ZERO, "{failed:?}");
        assert!(failed.phases.embed > Duration::ZERO, "{failed:?}");
        assert_eq!(failed.phases.write, Duration::ZERO, "{failed:?}");
    }

    #[tokio::test]
    async fn a_short_batch_still_aborts_the_refresh() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\na\n");
        write(dir.path(), "b.md", "# B\nb\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());

        let result = index.try_refresh(&store, &ShortBatch, None, "p").await;

        assert!(matches!(result, Err(DocIndexError::VectorCount { ref path, passages: 2, .. }) if path == "a.md"), "{result:?}");
        assert_eq!(index_sizes(&store).await, (0, 0, 0, 0));
    }

    #[tokio::test]
    async fn the_last_error_lasts_until_a_refresh_succeeds() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\na\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        assert_eq!(index.last_error("p"), None);

        index.try_refresh(&store, &Failing, None, "p").await.unwrap_err();
        assert!(index.last_error("p").is_some_and(|e| e.contains("boom")), "{:?}", index.last_error("p"));

        let running = index.begin("p").unwrap();
        let skipped = index.try_refresh(&store, &Counting::new("m1"), None, "p").await.unwrap();
        assert_eq!(skipped, RefreshOutcome::AlreadyRunning);
        drop(running);
        assert!(index.last_error("p").is_some(), "a refresh that did not run changes nothing");

        refreshed(&index, &store, &Counting::new("m1"), "p").await;
        assert_eq!(index.last_error("p"), None);
    }

    #[tokio::test]
    async fn a_refresh_reports_its_plan_and_each_file_it_finishes() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "kept.md", "# Kept\nstays\n");
        write(dir.path(), "gone.md", "# Gone\nleaves\n");
        let store = store_with_project("p", dir.path()).await;
        run_refresh(&store, dir.path()).await;
        std::fs::remove_file(dir.path().join("gone.md")).unwrap();
        write(dir.path(), "a.md", "# A\nBROKEN passage\n");
        write(dir.path(), "b.md", "# B\nsound passage\n");
        let steps = Mutex::new(Vec::new());

        let run = refresh(&store, &Unusable, &TokenSplitter::fallback(), "p", dir.path(), &HashSet::new(), &|step| {
            steps.lock().unwrap().push(step)
        })
        .await
        .unwrap();

        assert_eq!((run.report.indexed, run.report.failed.len()), (1, 1), "{:?}", run.report);
        assert_eq!(
            steps.into_inner().unwrap(),
            [
                RefreshStep::Planned(PlannedRefresh { index: 2, unchanged: 1, remove: 1 }),
                RefreshStep::FileDone,
                RefreshStep::FileDone,
            ],
            "a file left as it was is done too"
        );
    }

    fn status_of(index: &DocIndex, project_id: &str) -> IndexStatus {
        index.statuses().into_iter().find(|s| s.project_id == project_id).expect("the project has a status")
    }

    #[tokio::test]
    async fn the_status_follows_a_refresh_from_its_plan_to_its_end() {
        let dir = crate::test_dir::test_dir();
        // Enough passages to fill the first flush of the queue on its own.
        let sections: String = (0..20).map(|i| format!("## Section {i}\nbody of section {i}\n")).collect();
        write(dir.path(), "a.md", &format!("# A\nintro\n{sections}"));
        write(dir.path(), "b.md", "# B\nthe second doc\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let (embedder, gate) = crate::memory::embedder::GatedEmbedder::new();
        let before = TimestampMs::now().as_millis_i64();

        let guard = index.begin("p").expect("nothing is running yet");
        let claimed = status_of(&index, "p");
        assert!(claimed.indexing);
        let current = claimed.current.expect("a claimed refresh is the current one");
        assert_eq!((current.trigger, current.files_done, current.files_total), (RefreshTrigger::Registration, 0, None));
        assert!(current.started_at_ms >= before, "{current:?}");

        let planned = Mutex::new(Vec::new());
        let note = |plan| planned.lock().unwrap().push(plan);
        let run = guard.run(&store, &embedder, None, &note);
        tokio::pin!(run);
        let limit = Duration::from_secs(10);
        tokio::select! {
            _ = &mut run => panic!("the refresh ended behind a closed gate"),
            entered = tokio::time::timeout(limit, gate.entered()) => entered.expect("the first flush reached the embedder"),
        }
        let waiting = status_of(&index, "p").current.expect("still running");
        assert_eq!((waiting.files_done, waiting.files_total), (0, Some(2)));
        assert_eq!(*planned.lock().unwrap(), [PlannedRefresh { index: 2, unchanged: 0, remove: 0 }]);

        gate.release(1);
        tokio::select! {
            _ = &mut run => panic!("the refresh ended behind a closed gate"),
            entered = tokio::time::timeout(limit, gate.entered()) => entered.expect("the second flush reached the embedder"),
        }
        let halfway = status_of(&index, "p");
        assert_eq!(halfway.current.map(|c| (c.files_done, c.files_total)), Some((1, Some(2))));
        assert_eq!(halfway.last, None, "nothing has ended yet");

        gate.release(1);
        let report = run.await.unwrap().report;
        let ended = status_of(&index, "p");
        assert!(!ended.indexing);
        assert_eq!(ended.current, None);
        let last = ended.last.expect("the refresh that ended");
        assert_eq!(last.trigger, RefreshTrigger::Registration);
        assert_eq!(last.started_at_ms, current.started_at_ms);
        assert!(last.finished_at_ms >= last.started_at_ms, "{last:?}");
        assert_eq!(last.report, Some(RefreshCounts::from(&report)));
        assert_eq!(last.report.map(|r| (r.docs, r.indexed, r.failed)), Some((2, 2, 0)));
        assert_eq!(last.error, None);
    }

    #[tokio::test]
    async fn a_failed_refresh_leaves_its_cause_until_one_succeeds() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\na\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());

        let guard = index.begin_if_due("p", Instant::now()).expect("never refreshed, so due");
        assert_eq!(guard.trigger(), RefreshTrigger::Search);
        guard.run(&store, &Failing, None, &|_| {}).await.unwrap_err();

        let failed = status_of(&index, "p").last.expect("the refresh that failed");
        assert_eq!(failed.trigger, RefreshTrigger::Search);
        assert!(failed.error.as_deref().is_some_and(|e| e.contains("boom")), "{failed:?}");
        assert_eq!(failed.report, None);

        refreshed(&index, &store, &Counting::new("m1"), "p").await;
        let recovered = status_of(&index, "p").last.expect("the refresh that succeeded");
        assert_eq!(recovered.error, None);
        assert_eq!(recovered.report.map(|r| r.indexed), Some(1));
    }

    #[tokio::test]
    async fn a_claimed_refresh_shows_as_running_until_it_is_released() {
        let index = Arc::new(DocIndex::default());
        assert_eq!(index.statuses(), []);

        let second = index.begin("b").unwrap();
        let first = index.begin_if_due("a", Instant::now()).unwrap();
        let listed: Vec<(String, bool)> = index.statuses().into_iter().map(|s| (s.project_id, s.indexing)).collect();
        assert_eq!(listed, [("a".to_string(), true), ("b".to_string(), true)], "by project id");

        drop(first);
        drop(second);
        let released = status_of(&index, "a");
        assert_eq!((released.indexing, released.current, released.last), (false, None, None), "one that never ran left no end");
    }

    #[test]
    fn an_index_status_serializes_what_health_shows() {
        let status = IndexStatus {
            project_id: "p".into(),
            indexing: true,
            current: Some(RunningRefresh { trigger: RefreshTrigger::Search, started_at_ms: 5, files_done: 1, files_total: None }),
            last: Some(FinishedRefresh {
                trigger: RefreshTrigger::Registration,
                started_at_ms: 1,
                finished_at_ms: 2,
                report: None,
                error: Some("boom".into()),
            }),
        };
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::json!({
                "project_id": "p",
                "indexing": true,
                "current": { "trigger": "search", "started_at_ms": 5, "files_done": 1 },
                "last": { "trigger": "registration", "started_at_ms": 1, "finished_at_ms": 2, "error": "boom" },
            })
        );
        assert_eq!(RefreshTrigger::Search.as_str(), "search");
        assert_eq!(RefreshTrigger::Registration.as_str(), "registration");
    }

    #[tokio::test]
    async fn a_second_refresh_does_not_wait_for_the_first() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\na\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());

        let running = index.begin("p").expect("nothing is running yet");
        assert!(index.is_running("p"));
        let second = index.try_refresh(&store, &Counting::new("m1"), None, "p").await.unwrap();
        assert_eq!(second, RefreshOutcome::AlreadyRunning);
        assert!(index.try_refresh(&store, &Counting::new("m1"), None, "other").await.is_err(), "other projects are not held");

        drop(running);
        assert!(!index.is_running("p"));
        assert!(matches!(
            index.try_refresh(&store, &Counting::new("m1"), None, "p").await.unwrap(),
            RefreshOutcome::Refreshed(_)
        ));
    }

    #[tokio::test]
    async fn waiting_for_a_running_refresh_ends_when_it_does() {
        let index = Arc::new(DocIndex::default());
        assert!(index.wait_idle("p", Duration::ZERO).await, "nothing running is idle at once");

        let guard = index.begin("p").unwrap();
        assert!(!index.wait_idle("p", Duration::from_millis(20)).await, "gives up at the limit");

        let waiter = {
            let index = index.clone();
            tokio::spawn(async move { index.wait_idle("p", Duration::from_secs(10)).await })
        };
        tokio::task::yield_now().await;
        drop(guard);
        assert!(waiter.await.unwrap());
    }

    #[tokio::test]
    async fn a_refresh_is_due_again_only_after_the_interval() {
        let index = Arc::new(DocIndex::default());
        let now = Instant::now();
        assert!(index.is_due("p", now));
        let guard = index.begin("p").unwrap();
        assert!(!index.is_due("p", now + REFRESH_INTERVAL * 2), "not while running");
        drop(guard);
        assert!(!index.is_due("p", Instant::now()));
        assert!(index.is_due("p", Instant::now() + REFRESH_INTERVAL));
    }

    #[tokio::test]
    async fn begin_if_due_claims_only_a_due_idle_project() {
        let index = Arc::new(DocIndex::default());
        let now = Instant::now();
        let guard = index.begin_if_due("p", now).expect("never refreshed, so due");
        assert!(index.is_running("p"));
        assert!(index.begin_if_due("p", now + REFRESH_INTERVAL * 2).is_none(), "not while running");
        drop(guard);
        assert!(index.begin_if_due("p", Instant::now()).is_none(), "not before the interval");
        assert!(index.begin_if_due("p", Instant::now() + REFRESH_INTERVAL).is_some());
    }

    #[tokio::test]
    async fn an_unregistered_project_is_refused() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let index = Arc::new(DocIndex::default());
        let result = index.try_refresh(&store, &Counting::new("m1"), None, "nobody").await;
        assert!(matches!(result, Err(DocIndexError::UnknownProject(ref p)) if p == "nobody"), "{result:?}");
    }

    #[tokio::test]
    async fn a_root_that_was_not_accepted_is_not_read() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\na\n");
        let store = store_with_project("p", dir.path()).await;
        store.conn.call(|c| c.execute("UPDATE project_path SET index_docs = 0 WHERE id = 'p'", [])).await.unwrap();
        let index = Arc::new(DocIndex::default());

        let result = index.try_refresh(&store, &Counting::new("m1"), None, "p").await;

        assert!(matches!(result, Err(DocIndexError::NotAccepted(ref root)) if *root == dir.path()), "{result:?}");
        assert_eq!(index_sizes(&store).await, (0, 0, 0, 0));
    }

    #[tokio::test]
    async fn a_secret_in_a_doc_never_reaches_the_index() {
        let token = format!("ghp_{}", "a1B2".repeat(9));
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "docs/setup.md", &format!("# Setup\nexport GITHUB_TOKEN={token}\n"));
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());

        refreshed(&index, &store, &Counting::new("m1"), "p").await;

        let bodies = passages(&store, "p").await;
        assert_eq!(bodies.len(), 1);
        assert!(bodies[0].2.contains("[REDACTED:github_token]"), "{}", bodies[0].2);
        let phrase = format!("\"{token}\"");
        assert_eq!(lexical_hits(&store, &phrase).await, Vec::<i64>::new());
        let redacted = "\"REDACTED github_token\"";
        assert_eq!(lexical_hits(&store, redacted).await.len(), 1);
        assert!(bodies.iter().all(|(_, _, b)| !b.contains(&token)));
    }

    #[tokio::test]
    async fn a_reindexed_doc_leaves_no_old_word_in_the_text_index() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\nzebrafish swim here\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Counting::new("m1");
        refreshed(&index, &store, &embedder, "p").await;
        assert_eq!(lexical_hits(&store, "zebrafish").await.len(), 1);

        write(dir.path(), "a.md", "# A\nplatypus swim here\n");
        refreshed(&index, &store, &embedder, "p").await;

        assert_eq!(lexical_hits(&store, "zebrafish").await, Vec::<i64>::new());
        assert_eq!(lexical_hits(&store, "platypus").await.len(), 1);
    }

    #[tokio::test]
    async fn a_deleted_doc_leaves_no_word_in_the_text_index() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\nplatypus swim here\n");
        write(dir.path(), "b.md", "# B\nwombats dig here\n");
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Counting::new("m1");
        refreshed(&index, &store, &embedder, "p").await;
        assert_eq!(lexical_hits(&store, "platypus").await.len(), 1);

        std::fs::remove_file(dir.path().join("a.md")).unwrap();
        refreshed(&index, &store, &embedder, "p").await;
        assert_eq!(lexical_hits(&store, "platypus").await, Vec::<i64>::new());
        assert_eq!(lexical_hits(&store, "wombats").await.len(), 1);

        store.conn.call(|c| drop_root_index_in(c, "p")).await.unwrap();
        assert_eq!(lexical_hits(&store, "wombats").await, Vec::<i64>::new());
    }

    #[tokio::test]
    async fn a_word_only_a_breadcrumb_holds_finds_that_passage() {
        let doc = "# Handbook\n## Kangaroo\nrun the installer\n## Wallaby\nrun it daily\n";
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", doc);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        refreshed(&index, &store, &embedder, "p").await;
        write(dir.path(), "a.md", &doc.replace("run it daily", "run it hourly"));
        let report = refreshed(&index, &store, &embedder, "p").await;
        assert_eq!((report.passages, report.reused), (2, 1));

        let ids: Vec<(i64, String)> = store
            .conn
            .call(|c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare("SELECT id, breadcrumb FROM project_doc_chunk ORDER BY id")?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect();
                rows
            })
            .await
            .unwrap();
        let under = |heading: &str| -> Vec<i64> { ids.iter().filter(|(_, b)| b.ends_with(heading)).map(|(id, _)| *id).collect() };
        assert_eq!(under("Kangaroo").len(), 1);
        assert_eq!(lexical_hits(&store, "kangaroo").await, under("Kangaroo"));
        assert_eq!(lexical_hits(&store, "wallaby").await, under("Wallaby"));
        assert_eq!(lexical_hits(&store, "handbook").await, ids.iter().map(|(id, _)| *id).collect::<Vec<_>>());
    }

    /// The passages the docs text index finds for an FTS5 `expression`.
    async fn lexical_hits(store: &MemoryStore, expression: &str) -> Vec<i64> {
        let expression = expression.to_string();
        store
            .conn
            .call(move |c| -> rusqlite::Result<_> {
                let mut stmt = c.prepare(
                    "SELECT rowid FROM project_doc_fts \
                     WHERE project_doc_fts MATCH ?1 ORDER BY rowid",
                )?;
                let rows = stmt.query_map([expression], |r| r.get(0))?.collect();
                rows
            })
            .await
            .unwrap()
    }

    /// `FakeEmbedder` that records the texts it is asked for. `salt` shifts
    /// every vector without changing the model id, so a vector kept from an
    /// earlier refresh can be told from one embedded again.
    struct Recording {
        model: &'static str,
        salt: AtomicUsize,
        fail: std::sync::atomic::AtomicBool,
        texts: Mutex<Vec<String>>,
    }

    impl Recording {
        fn new(model: &'static str) -> Self {
            Self {
                model,
                salt: AtomicUsize::new(0),
                fail: std::sync::atomic::AtomicBool::new(false),
                texts: Mutex::new(Vec::new()),
            }
        }
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut *self.texts.lock().unwrap())
        }
    }

    #[async_trait::async_trait]
    impl Embedder for Recording {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, EmbedError> {
            if self.fail.load(Ordering::SeqCst) {
                return Err(EmbedError::InferenceFailed("boom".into()));
            }
            self.texts.lock().unwrap().push(text.to_string());
            let mut v = FakeEmbedder::default().embed_with_role(text, role).await?;
            v[7] += 5.0 * self.salt.load(Ordering::SeqCst) as f32;
            Ok(v)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { self.model }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    const GUIDE: &str = "# Guide\n## Install\nrun the installer\n## Usage\nrun it daily\n## Limits\nnone known\n";

    /// Everything a doc holds in the index but its row ids and dates: per
    /// passage its place, text, vector and, when the text index holds it,
    /// its indexed text, then the doc's row.
    type Dump = (Vec<(String, i64, String, String, Vec<u8>, String)>, Vec<(String, String, String, i64)>);

    async fn dump(store: &MemoryStore) -> Dump {
        store
            .conn
            .call(|c| -> rusqlite::Result<Dump> {
                let passages = c
                    .prepare(
                        "SELECT c.path, c.ordinal, c.breadcrumb, c.body, v.embedding, \
                                (SELECT c.breadcrumb || char(10, 10) || c.body \
                                 FROM project_doc_fts f WHERE f.rowid = c.id) \
                         FROM project_doc_chunk c JOIN project_doc_vectors v ON v.rowid = c.id \
                         ORDER BY c.path, c.ordinal",
                    )?
                    .query_map([], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                let files = c
                    .prepare("SELECT path, content_hash, model_id, chunks FROM project_doc_file ORDER BY path")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                Ok((passages, files))
            })
            .await
            .unwrap()
    }

    fn vector_of(dump: &Dump, breadcrumb_ends_with: &str) -> Vec<u8> {
        let hits: Vec<_> = dump.0.iter().filter(|p| p.2.ends_with(breadcrumb_ends_with)).collect();
        assert_eq!(hits.len(), 1, "one passage under {breadcrumb_ends_with}");
        hits[0].4.clone()
    }

    #[tokio::test]
    async fn an_edited_doc_embeds_only_the_passages_that_changed() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", GUIDE);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        refreshed(&index, &store, &embedder, "p").await;
        assert_eq!(embedder.take().len(), 3);

        write(dir.path(), "a.md", &GUIDE.replace("run it daily", "run it hourly"));
        let report = refreshed(&index, &store, &embedder, "p").await;

        assert_eq!(embedder.take(), ["a.md > Guide > Usage\n\nrun it hourly"]);
        assert_eq!((report.indexed, report.passages, report.reused), (1, 3, 2));
    }

    /// Two passages with one body under different headings, two edits around a
    /// reused one: the places a wrong match or a wrong order would show.
    const NOTES: &str = "# Notes
## A
same
## B
same
## C
first
## D
second
";

    #[tokio::test]
    async fn a_partly_reused_doc_equals_a_full_reindex() {
        let edited = NOTES.replace("## A
same", "## A
other").replace("first", "third");
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", NOTES);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        refreshed(&index, &store, &embedder, "p").await;
        embedder.take();
        write(dir.path(), "a.md", &edited);
        let report = refreshed(&index, &store, &embedder, "p").await;
        assert_eq!((report.passages, report.reused, embedder.take().len()), (4, 2, 2));

        let fresh_dir = crate::test_dir::test_dir();
        write(fresh_dir.path(), "a.md", &edited);
        let fresh = store_with_project("p", fresh_dir.path()).await;
        refreshed(&Arc::new(DocIndex::default()), &fresh, &Recording::new("rec"), "p").await;

        assert_eq!(dump(&store).await, dump(&fresh).await);
        assert_eq!(index_sizes(&store).await, (1, 4, 4, 4));
    }

    #[tokio::test]
    async fn a_reused_vector_is_the_stored_blob() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", GUIDE);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        embedder.salt.store(1, Ordering::SeqCst);
        refreshed(&index, &store, &embedder, "p").await;
        let before = dump(&store).await;

        embedder.salt.store(2, Ordering::SeqCst);
        write(dir.path(), "a.md", &GUIDE.replace("run it daily", "run it hourly"));
        refreshed(&index, &store, &embedder, "p").await;
        let after = dump(&store).await;

        assert_eq!(vector_of(&after, "Install"), vector_of(&before, "Install"), "kept, not embedded again");
        assert_eq!(vector_of(&after, "Limits"), vector_of(&before, "Limits"));
        let salted = embedder
            .embed_with_role("a.md > Guide > Usage\n\nrun it hourly", EmbedRole::Passage)
            .await
            .unwrap();
        let salted = le_bytes(&to_unit(&salted).unwrap());
        assert_eq!(vector_of(&after, "Usage"), salted, "the changed passage is embedded with the new salt");
    }

    #[tokio::test]
    async fn a_repeated_text_is_reused_in_all_its_passages() {
        let doc = "# Guide\n## Same\nthe same words\n## Same\nthe same words\n## Other\nold\n";
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", doc);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        refreshed(&index, &store, &embedder, "p").await;
        let before = dump(&store).await;
        embedder.take();

        write(dir.path(), "a.md", &doc.replace("old", "new"));
        let report = refreshed(&index, &store, &embedder, "p").await;

        assert_eq!(embedder.take(), ["a.md > Guide > Other\n\nnew"]);
        assert_eq!((report.passages, report.reused), (3, 2));
        let after = dump(&store).await;
        assert_eq!(after.0[0].4, before.0[0].4);
        assert_eq!(after.0[1].4, before.0[1].4);
        assert_eq!(after.0[0].4, after.0[1].4, "both passages hold the one vector");
    }

    #[tokio::test]
    async fn a_repeated_text_takes_the_blob_of_its_first_passage() {
        let doc = "# Guide
## Same
the same words
## Same
the same words
## Other
old
";
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", doc);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        refreshed(&index, &store, &embedder, "p").await;
        let first = dump(&store).await.0[0].4.clone();
        let odd = embedder.embed_with_role("somewhere else", EmbedRole::Passage).await.unwrap();
        let odd = le_bytes(&to_unit(&odd).unwrap());
        assert_ne!(first, odd);
        store
            .conn
            .call(move |c| -> rusqlite::Result<()> {
                let id: i64 = c.query_row(
                    "SELECT id FROM project_doc_chunk WHERE breadcrumb LIKE '%Same' ORDER BY ordinal DESC LIMIT 1",
                    [],
                    |r| r.get(0),
                )?;
                c.execute("DELETE FROM project_doc_vectors WHERE rowid = ?1", [id])?;
                c.execute(
                    "INSERT INTO project_doc_vectors (rowid, project_id, embedding) VALUES (?1, 'p', ?2)",
                    rusqlite::params![id, odd],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        write(dir.path(), "a.md", &doc.replace("old", "new"));
        refreshed(&index, &store, &embedder, "p").await;

        let after = dump(&store).await;
        assert_eq!((&after.0[0].4, &after.0[1].4), (&first, &first), "the first passage's blob wins");
    }

    #[tokio::test]
    async fn reused_counts_passages_not_distinct_texts() {
        let doc = "# Guide\n## Same\nx\n## Same\nx\n## Same\nx\n## Other\nold\n";
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", doc);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        refreshed(&index, &store, &embedder, "p").await;

        write(dir.path(), "a.md", &doc.replace("old", "new"));
        let report = refreshed(&index, &store, &embedder, "p").await;

        assert_eq!((report.passages, report.reused), (4, 3));
    }

    #[tokio::test]
    async fn a_doc_of_another_model_reuses_nothing() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", GUIDE);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        refreshed(&index, &store, &Recording::new("m1"), "p").await;

        write(dir.path(), "a.md", &GUIDE.replace("run it daily", "run it hourly"));
        let other = Recording::new("m2");
        let report = refreshed(&index, &store, &other, "p").await;

        assert_eq!(other.take().len(), 3, "every passage is embedded by the new model");
        assert_eq!((report.passages, report.reused), (3, 0));
    }

    #[tokio::test]
    async fn a_moved_file_reuses_nothing() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", GUIDE);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        refreshed(&index, &store, &embedder, "p").await;
        embedder.take();

        std::fs::remove_file(dir.path().join("a.md")).unwrap();
        write(dir.path(), "docs/a.md", GUIDE);
        let report = refreshed(&index, &store, &embedder, "p").await;

        assert_eq!(embedder.take().len(), 3);
        assert_eq!((report.indexed, report.removed, report.passages, report.reused), (1, 1, 3, 0));
    }

    #[tokio::test]
    async fn a_failed_embedding_of_the_rest_keeps_the_doc_as_it_was() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", GUIDE);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Recording::new("rec");
        refreshed(&index, &store, &embedder, "p").await;
        let before = dump(&store).await;

        write(dir.path(), "a.md", &GUIDE.replace("run it daily", "run it hourly"));
        embedder.fail.store(true, Ordering::SeqCst);
        let failed = index.try_refresh(&store, &embedder, None, "p").await;

        assert!(matches!(failed, Err(DocIndexError::Embed { ref path, .. }) if path == "a.md"), "{failed:?}");
        assert_eq!(dump(&store).await, before);

        embedder.fail.store(false, Ordering::SeqCst);
        let retried = refreshed(&index, &store, &embedder, "p").await;
        assert_eq!((retried.indexed, retried.reused), (1, 2), "the next refresh picks the doc up again");
    }

    /// Needs the real model, already cached and verified: `CLAWG_E5_MODEL_DIR`
    /// is the directory that holds it, `<data dir>/models/multilingual-e5-small`.
    /// It only reads that directory and never downloads or repairs anything.
    /// Run by hand with
    /// `cargo test -p clawg-core --lib --target-dir target-test project_docs -- --ignored`.
    #[tokio::test]
    #[ignore = "needs the real model cached in CLAWG_E5_MODEL_DIR (<data dir>/models/multilingual-e5-small); only reads it"]
    async fn a_partly_reused_doc_matches_a_full_reindex_within_tolerance() {
        let model_dir = PathBuf::from(
            std::env::var_os("CLAWG_E5_MODEL_DIR").expect("CLAWG_E5_MODEL_DIR is not set: this test needs the real model"),
        );
        let base = model_dir.parent().and_then(Path::parent).expect("a model directory two levels under the data dir");
        let files = crate::memory::model_download::load_cached_model(base, &crate::memory::model_download::CacheLock::new())
            .await
            .expect("the model is not cached or does not verify in CLAWG_E5_MODEL_DIR; this test never downloads it");
        let tokenizer = crate::memory::model_download::parse_verified_tokenizer(&files.tokenizer.tokenizer_file).unwrap();
        let embedder =
            crate::memory::embedder::E5Embedder::from_parts(&files.onnx, Arc::new(tokenizer), &files.tokenizer, Arc::default())
                .unwrap();

        let edited = GUIDE.replace("run it daily", "run it hourly");
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", GUIDE);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        refreshed(&index, &store, &embedder, "p").await;
        write(dir.path(), "a.md", &edited);
        let report = refreshed(&index, &store, &embedder, "p").await;
        assert_eq!(report.reused, 2);

        let fresh_dir = crate::test_dir::test_dir();
        write(fresh_dir.path(), "a.md", &edited);
        let fresh = store_with_project("p", fresh_dir.path()).await;
        refreshed(&Arc::new(DocIndex::default()), &fresh, &embedder, "p").await;

        let (partly, full) = (dump(&store).await, dump(&fresh).await);
        assert_eq!(partly.0.len(), full.0.len());
        for (a, b) in partly.0.iter().zip(&full.0) {
            assert_eq!((&a.0, a.1, &a.2, &a.3), (&b.0, b.1, &b.2, &b.3));
            let decode = |blob: &[u8]| -> Vec<f32> {
                blob.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect()
            };
            let (x, y) = (decode(&a.4), decode(&b.4));
            let cosine: f32 = x.iter().zip(&y).map(|(p, q)| p * q).sum();
            let widest = x.iter().zip(&y).map(|(p, q)| (p - q).abs()).fold(0.0, f32::max);
            assert!(widest <= 1e-5 || cosine >= 1.0 - 1e-6, "{}: widest {widest}, cosine {cosine}", a.2);
        }
    }

    /// Places a text on one axis per topic it mentions, so a test decides
    /// which texts mean the same thing without sharing a word.
    struct Topical;

    const TOPICS: &[&[&str]] = &[&["cola", "apagar", "paro", "saves", "pendientes"], &["port", "puerto"]];

    #[async_trait::async_trait]
    impl Embedder for Topical {
        async fn embed_with_role(&self, text: &str, _: EmbedRole) -> Result<Vec<f32>, EmbedError> {
            let lower = text.to_lowercase();
            let mut v = vec![0.0f32; 384];
            v[383] = 0.1;
            for (axis, words) in TOPICS.iter().enumerate() {
                v[axis] = words.iter().filter(|w| lower.contains(*w)).count() as f32;
            }
            Ok(v)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "topical" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    async fn indexed(docs: &[(&str, &str)]) -> (crate::test_dir::TestDir, MemoryStore) {
        let dir = crate::test_dir::test_dir();
        for (path, text) in docs {
            write(dir.path(), path, text);
        }
        let store = store_with_project("p", dir.path()).await;
        refreshed(&Arc::new(DocIndex::default()), &store, &Topical, "p").await;
        (dir, store)
    }

    fn crumbs(hits: &[DocHit]) -> Vec<&str> {
        hits.iter().map(|h| h.breadcrumb.as_str()).collect()
    }

    #[test]
    fn fuse_adds_the_reciprocal_ranks_of_both_lists() {
        let fused = fuse(&[1, 2, 3], &[3, 4], 10);
        let ids: Vec<i64> = fused.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, [3, 1, 2, 4]);
        assert!((fused[0].1 - (1.0 / 63.0 + 1.0 / 61.0)).abs() < 1e-12);
        assert!((fused[1].1 - 1.0 / 61.0).abs() < 1e-12);
    }

    #[test]
    fn fuse_breaks_ties_by_id_and_stops_at_the_limit() {
        assert_eq!(fuse(&[7], &[5], 10), [(5, 1.0 / 61.0), (7, 1.0 / 61.0)]);
        assert_eq!(fuse(&[1, 2, 3], &[], 2).len(), 2);
        assert!(fuse(&[], &[], 5).is_empty());
    }

    #[tokio::test]
    async fn search_finds_a_passage_by_meaning() {
        let (_dir, store) = indexed(&[
            ("ops.md", "# Apagado\nAl apagar, la cola de ingesta se vuelca a disco.\n"),
            ("net.md", "# Network\nChoosing the port number.\n"),
        ])
        .await;

        let hits = search(&store, &Topical, "p", "¿qué pasa con los saves pendientes si paro el daemon?", 5)
            .await
            .unwrap();

        assert_eq!(crumbs(&hits)[0], "ops.md > Apagado");
        assert_eq!(hits[0].path, "ops.md");
        assert_eq!(hits[0].text, "Al apagar, la cola de ingesta se vuelca a disco.");
    }

    #[tokio::test]
    async fn search_finds_an_identifier_lexically() {
        let (_dir, store) = indexed(&[
            ("a.md", "# One\nnothing here\n# Two\nnor here\n# Three\nor here\n"),
            ("chunker.md", "# Cap\nEl puerto del tope es CHUNK_MAX_TOKENS.\n"),
        ])
        .await;

        let dense_only = search(&store, &Topical, "p", "zzz", 5).await.unwrap();
        let hits = search(&store, &Topical, "p", "CHUNK_MAX_TOKENS", 5).await.unwrap();

        assert_eq!(crumbs(&dense_only).last(), Some(&"chunker.md > Cap"), "by meaning it is the farthest");
        assert_eq!(crumbs(&hits)[0], "chunker.md > Cap");
    }

    #[tokio::test]
    async fn a_refresh_indexes_code_by_definition() {
        let (_dir, store) = indexed(&[
            ("README.md", "# Readme\nhello\n"),
            ("src/profile.rs", "/// Reads the profile flag.\npub fn parse_profile(raw: &str) -> Option<Profile> {\n    raw.parse().ok()\n}\n"),
            ("src/notes.txt", "parse_profile is not code here"),
        ])
        .await;

        let rows = passages(&store, "p").await;
        let hits = search(&store, &Topical, "p", "parse_profile", 5).await.unwrap();

        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[1].1, "src/profile.rs");
        assert!(rows[1].2.starts_with("/// Reads the profile flag.\npub fn parse_profile"), "{}", rows[1].2);
        assert_eq!(hits[0].path, "src/profile.rs");
    }

    #[tokio::test]
    async fn search_never_crosses_projects() {
        let one = crate::test_dir::test_dir();
        let two = crate::test_dir::test_dir();
        write(one.path(), "README.md", "# Readme\nthe port is chosen at start\n");
        write(two.path(), "README.md", "# Readme\nthe port is chosen at start\n# Elsewhere\nport port port\n");
        let store = store_with_project("one", one.path()).await;
        let (id, root) = ("two".to_string(), two.path().display().to_string());
        store
            .conn
            .call(move |c| c.execute("INSERT INTO project_path (id, root_path, created_at) VALUES (?1, ?2, 0)", [id, root]))
            .await
            .unwrap();
        let index = Arc::new(DocIndex::default());
        refreshed(&index, &store, &Topical, "one").await;
        refreshed(&index, &store, &Topical, "two").await;

        let hits = search(&store, &Topical, "one", "port", 10).await.unwrap();

        assert_eq!(crumbs(&hits), ["README.md > Readme"]);
        assert_eq!(doc_count(&store, "one").await.unwrap(), 1);
        assert_eq!(doc_count(&store, "nobody").await.unwrap(), 0);
    }

    #[tokio::test]
    async fn indexing_docs_leaves_memory_search_unchanged() {
        use crate::memory::chunker::Chunk;
        use crate::memory::events::{MemoryEvent, MemorySource};
        use crate::memory::store_insert::NewMemoryRecord;
        use crate::memory::{search_all_memories, SearchScope};
        use crate::models::chat::Role;

        let dir = crate::test_dir::test_dir();
        write(dir.path(), "README.md", "# Port\nthe daemon port is 27381\n# Shutdown\nthe daemon spills the queue\n");
        let store = store_with_project("p", dir.path()).await;
        for content in ["the daemon port is 27381", "the daemon spills the queue on stop"] {
            let evt = MemoryEvent {
                agent_id: "agent".into(),
                project_id: Some("p".into()),
                role: Role::User,
                content: content.into(),
                is_error: None,
                source: MemorySource::Explicit,
                timestamp_ms: 1,
                memory_type: None,
                importance: None,
                derived_from: Vec::new(),
                topic_key: None,
                user_stated: false,
                session_id: None,
            };
            let chunk = Chunk { text: content.into() };
            let vector = FakeEmbedder::default().embed_with_role(content, EmbedRole::Passage).await.unwrap();
            store.insert_memory_with_vector(NewMemoryRecord::from_event_and_chunk(&evt, &chunk), vector).await.unwrap();
        }
        let query = "the daemon port is 27381";
        let embedding = FakeEmbedder::default().embed_with_role(query, EmbedRole::Query).await.unwrap();
        let memories = || async {
            search_all_memories(&store, &embedding, Some(query), "agent", SearchScope::all_default().with_project(Some("p")), 10)
                .await
                .unwrap()
                .into_iter()
                .map(|h| (h.id, h.content))
                .collect::<Vec<_>>()
        };
        let before = memories().await;

        refreshed(&Arc::new(DocIndex::default()), &store, &FakeEmbedder::default(), "p").await;

        assert!(!before.is_empty());
        assert_eq!(memories().await, before);
    }

    #[tokio::test]
    async fn refreshing_never_touches_memories() {
        use crate::memory::chunker::Chunk;
        use crate::memory::events::{MemoryEvent, MemorySource};
        use crate::memory::store_insert::NewMemoryRecord;
        use crate::models::chat::Role;

        let dir = crate::test_dir::test_dir();
        write(dir.path(), "README.md", "# Readme\nthe daemon listens on loopback\n");
        let store = store_with_project("p", dir.path()).await;
        let evt = MemoryEvent {
            agent_id: "agent".into(),
            project_id: Some("p".into()),
            role: Role::User,
            content: "the daemon listens on loopback".into(),
            is_error: None,
            source: MemorySource::Explicit,
            timestamp_ms: 1,
            memory_type: None,
            importance: None,
            derived_from: Vec::new(),
            topic_key: None,
            user_stated: false,
            session_id: None,
        };
        let chunk = Chunk { text: evt.content.clone() };
        let vector = FakeEmbedder::default().embed_with_role(&evt.content, EmbedRole::Passage).await.unwrap();
        store.insert_memory_with_vector(NewMemoryRecord::from_event_and_chunk(&evt, &chunk), vector).await.unwrap();
        let memories = |c: &mut rusqlite::Connection| -> rusqlite::Result<String> {
            c.query_row(
                "SELECT json_array((SELECT json_group_array(json_array(id, content, tier, status, access_count, \
                                    last_accessed_at, deleted_at)) FROM memory), \
                                   (SELECT COUNT(*) FROM memory_vectors), \
                                   (SELECT COUNT(*) FROM memory_fts WHERE memory_fts MATCH 'daemon'))",
                [],
                |r| r.get(0),
            )
        };
        let before = store.conn.call(memories).await.unwrap();

        refreshed(&Arc::new(DocIndex::default()), &store, &Counting::new("m1"), "p").await;

        assert_eq!(store.conn.call(memories).await.unwrap(), before);
        assert_eq!(index_sizes(&store).await, (1, 1, 1, 1));
    }

    /// `FakeEmbedder` that notes each batch it is handed, and gives a text
    /// holding `BROKEN` a vector with a NaN in it. It asks for `prefix` on
    /// passages.
    struct Batches {
        calls: Mutex<Vec<Vec<String>>>,
        prefix: &'static str,
    }

    impl Batches {
        fn new() -> Self {
            Self::prefixed("")
        }
        fn prefixed(prefix: &'static str) -> Self {
            Self { calls: Mutex::new(Vec::new()), prefix }
        }
        fn take(&self) -> Vec<Vec<String>> {
            std::mem::take(&mut *self.calls.lock().unwrap())
        }
    }

    #[async_trait::async_trait]
    impl Embedder for Batches {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, EmbedError> {
            let mut v = FakeEmbedder::default().embed_with_role(text, role).await?;
            if text.contains("BROKEN") {
                v[0] = f32::NAN;
            }
            Ok(v)
        }
        async fn embed_batch(&self, texts: &[String], role: EmbedRole) -> Result<Vec<Vec<f32>>, EmbedError> {
            self.calls.lock().unwrap().push(texts.to_vec());
            let mut out = Vec::with_capacity(texts.len());
            for text in texts {
                out.push(self.embed_with_role(text, role).await?);
            }
            Ok(out)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "batches" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { self.prefix }
    }

    /// A doc with one passage per entry of `words`, `S0`, `S1`..., each as
    /// long as its entry says.
    fn sections(words: &[usize]) -> String {
        let mut doc = String::from("# Doc\n");
        for (i, n) in words.iter().enumerate() {
            doc.push_str(&format!("## S{i}\n{}\n", vec!["word"; *n].join(" ")));
        }
        doc
    }

    /// Twenty lengths with ties and no order.
    fn twenty() -> Vec<usize> {
        (0..20).map(|i| 1 + (i * 7) % 11).collect()
    }

    /// Forty lengths with ties and no order: more passages than a sort that
    /// is not stable keeps the order of.
    fn forty() -> Vec<usize> {
        (0..40).map(|i| 1 + (i * 7) % 11).collect()
    }

    /// The words of the body of an embedded text, and the number after its `S`.
    fn body_words_and_section(text: &str) -> (usize, usize) {
        let (head, body) = text.split_once("\n\n").expect("a breadcrumb, a blank line and a body");
        (body.split_whitespace().count(), head.rsplit_once('S').expect("a section").1.parse().unwrap())
    }

    /// The sections of the texts of one call, in the order they came.
    fn sections_of(call: &[String]) -> Vec<usize> {
        call.iter().map(|t| body_words_and_section(t).1).collect()
    }

    async fn refreshed_with(
        index: &Arc<DocIndex>,
        store: &MemoryStore,
        embedder: &dyn Embedder,
        tokenizer: Option<Arc<tokenizers::Tokenizer>>,
    ) -> RefreshReport {
        match index.try_refresh(store, embedder, tokenizer, "p").await.unwrap() {
            RefreshOutcome::Refreshed(report) => report,
            RefreshOutcome::AlreadyRunning => panic!("nothing else was refreshing"),
        }
    }

    fn words() -> Option<Arc<tokenizers::Tokenizer>> {
        Some(crate::memory::chunker::word_tokenizer())
    }

    #[test]
    fn in_passage_order_undoes_longest_first() {
        for tokens in [vec![3, 9, 3, 1, 9], vec![5, 5, 5], vec![], vec![4], vec![1, 2, 3, 4]] {
            let order = crate::memory::embedder::longest_first(&tokens);
            let items: Vec<usize> = (0..tokens.len()).map(|i| i * 10).collect();
            let sorted: Vec<usize> = order.iter().map(|&k| items[k]).collect();
            assert_eq!(in_passage_order(&order, sorted), items, "{tokens:?}");
        }
        assert_eq!(in_passage_order(&[0, 1, 2], vec!['a', 'b', 'c']), ['a', 'b', 'c']);
    }

    #[test]
    fn passage_order_is_none_up_to_one_batch_and_longest_first_above_it() {
        let tokenizer = crate::memory::chunker::word_tokenizer();
        let embedder = FakeEmbedder::default();
        let text = |n: usize| vec!["word"; n].join(" ");
        let sixteen: Vec<String> = (0..16).map(|i| text(i + 1)).collect();
        assert_eq!(passage_order(Some(&*tokenizer), &embedder, &sixteen), None);

        let lengths = [2, 5, 2, 9, 1, 5, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 8];
        let seventeen: Vec<String> = lengths.iter().map(|&n| text(n)).collect();
        let order = passage_order(Some(&*tokenizer), &embedder, &seventeen).expect("more than one batch is ordered");
        assert_eq!(order[..5], [3, 16, 1, 5, 6]);
        assert_eq!(order.len(), 17);
        assert_eq!(passage_order(None, &embedder, &seventeen), None, "without a tokenizer nothing is counted");
    }

    /// Fifteen one-word texts and then `pair`, of as many words as each says.
    fn after_fifteen(pair: [usize; 2]) -> Vec<String> {
        let text = |n: usize| vec!["word"; n].join(" ");
        std::iter::repeat_with(|| text(1)).take(15).chain(pair.map(text)).collect()
    }

    #[test]
    fn the_order_counts_the_passage_prefix() {
        let tokenizer = crate::memory::chunker::word_tokenizer();
        let texts = after_fifteen([EMBED_MAX_TOKENS - 1, EMBED_MAX_TOKENS]);

        let plain = passage_order(Some(&*tokenizer), &Batches::new(), &texts).unwrap();
        let prefixed = passage_order(Some(&*tokenizer), &Batches::prefixed("pfx "), &texts).unwrap();

        assert_eq!(plain[..2], [16, 15], "511 and 512 tokens differ without the prefix");
        assert_eq!(prefixed[..2], [15, 16], "the prefix takes both to the window, and they tie");
    }

    #[test]
    fn the_order_counts_no_more_than_the_window() {
        let tokenizer = crate::memory::chunker::word_tokenizer();
        let texts = after_fifteen([EMBED_MAX_TOKENS + 88, EMBED_MAX_TOKENS + 188]);

        let order = passage_order(Some(&*tokenizer), &Batches::new(), &texts).unwrap();

        assert_eq!(order[..2], [15, 16], "both are cut to the window, and they tie");
        assert_eq!(order[2..], (0..15).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn a_doc_over_a_batch_reaches_the_embedder_longest_first() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&forty()));
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        let report = refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        let calls = embedder.take();
        assert_eq!((report.indexed, report.passages), (1, 40));
        assert_eq!(calls.len(), 1, "one call for the doc");
        let seen: Vec<(usize, usize)> = calls[0].iter().map(|t| body_words_and_section(t)).collect();
        assert_eq!(seen.len(), 40);
        for pair in seen.windows(2) {
            let ((a, i), (b, j)) = (pair[0], pair[1]);
            assert!(a > b || (a == b && i < j), "{pair:?} is out of order");
        }
        assert_ne!(sections_of(&calls[0]), (0..40).collect::<Vec<_>>());
    }

    /// The rows times the longest text of each run of `EMBED_BATCH` the
    /// embedder is handed, which is what the model pads to, in tokens.
    fn padded_tokens(calls: &[Vec<String>]) -> usize {
        let tokenizer = crate::memory::chunker::word_tokenizer();
        calls
            .iter()
            .flat_map(|call| call.chunks(EMBED_BATCH))
            .map(|run| {
                let counts = passage_token_counts(&tokenizer, &Batches::new(), run).unwrap();
                run.len() * counts.iter().max().unwrap()
            })
            .sum()
    }

    #[tokio::test]
    async fn a_doc_reaches_the_embedder_with_less_padding_than_in_its_passage_order() {
        let dir = crate::test_dir::test_dir();
        let alternating: Vec<usize> = (0..20).map(|i| if i % 2 == 0 { 10 } else { 100 }).collect();
        write(dir.path(), "a.md", &sections(&alternating));
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        let calls = embedder.take();
        let tokenizer = crate::memory::chunker::word_tokenizer();
        let counts = passage_token_counts(&tokenizer, &embedder, &calls[0]).unwrap();
        let by_words = |n: usize| -> usize {
            let of_that_size = calls[0].iter().zip(&counts).filter(|(t, _)| body_words_and_section(t).0 == n);
            *of_that_size.map(|(_, c)| c).max().unwrap()
        };
        let (long, short) = (by_words(100), by_words(10));
        assert_eq!(padded_tokens(&calls), 16 * long + 4 * short, "ten long texts and six short ones, then four short ones");
        assert!(padded_tokens(&calls) < 20 * long, "the passage order pads every run to the long texts");
    }

    #[tokio::test]
    async fn a_reordered_doc_keeps_each_passage_with_its_own_vector() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&twenty()));
        let store = store_with_project("p", dir.path()).await;

        refreshed_with(&Arc::new(DocIndex::default()), &store, &Batches::new(), words()).await;

        let stored = dump(&store).await;
        assert_eq!(stored.0.len(), 20);
        for (i, passage) in stored.0.iter().enumerate() {
            let alone = FakeEmbedder::default().embed_with_role(&passage.5, EmbedRole::Passage).await.unwrap();
            assert_eq!(passage.4, le_bytes(&to_unit(&alone).unwrap()), "passage {i}");
        }
    }

    #[tokio::test]
    async fn a_reordered_doc_writes_what_an_unordered_one_wrote() {
        let docs = [("a.md", sections(&twenty())), ("b.md", sections(&[3; 30])), ("c.md", sections(&[2, 8]))];
        let mut dumps = Vec::new();
        let mut reports = Vec::new();
        for tokenizer in [words(), None] {
            let dir = crate::test_dir::test_dir();
            for (path, text) in &docs {
                write(dir.path(), path, text);
            }
            let store = store_with_project("p", dir.path()).await;
            reports.push(refreshed_with(&Arc::new(DocIndex::default()), &store, &Batches::new(), tokenizer).await);
            dumps.push(dump(&store).await);
        }
        assert_eq!(reports[0], reports[1]);
        assert_eq!(dumps[0], dumps[1]);
    }

    #[tokio::test]
    async fn a_doc_of_one_batch_or_less_keeps_the_passage_order() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&twenty()[..16]));
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        let calls = embedder.take();
        assert_eq!(calls.len(), 1);
        assert_eq!(sections_of(&calls[0]), (0..16).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn without_a_tokenizer_a_doc_keeps_the_passage_order() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&twenty()));
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        let report = refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, None).await;

        let calls = embedder.take();
        assert_eq!((report.indexed, calls.len()), (1, 1));
        assert_eq!(sections_of(&calls[0]), (0..20).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn reuse_decides_whether_a_doc_is_reordered() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&twenty()));
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let embedder = Batches::new();
        refreshed_with(&index, &store, &embedder, words()).await;
        embedder.take();

        let mut longer = twenty();
        for n in longer.iter_mut().take(10) {
            *n += 20;
        }
        write(dir.path(), "a.md", &sections(&longer));
        let report = refreshed_with(&index, &store, &embedder, words()).await;

        let calls = embedder.take();
        assert_eq!((report.passages, report.reused), (20, 10));
        assert_eq!(calls.len(), 1);
        assert_eq!(sections_of(&calls[0]), (0..10).collect::<Vec<_>>(), "ten texts are one batch or less");
    }

    #[tokio::test]
    async fn an_unusable_vector_in_a_reordered_doc_skips_only_that_doc() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&twenty()).replace("## S4\nword", "## S4\nBROKEN word"));
        write(dir.path(), "b.md", &sections(&twenty()));
        let store = store_with_project("p", dir.path()).await;

        let report = refreshed_with(&Arc::new(DocIndex::default()), &store, &Batches::new(), words()).await;

        assert_eq!((report.indexed, report.failed.len()), (1, 1), "{report:?}");
        assert_eq!(report.failed[0].path, "a.md");
        let stored = passages(&store, "p").await;
        assert_eq!(stored.iter().filter(|p| p.0 == "b.md").count(), 20);
        assert_eq!(stored.iter().filter(|p| p.0 == "a.md").count(), 0);
    }

    fn env_count(name: &str, default: usize) -> usize {
        std::env::var(name).map_or(default, |v| v.parse().unwrap())
    }

    /// The pinned tokenizer from `CLAWG_E5_MODEL_DIR`
    /// (`<data dir>/models/multilingual-e5-small`) and the data dir above it.
    fn pinned_tokenizer() -> (Arc<Tokenizer>, PathBuf) {
        use crate::memory::model_download::{load_verified_tokenizer, tokenizer_path};

        let model_dir = PathBuf::from(std::env::var_os("CLAWG_E5_MODEL_DIR").expect("CLAWG_E5_MODEL_DIR is not set"));
        let base = model_dir.parent().and_then(Path::parent).unwrap().to_path_buf();
        assert_eq!(tokenizer_path(&base).parent(), Some(model_dir.as_path()), "CLAWG_E5_MODEL_DIR is <data dir>/models/multilingual-e5-small");
        (load_verified_tokenizer(&base).expect("the pinned tokenizer.json"), base)
    }

    /// The pinned tokenizer and the cached real model, from
    /// `CLAWG_E5_MODEL_DIR`; nothing is downloaded.
    async fn real_model() -> (Arc<Tokenizer>, crate::memory::embedder::E5Embedder) {
        use crate::memory::model_download::load_cached_model;

        let (tokenizer, base) = pinned_tokenizer();
        let files = load_cached_model(&base, &crate::memory::model_download::CacheLock::new()).await.unwrap();
        let embedder = crate::memory::embedder::E5Embedder::from_parts(&files.onnx, tokenizer.clone(), &files.tokenizer, Arc::default()).unwrap();
        (tokenizer, embedder)
    }

    /// The docs of this repository with passages, by path, each with the texts
    /// a refresh would embed.
    fn repo_docs(tokenizer: &Arc<Tokenizer>) -> Vec<(String, Vec<String>)> {
        docs_under(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), tokenizer)
    }

    fn docs_under(root: &Path, tokenizer: &Arc<Tokenizer>) -> Vec<(String, Vec<String>)> {
        let splitter = TokenSplitter::with_tokenizer(tokenizer.clone());
        let mut docs: Vec<(String, Vec<String>)> = Vec::new();
        for file in corpus::walk(root).unwrap().docs {
            let Some((text, _)) = corpus::read(&file) else { continue };
            let found = super::passages(file.kind, &file.path, &redact(&text).text, &splitter);
            if !found.is_empty() {
                docs.push((file.path, found.iter().map(Passage::indexed_text).collect()));
            }
        }
        docs.sort_by(|a, b| a.0.cmp(&b.0));
        docs
    }

    /// Embeds real passages of the docs of this repository in the order of
    /// their doc and in the order a refresh uses, and reports how many vectors
    /// keep their bits. `CLAWG_E5_MODEL_DIR` is `<data dir>/models/multilingual-e5-small`;
    /// `CLAWG_EMBED_PASSAGES` caps the passages (5000 by default) and
    /// `CLAWG_EMBED_RUNS` how many times each order embeds them (3 by default).
    #[tokio::test]
    #[ignore = "a measurement: needs CLAWG_E5_MODEL_DIR; run it with `cargo test -p clawg-core --lib -- --ignored docs_passages_keep_their_bits --nocapture`"]
    async fn docs_passages_keep_their_bits_in_either_order() {
        use std::time::Duration;

        let (limit, runs) = (env_count("CLAWG_EMBED_PASSAGES", 5000), env_count("CLAWG_EMBED_RUNS", 3));
        let (tokenizer, embedder) = real_model().await;
        let docs: Vec<(String, Vec<String>)> = repo_docs(&tokenizer).into_iter().filter(|d| d.1.len() > EMBED_BATCH).collect();
        let available: usize = docs.iter().map(|d| d.1.len()).sum();
        let stride = available.div_ceil(limit).max(1);
        let mut taken = 0;
        let docs: Vec<(String, Vec<String>)> = docs
            .into_iter()
            .step_by(stride)
            .take_while(|d| {
                taken += d.1.len();
                taken <= limit
            })
            .collect();
        let passages: usize = docs.iter().map(|d| d.1.len()).sum();
        assert!(passages > 0, "no doc of this repository has more than {EMBED_BATCH} passages");

        let embed_all = |sorted: bool| {
            let (docs, embedder, tokenizer) = (&docs, &embedder, &tokenizer);
            async move {
                let clock = Instant::now();
                let mut blobs = Vec::with_capacity(passages);
                for (path, texts) in docs {
                    let counting = if sorted { Some(&**tokenizer) } else { None };
                    blobs.extend(embed_passages(embedder, counting, &[(path, texts.len())], texts.clone()).await.unwrap().remove(0).unwrap());
                }
                (clock.elapsed(), blobs)
            }
        };
        let names = ["passage order", "longest first"];
        let mut took: [Vec<Duration>; 2] = [Vec::new(), Vec::new()];
        let mut blobs: [Vec<Vec<u8>>; 2] = [Vec::new(), Vec::new()];
        for run in 0..runs {
            for turn in 0..2 {
                let k = (run + turn) % 2;
                let (elapsed, embedded) = embed_all(k == 1).await;
                println!("run {run}: {}: {elapsed:.2?}, {:.1} passages/s", names[k], passages as f64 / elapsed.as_secs_f64());
                took[k].push(elapsed);
                blobs[k] = embedded;
            }
        }
        let median = |runs: &[Duration]| {
            let mut runs = runs.to_vec();
            runs.sort();
            runs[runs.len() / 2]
        };
        for k in 0..2 {
            println!("median of {runs}: {}: {:.2?}", names[k], median(&took[k]));
        }

        let floats = |blob: &Vec<u8>| -> Vec<f32> { blob.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect() };
        let differences: Vec<f32> = blobs[0]
            .iter()
            .zip(&blobs[1])
            .map(|(a, b)| floats(a).iter().zip(floats(b)).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max))
            .collect();
        println!(
            "{} docs of more than {EMBED_BATCH} passages: {} of {passages} vectors with the same bits in either order, largest difference {:e}",
            docs.len(),
            differences.iter().filter(|&&d| d == 0.0).count(),
            differences.iter().copied().fold(0f32, f32::max),
        );
    }

    /// Measures, with the real model, three orders of the passages of docs of
    /// every size: sorted inside each doc, sorted in each call of the queue of
    /// a refresh (`QUEUE_PASSAGES`, through the flush production embeds), and
    /// all of them sorted across docs, which is the ceiling of the queue. They
    /// take turns in one process so drift in the machine hits all three alike,
    /// and the queue and the ceiling report how many vectors keep the bits they
    /// had in each doc. `CLAWG_EMBED_PASSAGES` is about how many passages the
    /// sample holds (5000 by default, `0` for the whole corpus) and
    /// `CLAWG_EMBED_RUNS` how many rounds of the three run (3 by default).
    #[tokio::test]
    #[ignore = "a measurement: needs CLAWG_E5_MODEL_DIR; run it with `cargo test -p clawg-core --lib -- --ignored sorting_across_docs --nocapture`"]
    async fn sorting_across_docs_against_sorting_in_each_doc() {
        use crate::memory::embedder::{longest_first, passage_token_counts};

        let (limit, runs) = (env_count("CLAWG_EMBED_PASSAGES", 5000), env_count("CLAWG_EMBED_RUNS", 3));
        let (tokenizer, embedder) = real_model().await;
        let all = repo_docs(&tokenizer);
        let available: usize = all.iter().map(|d| d.1.len()).sum();
        let stride = if limit == 0 { 1 } else { available.div_ceil(limit).max(1) };
        let docs: Vec<(String, Vec<String>)> = all.into_iter().step_by(stride).collect();
        let texts: Vec<String> = docs.iter().flat_map(|d| d.1.iter().cloned()).collect();
        let passages = texts.len();
        assert!(passages > 0, "the sample holds no passage");
        let groups = queue_groups(QUEUE_PASSAGES, &docs.iter().map(|d| d.1.len()).collect::<Vec<_>>());
        println!(
            "{} docs, {passages} passages, {} docs of more than {EMBED_BATCH} passages, {} calls in a queue of {QUEUE_PASSAGES}",
            docs.len(),
            docs.iter().filter(|d| d.1.len() > EMBED_BATCH).count(),
            groups.len(),
        );

        let lengths = passage_token_counts(&tokenizer, &embedder, &texts).unwrap();
        let mut rest = &lengths[..];
        let own_lengths: Vec<&[usize]> = docs
            .iter()
            .map(|(_, doc)| {
                let (own, after) = rest.split_at(doc.len());
                rest = after;
                own
            })
            .collect();
        let padded = |sent: &[usize]| -> usize { sent.chunks(EMBED_BATCH).map(|c| c.len() * c.iter().max().unwrap()).sum() };
        let padded_as_sent = |call: &[usize]| -> usize {
            if call.len() > EMBED_BATCH {
                padded(&longest_first(call).into_iter().map(|k| call[k]).collect::<Vec<_>>())
            } else {
                padded(call)
            }
        };
        let in_each_doc: usize = own_lengths.iter().map(|own| padded_as_sent(own)).sum();
        let in_queue: usize = groups.iter().map(|g| padded_as_sent(&g.iter().flat_map(|&k| own_lengths[k].iter().copied()).collect::<Vec<_>>())).sum();
        let across = padded_as_sent(&lengths);
        let real: usize = lengths.iter().sum();
        println!(
            "real tokens {real}; padded tokens: in each doc {in_each_doc}, in the queue {in_queue}, across docs {across}; ratios to in each doc {:.3} and {:.3}",
            in_queue as f64 / in_each_doc as f64,
            across as f64 / in_each_doc as f64,
        );

        let each_doc = || async {
            let clock = Instant::now();
            let mut blobs = Vec::with_capacity(passages);
            for (path, doc) in &docs {
                blobs.extend(embed_passages(&embedder, Some(&*tokenizer), &[(path, doc.len())], doc.clone()).await.unwrap().remove(0).unwrap());
            }
            (clock.elapsed(), blobs)
        };
        let queue = || async {
            let clock = Instant::now();
            let mut blobs = Vec::with_capacity(passages);
            for group in &groups {
                let owners: Vec<(&str, usize)> = group.iter().map(|&k| (docs[k].0.as_str(), docs[k].1.len())).collect();
                let texts: Vec<String> = group.iter().flat_map(|&k| docs[k].1.iter().cloned()).collect();
                for doc in embed_passages(&embedder, Some(&*tokenizer), &owners, texts).await.unwrap() {
                    blobs.extend(doc.unwrap());
                }
            }
            (clock.elapsed(), blobs)
        };
        let across_docs = || async {
            let clock = Instant::now();
            let order = longest_first(&passage_token_counts(&tokenizer, &embedder, &texts).unwrap());
            let sent: Vec<String> = order.iter().map(|&k| texts[k].clone()).collect();
            let vectors = embedder.embed_batch(&sent, EmbedRole::Passage).await.unwrap();
            assert_eq!(vectors.len(), passages);
            let blobs: Vec<Vec<u8>> = in_passage_order(&order, vectors).iter().map(|v| le_bytes(&to_unit(v).unwrap())).collect();
            (clock.elapsed(), blobs)
        };

        let names = ["in each doc", "in the queue", "across docs"];
        let mut took: [Vec<f64>; 3] = Default::default();
        let mut last: [Vec<Vec<u8>>; 3] = Default::default();
        for run in 0..runs {
            for turn in 0..3 {
                let k = (run + turn) % 3;
                let (elapsed, blobs) = match k {
                    0 => each_doc().await,
                    1 => queue().await,
                    _ => across_docs().await,
                };
                println!("run {run}: {}: {elapsed:.2?}", names[k]);
                took[k].push(elapsed.as_secs_f64());
                last[k] = blobs;
            }
            println!("run {run}: ratios to in each doc: in the queue {:.3}, across docs {:.3}", took[1][run] / took[0][run], took[2][run] / took[0][run]);
        }
        let median_ratio = |k: usize| {
            let mut ratios: Vec<f64> = took[k].iter().zip(&took[0]).map(|(t, each)| t / each).collect();
            ratios.sort_by(f64::total_cmp);
            ratios[ratios.len() / 2]
        };
        println!("median ratio to in each doc of {runs} rounds: in the queue {:.3}, across docs {:.3}", median_ratio(1), median_ratio(2));

        let floats = |blob: &Vec<u8>| -> Vec<f32> { blob.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect() };
        for k in 1..3 {
            assert_eq!(last[k].len(), passages, "{} embedded every passage", names[k]);
            let differences: Vec<f32> = last[0]
                .iter()
                .zip(&last[k])
                .map(|(a, b)| floats(a).iter().zip(floats(b)).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max))
                .collect();
            println!(
                "{}: {} of {passages} vectors with the same bits as in each doc, largest difference {:e}",
                names[k],
                differences.iter().filter(|&&d| d == 0.0).count(),
                differences.iter().copied().fold(0f32, f32::max),
            );
        }
    }

    /// A passage as a call sees it: its tokens and the bytes of its text.
    type Sent = (usize, usize);

    #[derive(Default)]
    struct Cost {
        padded: usize,
        batches: usize,
        attention: usize,
        biggest: usize,
        held: usize,
    }

    /// The cost of embedding each call, its passages in the order given.
    fn cost(calls: &[Vec<Sent>]) -> Cost {
        let mut total = Cost::default();
        for call in calls {
            for run in call.chunks(EMBED_BATCH) {
                let longest = run.iter().map(|s| s.0).max().unwrap();
                total.padded += run.len() * longest;
                total.attention += run.len() * longest * longest;
            }
            total.batches += call.len().div_ceil(EMBED_BATCH);
            total.biggest = total.biggest.max(call.len());
            total.held = total.held.max(call.iter().map(|s| 3 * s.1 + 1536).sum());
        }
        total
    }

    fn longest_first_of(call: Vec<Sent>) -> Vec<Sent> {
        let tokens: Vec<usize> = call.iter().map(|s| s.0).collect();
        crate::memory::embedder::longest_first(&tokens).into_iter().map(|k| call[k]).collect()
    }

    fn in_each_doc_calls(docs: &[Vec<Sent>]) -> Vec<Vec<Sent>> {
        docs.iter().map(|d| if d.len() > EMBED_BATCH { longest_first_of(d.clone()) } else { d.clone() }).collect()
    }

    fn queue_calls(docs: &[Vec<Sent>], cap: usize) -> Vec<Vec<Sent>> {
        let sizes: Vec<usize> = docs.iter().map(Vec::len).collect();
        queue_groups(cap, &sizes).into_iter().map(|g| longest_first_of(g.into_iter().flat_map(|k| docs[k].iter().copied()).collect())).collect()
    }

    fn all_together_calls(docs: &[Vec<Sent>]) -> Vec<Vec<Sent>> {
        vec![longest_first_of(docs.concat())]
    }

    fn print_cost(name: &str, cost: &Cost) {
        println!(
            "{name:>14}: P {:>9}  B {:>6}  Q {:>14}  largest call {:>6} passages  H {:>10} bytes ({:.1} MiB)",
            cost.padded,
            cost.batches,
            cost.attention,
            cost.biggest,
            cost.held,
            cost.held as f64 / (1024.0 * 1024.0),
        );
    }

    /// The tokens as the model receives each passage and the bytes of its
    /// text, per doc, from the tokenizer alone.
    fn sent_per_doc(tokenizer: &Tokenizer, docs: &[(String, Vec<String>)]) -> Vec<Vec<Sent>> {
        use crate::memory::embedder::{apply_role_prefix, expected_contract, window_encodings, EmbedRole};

        let contract = expected_contract();
        let prefixed: Vec<String> = docs
            .iter()
            .flat_map(|d| d.1.iter())
            .map(|t| apply_role_prefix(EmbedRole::Passage, t, &contract.query_prefix, &contract.passage_prefix))
            .collect();
        let refs: Vec<&str> = prefixed.iter().map(String::as_str).collect();
        let mut lengths = window_encodings(tokenizer, &refs).unwrap().into_iter().map(|e| e.len());
        docs.iter().map(|d| d.1.iter().map(|t| (lengths.next().unwrap(), t.len())).collect()).collect()
    }

    /// `(X in each doc, X all together)` for P, B and Q.
    fn each_and_all(docs: &[Vec<Sent>]) -> [(f64, f64); 3] {
        let (each, all) = (cost(&in_each_doc_calls(docs)), cost(&all_together_calls(docs)));
        [
            (each.padded as f64, all.padded as f64),
            (each.batches as f64, all.batches as f64),
            (each.attention as f64, all.attention as f64),
        ]
    }

    /// Counts, with the tokenizer alone, the padding (P), the batches (B) and
    /// the attention (Q) of each order of the passages of a docs tree, and the
    /// bytes the largest call of each holds (H), to choose how many passages a
    /// queue holds. `CLAWG_DOCS_ROOT` is the tree (this repository by default)
    /// and `CLAWG_EMBED_PASSAGES` is about how many passages the sample of the
    /// ceiling holds (5000 by default, `0` for the whole tree).
    #[test]
    #[ignore = "a count: needs CLAWG_E5_MODEL_DIR; run it with `cargo test -p clawg-core --lib -- --ignored padding_and_batches_by_queue_cap --nocapture`"]
    fn padding_and_batches_by_queue_cap() {
        const CAPS: [usize; 7] = [64, 128, 256, 512, 1024, 2048, 4096];
        const MIB: f64 = 1024.0 * 1024.0;

        let limit = env_count("CLAWG_EMBED_PASSAGES", 5000);
        let (tokenizer, _) = pinned_tokenizer();
        let root = std::env::var_os("CLAWG_DOCS_ROOT").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), PathBuf::from);
        let all = docs_under(&root, &tokenizer);
        let available: usize = all.iter().map(|d| d.1.len()).sum();
        let stride = if limit == 0 { 1 } else { available.div_ceil(limit).max(1) };
        let sample_docs: Vec<(String, Vec<String>)> = all.iter().step_by(stride).cloned().collect();
        let corpus = sent_per_doc(&tokenizer, &all);
        let sample = sent_per_doc(&tokenizer, &sample_docs);
        assert!(!sample.is_empty(), "the tree holds no passage");

        println!("tree {}: {} docs, {available} passages", root.display(), all.len());
        println!("-- corpus");
        print_cost("passage order", &cost(&corpus));
        print_cost("in each doc", &cost(&in_each_doc_calls(&corpus)));
        for c in CAPS {
            print_cost(&format!("queue {c}"), &cost(&queue_calls(&corpus, c)));
        }
        print_cost("all together", &cost(&all_together_calls(&corpus)));

        println!("-- sample: every {stride}th doc, {} docs, {} passages", sample.len(), sample.iter().map(Vec::len).sum::<usize>());
        print_cost("passage order", &cost(&sample));
        print_cost("in each doc", &cost(&in_each_doc_calls(&sample)));
        print_cost("all together", &cost(&all_together_calls(&sample)));

        println!("-- rule");
        let names = ["P", "B", "Q"];
        let (of_corpus, of_sample) = (each_and_all(&corpus), each_and_all(&sample));
        let rho = |(each, all): (f64, f64)| (each - all) / each;
        let mut transfer = 1f64;
        for k in 0..3 {
            let (rc, rs) = (rho(of_corpus[k]), rho(of_sample[k]));
            println!("rho_{}: corpus {rc:.4}, sample {rs:.4}, corpus/sample {:.4}", names[k], rc / rs);
            if rs > 0.0 {
                transfer = transfer.min(rc / rs);
            }
        }
        println!("min(1, min_X rho_X(corpus)/rho_X(sample)) = {transfer:.4}");
        for c in CAPS {
            let queue = cost(&queue_calls(&corpus, c));
            let at = [queue.padded as f64, queue.batches as f64, queue.attention as f64];
            let recovered: Vec<f64> = (0..3)
                .map(|k| {
                    let (each, all) = of_corpus[k];
                    if each - all > 0.0 { (each - at[k]) / (each - all) } else { 1.0 }
                })
                .collect();
            let worst = recovered.iter().copied().fold(f64::INFINITY, f64::min);
            println!(
                "c {c:>4}: R_P {:.4}  R_B {:.4}  R_Q {:.4}  previsto {:.4}  H {:.1} MiB  H <= 16 MiB: {}",
                recovered[0],
                recovered[1],
                recovered[2],
                0.210 * transfer * worst,
                queue.held as f64 / MIB,
                queue.held as f64 <= 16.0 * MIB,
            );
        }
    }

    fn decision_after(queue: &mut Queue, docs: &[usize]) -> Vec<(bool, bool)> {
        docs.iter()
            .map(|&n| {
                let d = queue.admit(n);
                (d.before, d.after)
            })
            .collect()
    }

    #[test]
    fn the_queue_limit_starts_at_one_batch_and_doubles_up_to_the_cap() {
        let mut queue = Queue::new(64);
        let mut limits = Vec::new();
        for n in [16, 32, 64, 64] {
            limits.push(queue.limit());
            assert_eq!(queue.admit(n), Flush { before: false, after: true }, "a doc of {n} fills the limit");
        }
        assert_eq!(limits, [16, 32, 64, 64]);
    }

    #[test]
    fn the_queue_flushes_before_a_doc_that_would_pass_its_limit_and_when_it_reaches_it() {
        let mut queue = Queue::new(EMBED_BATCH);
        let flushed = decision_after(&mut queue, &[10, 8, 6, 2]);
        assert_eq!(flushed, [(false, false), (true, false), (false, false), (false, true)]);
        assert_eq!(queue.admit(1), Flush { before: false, after: false }, "the queue starts again from empty");
    }

    #[test]
    fn a_doc_over_the_limit_is_a_flush_of_its_own() {
        let mut queue = Queue::new(64);
        assert_eq!(decision_after(&mut queue, &[3, 40]), [(false, false), (true, true)]);
        assert_eq!(queue.limit(), 64.min(EMBED_BATCH * 4), "the limit grew once per flush");
        assert_eq!(queue_groups(64, &[3, 40]), [vec![0], vec![1]]);
        assert_eq!(queue_groups(64, &[40]), [vec![0]]);
        let groups = queue_groups(64, &[30; 7]);
        assert_eq!(groups.concat(), (0..7).collect::<Vec<_>>());
        assert!(groups.iter().all(|g| g.len() == 1 || g.len() * 30 <= 64), "{groups:?}");
    }

    #[test]
    fn a_doc_between_the_limit_and_twice_it_joins_the_docs_after_it_while_the_limit_grows() {
        assert_eq!(queue_groups(64, &[3, 20, 5]), [vec![0], vec![1, 2]], "the flush before it doubled the limit past it");
        assert_eq!(queue_groups(64, &[20, 5]), [vec![0], vec![1]], "with the queue empty it fills the limit and goes alone");
        assert_eq!(queue_groups(EMBED_BATCH, &[3, 20, 5]), [vec![0], vec![1], vec![2]], "at the cap the limit no longer grows, so it goes alone");
    }

    #[test]
    fn the_limit_stays_at_the_cap_through_many_flushes() {
        let groups = queue_groups(QUEUE_PASSAGES, &[QUEUE_PASSAGES; 80]);
        assert_eq!(groups, (0..80).map(|k| vec![k]).collect::<Vec<_>>());
    }

    #[test]
    fn a_doc_with_no_passages_moves_no_flush() {
        let mut queue = Queue::new(EMBED_BATCH);
        assert_eq!(decision_after(&mut queue, &[10, 0]), [(false, false), (false, false)]);
        assert_eq!(queue.admit(6), Flush { before: false, after: true }, "the queue still held 10");
        assert_eq!(queue_groups(EMBED_BATCH, &[10, 0, 6]), [vec![0, 1, 2]]);
    }

    /// `Batches` that notes the size of every call, and fails the second one.
    struct SecondCallFails {
        sizes: Mutex<Vec<usize>>,
    }

    #[async_trait::async_trait]
    impl Embedder for SecondCallFails {
        async fn embed_with_role(&self, text: &str, role: EmbedRole) -> Result<Vec<f32>, EmbedError> {
            FakeEmbedder::default().embed_with_role(text, role).await
        }
        async fn embed_batch(&self, texts: &[String], role: EmbedRole) -> Result<Vec<Vec<f32>>, EmbedError> {
            let call = {
                let mut sizes = self.sizes.lock().unwrap();
                sizes.push(texts.len());
                sizes.len()
            };
            if call == 2 {
                return Err(EmbedError::InferenceFailed("boom".into()));
            }
            let mut out = Vec::with_capacity(texts.len());
            for text in texts {
                out.push(self.embed_with_role(text, role).await?);
            }
            Ok(out)
        }
        fn dimensions(&self) -> usize { 384 }
        fn model_id(&self) -> &str { "batches" }
        fn query_prefix(&self) -> &str { "" }
        fn passage_prefix(&self) -> &str { "" }
    }

    /// A doc of one batch of passages, which fills the first limit of the
    /// queue and so is embedded alone, then the docs named, one passage per
    /// entry of each list.
    fn after_a_full_batch(dir: &Path, docs: &[(&str, &[usize])]) {
        write(dir, "a.md", &sections(&[3; EMBED_BATCH]));
        for (name, lengths) in docs {
            write(dir, name, &sections(lengths));
        }
    }

    #[tokio::test]
    async fn small_docs_share_one_call_to_the_embedder() {
        let dir = crate::test_dir::test_dir();
        after_a_full_batch(
            dir.path(),
            &[
                ("b.md", &[9, 2, 5, 7, 1]),
                ("c.md", &[4, 8, 3, 6, 2]),
                ("d.md", &[5, 10, 1, 4, 6]),
                ("e.md", &[7, 3, 9, 2, 8]),
            ],
        );
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        let report = refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        let calls = embedder.take();
        assert_eq!((report.indexed, report.passages), (5, 36));
        assert_eq!(calls.iter().map(Vec::len).collect::<Vec<_>>(), [16, 20], "the batch alone, then the four docs together");
        let sent: Vec<usize> = calls[1].iter().map(|t| body_words_and_section(t).0).collect();
        assert!(sent.windows(2).all(|w| w[0] >= w[1]), "longest first: {sent:?}");
        assert_ne!(sections_of(&calls[1]), [0, 1, 2, 3, 4].repeat(4), "not in the order of the plan");
    }

    #[tokio::test]
    async fn no_call_holds_more_passages_than_the_cap_unless_it_is_one_doc() {
        const DOCS: usize = 60;
        let dir = crate::test_dir::test_dir();
        for k in 0..DOCS {
            write(dir.path(), &format!("d{k:02}.md"), &sections(&[2; 30]));
        }
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        let report = refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        let sizes: Vec<usize> = embedder.take().iter().map(Vec::len).collect();
        assert_eq!((report.indexed, report.passages), (DOCS, DOCS * 30));
        assert_eq!(sizes.iter().sum::<usize>(), DOCS * 30);
        assert!(sizes.iter().all(|&n| n <= QUEUE_PASSAGES || n == 30), "{sizes:?}");
        assert!(sizes.iter().any(|&n| n > QUEUE_PASSAGES / 2), "the limit grows up to the cap: {sizes:?}");
    }

    #[tokio::test]
    async fn a_doc_over_the_cap_goes_alone() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&[2; 3]));
        write(dir.path(), "b.md", &sections(&[2; QUEUE_PASSAGES + 8]));
        write(dir.path(), "c.md", &sections(&[2; 3]));
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        let sizes: Vec<usize> = embedder.take().iter().map(Vec::len).collect();
        assert_eq!(sizes, [3, QUEUE_PASSAGES + 8, 3]);
    }

    #[tokio::test]
    async fn each_passage_of_a_shared_call_keeps_its_own_vector() {
        let dir = crate::test_dir::test_dir();
        after_a_full_batch(
            dir.path(),
            &[("b.md", &[9, 2, 5, 7, 1, 6, 3]), ("c.md", &[4, 8, 3, 6, 2, 9]), ("d.md", &[5, 10, 1, 4, 6])],
        );
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        assert_eq!(embedder.take().iter().map(Vec::len).collect::<Vec<_>>(), [16, 18], "three docs in one call");
        let stored = dump(&store).await.0;
        assert_eq!(stored.len(), 16 + 7 + 6 + 5);
        for (path, _, _, _, blob, text) in &stored {
            let own = FakeEmbedder::default().embed_with_role(text, EmbedRole::Passage).await.unwrap();
            assert_eq!(blob, &le_bytes(&to_unit(&own).unwrap()), "{path}: {text}");
        }
    }

    #[tokio::test]
    async fn an_unusable_vector_in_a_shared_call_skips_only_its_doc() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", "# A\nsound one\n");
        write(dir.path(), "b.md", "# B\nBROKEN passage\n## More\nfine\n");
        write(dir.path(), "c.md", "# C\nsound three\n");
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        let report = refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        assert_eq!(embedder.take().iter().map(Vec::len).collect::<Vec<_>>(), [4], "one call for the three docs");
        assert_eq!((report.indexed, report.passages), (2, 2), "{report:?}");
        assert_eq!(report.failed.len(), 1, "{report:?}");
        assert_eq!(report.failed[0].path, "b.md");
        assert!(report.failed[0].reason.contains("finite"), "{report:?}");
        let paths: Vec<String> = passages(&store, "p").await.into_iter().map(|p| p.0).collect();
        assert_eq!(paths, ["a.md", "c.md"]);
        let stored = dump(&store).await.0;
        assert_eq!(stored.len(), 2);
        for (path, _, _, _, blob, text) in &stored {
            let own = FakeEmbedder::default().embed_with_role(text, EmbedRole::Passage).await.unwrap();
            assert_eq!(blob, &le_bytes(&to_unit(&own).unwrap()), "{path} keeps the vector of its own text");
        }
    }

    #[tokio::test]
    async fn the_passages_a_doc_reuses_count_against_the_limit() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&[3; EMBED_BATCH]));
        write(dir.path(), "b.md", &sections(&[3; EMBED_BATCH]));
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();
        let index = Arc::new(DocIndex::default());
        refreshed_with(&index, &store, &embedder, words()).await;
        embedder.take();

        let mut changed = vec![3; EMBED_BATCH];
        changed[0] = 4;
        write(dir.path(), "a.md", &sections(&changed));
        write(dir.path(), "b.md", &sections(&changed));
        let report = refreshed_with(&index, &store, &embedder, words()).await;

        assert_eq!((report.indexed, report.reused), (2, 2 * (EMBED_BATCH - 1)));
        let sizes: Vec<usize> = embedder.take().iter().map(Vec::len).collect();
        assert_eq!(sizes, [1, 1], "each doc fills the limit with its passages, reused or not");
    }

    #[tokio::test]
    async fn a_shared_call_writes_its_docs_in_plan_order() {
        let dir = crate::test_dir::test_dir();
        for (name, n) in [("a.md", 2), ("b.md", 3), ("c.md", 1), ("d.md", 4)] {
            write(dir.path(), name, &sections(&vec![2; n]));
        }
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        let report = refreshed_with(&Arc::new(DocIndex::default()), &store, &embedder, words()).await;

        assert_eq!(embedder.take().iter().map(Vec::len).collect::<Vec<_>>(), [10], "the four docs share a call");
        assert_eq!(report, RefreshReport { docs: 4, indexed: 4, passages: 10, ..Default::default() });
        let by_row: Vec<(String, i64)> = store
            .conn
            .call(|c| -> rusqlite::Result<_> {
                c.prepare("SELECT path, ordinal FROM project_doc_chunk ORDER BY id")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect()
            })
            .await
            .unwrap();
        let mut by_path = by_row.clone();
        by_path.sort();
        assert_eq!(by_row, by_path, "row ids grow with the path and the ordinal");
        assert_eq!(by_row.len(), 10);
    }

    #[tokio::test]
    async fn an_embedder_error_keeps_the_docs_of_its_call_as_they_were() {
        let dir = crate::test_dir::test_dir();
        after_a_full_batch(dir.path(), &[("b.md", &[2, 3]), ("c.md", &[4, 5]), ("d.md", &[6, 7])]);
        let store = store_with_project("p", dir.path()).await;
        let index = Arc::new(DocIndex::default());
        let failing = SecondCallFails { sizes: Mutex::new(Vec::new()) };

        let failed = index.try_refresh(&store, &failing, words(), "p").await;

        assert!(matches!(failed, Err(DocIndexError::Embed { ref path, .. }) if path == "b.md"), "{failed:?}");
        assert_eq!(*failing.sizes.lock().unwrap(), [16, 6], "the failing call held the three docs");
        let written: Vec<String> = passages(&store, "p").await.into_iter().map(|p| p.0).collect();
        assert!(written.iter().all(|p| p == "a.md") && written.len() == 16, "only the docs of the earlier call: {written:?}");

        let retried = refreshed_with(&index, &store, &Batches::new(), words()).await;
        assert_eq!((retried.indexed, retried.unchanged), (3, 1), "the next refresh plans the rest");
    }

    #[test]
    fn embed_shares_split_the_time_by_texts_and_add_up_to_it() {
        let ns = Duration::from_nanos;
        assert_eq!(embed_shares(ns(10), &[3, 1, 6]), [ns(3), ns(1), ns(6)]);
        assert_eq!(embed_shares(ns(10), &[1, 1, 1]), [ns(3), ns(3), ns(4)], "the rest goes to the last");
        assert_eq!(embed_shares(ns(10), &[0, 2, 0]), [ns(0), ns(10), ns(0)], "a doc with no texts gets none");
        assert_eq!(embed_shares(ns(7), &[5]), [ns(7)]);
        assert_eq!(embed_shares(ns(10), &[1, 1, 1, 0]), [ns(3), ns(3), ns(4), ns(0)], "the rest goes to the last doc with texts");
        for total in [0u64, 1, 9, 1_000_003, u64::MAX / 3] {
            for counts in [vec![1, 2, 3], vec![7, 0, 11, 5], vec![1; 9], vec![0, 4]] {
                let shares = embed_shares(ns(total), &counts);
                assert_eq!(shares.iter().sum::<Duration>(), ns(total), "{total} over {counts:?}");
                for (share, &count) in shares.iter().zip(&counts) {
                    assert!(count > 0 || share.is_zero(), "{counts:?}: {shares:?}");
                }
            }
        }
        assert_eq!(embed_shares(ns(10), &[0, 0]), [ns(0), ns(0)], "no texts, no share: the time stays with whoever follows");
    }

    #[tokio::test]
    async fn every_doc_of_a_shared_call_has_embed_time() {
        let dir = crate::test_dir::test_dir();
        write(dir.path(), "a.md", &sections(&[2; 2]));
        write(dir.path(), "b.md", &sections(&[2; 1]));
        write(dir.path(), "c.md", &sections(&[2; 3]));
        let store = store_with_project("p", dir.path()).await;
        let embedder = Batches::new();

        let run = refresh(&store, &embedder, &TokenSplitter::fallback(), "p", dir.path(), &HashSet::new(), &|_| {}).await.unwrap();

        assert_eq!(embedder.take().iter().map(Vec::len).collect::<Vec<_>>(), [6], "one call for the three docs");
        assert_eq!(run.timing.docs.len(), 3);
        for doc in &run.timing.docs {
            assert!(doc.phases.embed > Duration::ZERO, "{doc:?}");
        }
    }
}
