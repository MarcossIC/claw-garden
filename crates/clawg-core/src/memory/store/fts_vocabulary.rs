//! What `memory_fts` knows about its own terms: how many rows it indexes
//! and how many of them hold a term, read from its `fts5vocab` table.

use std::collections::HashMap;

/// The rows `memory_fts` indexes, one `docsize` row each.
pub(crate) fn indexed_rows(c: &rusqlite::Connection) -> rusqlite::Result<i64> {
    c.query_row("SELECT count(*) FROM memory_fts_docsize", [], |r| r.get(0))
}

/// The live rows of `memory` written in `lang` (`en`, `es`), by the
/// language its save was detected in.
pub(crate) fn rows_written_in(c: &rusqlite::Connection, lang: &str) -> rusqlite::Result<i64> {
    c.query_row("SELECT count(*) FROM memory WHERE lang = ?1 AND deleted_at IS NULL", [lang], |r| r.get(0))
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

/// How many indexed rows hold a term that starts with each of `prefixes`,
/// given as the index stores them: the sum of those terms' rows, so a row
/// holding two of them counts twice. An upper bound, which can only call a
/// prefix common too early. A prefix no term starts with is absent.
pub(crate) fn prefix_frequencies(c: &rusqlite::Connection, prefixes: &[String]) -> rusqlite::Result<HashMap<String, i64>> {
    open_vocabulary(c)?;
    let mut stmt =
        c.prepare_cached("SELECT coalesce(sum(doc), 0) FROM temp.memory_fts_terms WHERE term >= ?1 AND term < ?2")?;
    let mut rows = HashMap::new();
    for prefix in prefixes {
        let past_the_prefix = format!("{prefix}{}", char::MAX);
        let held: i64 = stmt.query_row([prefix, &past_the_prefix], |r| r.get(0))?;
        if held > 0 {
            rows.insert(prefix.clone(), held);
        }
    }
    Ok(rows)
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
    fn the_rows_of_a_prefix_add_up_its_terms() {
        let c = index(&["deploy deployed", "deployment", "deplete", "other"]);
        let rows = prefix_frequencies(&c, &["deploy".into(), "zzz".into()]).unwrap();
        assert_eq!(rows, HashMap::from([("deploy".to_string(), 3)]));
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
