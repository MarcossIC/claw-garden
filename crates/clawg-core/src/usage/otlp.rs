//! Reads the requests to a model out of the logs Claude Code sends over
//! OpenTelemetry (OTLP `http/json`): one `claude_code.api_request` event per
//! request, with its tokens and what it cost.
//!
//! Every record carries who the user is (`user.email`, `user.account_uuid`,
//! `organization.id`) and other events carry what was said; nothing of that
//! leaves this module. Only the attributes [`ApiRequest`] names are read.

use serde_json::Value;

use super::claude_code::ms_of;
use super::Tokens;

/// The body every `api_request` record carries, and its `event.name`.
const EVENT_BODY: &str = "claude_code.api_request";
const EVENT_NAME: &str = "api_request";

/// One request of the client to a model, as its telemetry reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiRequest {
    pub request_id: String,
    pub session_id: String,
    pub at_ms: i64,
    pub model: String,
    pub query_source: Option<String>,
    pub tokens: Tokens,
    pub cost_usd_micros: Option<u64>,
}

#[derive(Debug, thiserror::Error)]
#[error("the body is not OTLP JSON logs: {0}")]
pub struct NotLogs(String);

/// The `api_request` events of an OTLP JSON logs body. A record of another
/// event, or one without a request id, a session, a model or a time, is
/// left out; a body that is not JSON logs at all, or one whose lists of
/// records are something else, is an error.
pub fn api_requests(body: &[u8]) -> Result<Vec<ApiRequest>, NotLogs> {
    let value: Value =
        serde_json::from_slice(body).map_err(|e| NotLogs(e.to_string()))?;
    if !value.is_object() {
        return Err(NotLogs("not a JSON object".into()));
    }
    let mut requests = Vec::new();
    for resource in container(&value, "resourceLogs")? {
        for scope in container(resource, "scopeLogs")? {
            let records = container(scope, "logRecords")?;
            requests.extend(records.iter().filter_map(api_request));
        }
    }
    Ok(requests)
}

/// The list `parent` has under `key`: empty when it is missing or `null`,
/// as OTLP JSON leaves out an empty list, and an error when it is anything
/// else, whose records would be lost as if there were none.
fn container<'a>(parent: &'a Value, key: &str) -> Result<&'a [Value], NotLogs> {
    match parent.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(NotLogs(format!("{key} is not a list"))),
    }
}

fn list(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn api_request(record: &Value) -> Option<ApiRequest> {
    let attrs = Attributes(list(record.get("attributes")));
    let body = record.get("body").and_then(|b| b.get("stringValue"));
    let is_request = body.and_then(Value::as_str) == Some(EVENT_BODY)
        || attrs.text("event.name") == Some(EVENT_NAME);
    if !is_request {
        return None;
    }
    let at_ms = attrs.text("event.timestamp").and_then(ms_of).or_else(|| {
        let nanos = integer(record.get("timeUnixNano"))?;
        i64::try_from(nanos / 1_000_000).ok()
    })?;
    Some(ApiRequest {
        request_id: attrs.id("request_id")?,
        session_id: attrs.id("session.id")?,
        at_ms,
        model: attrs.id("model")?,
        query_source: attrs.id("query_source"),
        tokens: Tokens {
            input: attrs.count("input_tokens"),
            output: attrs.count("output_tokens"),
            cache_read: attrs.count("cache_read_tokens"),
            cache_write: attrs.count("cache_creation_tokens"),
            reasoning: None,
        },
        cost_usd_micros: attrs.count("cost_usd_micros").or_else(|| {
            let usd = attrs.number("cost_usd")?;
            (usd.is_finite() && usd >= 0.0)
                .then(|| (usd * 1_000_000.0).round() as u64)
        }),
    })
}

/// The `attributes` of a record: a list of `{ key, value }`, each value an
/// OTLP `AnyValue`.
struct Attributes<'a>(&'a [Value]);

