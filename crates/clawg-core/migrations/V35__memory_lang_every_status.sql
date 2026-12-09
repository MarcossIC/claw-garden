-- V35: the language index holds every row not deleted, whatever its status.
--
-- The common-term filter of a search measures each term against the rows
-- written in the query's language, the `superseded` versions included, as
-- `memory_fts` holds them. V22's index only held the `active` and
-- `disputed` rows, so that count read the whole table on every search. The
-- count of the saves a search could return also asks for the status, and
-- reads it from the row it already visits for the project and the agent.
--
-- Undoing it is V22's definition again:
--   DROP INDEX idx_memory_lang;
--   CREATE INDEX idx_memory_lang ON memory (lang)
--       WHERE deleted_at IS NULL AND status IN ('active', 'disputed');
DROP INDEX IF EXISTS idx_memory_lang;
CREATE INDEX idx_memory_lang ON memory (lang, deleted_at) WHERE deleted_at IS NULL;
