//! What `memory_fts` knows about its own terms: how many rows it indexes
//! and how many of them hold a term, read from its `fts5vocab` table.

use std::collections::HashMap;

/// The rows `memory_fts` indexes, one `docsize` row each.
pub(crate) fn indexed_rows(c: &rusqlite::Connection) -> rusqlite::Result<i64> {
    c.query_row("SELECT count(*) FROM memory_fts_docsize", [], |r| r.get(0))
}

/// The rows of `memory` not deleted and written in `?1`, `superseded`
/// versions included, as `memory_fts` holds them.
const ROWS_WRITTEN_IN_SQL: &str = "SELECT count(*) FROM memory WHERE lang = ?1 AND deleted_at IS NULL";

/// The live rows of `memory` written in `lang` (`en`, `es`), by the
/// language its save was detected in.
pub(crate) fn rows_written_in(c: &rusqlite::Connection, lang: &str) -> rusqlite::Result<i64> {
    c.query_row(ROWS_WRITTEN_IN_SQL, [lang], |r| r.get(0))
}

/// Creates, once per connection, the `fts5vocab` table over `memory_fts`
/// that counts each term's rows (`doc`) and occurrences (`cnt`). It is a
/// view over the index, in `temp`, so nothing is stored.
pub(crate) fn open_vocabulary(c: &rusqlite::Connection) -> rusqlite::Result<()> {
    c.execute_batch("CREATE VIRTUAL TABLE IF NOT EXISTS temp.memory_fts_terms USING fts5vocab(main, memory_fts, row)")
}

/// How many indexed rows hold each of `terms`, given as the index stores
/// them. A term no row holds is absent from the answer.
pub(crate) fn document_frequencies(c: &rusqlite::Connection, terms: &[String]) -> rusqlite::Result<HashMap<String, i64>> {
    open_vocabulary(c)?;
    let mut stmt = c.prepare_cached("SELECT doc FROM temp.memory_fts_terms WHERE term = ?1")?;
    let mut df = HashMap::new();
    for term in terms {
        if let Some(rows) = stmt.query_row([term], |r| r.get::<_, i64>(0)).map(Some).or_else(none_when_absent)? {
            df.insert(term.clone(), rows);
        }
    }
    Ok(df)
}

fn none_when_absent<T>(e: rusqlite::Error) -> rusqlite::Result<Option<T>> {
    match e {
        rusqlite::Error::QueryReturnedNoRows => Ok(None),
        e => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(contents: &[&str]) -> rusqlite::Connection {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE VIRTUAL TABLE memory_fts USING fts5(content, tokenize='unicode61 remove_diacritics 2')")
            .unwrap();
        for content in contents {
            c.execute("INSERT INTO memory_fts(content) VALUES (?1)", [content]).unwrap();
        }
        c
    }

    #[test]
    fn the_rows_holding_each_term_are_counted_once_per_row() {
        let c = index(&["alpha alpha beta", "alpha gamma", "delta"]);
        let df = document_frequencies(&c, &["alpha".into(), "beta".into(), "omega".into()]).unwrap();
        assert_eq!(df, HashMap::from([("alpha".to_string(), 2), ("beta".to_string(), 1)]));
        assert_eq!(indexed_rows(&c).unwrap(), 3);
    }

    #[test]
    fn the_rows_in_a_language_leave_out_the_deleted_ones() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE memory (id INTEGER PRIMARY KEY, lang TEXT, deleted_at INTEGER);
             INSERT INTO memory (lang, deleted_at) VALUES ('es', NULL), ('es', NULL), ('es', 1), ('en', NULL), (NULL, NULL);",
        )
        .unwrap();
        assert_eq!(rows_written_in(&c, "es").unwrap(), 2);
        assert_eq!(rows_written_in(&c, "en").unwrap(), 1);
    }

    #[tokio::test]
    async fn the_rows_in_a_language_are_counted_from_an_index() {
        let store = crate::memory::MemoryStore::new_for_test().await.unwrap();
        let plan: Vec<String> = store
            .conn
            .call(|c| {
                let mut stmt = c.prepare(&format!("EXPLAIN QUERY PLAN {ROWS_WRITTEN_IN_SQL}"))?;
                let rows = stmt.query_map(["es"], |r| r.get::<_, String>(3))?;
                rows.collect::<rusqlite::Result<_>>()
            })
            .await
            .unwrap();
        assert!(plan.iter().any(|d| d.contains("COVERING INDEX idx_memory_lang ")), "{plan:?}");
    }

    #[test]
    fn the_index_stores_an_accented_capitalized_word_folded() {
        let c = index(&["Configuración del NÚCLEO", "configuracion", "Ñandú"]);
        let df = document_frequencies(&c, &["configuracion".into(), "nucleo".into(), "nandu".into()]).unwrap();
        assert_eq!(
            df,
            HashMap::from([("configuracion".to_string(), 2), ("nucleo".to_string(), 1), ("nandu".to_string(), 1)])
        );
    }
}
