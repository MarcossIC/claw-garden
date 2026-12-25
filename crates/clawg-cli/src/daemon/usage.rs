//! The pass that copies what Claude Code's transcripts say of each response
//! into `usage.db`, and the handle the routes write to it through.
//!
//! A pass reads only what each file gained since the last one, up to
//! [`PASS_BUDGET`] bytes, and only whole lines: the client may be writing
//! the last one. Each file's rows are written in one transaction with how
//! far the file was read, so a pass cut short leaves no file half counted.

use std::collections::{BTreeSet, HashMap};
use std::io::{Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clawg_core::memory::db::MemoryStore;
use clawg_core::usage::claude_code::{self, Read, Source};
use clawg_core::usage::projects::{project_of_folder, undone_changes};
use clawg_core::usage::store::{
    ApiRequestRow, Batch, CallRow, ResponseRequest, ResponseRow, SourceKey,
    UnreadRow, UsageDb, UsageError, USAGE_FILE,
};
use clawg_core::usage::{plain_id, CLAUDE_CODE};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// The most a pass reads, over every file.
pub const PASS_BUDGET: u64 = 32 * 1024 * 1024;

/// How often a pass runs when nothing asks for one sooner.
pub const PASS_EVERY: Duration = Duration::from_secs(60);

/// How much more is read at once to finish a line longer than a whole
/// budget.
const LONG_LINE_STEP: u64 = 1024 * 1024;

const TRANSCRIPT_EXTENSION: &str = "jsonl";
const SUBAGENTS_DIR: &str = "subagents";
const PROJECTS_DIR: &str = "projects";

/// Where Claude Code is told to keep its configuration instead of
/// `~/.claude`.
pub const CLAUDE_CONFIG_VAR: &str = "CLAUDE_CONFIG_DIR";

/// Where Claude Code keeps its transcripts: `projects` in
/// `$CLAUDE_CONFIG_DIR`, or in `~/.claude`.
pub fn transcripts_dir(
    home: Option<&Path>,
    config_dir: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let (_, settings, _) = crate::setup::locations(home, config_dir).ok()?;
    Some(settings.parent()?.join(PROJECTS_DIR))
}

/// A transcript on disk: its file, what it is the transcript of, and its
/// size when it was listed.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    path: PathBuf,
    key: SourceKey,
    size: u64,
}

/// Every transcript under `dir`: `<folder>/<session>.jsonl` and
/// `<folder>/<session>/subagents/<agent>.jsonl`.
fn transcripts(dir: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    for folder in entries(dir).filter(|p| p.is_dir()) {
        for entry in entries(&folder) {
            found.extend(session_file(&entry));
            let subagents = entry.join(SUBAGENTS_DIR);
            let Some(session_id) = file_id(&entry, false) else { continue };
            for file in entries(&subagents) {
                found.extend(subagent_file(&file, &session_id));
            }
        }
    }
    found.sort_by(|a, b| a.key.cmp(&b.key));
    found
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let listed = std::fs::read_dir(dir).into_iter().flatten();
    listed.filter_map(Result::ok).map(|entry| entry.path())
}

/// The id a file names: its stem for a transcript, its name for a folder.
fn file_id(path: &Path, transcript: bool) -> Option<String> {
    let name = match transcript {
        true => {
            let extension = path.extension()?.to_str()?;
            (extension == TRANSCRIPT_EXTENSION).then_some(())?;
            path.file_stem()?
        }
        false => path.file_name()?,
    };
    plain_id(name.to_str()?).map(str::to_string)
}

fn sized(path: &Path, key: SourceKey) -> Option<Found> {
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some(Found { path: path.to_path_buf(), key, size: meta.len() })
}

fn session_file(path: &Path) -> Option<Found> {
    let session_id = file_id(path, true)?;
    let key = SourceKey {
        agent: CLAUDE_CODE.to_string(),
        session_id,
        subagent_id: None,
    };
    sized(path, key)
}

fn subagent_file(path: &Path, session_id: &str) -> Option<Found> {
    let key = SourceKey {
        agent: CLAUDE_CODE.to_string(),
        session_id: session_id.to_string(),
        subagent_id: Some(file_id(path, true)?),
    };
    sized(path, key)
}

/// What a pass read of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
struct FileRead {
    key: SourceKey,
    to: u64,
    read: Read,
}

/// Where the next read of `found` starts: where the last one ended, or the
/// start of a file that shrank since, whose responses are already kept.
fn start_of(found: &Found, read_to: &HashMap<SourceKey, u64>) -> u64 {
    match read_to.get(&found.key) {
        Some(&to) if to <= found.size => to,
        _ => 0,
    }
}

