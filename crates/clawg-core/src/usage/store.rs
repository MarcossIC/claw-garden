//! `usage.db`: the usage record, in a file of its own.
//!
//! Not inside `memory.db`, whose snapshots and restores it would follow, nor
//! inside `metrics.db`, which forgets after a while: the record is kept for
//! good, and a clawg older than it never opens it. Nothing is dropped by
//! age.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::{params, Connection, ErrorCode, OpenFlags, OptionalExtension};

use super::claude_code::CallResult;
use super::projects::Undone;
use super::Tokens;
use crate::metrics::store::{create_private, is_unreadable, set_aside_path};

pub const USAGE_FILE: &str = "usage.db";

/// The schema this clawg writes. A file of a later one is refused whole.
const SCHEMA_VERSION: i64 = 1;

const MACHINE_KEY: &str = "machine_id";
const LAST_PASS_KEY: &str = "last_pass_ms";

/// How long a reader waits for a journal its writer is removing, and how
/// often it looks again.
const JOURNAL_WAIT: Duration = Duration::from_secs(5);
const JOURNAL_POLL: Duration = Duration::from_millis(20);
const BUSY_WAIT: Duration = Duration::from_secs(5);

/// The tables a copy of the record must have to be imported. The journal of
/// project changes is not one: its numbers are those of this profile's
/// memory store.
const RECORD_TABLES: [&str; 3] = ["response", "clawg_call", "unread_line"];

/// The tables whose rows belong to a project, each with the column that,
/// beside `agent`, keys a row.
const ROW_TABLES: [(&str, &str); 3] = [
    ("response", "response_id"),
    ("clawg_call", "call_id"),
    ("api_request", "request_id"),
];

/// The tables a copy made before them may lack: imported only when the copy
/// has them.
const LATER_TABLES: [&str; 2] = ["api_request", "response_request"];

/// The kinds of project change the journal notes.
const MERGE: &str = "merge";
const DELETE: &str = "delete";

/// The table whose rows are noted under a kind of their own.
const REQUEST_TABLE: &str = "api_request";

/// The kind the rows of `table` are noted under for a change of `kind`. A
/// clawg from before `api_request` undoes a change by moving the rows of the
/// tables it knows and forgetting all it finds noted under `kind`: under
/// another one the requests stay noted, and [`UsageDb::settle_undone`] gives
/// them back.
fn noted_kind(kind: &str, table: &str) -> String {
    match table {
        REQUEST_TABLE => format!("{kind}_request"),
        _ => kind.to_string(),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UsageError {
    #[error("{0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error(
        "usage.db has schema {0}, newer than this clawg knows \
         ({SCHEMA_VERSION})"
    )]
    Newer(i64),
    #[error("{} is not a copy of the usage record", .0.display())]
    NotUsage(PathBuf),
    #[error("{} already exists", .0.display())]
    Exists(PathBuf),
    #[error("SQLite needs the path {} as UTF-8", .0.display())]
    NonUtf8Path(PathBuf),
}

/// One response of a model, as the record keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseRow {
    pub agent: String,
    pub response_id: String,
    pub at_ms: i64,
    /// Local time minus UTC where it was recorded, in seconds.
    pub utc_offset_s: i64,
    pub model: String,
    pub project_id: Option<String>,
    pub session_id: String,
    pub subagent_id: Option<String>,
    pub machine_id: String,
    pub client_version: Option<String>,
    pub tokens: Tokens,
}

/// One call of a tool of clawg, by its sizes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallRow {
    pub agent: String,
    pub call_id: String,
    pub tool: String,
    pub at_ms: i64,
    pub utc_offset_s: i64,
    pub project_id: Option<String>,
    pub session_id: String,
    pub machine_id: String,
    pub request_chars: u64,
    pub response_chars: Option<u64>,
}

/// One request a client reported making to a model, with what it cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiRequestRow {
    pub agent: String,
    pub request_id: String,
    pub at_ms: i64,
    pub utc_offset_s: i64,
    pub session_id: String,
    pub project_id: Option<String>,
    pub machine_id: String,
    pub model: String,
    /// What the request was for, as the client names it.
    pub query_source: Option<String>,
    /// Never a reasoning count: the client does not report one apart.
    pub tokens: Tokens,
    pub cost_usd_micros: Option<u64>,
}

/// The request a response of a transcript answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResponseRequest {
    pub agent: String,
    pub response_id: String,
    pub request_id: String,
}

/// A response line that could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadRow {
    pub agent: String,
    pub line_id: String,
    pub client_version: String,
    pub seen_at_ms: i64,
}

/// A file a pass reads: the agent that wrote it, its session and, for a
/// subagent's, the subagent. Never its path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceKey {
    pub agent: String,
    pub session_id: String,
    pub subagent_id: Option<String>,
}

/// What one file gave in a pass, written in one transaction with how far
/// the file was read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Batch {
    pub responses: Vec<ResponseRow>,
    pub requests: Vec<ResponseRequest>,
    pub calls: Vec<CallRow>,
    pub results: Vec<CallResult>,
    pub unread: Vec<UnreadRow>,
    pub read_to: Option<(SourceKey, u64)>,
}

/// The unread lines of one client version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadCount {
    pub agent: String,
    pub client_version: String,
    pub lines: u64,
}

/// What an import added.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Imported {
    pub responses: u64,
    pub calls: u64,
    pub unread: u64,
    pub api_requests: u64,
}

pub struct UsageDb {
    conn: Connection,
    machine_id: String,
}

impl UsageDb {
    /// Opens `path` to write, creating it (owner-only on Unix) with its
    /// schema and a machine id. A file SQLite does not recognise is renamed
    /// to `usage.db.corrupt-<ms>` and a new one is created.
    pub fn open(path: &Path, now_ms: i64) -> Result<Self, UsageError> {
        match Self::open_writable(path) {
            Err(UsageError::Sqlite(e)) if is_unreadable(&e) => {
                let aside = set_aside_path(path, now_ms);
                std::fs::rename(path, &aside)?;
                log::warn!(
                    "{} was not a readable SQLite file ({e}); kept it as {} \
                     and started a new one",
                    path.display(),
                    aside.display()
                );
                Self::open_writable(path)
            }
            other => other,
        }
    }

