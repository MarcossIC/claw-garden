//! The project a session's folder belongs to, as clawg already knows it.
//! Only read: a folder no project registered stays without one, so reading
//! the usage of a session never makes a project.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension};

use crate::memory::db::MemoryStore;
use crate::memory::MemoryError;
use crate::memory::identity::ProjectIdentity;
use crate::memory::merge::canonical_in;

/// The live project the folder at `cwd` belongs to, past any merge, or
/// `None` when no project registered its root or that project is deleted.
/// Reads the filesystem to find the root, as a registration does.
pub async fn project_of_folder(
    store: &MemoryStore,
    cwd: &Path,
) -> Result<Option<String>, MemoryError> {
    let identity = ProjectIdentity::resolve(cwd);
    let root = identity.root.to_string_lossy().into_owned();
    store
        .conn
        .call(move |c| project_of_root_in(c, &root))
        .await
        .map_err(MemoryError::from)
}

fn project_of_root_in(
    c: &Connection,
    root: &str,
) -> rusqlite::Result<Option<String>> {
    let folder = c
        .query_row(
            "SELECT id, project_id, remote FROM project_path \
             WHERE root_path = ?1 ORDER BY created_at, id LIMIT 1",
            [root],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    let Some((id, project, remote)) = folder else {
        return Ok(None);
    };
    let shared = match (&project, &remote) {
        (None, Some(remote)) => c
            .query_row(
                "SELECT project_id FROM project_remote WHERE remote = ?1",
                [remote],
                |r| r.get::<_, String>(0),
            )
            .optional()?,
        _ => None,
    };
    let live = canonical_in(c, &project.or(shared).unwrap_or(id))?;
    let deleted: Option<bool> = c
        .query_row(
            "SELECT deleted_at IS NOT NULL FROM project WHERE id = ?1",
            [&live],
            |r| r.get(0),
        )
        .optional()?;
    Ok((deleted != Some(true)).then_some(live))
}