/// Reads what each transcript gained, at most `budget` bytes in all and
/// only whole lines, until `stopped` says the daemon is going.
fn read_files(
    dir: &Path,
    read_to: &HashMap<SourceKey, u64>,
    budget: u64,
    stopped: &dyn Fn() -> bool,
) -> Vec<FileRead> {
    let mut left = budget;
    let mut reads = Vec::new();
    for found in transcripts(dir) {
        let from = start_of(&found, read_to);
        if from == found.size || left == 0 || stopped() {
            continue;
        }
        let whole_budget = left == budget;
        let Some(lines) = whole_lines(&found, from, left, whole_budget) else {
            continue;
        };
        left = left.saturating_sub(lines.read);
        let Some((text, to)) = lines.whole else { continue };
        let source = Source {
            session_id: &found.key.session_id,
            subagent_id: found.key.subagent_id.as_deref(),
        };
        let read = claude_code::read(&text, source, from);
        reads.push(FileRead { key: found.key, to, read });
    }
    reads
}

/// What reading a transcript gave: its whole lines with where they end,
/// if one was whole, and how many bytes it took to find out.
struct Lines {
    whole: Option<(String, u64)>,
    read: u64,
}

/// The whole lines of `found` from `from`, at most `left` bytes of them.
/// A line longer than a whole budget is read to its end. `None` when the
/// file could not be read.
fn whole_lines(
    found: &Found,
    from: u64,
    left: u64,
    whole_budget: bool,
) -> Option<Lines> {
    let mut file = std::fs::File::open(&found.path).ok()?;
    file.seek(SeekFrom::Start(from)).ok()?;
    let available = found.size - from;
    let mut bytes = Vec::new();
    let first = available.min(left);
    file.by_ref().take(first).read_to_end(&mut bytes).ok()?;
    let mut end = bytes.iter().rposition(|&b| b == b'\n');
    let long_line = whole_budget && first < available;
    while end.is_none() && long_line && (bytes.len() as u64) < available {
        let start = bytes.len();
        let step = LONG_LINE_STEP.min(available - start as u64);
        file.by_ref().take(step).read_to_end(&mut bytes).ok()?;
        end = bytes[start..].iter().position(|&b| b == b'\n');
        end = end.map(|at| start + at);
    }
    let read = bytes.len() as u64;
    let whole = end.map(|at| {
        bytes.truncate(at + 1);
        let to = from + bytes.len() as u64;
        // Valid text is taken as it is: a lossy copy would double a pass's
        // memory.
        let text = String::from_utf8(bytes).unwrap_or_else(|e| {
            String::from_utf8_lossy(e.as_bytes()).into_owned()
        });
        (text, to)
    });
    Some(Lines { whole, read })
}

/// The folders the responses and calls of `reads` ran in.
fn folders_of(reads: &[FileRead]) -> BTreeSet<String> {
    let responses = reads.iter().flat_map(|r| &r.read.responses);
    let calls = reads.iter().flat_map(|r| &r.read.calls);
    let folders = responses
        .filter_map(|r| r.cwd.clone())
        .chain(calls.filter_map(|c| c.cwd.clone()));
    folders.collect()
}

/// What a pass knows that its rows carry: the machine, the time zone, the
/// time of the pass and the project of each folder.
struct Stamp<'a> {
    machine_id: &'a str,
    utc_offset_s: i64,
    now_ms: i64,
    projects: &'a HashMap<String, Option<String>>,
}

impl Stamp<'_> {
    fn project(&self, cwd: Option<&String>) -> Option<String> {
        cwd.and_then(|cwd| self.projects.get(cwd).cloned().flatten())
    }

    fn batch(&self, file: FileRead) -> Batch {
        let Read { responses, calls, results, unread } = file.read;
        let requests = responses
            .iter()
            .filter_map(|r| {
                Some(ResponseRequest {
                    agent: CLAUDE_CODE.to_string(),
                    response_id: r.response_id.clone(),
                    request_id: r.request_id.clone()?,
                })
            })
            .collect();
        let response = |r: claude_code::Response| ResponseRow {
            agent: CLAUDE_CODE.to_string(),
            project_id: self.project(r.cwd.as_ref()),
            response_id: r.response_id,
            at_ms: r.at_ms,
            utc_offset_s: self.utc_offset_s,
            model: r.model,
            session_id: r.session_id,
            subagent_id: r.subagent_id,
            machine_id: self.machine_id.to_string(),
            client_version: r.client_version,
            tokens: r.tokens,
        };
        let call = |c: claude_code::ClawgCall| CallRow {
            agent: CLAUDE_CODE.to_string(),
            project_id: self.project(c.cwd.as_ref()),
            call_id: c.call_id,
            tool: c.tool,
            at_ms: c.at_ms,
            utc_offset_s: self.utc_offset_s,
            session_id: c.session_id,
            machine_id: self.machine_id.to_string(),
            request_chars: c.request_chars,
            response_chars: None,
        };
        let unread_row = |u: claude_code::Unread| UnreadRow {
            agent: CLAUDE_CODE.to_string(),
            line_id: u.line_id,
            client_version: u.client_version,
            seen_at_ms: self.now_ms,
        };
        Batch {
            responses: responses.into_iter().map(response).collect(),
            requests,
            calls: calls.into_iter().map(call).collect(),
            results,
            unread: unread.into_iter().map(unread_row).collect(),
            read_to: Some((file.key, file.to)),
        }
    }
}