impl Attributes<'_> {
    fn value(&self, key: &str) -> Option<&Value> {
        let pair = self.0.iter().find(|a| {
            a.get("key").and_then(Value::as_str) == Some(key)
        })?;
        pair.get("value")
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.value(key)?.get("stringValue")?.as_str()
    }

    fn id(&self, key: &str) -> Option<String> {
        self.text(key).and_then(super::plain_id).map(str::to_string)
    }

    fn count(&self, key: &str) -> Option<u64> {
        integer(self.value(key)?.get("intValue"))
    }

    fn number(&self, key: &str) -> Option<f64> {
        let value = self.value(key)?;
        let double = value.get("doubleValue");
        match double {
            Some(Value::Number(n)) => n.as_f64(),
            Some(Value::String(s)) => s.parse().ok(),
            _ => integer(value.get("intValue")).map(|n| n as f64),
        }
    }
}

/// An OTLP JSON integer, which the protocol writes as a string and some
/// exporters as a number.
fn integer(value: Option<&Value>) -> Option<u64> {
    match value? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn text(key: &str, value: &str) -> Value {
        json!({ "key": key, "value": { "stringValue": value } })
    }

    fn int(key: &str, value: Value) -> Value {
        json!({ "key": key, "value": { "intValue": value } })
    }

    /// What every record of Claude Code 2.1.341 carries before its own
    /// attributes.
    fn common(event: &str) -> Vec<Value> {
        vec![
            text("user.id", "a1b2c3"),
            text("session.id", "1421ed18-ea24-4a41-b7c8-06be4bf6b064"),
            text("organization.id", "org-0000"),
            text("user.email", "someone@example.com"),
            text("user.account_uuid", "acct-0000"),
            text("user.account_id", "user_0000"),
            text("anthropic.plan", "max"),
            text("terminal.type", "mintty"),
            text("event.name", event),
            text("event.timestamp", "2026-12-09T21:48:55.254Z"),
            int("event.sequence", json!(7)),
        ]
    }

    fn api_request_record() -> Value {
        let mut attributes = common("api_request");
        attributes.extend([
            text("prompt.id", "6e31440e-c219-438d-a681-83b72087f01d"),
            text("model", "claude-haiku-5-5"),
            int("input_tokens", json!(2)),
            int("output_tokens", json!(4)),
            int("cache_read_tokens", json!(28_971)),
            int("cache_creation_tokens", json!(0)),
            json!({ "key": "cost_usd",
                    "value": { "doubleValue": 0.00029191 } }),
            int("cost_usd_micros", json!(292)),
            int("duration_ms", json!(951)),
            text("request_id", "req_011ChrtWFxARC9ostG1tHchR"),
            text("query_source", "sdk"),
        ]);
        json!({
            "timeUnixNano": "1796852935254000000",
            "body": { "stringValue": "claude_code.api_request" },
            "attributes": attributes
        })
    }

    fn body(records: Vec<Value>) -> Vec<u8> {
        json!({
            "resourceLogs": [{
                "resource": { "attributes": [text("service.name", "claude-code")] },
                "scopeLogs": [{
                    "scope": { "name": "com.anthropic.claude_code.events" },
                    "logRecords": records
                }]
            }]
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn an_api_request_keeps_only_the_usage() {
        let read = api_requests(&body(vec![api_request_record()])).unwrap();

        let expected = ApiRequest {
            request_id: "req_011ChrtWFxARC9ostG1tHchR".into(),
            session_id: "1421ed18-ea24-4a41-b7c8-06be4bf6b064".into(),
            at_ms: 1_796_852_935_254,
            model: "claude-haiku-5-5".into(),
            query_source: Some("sdk".into()),
            tokens: Tokens {
                input: Some(2),
                output: Some(4),
                cache_read: Some(28_971),
                cache_write: Some(0),
                reasoning: None,
            },
            cost_usd_micros: Some(292),
        };
        assert_eq!(read, [expected]);
        let kept = format!("{read:?}");
        for secret in ["someone@example.com", "acct-0000", "org-0000", "a1b2c3", "max"] {
            assert!(!kept.contains(secret), "{secret} in {kept}");
        }
    }

    #[test]
    fn other_events_are_ignored() {
        let mut prompt = common("user_prompt");
        prompt.push(text("prompt", "the deploy key is hunter2"));
        let prompt = json!({
            "body": { "stringValue": "claude_code.user_prompt" },
            "attributes": prompt
        });
        let mut response = common("assistant_response");
        response.push(text("request_id", "req_other"));
        response.push(text("model", "claude-haiku-5-5"));
        let response = json!({
            "body": { "stringValue": "claude_code.assistant_response" },
            "attributes": response
        });

        let read =
            api_requests(&body(vec![prompt, api_request_record(), response]))
                .unwrap();

        let ids: Vec<&str> = read.iter().map(|r| r.request_id.as_str()).collect();
        assert_eq!(ids, ["req_011ChrtWFxARC9ostG1tHchR"]);
    }

    #[test]
    fn integers_written_as_text_are_read() {
        let mut record = api_request_record();
        let attributes = record["attributes"].as_array_mut().unwrap();
        attributes.retain(|a| a["key"] != "cost_usd_micros");
        for a in attributes.iter_mut() {
            if a["key"] == "output_tokens" {
                a["value"]["intValue"] = json!("4");
            }
        }

        let read = api_requests(&body(vec![record])).unwrap();

        assert_eq!(read[0].tokens.output, Some(4));
        assert_eq!(read[0].cost_usd_micros, Some(292), "from cost_usd");
    }

    #[test]
    fn a_request_without_its_id_is_left_out() {
        let mut record = api_request_record();
        let attributes = record["attributes"].as_array_mut().unwrap();
        attributes.retain(|a| a["key"] != "request_id");

        assert!(api_requests(&body(vec![record])).unwrap().is_empty());
    }

    #[test]
    fn a_missing_count_is_unknown() {
        let mut record = api_request_record();
        let attributes = record["attributes"].as_array_mut().unwrap();
        attributes.retain(|a| {
            !["cache_creation_tokens", "cost_usd", "cost_usd_micros"]
                .contains(&a["key"].as_str().unwrap())
        });

        let read = api_requests(&body(vec![record])).unwrap();

        assert_eq!(read[0].tokens.cache_write, None);
        assert_eq!(read[0].cost_usd_micros, None);
    }

    #[test]
    fn a_body_that_is_not_logs_is_refused() {
        assert!(api_requests(b"not json").is_err());
        assert!(api_requests(b"[1, 2]").is_err());
        assert!(api_requests(b"{}").unwrap().is_empty());
    }

    #[test]
    fn a_container_of_another_type_is_refused() {
        for (body, named) in [
            (json!({ "resourceLogs": {} }), "resourceLogs"),
            (json!({ "resourceLogs": [{ "scopeLogs": "x" }] }), "scopeLogs"),
            (
                json!({ "resourceLogs": [{ "scopeLogs": [
                    { "logRecords": [api_request_record()] },
                    { "logRecords": 7 }
                ] }] }),
                "logRecords",
            ),
        ] {
            let refused = api_requests(body.to_string().as_bytes());
            let said = refused.unwrap_err().to_string();
            assert!(said.contains(named), "{said}");
        }
        for empty in [
            json!({ "resourceLogs": [] }),
            json!({ "resourceLogs": null }),
            json!({ "resourceLogs": [{}] }),
            json!({ "resourceLogs": [{ "scopeLogs": [{}] }] }),
        ] {
            let read = api_requests(empty.to_string().as_bytes());
            assert!(read.unwrap().is_empty(), "{empty}");
        }
    }
}
