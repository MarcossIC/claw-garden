-- V33: the docs text index keeps no copy of the passages.
--
-- `project_doc_fts` stored the text of every passage next to its tokens,
-- though a search reads only its rowid and `project_id` and takes the text
-- from `project_doc_chunk`. Without content it keeps the tokens, the sizes
-- BM25 reads and `project_id`, so it finds and ranks as before. Deleting by
-- rowid, as a reindex and a purge do, needs `contentless_delete`; the
-- project filter needs `contentless_unindexed`, which keeps `project_id`.
--
-- Rebuilt from `project_doc_chunk` with the text a reindex writes, the
-- breadcrumb and the body a blank line apart: nothing is read from disk.

DROP TABLE IF EXISTS project_doc_fts;

CREATE VIRTUAL TABLE project_doc_fts USING fts5(
    text,
    project_id UNINDEXED,
    content = '',
    contentless_delete = 1,
    contentless_unindexed = 1,
    tokenize = 'unicode61 remove_diacritics 2'
);

INSERT INTO project_doc_fts (rowid, text, project_id)
SELECT id, breadcrumb || char(10, 10) || body, project_id
  FROM project_doc_chunk
 ORDER BY id;