/// What a pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Passed {
    pub files: usize,
    pub responses: usize,
    pub unread: usize,
    /// The daemon began to stop before every file was written.
    pub cut: bool,
}

/// Writes each file's rows in a transaction of its own, until `stopped`
/// says the daemon is going; a pass that ends whole is marked as the last.
fn write_reads(
    db: &mut UsageDb,
    reads: Vec<FileRead>,
    stamp: &Stamp<'_>,
    stopped: &dyn Fn() -> bool,
) -> Result<Passed, UsageError> {
    let mut passed = Passed::default();
    for file in reads {
        if stopped() {
            passed.cut = true;
            return Ok(passed);
        }
        let batch = stamp.batch(file);
        db.write(&batch)?;
        passed.files += 1;
        passed.responses += batch.responses.len();
        passed.unread += batch.unread.len();
    }
    db.end_pass(stamp.now_ms)?;
    Ok(passed)
}

/// What a pass is given besides the record.
#[cfg(test)]
struct PassInput<'a> {
    dir: &'a Path,
    budget: u64,
    utc_offset_s: i64,
    now_ms: i64,
    stopped: &'a dyn Fn() -> bool,
}

/// One whole pass with the projects known beforehand: for tests and for
/// whoever has no store to ask.
#[cfg(test)]
fn pass_with(
    db: &mut UsageDb,
    input: &PassInput<'_>,
    project_of: impl Fn(&str) -> Option<String>,
) -> Result<Passed, UsageError> {
    let read_to = db.read_to()?;
    let reads = read_files(input.dir, &read_to, input.budget, input.stopped);
    let projects: HashMap<String, Option<String>> = folders_of(&reads)
        .into_iter()
        .map(|cwd| {
            let project = project_of(&cwd);
            (cwd, project)
        })
        .collect();
    let machine_id = db.machine_id().to_string();
    let stamp = Stamp {
        machine_id: &machine_id,
        utc_offset_s: input.utc_offset_s,
        now_ms: input.now_ms,
        projects: &projects,
    };
    write_reads(db, reads, &stamp, input.stopped)
}

/// The record a running daemon writes, shared by its pass and its routes.
#[derive(Clone, Default)]
pub struct UsageLink(Link);

#[derive(Clone, Default)]
enum Link {
    /// [`super::metrics::METRICS_VAR`] turned it off: nothing is meant to be
    /// kept.
    #[default]
    Off,
    /// It is on and could not be opened: what comes is not kept, and whoever
    /// asked for it is told.
    Unopened,
    Open(Arc<Shared>),
}

/// The record is on and did not take what it was given; the log says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the usage record could not be written")]
pub struct NotRecorded;

struct Shared {
    db: Mutex<UsageDb>,
    /// Asks for a pass now, as the end of a session does.
    wake: Notify,
}

impl UsageLink {
    /// Opens `usage.db` in `base_dir` when `enabled`. A file that cannot be
    /// opened leaves the record off until the next start, with one `warn`.
    pub fn open(base_dir: &Path, enabled: bool, now_ms: i64) -> Self {
        if !enabled {
            return Self(Link::Off);
        }
        let path = base_dir.join(USAGE_FILE);
        match UsageDb::open(&path, now_ms) {
            Ok(db) => Self(Link::Open(Arc::new(Shared {
                db: Mutex::new(db),
                wake: Notify::new(),
            }))),
            Err(e) => {
                log::warn!(
                    "the usage record is not kept in {} until the next \
                     start: {e}",
                    path.display()
                );
                Self(Link::Unopened)
            }
        }
    }

    fn shared(&self) -> Option<&Arc<Shared>> {
        match &self.0 {
            Link::Open(shared) => Some(shared),
            Link::Off | Link::Unopened => None,
        }
    }

