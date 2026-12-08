//! The corpus anchor the bm25 term of the memory score is normalized against:
//! the bm25 a typical term of `memory_fts` earns in one row of average length.

use std::sync::{Mutex, PoisonError};

/// Relative change in the number of indexed rows past which the anchor is
/// read again. The vocabulary moves with the corpus, slowly: a store that
/// grew by a tenth has new terms worth counting, and re-reading on every
/// write would cost a vocabulary scan per search.
const REFRESH_RATIO: f64 = 0.10;

/// The anchor of one store, read on first use and shared by every clone of
/// it, as `KnnLatency` is.
#[derive(Debug, Default)]
pub(crate) struct Bm25Anchor {
    cached: Mutex<Option<Reading>>,
}

#[derive(Debug, Clone, Copy)]
struct Reading {
    rows: i64,
    anchor: f64,
}

impl Bm25Anchor {
    /// The anchor of the index `c` reads, from the cache unless the number
    /// of indexed rows moved more than `REFRESH_RATIO` since it was read.
    pub(crate) fn current(&self, c: &rusqlite::Connection) -> rusqlite::Result<f64> {
        let rows: i64 = c.query_row("SELECT count(*) FROM memory_fts_docsize", [], |r| r.get(0))?;
        let mut cached = self.cached.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(reading) = *cached {
            if !moved(reading.rows, rows) {
                return Ok(reading.anchor);
            }
        }
        c.execute_batch("CREATE VIRTUAL TABLE IF NOT EXISTS temp.memory_fts_terms USING fts5vocab(main, memory_fts, row)")?;
        let mut stmt = c.prepare("SELECT doc, sum(cnt) FROM temp.memory_fts_terms GROUP BY doc")?;
        let terms = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let anchor = occurrence_weighted_idf(rows, &terms);
        *cached = Some(Reading { rows, anchor });
        Ok(anchor)
    }
}

impl Bm25Anchor {
    /// Whether any search has read the anchor of this store yet.
    #[cfg(test)]
    pub(crate) fn was_read(&self) -> bool {
        self.cached.lock().unwrap_or_else(PoisonError::into_inner).is_some()
    }
}

fn moved(read_at: i64, now: i64) -> bool {
    (now - read_at).abs() as f64 > REFRESH_RATIO * read_at as f64
}

/// The mean idf of the index weighted by occurrences, from `(rows holding
/// the term, occurrences of the term)` pairs. A term that appears once in a
/// row of average length earns exactly its idf under FTS5's bm25 (`k1 =
/// 1.2`, `b = 0.75`: `tf·(k1+1) / (tf + k1)` is 1 at `tf = 1`), so this is
/// what a typical query term scores. The idf is FTS5's own, floored at 1e-6
/// like `fts5Bm25GetData` floors it.
fn occurrence_weighted_idf(rows: i64, terms: &[(i64, i64)]) -> f64 {
    let n = rows as f64;
    let (weighted, occurrences) = terms.iter().fold((0.0, 0.0), |(weighted, occurrences), &(doc, cnt)| {
        let doc = doc as f64;
        let idf = ((n - doc + 0.5) / (doc + 0.5)).ln();
        let idf = if idf <= 0.0 { 1e-6 } else { idf };
        (weighted + cnt as f64 * idf, occurrences + cnt as f64)
    });
    if occurrences == 0.0 { 0.0 } else { weighted / occurrences }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(contents: &[&str]) -> rusqlite::Connection {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE VIRTUAL TABLE memory_fts USING fts5(content, tokenize='unicode61 remove_diacritics 2')")
            .unwrap();
        for content in contents {
            add(&c, content);
        }
        c
    }

    fn add(c: &rusqlite::Connection, content: &str) {
        c.execute("INSERT INTO memory_fts(content) VALUES (?1)", [content]).unwrap();
    }

    #[test]
    fn the_bm25_anchor_is_the_occurrence_weighted_mean_idf() {
        let c = index(&["alpha beta", "alpha gamma", "alpha alpha delta"]);
        // alpha: in 3 of 3 rows, 4 occurrences, idf floored; beta, gamma and
        // delta: in 1 row each, once, idf ln(2.5 / 1.5).
        let expected = (4.0 * 1e-6 + 3.0 * (2.5_f64 / 1.5).ln()) / 7.0;

        let anchor = Bm25Anchor::default();
        let first = anchor.current(&c).unwrap();
        let second = anchor.current(&c).unwrap();

        assert!((first - expected).abs() < 1e-12, "expected {expected}, got {first}");
        assert_eq!(first.to_bits(), second.to_bits());
    }

    #[test]
    fn the_bm25_anchor_refreshes_when_the_index_grows() {
        let rows: Vec<String> = (0..20).map(|i| format!("common term{i}")).collect();
        let c = index(&rows.iter().map(String::as_str).collect::<Vec<_>>());
        let anchor = Bm25Anchor::default();
        let first = anchor.current(&c).unwrap();

        add(&c, "common rare");
        let within_a_tenth = anchor.current(&c).unwrap();
        assert_eq!(within_a_tenth.to_bits(), first.to_bits(), "one row in twenty keeps the cached anchor");

        for i in 0..4 {
            add(&c, &format!("common extra{i}"));
        }
        let past_a_tenth = anchor.current(&c).unwrap();
        assert_ne!(past_a_tenth.to_bits(), first.to_bits(), "five rows in twenty read the anchor again");
    }

    #[test]
    fn an_empty_index_has_no_anchor() {
        let c = index(&[]);
        assert_eq!(Bm25Anchor::default().current(&c).unwrap(), 0.0);
    }
}
