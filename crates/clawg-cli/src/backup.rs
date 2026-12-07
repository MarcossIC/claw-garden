//! `clawg backup`: a snapshot of the store, from the daemon when one runs,
//! with a copy of the usage record beside it.

use std::path::{Path, PathBuf};

use clawg_core::memory::backup::backup_offline;
use clawg_core::preferences::Lang;
use clawg_core::usage::store::{UsageDb, UsageError, USAGE_FILE};

use crate::client::{probe_running, ClientError, Probe};
use crate::error::CliError;

/// What a snapshot of the store is named by, and what the copy of the usage
/// record beside it is named by in its place.
const MEMORY_PREFIX: &str = "memory-";
const USAGE_PREFIX: &str = "usage-";

/// Snapshots the store in `base_dir` and returns the copy's path. A running
/// daemon holds the store and its only connection, so the snapshot has to
/// come from it; with none, no daemon is started just to copy a file.
pub async fn command(base_dir: &Path) -> Result<PathBuf, CliError> {
    match probe_running(base_dir, false).await {
        Ok(Probe::Running(client)) => Ok(client.backup().await?),
        Ok(Probe::NeedsStart) | Err(ClientError::NotRunning) => Ok(backup_offline(base_dir)?),
        Err(e) => Err(e.into()),
    }
}

/// The name of the copy of the usage record that goes with the snapshot
/// named `snapshot`: the same time and reason, `usage-` for `memory-`.
pub fn usage_copy_name(snapshot: &str) -> Option<String> {
    let rest = snapshot.strip_prefix(MEMORY_PREFIX)?;
    Some(format!("{USAGE_PREFIX}{rest}"))
}

/// Copies the usage record of `base_dir` beside `snapshot` and returns the
/// copy's path; `None` when there is no record to copy. The record is read
/// as it is, with the daemon running or not.
pub fn copy_usage(
    base_dir: &Path,
    snapshot: &Path,
) -> Result<Option<PathBuf>, UsageError> {
    let record = base_dir.join(USAGE_FILE);
    let name = snapshot.file_name().and_then(|n| n.to_str());
    let Some(name) = name.and_then(usage_copy_name) else {
        return Ok(None);
    };
    if !record.is_file() {
        return Ok(None);
    }
    let copy = snapshot.with_file_name(name);
    UsageDb::open_read_only(&record)?.copy_to(&copy)?;
    Ok(Some(copy))
}

/// Why the usage record has no copy beside a snapshot that was written.
pub fn not_copied(lang: Lang, e: &UsageError) -> String {
    match lang {
        Lang::En => format!(
            "the snapshot was written, but the usage record was not \
             copied beside it: {e}"
        ),
        Lang::Es => format!(
            "se escribió la copia, pero el registro de uso no se copió a su \
             lado: {e}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clawg_core::paths::backups_dir;

    use crate::client::tests::{publish, start_daemon};

    #[tokio::test]
    async fn a_running_daemon_takes_the_snapshot() {
        let d = start_daemon().await;
        publish(&d);

        let path = command(d.dir.path()).await.expect("a backup");

        assert!(path.starts_with(backups_dir(d.dir.path())) && path.is_file(), "{}", path.display());
    }

    #[test]
    fn the_usage_copy_takes_the_snapshot_s_time_and_reason() {
        let snapshot = "memory-2026-12-03T10-00-00.000Z-manual.db";
        let named = usage_copy_name(snapshot);
        let usage = "usage-2026-12-03T10-00-00.000Z-manual.db";
        assert_eq!(named.as_deref(), Some(usage));
        assert_eq!(usage_copy_name("notes.db"), None);
    }

    #[tokio::test]
    async fn without_a_daemon_the_missing_store_is_said_as_it_came() {
        let dir = tempfile::tempdir().expect("tempdir");

        let err = command(dir.path()).await.expect_err("there is no store");

        let offline = backup_offline(dir.path()).expect_err("there is no store");
        assert!(matches!(err, CliError::Memory(_)), "{err:?}");
        assert_eq!(err.to_string(), offline.to_string());
    }
}
