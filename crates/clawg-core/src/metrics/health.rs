//! Whether clawg works well every day, by week: the session before arrives
//! whole when a session starts, no save fails and most sessions that save
//! leave their summary. Pure: it is handed what was read and the time, so a
//! command, the daemon or any other reader can ask it the same question.

use std::collections::BTreeMap;

use serde::Serialize;

use super::sessions::{CountKind, SessionRow};
use super::store::GaugeRow;
use super::{EventKind, EventRow};
use crate::memory::domain::record::MemoryType;

/// The length of a week.
pub const WEEK_MS: i64 = 7 * 86_400_000;
/// The share of the contexts of a start, in percent, that must hold the
/// summary of the session before whole.
pub const WHOLE_MIN_PCT: f64 = 95.0;
/// The share of the sessions that saved something, in percent, that must be
/// exceeded by those that saved a `session_summary`.
pub const SUMMARIES_ABOVE_PCT: f64 = 50.0;

/// How a start of a session went for its context, as the hook recorded it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartOutcome {
    /// The daemon answered: a context was printed, or there was none to print.
    Answered,
    NoDaemon,
    DaemonError,
    TimedOut,
    ProjectRefused,
    /// Something of the client, not of clawg: several folders, none, input
    /// that was not the hook's.
    Other,
}

impl StartOutcome {
    /// Whether clawg failed to give the start its context.
    fn missed(self) -> bool {
        matches!(self, Self::NoDaemon | Self::DaemonError | Self::TimedOut | Self::ProjectRefused)
    }
}

/// One start of a session, as the hook recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub at_ms: i64,
    pub outcome: StartOutcome,
    /// The folder whose project was read, when the hook knew it.
    pub folder: Option<String>,
}

/// What `clawg doctor` says now: how many errors it found, or why it could
/// not say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Doctor {
    Errors(u64),
    Unknown(String),
}

/// What the criteria are computed from.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    /// `context.retrieval_state`.
    pub contexts: &'a [GaugeRow],
    /// `context.cut`.
    pub cuts: &'a [GaugeRow],
    /// `ingest.outcome`.
    pub ingest: &'a [GaugeRow],
    pub events: &'a [EventRow],
    pub sessions: &'a [SessionRow],
    /// Every start the hook recorded, oldest first or not.
    pub starts: &'a [Start],
    pub doctor: &'a Doctor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Met,
    NotMet,
    NoData,
}

/// `part` of `of`, its percent (none without `of`) and whether it meets its
/// criterion.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Share {
    pub part: u64,
    pub of: u64,
    pub pct: Option<f64>,
    pub met: bool,
}

/// The saves that failed in a week.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailedSaves {
    /// Takes of a save that ended `failed`.
    pub ingest_failed: u64,
    /// Saves the outbox gave up on or could not read.
    pub outbox_failed: u64,
    pub met: bool,
}

/// A start that got no context from clawg.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissedStart {
    pub at_ms: i64,
    pub outcome: StartOutcome,
    pub folder: Option<String>,
}

/// One week, `[from_ms, to_ms)`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Week {
    pub from_ms: i64,
    pub to_ms: i64,
    pub verdict: Verdict,
    /// The contexts of a start that held the session before whole.
    pub whole_summary: Share,
    pub failed_saves: FailedSaves,
    /// The sessions that saved something and left their `session_summary`.
    pub summaries: Share,
    /// How many starts the hook recorded.
    pub starts: u64,
    pub starts_without_context: Vec<MissedStart>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HealthReport {
    /// `met` when every week and `doctor` meet; `not_met` when one of them
    /// does not; `no_data` otherwise.
    pub verdict: Verdict,
    pub doctor: Doctor,
    /// The oldest start the hook record holds: before it, a week shows no
    /// start without context because there is no record, not because there
    /// was none.
    pub hook_record_from_ms: Option<i64>,
    /// The newest week first.
    pub weeks: Vec<Week>,
}

