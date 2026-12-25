//! The variables in the user `settings.json` that turn Claude Code's usage
//! telemetry on, sent to this profile's daemon: its requests to a model, with
//! their tokens and cost, which the usage record keeps.
//!
//! Setup writes them unless `--telemetry off` was chosen, which is
//! remembered in the data directory so that running setup again to update
//! the hooks does not turn them back on. The variables are this profile's
//! when the logs endpoint is its daemon's: only then are they rewritten or
//! taken away. Any other value of one of them is the user's own telemetry,
//! reported and left as it is.

use std::path::Path;

use clawg_core::paths::{usage_telemetry_off_file, Profile};
use clawg_core::preferences::Lang;
use serde_json::{Map, Value};

use super::{done_or_planned, SetupError, CLAUDE_LAYOUT};

const ENABLE: &str = "CLAUDE_CODE_ENABLE_TELEMETRY";
const EXPORTER: &str = "OTEL_LOGS_EXPORTER";
const PROTOCOL: &str = "OTEL_EXPORTER_OTLP_LOGS_PROTOCOL";
const ENDPOINT: &str = "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT";
const HEADERS: &str = "OTEL_EXPORTER_OTLP_LOGS_HEADERS";

/// The endpoint every signal falls back to: set, it sends the user's
/// telemetry somewhere of their own.
const ANY_ENDPOINT: &str = "OTEL_EXPORTER_OTLP_ENDPOINT";

/// How the headers variable carries the secret.
const BEARER: &str = "Authorization=Bearer ";

/// The route of the daemon that takes the logs.
const LOGS_ROUTE: &str = "/otlp/v1/logs";

/// What setup decides the telemetry from, read before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Telemetry {
    /// `--telemetry on` or `off`; `None` keeps what was chosen before.
    pub asked: Option<bool>,
    /// Whether `--telemetry off` was chosen before.
    pub off_before: bool,
    /// The secret already in `<data>/otlp-token`.
    pub secret: Option<String>,
    /// A secret drawn now, used when there is none yet.
    pub fresh_secret: String,
}

impl Telemetry {
    /// What the data directory says, with `asked` and a secret drawn now.
    pub fn read(base_dir: &Path, asked: Option<bool>) -> Self {
        Telemetry {
            asked,
            off_before: usage_telemetry_off_file(base_dir).is_file(),
            secret: crate::daemon::lifecycle::read_otlp_secret(base_dir),
            fresh_secret: crate::daemon::lifecycle::generate_token(),
        }
    }

    fn wanted(&self) -> bool {
        self.asked.unwrap_or(!self.off_before)
    }
}