    /// Runs `write` on the record off the runtime's threads, logging a
    /// failure; `None` when there is no record to write to.
    fn write_with(
        &self,
        what: &'static str,
        write: impl FnOnce(&mut UsageDb) -> Result<(), UsageError>
            + Send
            + 'static,
    ) -> Option<JoinHandle<Result<(), NotRecorded>>> {
        let shared = self.shared()?.clone();
        Some(tokio::task::spawn_blocking(move || {
            let mut db = shared.db.lock().unwrap_or_else(|e| e.into_inner());
            write(&mut db).map_err(|e| {
                log::warn!("could not record {what} in the usage record: {e}");
                NotRecorded
            })
        }))
    }

    /// [`Self::write_with`], answered once the write is in: a merge, a
    /// delete or an undo is answered after it, so an undo the user asks for
    /// next finds what its merge or delete noted. A record that is off takes
    /// nothing and is no failure.
    async fn write_awaited(
        &self,
        what: &'static str,
        write: impl FnOnce(&mut UsageDb) -> Result<(), UsageError>
            + Send
            + 'static,
    ) -> Result<(), NotRecorded> {
        let Some(writing) = self.write_with(what, write) else {
            return match self.0 {
                Link::Unopened => Err(NotRecorded),
                Link::Off | Link::Open(_) => Ok(()),
            };
        };
        writing.await.unwrap_or_else(|e| {
            log::warn!("could not record {what} in the usage record: {e}");
            Err(NotRecorded)
        })
    }

    /// [`Self::write_awaited`] for a project change: it is already made in
    /// the memory store, so a failure stays in the log and changes no answer.
    async fn follow(
        &self,
        what: &'static str,
        write: impl FnOnce(&mut UsageDb) -> Result<(), UsageError>
            + Send
            + 'static,
    ) {
        let _ = self.write_awaited(what, write).await;
    }

    /// The rows of `from` are `into`'s from now on, noted under merge
    /// `merge_id`.
    pub async fn merge_project(&self, from: &str, into: &str, merge_id: i64) {
        let (from, into) = (from.to_string(), into.to_string());
        self.follow("a project merge", move |db| {
            db.merge_project(&from, &into, merge_id)
        })
        .await;
    }

    /// The rows of a deleted project stay, without it, noted under delete
    /// `delete_id`.
    pub async fn delete_project(&self, project_id: &str, delete_id: i64) {
        let project_id = project_id.to_string();
        self.follow("a project delete", move |db| {
            db.delete_project(&project_id, delete_id)
        })
        .await;
    }

    /// Gives `source` back the rows merge `merge_id` moved to `target`.
    pub async fn undo_merge(&self, merge_id: i64, source: &str, target: &str) {
        let (source, target) = (source.to_string(), target.to_string());
        self.follow("a project merge's undo", move |db| {
            db.undo_merge(merge_id, &source, &target)
        })
        .await;
    }

    /// Gives `project_id` back the rows delete `delete_id` left without it.
    pub async fn undo_delete(&self, delete_id: i64, project_id: &str) {
        let project_id = project_id.to_string();
        self.follow("a project delete's undo", move |db| {
            db.undo_delete(delete_id, &project_id)
        })
        .await;
    }

    /// Gives back the rows still noted under a project change `store` has
    /// undone, as an older clawg leaves the requests of one it undoes.
    pub async fn settle_undone(&self, store: &MemoryStore) {
        if self.shared().is_none() {
            return;
        }
        match undone_changes(store).await {
            Ok(undone) => {
                self.follow("the project changes undone", move |db| {
                    db.settle_undone(&undone)
                })
                .await
            }
            Err(e) => log::warn!(
                "could not read the project changes undone for the usage \
                 record: {e}"
            ),
        }
    }

    /// Keeps what a run that reports its own usage spent, as one response.
    pub fn record(&self, mut row: ResponseRow) {
        self.write_with("a run", move |db| {
            row.machine_id = db.machine_id().to_string();
            db.write(&Batch { responses: vec![row], ..Batch::default() })
        });
    }

    /// Keeps the requests a client's telemetry reported, answered once
    /// they are written; nothing when the record is off. `project_of` gives
    /// the project of a session and is asked with the record held: a merge or
    /// a delete changes what it answers before it moves the rows, so a row is
    /// written either under the project it ends in or in time to be moved.
    pub async fn record_api_requests(
        &self,
        mut rows: Vec<ApiRequestRow>,
        project_of: impl Fn(&str) -> Option<String> + Send + 'static,
    ) -> Result<(), NotRecorded> {
        self.write_awaited("a client's requests", move |db| {
            let machine_id = db.machine_id().to_string();
            for row in &mut rows {
                row.machine_id.clone_from(&machine_id);
                row.project_id = project_of(&row.session_id);
            }
            db.write_api_requests(&rows).map(drop)
        })
        .await
    }

