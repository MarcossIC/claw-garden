//! `clawg compact`: compacts a stopped store and gives the space its empty
//! vector slots held back to the disk, with the size of `memory.db` before
//! and after, in the user's language.

use std::path::Path;

use clawg_core::memory::compaction::{self, Compacted};
use clawg_core::preferences::Lang;

use crate::error::CliError;
use crate::preferences::language;
use crate::secrets::{explain, Rewrite};

/// Compacts the store in `base_dir` and says what moved and what the file
/// weighs now.
pub fn command(base_dir: &Path) -> Result<String, CliError> {
    let lang = language(base_dir);
    let db = base_dir.join("memory.db");
    let size = || std::fs::metadata(&db).map(|m| m.len()).unwrap_or(0);
    let before = size();
    let moved = compaction::compact(base_dir).map_err(|e| CliError::Failed(explain(lang, e, Rewrite::Compact)))?;
    Ok(report(lang, moved, before, size()))
}

fn mib(lang: Lang, bytes: u64) -> String {
    let text = format!("{:.1}", bytes as f64 / 1_048_576.0);
    match lang {
        Lang::En => text,
        Lang::Es => text.replace('.', ","),
    }
}

/// One line: the vector rows moved and the chunks they emptied, or that none
/// moved, then the size of `memory.db` before and after. None moving says
/// nothing of why: no chunk had enough empty slots, or a table was left as it
/// is because its chunks are not stored under their ids.
pub fn report(lang: Lang, moved: Compacted, before: u64, after: u64) -> String {
    let (before, after) = (mib(lang, before), mib(lang, after));
    match (lang, moved.rows) {
        (Lang::En, 0) => format!("no vector rows were moved; memory.db went from {before} MiB to {after} MiB"),
        (Lang::En, rows) => format!(
            "moved {rows} vector rows out of {} chunks with empty slots; memory.db went from {before} MiB to {after} MiB",
            moved.chunks
        ),
        (Lang::Es, 0) => format!("no se movió ninguna fila de vectores; memory.db pasó de {before} MiB a {after} MiB"),
        (Lang::Es, rows) => format!(
            "se movieron {rows} filas de vectores de {} bloques con huecos; memory.db pasó de {before} MiB a {after} MiB",
            moved.chunks
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_names_what_moved_and_both_sizes() {
        let moved = Compacted { chunks: 2, rows: 1500 };
        assert_eq!(
            report(Lang::En, moved, 1_020_030_976, 724_566_016),
            "moved 1500 vector rows out of 2 chunks with empty slots; memory.db went from 972.8 MiB to 691.0 MiB"
        );
        assert_eq!(
            report(Lang::Es, moved, 1_020_030_976, 724_566_016),
            "se movieron 1500 filas de vectores de 2 bloques con huecos; memory.db pasó de 972,8 MiB a 691,0 MiB"
        );
    }

    #[test]
    fn the_report_says_when_nothing_moved() {
        let said = report(Lang::En, Compacted::default(), 2_097_152, 1_048_576);
        assert_eq!(said, "no vector rows were moved; memory.db went from 2.0 MiB to 1.0 MiB");
        let said = report(Lang::Es, Compacted::default(), 2_097_152, 1_048_576);
        assert_eq!(said, "no se movió ninguna fila de vectores; memory.db pasó de 2,0 MiB a 1,0 MiB");
    }
}