/// What happens to the variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelemetryStep {
    Added,
    Unchanged,
    Removed,
    /// None of this profile's is there, and none is written.
    Absent,
    /// Off, as `--telemetry off` chose, and none of this profile's is there.
    Off,
    /// They send to the other profile's daemon, which keeps them.
    OtherProfile(&'static str),
    /// The user's own telemetry: each variable with the value found.
    Conflict(Vec<(&'static str, String)>),
}

/// What setup does to the telemetry: the step, the secret to write to the
/// data directory or whether to take away the one there, and whether to
/// remember it off (`Some(true)`), forget that (`Some(false)`) or leave the
/// choice as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelemetryPlan {
    pub step: TelemetryStep,
    pub secret: Option<String>,
    pub forget_secret: bool,
    pub remember_off: Option<bool>,
}

/// Where `profile`'s daemon takes the logs.
pub fn endpoint(profile: Profile) -> String {
    format!("http://127.0.0.1:{}{LOGS_ROUTE}", profile.default_port())
}

fn values(profile: Profile, secret: &str) -> [(&'static str, String); 5] {
    [
        (ENABLE, "1".to_string()),
        (EXPORTER, "otlp".to_string()),
        (PROTOCOL, "http/json".to_string()),
        (ENDPOINT, endpoint(profile)),
        (HEADERS, format!("{BEARER}{secret}")),
    ]
}

/// The logs endpoint `text`, a `settings.json`, sends the telemetry to;
/// `None` without one or for a file that is not settings.
pub(crate) fn endpoint_in(text: &str) -> Option<String> {
    let settings: Value = serde_json::from_str(text).ok()?;
    settings.get("env")?.get(ENDPOINT)?.as_str().map(str::to_string)
}

/// Whether `text`, a file setup writes, names the secret of a profile's
/// receiver.
pub(crate) fn holds_secret(text: &str) -> bool {
    endpoint_in(text).is_some_and(|to| [Profile::Dev, Profile::Prod].map(endpoint).contains(&to))
}

/// Plans the variables in `settings`, changing it when they change. Only
/// for the user's settings: a folder's are never read for them by Claude
/// Code, and Cursor has no such telemetry.
pub fn plan(
    settings: &mut Map<String, Value>,
    telemetry: &Telemetry,
    profile: Profile,
    install: bool,
    path: &Path,
) -> Result<TelemetryPlan, SetupError> {
    let env = match settings.get("env") {
        None => Map::new(),
        Some(Value::Object(env)) => env.clone(),
        Some(_) => {
            return Err(SetupError::Unexpected { path: path.to_path_buf(), layout: CLAUDE_LAYOUT, what: "env is not an object" })
        }
    };
    let found = |name: &str| env.get(name).map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string));
    let other = match profile {
        Profile::Dev => Profile::Prod,
        Profile::Prod => Profile::Dev,
    };
    let remember_off = telemetry.asked.filter(|_| install).map(|on| !on);
    if found(ENDPOINT) == Some(endpoint(other)) {
        return Ok(TelemetryPlan { step: TelemetryStep::OtherProfile(other.as_str()), secret: None, forget_secret: false, remember_off });
    }
    let ours = found(ENDPOINT) == Some(endpoint(profile));
    // A blank one would be read back as no secret, and every export refused.
    let from_settings = found(HEADERS)
        .filter(|_| ours)
        .and_then(|h| h.strip_prefix(BEARER).map(str::to_string))
        .filter(|secret| !secret.trim().is_empty());
    let secret = telemetry.secret.clone().or(from_settings).unwrap_or_else(|| telemetry.fresh_secret.clone());
    let planned = values(profile, &secret);

    if install && telemetry.wanted() {
        // Once the endpoint is this profile's, the variables are setup's own,
        // and one that drifted, as a secret written again, is set right.
        let mut conflicts: Vec<(&'static str, String)> = planned
            .iter()
            .filter(|_| !ours)
            .filter_map(|(name, value)| found(name).filter(|f| f != value).map(|f| (*name, f)))
            .collect();
        if let Some(any) = found(ANY_ENDPOINT).filter(|_| !ours) {
            conflicts.push((ANY_ENDPOINT, any));
        }
        if !conflicts.is_empty() {
            return Ok(TelemetryPlan { step: TelemetryStep::Conflict(conflicts), secret: None, forget_secret: false, remember_off });
        }
        let missing: Vec<&(&str, String)> =
            planned.iter().filter(|(name, value)| found(name).as_ref() != Some(value)).collect();
        let to_write = telemetry.secret.is_none().then_some(secret.clone());
        if missing.is_empty() {
            return Ok(TelemetryPlan { step: TelemetryStep::Unchanged, secret: to_write, forget_secret: false, remember_off });
        }
        let mut env = env;
        for (name, value) in missing {
            env.insert((*name).to_string(), Value::String(value.clone()));
        }
        settings.insert("env".into(), Value::Object(env));
        return Ok(TelemetryPlan { step: TelemetryStep::Added, secret: to_write, forget_secret: false, remember_off });
    }
    // Nothing of this profile's names it from here on, and without the file
    // the daemon refuses whatever a copy of the settings still holds.
    let forget_secret = telemetry.secret.is_some();

    let idle = if install { TelemetryStep::Off } else { TelemetryStep::Absent };
    if !ours {
        return Ok(TelemetryPlan { step: idle, secret: None, forget_secret, remember_off });
    }
    // The switch turns every signal on, so another `OTEL_` variable of the
    // user's says it was theirs before setup wrote the rest.
    let shared_switch = env.keys().any(|name| name.starts_with("OTEL_") && !planned.iter().any(|(own, _)| own == name));
    // Whatever secret the header holds, it is of this profile's endpoint.
    let bearer = |name: &str| name == HEADERS && found(name).is_some_and(|h| h.starts_with(BEARER));
    let setups: Vec<&str> = planned
        .iter()
        .filter(|(name, value)| found(name).as_ref() == Some(value) || bearer(name))
        .filter(|(name, _)| !(*name == ENABLE && shared_switch))
        .map(|(name, _)| *name)
        .collect();
    let mut env = env;
    for name in setups {
        env.remove(name);
    }
    if env.is_empty() {
        settings.remove("env");
    } else {
        settings.insert("env".into(), Value::Object(env));
    }
    Ok(TelemetryPlan { step: TelemetryStep::Removed, secret: None, forget_secret, remember_off })
}

/// Writes what the plan keeps in the data directory: the secret, before the
/// settings that name it, or its removal, and the choice. Each failure, as a
/// line.
pub fn apply(plan: &TelemetryPlan, base_dir: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    if let Some(secret) = &plan.secret {
        if let Err(e) = crate::daemon::lifecycle::write_otlp_secret(base_dir, secret) {
            failures.push(e.to_string());
        }
    }
    if plan.forget_secret {
        let secret = clawg_core::paths::otlp_secret_file(base_dir);
        match std::fs::remove_file(&secret) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                failures.push(format!("cannot take the telemetry secret away, {}: {e}", secret.display()));
            }
            _ => {}
        }
    }
    let marker = usage_telemetry_off_file(base_dir);
    let remembered = match plan.remember_off {
        Some(true) => clawg_core::private_dir::ensure_private_dir(base_dir).and_then(|()| std::fs::write(&marker, OFF_NOTE)),
        Some(false) => match std::fs::remove_file(&marker) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
        None => Ok(()),
    };
    if let Err(e) = remembered {
        failures.push(format!("cannot keep the choice of the usage telemetry in {}: {e}", marker.display()));
    }
    failures
}

