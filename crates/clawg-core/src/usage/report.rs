//! What `clawg usage` prints: the responses, their tokens by kind, the
//! active time and the calls of clawg's tools, summed by a group.
//!
//! Active time is read, not stored: two answers of a session at most
//! [`ACTIVE_GAP_MS`] apart count the time between them, a longer gap counts
//! nothing, and two sessions at once count their shared time once.
//!
//! The cost comes from the client's telemetry: a response of a transcript
//! takes the cost of the request it answered, and a request no transcript
//! line answered, as one made outside the conversation, counts as a response
//! of its own.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use super::store::{
    ApiRequestRow, CallRow, ResponseRequest, ResponseRow, UnreadCount,
};

/// The longest gap between two answers of a session that still counts as
/// active time.
pub const ACTIVE_GAP_MS: i64 = 5 * 60_000;

/// How many characters make a token in the estimate of a tool call's size.
pub const CHARS_PER_TOKEN: u64 = 4;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;
const DAYS_PER_WEEK: i64 = 7;
/// 1970-01-01, day 0, was a Thursday: day 0 is three days after a Monday.
const EPOCH_WEEKDAY: i64 = 3;
const WEEKDAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// What the rows are summed by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// The local date.
    Day,
    /// The hour of the local day, across every day.
    Hour,
    /// The day of the week, across every week.
    Weekday,
    Model,
    Agent,
    Project,
    Machine,
    Session,
}

impl By {
    pub fn as_str(self) -> &'static str {
        match self {
            By::Day => "day",
            By::Hour => "hour",
            By::Weekday => "weekday",
            By::Model => "model",
            By::Agent => "agent",
            By::Project => "project",
            By::Machine => "machine",
            By::Session => "session",
        }
    }

    fn is_time(self) -> bool {
        matches!(self, By::Day | By::Hour | By::Weekday)
    }
}

/// The sum of one kind of token: `None` when no response said it, and how
/// many responses did not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct TokenSum {
    pub sum: Option<u64>,
    pub unknown_responses: u64,
}