    /// Asks for a pass now.
    pub fn wake(&self) {
        if let Some(shared) = self.shared() {
            shared.wake.notify_one();
        }
    }
}

/// The pass's task, and how to end it.
pub struct UsageTask {
    stop: Arc<std::sync::atomic::AtomicBool>,
    stopping: Arc<Notify>,
    task: JoinHandle<()>,
}

impl UsageTask {
    /// Runs a pass over the transcripts in `dir` at once and then every
    /// [`PASS_EVERY`], or sooner when asked; `None` when the record is off.
    pub fn spawn(
        link: &UsageLink,
        store: Arc<MemoryStore>,
        dir: Option<PathBuf>,
    ) -> Option<Self> {
        let shared = link.shared()?.clone();
        let dir = dir?;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stopping = Arc::new(Notify::new());
        let looping = Looping { shared, store, dir, stop: stop.clone() };
        let task = tokio::spawn(run_passes(looping, stopping.clone()));
        Some(Self { stop, stopping, task })
    }

    /// Ends the pass between two files and waits for it, at most `bound`.
    pub async fn close(self, bound: Duration) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        self.stopping.notify_one();
        if tokio::time::timeout(bound, self.task).await.is_err() {
            log::warn!(
                "the usage pass did not end within {} ms",
                bound.as_millis()
            );
        }
    }
}

struct Looping {
    shared: Arc<Shared>,
    store: Arc<MemoryStore>,
    dir: PathBuf,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Looping {
    fn stopped(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::SeqCst)
    }
}

async fn run_passes(looping: Looping, stopping: Arc<Notify>) {
    let looping = Arc::new(looping);
    while !looping.stopped() {
        if let Err(e) = one_pass(looping.clone()).await {
            log::warn!("the usage pass failed: {e}");
        }
        tokio::select! {
            _ = tokio::time::sleep(PASS_EVERY) => {}
            _ = looping.shared.wake.notified() => {}
            _ = stopping.notified() => {}
        }
    }
}

