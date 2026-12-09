//! The usage record: which model each agent ran, with how many tokens, in
//! `usage.db`, beside the memory store and never in it.
//!
//! Only ids, counts, sizes and times are kept: never a text, a path, a
//! folder or a user name.

pub mod claude_code;
pub mod otlp;
pub mod projects;
pub mod report;
pub mod store;

/// The agent the transcripts of Claude Code are recorded under.
pub const CLAUDE_CODE: &str = "claude-code";

/// What stands for a client version or a tool that is not a plain id.
pub const UNKNOWN: &str = "unknown";

/// The longest id kept: a session, a response, a model, a version.
pub const MAX_ID_LEN: usize = 128;

/// The tokens of one response, each kind `None` when the client did not
/// say it: an unknown count is never a zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_write: Option<u64>,
    pub reasoning: Option<u64>,
}

/// `raw` when it is 1 to [`MAX_ID_LEN`] visible ASCII characters without
/// a path separator, so that what is kept is an id and never a text.
pub fn plain_id(raw: &str) -> Option<&str> {
    let is_id = !raw.is_empty()
        && raw.len() <= MAX_ID_LEN
        && raw.bytes().all(|b| b.is_ascii_graphic() && b != b'/' && b != b'\\');
    is_id.then_some(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_short_visible_ascii_without_a_separator() {
        assert_eq!(plain_id("msg_01AbC"), Some("msg_01AbC"));
        assert_eq!(plain_id(""), None);
        assert_eq!(plain_id("two words"), None);
        assert_eq!(plain_id("/home/someone"), None);
        assert_eq!(plain_id("C:\\work"), None);
        assert_eq!(plain_id(&"x".repeat(MAX_ID_LEN + 1)), None);
    }
}
