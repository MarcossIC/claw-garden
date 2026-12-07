-- V34: the docs vectors take chunks of 128 rows.
--
-- `project_doc_vectors` is partitioned by project, and sqlite-vec gives each
-- partition whole chunks, created zeroed at their full size: at the default
-- of 1.024 vectors a root with one README reserved 1,5 MB, and every root
-- left half a chunk empty on average. A chunk of 128 is 192 KiB. A search
-- is exact, so the size of a chunk changes how many it reads, not what it
-- finds; at 128, a search of a root of 25.000 passages measured no slower
-- than at 1.024 within a quarter.
--
-- The chunk size belongs to the table and vec0 cannot be renamed, so the
-- vectors are copied out, the table is built again and they go back with
-- their rowid and their project, partition by partition. Nothing is
-- embedded again.

CREATE TABLE project_doc_vector_copy (
    id         INTEGER PRIMARY KEY,
    project_id TEXT    NOT NULL,
    embedding  BLOB    NOT NULL
);

INSERT INTO project_doc_vector_copy (id, project_id, embedding)
SELECT rowid, project_id, embedding FROM project_doc_vectors;

DROP TABLE project_doc_vectors;

-- `project_id` as a partition key puts the project filter inside the KNN scan,
-- so k neighbours are k neighbours of that project and a large repository
-- cannot crowd a small one out of its own results.
CREATE VIRTUAL TABLE project_doc_vectors USING vec0(
    project_id TEXT PARTITION KEY,
    embedding float[384],
    chunk_size = 128
);

INSERT INTO project_doc_vectors (rowid, project_id, embedding)
SELECT id, project_id, embedding
  FROM project_doc_vector_copy
 ORDER BY project_id, id;

DROP TABLE project_doc_vector_copy;