impl TokenSum {
    fn add(&mut self, count: Option<u64>) {
        match count {
            Some(n) => self.sum = Some(self.sum.unwrap_or(0) + n),
            None => self.unknown_responses += 1,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct TokenSums {
    pub input: TokenSum,
    pub output: TokenSum,
    pub cache_read: TokenSum,
    pub cache_write: TokenSum,
    pub reasoning: TokenSum,
}

/// The calls of clawg's tools: how many, and how big their requests and
/// answers were, in tokens estimated from their characters.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ClawgSum {
    pub calls: u64,
    pub estimated_request_tokens: u64,
    pub estimated_response_tokens: TokenSum,
    pub by_tool: BTreeMap<String, u64>,
}

impl ClawgSum {
    fn add(&mut self, call: &CallRow) {
        self.calls += 1;
        self.estimated_request_tokens += estimate(call.request_chars);
        let answered = call.response_chars.map(estimate);
        self.estimated_response_tokens.add(answered);
        *self.by_tool.entry(call.tool.clone()).or_default() += 1;
    }
}

fn estimate(chars: u64) -> u64 {
    chars.div_ceil(CHARS_PER_TOKEN)
}

/// The sums of one group.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Sums {
    pub responses: u64,
    pub subagent_responses: u64,
    pub tokens: TokenSums,
    pub active_ms: i64,
    pub clawg: ClawgSum,
    /// What the client estimated the responses cost, in millionths of a
    /// dollar; a response no request reported is unknown, never free.
    pub cost_usd_micros: TokenSum,
}

impl Sums {
    fn add(&mut self, row: &ResponseRow, cost_usd_micros: Option<u64>) {
        self.responses += 1;
        self.cost_usd_micros.add(cost_usd_micros);
        self.subagent_responses += u64::from(row.subagent_id.is_some());
        let (tokens, sums) = (&row.tokens, &mut self.tokens);
        sums.input.add(tokens.input);
        sums.output.add(tokens.output);
        sums.cache_read.add(tokens.cache_read);
        sums.cache_write.add(tokens.cache_write);
        sums.reasoning.add(tokens.reasoning);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Group {
    /// `null` for the rows without one, as a response without a project.
    pub key: Option<String>,
    #[serde(flatten)]
    pub sums: Sums,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnreadBody {
    pub agent: String,
    pub client_version: String,
    pub lines: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub by: &'static str,
    pub since_ms: Option<i64>,
    pub active_gap_minutes: i64,
    /// How the tokens of clawg's calls are estimated.
    pub clawg_tokens: &'static str,
    /// Where the cost comes from.
    pub cost: &'static str,
    pub total: Sums,
    pub groups: Vec<Group>,
    /// The response lines no reader made out, by the client version that
    /// wrote them.
    pub unread: Vec<UnreadBody>,
}

/// How [`Report::clawg_tokens`] says the estimate is made.
pub const CLAWG_ESTIMATE: &str = "estimated: characters / 4";

/// How [`Report::cost`] says where the cost comes from.
pub const COST_ESTIMATE: &str =
    "estimated by Claude Code's telemetry, approximate, in millionths of a dollar";

/// The requests the client's telemetry reported, and the request each
/// response of a transcript answered. Either may reach before the report's
/// window: a request and its response are seconds apart.
#[derive(Debug, Clone, Copy)]
pub struct Requests<'a> {
    pub requests: &'a [ApiRequestRow],
    pub links: &'a [ResponseRequest],
}

/// Sums `responses`, the requests of `telemetry` no response answered and
/// `calls` by `by`, every group and the total with its active time.
pub fn report(
    responses: &[ResponseRow],
    telemetry: Requests<'_>,
    calls: &[CallRow],
    unread: &[UnreadCount],
    by: By,
    since_ms: Option<i64>,
) -> Report {
    let (responses, costs) = with_requests(responses, telemetry, since_ms);
    let responses = &responses[..];
    let mut total = Sums::default();
    let mut groups: BTreeMap<Option<String>, Sums> = BTreeMap::new();
    for (row, cost) in responses.iter().zip(&costs) {
        total.add(row, *cost);
        groups.entry(response_key(row, by)).or_default().add(row, *cost);
    }
    for call in calls {
        total.clawg.add(call);
        if let Some(key) = call_key(call, by) {
            groups.entry(key).or_default().clawg.add(call);
        }
    }
    let spans = union(&session_spans(responses));
    total.active_ms = spans.iter().map(Span::len).sum();
    for (key, active_ms) in active_by(responses, &spans, by) {
        groups.entry(key).or_default().active_ms += active_ms;
    }
    Report {
        by: by.as_str(),
        since_ms,
        active_gap_minutes: ACTIVE_GAP_MS / 60_000,
        clawg_tokens: CLAWG_ESTIMATE,
        cost: COST_ESTIMATE,
        total,
        groups: groups
            .into_iter()
            .map(|(key, sums)| Group { key, sums })
            .collect(),
        unread: unread
            .iter()
            .map(|u| UnreadBody {
                agent: u.agent.clone(),
                client_version: u.client_version.clone(),
                lines: u.lines,
            })
            .collect(),
    }
}

/// `responses` with each request no response answered added as one, from
/// `since_ms` on, and the cost of each.
fn with_requests(
    responses: &[ResponseRow],
    telemetry: Requests<'_>,
    since_ms: Option<i64>,
) -> (Vec<ResponseRow>, Vec<Option<u64>>) {
    let by_id: HashMap<(&str, &str), &ApiRequestRow> = telemetry
        .requests
        .iter()
        .map(|r| ((&*r.agent, &*r.request_id), r))
        .collect();
    let request_of: HashMap<(&str, &str), &str> = telemetry
        .links
        .iter()
        .map(|l| ((&*l.agent, &*l.response_id), &*l.request_id))
        .collect();
    let answered: HashSet<(&str, &str)> = telemetry
        .links
        .iter()
        .map(|l| (&*l.agent, &*l.request_id))
        .collect();
    let mut costs: Vec<Option<u64>> = responses
        .iter()
        .map(|row| {
            let request = request_of.get(&(&*row.agent, &*row.response_id))?;
            by_id.get(&(&*row.agent, *request))?.cost_usd_micros
        })
        .collect();
    let mut project_of: HashMap<(&str, &str), &str> = HashMap::new();
    for row in responses {
        if let Some(project) = &row.project_id {
            project_of.entry((&*row.agent, &*row.session_id)).or_insert(project);
        }
    }
    let since = since_ms.unwrap_or(i64::MIN);
    let unanswered = telemetry.requests.iter().filter(|r| {
        r.at_ms >= since && !answered.contains(&(&*r.agent, &*r.request_id))
    });
    let mut all = responses.to_vec();
    for request in unanswered {
        let session = (&*request.agent, &*request.session_id);
        let project = request
            .project_id
            .clone()
            .or_else(|| project_of.get(&session).map(|p| p.to_string()));
        all.push(ResponseRow {
            agent: request.agent.clone(),
            response_id: request.request_id.clone(),
            at_ms: request.at_ms,
            utc_offset_s: request.utc_offset_s,
            model: request.model.clone(),
            project_id: project,
            session_id: request.session_id.clone(),
            subagent_id: None,
            machine_id: request.machine_id.clone(),
            client_version: None,
            tokens: request.tokens,
        });
        costs.push(request.cost_usd_micros);
    }
    (all, costs)
}

fn time_key(at_ms: i64, utc_offset_s: i64, by: By) -> String {
    let local_ms = at_ms + utc_offset_s * 1000;
    let day = local_ms.div_euclid(DAY_MS);
    match by {
        By::Hour => format!("{:02}", local_ms.rem_euclid(DAY_MS) / HOUR_MS),
        By::Weekday => {
            let index = (day + EPOCH_WEEKDAY).rem_euclid(DAYS_PER_WEEK);
            WEEKDAYS[index as usize].to_string()
        }
        _ => {
            let (y, m, d) =
                crate::memory::store::backup::civil_from_days(day);
            format!("{y:04}-{m:02}-{d:02}")
        }
    }
}

fn response_key(row: &ResponseRow, by: By) -> Option<String> {
    match by {
        By::Day | By::Hour | By::Weekday => {
            Some(time_key(row.at_ms, row.utc_offset_s, by))
        }
        By::Model => Some(row.model.clone()),
        By::Agent => Some(row.agent.clone()),
        By::Project => row.project_id.clone(),
        By::Machine => Some(row.machine_id.clone()),
        By::Session => Some(row.session_id.clone()),
    }
}

/// The group a call falls in; `None` when the grouping is one a call does
/// not have, as the model.
fn call_key(call: &CallRow, by: By) -> Option<Option<String>> {
    match by {
        By::Day | By::Hour | By::Weekday => {
            Some(Some(time_key(call.at_ms, call.utc_offset_s, by)))
        }
        By::Model => None,
        By::Agent => Some(Some(call.agent.clone())),
        By::Project => Some(call.project_id.clone()),
        By::Machine => Some(Some(call.machine_id.clone())),
        By::Session => Some(Some(call.session_id.clone())),
    }
}

/// A stretch of active time, with the time zone of where it began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Span {
    start_ms: i64,
    end_ms: i64,
    utc_offset_s: i64,
}

impl Span {
    fn len(&self) -> i64 {
        self.end_ms - self.start_ms
    }
}

type SessionOf<'a> = (&'a str, &'a str, &'a str);

/// The time between each two answers of a session at most
/// [`ACTIVE_GAP_MS`] apart.
fn session_spans<'a>(
    rows: impl IntoIterator<Item = &'a ResponseRow>,
) -> Vec<Span> {
    let mut by_session: HashMap<SessionOf<'a>, Vec<(i64, i64)>> =
        HashMap::new();
    for row in rows {
        let session = (&*row.machine_id, &*row.agent, &*row.session_id);
        let times = by_session.entry(session).or_default();
        times.push((row.at_ms, row.utc_offset_s));
    }
    let mut spans = Vec::new();
    for times in by_session.values_mut() {
        times.sort_unstable();
        let pairs = times.windows(2);
        let short = pairs.filter(|w| w[1].0 - w[0].0 <= ACTIVE_GAP_MS);
        spans.extend(short.map(|w| Span {
            start_ms: w[0].0,
            end_ms: w[1].0,
            utc_offset_s: w[0].1,
        }));
    }
    spans
}