async fn one_pass(looping: Arc<Looping>) -> Result<Passed, String> {
    let reading = looping.clone();
    let reads = tokio::task::spawn_blocking(move || {
        let db = reading.shared.db.lock().unwrap_or_else(|e| e.into_inner());
        let read_to = db.read_to()?;
        drop(db);
        let stopped = || reading.stopped();
        Ok::<_, UsageError>(read_files(
            &reading.dir,
            &read_to,
            PASS_BUDGET,
            &stopped,
        ))
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    if reads.is_empty() {
        return Ok(Passed::default());
    }
    let mut projects = HashMap::new();
    for cwd in folders_of(&reads) {
        let found = project_of_folder(&looping.store, Path::new(&cwd)).await;
        let project = found.unwrap_or_else(|e| {
            log::debug!("no project for a session's folder: {e}");
            None
        });
        projects.insert(cwd, project);
    }
    let writing = looping.clone();
    tokio::task::spawn_blocking(move || {
        let locked = writing.shared.db.lock();
        let mut db = locked.unwrap_or_else(|e| e.into_inner());
        let machine_id = db.machine_id().to_string();
        let stamp = Stamp {
            machine_id: &machine_id,
            utc_offset_s: super::process::utc_offset_s(),
            now_ms: super::lifecycle::now_ms() as i64,
            projects: &projects,
        };
        let stopped = || writing.stopped();
        write_reads(&mut db, reads, &stamp, &stopped)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;

    const NOW: i64 = 1_796_292_000_000;

    fn response_line(id: &str, cwd: &str) -> String {
        let line = json!({
            "type": "assistant",
            "uuid": format!("line-{id}"),
            "version": "2.1.330",
            "cwd": cwd,
            "timestamp": "2026-12-03T10:00:00Z",
            "message": {
                "id": id,
                "model": "claude-opus-4-5",
                "content": [{ "type": "text", "text": "words" }],
                "usage": { "input_tokens": 1, "output_tokens": 2,
                           "cache_read_input_tokens": 3,
                           "cache_creation_input_tokens": 4 }
            }
        });
        format!("{line}\n")
    }

    // Fields drop in order: the record closes before its folder is removed,
    // which Windows refuses while the file is open.
    struct Fixture {
        db: UsageDb,
        projects: PathBuf,
        _dir: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let projects = dir.path().join("projects");
            let db_path = dir.path().join(USAGE_FILE);
            let db = UsageDb::open(&db_path, NOW).unwrap();
            Self { _dir: dir, projects, db }
        }

        fn transcript(&self, session: &str) -> PathBuf {
            let folder = self.projects.join("-work-app");
            std::fs::create_dir_all(&folder).unwrap();
            folder.join(format!("{session}.jsonl"))
        }

        fn append(&self, session: &str, text: &str) {
            use std::io::Write;
            let path = self.transcript(session);
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .unwrap();
            file.write_all(text.as_bytes()).unwrap();
        }

        fn pass(&mut self, budget: u64) -> Passed {
            self.pass_until(budget, &|| false)
        }

        fn pass_until(
            &mut self,
            budget: u64,
            stopped: &dyn Fn() -> bool,
        ) -> Passed {
            let input = PassInput {
                dir: &self.projects,
                budget,
                utc_offset_s: 0,
                now_ms: NOW,
                stopped,
            };
            pass_with(&mut self.db, &input, |_| None).unwrap()
        }

        fn ids(&self) -> Vec<String> {
            let rows = self.db.responses_since(0).unwrap();
            rows.into_iter().map(|r| r.response_id).collect()
        }

        fn read_to(&self, session: &str) -> Option<u64> {
            let key = SourceKey {
                agent: CLAUDE_CODE.into(),
                session_id: session.into(),
                subagent_id: None,
            };
            self.db.read_to().unwrap().get(&key).copied()
        }
    }

    #[test]
    fn a_pass_reads_only_what_is_new() {
        let mut f = Fixture::new();
        let first = response_line("msg_1", "/work/app");
        f.append("s1", &first);
        assert_eq!(f.pass(PASS_BUDGET).responses, 1);
        assert_eq!(f.read_to("s1"), Some(first.len() as u64));

        let nothing = f.pass(PASS_BUDGET);
        assert_eq!(nothing.files, 0, "an unchanged file is not read");

        f.append("s1", &response_line("msg_2", "/work/app"));
        let passed = f.pass(PASS_BUDGET);

        assert_eq!((passed.files, passed.responses), (1, 1));
        assert_eq!(f.ids(), ["msg_1", "msg_2"]);
    }

    #[test]
    fn a_pass_keeps_the_request_of_each_response() {
        let mut f = Fixture::new();
        let mut line: serde_json::Value =
            serde_json::from_str(&response_line("msg_1", "/work/app")).unwrap();
        line["requestId"] = json!("req_1");
        f.append("s1", &format!("{line}\n"));
        f.append("s1", &response_line("msg_2", "/work/app"));

        f.pass(PASS_BUDGET);

        let links = f.db.response_requests_since(0).unwrap();
        let pairs: Vec<(&str, &str)> = links
            .iter()
            .map(|l| (l.response_id.as_str(), l.request_id.as_str()))
            .collect();
        assert_eq!(pairs, [("msg_1", "req_1")]);
    }

    #[test]
    fn a_half_written_line_waits() {
        let mut f = Fixture::new();
        let whole = response_line("msg_1", "/work/app");
        let next = response_line("msg_2", "/work/app");
        let (half, rest) = next.split_at(next.len() / 2);
        f.append("s1", &format!("{whole}{half}"));

        f.pass(PASS_BUDGET);
        assert_eq!(f.ids(), ["msg_1"]);
        assert_eq!(f.read_to("s1"), Some(whole.len() as u64));

        f.append("s1", rest);
        f.pass(PASS_BUDGET);
        assert_eq!(f.ids(), ["msg_1", "msg_2"]);
        assert!(f.db.unread(false).unwrap().is_empty(), "no half was read");
    }

    #[test]
    fn a_shrunk_file_is_read_again() {
        let mut f = Fixture::new();
        let lines = [
            response_line("msg_1", "/work/app"),
            response_line("msg_2", "/work/app"),
        ];
        f.append("s1", &lines.concat());
        f.pass(PASS_BUDGET);

        let path = f.transcript("s1");
        let rewritten =
            format!("{}{}", lines[1], response_line("msg_3", "/work/app"));
        std::fs::write(&path, &rewritten[..lines[1].len()]).unwrap();
        f.pass(PASS_BUDGET);
        std::fs::write(&path, &rewritten).unwrap();
        f.pass(PASS_BUDGET);

        assert_eq!(f.ids(), ["msg_1", "msg_2", "msg_3"]);
        assert_eq!(f.read_to("s1"), Some(rewritten.len() as u64));
    }

    #[test]
    fn a_pass_stops_at_its_limit() {
        let mut f = Fixture::new();
        let line = response_line("msg_a", "/work/app");
        let budget = line.len() as u64 * 3;
        for session in ["s1", "s2"] {
            let text: String = (0..2)
                .map(|n| response_line(&format!("msg_{session}_{n}"), "/w"))
                .collect();
            f.append(session, &text);
        }

        f.pass(budget);
        let first: u64 = ["s1", "s2"]
            .iter()
            .filter_map(|s| f.read_to(s))
            .sum();
        assert!(first <= budget, "{first} read with a budget of {budget}");
        assert_eq!(f.ids().len(), 3, "{:?}", f.ids());

        f.pass(budget);
        assert_eq!(f.ids().len(), 4, "the rest in the next pass");
    }

    #[test]
    fn a_line_that_does_not_fit_spends_what_was_read() {
        let mut f = Fixture::new();
        let short = response_line("msg_1", "/w");
        let long_cwd = "/work".repeat(short.len());
        f.append("s1", &short);
        f.append("s2", &response_line("msg_2", &long_cwd));
        f.append("s3", &response_line("msg_3", "/w"));

        f.pass(short.len() as u64 * 2);

        assert_eq!(f.ids(), ["msg_1"], "the cut line spent the rest");
    }

    #[test]
    fn a_line_longer_than_the_budget_is_read_whole() {
        let mut f = Fixture::new();
        let line = response_line("msg_long", "/work/app");
        f.append("s1", &line);

        f.pass(line.len() as u64 / 3);

        assert_eq!(f.ids(), ["msg_long"]);
    }

    #[test]
    fn a_stop_leaves_no_half_pass() {
        let mut f = Fixture::new();
        f.append("s1", &response_line("msg_1", "/work/app"));
        f.append("s2", &response_line("msg_2", "/work/app"));
        let asked = Cell::new(0);
        // Reading asks twice, once per file; the write of the first file
        // asks a third time and the second's a fourth.
        let stopped = || {
            asked.set(asked.get() + 1);
            asked.get() > 3
        };

        let cut = f.pass_until(PASS_BUDGET, &stopped);

        assert!(cut.cut, "{cut:?}");
        assert_eq!(f.ids(), ["msg_1"]);
        assert!(f.read_to("s1").is_some());
        assert_eq!(f.read_to("s2"), None, "nothing of s2 is counted");
        assert!(f.db.unread(true).unwrap().is_empty());

        f.pass(PASS_BUDGET);
        assert_eq!(f.ids(), ["msg_1", "msg_2"]);
    }

    #[test]
    fn subagent_files_are_read_with_their_session() {
        let mut f = Fixture::new();
        f.append("s1", &response_line("msg_1", "/work/app"));
        let session = f.projects.join("-work-app").join("s1");
        let subagents = session.join("subagents");
        std::fs::create_dir_all(&subagents).unwrap();
        let line = response_line("msg_2", "/work/app");
        std::fs::write(subagents.join("agent-a1.jsonl"), line).unwrap();

        f.pass(PASS_BUDGET);

        let rows = f.db.responses_since(0).unwrap();
        let of_subagent: Vec<(&str, Option<&str>)> = rows
            .iter()
            .map(|r| (r.session_id.as_str(), r.subagent_id.as_deref()))
            .collect();
        assert_eq!(of_subagent, [("s1", None), ("s1", Some("agent-a1"))]);
    }

    #[tokio::test]
    async fn a_project_merge_answers_once_its_rows_moved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(USAGE_FILE);
        let mut row = ResponseRow {
            agent: CLAUDE_CODE.into(),
            response_id: "msg_1".into(),
            at_ms: NOW,
            utc_offset_s: 0,
            model: "claude-opus-4-5".into(),
            project_id: Some("a".into()),
            session_id: "s1".into(),
            subagent_id: None,
            machine_id: String::new(),
            client_version: None,
            tokens: Default::default(),
        };
        {
            let mut db = UsageDb::open(&path, NOW).unwrap();
            row.machine_id = db.machine_id().to_string();
            db.write(&Batch { responses: vec![row], ..Batch::default() })
                .unwrap();
        }
        let link = UsageLink::open(dir.path(), true, NOW);
        let shared = link.shared().unwrap().clone();
        let (locked, is_locked) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        // A pass holding the record while the merge comes in.
        let pass = std::thread::spawn(move || {
            let _db = shared.db.lock().unwrap();
            locked.send(()).unwrap();
            released.recv().ok();
        });
        is_locked.recv().unwrap();

        let mut merging = Box::pin(link.merge_project("a", "b", 1));
        let early =
            tokio::time::timeout(Duration::from_millis(100), &mut merging)
                .await;
        release.send(()).unwrap();
        pass.join().unwrap();
        merging.await;

        assert!(early.is_err(), "answered before its rows moved");
        let db = UsageDb::open_read_only(&path).unwrap();
        let project = db.responses_since(0).unwrap()[0].project_id.clone();
        assert_eq!(project.as_deref(), Some("b"));
        drop(db);
        drop(link);
    }

    fn request_row(id: &str) -> ApiRequestRow {
        ApiRequestRow {
            agent: CLAUDE_CODE.into(),
            request_id: id.into(),
            at_ms: NOW,
            utc_offset_s: 0,
            session_id: "s1".into(),
            project_id: None,
            machine_id: String::new(),
            model: "claude-haiku-5-5".into(),
            query_source: None,
            tokens: Default::default(),
            cost_usd_micros: Some(1),
        }
    }

    #[tokio::test]
    async fn a_request_that_waits_behind_a_merge_goes_to_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let link = UsageLink::open(dir.path(), true, NOW);
        let shared = link.shared().unwrap().clone();
        let current = Arc::new(Mutex::new("old"));
        let (locked, is_locked) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let merge = std::thread::spawn({
            let (shared, current) = (shared.clone(), current.clone());
            move || {
                let _db = shared.db.lock().unwrap();
                locked.send(()).unwrap();
                released.recv().ok();
                *current.lock().unwrap() = "new";
            }
        });
        is_locked.recv().unwrap();
        let project_of =
            move |_: &str| Some(current.lock().unwrap().to_string());
        let mut writing = Box::pin(
            link.record_api_requests(vec![request_row("r")], project_of),
        );

        // The export is in flight while the merge changes the registry.
        let early =
            tokio::time::timeout(Duration::from_millis(100), &mut writing)
                .await;
        release.send(()).unwrap();
        merge.join().unwrap();

        assert!(early.is_err(), "written before the merge let the record go");
        assert_eq!(writing.await, Ok(()));

        let kept = shared.db.lock().unwrap().api_requests_since(0).unwrap();
        assert_eq!(kept[0].project_id.as_deref(), Some("new"));
    }

    #[tokio::test]
    async fn a_failed_write_is_told_apart_from_a_record_that_is_off() {
        let dir = tempfile::tempdir().unwrap();
        // A folder where the file goes cannot be opened as one.
        std::fs::create_dir(dir.path().join(USAGE_FILE)).unwrap();
        let sent = |link: UsageLink| async move {
            link.record_api_requests(vec![request_row("r")], |_| None).await
        };

        let unopened = UsageLink::open(dir.path(), true, NOW);
        assert_eq!(sent(unopened).await, Err(NotRecorded));
        let off = UsageLink::open(dir.path(), false, NOW);
        assert_eq!(sent(off).await, Ok(()));
    }

    #[tokio::test]
    async fn an_unknown_folder_registers_no_project() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let folder = tempfile::tempdir().unwrap();
        let projects = || {
            store.conn_for_test().call(|c| {
                c.query_row("SELECT COUNT(*) FROM project", [], |r| {
                    r.get::<_, i64>(0)
                })
            })
        };
        let before = projects().await.unwrap();

        let found = project_of_folder(&store, folder.path()).await.unwrap();

        assert_eq!(found, None);
        assert_eq!(projects().await.unwrap(), before);
        let mut f = Fixture::new();
        f.append("s1", &response_line("msg_1", "/nowhere/known"));
        f.pass(PASS_BUDGET);
        let rows = f.db.responses_since(0).unwrap();
        assert_eq!(rows[0].project_id, None);
    }

    #[test]
    fn a_known_folder_gives_its_project() {
        let mut f = Fixture::new();
        f.append("s1", &response_line("msg_1", "/work/app"));
        let input = PassInput {
            dir: &f.projects,
            budget: PASS_BUDGET,
            utc_offset_s: -10_800,
            now_ms: NOW,
            stopped: &|| false,
        };
        let project_of = |cwd: &str| {
            (cwd == "/work/app").then(|| "app-1a2b".to_string())
        };

        pass_with(&mut f.db, &input, project_of).unwrap();

        let rows = f.db.responses_since(0).unwrap();
        assert_eq!(rows[0].project_id.as_deref(), Some("app-1a2b"));
        assert_eq!(rows[0].utc_offset_s, -10_800);
        assert_eq!(rows[0].machine_id, f.db.machine_id());
    }

    #[test]
    fn the_transcripts_are_under_the_config_folder() {
        let home = Path::new("/home/someone");
        let dir = transcripts_dir(Some(home), None);
        assert_eq!(dir, Some(home.join(".claude").join("projects")));
        let set = Some(std::ffi::OsString::from("/elsewhere"));
        let dir = transcripts_dir(Some(home), set);
        assert_eq!(dir, Some(Path::new("/elsewhere").join("projects")));
    }
}
