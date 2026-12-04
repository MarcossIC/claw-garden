//! The routes that register the host session an agent works in and count what it does there.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use clawg_core::memory::merge::MergeReport;
use clawg_core::metrics::sessions::{
    Activity, CLIENTS, END_REASONS, Ended, HookEvent, label, OTHER, SOURCES, UNSPECIFIED, Usage, VERDICTS, Who,
};
use clawg_core::usage::store::ResponseRow;
use clawg_core::usage::{Tokens, plain_id};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::daemon::lifecycle::now_ms;
use crate::daemon::sessions::{check_session_id, tool_label};

use super::{ApiError, ApiResult, AppCtx, live_project};

#[derive(Debug, Deserialize)]
pub struct SessionRequest {
    pub agent_id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    pub session_id: String,
    /// What the hook reports: `start` or `prompt`. Absent, as a hook from
    /// before the log of sessions sends it, the session is only registered.
    #[serde(default)]
    pub event: Option<String>,
    /// What started the session, with `start`.
    #[serde(default)]
    pub source: Option<String>,
    /// The client whose hook this is.
    #[serde(default)]
    pub client: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SessionEndRequest {
    pub session_id: String,
    #[serde(default)]
    pub reason: Option<String>,
    /// What the run spent, as a review reports it.
    #[serde(default)]
    pub usage: Option<UsageBody>,
    /// The model the run used, as its caller named it.
    #[serde(default)]
    pub model: Option<String>,
    /// What a review said of the change.
    #[serde(default)]
    pub verdict: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct UsageBody {
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
    #[serde(default)]
    pub reasoning: u64,
}

/// Joins a review's session id and the time its run ended into the id of
/// the run in the usage record.
const RUN_SEPARATOR: char = '@';

/// The longest model id kept.
const MAX_MODEL_LEN: usize = 64;

/// `raw` in lowercase when it is an id of 1 to [`MAX_MODEL_LEN`] characters
/// of `[a-z0-9._-]`, or [`OTHER`]: a model is kept as an id, never as a text.
pub fn model_label(raw: &str) -> String {
    let model = raw.to_ascii_lowercase();
    let id = !model.is_empty()
        && model.len() <= MAX_MODEL_LEN
        && model.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'));
    if id { model } else { OTHER.to_string() }
}

#[derive(Debug, Deserialize)]
pub struct SummaryRequest {
    pub session_id: String,
}

#[derive(Debug, Serialize)]
pub struct SummaryBody {
    /// The hook asks the agent for the session's summary now.
    pub ask: bool,
}

/// The memory types that do not make a session worth summing up: the
/// summary itself, and a tool's failure, which says nothing of the work.
const NOT_WORTH_A_SUMMARY: [&str; 2] = ["session_summary", "tool_error"];

/// Whether a session with these accepted saves, by memory type, should save
/// its summary: it saved something worth one, and no summary yet.
pub fn summary_due(saves: &BTreeMap<String, u64>) -> bool {
    let saved = |memory_type: &str| saves.get(memory_type).is_some_and(|n| *n > 0);
    !saved("session_summary")
        && saves.iter().any(|(memory_type, n)| *n > 0 && !NOT_WORTH_A_SUMMARY.contains(&memory_type.as_str()))
}

#[derive(Debug, Deserialize)]
pub struct ToolCallRequest {
    pub agent_id: String,
    #[serde(default)]
    pub project_id: Option<String>,
    pub tool: String,
    #[serde(default)]
    pub failed: bool,
}

/// Records the host session `agent_id` works in for `project_id`, as a hook
/// reports it; the saves that follow are stamped with it. What the hook says
/// happened is counted in the row of that session.
pub(super) async fn register_session(
    State(app): State<Arc<AppCtx>>,
    Json(body): Json<SessionRequest>,
) -> ApiResult<StatusCode> {
    check_session_id(&body.session_id).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let project_id = live_project(&app, body.project_id).await?;
    app.sessions.register(&body.agent_id, project_id.as_deref(), &body.session_id);
    let who = Who {
        session_id: &body.session_id,
        agent_id: &body.agent_id,
        project_id: project_id.as_deref(),
        client: body.client.as_deref().map_or(OTHER, |client| label(&CLIENTS, client)),
        utc_offset_s: crate::daemon::process::utc_offset_s(),
    };
    let event = match body.event.as_deref() {
        Some("start") => HookEvent::Start(body.source.as_deref().map_or(UNSPECIFIED, |source| label(&SOURCES, source))),
        Some("prompt") => HookEvent::Prompt,
        _ => HookEvent::Seen,
    };
    app.runtime.metrics.sessions().hook(who, now_ms() as i64, event);
    Ok(StatusCode::NO_CONTENT)
}

/// Closes the row of a session its client says ended, with the reason it
/// gives and, from a review, what it spent, its model and its verdict. It
/// names no project, so a hook can send it without registering one.
pub(super) async fn end_session(State(app): State<Arc<AppCtx>>, Json(body): Json<SessionEndRequest>) -> ApiResult<StatusCode> {
    check_session_id(&body.session_id).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let reason = body.reason.as_deref().map_or(OTHER, |reason| label(&END_REASONS, reason));
    let who = app.sessions.who(&body.session_id);
    app.sessions.forget(&body.session_id);
    // What the session's last answers were is in its transcript by now.
    app.usage.wake();
    let sessions = app.runtime.metrics.sessions();
    if body.usage.is_none() && body.model.is_none() && body.verdict.is_none() {
        sessions.end(&body.session_id, now_ms() as i64, reason);
        return Ok(StatusCode::NO_CONTENT);
    }
    let reported = body.usage.is_some();
    let usage = body.usage.unwrap_or_default();
    let ended = Ended {
        usage: Usage {
            input: usage.input,
            output: usage.output,
            cache_read: usage.cache_read,
            cache_write: usage.cache_write,
            reasoning: usage.reasoning,
        },
        model: body.model.as_deref().map_or_else(|| OTHER.to_string(), model_label),
        verdict: body.verdict.as_deref().map_or("none", |verdict| label(&VERDICTS, verdict)),
    };
    sessions.end_with(&body.session_id, now_ms() as i64, reason, &ended);
    if reported {
        let at_ms = now_ms() as i64;
        let run =
            run_usage(&body.session_id, who, &ended.model, &usage, at_ms);
        app.usage.record(run);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// What a run that reports its own usage spent, as one response of the
/// agent and the project its session was registered for. A resumed review
/// keeps its session, so each run is told apart by when it ended. An agent
/// id that is not a plain id is kept as `other`. The machine is the
/// record's to fill.
fn run_usage(
    session_id: &str,
    who: Option<(String, Option<String>)>,
    model: &str,
    usage: &UsageBody,
    at_ms: i64,
) -> ResponseRow {
    let (agent, project_id) = who.unwrap_or_else(|| (OTHER.to_string(), None));
    let agent = plain_id(&agent).unwrap_or(OTHER).to_string();
    ResponseRow {
        agent,
        response_id: format!("{session_id}{RUN_SEPARATOR}{at_ms}"),
        at_ms,
        utc_offset_s: crate::daemon::process::utc_offset_s(),
        model: model.to_string(),
        project_id,
        session_id: session_id.to_string(),
        subagent_id: None,
        machine_id: String::new(),
        client_version: None,
        tokens: Tokens {
            input: Some(usage.input),
            output: Some(usage.output),
            cache_read: Some(usage.cache_read),
            cache_write: Some(usage.cache_write),
            reasoning: Some(usage.reasoning),
        },
    }
}

/// Says whether the hook at the end of a turn asks the agent of
/// `session_id` for its summary, once per session. It reads only the counts
/// of the session log: no project is registered and no model is loaded.
pub(super) async fn summary(State(app): State<Arc<AppCtx>>, Json(body): Json<SummaryRequest>) -> ApiResult<Json<SummaryBody>> {
    check_session_id(&body.session_id).map_err(|e| ApiError::bad_request(e.to_string()))?;
    let due = app.runtime.metrics.sessions().saves(&body.session_id).is_some_and(|saves| summary_due(&saves));
    let ask = due && app.sessions.ask_summary_once(&body.session_id);
    if ask {
        app.runtime.metrics.sessions().activity(&body.session_id, now_ms() as i64, Activity::SummaryAsked);
    }
    Ok(Json(SummaryBody { ask }))
}

/// Counts a call of one of the bridge's tools for the session its agent and
/// project are in, as the bridge reports it once the tool has answered.
pub(super) async fn count_tool_call(State(app): State<Arc<AppCtx>>, Json(body): Json<ToolCallRequest>) -> ApiResult<StatusCode> {
    let project_id = live_project(&app, body.project_id).await?;
    if let Some(session) = app.sessions.current(&body.agent_id, project_id.as_deref()) {
        let call = Activity::Call { tool: tool_label(&body.tool), failed: body.failed };
        app.runtime.metrics.sessions().activity(&session, now_ms() as i64, call);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Counts a search that found nothing for the session of `agent_id` in the
/// one project it read, or in none; a search over several is nobody's.
pub(super) fn count_empty_search(app: &AppCtx, agent_id: &str, projects: Option<&[String]>) {
    let project = match projects {
        None => None,
        Some([project]) => Some(project.as_str()),
        Some(_) => return,
    };
    if let Some(session) = app.sessions.current(agent_id, project) {
        app.runtime.metrics.sessions().activity(&session, now_ms() as i64, Activity::EmptySearch);
    }
}

/// The sessions of a merged project go to the one that stays, in the log
/// and in what the saves that follow are stamped with, and so does its usage,
/// before the merge is answered. A dry run, or a merge that wrote nothing,
/// moves none.
pub(super) async fn sessions_follow(app: &AppCtx, merged: &MergeReport) {
    if let (Some(merge_id), false) = (merged.merge_id, merged.dry_run) {
        app.runtime.metrics.sessions().merge_project(&merged.source, &merged.target);
        app.sessions.merge_project(&merged.source, &merged.target);
        app.usage.merge_project(&merged.source, &merged.target, merge_id).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saves(pairs: &[(&str, u64)]) -> BTreeMap<String, u64> {
        pairs.iter().map(|(t, n)| (t.to_string(), *n)).collect()
    }

    #[test]
    fn summary_due_counts_only_what_is_worth_a_summary() {
        assert!(!summary_due(&saves(&[])), "nothing saved");
        assert!(!summary_due(&saves(&[("tool_error", 2)])), "only a failure");
        assert!(summary_due(&saves(&[("semantic_fact", 1)])));
        assert!(summary_due(&saves(&[("tool_error", 1), ("architectural_decision", 1)])));
        assert!(summary_due(&saves(&[("unspecified", 1)])), "a save without a type counts");
        assert!(!summary_due(&saves(&[("session_summary", 1), ("semantic_fact", 3)])), "the summary is there");
        assert!(!summary_due(&saves(&[("session_summary", 1)])));
    }

    fn review_run(agent: &str, at_ms: i64) -> ResponseRow {
        let who = Some((agent.to_string(), None));
        let usage = UsageBody::default();
        run_usage("rev-1", who, "gpt-5", &usage, at_ms)
    }

    #[test]
    fn each_run_of_a_resumed_review_is_its_own_response() {
        let first = review_run("cursor-review", 1_000);
        let second = review_run("cursor-review", 2_000);

        assert_ne!(first.response_id, second.response_id);
        assert_eq!(first.session_id, second.session_id);
    }

    #[test]
    fn an_agent_that_is_not_an_id_is_kept_as_other() {
        assert_eq!(review_run("cursor-review", 1).agent, "cursor-review");
        assert_eq!(review_run("Jane's laptop/review", 1).agent, OTHER);
    }
}