/// `spans` with every overlap counted once.
fn union(spans: &[Span]) -> Vec<Span> {
    let mut sorted: Vec<Span> =
        spans.iter().copied().filter(|s| s.len() > 0).collect();
    sorted.sort_by_key(|s| (s.start_ms, s.end_ms));
    let mut merged: Vec<Span> = Vec::new();
    for span in sorted {
        match merged.last_mut() {
            Some(last) if span.start_ms <= last.end_ms => {
                last.end_ms = last.end_ms.max(span.end_ms);
            }
            _ => merged.push(span),
        }
    }
    merged
}

/// The active time of each group: for a time grouping, `spans` cut at
/// each local hour; for any other, the union of the group's own sessions.
fn active_by(
    responses: &[ResponseRow],
    spans: &[Span],
    by: By,
) -> BTreeMap<Option<String>, i64> {
    let mut active = BTreeMap::new();
    if by.is_time() {
        for span in spans {
            for (start, end) in hours_of(span) {
                let key = time_key(start, span.utc_offset_s, by);
                *active.entry(Some(key)).or_default() += end - start;
            }
        }
        return active;
    }
    let mut of_group: BTreeMap<Option<String>, Vec<&ResponseRow>> =
        BTreeMap::new();
    for row in responses {
        of_group.entry(response_key(row, by)).or_default().push(row);
    }
    for (key, rows) in of_group {
        let group = union(&session_spans(rows));
        active.insert(key, group.iter().map(Span::len).sum());
    }
    active
}

