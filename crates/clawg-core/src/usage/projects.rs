//! What the usage record asks the memory store: the project a session's
//! folder belongs to, as clawg already knows it, and the project changes it
//! has undone. Only read: a folder no project registered stays without one,
//! so reading the usage of a session never makes a project.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension};

use crate::memory::db::MemoryStore;
use crate::memory::MemoryError;
use crate::memory::identity::ProjectIdentity;
use crate::memory::merge::canonical_in;

/// The live project the folder at `cwd` belongs to, past any merge, or
/// `None` when no project registered its root, that project is deleted or
/// its id has no row in `project`.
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

/// A merge or a delete of a project that the memory store has undone, by its
/// number there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undone {
    Merge { id: i64, source: String, target: String },
    Delete { id: i64, project: String },
}

/// Every project change `store` has undone, in the order it undid them: a
/// chain of changes is taken back from its end. One whose project was merged
/// or deleted again since is left out, as its rows belong elsewhere now. Of
/// those undone at the same time, the deletes go first: a merge is not undone
/// while its target is deleted, and the two number their rows apart.
pub async fn undone_changes(
    store: &MemoryStore,
) -> Result<Vec<Undone>, MemoryError> {
    store.conn.call(|c| undone_in(c)).await.map_err(MemoryError::from)
}

fn undone_in(c: &Connection) -> rusqlite::Result<Vec<Undone>> {
    let mut stmt = c.prepare(
        "SELECT u.id, u.project, u.target FROM ( \
           SELECT undone_at, merge_id AS id, source AS project, target \
           FROM project_merge \
           UNION ALL \
           SELECT undone_at, delete_id, project_id, NULL \
           FROM project_delete) u \
         JOIN project p ON p.id = u.project \
         WHERE u.undone_at IS NOT NULL \
         AND p.merged_into IS NULL AND p.deleted_at IS NULL \
         ORDER BY u.undone_at, u.target IS NOT NULL, u.id DESC",
    )?;
    let undone = stmt.query_map([], |r| {
        let (id, project) = (r.get(0)?, r.get(1)?);
        Ok(match r.get(2)? {
            Some(target) => Undone::Merge { id, source: project, target },
            None => Undone::Delete { id, project },
        })
    })?;
    undone.collect()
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
    // An id without a row in `project` is no project to give the usage to.
    let deleted: Option<bool> = c
        .query_row(
            "SELECT deleted_at IS NOT NULL FROM project WHERE id = ?1",
            [&live],
            |r| r.get(0),
        )
        .optional()?;
    Ok((deleted == Some(false)).then_some(live))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_changes_undone_are_listed_in_the_order_of_their_undos() {
        let store = MemoryStore::new_for_test().await.unwrap();
        store
            .conn_for_test()
            .call(|c| {
                c.execute_batch(
                    "INSERT INTO project \
                     (id, name, born, reviewed, created_at, merged_into, \
                      deleted_at) VALUES \
                       ('a', 'a', 'root', 1, 1, NULL, NULL), \
                       ('b', 'b', 'root', 1, 1, NULL, NULL), \
                       ('c', 'c', 'root', 1, 1, NULL, NULL), \
                       ('again', 'again', 'root', 1, 1, 'b', NULL), \
                       ('gone', 'gone', 'root', 1, 1, NULL, 9), \
                       ('x', 'x', 'root', 1, 1, NULL, NULL);
                     INSERT INTO project_merge \
                     (merge_id, source, target, merged_at, undone_at) VALUES \
                       (1, 'a', 'b', 1, 6), (2, 'x', 'b', 1, NULL), \
                       (3, 'again', 'b', 1, 4), (4, 'c', 'b', 1, 5);
                     INSERT INTO project_delete \
                     (delete_id, project_id, with_memories, deleted_at, \
                      undone_at) VALUES \
                       (1, 'x', 0, 1, NULL), (2, 'b', 1, 1, 5), \
                       (3, 'gone', 0, 1, 4);",
                )
            })
            .await
            .unwrap();

        let merge = |id, source: &str| Undone::Merge {
            id,
            source: source.into(),
            target: "b".into(),
        };
        // Merge 4 was undone in the same millisecond as the delete of its
        // target, which had to be undone first.
        let delete = Undone::Delete { id: 2, project: "b".into() };
        let expected = [delete, merge(4, "c"), merge(1, "a")];
        assert_eq!(undone_changes(&store).await.unwrap(), expected);
    }

    #[tokio::test]
    async fn a_folder_gives_a_project_only_with_its_row() {
        let store = MemoryStore::new_for_test().await.unwrap();
        let found = store
            .conn_for_test()
            .call(|c| {
                c.execute_batch(
                    "INSERT INTO project (id, name, born, reviewed, created_at) \
                     VALUES ('app-1a2b', 'app', 'root', 1, 1);
                     INSERT INTO project_path (id, root_path, created_at) VALUES \
                       ('app-1a2b', '/work/app', 1), \
                       ('orphan-3c4d', '/work/orphan', 2);",
                )?;
                Ok::<_, rusqlite::Error>((
                    project_of_root_in(c, "/work/app")?,
                    project_of_root_in(c, "/work/orphan")?,
                ))
            })
            .await
            .unwrap();

        assert_eq!(found, (Some("app-1a2b".to_string()), None));
    }
}
