//! Reads the transcripts of Claude Code: one JSON object per line, written
//! by the client as the session goes. The format is the client's own and
//! changes between its versions, so a response line this reader cannot
//! make out is counted, with the version that wrote it, never guessed at.

use serde_json::Value;

use super::Tokens;

/// The file a chunk of lines comes from: its session and, for a file of a
/// subagent, the subagent.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub session_id: &'a str,
    pub subagent_id: Option<&'a str>,
}

/// What a chunk of lines holds.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Read {
    pub responses: Vec<Response>,
    pub calls: Vec<ClawgCall>,
    pub results: Vec<CallResult>,
    pub unread: Vec<Unread>,
}

/// One answer of the model, as many lines as it took counted once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub response_id: String,
    pub at_ms: i64,
    pub model: String,
    pub session_id: String,
    pub subagent_id: Option<String>,
    pub client_version: Option<String>,
    pub tokens: Tokens,
    /// The request the client made for it, which its telemetry names too.
    pub request_id: Option<String>,
    /// The folder the session ran in, to find its project; never stored.
    pub cwd: Option<String>,
}

/// A call of one of clawg's own tools: its name and how big its request
/// was, never what it asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClawgCall {
    pub call_id: String,
    pub tool: String,
    pub at_ms: i64,
    pub session_id: String,
    pub request_chars: u64,
    pub cwd: Option<String>,
}

/// How big the answer to a tool call was, for whichever call it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallResult {
    pub call_id: String,
    pub response_chars: u64,
}

/// A response line this reader could not make out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    /// The line's own id, or where it starts in its file.
    pub line_id: String,
    pub client_version: String,
    pub at_ms: Option<i64>,
}

/// The prefixes Claude Code gives the tools of clawg's MCP server, by
/// profile.
const CLAWG_TOOL_PREFIXES: [&str; 2] = ["mcp__clawg__", "mcp__clawg-dev__"];

/// What the client names the messages it makes up itself, which no model
/// answered.
const SYNTHETIC_MODEL: &str = "<synthetic>";

const ASSISTANT: &str = "assistant";
const USER: &str = "user";
const TOOL_USE: &str = "tool_use";
const TOOL_RESULT: &str = "tool_result";

/// Reads `text`, whole lines that start at byte `offset` of the file of
/// `source`.
pub fn read(text: &str, source: Source<'_>, offset: u64) -> Read {
    let mut read = Read::default();
    let mut starts_at = offset;
    for line in text.split_inclusive('\n') {
        let line_offset = starts_at;
        starts_at += line.len() as u64;
        if line.trim().is_empty() {
            continue;
        }
        let at = LineAt { source, offset: line_offset };
        match serde_json::from_str::<Value>(line) {
            Ok(value) => read_line(&value, at, &mut read),
            Err(_) => read.unread.push(at.unread(None, None)),
        }
    }
    read
}

/// Where a line is: its file and the byte it starts at.
#[derive(Clone, Copy)]
struct LineAt<'a> {
    source: Source<'a>,
    offset: u64,
}

impl LineAt<'_> {
    fn unread(self, line: Option<&Value>, at_ms: Option<i64>) -> Unread {
        let field = |name: &str| {
            line.and_then(|l| l.get(name)).and_then(Value::as_str)
        };
        let line_id = field("uuid")
            .and_then(super::plain_id)
            .map_or_else(|| self.fallback_id(), str::to_string);
        let version = field("version").and_then(super::plain_id);
        Unread {
            line_id,
            client_version: version.unwrap_or(super::UNKNOWN).to_string(),
            at_ms,
        }
    }

    fn fallback_id(self) -> String {
        let source = self.source;
        let file = source.subagent_id.unwrap_or(source.session_id);
        format!("{}@{file}@{}", source.session_id, self.offset)
    }
}

fn read_line(line: &Value, at: LineAt<'_>, read: &mut Read) {
    match line.get("type").and_then(Value::as_str) {
        Some(ASSISTANT) => read_assistant(line, at, read),
        Some(USER) => read.results.extend(results_of(line)),
        _ => {}
    }
}

