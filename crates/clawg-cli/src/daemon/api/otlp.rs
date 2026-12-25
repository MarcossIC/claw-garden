//! The route that takes Claude Code's telemetry: OTLP logs as `http/json`,
//! of which only the requests to a model are kept, in the usage record.
//!
//! Outside `/v1` because it answers to its own secret, never to the API
//! token, which changes at every start while the client's settings hold the
//! secret for good. The loopback guard still applies.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use clawg_core::usage::otlp::api_requests;
use clawg_core::usage::store::ApiRequestRow;
use clawg_core::usage::CLAUDE_CODE;
use std::sync::Arc;

use super::{constant_time_eq, ApiError, AppCtx};
use crate::daemon::lifecycle::read_otlp_secret;

/// The largest body taken. A batch of the client's events is tens of
/// kilobytes; a few hundred records still fit.
pub const BODY_LIMIT: usize = 4 * 1024 * 1024;

pub(super) async fn receive_logs(State(app): State<Arc<AppCtx>>, headers: HeaderMap, body: Bytes) -> Response {
    let base_dir = app.runtime.base_dir.clone();
    let secret = tokio::task::spawn_blocking(move || read_otlp_secret(&base_dir)).await.ok().flatten();
    let presented = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let admitted = matches!((secret, presented), (Some(s), Some(p)) if constant_time_eq(p.as_bytes(), s.as_bytes()));
    if !admitted {
        return ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized").into_response();
    }
    if let Some(refused) = unsupported(&headers) {
        return ApiError::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, refused).into_response();
    }
    let read = match api_requests(&body) {
        Ok(read) => read,
        Err(e) => return ApiError::bad_request(e.to_string()).into_response(),
    };
    let utc_offset_s = crate::daemon::process::utc_offset_s();
    let rows = read
        .into_iter()
        .map(|r| ApiRequestRow {
            agent: CLAUDE_CODE.to_string(),
            // Filled in with the record held, as the machine is.
            project_id: None,
            request_id: r.request_id,
            at_ms: r.at_ms,
            utc_offset_s,
            session_id: r.session_id,
            machine_id: String::new(),
            model: r.model,
            query_source: r.query_source,
            tokens: r.tokens,
            cost_usd_micros: r.cost_usd_micros,
        })
        .collect::<Vec<_>>();
    if !rows.is_empty() {
        let ctx = app.clone();
        let recorded = app.usage.record_api_requests(rows, move |session| project_of(&ctx, session)).await;
        if let Err(e) = recorded {
            // 503 is one of the statuses an OTLP exporter sends the batch again for.
            return ApiError { retryable: Some(true), ..ApiError::new(StatusCode::SERVICE_UNAVAILABLE, e.to_string()) }.into_response();
        }
    }
    // An empty `ExportLogsServiceResponse`: everything was taken, or the
    // record is off and nothing is meant to be.
    (StatusCode::OK, Json(serde_json::json!({}))).into_response()
}

/// The project of `session`: the one it is registered for, or, once it ended
/// or before a restarted daemon hears of it again, the one of its row in the
/// session log. The last batch of a session comes after its end.
fn project_of(app: &AppCtx, session: &str) -> Option<String> {
    match app.sessions.who(session) {
        Some((_, project)) => project,
        None => app.runtime.metrics.sessions().project_of(session),
    }
}

/// Why a body that is not uncompressed JSON is refused; `None` for one that
/// is.
fn unsupported(headers: &HeaderMap) -> Option<&'static str> {
    let text = |name| headers.get(name).and_then(|v: &header::HeaderValue| v.to_str().ok());
    let media = text(header::CONTENT_TYPE).unwrap_or_default();
    let media = media.split(';').next().unwrap_or_default().trim();
    if !media.eq_ignore_ascii_case("application/json") {
        return Some("only OTLP http/json is taken: set OTEL_EXPORTER_OTLP_LOGS_PROTOCOL=http/json");
    }
    match text(header::CONTENT_ENCODING).map(str::trim) {
        None | Some("") => None,
        Some(encoding) if encoding.eq_ignore_ascii_case("identity") => None,
        Some(_) => Some("a compressed body is not taken: leave OTEL_EXPORTER_OTLP_COMPRESSION unset"),
    }
}