/// What the file that remembers the choice says to whoever opens it.
const OFF_NOTE: &str = "clawg setup claude-code --telemetry off was chosen; --telemetry on takes this file away\n";

/// Whether the plan writes nothing in the data directory.
pub fn keeps_nothing(plan: &TelemetryPlan) -> bool {
    plan.secret.is_none() && !plan.forget_secret && plan.remember_off.is_none()
}

/// The report's line on the telemetry in the settings file at `path`, and
/// whether it did not end as planned.
pub fn line(lang: Lang, dry: bool, step: &TelemetryStep, profile: Profile, path: &Path) -> (String, bool) {
    let will = |en: (&str, &str), es: (&str, &str)| done_or_planned(lang, dry, en, es);
    let to = endpoint(profile);
    let (said, conflict) = match (step, lang) {
        (TelemetryStep::Added, _) => (format!("{} ({to})", will(("turned on", "turn it on"), ("encendida", "se encendería"))), false),
        (TelemetryStep::Removed, _) => (will(("turned off", "turn it off"), ("apagada", "se apagaría")), false),
        (TelemetryStep::Unchanged, Lang::En) => (format!("already on ({to})"), false),
        (TelemetryStep::Unchanged, Lang::Es) => (format!("ya está encendida ({to})"), false),
        (TelemetryStep::Absent, Lang::En) => ("not there".to_string(), false),
        (TelemetryStep::Absent, Lang::Es) => ("no está".to_string(), false),
        (TelemetryStep::Off, Lang::En) => ("off, as chosen (`--telemetry on` turns it on)".to_string(), false),
        (TelemetryStep::Off, Lang::Es) => ("apagada, como se eligió (`--telemetry on` la enciende)".to_string(), false),
        (TelemetryStep::OtherProfile(other), Lang::En) => (format!("kept, it goes to the {other} profile's daemon"), false),
        (TelemetryStep::OtherProfile(other), Lang::Es) => (format!("se mantiene, va al daemon del perfil {other}"), false),
        (TelemetryStep::Conflict(found), _) => {
            let found: Vec<String> = found.iter().map(|(name, value)| format!("{name}={value}")).collect();
            let found = found.join(", ");
            let said = match lang {
                Lang::En => format!(
                    "your own telemetry is set ({found}); left as it is (take those variables away for clawg to receive it, or \
                     `--telemetry off` to stop asking)"
                ),
                Lang::Es => format!(
                    "ya hay telemetría propia ({found}); queda como está (quita esas variables para que clawg la reciba, o \
                     `--telemetry off` para no volver a intentarlo)"
                ),
            };
            (said, true)
        }
    };
    let settings = path.display();
    let line = match lang {
        Lang::En => format!("usage telemetry in {settings}: {said}"),
        Lang::Es => format!("telemetría de uso en {settings}: {said}"),
    };
    (line, conflict)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn telemetry(asked: Option<bool>, off_before: bool) -> Telemetry {
        Telemetry { asked, off_before, secret: None, fresh_secret: "fresh".into() }
    }

    fn settings(json: Value) -> Map<String, Value> {
        match json {
            Value::Object(map) => map,
            other => panic!("not an object: {other}"),
        }
    }

    fn ours(secret: &str) -> Value {
        Value::Object(values(Profile::Dev, secret).into_iter().map(|(k, v)| (k.to_string(), Value::String(v))).collect())
    }

    #[test]
    fn a_secret_already_written_is_kept() {
        let mut s = Map::new();
        let t = Telemetry { secret: Some("kept".into()), ..telemetry(None, false) };

        let plan = plan(&mut s, &t, Profile::Dev, true, Path::new("settings.json")).unwrap();

        assert_eq!((plan.step, plan.secret), (TelemetryStep::Added, None));
        assert_eq!(s["env"][HEADERS], "Authorization=Bearer kept");
    }

    #[test]
    fn a_lost_secret_is_taken_from_the_settings() {
        let mut s = settings(serde_json::json!({ "env": ours("old") }));

        let plan = plan(&mut s, &telemetry(None, false), Profile::Dev, true, Path::new("settings.json")).unwrap();

        assert_eq!(plan.step, TelemetryStep::Unchanged);
        assert_eq!(plan.secret.as_deref(), Some("old"), "written back so the daemon takes it");
    }

    #[test]
    fn the_other_profiles_telemetry_is_kept() {
        let mut env = ours("prod-secret");
        env[ENDPOINT] = Value::String(endpoint(Profile::Prod));
        let mut s = settings(serde_json::json!({ "env": env }));
        let before = s.clone();

        for install in [true, false] {
            let plan = plan(&mut s, &telemetry(None, false), Profile::Dev, install, Path::new("settings.json")).unwrap();
            assert_eq!(plan.step, TelemetryStep::OtherProfile("prod"));
            assert_eq!(s, before);
        }
    }

    #[test]
    fn telemetry_off_is_remembered_while_the_other_profile_has_it() {
        let mut env = ours("prod-secret");
        env[ENDPOINT] = Value::String(endpoint(Profile::Prod));
        let mut s = settings(serde_json::json!({ "env": env }));

        let plan = plan(&mut s, &telemetry(Some(false), false), Profile::Dev, true, Path::new("settings.json")).unwrap();

        assert_eq!(plan.step, TelemetryStep::OtherProfile("prod"));
        assert_eq!(plan.remember_off, Some(true));
    }

    #[test]
    fn a_switch_the_user_had_stays_after_a_remove() {
        let before = settings(serde_json::json!({ "env": {
            ENABLE: "1",
            "OTEL_METRICS_EXPORTER": "otlp",
            "OTEL_EXPORTER_OTLP_METRICS_ENDPOINT": "http://collector:4318/v1/metrics"
        }}));
        let mut s = before.clone();
        let installed = plan(&mut s, &telemetry(None, false), Profile::Dev, true, Path::new("settings.json")).unwrap();
        assert_eq!(installed.step, TelemetryStep::Added);

        for (install, asked) in [(false, None), (true, Some(false))] {
            let mut again = s.clone();
            let t = Telemetry { secret: Some("fresh".into()), ..telemetry(asked, false) };
            let taken = plan(&mut again, &t, Profile::Dev, install, Path::new("settings.json")).unwrap();
            assert_eq!(taken.step, TelemetryStep::Removed);
            assert_eq!(again, before, "install={install}");
        }
    }

    #[test]
    fn a_general_endpoint_of_the_user_is_a_conflict() {
        let mut s = settings(serde_json::json!({ "env": { ANY_ENDPOINT: "http://collector:4318" } }));

        let plan = plan(&mut s, &telemetry(None, false), Profile::Dev, true, Path::new("settings.json")).unwrap();

        assert_eq!(plan.step, TelemetryStep::Conflict(vec![(ANY_ENDPOINT, "http://collector:4318".into())]));
        assert!(s["env"].get(ENABLE).is_none());
    }
}