fn read_assistant(line: &Value, at: LineAt<'_>, read: &mut Read) {
    let timestamp = line.get("timestamp").and_then(Value::as_str);
    let at_ms = timestamp.and_then(ms_of);
    let message = line.get("message");
    let model = message.and_then(|m| m.get("model")).and_then(Value::as_str);
    if model == Some(SYNTHETIC_MODEL) {
        return;
    }
    let Some(response) = response_of(line, at.source, at_ms) else {
        read.unread.push(at.unread(Some(line), at_ms));
        return;
    };
    read.calls.extend(calls_of(line, &response));
    let id = &response.response_id;
    match read.responses.iter_mut().find(|r| &r.response_id == id) {
        Some(earlier) => *earlier = response,
        None => read.responses.push(response),
    }
}

fn response_of(
    line: &Value,
    source: Source<'_>,
    at_ms: Option<i64>,
) -> Option<Response> {
    let message = line.get("message")?;
    let usage = message.get("usage").filter(|u| u.is_object())?;
    let session_id = id_in(line, "sessionId").unwrap_or(source.session_id);
    let side_chain = line.get("isSidechain").and_then(Value::as_bool);
    let subagent_id = match (source.subagent_id, side_chain) {
        (Some(id), _) => Some(id.to_string()),
        (None, Some(true)) => Some(super::UNKNOWN.to_string()),
        (None, _) => None,
    };
    Some(Response {
        response_id: id_in(message, "id")?.to_string(),
        at_ms: at_ms?,
        model: id_in(message, "model")?.to_string(),
        session_id: super::plain_id(session_id)?.to_string(),
        subagent_id,
        client_version: id_in(line, "version").map(str::to_string),
        tokens: tokens_of(usage),
        request_id: id_in(line, "requestId").map(str::to_string),
        cwd: line.get("cwd").and_then(Value::as_str).map(str::to_string),
    })
}

fn id_in<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name).and_then(Value::as_str).and_then(super::plain_id)
}

fn tokens_of(usage: &Value) -> Tokens {
    let count = |name: &str| usage.get(name).and_then(Value::as_u64);
    Tokens {
        input: count("input_tokens"),
        output: count("output_tokens"),
        cache_read: count("cache_read_input_tokens"),
        cache_write: count("cache_creation_input_tokens"),
        reasoning: None,
    }
}

fn content_of(line: &Value) -> &[Value] {
    line.get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn calls_of(line: &Value, response: &Response) -> Vec<ClawgCall> {
    let blocks = content_of(line).iter();
    let tool_uses = blocks.filter(|b| kind_of(b) == Some(TOOL_USE));
    tool_uses
        .filter_map(|block| {
            let name = block.get("name").and_then(Value::as_str)?;
            let tool = clawg_tool(name)?;
            let call_id = block.get("id").and_then(Value::as_str)?;
            let input = block.get("input").map(Value::to_string);
            Some(ClawgCall {
                call_id: super::plain_id(call_id)?.to_string(),
                tool,
                at_ms: response.at_ms,
                session_id: response.session_id.clone(),
                request_chars: chars(input.as_deref().unwrap_or_default()),
                cwd: response.cwd.clone(),
            })
        })
        .collect()
}

/// The tool of clawg `name` calls, or `None` for any other tool. A name
/// that is not a plain id is kept as [`super::UNKNOWN`].
fn clawg_tool(name: &str) -> Option<String> {
    let tool = CLAWG_TOOL_PREFIXES
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))?;
    let is_name = !tool.is_empty()
        && tool.len() <= super::MAX_ID_LEN
        && tool.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    Some(if is_name { tool } else { super::UNKNOWN }.to_string())
}

fn results_of(line: &Value) -> Vec<CallResult> {
    let blocks = content_of(line).iter();
    let results = blocks.filter(|b| kind_of(b) == Some(TOOL_RESULT));
    results
        .filter_map(|block| {
            let call_id = block.get("tool_use_id").and_then(Value::as_str)?;
            Some(CallResult {
                call_id: super::plain_id(call_id)?.to_string(),
                response_chars: result_chars(block.get("content")),
            })
        })
        .collect()
}

