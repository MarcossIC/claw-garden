//! `clawg usage`: reads `usage.db` without the daemon, as `clawg metrics`
//! reads `metrics.db`.

use std::path::Path;
use std::time::Duration;

use clawg_core::preferences::Lang;
use clawg_core::usage::report::{report, By};
use clawg_core::usage::store::{UsageDb, UsageError, USAGE_FILE};

use crate::cli::UsageBy;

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
    let calls = db.calls_since(from).map_err(failed)?;
    let unread = db.unread(false).map_err(failed)?;
    let summed = report(&responses, &calls, &unread, grouping(by), since_ms);
    serde_json::to_string_pretty(&summed).map_err(|e| e.to_string())
}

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