/// The `weeks` weeks before `now_ms`, the newest first, with their criteria
/// and the verdict of all of them together.
pub fn report(inputs: Inputs<'_>, weeks: u32, now_ms: i64) -> HealthReport {
    let n = weeks as usize;
    let week_of = |at_ms: i64| -> Option<usize> {
        if at_ms >= now_ms {
            return None;
        }
        usize::try_from((now_ms - at_ms - 1).div_euclid(WEEK_MS)).ok().filter(|k| *k < n)
    };

    let mut starts = vec![0u64; n];
    let mut cuts = vec![0u64; n];
    for row in inputs.contexts.iter().filter(|r| labelled(r, &[("state", "recent")])) {
        if let Some(k) = week_of(row.start_ms) {
            starts[k] += row.gauge.count;
        }
    }
    for row in inputs.cuts.iter().filter(|r| labelled(r, &[("block", "last_session"), ("state", "recent")])) {
        if let Some(k) = week_of(row.start_ms) {
            cuts[k] += row.gauge.count;
        }
    }

    let mut ingest_failed = vec![0u64; n];
    for row in inputs.ingest.iter().filter(|r| labelled(r, &[("outcome", "failed")])) {
        if let Some(k) = week_of(row.start_ms) {
            ingest_failed[k] += row.gauge.count;
        }
    }
    let mut outbox_failed = vec![0u64; n];
    for event in inputs.events.iter().filter(|e| e.kind == EventKind::OutboxFailed.as_str()) {
        if let Some(k) = week_of(event.at_ms) {
            outbox_failed[k] += 1;
        }
    }

    // A session counts once in a week, with its summary when any of its rows
    // there saved one.
    let mut saving: Vec<BTreeMap<&str, bool>> = vec![BTreeMap::new(); n];
    for row in inputs.sessions {
        let Some(k) = week_of(row.started_at_ms) else { continue };
        let saved = row.counts.iter().any(|((kind, _), count)| *kind == CountKind::Save && *count > 0);
        if !saved {
            continue;
        }
        let summary = row.count(CountKind::Save, MemoryType::SessionSummary.as_str()) > 0;
        *saving[k].entry(row.session_id.as_str()).or_default() |= summary;
    }

    let mut recorded = vec![0u64; n];
    let mut missed: Vec<Vec<MissedStart>> = vec![Vec::new(); n];
    for start in inputs.starts {
        let Some(k) = week_of(start.at_ms) else { continue };
        recorded[k] += 1;
        if start.outcome.missed() {
            missed[k].push(MissedStart { at_ms: start.at_ms, outcome: start.outcome, folder: start.folder.clone() });
        }
    }

    let weeks: Vec<Week> = (0..n)
        .map(|k| {
            let whole_summary = share(starts[k].saturating_sub(cuts[k]), starts[k], |pct| pct >= WHOLE_MIN_PCT);
            let failed_saves = FailedSaves {
                ingest_failed: ingest_failed[k],
                outbox_failed: outbox_failed[k],
                met: ingest_failed[k] == 0 && outbox_failed[k] == 0,
            };
            let with_summary = saving[k].values().filter(|summary| **summary).count() as u64;
            let summaries = share(with_summary, saving[k].len() as u64, |pct| pct > SUMMARIES_ABOVE_PCT);
            // A criterion with something to judge that fails decides the week;
            // only then does one with nothing to judge leave it without data.
            let failed = (whole_summary.of > 0 && !whole_summary.met) || !failed_saves.met || (summaries.of > 0 && !summaries.met);
            let verdict = if failed {
                Verdict::NotMet
            } else if whole_summary.of == 0 || summaries.of == 0 {
                Verdict::NoData
            } else {
                Verdict::Met
            };
            let mut starts_without_context = std::mem::take(&mut missed[k]);
            starts_without_context.sort_by_key(|m| m.at_ms);
            let to_ms = now_ms - k as i64 * WEEK_MS;
            Week {
                from_ms: to_ms - WEEK_MS,
                to_ms,
                verdict,
                whole_summary,
                failed_saves,
                summaries,
                starts: recorded[k],
                starts_without_context,
            }
        })
        .collect();

    let verdict = if weeks.iter().any(|w| w.verdict == Verdict::NotMet) || matches!(inputs.doctor, Doctor::Errors(e) if *e > 0) {
        Verdict::NotMet
    } else if weeks.is_empty() || weeks.iter().any(|w| w.verdict == Verdict::NoData) || matches!(inputs.doctor, Doctor::Unknown(_)) {
        Verdict::NoData
    } else {
        Verdict::Met
    };
    HealthReport {
        verdict,
        doctor: inputs.doctor.clone(),
        hook_record_from_ms: inputs.starts.iter().map(|s| s.at_ms).min(),
        weeks,
    }
}