/// `span` cut where each local hour begins.
fn hours_of(span: &Span) -> Vec<(i64, i64)> {
    let offset_ms = span.utc_offset_s * 1000;
    let mut cuts = Vec::new();
    let mut start = span.start_ms;
    while start < span.end_ms {
        let local = start + offset_ms;
        let next_hour = (local.div_euclid(HOUR_MS) + 1) * HOUR_MS - offset_ms;
        let end = next_hour.min(span.end_ms);
        cuts.push((start, end));
        start = end;
    }
    cuts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::store::{ApiRequestRow, ResponseRequest};
    use crate::usage::{Tokens, CLAUDE_CODE};

    /// 2026-12-03T10:00:00Z, a Thursday.
    const AT: i64 = 1_796_292_000_000;
    const MINUTE: i64 = 60_000;

    fn response(session: &str, at_ms: i64) -> ResponseRow {
        ResponseRow {
            agent: CLAUDE_CODE.into(),
            response_id: format!("{session}-{at_ms}"),
            at_ms,
            utc_offset_s: 0,
            model: "claude-opus-4-5".into(),
            project_id: None,
            session_id: session.into(),
            subagent_id: None,
            machine_id: "m1".into(),
            client_version: None,
            tokens: Tokens {
                input: Some(1),
                output: Some(10),
                cache_read: Some(100),
                cache_write: Some(5),
                reasoning: None,
            },
        }
    }

    fn total_active(rows: &[ResponseRow]) -> i64 {
        report(rows, NONE, &[], &[], By::Session, None).total.active_ms
    }

    const NONE: Requests<'static> = Requests { requests: &[], links: &[] };

    fn request(id: &str, session: &str, at_ms: i64) -> ApiRequestRow {
        ApiRequestRow {
            agent: CLAUDE_CODE.into(),
            request_id: id.into(),
            at_ms,
            utc_offset_s: 0,
            session_id: session.into(),
            project_id: None,
            machine_id: "m1".into(),
            model: "claude-haiku-5-5".into(),
            query_source: Some("auxiliary".into()),
            tokens: Tokens {
                input: Some(2),
                output: Some(4),
                cache_read: Some(1000),
                cache_write: Some(0),
                reasoning: None,
            },
            cost_usd_micros: Some(300),
        }
    }

    fn link(response: &ResponseRow, request_id: &str) -> ResponseRequest {
        ResponseRequest {
            agent: response.agent.clone(),
            response_id: response.response_id.clone(),
            request_id: request_id.into(),
        }
    }

    #[test]
    fn a_request_seen_twice_counts_once_with_its_cost() {
        let answered = response("s", AT);
        let requests = [request("req_1", "s", AT)];
        let links = [link(&answered, "req_1")];
        let telemetry = Requests { requests: &requests, links: &links };

        let report = report(&[answered], telemetry, &[], &[], By::Model, None);

        assert_eq!(report.total.responses, 1);
        assert_eq!(report.total.tokens.cache_read.sum, Some(100), "the transcript's");
        assert_eq!(
            report.total.cost_usd_micros,
            TokenSum { sum: Some(300), unknown_responses: 0 }
        );
        assert_eq!(report.cost, COST_ESTIMATE);
    }

    #[test]
    fn a_request_without_a_transcript_line_counts() {
        let mut answered = response("s", AT);
        answered.project_id = Some("app".into());
        let requests = [request("req_aux", "s", AT + MINUTE)];
        let telemetry = Requests { requests: &requests, links: &[] };

        let report =
            report(&[answered], telemetry, &[], &[], By::Project, None);

        assert_eq!(report.total.responses, 2);
        assert_eq!(report.total.tokens.cache_read.sum, Some(1100));
        assert_eq!(
            report.total.cost_usd_micros,
            TokenSum { sum: Some(300), unknown_responses: 1 }
        );
        assert_eq!(report.total.active_ms, MINUTE);
        let groups: Vec<(Option<&str>, u64)> = report
            .groups
            .iter()
            .map(|g| (g.key.as_deref(), g.sums.responses))
            .collect();
        assert_eq!(groups, [(Some("app"), 2)], "its session's project");
    }

    #[test]
    fn a_request_before_the_window_is_left_out() {
        let answered = response("s", AT);
        let requests =
            [request("req_1", "s", AT - 1), request("req_old", "s", AT - 10 * MINUTE)];
        let links = [link(&answered, "req_1")];
        let telemetry = Requests { requests: &requests, links: &links };

        let report =
            report(&[answered], telemetry, &[], &[], By::Model, Some(AT));

        assert_eq!(report.total.responses, 1);
        assert_eq!(report.total.cost_usd_micros.sum, Some(300));
    }

    #[test]
    fn a_response_without_a_request_has_an_unknown_cost() {
        let rows = [response("s", AT), response("s", AT + MINUTE)];

        let report = report(&rows, NONE, &[], &[], By::Model, None);

        assert_eq!(
            report.total.cost_usd_micros,
            TokenSum { sum: None, unknown_responses: 2 }
        );
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["total"]["cost_usd_micros"]["sum"], serde_json::Value::Null);
    }

    #[test]
    fn a_short_gap_is_active() {
        let rows = [response("s", AT), response("s", AT + 5 * MINUTE)];
        assert_eq!(total_active(&rows), 5 * MINUTE);
    }

    #[test]
    fn a_long_gap_is_idle() {
        let rows = [
            response("s", AT),
            response("s", AT + 2 * MINUTE),
            response("s", AT + 8 * MINUTE),
        ];
        assert_eq!(total_active(&rows), 2 * MINUTE);
    }

    #[test]
    fn overlapping_sessions_count_once() {
        let rows = [
            response("a", AT),
            response("a", AT + 4 * MINUTE),
            response("b", AT + 2 * MINUTE),
            response("b", AT + 6 * MINUTE),
        ];

        let report = report(&rows, NONE, &[], &[], By::Session, None);

        assert_eq!(report.total.active_ms, 6 * MINUTE);
        let each: Vec<i64> =
            report.groups.iter().map(|g| g.sums.active_ms).collect();
        assert_eq!(each, [4 * MINUTE, 4 * MINUTE], "each session alone");
    }

    #[test]
    fn time_is_split_at_midnight() {
        let midnight_utc = AT + 14 * 60 * MINUTE;
        let mut late = response("s", midnight_utc - 2 * MINUTE);
        let mut early = response("s", midnight_utc + 3 * MINUTE);
        late.utc_offset_s = 0;
        early.utc_offset_s = 0;

        let report = report(&[late, early], NONE, &[], &[], By::Day, None);

        let days: Vec<(Option<&str>, i64)> = report
            .groups
            .iter()
            .map(|g| (g.key.as_deref(), g.sums.active_ms))
            .collect();
        assert_eq!(
            days,
            [(Some("2026-12-03"), 2 * MINUTE), (Some("2026-12-04"), 3 * MINUTE)]
        );
    }

    #[test]
    fn time_is_split_at_the_local_midnight() {
        let offset_s = -3 * 3600;
        let local_midnight = AT + 14 * 60 * MINUTE - offset_s * 1000;
        let mut late = response("s", local_midnight - 2 * MINUTE);
        let mut early = response("s", local_midnight + 3 * MINUTE);
        late.utc_offset_s = offset_s;
        early.utc_offset_s = offset_s;

        let report = report(&[late, early], NONE, &[], &[], By::Day, None);

        let days: Vec<(Option<&str>, i64)> = report
            .groups
            .iter()
            .map(|g| (g.key.as_deref(), g.sums.active_ms))
            .collect();
        assert_eq!(
            days,
            [(Some("2026-12-03"), 2 * MINUTE), (Some("2026-12-04"), 3 * MINUTE)]
        );
    }

    #[test]
    fn the_local_day_follows_the_offset() {
        let mut row = response("s", AT - 9 * 60 * MINUTE);
        row.utc_offset_s = -3 * 3600;

        let by_day = report(&[row], NONE, &[], &[], By::Day, None);
        let by_weekday =
            report(&[response("s", AT)], NONE, &[], &[], By::Weekday, None);

        assert_eq!(by_day.groups[0].key.as_deref(), Some("2026-12-02"));
        assert_eq!(by_weekday.groups[0].key.as_deref(), Some("thursday"));
    }

    #[test]
    fn unknown_counts_are_null() {
        let mut unknown = response("s", AT);
        unknown.tokens.cache_read = None;
        let rows = [response("s", AT), unknown];

        let report = report(&rows, NONE, &[], &[], By::Model, None);

        let tokens = report.total.tokens;
        assert_eq!(
            tokens.cache_read,
            TokenSum { sum: Some(100), unknown_responses: 1 }
        );
        assert_eq!(
            tokens.reasoning,
            TokenSum { sum: None, unknown_responses: 2 }
        );
        let json = serde_json::to_value(&report).unwrap();
        let reasoning = &json["total"]["tokens"]["reasoning"];
        assert_eq!(reasoning["sum"], serde_json::Value::Null);
        assert_eq!(reasoning["unknown_responses"], 2);
    }

    #[test]
    fn clawg_tokens_are_marked_as_estimates() {
        let call = CallRow {
            agent: CLAUDE_CODE.into(),
            call_id: "toolu_1".into(),
            tool: "search_memory".into(),
            at_ms: AT,
            utc_offset_s: 0,
            project_id: Some("app".into()),
            session_id: "s".into(),
            machine_id: "m1".into(),
            request_chars: 41,
            response_chars: Some(4000),
        };

        let report = report(&[], NONE, &[call], &[], By::Project, None);

        let clawg = &report.total.clawg;
        assert_eq!(clawg.calls, 1);
        assert_eq!(clawg.estimated_request_tokens, 11);
        assert_eq!(clawg.estimated_response_tokens.sum, Some(1000));
        assert_eq!(report.clawg_tokens, CLAWG_ESTIMATE);
        assert_eq!(report.groups[0].key.as_deref(), Some("app"));
        assert_eq!(report.groups[0].sums.clawg.by_tool["search_memory"], 1);
    }

    #[test]
    fn the_hours_of_a_span_follow_the_local_clock() {
        let span = Span {
            start_ms: AT - 30 * MINUTE,
            end_ms: AT + 30 * MINUTE,
            utc_offset_s: 1800,
        };
        assert_eq!(hours_of(&span), [(span.start_ms, span.end_ms)]);
    }
}
