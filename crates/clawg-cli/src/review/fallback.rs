//! Which model a review falls back to when Cursor says a usage limit was
//! reached. Cursor counts its own models (Grok and Composer) apart from the
//! rest, so a run at one group's limit goes on with a model of the other.
//!
//! Everything here is pure: the group of a model id, its fallback, whether
//! a text is the limit, and the sentence that says the review moved on.

use clawg_core::preferences::Lang;

use super::prefs::DEFAULT_MODEL;

/// The fallback for a model outside Cursor's own group.
pub const CURSOR_FALLBACK: &str = "grok-4.7-high";

/// The words of a model id, between its hyphens, that make it Cursor's.
const CURSOR_WORDS: [&str; 2] = ["grok", "composer"];

/// What Cursor says, in any case, when a group's limit is reached.
const USAGE_LIMIT: &str = "usage limit";

/// The two groups Cursor counts usage in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// Cursor's own models.
    Cursor,
    /// Every other model, `auto` among them.
    Other,
}

/// The group of `model`, read from the words of its id.
pub fn group(model: &str) -> Group {
    let is_cursor_model = model
        .to_ascii_lowercase()
        .split('-')
        .any(|word| CURSOR_WORDS.contains(&word));
    if is_cursor_model {
        Group::Cursor
    } else {
        Group::Other
    }
}

/// The model of the other group that a run of `model` falls back to.
pub fn fallback(model: &str) -> &'static str {
    match group(model) {
        Group::Cursor => DEFAULT_MODEL,
        Group::Other => CURSOR_FALLBACK,
    }
}

/// Whether `text` says that a usage limit was reached.
pub fn is_usage_limit(text: &str) -> bool {
    text.to_ascii_lowercase().contains(USAGE_LIMIT)
}

/// The line on stderr when `spent` is at its limit and `used` runs instead.
pub fn falling_back(lang: Lang, spent: &str, used: &str) -> String {
    match lang {
        Lang::En => format!(
            "{spent} reached Cursor's usage limit; \
             the review runs again with {used}"
        ),
        Lang::Es => format!(
            "{spent} llegó al límite de uso de Cursor; \
             la revisión corre otra vez con {used}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grok_and_composer_are_one_group() {
        for model in [
            "grok-4.7-high",
            "composer-2.5",
            "cursor-grok-4.5-high-fast",
            "Composer-2",
        ] {
            assert_eq!(group(model), Group::Cursor, "{model}");
        }
    }

    #[test]
    fn any_other_model_is_the_other_group() {
        for model in [
            "auto",
            "gpt-5.3-codex-high",
            "gemini-4-carbon-high",
            "grokking-1",
            "decomposer-1",
        ] {
            assert_eq!(group(model), Group::Other, "{model}");
        }
    }

    #[test]
    fn an_external_model_falls_back_to_grok() {
        assert_eq!(fallback("gemini-4-carbon-high"), "grok-4.7-high");
        assert_eq!(fallback("auto"), "grok-4.7-high");
        assert_eq!(fallback(DEFAULT_MODEL), "grok-4.7-high");
    }

    #[test]
    fn a_cursor_model_falls_back_to_the_default() {
        assert_eq!(fallback("grok-4.7-high"), "gpt-5.3-codex-high");
        assert_eq!(fallback("composer-2.5"), "gpt-5.3-codex-high");
    }

    #[test]
    fn only_the_usage_limit_is_read_as_one() {
        let said = "ActionRequiredError: Your team has reached its \
                    usage limit";
        assert!(is_usage_limit(said));
        assert!(is_usage_limit("USAGE LIMIT reached"));
        assert!(!is_usage_limit("the model refused"));
        assert!(!is_usage_limit("not logged in"));
        assert!(!is_usage_limit("rate limit, try again"));
    }

    #[test]
    fn the_fallback_line_names_both_models_in_both_languages() {
        for lang in [Lang::En, Lang::Es] {
            let line = falling_back(lang, "gemini-4-carbon-high", "grok");
            assert!(line.starts_with("gemini-4-carbon-high "), "{line}");
            assert!(line.ends_with(" grok"), "{line}");
        }
    }
}