/// Whether `row` carries every label of `wanted`, whatever else it carries.
fn labelled(row: &GaugeRow, wanted: &[(&str, &str)]) -> bool {
    let pairs = row.key.label_pairs();
    wanted.iter().all(|want| pairs.contains(want))
}

/// `part` of `of` in percent, computed so that a whole share is exact, and
/// whether `meets` takes it; nothing of nothing meets nothing.
fn share(part: u64, of: u64, meets: impl Fn(f64) -> bool) -> Share {
    let pct = (of > 0).then(|| (part * 100) as f64 / of as f64);
    Share { part, of, pct, met: pct.is_some_and(meets) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::{Gauge, SeriesKey};

    const NOW: i64 = 1_790_000_000_000;
    const HOUR: i64 = 3_600_000;

    fn gauges(name: &str, labels: &[(&str, &str)], at_ms: i64, count: u64) -> GaugeRow {
        GaugeRow {
            run_id: 1,
            start_ms: at_ms,
            key: SeriesKey::new(name, labels),
            gauge: Gauge { count, sum: count as f64, min: 1.0, max: 1.0, last: 1.0 },
        }
    }

    fn starts_at(at_ms: i64, count: u64) -> GaugeRow {
        gauges("context.retrieval_state", &[("state", "recent")], at_ms, count)
    }

    fn cut_at(at_ms: i64, count: u64) -> GaugeRow {
        gauges("context.cut", &[("block", "last_session"), ("state", "recent")], at_ms, count)
    }

    fn session(id: &str, started_at_ms: i64, saves: &[(&str, u64)]) -> SessionRow {
        SessionRow {
            session_id: id.into(),
            started_at_ms,
            agent_id: "claude-code".into(),
            project_id: Some("p".into()),
            client: "claude-code".into(),
            utc_offset_s: 0,
            last_seen_at_ms: started_at_ms,
            last_save_at_ms: None,
            ended_at_ms: None,
            end_reason: None,
            prompts: 0,
            empty_searches: 0,
            counts: saves.iter().map(|(t, n)| ((CountKind::Save, t.to_string()), *n)).collect(),
        }
    }

    fn summarized(id: &str, at_ms: i64) -> SessionRow {
        session(id, at_ms, &[("semantic_fact", 1), ("session_summary", 1)])
    }

    fn outbox_failed(at_ms: i64) -> EventRow {
        EventRow { run_id: 1, at_ms, kind: "outbox_failed".into(), detail: serde_json::json!({ "cause": "failure" }) }
    }

    fn start(at_ms: i64, outcome: StartOutcome, folder: &str) -> Start {
        Start { at_ms, outcome, folder: Some(folder.into()) }
    }

    /// What the report reads. `good_weeks(n)` gives each of the last `n`
    /// weeks 20 starts, none cut, and one session that saved its summary.
    struct Seed {
        contexts: Vec<GaugeRow>,
        cuts: Vec<GaugeRow>,
        ingest: Vec<GaugeRow>,
        events: Vec<EventRow>,
        sessions: Vec<SessionRow>,
        starts: Vec<Start>,
        doctor: Doctor,
    }

    impl Seed {
        fn good_weeks(n: i64) -> Self {
            let mut seed = Seed {
                contexts: Vec::new(),
                cuts: Vec::new(),
                ingest: Vec::new(),
                events: Vec::new(),
                sessions: Vec::new(),
                starts: Vec::new(),
                doctor: Doctor::Errors(0),
            };
            for k in 0..n {
                let at = NOW - k * WEEK_MS - HOUR;
                seed.contexts.push(starts_at(at, 20));
                seed.sessions.push(summarized(&format!("s{k}"), at));
                seed.ingest.push(gauges("ingest.outcome", &[("outcome", "stored")], at, 5));
            }
            seed
        }

        fn report(&self, weeks: u32) -> HealthReport {
            report(
                Inputs {
                    contexts: &self.contexts,
                    cuts: &self.cuts,
                    ingest: &self.ingest,
                    events: &self.events,
                    sessions: &self.sessions,
                    starts: &self.starts,
                    doctor: &self.doctor,
                },
                weeks,
                NOW,
            )
        }
    }

    #[test]
    fn nineteen_of_twenty_whole_meets() {
        let mut seed = Seed::good_weeks(1);
        seed.cuts.push(cut_at(NOW - 2 * HOUR, 1));
        let week = &seed.report(1).weeks[0];
        assert_eq!(week.whole_summary, Share { part: 19, of: 20, pct: Some(95.0), met: true });
        assert_eq!(week.verdict, Verdict::Met);
    }

    #[test]
    fn eighteen_of_twenty_whole_does_not_meet() {
        let mut seed = Seed::good_weeks(1);
        seed.cuts.push(cut_at(NOW - 2 * HOUR, 2));
        let week = &seed.report(1).weeks[0];
        assert_eq!(week.whole_summary, Share { part: 18, of: 20, pct: Some(90.0), met: false });
        assert_eq!(week.verdict, Verdict::NotMet);
    }

    #[test]
    fn a_cut_of_a_query_is_not_a_cut_of_a_start() {
        let mut seed = Seed::good_weeks(1);
        seed.cuts.push(gauges("context.cut", &[("block", "last_session"), ("state", "searched")], NOW - HOUR, 3));
        seed.cuts.push(gauges("context.cut", &[("block", "last_session")], NOW - HOUR, 4));
        seed.cuts.push(gauges("context.cut", &[("block", "recent"), ("state", "recent")], NOW - HOUR, 5));
        seed.contexts.push(gauges("context.retrieval_state", &[("state", "searched")], NOW - HOUR, 7));
        let week = &seed.report(1).weeks[0];
        assert_eq!(week.whole_summary, Share { part: 20, of: 20, pct: Some(100.0), met: true });
    }

    #[test]
    fn half_of_the_saving_sessions_does_not_meet() {
        let mut seed = Seed::good_weeks(1);
        seed.sessions.push(session("bare", NOW - HOUR, &[("semantic_fact", 2)]));
        let week = &seed.report(1).weeks[0];
        assert_eq!(week.summaries, Share { part: 1, of: 2, pct: Some(50.0), met: false });
        assert_eq!(week.verdict, Verdict::NotMet);
    }

    #[test]
    fn only_saving_sessions_count_once_each() {
        let mut seed = Seed::good_weeks(1);
        seed.sessions.push(session("idle", NOW - HOUR, &[]));
        seed.sessions.push(session("two-rows", NOW - 3 * HOUR, &[("semantic_fact", 1)]));
        seed.sessions.push(session("two-rows", NOW - 2 * HOUR, &[("session_summary", 1)]));
        let week = &seed.report(1).weeks[0];
        assert_eq!(week.summaries, Share { part: 2, of: 2, pct: Some(100.0), met: true });
    }

    #[test]
    fn a_failed_save_fails_the_week() {
        let mut seed = Seed::good_weeks(1);
        seed.ingest.push(gauges("ingest.outcome", &[("outcome", "failed")], NOW - HOUR, 1));
        let week = &seed.report(1).weeks[0];
        assert_eq!(week.failed_saves, FailedSaves { ingest_failed: 1, outbox_failed: 0, met: false });
        assert_eq!(week.verdict, Verdict::NotMet);
    }

    #[test]
    fn an_outbox_failure_fails_the_week() {
        let mut seed = Seed::good_weeks(1);
        seed.events.push(outbox_failed(NOW - HOUR));
        seed.events.push(EventRow { run_id: 1, at_ms: NOW - HOUR, kind: "backup".into(), detail: serde_json::json!({}) });
        let week = &seed.report(1).weeks[0];
        assert_eq!(week.failed_saves, FailedSaves { ingest_failed: 0, outbox_failed: 1, met: false });
        assert_eq!(week.verdict, Verdict::NotMet);
    }

    #[test]
    fn two_good_weeks_are_met() {
        let report = Seed::good_weeks(2).report(2);
        assert_eq!(report.weeks.len(), 2);
        assert!(report.weeks.iter().all(|w| w.verdict == Verdict::Met));
        assert_eq!(report.verdict, Verdict::Met);
        assert_eq!(report.doctor, Doctor::Errors(0));
        assert_eq!((report.weeks[0].from_ms, report.weeks[0].to_ms), (NOW - WEEK_MS, NOW));
        assert_eq!((report.weeks[1].from_ms, report.weeks[1].to_ms), (NOW - 2 * WEEK_MS, NOW - WEEK_MS));
    }

    #[test]
    fn one_bad_week_is_not_met() {
        let mut seed = Seed::good_weeks(2);
        seed.cuts.push(cut_at(NOW - WEEK_MS - HOUR, 10));
        let report = seed.report(2);
        assert_eq!(report.weeks[0].verdict, Verdict::Met);
        assert_eq!(report.weeks[1].verdict, Verdict::NotMet);
        assert_eq!(report.verdict, Verdict::NotMet);
    }

    #[test]
    fn a_week_without_starts_has_no_data() {
        let report = Seed::good_weeks(1).report(2);
        assert_eq!(report.weeks[1].whole_summary, Share { part: 0, of: 0, pct: None, met: false });
        assert_eq!(report.weeks[1].verdict, Verdict::NoData);
        assert_eq!(report.verdict, Verdict::NoData);
    }

    /// A week with 20 starts and no session that saved anything.
    fn starts_without_saves() -> Seed {
        let mut seed = Seed::good_weeks(1);
        seed.sessions.clear();
        seed
    }

    #[test]
    fn a_cut_fails_a_week_without_saves() {
        let mut seed = starts_without_saves();
        seed.cuts.push(cut_at(NOW - HOUR, 2));
        let report = seed.report(1);
        assert_eq!(report.weeks[0].verdict, Verdict::NotMet);
        assert_eq!(report.verdict, Verdict::NotMet);
    }

    #[test]
    fn a_failed_save_fails_a_week_without_saves() {
        let mut seed = starts_without_saves();
        seed.ingest.push(gauges("ingest.outcome", &[("outcome", "failed")], NOW - HOUR, 1));
        let report = seed.report(1);
        assert_eq!(report.weeks[0].verdict, Verdict::NotMet);
        assert_eq!(report.verdict, Verdict::NotMet);
    }

    #[test]
    fn too_few_summaries_fail_a_week_without_starts() {
        let mut seed = Seed::good_weeks(1);
        seed.contexts.clear();
        seed.sessions.push(session("bare", NOW - HOUR, &[("semantic_fact", 1)]));
        let report = seed.report(1);
        assert_eq!(report.weeks[0].whole_summary.of, 0);
        assert_eq!(report.weeks[0].verdict, Verdict::NotMet);
        assert_eq!(report.verdict, Verdict::NotMet);
    }

    #[test]
    fn a_week_without_saves_and_nothing_failed_has_no_data() {
        let report = starts_without_saves().report(1);
        assert_eq!(report.weeks[0].summaries, Share { part: 0, of: 0, pct: None, met: false });
        assert_eq!(report.weeks[0].verdict, Verdict::NoData);
        assert_eq!(report.verdict, Verdict::NoData);
    }

    #[test]
    fn a_doctor_error_is_not_met() {
        let mut seed = Seed::good_weeks(2);
        seed.doctor = Doctor::Errors(1);
        assert_eq!(seed.report(2).verdict, Verdict::NotMet);
    }

    #[test]
    fn doctor_unknown_is_not_met() {
        let mut seed = Seed::good_weeks(2);
        seed.doctor = Doctor::Unknown("the store is locked".into());
        let report = seed.report(2);
        assert_eq!(report.doctor, Doctor::Unknown("the store is locked".into()));
        assert_ne!(report.verdict, Verdict::Met);
    }

    #[test]
    fn starts_without_context_are_listed_with_their_reason() {
        let mut seed = Seed::good_weeks(2);
        seed.starts = vec![
            start(NOW - HOUR, StartOutcome::Answered, "a"),
            start(NOW - 2 * HOUR, StartOutcome::TimedOut, "b"),
            start(NOW - 3 * HOUR, StartOutcome::Other, "c"),
            start(NOW - WEEK_MS - HOUR, StartOutcome::NoDaemon, "d"),
            start(NOW - WEEK_MS - 2 * HOUR, StartOutcome::DaemonError, "e"),
            start(NOW - WEEK_MS - 3 * HOUR, StartOutcome::ProjectRefused, "f"),
        ];
        let report = seed.report(2);
        let missed = |k: usize| report.weeks[k].starts_without_context.iter().map(|m| (m.outcome, m.folder.clone().unwrap())).collect::<Vec<_>>();
        assert_eq!(missed(0), [(StartOutcome::TimedOut, "b".to_string())]);
        assert_eq!(
            missed(1),
            [
                (StartOutcome::ProjectRefused, "f".to_string()),
                (StartOutcome::DaemonError, "e".to_string()),
                (StartOutcome::NoDaemon, "d".to_string()),
            ]
        );
        assert_eq!(report.weeks[0].starts_without_context[0].at_ms, NOW - 2 * HOUR);
        assert_eq!((report.weeks[0].starts, report.weeks[1].starts), (3, 3));
    }

    #[test]
    fn the_edge_belongs_to_the_newer_week() {
        let mut seed = Seed::good_weeks(2);
        seed.cuts.push(cut_at(NOW - WEEK_MS, 1));
        seed.starts.push(start(NOW - WEEK_MS, StartOutcome::TimedOut, "edge"));
        seed.starts.push(start(NOW, StartOutcome::TimedOut, "now"));
        let report = seed.report(2);
        assert_eq!(report.weeks[0].whole_summary.part, 19);
        assert_eq!(report.weeks[1].whole_summary.part, 20);
        assert_eq!(report.weeks[0].starts_without_context.len(), 1, "a start at now is not in any week");
        assert!(report.weeks[1].starts_without_context.is_empty());
    }

    #[test]
    fn the_report_says_where_the_hook_record_starts() {
        let mut seed = Seed::good_weeks(1);
        assert_eq!(seed.report(1).hook_record_from_ms, None);
        seed.starts = vec![start(NOW - HOUR, StartOutcome::Answered, "a"), start(NOW - 30 * WEEK_MS, StartOutcome::Answered, "a")];
        assert_eq!(seed.report(1).hook_record_from_ms, Some(NOW - 30 * WEEK_MS));
    }
}