    /// Opens `path` to read, without creating or changing anything. A
    /// journal its writer is still removing is waited for.
    pub fn open_read_only(path: &Path) -> Result<Self, UsageError> {
        let deadline = Instant::now() + JOURNAL_WAIT;
        loop {
            match Self::open_reader(path) {
                Err(UsageError::Sqlite(e))
                    if e.sqlite_error_code() == Some(ErrorCode::ReadOnly)
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(JOURNAL_POLL);
                }
                opened => return opened,
            }
        }
    }

    fn open_reader(path: &Path) -> Result<Self, UsageError> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(path, flags)?;
        conn.busy_timeout(BUSY_WAIT)?;
        check_version(&conn)?;
        let machine_id = meta(&conn, MACHINE_KEY)?.unwrap_or_default();
        Ok(Self { conn, machine_id })
    }

    fn open_writable(path: &Path) -> Result<Self, UsageError> {
        create_private(path)?;
        let conn = Connection::open(path)?;
        conn.busy_timeout(BUSY_WAIT)?;
        check_version(&conn)?;
        conn.execute_batch(SCHEMA)?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        let machine_id = match meta(&conn, MACHINE_KEY)? {
            Some(id) => id,
            None => {
                let id = uuid::Uuid::new_v4().simple().to_string();
                set_meta(&conn, MACHINE_KEY, &id)?;
                id
            }
        };
        Ok(Self { conn, machine_id })
    }

    /// The id this record gives the machine it is written on: drawn at
    /// random when the file was made, with nothing of the machine or its
    /// user in it.
    pub fn machine_id(&self) -> &str {
        &self.machine_id
    }

    /// Writes `batch` in one transaction: a response or a call already
    /// kept is left as it is, and the file is marked read up to where the
    /// batch ends.
    pub fn write(&mut self, batch: &Batch) -> Result<(), UsageError> {
        let tx = self.conn.transaction()?;
        for row in &batch.responses {
            insert_response(&tx, row)?;
        }
        for link in &batch.requests {
            tx.execute(
                "INSERT OR IGNORE INTO response_request \
                 (agent, response_id, request_id) VALUES (?1, ?2, ?3)",
                params![link.agent, link.response_id, link.request_id],
            )?;
        }
        for row in &batch.calls {
            insert_call(&tx, row)?;
        }
        for result in &batch.results {
            tx.execute(
                "UPDATE clawg_call SET response_chars = ?2 \
                 WHERE call_id = ?1",
                params![result.call_id, result.response_chars as i64],
            )?;
        }
        for row in &batch.unread {
            insert_unread(&tx, row)?;
        }
        if let Some((key, offset)) = &batch.read_to {
            tx.execute(
                "INSERT OR REPLACE INTO source \
                 (agent, session_id, subagent_id, read_to) \
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    key.agent,
                    key.session_id,
                    key.subagent_id.as_deref().unwrap_or_default(),
                    *offset as i64
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Writes `rows` in one transaction, leaving a request already kept as
    /// it is, and says how many were new.
    pub fn write_api_requests(
        &mut self,
        rows: &[ApiRequestRow],
    ) -> Result<usize, UsageError> {
        let tx = self.conn.transaction()?;
        let mut added = 0;
        for row in rows {
            added += insert_api_request(&tx, row)?;
        }
        tx.commit()?;
        Ok(added)
    }

    /// How far each file was read.
    pub fn read_to(
        &self,
    ) -> Result<std::collections::HashMap<SourceKey, u64>, UsageError> {
        let mut stmt = self.conn.prepare(
            "SELECT agent, session_id, subagent_id, read_to FROM source",
        )?;
        let rows = stmt.query_map([], |r| {
            let subagent: String = r.get(2)?;
            let key = SourceKey {
                agent: r.get(0)?,
                session_id: r.get(1)?,
                subagent_id: (!subagent.is_empty()).then_some(subagent),
            };
            Ok((key, r.get::<_, i64>(3)? as u64))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Marks the end of a pass at `at_ms`: the unread lines seen at that
    /// time are the last pass's.
    pub fn end_pass(&mut self, at_ms: i64) -> Result<(), UsageError> {
        set_meta(&self.conn, LAST_PASS_KEY, &at_ms.to_string())?;
        Ok(())
    }

    /// The rows of `from` are `into`'s, noted under merge `merge_id` of the
    /// memory store so that undoing it can give them back.
    pub fn merge_project(
        &mut self,
        from: &str,
        into: &str,
        merge_id: i64,
    ) -> Result<(), UsageError> {
        let tx = self.conn.transaction()?;
        note_rows(&tx, MERGE, merge_id, from)?;
        for (table, _) in ROW_TABLES {
            tx.execute(
                &format!(
                    "UPDATE {table} SET project_id = ?2 \
                     WHERE project_id = ?1"
                ),
                params![from, into],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The rows of a deleted project stay, without their project, noted
    /// under delete `delete_id` of the memory store so that undoing it can
    /// give them back.
    pub fn delete_project(
        &mut self,
        project_id: &str,
        delete_id: i64,
    ) -> Result<(), UsageError> {
        let tx = self.conn.transaction()?;
        note_rows(&tx, DELETE, delete_id, project_id)?;
        for (table, _) in ROW_TABLES {
            tx.execute(
                &format!(
                    "UPDATE {table} SET project_id = NULL \
                     WHERE project_id = ?1"
                ),
                [project_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Undoes merge `merge_id` of `source` into `target`: the rows it noted
    /// as `source`'s and that are still `target`'s go back. A row that moved
    /// on since, and what `target` got after the merge, stay.
    pub fn undo_merge(
        &mut self,
        merge_id: i64,
        source: &str,
        target: &str,
    ) -> Result<(), UsageError> {
        self.give_back(MERGE, merge_id, source, Some(target))
    }

    /// Undoes delete `delete_id` of `project_id`: the rows it noted and that
    /// are still without a project are the project's again.
    pub fn undo_delete(
        &mut self,
        delete_id: i64,
        project_id: &str,
    ) -> Result<(), UsageError> {
        self.give_back(DELETE, delete_id, project_id, None)
    }

    /// Undoes each of `undone`, the changes the memory store has undone, that
    /// still has rows noted: an older clawg undid it without knowing all of
    /// them, or its write here failed.
    pub fn settle_undone(
        &mut self,
        undone: &[Undone],
    ) -> Result<(), UsageError> {
        for change in undone {
            match change {
                Undone::Merge { id, source, target } => {
                    self.undo_merge(*id, source, target)?
                }
                Undone::Delete { id, project } => {
                    self.undo_delete(*id, project)?
                }
            }
        }
        Ok(())
    }

    /// Gives `owner` back the rows change `change_id` of `kind` noted as its
    /// own and that are where the change left them, `now_in`, and forgets
    /// what the change noted: the memory store undoes a change only once.
    fn give_back(
        &mut self,
        kind: &str,
        change_id: i64,
        owner: &str,
        now_in: Option<&str>,
    ) -> Result<(), UsageError> {
        let tx = self.conn.transaction()?;
        for (table, id) in ROW_TABLES {
            tx.execute(
                &format!(
                    "UPDATE {table} SET project_id = ?3 \
                     WHERE project_id IS ?4 AND (agent, {id}) IN ( \
                       SELECT agent, row_id FROM project_change \
                       WHERE kind = ?1 AND change_id = ?2 \
                       AND row_table = '{table}' AND project_id = ?3)"
                ),
                params![noted_kind(kind, table), change_id, owner, now_in],
            )?;
        }
        forget_change(&tx, kind, change_id)?;
        tx.commit()?;
        Ok(())
    }

    /// The responses from `since_ms` on, oldest first.
    pub fn responses_since(
        &self,
        since_ms: i64,
    ) -> Result<Vec<ResponseRow>, UsageError> {
        let mut stmt = self.conn.prepare(
            "SELECT agent, response_id, at_ms, utc_offset_s, model, \
             project_id, session_id, subagent_id, machine_id, \
             client_version, input, output, cache_read, cache_write, \
             reasoning FROM response WHERE at_ms >= ?1 \
             ORDER BY at_ms, response_id",
        )?;
        let rows = stmt.query_map([since_ms], |r| {
            let count = |i: usize| -> rusqlite::Result<Option<u64>> {
                Ok(r.get::<_, Option<i64>>(i)?.map(|n| n as u64))
            };
            Ok(ResponseRow {
                agent: r.get(0)?,
                response_id: r.get(1)?,
                at_ms: r.get(2)?,
                utc_offset_s: r.get(3)?,
                model: r.get(4)?,
                project_id: r.get(5)?,
                session_id: r.get(6)?,
                subagent_id: r.get(7)?,
                machine_id: r.get(8)?,
                client_version: r.get(9)?,
                tokens: Tokens {
                    input: count(10)?,
                    output: count(11)?,
                    cache_read: count(12)?,
                    cache_write: count(13)?,
                    reasoning: count(14)?,
                },
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The requests from `since_ms` on, oldest first.
    pub fn api_requests_since(
        &self,
        since_ms: i64,
    ) -> Result<Vec<ApiRequestRow>, UsageError> {
        if !has_table(&self.conn, "api_request")? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT agent, request_id, at_ms, utc_offset_s, session_id, \
             project_id, machine_id, model, query_source, input, output, \
             cache_read, cache_write, cost_usd_micros FROM api_request \
             WHERE at_ms >= ?1 ORDER BY at_ms, request_id",
        )?;
        let rows = stmt.query_map([since_ms], |r| {
            let count = |i: usize| -> rusqlite::Result<Option<u64>> {
                Ok(r.get::<_, Option<i64>>(i)?.map(|n| n as u64))
            };
            Ok(ApiRequestRow {
                agent: r.get(0)?,
                request_id: r.get(1)?,
                at_ms: r.get(2)?,
                utc_offset_s: r.get(3)?,
                session_id: r.get(4)?,
                project_id: r.get(5)?,
                machine_id: r.get(6)?,
                model: r.get(7)?,
                query_source: r.get(8)?,
                tokens: Tokens {
                    input: count(9)?,
                    output: count(10)?,
                    cache_read: count(11)?,
                    cache_write: count(12)?,
                    reasoning: None,
                },
                cost_usd_micros: count(13)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The request of each response from `since_ms` on.
    pub fn response_requests_since(
        &self,
        since_ms: i64,
    ) -> Result<Vec<ResponseRequest>, UsageError> {
        if !has_table(&self.conn, "response_request")? {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT l.agent, l.response_id, l.request_id \
             FROM response_request l JOIN response r \
             ON r.agent = l.agent AND r.response_id = l.response_id \
             WHERE r.at_ms >= ?1 ORDER BY r.at_ms, l.response_id",
        )?;
        let rows = stmt.query_map([since_ms], |r| {
            Ok(ResponseRequest {
                agent: r.get(0)?,
                response_id: r.get(1)?,
                request_id: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The calls of clawg's tools from `since_ms` on, oldest first.
    pub fn calls_since(
        &self,
        since_ms: i64,
    ) -> Result<Vec<CallRow>, UsageError> {
        let mut stmt = self.conn.prepare(
            "SELECT agent, call_id, tool, at_ms, utc_offset_s, project_id, \
             session_id, machine_id, request_chars, response_chars \
             FROM clawg_call WHERE at_ms >= ?1 ORDER BY at_ms, call_id",
        )?;
        let rows = stmt.query_map([since_ms], |r| {
            Ok(CallRow {
                agent: r.get(0)?,
                call_id: r.get(1)?,
                tool: r.get(2)?,
                at_ms: r.get(3)?,
                utc_offset_s: r.get(4)?,
                project_id: r.get(5)?,
                session_id: r.get(6)?,
                machine_id: r.get(7)?,
                request_chars: r.get::<_, i64>(8)? as u64,
                response_chars: r
                    .get::<_, Option<i64>>(9)?
                    .map(|n| n as u64),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The unread lines by client version: all of them, or with
    /// `last_pass` only those the last pass met.
    pub fn unread(
        &self,
        last_pass: bool,
    ) -> Result<Vec<UnreadCount>, UsageError> {
        let last = match last_pass {
            true => meta(&self.conn, LAST_PASS_KEY)?
                .and_then(|ms| ms.parse::<i64>().ok()),
            false => None,
        };
        if last_pass && last.is_none() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT agent, client_version, COUNT(*) FROM unread_line \
             WHERE ?1 IS NULL OR seen_at_ms = ?1 \
             GROUP BY agent, client_version ORDER BY agent, client_version",
        )?;
        let rows = stmt.query_map([last], |r| {
            Ok(UnreadCount {
                agent: r.get(0)?,
                client_version: r.get(1)?,
                lines: r.get::<_, i64>(2)? as u64,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Writes a copy of the record at `path`, which must not exist yet.
    pub fn copy_to(&self, path: &Path) -> Result<(), UsageError> {
        if path.exists() {
            return Err(UsageError::Exists(path.to_path_buf()));
        }
        let target = path
            .to_str()
            .ok_or_else(|| UsageError::NonUtf8Path(path.to_path_buf()))?;
        // Empty and owner-only before SQLite fills it.
        create_private(path)?;
        if let Err(e) = self.conn.execute("VACUUM INTO ?1", [target]) {
            let _ = std::fs::remove_file(path);
            return Err(e.into());
        }
        Ok(())
    }

    /// Adds what the copy of a record at `path` has and this one lacks: its
    /// responses, its calls and its unread lines, each with the machine it
    /// was recorded on. What was already here is left as it is.
    pub fn import_from(&mut self, path: &Path) -> Result<Imported, UsageError> {
        let source = path
            .to_str()
            .ok_or_else(|| UsageError::NonUtf8Path(path.to_path_buf()))?;
        if !path.is_file() {
            return Err(UsageError::NotUsage(path.to_path_buf()));
        }
        self.conn.execute("ATTACH DATABASE ?1 AS other", [source])?;
        let imported = self.import_attached(path);
        self.conn.execute("DETACH DATABASE other", [])?;
        imported
    }

    fn import_attached(&mut self, path: &Path) -> Result<Imported, UsageError> {
        let not_usage = || UsageError::NotUsage(path.to_path_buf());
        let version: i64 = self
            .conn
            .query_row("PRAGMA other.user_version", [], |r| r.get(0))
            .map_err(|_| not_usage())?;
        if version > SCHEMA_VERSION {
            return Err(UsageError::Newer(version));
        }
        let tables: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM other.sqlite_master \
             WHERE type = 'table' AND name IN (?1, ?2, ?3)",
            RECORD_TABLES,
            |r| r.get(0),
        )?;
        if tables != RECORD_TABLES.len() as i64 {
            return Err(not_usage());
        }
        let tx = self.conn.transaction()?;
        let responses = tx.execute(
            "INSERT OR IGNORE INTO main.response SELECT * FROM other.response",
            [],
        )?;
        let calls = tx.execute(
            "INSERT OR IGNORE INTO main.clawg_call \
             SELECT * FROM other.clawg_call",
            [],
        )?;
        let unread = tx.execute(
            "INSERT OR IGNORE INTO main.unread_line \
             SELECT * FROM other.unread_line",
            [],
        )?;
        let mut api_requests = 0;
        for table in LATER_TABLES {
            let present: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM other.sqlite_master \
                 WHERE type = 'table' AND name = ?1)",
                [table],
                |r| r.get(0),
            )?;
            if !present {
                continue;
            }
            let added = tx.execute(
                &format!(
                    "INSERT OR IGNORE INTO main.{table} \
                     SELECT * FROM other.{table}"
                ),
                [],
            )?;
            if table == "api_request" {
                api_requests = added as u64;
            }
        }
        tx.commit()?;
        Ok(Imported {
            responses: responses as u64,
            calls: calls as u64,
            unread: unread as u64,
            api_requests,
        })
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY, value TEXT NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS response (
    agent TEXT NOT NULL, response_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL, utc_offset_s INTEGER NOT NULL,
    model TEXT NOT NULL, project_id TEXT, session_id TEXT NOT NULL,
    subagent_id TEXT, machine_id TEXT NOT NULL, client_version TEXT,
    input INTEGER, output INTEGER, cache_read INTEGER,
    cache_write INTEGER, reasoning INTEGER,
    PRIMARY KEY (agent, response_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS clawg_call (
    agent TEXT NOT NULL, call_id TEXT NOT NULL, tool TEXT NOT NULL,
    at_ms INTEGER NOT NULL, utc_offset_s INTEGER NOT NULL,
    project_id TEXT, session_id TEXT NOT NULL, machine_id TEXT NOT NULL,
    request_chars INTEGER NOT NULL, response_chars INTEGER,
    PRIMARY KEY (agent, call_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS unread_line (
    agent TEXT NOT NULL, line_id TEXT NOT NULL,
    client_version TEXT NOT NULL, seen_at_ms INTEGER NOT NULL,
    PRIMARY KEY (agent, line_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS source (
    agent TEXT NOT NULL, session_id TEXT NOT NULL,
    subagent_id TEXT NOT NULL, read_to INTEGER NOT NULL,
    PRIMARY KEY (agent, session_id, subagent_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS project_change (
    kind TEXT NOT NULL, change_id INTEGER NOT NULL,
    project_id TEXT NOT NULL, row_table TEXT NOT NULL,
    agent TEXT NOT NULL, row_id TEXT NOT NULL,
    PRIMARY KEY (kind, change_id, row_table, agent, row_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS api_request (
    agent TEXT NOT NULL, request_id TEXT NOT NULL,
    at_ms INTEGER NOT NULL, utc_offset_s INTEGER NOT NULL,
    session_id TEXT NOT NULL, project_id TEXT, machine_id TEXT NOT NULL,
    model TEXT NOT NULL, query_source TEXT,
    input INTEGER, output INTEGER, cache_read INTEGER, cache_write INTEGER,
    cost_usd_micros INTEGER,
    PRIMARY KEY (agent, request_id)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS response_request (
    agent TEXT NOT NULL, response_id TEXT NOT NULL, request_id TEXT NOT NULL,
    PRIMARY KEY (agent, response_id)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS response_by_time ON response (at_ms);
CREATE INDEX IF NOT EXISTS response_by_project ON response (project_id);
CREATE INDEX IF NOT EXISTS call_by_id ON clawg_call (call_id);
CREATE INDEX IF NOT EXISTS call_by_project ON clawg_call (project_id);
CREATE INDEX IF NOT EXISTS request_by_time ON api_request (at_ms);
CREATE INDEX IF NOT EXISTS request_by_project ON api_request (project_id);
CREATE INDEX IF NOT EXISTS response_by_request
    ON response_request (agent, request_id);
";

/// Notes under change `change_id` of `kind` every row `project_id` has now.
/// What was noted under the same number before goes first: a memory store
/// restored from a copy numbers its changes again.
fn note_rows(
    tx: &rusqlite::Transaction<'_>,
    kind: &str,
    change_id: i64,
    project_id: &str,
) -> rusqlite::Result<()> {
    forget_change(tx, kind, change_id)?;
    for (table, id) in ROW_TABLES {
        tx.execute(
            &format!(
                "INSERT INTO project_change \
                 (kind, change_id, project_id, row_table, agent, row_id) \
                 SELECT ?1, ?2, project_id, '{table}', agent, {id} \
                 FROM {table} WHERE project_id = ?3"
            ),
            params![noted_kind(kind, table), change_id, project_id],
        )?;
    }
    Ok(())
}

/// Forgets every row noted under change `change_id` of `kind`.
fn forget_change(
    tx: &rusqlite::Transaction<'_>,
    kind: &str,
    change_id: i64,
) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM project_change WHERE kind IN (?1, ?2) AND change_id = ?3",
        params![kind, noted_kind(kind, REQUEST_TABLE), change_id],
    )?;
    Ok(())
}

fn check_version(conn: &Connection) -> Result<(), UsageError> {
    let version: i64 =
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(UsageError::Newer(version));
    }
    Ok(())
}

/// Whether the file has table `name`: one opened to read keeps the tables
/// of the clawg that wrote it.
fn has_table(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master \
         WHERE type = 'table' AND name = ?1)",
        [name],
        |r| r.get(0),
    )
}

/// A value of `meta`; `None` in a file that has no such table yet.
fn meta(conn: &Connection, key: &str) -> Result<Option<String>, UsageError> {
    if !has_table(conn, "meta")? {
        return Ok(None);
    }
    let value = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(value)
}

fn set_meta(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        [key, value],
    )?;
    Ok(())
}

fn count(n: Option<u64>) -> Option<i64> {
    n.map(|n| n as i64)
}

fn insert_response(
    tx: &rusqlite::Transaction<'_>,
    row: &ResponseRow,
) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR IGNORE INTO response (agent, response_id, at_ms, \
         utc_offset_s, model, project_id, session_id, subagent_id, \
         machine_id, client_version, input, output, cache_read, \
         cache_write, reasoning) VALUES \
         (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
            row.agent,
            row.response_id,
            row.at_ms,
            row.utc_offset_s,
            row.model,
            row.project_id,
            row.session_id,
            row.subagent_id,
            row.machine_id,
            row.client_version,
            count(row.tokens.input),
            count(row.tokens.output),
            count(row.tokens.cache_read),
            count(row.tokens.cache_write),
            count(row.tokens.reasoning)
        ],
    )
}

fn insert_call(
    tx: &rusqlite::Transaction<'_>,
    row: &CallRow,
) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR IGNORE INTO clawg_call (agent, call_id, tool, at_ms, \
         utc_offset_s, project_id, session_id, machine_id, request_chars, \
         response_chars) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            row.agent,
            row.call_id,
            row.tool,
            row.at_ms,
            row.utc_offset_s,
            row.project_id,
            row.session_id,
            row.machine_id,
            row.request_chars as i64,
            count(row.response_chars)
        ],
    )
}

fn insert_api_request(
    tx: &rusqlite::Transaction<'_>,
    row: &ApiRequestRow,
) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR IGNORE INTO api_request (agent, request_id, at_ms, \
         utc_offset_s, session_id, project_id, machine_id, model, \
         query_source, input, output, cache_read, cache_write, \
         cost_usd_micros) VALUES \
         (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            row.agent,
            row.request_id,
            row.at_ms,
            row.utc_offset_s,
            row.session_id,
            row.project_id,
            row.machine_id,
            row.model,
            row.query_source,
            count(row.tokens.input),
            count(row.tokens.output),
            count(row.tokens.cache_read),
            count(row.tokens.cache_write),
            count(row.cost_usd_micros)
        ],
    )
}

fn insert_unread(
    tx: &rusqlite::Transaction<'_>,
    row: &UnreadRow,
) -> rusqlite::Result<usize> {
    tx.execute(
        "INSERT OR IGNORE INTO unread_line \
         (agent, line_id, client_version, seen_at_ms) \
         VALUES (?1, ?2, ?3, ?4)",
        params![row.agent, row.line_id, row.client_version, row.seen_at_ms],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::CLAUDE_CODE;

    const NOW: i64 = 1_796_292_000_000;
    const YEAR_MS: i64 = 365 * 86_400_000;

    fn response(id: &str, project: Option<&str>) -> ResponseRow {
        ResponseRow {
            agent: CLAUDE_CODE.into(),
            response_id: id.into(),
            at_ms: NOW,
            utc_offset_s: -10_800,
            model: "claude-opus-4-5".into(),
            project_id: project.map(str::to_string),
            session_id: "sess-1".into(),
            subagent_id: None,
            machine_id: "m1".into(),
            client_version: Some("2.1.330".into()),
            tokens: Tokens {
                input: Some(4),
                output: Some(120),
                cache_read: Some(9000),
                cache_write: Some(300),
                reasoning: None,
            },
        }
    }

    fn call(id: &str, project: Option<&str>) -> CallRow {
        CallRow {
            agent: CLAUDE_CODE.into(),
            call_id: id.into(),
            tool: "search_memory".into(),
            at_ms: NOW,
            utc_offset_s: 0,
            project_id: project.map(str::to_string),
            session_id: "sess-1".into(),
            machine_id: "m1".into(),
            request_chars: 40,
            response_chars: None,
        }
    }

    fn opened(dir: &crate::test_dir::TestDir) -> UsageDb {
        UsageDb::open(&dir.path().join(USAGE_FILE), NOW).unwrap()
    }

    fn responses(rows: Vec<ResponseRow>) -> Batch {
        Batch { responses: rows, ..Batch::default() }
    }

    #[test]
    fn a_response_keeps_its_facts() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let mut row = response("msg_1", Some("app-1a2b"));
        row.subagent_id = Some("agent-a1".into());
        row.tokens.reasoning = Some(7);

        db.write(&responses(vec![row.clone()])).unwrap();

        assert_eq!(db.responses_since(0).unwrap(), [row]);
    }

    #[test]
    fn a_response_in_two_files_is_stored_once() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let first = response("msg_1", None);
        let mut again = first.clone();
        again.subagent_id = Some("agent-a1".into());

        db.write(&responses(vec![first.clone()])).unwrap();
        db.write(&responses(vec![again])).unwrap();

        assert_eq!(db.responses_since(0).unwrap(), [first]);
    }

    #[test]
    fn nothing_is_dropped_by_age() {
        let dir = crate::test_dir::test_dir();
        let path = dir.path().join(USAGE_FILE);
        let mut old = response("msg_old", None);
        old.at_ms = NOW - 20 * YEAR_MS;
        UsageDb::open(&path, NOW).unwrap().write(&responses(vec![old]))
            .unwrap();

        let later = UsageDb::open(&path, NOW + 20 * YEAR_MS).unwrap();

        assert_eq!(later.responses_since(i64::MIN).unwrap().len(), 1);
    }

    #[test]
    fn a_merge_moves_the_rows() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let batch = Batch {
            responses: vec![response("msg_1", Some("old"))],
            calls: vec![call("toolu_1", Some("old"))],
            ..Batch::default()
        };
        db.write(&batch).unwrap();

        db.merge_project("old", "new", 1).unwrap();

        let rows = db.responses_since(0).unwrap();
        assert_eq!(rows[0].project_id.as_deref(), Some("new"));
        let calls = db.calls_since(0).unwrap();
        assert_eq!(calls[0].project_id.as_deref(), Some("new"));
    }

    /// What the record noted for change `change` of `kind`: the project,
    /// the table and the id of each row.
    fn journal(
        db: &UsageDb,
        kind: &str,
        change: i64,
    ) -> Vec<(String, String, String)> {
        let mut stmt = db
            .conn
            .prepare(
                "SELECT project_id, row_table, row_id FROM project_change \
                 WHERE kind = ?1 AND change_id = ?2 \
                 ORDER BY row_table, row_id",
            )
            .unwrap();
        let rows = stmt
            .query_map(params![kind, change], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn noted(project: &str, table: &str, id: &str) -> (String, String, String) {
        (project.into(), table.into(), id.into())
    }

    #[test]
    fn a_merge_notes_the_rows_it_moves() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let batch = Batch {
            responses: vec![
                response("msg_1", Some("old")),
                response("msg_2", Some("new")),
            ],
            calls: vec![call("toolu_1", Some("old"))],
            ..Batch::default()
        };
        db.write(&batch).unwrap();

        db.merge_project("old", "new", 7).unwrap();

        let expected = [
            noted("old", "clawg_call", "toolu_1"),
            noted("old", "response", "msg_1"),
        ];
        assert_eq!(journal(&db, "merge", 7), expected);
    }

    #[test]
    fn a_delete_notes_the_rows_it_leaves_without_a_project() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let batch = Batch {
            responses: vec![
                response("msg_1", Some("doomed")),
                response("msg_2", Some("kept")),
            ],
            calls: vec![call("toolu_1", Some("doomed"))],
            ..Batch::default()
        };
        db.write(&batch).unwrap();

        db.delete_project("doomed", 3).unwrap();

        let expected = [
            noted("doomed", "clawg_call", "toolu_1"),
            noted("doomed", "response", "msg_1"),
        ];
        assert_eq!(journal(&db, "delete", 3), expected);
        assert!(journal(&db, "merge", 3).is_empty());
    }

    #[test]
    fn a_change_number_used_again_starts_its_journal_over() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let batch = responses(vec![
            response("msg_1", Some("a")),
            response("msg_2", Some("x")),
        ]);
        db.write(&batch).unwrap();
        db.merge_project("a", "b", 1).unwrap();

        // A store restored from a copy numbers its next merge 1 again.
        db.merge_project("x", "y", 1).unwrap();

        assert_eq!(journal(&db, "merge", 1), [noted("x", "response", "msg_2")]);
        db.undo_merge(1, "x", "y").unwrap();
        assert_eq!(owners(&db), [owned("msg_1", "b"), owned("msg_2", "x")]);
    }

    /// Each response and call, by id, with its project.
    fn owners(db: &UsageDb) -> Vec<(String, Option<String>)> {
        let responses = db.responses_since(0).unwrap().into_iter();
        let calls = db.calls_since(0).unwrap().into_iter();
        let mut owned: Vec<_> = responses
            .map(|r| (r.response_id, r.project_id))
            .chain(calls.map(|c| (c.call_id, c.project_id)))
            .collect();
        owned.sort();
        owned
    }

    fn owned(id: &str, project: &str) -> (String, Option<String>) {
        (id.into(), Some(project.into()))
    }

    #[test]
    fn undoing_a_delete_gives_its_rows_back() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let batch = Batch {
            responses: vec![
                response("msg_1", Some("doomed")),
                response("msg_2", Some("kept")),
            ],
            calls: vec![call("toolu_1", Some("doomed"))],
            ..Batch::default()
        };
        db.write(&batch).unwrap();
        db.delete_project("doomed", 4).unwrap();

        db.undo_delete(4, "doomed").unwrap();

        let expected = [
            owned("msg_1", "doomed"),
            owned("msg_2", "kept"),
            owned("toolu_1", "doomed"),
        ];
        assert_eq!(owners(&db), expected);
        assert!(journal(&db, "delete", 4).is_empty());
    }

    #[test]
    fn undoing_a_merge_gives_the_source_its_rows() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let batch = Batch {
            responses: vec![response("msg_a", Some("a"))],
            calls: vec![call("toolu_a", Some("a"))],
            ..Batch::default()
        };
        db.write(&batch).unwrap();
        db.merge_project("a", "b", 2).unwrap();

        db.undo_merge(2, "a", "b").unwrap();

        assert_eq!(owners(&db), [owned("msg_a", "a"), owned("toolu_a", "a")]);
        assert!(journal(&db, "merge", 2).is_empty());
    }

    #[test]
    fn an_undone_merge_leaves_the_target_what_came_later() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let before = responses(vec![
            response("msg_a", Some("a")),
            response("msg_b", Some("b")),
        ]);
        db.write(&before).unwrap();
        db.merge_project("a", "b", 1).unwrap();
        db.write(&responses(vec![response("msg_late", Some("b"))])).unwrap();

        db.undo_merge(1, "a", "b").unwrap();

        let expected = [
            owned("msg_a", "a"),
            owned("msg_b", "b"),
            owned("msg_late", "b"),
        ];
        assert_eq!(owners(&db), expected);
    }

    #[test]
    fn an_undo_leaves_a_row_that_moved_since() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        db.write(&responses(vec![response("msg_a", Some("a"))])).unwrap();
        db.merge_project("a", "b", 1).unwrap();
        db.merge_project("b", "c", 2).unwrap();

        db.undo_merge(1, "a", "b").unwrap();

        assert_eq!(owners(&db), [owned("msg_a", "c")]);
    }

    #[test]
    fn a_delete_after_a_merge_is_undone_in_order() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let batch = responses(vec![
            response("msg_a", Some("a")),
            response("msg_b", Some("b")),
        ]);
        db.write(&batch).unwrap();
        db.merge_project("a", "b", 1).unwrap();
        db.delete_project("b", 2).unwrap();

        db.undo_delete(2, "b").unwrap();
        db.undo_merge(1, "a", "b").unwrap();

        assert_eq!(owners(&db), [owned("msg_a", "a"), owned("msg_b", "b")]);
    }

    /// Schema 1 as a clawg from before the journal of project changes wrote
    /// it.
    const SCHEMA_BEFORE_JOURNAL: &str = "
    CREATE TABLE meta (
        key TEXT PRIMARY KEY, value TEXT NOT NULL
    ) WITHOUT ROWID;
    CREATE TABLE response (
        agent TEXT NOT NULL, response_id TEXT NOT NULL,
        at_ms INTEGER NOT NULL, utc_offset_s INTEGER NOT NULL,
        model TEXT NOT NULL, project_id TEXT, session_id TEXT NOT NULL,
        subagent_id TEXT, machine_id TEXT NOT NULL, client_version TEXT,
        input INTEGER, output INTEGER, cache_read INTEGER,
        cache_write INTEGER, reasoning INTEGER,
        PRIMARY KEY (agent, response_id)
    ) WITHOUT ROWID;
    CREATE TABLE clawg_call (
        agent TEXT NOT NULL, call_id TEXT NOT NULL, tool TEXT NOT NULL,
        at_ms INTEGER NOT NULL, utc_offset_s INTEGER NOT NULL,
        project_id TEXT, session_id TEXT NOT NULL, machine_id TEXT NOT NULL,
        request_chars INTEGER NOT NULL, response_chars INTEGER,
        PRIMARY KEY (agent, call_id)
    ) WITHOUT ROWID;
    CREATE TABLE unread_line (
        agent TEXT NOT NULL, line_id TEXT NOT NULL,
        client_version TEXT NOT NULL, seen_at_ms INTEGER NOT NULL,
        PRIMARY KEY (agent, line_id)
    ) WITHOUT ROWID;
    CREATE TABLE source (
        agent TEXT NOT NULL, session_id TEXT NOT NULL,
        subagent_id TEXT NOT NULL, read_to INTEGER NOT NULL,
        PRIMARY KEY (agent, session_id, subagent_id)
    ) WITHOUT ROWID;
    CREATE INDEX response_by_time ON response (at_ms);
    CREATE INDEX response_by_project ON response (project_id);
    CREATE INDEX call_by_id ON clawg_call (call_id);
    CREATE INDEX call_by_project ON clawg_call (project_id);
    ";

    #[test]
    fn a_record_without_the_journal_opens_and_keeps_its_rows() {
        let dir = crate::test_dir::test_dir();
        let path = dir.path().join(USAGE_FILE);
        let batch = Batch {
            responses: vec![response("msg_1", Some("app"))],
            calls: vec![call("toolu_1", Some("app"))],
            ..Batch::default()
        };
        {
            let mut old = Connection::open(&path).unwrap();
            old.execute_batch(SCHEMA_BEFORE_JOURNAL).unwrap();
            old.pragma_update(None, "user_version", 1).unwrap();
            let tx = old.transaction().unwrap();
            insert_response(&tx, &batch.responses[0]).unwrap();
            insert_call(&tx, &batch.calls[0]).unwrap();
            tx.commit().unwrap();
        }

        let mut db = UsageDb::open(&path, NOW).unwrap();

        let version: i64 = db
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, 1);
        assert_eq!(db.responses_since(0).unwrap(), batch.responses);
        assert_eq!(db.calls_since(0).unwrap(), batch.calls);
        db.delete_project("app", 1).unwrap();
        assert_eq!(journal(&db, "delete", 1).len(), 2);
        db.undo_delete(1, "app").unwrap();
        assert_eq!(owners(&db), [owned("msg_1", "app"), owned("toolu_1", "app")]);
    }

    fn request(id: &str, project: Option<&str>) -> ApiRequestRow {
        ApiRequestRow {
            agent: CLAUDE_CODE.into(),
            request_id: id.into(),
            at_ms: NOW,
            utc_offset_s: -10_800,
            session_id: "sess-1".into(),
            project_id: project.map(str::to_string),
            machine_id: "m1".into(),
            model: "claude-haiku-5-5".into(),
            query_source: Some("auxiliary".into()),
            tokens: Tokens {
                input: Some(2),
                output: Some(4),
                cache_read: Some(28_971),
                cache_write: Some(0),
                reasoning: None,
            },
            cost_usd_micros: Some(292),
        }
    }

    #[test]
    fn an_api_request_is_stored_once() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let first = request("req_1", Some("app"));
        let mut again = first.clone();
        again.cost_usd_micros = Some(9_999);

        assert_eq!(db.write_api_requests(std::slice::from_ref(&first)).unwrap(), 1);
        assert_eq!(db.write_api_requests(&[again]).unwrap(), 0);

        assert_eq!(db.api_requests_since(0).unwrap(), [first]);
    }

    #[test]
    fn a_response_keeps_the_request_it_answered() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let link = ResponseRequest {
            agent: CLAUDE_CODE.into(),
            response_id: "msg_1".into(),
            request_id: "req_1".into(),
        };
        let batch = Batch {
            responses: vec![response("msg_1", None)],
            requests: vec![link.clone()],
            ..Batch::default()
        };

        db.write(&batch).unwrap();
        db.write(&batch).unwrap();

        assert_eq!(db.response_requests_since(0).unwrap(), [link]);
    }

    #[test]
    fn merge_and_undo_move_the_api_requests() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        db.write(&responses(vec![response("msg_a", Some("a"))])).unwrap();
        let requests = [request("req_a", Some("a")), request("req_x", Some("x"))];
        db.write_api_requests(&requests).unwrap();
        let projects = |db: &UsageDb| -> Vec<Option<String>> {
            db.api_requests_since(0)
                .unwrap()
                .into_iter()
                .map(|r| r.project_id)
                .collect()
        };

        db.merge_project("a", "b", 1).unwrap();
        assert_eq!(projects(&db), [Some("b".into()), Some("x".into())]);
        db.undo_merge(1, "a", "b").unwrap();
        assert_eq!(projects(&db), [Some("a".into()), Some("x".into())]);
        db.delete_project("x", 2).unwrap();
        assert_eq!(projects(&db), [Some("a".into()), None]);
        db.undo_delete(2, "x").unwrap();
        assert_eq!(projects(&db), [Some("a".into()), Some("x".into())]);
        assert_eq!(owners(&db), [owned("msg_a", "a")]);
    }

    fn request_projects(db: &UsageDb) -> Vec<Option<String>> {
        let requests = db.api_requests_since(0).unwrap();
        requests.into_iter().map(|r| r.project_id).collect()
    }

    /// What a clawg from before the api requests does to undo change 1 of
    /// `kind`: the rows of its two tables go back to `a`, and all it finds
    /// noted under the change is forgotten.
    fn undone_by_an_older_clawg(db: &UsageDb, kind: &str) {
        let tables = [("response", "response_id"), ("clawg_call", "call_id")];
        for (table, id) in tables {
            let back = format!(
                "UPDATE {table} SET project_id = 'a' WHERE (agent, {id}) IN \
                 (SELECT agent, row_id FROM project_change WHERE kind = ?1 \
                 AND change_id = 1 AND row_table = '{table}')"
            );
            db.conn.execute(&back, [kind]).unwrap();
        }
        let forget =
            "DELETE FROM project_change WHERE kind = ?1 AND change_id = 1";
        db.conn.execute(forget, [kind]).unwrap();
    }

    #[test]
    fn an_undo_by_an_older_clawg_is_settled_for_the_api_requests() {
        let (source, target) = ("a".to_string(), "b".to_string());
        let merge = Undone::Merge { id: 1, source, target };
        let delete = Undone::Delete { id: 1, project: "a".into() };
        for (kind, undone) in [(MERGE, merge), (DELETE, delete)] {
            let dir = crate::test_dir::test_dir();
            let mut db = opened(&dir);
            db.write(&responses(vec![response("msg_a", Some("a"))])).unwrap();
            db.write_api_requests(&[request("req_a", Some("a"))]).unwrap();
            match kind {
                MERGE => db.merge_project("a", "b", 1).unwrap(),
                _ => db.delete_project("a", 1).unwrap(),
            }

            undone_by_an_older_clawg(&db, kind);
            assert_eq!(owners(&db), [owned("msg_a", "a")], "{kind}");
            assert_ne!(request_projects(&db), [Some("a".into())], "{kind}");
            db.settle_undone(std::slice::from_ref(&undone)).unwrap();

            assert_eq!(request_projects(&db), [Some("a".into())], "{kind}");
            let count = "SELECT COUNT(*) FROM project_change";
            let noted: i64 =
                db.conn.query_row(count, [], |r| r.get(0)).unwrap();
            assert_eq!(noted, 0, "{kind}: nothing is left to settle");
        }
    }

    #[test]
    fn settling_leaves_a_request_that_moved_on() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        db.write_api_requests(&[request("req_a", Some("a"))]).unwrap();
        db.merge_project("a", "b", 1).unwrap();
        db.merge_project("b", "c", 2).unwrap();

        let (source, target) = ("a".to_string(), "b".to_string());
        db.settle_undone(&[Undone::Merge { id: 1, source, target }]).unwrap();

        assert_eq!(request_projects(&db), [Some("c".into())]);
    }

    /// Schema 1 as a clawg from before the api requests wrote it.
    fn schema_before_api_requests() -> String {
        let journal = "
        CREATE TABLE project_change (
            kind TEXT NOT NULL, change_id INTEGER NOT NULL,
            project_id TEXT NOT NULL, row_table TEXT NOT NULL,
            agent TEXT NOT NULL, row_id TEXT NOT NULL,
            PRIMARY KEY (kind, change_id, row_table, agent, row_id)
        ) WITHOUT ROWID;";
        format!("{SCHEMA_BEFORE_JOURNAL}{journal}")
    }

    #[test]
    fn a_previous_record_opens_and_keeps_its_rows() {
        let dir = crate::test_dir::test_dir();
        let path = dir.path().join(USAGE_FILE);
        let batch = Batch {
            responses: vec![response("msg_1", Some("app"))],
            calls: vec![call("toolu_1", Some("app"))],
            ..Batch::default()
        };
        {
            let mut old = Connection::open(&path).unwrap();
            old.execute_batch(&schema_before_api_requests()).unwrap();
            old.pragma_update(None, "user_version", 1).unwrap();
            let tx = old.transaction().unwrap();
            insert_response(&tx, &batch.responses[0]).unwrap();
            insert_call(&tx, &batch.calls[0]).unwrap();
            tx.execute(
                "INSERT INTO project_change VALUES \
                 ('delete', 5, 'gone', 'response', 'claude-code', 'msg_0')",
                [],
            )
            .unwrap();
            tx.commit().unwrap();
        }

        let mut db = UsageDb::open(&path, NOW).unwrap();

        assert_eq!(db.responses_since(0).unwrap(), batch.responses);
        assert_eq!(db.calls_since(0).unwrap(), batch.calls);
        assert_eq!(journal(&db, "delete", 5), [noted("gone", "response", "msg_0")]);
        db.write_api_requests(&[request("req_1", Some("app"))]).unwrap();
        let copy = dir.path().join("copy.db");
        db.copy_to(&copy).unwrap();
        let other = crate::test_dir::test_dir();
        let mut target = opened(&other);
        target.import_from(&copy).unwrap();
        assert_eq!(target.api_requests_since(0).unwrap().len(), 1);
    }

    #[test]
    fn a_previous_record_reads_without_api_requests() {
        let dir = crate::test_dir::test_dir();
        let path = dir.path().join(USAGE_FILE);
        {
            let mut old = Connection::open(&path).unwrap();
            old.execute_batch(&schema_before_api_requests()).unwrap();
            old.pragma_update(None, "user_version", 1).unwrap();
            let tx = old.transaction().unwrap();
            insert_response(&tx, &response("msg_1", None)).unwrap();
            tx.commit().unwrap();
        }

        let db = UsageDb::open_read_only(&path).unwrap();

        assert!(db.api_requests_since(0).unwrap().is_empty());
        assert!(db.response_requests_since(0).unwrap().is_empty());
        assert_eq!(db.responses_since(0).unwrap().len(), 1);
    }

    #[test]
    fn a_copy_without_the_api_requests_imports() {
        let dir = crate::test_dir::test_dir();
        let copy = dir.path().join("copy.db");
        {
            let mut old = Connection::open(&copy).unwrap();
            old.execute_batch(&schema_before_api_requests()).unwrap();
            old.pragma_update(None, "user_version", 1).unwrap();
            let tx = old.transaction().unwrap();
            insert_response(&tx, &response("msg_1", None)).unwrap();
            tx.commit().unwrap();
        }
        let other = crate::test_dir::test_dir();
        let mut target = opened(&other);

        let added = target.import_from(&copy).unwrap();

        assert_eq!(added.responses, 1);
        assert!(target.api_requests_since(0).unwrap().is_empty());
    }

    #[test]
    fn an_import_carries_the_api_requests_and_their_responses() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let link = ResponseRequest {
            agent: CLAUDE_CODE.into(),
            response_id: "msg_1".into(),
            request_id: "req_1".into(),
        };
        let batch = Batch {
            responses: vec![response("msg_1", None)],
            requests: vec![link.clone()],
            ..Batch::default()
        };
        db.write(&batch).unwrap();
        db.write_api_requests(&[request("req_1", None)]).unwrap();
        let copy = dir.path().join("copy.db");
        db.copy_to(&copy).unwrap();
        let other = crate::test_dir::test_dir();
        let mut target = opened(&other);

        let added = target.import_from(&copy).unwrap();

        assert_eq!(added.api_requests, 1);
        assert_eq!(target.api_requests_since(0).unwrap(), [request("req_1", None)]);
        assert_eq!(target.response_requests_since(0).unwrap(), [link]);
    }

    #[test]
    fn an_import_carries_no_journal() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        db.write(&responses(vec![response("msg_1", Some("gone"))])).unwrap();
        db.delete_project("gone", 1).unwrap();
        let copy = dir.path().join("copy.db");
        db.copy_to(&copy).unwrap();
        let other = crate::test_dir::test_dir();
        let mut target = opened(&other);

        target.import_from(&copy).unwrap();

        assert_eq!(target.responses_since(0).unwrap().len(), 1);
        assert!(journal(&target, "delete", 1).is_empty());
    }

    #[test]
    fn a_delete_keeps_the_rows_without_their_project() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let batch = Batch {
            responses: vec![
                response("msg_1", Some("doomed")),
                response("msg_2", Some("kept")),
            ],
            calls: vec![call("toolu_1", Some("doomed"))],
            ..Batch::default()
        };
        db.write(&batch).unwrap();

        db.delete_project("doomed", 1).unwrap();

        let projects: Vec<Option<String>> = db
            .responses_since(0)
            .unwrap()
            .into_iter()
            .map(|r| r.project_id)
            .collect();
        assert_eq!(projects, [None, Some("kept".into())]);
        assert_eq!(db.calls_since(0).unwrap()[0].project_id, None);
    }

    #[test]
    fn a_newer_file_is_refused_untouched() {
        let dir = crate::test_dir::test_dir();
        let path = dir.path().join(USAGE_FILE);
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        let before = std::fs::read(&path).unwrap();

        let opened = UsageDb::open(&path, NOW).map(drop);
        assert!(matches!(opened, Err(UsageError::Newer(_))));
        let read = UsageDb::open_read_only(&path).map(drop);
        assert!(matches!(read, Err(UsageError::Newer(_))));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let dir = crate::test_dir::test_dir();
        let path = dir.path().join(USAGE_FILE);
        let garbage = vec![0x42u8; 8192];
        std::fs::write(&path, &garbage).unwrap();

        let mut db = UsageDb::open(&path, NOW).unwrap();
        db.write(&responses(vec![response("msg_1", None)])).unwrap();

        let aside = dir.path().join(format!("{USAGE_FILE}.corrupt-{NOW}"));
        assert_eq!(std::fs::read(&aside).unwrap(), garbage);
        assert_eq!(db.responses_since(0).unwrap().len(), 1);
    }

    #[test]
    fn a_machine_id_names_nobody() {
        let dir = crate::test_dir::test_dir();
        let path = dir.path().join(USAGE_FILE);
        let id = UsageDb::open(&path, NOW).unwrap().machine_id().to_string();
        let other = crate::test_dir::test_dir();
        let second = opened(&other).machine_id().to_string();

        assert_eq!(id.len(), 32, "{id}");
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
        assert_ne!(id, second, "drawn at random");
        let again = UsageDb::open(&path, NOW).unwrap();
        assert_eq!(again.machine_id(), id, "kept once drawn");
        let names = ["USER", "USERNAME", "HOSTNAME", "COMPUTERNAME"];
        for value in names.iter().filter_map(|n| std::env::var(n).ok()) {
            let value = value.to_lowercase();
            assert!(value.len() < 3 || !id.contains(&value), "{id}");
        }
    }

    #[test]
    fn a_result_fills_the_size_of_its_call() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let asked =
            Batch { calls: vec![call("toolu_1", None)], ..Batch::default() };
        db.write(&asked).unwrap();
        let answered = Batch {
            results: vec![CallResult {
                call_id: "toolu_1".into(),
                response_chars: 2000,
            }],
            ..Batch::default()
        };

        db.write(&answered).unwrap();

        assert_eq!(db.calls_since(0).unwrap()[0].response_chars, Some(2000));
    }

    #[test]
    fn the_unread_lines_of_the_last_pass_are_told_apart() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let unread = |id: &str, version: &str, at: i64| UnreadRow {
            agent: CLAUDE_CODE.into(),
            line_id: id.into(),
            client_version: version.into(),
            seen_at_ms: at,
        };
        let batch = Batch {
            unread: vec![unread("a", "2.0.0", NOW), unread("b", "9.0.0", NOW)],
            ..Batch::default()
        };
        db.write(&batch).unwrap();
        db.end_pass(NOW).unwrap();
        let later = Batch {
            unread: vec![unread("c", "9.0.0", NOW + 1)],
            ..Batch::default()
        };
        db.write(&later).unwrap();
        db.end_pass(NOW + 1).unwrap();

        let all = db.unread(false).unwrap();
        let counted: Vec<(&str, u64)> = all
            .iter()
            .map(|u| (u.client_version.as_str(), u.lines))
            .collect();
        assert_eq!(counted, [("2.0.0", 1), ("9.0.0", 2)]);
        let last = db.unread(true).unwrap();
        assert_eq!(last.len(), 1);
        let said = (last[0].client_version.as_str(), last[0].lines);
        assert_eq!(said, ("9.0.0", 1));
    }

    #[test]
    fn where_each_file_was_read_to_is_kept() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let key = SourceKey {
            agent: CLAUDE_CODE.into(),
            session_id: "sess-1".into(),
            subagent_id: Some("agent-a1".into()),
        };
        let batch =
            Batch { read_to: Some((key.clone(), 4096)), ..Batch::default() };

        db.write(&batch).unwrap();

        assert_eq!(db.read_to().unwrap().get(&key), Some(&4096));
    }

    #[test]
    fn only_a_copy_of_a_record_is_imported() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        let other = dir.path().join("other.db");
        Connection::open(&other)
            .unwrap()
            .execute_batch("CREATE TABLE response (x);")
            .unwrap();

        let refused = db.import_from(&other);

        assert!(matches!(refused, Err(UsageError::NotUsage(_))));
        let missing = db.import_from(&dir.path().join("missing.db"));
        assert!(matches!(missing, Err(UsageError::NotUsage(_))));
        assert!(db.responses_since(0).unwrap().is_empty());
    }

    #[test]
    fn a_copy_holds_the_record_and_is_never_written_over() {
        let dir = crate::test_dir::test_dir();
        let mut db = opened(&dir);
        db.write(&responses(vec![response("msg_1", None)])).unwrap();
        let copy = dir.path().join("copy.db");

        db.copy_to(&copy).unwrap();
        let again = db.copy_to(&copy);

        assert!(matches!(again, Err(UsageError::Exists(_))));
        let other = crate::test_dir::test_dir();
        let mut target = opened(&other);
        let added = target.import_from(&copy).unwrap();
        assert_eq!(added.responses, 1);
        assert_eq!(target.responses_since(0).unwrap().len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_private_to_its_owner() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_dir::test_dir();
        opened(&dir);
        let path = dir.path().join(USAGE_FILE);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
