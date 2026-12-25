//! `clawg usage`: reads `usage.db` without the daemon, as `clawg metrics`
//! reads `metrics.db`, and carries it to another profile or machine.

use std::path::Path;
use std::time::Duration;

use clawg_core::preferences::Lang;
use clawg_core::usage::report::{report, By, Requests};
use clawg_core::usage::store::{UsageDb, UsageError, USAGE_FILE};

use crate::cli::{UsageAction, UsageBy};

/// What `clawg usage` was asked for: its report, or an export or an
/// import.
pub struct Asked<'a> {
    pub action: Option<&'a UsageAction>,
    pub by: UsageBy,
    pub since: Option<Duration>,
}

/// What to print, or why it could not be done, in `lang`.
pub fn command(
    lang: Lang,
    base_dir: &Path,
    asked: &Asked<'_>,
    now_ms: i64,
) -> Result<String, String> {
    match asked.action {
        None => usage_report(lang, base_dir, asked.by, asked.since, now_ms),
        Some(UsageAction::Export { file, .. }) => export(lang, base_dir, file),
        Some(UsageAction::Import { file, .. }) => {
            import(lang, base_dir, file, now_ms)
        }
    }
}

fn grouping(by: UsageBy) -> By {
    match by {
        UsageBy::Day => By::Day,
        UsageBy::Hour => By::Hour,
        UsageBy::Weekday => By::Weekday,
        UsageBy::Model => By::Model,
        UsageBy::Agent => By::Agent,
        UsageBy::Project => By::Project,
        UsageBy::Machine => By::Machine,
        UsageBy::Session => By::Session,
    }
}

/// The record of `base_dir` summed by `by`, as pretty JSON.
pub fn usage_report(
    lang: Lang,
    base_dir: &Path,
    by: UsageBy,
    since: Option<Duration>,
    now_ms: i64,
) -> Result<String, String> {
    let db = open(lang, base_dir)?;
    let failed = |e: UsageError| unreadable(lang, base_dir, e);
    let since_ms = since.map(|age| {
        let age_ms = i64::try_from(age.as_millis()).unwrap_or(i64::MAX);
        now_ms.saturating_sub(age_ms)
    });
    let from = since_ms.unwrap_or(i64::MIN);
    let responses = db.responses_since(from).map_err(failed)?;
    // A request and the response that answered it are seconds apart, so
    // either may fall just before the window the other is in.
    let margin = from.saturating_sub(REQUEST_MARGIN_MS);
    let requests = db.api_requests_since(margin).map_err(failed)?;
    let links = db.response_requests_since(margin).map_err(failed)?;
    let telemetry = Requests { requests: &requests, links: &links };
    let calls = db.calls_since(from).map_err(failed)?;
    let unread = db.unread(false).map_err(failed)?;
    let summed =
        report(&responses, telemetry, &calls, &unread, grouping(by), since_ms);
    serde_json::to_string_pretty(&summed).map_err(|e| e.to_string())
}

/// How far before the report's window its requests and their responses are
/// read.
const REQUEST_MARGIN_MS: i64 = 3_600_000;

/// `usage.db` of `base_dir` open to read, or why it is not there.
fn open(lang: Lang, base_dir: &Path) -> Result<UsageDb, String> {
    let path = base_dir.join(USAGE_FILE);
    if !path.is_file() {
        let shown = path.display();
        return Err(match lang {
            Lang::En => format!(
                "there is no {shown}: the daemon writes it while it runs, \
                 unless CLAWG_METRICS=off"
            ),
            Lang::Es => format!(
                "no existe {shown}: el daemon lo escribe mientras corre, \
                 salvo con CLAWG_METRICS=off"
            ),
        });
    }
    UsageDb::open_read_only(&path).map_err(|e| unreadable(lang, base_dir, e))
}

fn unreadable(lang: Lang, base_dir: &Path, e: UsageError) -> String {
    let shown = base_dir.join(USAGE_FILE);
    let shown = shown.display();
    match lang {
        Lang::En => format!("could not read {shown}: {e}"),
        Lang::Es => format!("no se pudo leer {shown}: {e}"),
    }
}

/// Writes a copy of the record at `file` and says where.
fn export(lang: Lang, base_dir: &Path, file: &Path) -> Result<String, String> {
    let db = open(lang, base_dir)?;
    db.copy_to(file).map_err(|e| match lang {
        Lang::En => format!("could not write {}: {e}", file.display()),
        Lang::Es => format!("no se pudo escribir {}: {e}", file.display()),
    })?;
    Ok(file.display().to_string())
}

/// Adds what the copy at `file` has to the record of `base_dir`, which is
/// created when there is none, and says what it added as JSON.
fn import(
    lang: Lang,
    base_dir: &Path,
    file: &Path,
    now_ms: i64,
) -> Result<String, String> {
    let failed = |e: UsageError| match lang {
        Lang::En => format!("could not import {}: {e}", file.display()),
        Lang::Es => format!("no se pudo importar {}: {e}", file.display()),
    };
    clawg_core::private_dir::ensure_private_dir(base_dir)
        .map_err(|e| failed(UsageError::Io(e)))?;
    let mut db =
        UsageDb::open(&base_dir.join(USAGE_FILE), now_ms).map_err(failed)?;
    let added = db.import_from(file).map_err(failed)?;
    let body = serde_json::json!({
        "imported_from": file.display().to_string(),
        "responses": added.responses,
        "calls": added.calls,
        "unread": added.unread,
        "api_requests": added.api_requests,
    });
    serde_json::to_string_pretty(&body).map_err(|e| e.to_string())
}