/// The characters of a tool's answer: its text, or the JSON of what is not
/// text.
fn result_chars(content: Option<&Value>) -> u64 {
    match content {
        None | Some(Value::Null) => 0,
        Some(Value::String(text)) => chars(text),
        Some(Value::Array(parts)) => parts.iter().map(part_chars).sum(),
        Some(other) => chars(&other.to_string()),
    }
}

fn part_chars(part: &Value) -> u64 {
    match part.get("text").and_then(Value::as_str) {
        Some(text) => chars(text),
        None => chars(&part.to_string()),
    }
}

fn kind_of(block: &Value) -> Option<&str> {
    block.get("type").and_then(Value::as_str)
}

fn chars(text: &str) -> u64 {
    text.chars().count() as u64
}

/// An RFC 3339 time in milliseconds since the epoch.
pub fn ms_of(raw: &str) -> Option<i64> {
    use time::format_description::well_known::Rfc3339;
    let at = time::OffsetDateTime::parse(raw, &Rfc3339).ok()?;
    i64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const SOURCE: Source<'static> =
        Source { session_id: "sess-1", subagent_id: None };

    fn usage() -> Value {
        json!({
            "input_tokens": 4,
            "output_tokens": 120,
            "cache_read_input_tokens": 9000,
            "cache_creation_input_tokens": 300
        })
    }

    fn assistant(id: &str, content: Value, usage: Value) -> Value {
        json!({
            "type": "assistant",
            "uuid": format!("line-{id}"),
            "sessionId": "sess-1",
            "version": "2.1.330",
            "cwd": "/work/app",
            "timestamp": "2026-12-03T10:00:00.250Z",
            "message": {
                "id": id,
                "model": "claude-opus-4-5",
                "role": "assistant",
                "content": content,
                "usage": usage
            }
        })
    }

    fn lines(values: &[Value]) -> String {
        values.iter().map(|v| format!("{v}\n")).collect()
    }

    fn text(words: &str) -> Value {
        json!([{ "type": "text", "text": words }])
    }

    #[test]
    fn one_message_is_one_response() {
        let first = assistant("msg_1", text("thinking"), usage());
        let tool = json!([{ "type": "tool_use", "id": "toolu_1",
                            "name": "Read", "input": {} }]);
        let second = assistant("msg_1", tool, usage());

        let read = read(&lines(&[first, second]), SOURCE, 0);

        assert_eq!(read.responses.len(), 1, "{read:?}");
        let response = &read.responses[0];
        assert_eq!(response.response_id, "msg_1");
        assert_eq!(response.model, "claude-opus-4-5");
        assert_eq!(response.at_ms, 1_796_292_000_250);
        assert_eq!(response.client_version.as_deref(), Some("2.1.330"));
        assert_eq!(response.tokens.output, Some(120));
        assert_eq!(response.cwd.as_deref(), Some("/work/app"));
    }

    #[test]
    fn a_response_keeps_its_request_id() {
        let mut line = assistant("msg_9", text("hi"), usage());
        line["requestId"] = json!("req_011ChrtWFxARC9ostG1tHchR");
        let mut odd = assistant("msg_10", text("hi"), usage());
        odd["requestId"] = json!("two words");

        let read = read(&lines(&[line, odd]), SOURCE, 0);

        let ids: Vec<Option<&str>> =
            read.responses.iter().map(|r| r.request_id.as_deref()).collect();
        assert_eq!(ids, [Some("req_011ChrtWFxARC9ostG1tHchR"), None]);
    }

    #[test]
    fn a_subagent_response_is_marked() {
        let mut line = assistant("msg_2", text("done"), usage());
        line["isSidechain"] = json!(true);
        let main = read(&lines(&[line.clone()]), SOURCE, 0);
        assert_eq!(
            main.responses[0].subagent_id.as_deref(),
            Some(super::super::UNKNOWN),
            "a side chain in the session's own file"
        );

        let source =
            Source { session_id: "sess-1", subagent_id: Some("agent-a1") };
        let of_file = read(&lines(&[line]), source, 0);
        assert_eq!(
            of_file.responses[0].subagent_id.as_deref(),
            Some("agent-a1")
        );
    }

    #[test]
    fn a_missing_count_is_unknown() {
        let mut counts = usage();
        counts.as_object_mut().unwrap().remove("cache_read_input_tokens");
        let line = assistant("msg_3", text("hi"), counts);

        let tokens = read(&lines(&[line]), SOURCE, 0).responses[0].tokens;

        assert_eq!(tokens.cache_read, None);
        assert_eq!(tokens.input, Some(4));
        assert_eq!(tokens.cache_write, Some(300));
        assert_eq!(tokens.reasoning, None, "Claude Code does not say it");
    }

    #[test]
    fn an_unread_response_is_counted_by_client_version() {
        let mut no_usage = assistant("msg_4", text("hi"), usage());
        no_usage["message"].as_object_mut().unwrap().remove("usage");
        let mut odd = assistant("msg_5", text("hi"), usage());
        odd["message"]["usage"] = json!("many");
        odd["version"] = json!("9.0.0");
        let user = json!({ "type": "user", "message": { "content": "hi" } });
        let text = format!("{}not json\n", lines(&[no_usage, odd, user]));

        let read = read(&text, SOURCE, 1000);

        assert!(read.responses.is_empty(), "{read:?}");
        let versions: Vec<&str> =
            read.unread.iter().map(|u| u.client_version.as_str()).collect();
        assert_eq!(versions, ["2.1.330", "9.0.0", super::super::UNKNOWN]);
        assert_eq!(read.unread[0].line_id, "line-msg_4");
        assert!(
            read.unread[2].line_id.starts_with("sess-1@"),
            "a line without an id is named by where it starts: {read:?}"
        );
    }

    #[test]
    fn a_synthetic_message_is_no_response() {
        let mut line = assistant("msg_6", text("error"), usage());
        line["message"]["model"] = json!("<synthetic>");

        let read = read(&lines(&[line]), SOURCE, 0);

        assert_eq!(read, Read::default());
    }

    #[test]
    fn a_clawg_call_keeps_its_tool() {
        let calls = json!([
            { "type": "tool_use", "id": "toolu_a",
              "name": "mcp__clawg__search_memory", "input": {} },
            { "type": "tool_use", "id": "toolu_b",
              "name": "mcp__clawg-dev__save_memory", "input": {} },
            { "type": "tool_use", "id": "toolu_c",
              "name": "Bash", "input": {} }
        ]);
        let line = assistant("msg_7", calls, usage());

        let read = read(&lines(&[line]), SOURCE, 0);

        let tools: Vec<&str> =
            read.calls.iter().map(|c| c.tool.as_str()).collect();
        assert_eq!(tools, ["search_memory", "save_memory"]);
        assert_eq!(read.calls[0].call_id, "toolu_a");
        assert_eq!(read.calls[0].session_id, "sess-1");
    }

    #[test]
    fn a_clawg_call_keeps_sizes_and_no_text() {
        let secret = "the deploy key is hunter2";
        let call = json!([{ "type": "tool_use", "id": "toolu_d",
                            "name": "mcp__clawg__search_memory",
                            "input": { "query": secret } }]);
        let asked = assistant("msg_8", call, usage());
        let answer = json!({
            "type": "user",
            "timestamp": "2026-12-03T10:00:01Z",
            "message": { "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "toolu_d",
                  "content": [{ "type": "text", "text": "ñandú found" }] }
            ]}
        });

        let read = read(&lines(&[asked, answer]), SOURCE, 0);

        let request = json!({ "query": secret }).to_string();
        assert_eq!(
            read.calls[0].request_chars,
            request.chars().count() as u64
        );
        assert_eq!(
            read.results,
            [CallResult { call_id: "toolu_d".into(), response_chars: 11 }]
        );
        let kept = format!("{:?} {:?}", read.calls, read.results);
        assert!(!kept.contains("hunter2"), "{kept}");
        assert!(!kept.contains("found"), "{kept}");
    }
}
