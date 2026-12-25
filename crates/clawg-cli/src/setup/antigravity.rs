//! `clawg setup antigravity`: connect clawg to Antigravity in one command
//! that can be repeated and undone.
//!
//! Three files of `~/.gemini/config` change: `mcp_config.json`, where the MCP
//! server goes with the absolute path of this binary and a pinned agent id;
//! `hooks.json`, where the `SessionStart`, `PreInvocation` and `Stop` hooks go
//! under the profile's own top-level group; and `GEMINI.md`, where the memory
//! protocol goes between markers. Everything is read first, a pure [`plan`]
//! decides, and [`apply`] only carries the plan out. Nothing that differs from
//! the plan is replaced.

use std::path::{Path, PathBuf};

use clawg_core::paths::Profile;
use clawg_core::preferences::{self, Lang};
use serde_json::{Map, Value};

use crate::mcp::protocol::Variant;
use crate::update::version::Version;

use super::{
    block_line, copy_name, current_exe, describe_command, done_or_planned, exe_text, file_lines, find_block, install_block,
    is_clawg_server, matches_server, now_ms, own_version, parse_object, read, remove_block, runs_clawg_hook, sh_word,
    split_command, write_files, BlockStep, File, FileStep, Mode, Server, SetupError, Written, HOOK_TIMEOUT_SECS,
};

/// The agent id the bridge and the hooks are pinned to.
pub const AGENT: &str = "antigravity";

/// The start of a session, as Antigravity names it and as `clawg hook` takes it.
const SESSION_START: (&str, &str) = ("SessionStart", "session-start");

/// The events clawg installs a hook for, each as Antigravity names it and as
/// `clawg hook` takes it.
const HOOK_EVENTS: [(&str, &str); 3] = [
    SESSION_START,
    ("PreInvocation", "user-prompt-submit"),
    ("Stop", "stop"),
];

/// How Antigravity's files are expected to be laid out, as an error says it.
const LAYOUT: &str = "as Antigravity reads it";

/// The shell an Antigravity hook's command runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Posix,
    Cmd,
}

impl Shell {
    /// The one Antigravity runs a hook in on this system.
    pub const HOST: Shell = if cfg!(windows) { Shell::Cmd } else { Shell::Posix };

    /// The words of a command line as this shell splits it.
    pub fn words(self, command: &str) -> Vec<String> {
        match self {
            Shell::Posix => split_command(command),
            Shell::Cmd => split_cmd(command),
        }
    }
}

/// The words of a command line as `cmd /c` splits it: after an optional
/// leading `@` (echo suppressor used to prevent `cmd /c` quote stripping),
/// split on whitespace with double quotes grouping characters without
/// backslash escapes.
fn split_cmd(command: &str) -> Vec<String> {
    let command = command.trim_start();
    let command = command.strip_prefix('@').unwrap_or(command);
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut in_quotes = false;
    for c in command.chars() {
        match c {
            '"' => {
                in_word = true;
                in_quotes = !in_quotes;
            }
            c if c.is_whitespace() && !in_quotes => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    words
}

/// `word` as `cmd /c` reads it back: as it is when it has nothing outside
/// `[A-Za-z0-9/._-:\]`, else wrapped in double quotes with a leading `@`
/// (`@"<word>"`). Without `@`, `cmd /c` strips the first and last `"` whenever
/// the quoted path contains a `cmd` metacharacter (`&<>()@^|`, such as
/// `Program Files (x86)`), breaking the path or splitting on `&`; with `@`,
/// the command does not start with `"` so both `cmd /c <line>` and
/// `cmd /d /s /c "<line>"` preserve the quotes. A path holding `"` is refused
/// because `cmd /c` cannot escape it inside `"..."`. So is one with two `%`:
/// `cmd` reads what is between them as a variable even in quotes, and a line
/// given to `/c` has no way to escape it; a single `%` stays as it is.
fn cmd_word(word: &str) -> Result<String, SetupError> {
    if word.contains('"') {
        return Err(SetupError::QuotedExe(PathBuf::from(word)));
    }
    if word.matches('%').count() > 1 {
        return Err(SetupError::PercentExe(PathBuf::from(word)));
    }
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "/._-:\\".contains(c)) {
        return Ok(word.to_string());
    }
    Ok(format!("@\"{word}\""))
}

/// What `clawg hook` takes for Antigravity's `event_arg` and `profile`.
fn hook_args(event_arg: &'static str, profile: Profile) -> [&'static str; 8] {
    ["hook", event_arg, "--agent", AGENT, "--client", "antigravity", "--profile", profile.as_str()]
}

/// The command line of the hook for `event_arg`, for the shell Antigravity
/// runs it in (`sh -c` on Unix, `cmd /c` on Windows).
pub fn hook_line(exe: &str, event_arg: &'static str, profile: Profile, shell: Shell) -> Result<String, SetupError> {
    let args = hook_args(event_arg, profile).join(" ");
    let program = match shell {
        Shell::Posix => sh_word(exe),
        Shell::Cmd => cmd_word(exe)?,
    };
    Ok(format!("{program} {args}"))
}

/// Whether an entry of an event is clawg's for `event_arg` and `profile`.
fn is_clawg_hook(hook: &Value, event_arg: &str, profile: Profile, shell: Shell) -> bool {
    let Some(command) = hook.get("command").and_then(Value::as_str) else { return false };
    runs_clawg_hook(&shell.words(command), event_arg, profile)
}

/// Everything setup decides from, read before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The binary the server and the hooks will run.
    pub exe: PathBuf,
    pub profile: Profile,
    /// `~/.gemini/config/mcp_config.json`, where the server goes.
    pub servers: File,
    /// `~/.gemini/config/hooks.json`, where the hooks go.
    pub hooks: File,
    /// `~/.gemini/config/GEMINI.md`, where the protocol block goes.
    pub instructions: File,
    /// The profile's preferred language, which the block and report speak.
    pub language: Option<Lang>,
    /// The version of the binary that writes the block, which its stamp names.
    pub version: Version,
    /// The variant of the block the person asked for; `None` keeps the one
    /// chosen before, or the default.
    pub protocol: Option<Variant>,
}

/// What happens to the server or to one event's hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Add,
    Unchanged,
    Remove,
    Absent,
    /// Something of clawg's, or not, that differs from the plan, shown as found.
    Conflict(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub mode: Mode,
    /// The profile's server name, under `mcpServers` and as the `hooks.json` group key.
    pub server: &'static str,
    pub server_step: Step,
    pub servers: FileStep,
    /// The step of each event's hook, by the event as Antigravity names it.
    pub hook_steps: Vec<(&'static str, Step)>,
    pub hooks: FileStep,
    pub block: BlockStep,
    /// The variant the block holds once installed; `None` when removing.
    pub variant: Option<Variant>,
    pub instructions: FileStep,
}

/// Decides every step from what was read, the hooks' lines for `shell`.
/// Fails, so that nothing is written, when a file cannot be understood.
pub fn plan(state: &State, mode: Mode, shell: Shell) -> Result<Plan, SetupError> {
    let exe = exe_text(&state.exe)?;
    let mut servers = parse_object(&state.servers, LAYOUT)?;
    let mut hooks = parse_object(&state.hooks, LAYOUT)?;
    let group_key = state.profile.mcp_server_name();
    validate_hooks_group(hooks.as_ref(), group_key, &state.hooks.path)?;

    let server = Server {
        name: group_key,
        command: exe.to_string(),
        args: ["mcp", "--profile", state.profile.as_str(), "--agent", AGENT].map(String::from).to_vec(),
    };
    let server_step = server_step(&mut servers, &server, mode, &state.servers.path)?;

    let mut hook_steps = Vec::new();
    for (event, arg) in HOOK_EVENTS {
        let line = hook_line(exe, arg, state.profile, shell)?;
        let planned = serde_json::json!({ "type": "command", "command": line, "timeout": HOOK_TIMEOUT_SECS });
        let step = hook_step(&mut hooks, group_key, (event, arg), &planned, mode, state.profile, shell);
        hook_steps.push((event, step));
    }

    let other = match state.profile {
        Profile::Dev => Profile::Prod,
        Profile::Prod => Profile::Dev,
    };
    let other_registered = servers
        .as_ref()
        .and_then(|s| s.get("mcpServers"))
        .and_then(|m| m.get(other.mcp_server_name()))
        .is_some_and(is_clawg_server);
    let (block, instructions, variant) = match mode {
        Mode::Install => {
            let (step, file, variant) = install_block(&state.instructions, state.language, state.version, state.protocol)?;
            (step, file, Some(variant))
        }
        Mode::Remove if other_registered => {
            find_block(&state.instructions)?;
            (BlockStep::Kept, FileStep::Unchanged, None)
        }
        Mode::Remove => {
            let (step, file) = remove_block(&state.instructions)?;
            (step, file, None)
        }
    };

    let changes = |step: &Step| matches!(step, Step::Add | Step::Remove);
    let write = |changed: bool, map: Option<Map<String, Value>>| {
        if !changed {
            return FileStep::Unchanged;
        }
        FileStep::Write(serde_json::to_string_pretty(&Value::Object(map.unwrap_or_default())).expect("a JSON value serializes") + "\n")
    };
    Ok(Plan {
        mode,
        server: server.name,
        servers: write(changes(&server_step), servers),
        server_step,
        hooks: write(hook_steps.iter().any(|(_, step)| changes(step)), hooks),
        hook_steps,
        block,
        variant,
        instructions,
    })
}

/// Checks that the profile's own group and any of clawg's events inside it
/// have the JSON shape Antigravity expects, before anything is changed.
fn validate_hooks_group(hooks: Option<&Map<String, Value>>, group_key: &str, path: &Path) -> Result<(), SetupError> {
    let Some(group_val) = hooks.and_then(|map| map.get(group_key)) else { return Ok(()) };
    let group = group_val.as_object().ok_or_else(|| SetupError::Unexpected {
        path: path.to_path_buf(),
        layout: LAYOUT,
        what: "the profile's hook group is not an object",
    })?;
    for (event, _) in HOOK_EVENTS {
        if let Some(val) = group.get(event) {
            if !val.is_array() {
                return Err(SetupError::Unexpected {
                    path: path.to_path_buf(),
                    layout: LAYOUT,
                    what: "an event under a hook group is not a list",
                });
            }
        }
    }
    Ok(())
}

/// The profile's entry under `mcpServers`: added, left, taken away or found
/// to be something else. `servers` is the file's object, changed in place.
fn server_step(servers: &mut Option<Map<String, Value>>, planned: &Server, mode: Mode, path: &Path) -> Result<Step, SetupError> {
    let unexpected = || SetupError::Unexpected { path: path.to_path_buf(), layout: LAYOUT, what: "`mcpServers` is not an object" };
    let entries = match servers.as_mut().and_then(|s| s.get_mut("mcpServers")) {
        Some(entries) => Some(entries.as_object_mut().ok_or_else(unexpected)?),
        None => None,
    };
    let found = entries.as_ref().and_then(|e| e.get(planned.name));
    Ok(match (mode, found) {
        (Mode::Install, None) => {
            let entry = serde_json::json!({ "command": planned.command, "args": planned.args });
            let servers = servers.get_or_insert_with(Map::new);
            let entries = servers.entry("mcpServers").or_insert_with(|| Value::Object(Map::new()));
            entries.as_object_mut().expect("checked above").insert(planned.name.into(), entry);
            Step::Add
        }
        (Mode::Install, Some(entry)) if matches_server(entry, planned) => Step::Unchanged,
        (Mode::Remove, None) => Step::Absent,
        (Mode::Remove, Some(entry)) if is_clawg_server(entry) => {
            let servers = servers.as_mut().expect("found in it");
            let entries = servers.get_mut("mcpServers").and_then(Value::as_object_mut).expect("found in it");
            entries.remove(planned.name);
            if entries.is_empty() {
                servers.remove("mcpServers");
            }
            Step::Remove
        }
        (_, Some(entry)) => Step::Conflict(describe_command(entry)),
    })
}

/// clawg's entry under one event of `hooks.json`: added under `group_key`,
/// left, taken away from whichever group holds it, or found to be another of
/// clawg's (in any top-level group).
fn hook_step(
    hooks: &mut Option<Map<String, Value>>,
    group_key: &str,
    (event, event_arg): (&str, &str),
    planned: &Value,
    mode: Mode,
    profile: Profile,
    shell: Shell,
) -> Step {
    let ours = |hook: &&Value| is_clawg_hook(hook, event_arg, profile, shell);
    match mode {
        Mode::Install => {
            let (mut installed, mut other) = (false, None);
            if let Some(map) = hooks.as_ref() {
                for group in map.values().filter_map(Value::as_object) {
                    let Some(listed) = group.get(event).and_then(Value::as_array) else { continue };
                    for hook in listed.iter().filter(ours) {
                        if hook.get("type").and_then(Value::as_str) == Some("command")
                            && hook.get("command") == planned.get("command")
                        {
                            installed = true;
                        } else if other.is_none() {
                            other = Some(hook.get("command").and_then(Value::as_str).unwrap_or_default().to_string());
                        }
                    }
                }
            }
            if let Some(other) = other {
                return Step::Conflict(other);
            }
            if installed {
                return Step::Unchanged;
            }
            let map = hooks.get_or_insert_with(Map::new);
            let group = map
                .entry(group_key)
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
                .expect("validated above");
            let listed = group
                .entry(event)
                .or_insert_with(|| Value::Array(Vec::new()))
                .as_array_mut()
                .expect("validated above");
            listed.push(planned.clone());
            Step::Add
        }
        Mode::Remove => {
            let Some(map) = hooks.as_mut() else { return Step::Absent };
            let mut removed = false;
            let mut emptied_groups = Vec::new();
            for (name, value) in map.iter_mut() {
                let Some(group) = value.as_object_mut() else { continue };
                let Some(listed) = group.get_mut(event).and_then(Value::as_array_mut) else { continue };
                let before = listed.len();
                listed.retain(|hook| !ours(&hook));
                if listed.len() != before {
                    removed = true;
                    if listed.is_empty() {
                        group.remove(event);
                    }
                    if group.is_empty() {
                        emptied_groups.push(name.clone());
                    }
                }
            }
            for name in emptied_groups {
                map.remove(&name);
            }
            if removed {
                Step::Remove
            } else {
                Step::Absent
            }
        }
    }
}

/// Where Antigravity keeps its global configuration:
/// `~/.gemini/config/mcp_config.json`, `hooks.json` and `GEMINI.md`.
pub fn locations(home: Option<&Path>) -> Result<(PathBuf, PathBuf, PathBuf), SetupError> {
    let dir = home.ok_or(SetupError::NoHome)?.join(".gemini").join("config");
    Ok((dir.join("mcp_config.json"), dir.join("hooks.json"), dir.join("GEMINI.md")))
}

/// Whether `text`, a `hooks.json`, has `profile`'s hook under `SessionStart`.
fn installed_in(text: &str, profile: Profile, shell: Shell) -> bool {
    let (event, event_arg) = SESSION_START;
    let Ok(Value::Object(file)) = serde_json::from_str::<Value>(text) else { return false };
    file.values().filter_map(Value::as_object).any(|group| {
        group
            .get(event)
            .and_then(Value::as_array)
            .is_some_and(|listed| listed.iter().any(|hook| is_clawg_hook(hook, event_arg, profile, shell)))
    })
}

/// Whether the `hooks.json` under `home` has the `SessionStart` hook `setup
/// antigravity` writes for `profile`, the one whose runs are recorded; a
/// missing or unreadable file says no.
pub fn hook_installed(home: Option<&Path>, profile: Profile) -> bool {
    let Ok((_, hooks, _)) = locations(home) else { return false };
    std::fs::read_to_string(hooks).is_ok_and(|text| installed_in(&text, profile, Shell::HOST))
}

/// Reads what [`plan`] decides from, the preferred language from `data_dir`.
pub fn read_state(
    exe: PathBuf,
    profile: Profile,
    home: Option<&Path>,
    data_dir: &Path,
    protocol: Option<Variant>,
) -> Result<State, SetupError> {
    let (servers, hooks, instructions) = locations(home)?;
    Ok(State {
        exe,
        profile,
        servers: read(servers)?,
        hooks: read(hooks)?,
        instructions: read(instructions)?,
        language: preferences::language_in(data_dir),
        version: own_version()?,
        protocol,
    })
}

/// Carries the plan out: each file that changes, copied first to
/// `<data>/backups/setup` and written through a temporary file.
pub fn apply(plan: &Plan, state: &State, base_dir: &Path, now_ms: i64) -> Written {
    let files = [
        (&plan.servers, &state.servers, copy_name(&state.servers.path)),
        (&plan.hooks, &state.hooks, copy_name(&state.hooks.path)),
        (&plan.instructions, &state.instructions, copy_name(&state.instructions.path)),
    ];
    write_files(&files, base_dir, now_ms)
}

/// The report, one line per step, and the exit code: 1 when a step did not
/// end as planned (a conflict, a failure). It speaks the profile's preferred
/// language; the paths and names it gives do not change.
pub fn report(plan: &Plan, state: &State, written: Option<&Written>) -> (String, u8) {
    let lang = state.language.unwrap_or(Lang::En);
    let dry = written.is_none();
    let will = |en: (&str, &str), es: (&str, &str)| done_or_planned(lang, dry, en, es);
    let mut incomplete = false;
    let mut lines = Vec::new();

    let name = plan.server;
    let servers = state.servers.path.display();
    let server = match &plan.server_step {
        Step::Add => will(("added", "add it"), ("agregado", "se agregaría")),
        Step::Remove => will(("removed", "remove it"), ("quitado", "se quitaría")),
        Step::Unchanged => match lang {
            Lang::En => "already there".to_string(),
            Lang::Es => "ya está".to_string(),
        },
        Step::Absent => match lang {
            Lang::En => "not there".to_string(),
            Lang::Es => "no está".to_string(),
        },
        Step::Conflict(found) => {
            incomplete = true;
            match (plan.mode, lang) {
                (Mode::Install, Lang::En) => format!(
                    "registered as `{found}`; left as it is (`clawg setup antigravity --remove` takes away a clawg \
                     registration, and any other is edited in the file)"
                ),
                (Mode::Install, Lang::Es) => format!(
                    "registrado como `{found}`; queda como está (`clawg setup antigravity --remove` quita un registro de \
                     clawg, y cualquier otro se edita en el archivo)"
                ),
                (Mode::Remove, Lang::En) => format!("registered as `{found}`; left as it is (it is not clawg's)"),
                (Mode::Remove, Lang::Es) => format!("registrado como `{found}`; queda como está (no es de clawg)"),
            }
        }
    };
    lines.push(match lang {
        Lang::En => format!("mcp server {name} in {servers}: {server}"),
        Lang::Es => format!("servidor mcp {name} en {servers}: {server}"),
    });

    let hooks = state.hooks.path.display();
    for (event, step) in &plan.hook_steps {
        let hook = match step {
            Step::Add => will(("added", "add it"), ("agregado", "se agregaría")),
            Step::Remove => will(("removed", "remove it"), ("quitado", "se quitaría")),
            Step::Unchanged => match lang {
                Lang::En => "already there".to_string(),
                Lang::Es => "ya está".to_string(),
            },
            Step::Absent => match lang {
                Lang::En => "none of clawg's".to_string(),
                Lang::Es => "ninguno de clawg".to_string(),
            },
            Step::Conflict(found) => {
                incomplete = true;
                match lang {
                    Lang::En => format!(
                        "another clawg hook is there, `{found}`; left as it is (`clawg setup antigravity --remove` takes it away)"
                    ),
                    Lang::Es => {
                        format!("hay otro hook de clawg, `{found}`; queda como está (`clawg setup antigravity --remove` lo quita)")
                    }
                }
            }
        };
        lines.push(match lang {
            Lang::En => format!("{event} hook in {hooks}: {hook}"),
            Lang::Es => format!("hook {event} en {hooks}: {hook}"),
        });
    }

    lines.push(block_line(lang, dry, plan.block, plan.variant, &state.instructions.path));

    if let Some(written) = written {
        incomplete |= file_lines(lang, &written.backups, &written.pruned, &written.failures, &mut lines);
    }
    let changed =
        plan.servers != FileStep::Unchanged || plan.hooks != FileStep::Unchanged || plan.instructions != FileStep::Unchanged;
    if changed && !dry {
        lines.push(
            match lang {
                Lang::En => "Restart Antigravity for the change to take effect.",
                Lang::Es => "Reinicia Antigravity para que el cambio tenga efecto.",
            }
            .to_string(),
        );
    }
    (lines.join("\n"), if incomplete { 1 } else { 0 })
}

/// `clawg setup antigravity` from start to end, given where things are.
pub fn run_in(
    state: State,
    mode: Mode,
    dry_run: bool,
    shell: Shell,
    base_dir: &Path,
    now_ms: i64,
) -> Result<(String, u8), SetupError> {
    let plan = plan(&state, mode, shell)?;
    let written = (!dry_run).then(|| apply(&plan, &state, base_dir, now_ms));
    Ok(report(&plan, &state, written.as_ref()))
}

/// `clawg setup antigravity` for `profile`, reading the process's environment:
/// the running binary and the home directory.
pub fn run(profile: Profile, mode: Mode, dry_run: bool, protocol: Option<Variant>) -> Result<(String, u8), SetupError> {
    let base_dir = clawg_core::paths::data_dir(profile).map_err(|_| SetupError::NoHome)?;
    let home = clawg_core::paths::home_dir();
    let state = read_state(current_exe()?, profile, home.as_deref(), &base_dir, protocol)?;
    run_in(state, mode, dry_run, Shell::HOST, &base_dir, now_ms())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::setup::{block, read, sh_word, Stamp, BEGIN_MARKER, END_MARKER, HOOK_TIMEOUT_SECS};
    use crate::update::plan::stamp;

    const V1: Version = Version { major: 0, minor: 110, patch: 0 };

    fn exe() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\tools\clawg.exe")
        } else {
            PathBuf::from("/opt/clawg/clawg")
        }
    }

    fn file(name: &str, text: Option<&str>) -> File {
        File { path: PathBuf::from(name), text: text.map(String::from) }
    }

    fn state(servers: Option<&str>, hooks: Option<&str>, instructions: Option<&str>) -> State {
        State {
            exe: exe(),
            profile: Profile::Dev,
            servers: file("mcp_config.json", servers),
            hooks: file("hooks.json", hooks),
            instructions: file("GEMINI.md", instructions),
            language: None,
            version: V1,
            protocol: None,
        }
    }

    fn state_in(dir: &Path) -> State {
        State {
            servers: read(dir.join("mcp_config.json")).unwrap(),
            hooks: read(dir.join("hooks.json")).unwrap(),
            instructions: read(dir.join("GEMINI.md")).unwrap(),
            ..state(None, None, None)
        }
    }

    fn written(step: &FileStep) -> &str {
        match step {
            FileStep::Write(text) => text,
            other => panic!("expected a write, got {other:?}"),
        }
    }

    fn after(before: Option<&str>, step: &FileStep) -> Option<String> {
        match step {
            FileStep::Write(text) => Some(text.clone()),
            FileStep::Delete => None,
            FileStep::Unchanged => before.map(String::from),
        }
    }

    fn json(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    fn pretty(value: &Value) -> String {
        serde_json::to_string_pretty(value).unwrap() + "\n"
    }

    fn planned_server() -> Value {
        serde_json::json!({
            "command": exe().to_str().unwrap(),
            "args": ["mcp", "--profile", "dev", "--agent", "antigravity"]
        })
    }

    fn planned_hook(event_arg: &'static str, shell: Shell) -> Value {
        serde_json::json!({
            "type": "command",
            "command": hook_line(exe().to_str().unwrap(), event_arg, Profile::Dev, shell).unwrap(),
            "timeout": HOOK_TIMEOUT_SECS
        })
    }

    fn hook_steps(plan: &Plan) -> Vec<&Step> {
        assert_eq!(
            plan.hook_steps.iter().map(|(event, _)| *event).collect::<Vec<_>>(),
            ["SessionStart", "PreInvocation", "Stop"]
        );
        plan.hook_steps.iter().map(|(_, step)| step).collect()
    }

    const START_ARGS: &str = "hook session-start --agent antigravity --client antigravity --profile dev";
    const PRE_ARGS: &str = "hook user-prompt-submit --agent antigravity --client antigravity --profile dev";
    const STOP_ARGS: &str = "hook stop --agent antigravity --client antigravity --profile dev";

    #[test]
    fn an_empty_state_plans_the_server_the_hooks_and_the_block() {
        let plan = plan(&state(None, None, None), Mode::Install, Shell::Posix).unwrap();
        assert_eq!(plan.server_step, Step::Add);
        assert_eq!(hook_steps(&plan), [&Step::Add, &Step::Add, &Step::Add]);
        assert_eq!(plan.block, BlockStep::Added);
        assert_eq!(plan.variant, Some(Variant::Lean));
        assert_eq!(
            json(written(&plan.servers)),
            serde_json::json!({ "mcpServers": { "clawg-dev": planned_server() } })
        );
        let hooks = json(written(&plan.hooks));
        assert_eq!(
            hooks,
            serde_json::json!({
                "clawg-dev": {
                    "SessionStart": [planned_hook("session-start", Shell::Posix)],
                    "PreInvocation": [planned_hook("user-prompt-submit", Shell::Posix)],
                    "Stop": [planned_hook("stop", Shell::Posix)]
                }
            })
        );
        assert_eq!(
            hooks["clawg-dev"]["PreInvocation"][0]["command"],
            format!("{} {PRE_ARGS}", sh_word(exe().to_str().unwrap()))
        );
        let md = written(&plan.instructions);
        assert!(md.starts_with(&format!("{BEGIN_MARKER}\n<!-- clawg 0.110.0 -->\n")));
        assert!(md.ends_with(&format!("{END_MARKER}\n")));
        assert_eq!(md, block("\n", None, Variant::Lean, Stamp { version: V1, choice: None }) + "\n");
    }

    #[test]
    fn a_relative_binary_path_is_refused() {
        let s = State { exe: PathBuf::from("target/debug/clawg"), ..state(None, None, None) };
        assert!(matches!(plan(&s, Mode::Install, Shell::Posix), Err(SetupError::RelativeExe(_))));
        let quoted = State { exe: PathBuf::from(r#"C:\bad"dir\clawg.exe"#), ..state(None, None, None) };
        let res = hook_line(quoted.exe.to_str().unwrap(), "session-start", Profile::Dev, Shell::Cmd);
        assert!(matches!(res, Err(SetupError::QuotedExe(_))));
    }

    #[test]
    fn a_path_cmd_would_expand_is_refused_before_anything_is_planned() {
        let exe = std::env::temp_dir().join("%OS%").join("clawg.exe");
        let s = State { exe, ..state(None, None, None) };
        for mode in [Mode::Install, Mode::Remove] {
            assert!(matches!(plan(&s, mode, Shell::Cmd), Err(SetupError::PercentExe(_))), "{mode:?}");
        }
        assert!(plan(&s, Mode::Install, Shell::Posix).is_ok(), "sh reads no variable there");
        let one = hook_line(r"C:\100% mine\clawg.exe", "session-start", Profile::Dev, Shell::Cmd).unwrap();
        assert_eq!(one, format!(r#"@"C:\100% mine\clawg.exe" {START_ARGS}"#));
    }

    /// Runs `line` as Antigravity does on Windows and gives what it printed.
    #[cfg(windows)]
    fn run_by_cmd(line: &str) -> String {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("cmd.exe").raw_arg("/c ").raw_arg(line).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[cfg(windows)]
    #[test]
    fn cmd_runs_a_path_with_one_percent_and_not_one_with_a_variable() {
        let dir = tempfile::tempdir().unwrap();
        let program_in = |folder: &str| {
            let folder = dir.path().join(folder);
            std::fs::create_dir(&folder).unwrap();
            let program = folder.join("clawg.cmd");
            std::fs::write(&program, "@echo ran %*\r\n").unwrap();
            program.to_str().unwrap().to_owned()
        };

        let single = program_in("100% mine");
        let line = hook_line(&single, "session-start", Profile::Dev, Shell::Cmd).unwrap();
        assert_eq!(run_by_cmd(&line).trim(), format!("ran {START_ARGS}"), "{line}");

        let paired = program_in("%OS%");
        assert!(matches!(hook_line(&paired, "session-start", Profile::Dev, Shell::Cmd), Err(SetupError::PercentExe(_))));
        assert_eq!(run_by_cmd(&format!("@\"{paired}\" {START_ARGS}")), "", "quotes do not keep cmd from expanding it");
    }

    #[test]
    fn an_invalid_file_writes_nothing() {
        let valid = r#"{"mcpServers":{}}"#;
        for (servers, hooks, named) in [
            (Some(valid), Some(r#"{"clawg-dev": {"#), "hooks.json"),
            (Some(r#"{"mcpServers": "#), None, "mcp_config.json"),
            (Some("[]"), None, "mcp_config.json"),
            (Some(r#"{"mcpServers":[]}"#), None, "mcp_config.json"),
            (Some(valid), Some("[]"), "hooks.json"),
            (Some(valid), Some(r#"{"clawg-dev":[]}"#), "hooks.json"),
            (Some(valid), Some(r#"{"clawg-dev":{"SessionStart":{}}}"#), "hooks.json"),
            (Some(valid), Some(r#"{"clawg-dev":{"PreInvocation":{}}}"#), "hooks.json"),
            (Some(valid), Some(r#"{"clawg-dev":{"Stop":{}}}"#), "hooks.json"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            for (name, text) in [("mcp_config.json", servers), ("hooks.json", hooks)] {
                if let Some(text) = text {
                    std::fs::write(dir.path().join(name), text).unwrap();
                }
            }
            let data = dir.path().join("data");
            for mode in [Mode::Install, Mode::Remove] {
                let err = run_in(state_in(dir.path()), mode, false, Shell::Posix, &data, 0).unwrap_err();
                assert!(err.to_string().contains(named), "{servers:?} {hooks:?}: {err}");
            }
            assert_eq!(std::fs::read_to_string(dir.path().join("mcp_config.json")).ok().as_deref(), servers);
            assert_eq!(std::fs::read_to_string(dir.path().join("hooks.json")).ok().as_deref(), hooks);
            assert!(!dir.path().join("GEMINI.md").exists(), "GEMINI.md was not created");
            assert!(!data.exists(), "no copy was made");
        }
    }

    #[test]
    fn a_lone_marker_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::write(dir.path().join("GEMINI.md"), format!("# Mine\n{BEGIN_MARKER}\n")).unwrap();
        for mode in [Mode::Install, Mode::Remove] {
            let err = run_in(state_in(dir.path()), mode, false, Shell::Posix, &data, 0).unwrap_err();
            assert!(matches!(err, SetupError::LoneMarker { .. }), "{err}");
        }
        assert!(!dir.path().join("mcp_config.json").exists());
        assert!(!dir.path().join("hooks.json").exists());
        assert!(!data.exists());
    }

    #[test]
    fn the_hook_line_is_written_for_the_shell_that_runs_it() {
        let start = |exe: &str, profile: Profile, shell: Shell| hook_line(exe, "session-start", profile, shell).unwrap();
        assert_eq!(start("/opt/clawg/clawg", Profile::Dev, Shell::Posix), format!("/opt/clawg/clawg {START_ARGS}"));
        assert_eq!(
            start("/home/Ana María/bin/clawg", Profile::Dev, Shell::Posix),
            format!("\"/home/Ana María/bin/clawg\" {START_ARGS}")
        );
        assert_eq!(start(r"C:\tools\clawg.exe", Profile::Dev, Shell::Cmd), format!(r"C:\tools\clawg.exe {START_ARGS}"));
        assert_eq!(
            start(r"C:\Users\Ana María\AppData\Local\Programs\clawg\clawg.exe", Profile::Dev, Shell::Cmd),
            format!(r#"@"C:\Users\Ana María\AppData\Local\Programs\clawg\clawg.exe" {START_ARGS}"#)
        );
        assert_eq!(
            start(r"C:\Program Files (x86)\clawg\clawg.exe", Profile::Dev, Shell::Cmd),
            format!(r#"@"C:\Program Files (x86)\clawg\clawg.exe" {START_ARGS}"#)
        );
        assert_eq!(
            start(r"C:\tools\clawg.exe", Profile::Prod, Shell::Cmd),
            r"C:\tools\clawg.exe hook session-start --agent antigravity --client antigravity --profile prod"
        );
        assert_eq!(
            hook_line("/opt/clawg/clawg", "user-prompt-submit", Profile::Dev, Shell::Posix).unwrap(),
            format!("/opt/clawg/clawg {PRE_ARGS}")
        );
        assert_eq!(
            hook_line(r"C:\tools\clawg.exe", "stop", Profile::Dev, Shell::Cmd).unwrap(),
            format!(r"C:\tools\clawg.exe {STOP_ARGS}")
        );
    }

    #[test]
    fn a_hook_line_reads_back_as_its_words() {
        let args: Vec<String> = START_ARGS.split(' ').map(String::from).collect();
        for (exe, shell) in [
            ("/opt/clawg/clawg", Shell::Posix),
            ("/home/Ana María/$HOME`x\"/clawg", Shell::Posix),
            (r"C:\tools\clawg.exe", Shell::Cmd),
            (r"C:\Users\Ana María\clawg.exe", Shell::Cmd),
            (r"C:\Program Files (x86)\clawg\clawg.exe", Shell::Cmd),
            (r"C:\a&b(c)\clawg.exe", Shell::Cmd),
        ] {
            let line = hook_line(exe, "session-start", Profile::Dev, shell).unwrap();
            let words = shell.words(&line);
            assert_eq!(words[0], exe, "{shell:?}: {line}");
            assert_eq!(words[1..], args[..], "{shell:?}: {line}");
        }
        assert_eq!(
            Shell::Cmd.words(r#""C:\old dir\clawg.exe" hook session-start --profile dev"#),
            [r"C:\old dir\clawg.exe", "hook", "session-start", "--profile", "dev"],
            "hand-quoted commands without @ are still recognized"
        );
    }

    #[test]
    fn foreign_entries_keep_their_order() {
        let servers = serde_json::json!({
            "mcpServers": {
                "github": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"] },
                "docs": { "serverUrl": "http://localhost:3000/mcp" }
            },
            "note": "mine"
        });
        let prod_start = hook_line("/opt/clawg/clawg", "session-start", Profile::Prod, Shell::Posix).unwrap();
        let hooks = serde_json::json!({
            "lint": { "AfterFileEdit": [{ "type": "command", "command": "./format.sh", "timeout": 10 }] },
            "clawg": { "SessionStart": [{ "type": "command", "command": prod_start, "timeout": 5 }] },
            "note": true
        });
        let s = state(Some(&pretty(&servers)), Some(&pretty(&hooks)), Some("# My rules\n"));
        let installed = plan(&s, Mode::Install, Shell::Posix).unwrap();

        let s_out = json(written(&installed.servers));
        assert_eq!(s_out.as_object().unwrap().keys().collect::<Vec<_>>(), ["mcpServers", "note"]);
        assert_eq!(s_out["mcpServers"].as_object().unwrap().keys().collect::<Vec<_>>(), ["github", "docs", "clawg-dev"]);
        assert_eq!(s_out["mcpServers"]["github"], servers["mcpServers"]["github"]);
        assert_eq!(s_out["mcpServers"]["docs"], servers["mcpServers"]["docs"]);

        let h_out = json(written(&installed.hooks));
        assert_eq!(h_out.as_object().unwrap().keys().collect::<Vec<_>>(), ["lint", "clawg", "note", "clawg-dev"]);
        assert_eq!(h_out["lint"], hooks["lint"]);
        assert_eq!(h_out["clawg"], hooks["clawg"]);

        let after_install = state(
            after(s.servers.text.as_deref(), &installed.servers).as_deref(),
            after(s.hooks.text.as_deref(), &installed.hooks).as_deref(),
            after(s.instructions.text.as_deref(), &installed.instructions).as_deref(),
        );
        let removed = plan(&after_install, Mode::Remove, Shell::Posix).unwrap();
        assert_eq!(written(&removed.servers), pretty(&servers));
        assert_eq!(written(&removed.hooks), pretty(&hooks));
    }

    #[test]
    fn a_second_run_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::write(dir.path().join("mcp_config.json"), r#"{"mcpServers":{"docs":{"serverUrl":"http://localhost:3000/mcp"}}}"#).unwrap();
        let (text, code) = run_in(state_in(dir.path()), Mode::Install, false, Shell::Posix, &data, 1).unwrap();
        assert_eq!(code, 0, "{text}");
        let read_bytes = |name: &str| std::fs::read(dir.path().join(name)).unwrap();
        let (servers, hooks, md) = (read_bytes("mcp_config.json"), read_bytes("hooks.json"), read_bytes("GEMINI.md"));
        let copies = || std::fs::read_dir(data.join("backups").join("setup")).unwrap().count();
        assert_eq!(copies(), 1, "the mcp_config.json that was there");

        let (text, code) = run_in(state_in(dir.path()), Mode::Install, false, Shell::Posix, &data, 2).unwrap();
        assert_eq!(code, 0, "{text}");
        assert_eq!(text.matches("already there").count(), 4, "server + 3 hooks: {text}");
        assert!(text.contains("up to date"), "{text}");
        assert!(!text.contains("Restart Antigravity"), "{text}");
        assert_eq!((read_bytes("mcp_config.json"), read_bytes("hooks.json"), read_bytes("GEMINI.md")), (servers, hooks, md));
        assert_eq!(copies(), 1, "nothing was copied again");
    }

    #[test]
    fn dry_run_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (text, code) = run_in(state_in(dir.path()), Mode::Install, true, Shell::Posix, dir.path(), 0).unwrap();
        assert_eq!(code, 0);
        assert_eq!(text.matches("would add it").count(), 5, "server + 3 hooks + block: {text}");
        for line in ["SessionStart hook in ", "PreInvocation hook in ", "Stop hook in ", "memory protocol in "] {
            assert!(text.contains(line), "{text}");
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn remove_after_setup_gives_back_the_files() {
        let servers = pretty(&serde_json::json!({ "mcpServers": { "docs": { "serverUrl": "http://localhost:3000/mcp" } } }));
        let hooks = pretty(&serde_json::json!({ "mine": { "SessionStart": [{ "type": "command", "command": "./start.sh" }] } }));
        let md = "# Mine\n\nKeep this.\n";
        for (servers, hooks, md) in [
            (None, None, None),
            (Some(servers.as_str()), Some(hooks.as_str()), Some(md)),
            (Some("{}"), Some("{}"), Some("")),
        ] {
            let installed = plan(&state(servers, hooks, md), Mode::Install, Shell::Posix).unwrap();
            let s = state(
                after(servers, &installed.servers).as_deref(),
                after(hooks, &installed.hooks).as_deref(),
                after(md, &installed.instructions).as_deref(),
            );
            let removed = plan(&s, Mode::Remove, Shell::Posix).unwrap();
            assert_eq!(removed.server_step, Step::Remove);
            assert_eq!(hook_steps(&removed), [&Step::Remove, &Step::Remove, &Step::Remove]);
            assert_eq!(removed.block, BlockStep::Removed);
            let servers_back = after(s.servers.text.as_deref(), &removed.servers).unwrap();
            let hooks_back = after(s.hooks.text.as_deref(), &removed.hooks).unwrap();
            let md_back = after(s.instructions.text.as_deref(), &removed.instructions);
            match servers {
                Some(text) if text.ends_with('\n') => assert_eq!(servers_back, text),
                _ => assert_eq!(servers_back, "{}\n", "{servers:?}"),
            }
            match hooks {
                Some(text) if text.ends_with('\n') => assert_eq!(hooks_back, text),
                _ => assert_eq!(hooks_back, "{}\n", "{hooks:?}"),
            }
            match md {
                Some(text) if !text.is_empty() => assert_eq!(md_back.as_deref(), Some(text)),
                _ => assert_eq!(removed.instructions, FileStep::Delete),
            }
        }
    }

    #[test]
    fn a_different_server_is_a_conflict() {
        let servers = r#"{"mcpServers":{"clawg-dev":{"command":"/old/clawg","args":["mcp","--profile","dev"]}}}"#;
        let s = state(Some(servers), None, None);
        let plan = plan(&s, Mode::Install, Shell::Posix).unwrap();
        assert_eq!(plan.server_step, Step::Conflict("/old/clawg mcp --profile dev".into()));
        assert_eq!(plan.servers, FileStep::Unchanged);
        assert_eq!(hook_steps(&plan), [&Step::Add, &Step::Add, &Step::Add], "the other steps still apply");
        assert_eq!(plan.block, BlockStep::Added);
        let (text, code) = report(&plan, &s, None);
        assert_eq!(code, 1, "{text}");
        assert!(text.contains("registered as `/old/clawg mcp --profile dev`; left as it is"), "{text}");
        assert!(text.contains("clawg setup antigravity --remove"), "{text}");
    }

    #[test]
    fn a_different_clawg_hook_is_a_conflict() {
        let other_group = "clawg hook session-start --agent claude-code --profile dev";
        let hooks = serde_json::json!({
            "custom": { "SessionStart": [{ "type": "command", "command": other_group, "timeout": 5 }] }
        })
        .to_string();
        let s = state(
            Some(&serde_json::json!({ "mcpServers": { "clawg-dev": planned_server() } }).to_string()),
            Some(&hooks),
            None,
        );
        let plan_ = plan(&s, Mode::Install, Shell::Posix).unwrap();
        assert_eq!(hook_steps(&plan_), [&Step::Conflict(other_group.into()), &Step::Add, &Step::Add]);
        let value = json(written(&plan_.hooks));
        assert_eq!(
            value["custom"]["SessionStart"],
            serde_json::json!([{ "type": "command", "command": other_group, "timeout": 5 }]),
            "the conflicting hook is not replaced"
        );
        assert!(value["clawg-dev"].get("SessionStart").is_none(), "no duplicate added under clawg-dev");
        assert_eq!(value["clawg-dev"]["PreInvocation"], serde_json::json!([planned_hook("user-prompt-submit", Shell::Posix)]));
        assert_eq!(value["clawg-dev"]["Stop"], serde_json::json!([planned_hook("stop", Shell::Posix)]));
        let (text, code) = report(&plan_, &s, None);
        assert_eq!(code, 1, "{text}");
        assert!(
            text.contains(&format!("SessionStart hook in hooks.json: another clawg hook is there, `{other_group}`; left as it is")),
            "{text}"
        );
        assert!(text.contains("clawg setup antigravity --remove"), "{text}");
        assert!(text.contains("PreInvocation hook in hooks.json: would add it"), "{text}");

        let moved = r#""C:\old\clawg.exe" hook stop --agent antigravity --client antigravity --profile=dev"#;
        let hooks = serde_json::json!({ "clawg-dev": { "Stop": [{ "type": "command", "command": moved, "timeout": 5 }] } }).to_string();
        let plan_ = plan(&state(None, Some(&hooks), None), Mode::Install, Shell::Cmd).unwrap();
        assert_eq!(hook_steps(&plan_), [&Step::Add, &Step::Add, &Step::Conflict(moved.into())]);
        let removing = plan(&state(None, Some(&hooks), None), Mode::Remove, Shell::Cmd).unwrap();
        assert_eq!(hook_steps(&removing), [&Step::Absent, &Step::Absent, &Step::Remove]);
        assert_eq!(json(written(&removing.hooks)), serde_json::json!({}));
    }

    #[test]
    fn remove_leaves_a_foreign_server() {
        let servers = r#"{"mcpServers":{"clawg-dev":{"command":"npx","args":["other-server"]}}}"#;
        let plan = plan(&state(Some(servers), None, None), Mode::Remove, Shell::Posix).unwrap();
        assert_eq!(plan.server_step, Step::Conflict("npx other-server".into()));
        assert_eq!(plan.servers, FileStep::Unchanged);
        assert_eq!(hook_steps(&plan), [&Step::Absent, &Step::Absent, &Step::Absent]);
        assert_eq!(plan.hooks, FileStep::Unchanged);
        assert_eq!(plan.block, BlockStep::Absent);
        assert_eq!(plan.instructions, FileStep::Unchanged);
    }

    #[test]
    fn the_protocol_option_writes_its_variant_and_a_run_without_it_keeps_it() {
        let s = State { protocol: Some(Variant::Short), ..state(None, None, None) };
        let installed = plan(&s, Mode::Install, Shell::Posix).unwrap();
        assert_eq!(installed.block, BlockStep::Added);
        assert_eq!(installed.variant, Some(Variant::Short));
        let md = written(&installed.instructions);
        assert!(md.contains("<!-- clawg 0.110.0 protocol=short -->"), "{md}");
        let (text, code) = report(&installed, &s, None);
        assert_eq!(code, 0, "{text}");
        assert!(text.contains("(protocol=short)"), "{text}");

        // A second run without --protocol keeps the chosen variant.
        let again_state = State {
            instructions: file("GEMINI.md", Some(md)),
            protocol: None,
            ..state(
                after(None, &installed.servers).as_deref(),
                after(None, &installed.hooks).as_deref(),
                None,
            )
        };
        let again = plan(&again_state, Mode::Install, Shell::Posix).unwrap();
        assert_eq!(again.block, BlockStep::Unchanged);
        assert_eq!(again.variant, Some(Variant::Short));
        assert_eq!(again.instructions, FileStep::Unchanged);

        // Switching to Spanish rewrites the block in Spanish while keeping `short`.
        let spanish_state = State { language: Some(Lang::Es), ..again_state };
        let spanish = plan(&spanish_state, Mode::Install, Shell::Posix).unwrap();
        assert_eq!(spanish.block, BlockStep::Rewritten);
        assert!(written(&spanish.instructions).contains("## Resumen de sesión"));
    }

    #[test]
    fn remove_keeps_the_block_while_the_other_profile_is_registered() {
        let servers = serde_json::json!({
            "mcpServers": {
                "clawg": { "command": "/opt/clawg/clawg", "args": ["mcp", "--profile", "prod", "--agent", "antigravity"] },
                "clawg-dev": planned_server()
            }
        })
        .to_string();
        let md = block("\n", None, Variant::Lean, Stamp { version: V1, choice: None }) + "\n";
        let s = state(Some(&servers), None, Some(&md));
        let plan_ = plan(&s, Mode::Remove, Shell::Posix).unwrap();
        assert_eq!(plan_.server_step, Step::Remove);
        assert_eq!(plan_.block, BlockStep::Kept);
        assert_eq!(plan_.instructions, FileStep::Unchanged);
        let (text, code) = report(&plan_, &s, None);
        assert_eq!(code, 0, "{text}");
        assert!(text.contains("kept, the other profile's server still uses it"), "{text}");
    }

    #[test]
    fn the_report_speaks_spanish() {
        let s = State { language: Some(Lang::Es), ..state(None, None, None) };
        let plan_ = plan(&s, Mode::Install, Shell::Posix).unwrap();
        let (dry, code) = report(&plan_, &s, None);
        assert_eq!(code, 0);
        for needed in [
            "servidor mcp clawg-dev en mcp_config.json: se agregaría",
            "hook SessionStart en hooks.json: se agregaría",
            "hook PreInvocation en hooks.json: se agregaría",
            "hook Stop en hooks.json: se agregaría",
            "protocolo de memoria en GEMINI.md: se agregaría (protocol=lean)",
        ] {
            assert!(dry.contains(needed), "missing {needed:?} in:\n{dry}");
        }
        let applied = Written { backups: vec![PathBuf::from("/b/mcp_config.json-1")], pruned: vec![], failures: vec![] };
        let (text, code) = report(&plan_, &s, Some(&applied));
        assert_eq!(code, 0);
        for needed in [
            ": agregado",
            "archivo anterior copiado a /b/mcp_config.json-1",
            "Reinicia Antigravity para que el cambio tenga efecto.",
        ] {
            assert!(text.contains(needed), "missing {needed:?} in:\n{text}");
        }
    }

    #[test]
    fn apply_copies_the_previous_file_first() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::write(dir.path().join("mcp_config.json"), r#"{"mcpServers":{}}"#).unwrap();
        let (text, code) = run_in(state_in(dir.path()), Mode::Install, false, Shell::Posix, &data, 1_700_000_000_000).unwrap();
        assert_eq!(code, 0, "{text}");
        let copy = data.join("backups").join("setup").join(format!("mcp_config.json-{}", stamp(1_700_000_000_000)));
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), r#"{"mcpServers":{}}"#);
        assert!(text.contains(&format!("previous file copied to {}", copy.display())), "{text}");
        assert_eq!(
            json(&std::fs::read_to_string(dir.path().join("mcp_config.json")).unwrap())["mcpServers"]["clawg-dev"],
            planned_server()
        );
        let mut names = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned());
        assert!(!names.any(|n| n.ends_with(".clawg-tmp")), "no temporary file is left");
    }

    #[test]
    fn the_session_start_hook_of_this_profile_is_found_in_hooks_json() {
        let ours = hook_line("/opt/clawg/clawg", "session-start", Profile::Dev, Shell::Posix).unwrap();
        let hooks = |command: &str| {
            serde_json::json!({
                "clawg-dev": {
                    "SessionStart": [{ "type": "command", "command": "other" }, { "type": "command", "command": command }]
                }
            })
            .to_string()
        };

        assert!(installed_in(&hooks(&ours), Profile::Dev, Shell::Posix));
        assert!(!installed_in(&hooks(&ours), Profile::Prod, Shell::Posix), "the other profile's hook is not ours");
        assert!(!installed_in(&hooks("echo hi"), Profile::Dev, Shell::Posix));
        let stop_alone = serde_json::json!({
            "clawg-dev": { "Stop": [planned_hook("stop", Shell::Posix)] }
        })
        .to_string();
        assert!(!installed_in(&stop_alone, Profile::Dev, Shell::Posix), "only the start of a session leaves runs");
        for text in ["", "not json", "[]", r#"{"clawg-dev":{"SessionStart":"x"}}"#, "{}"] {
            assert!(!installed_in(text, Profile::Dev, Shell::Posix), "{text:?}");
        }

        let home = tempfile::tempdir().unwrap();
        assert!(!hook_installed(Some(home.path()), Profile::Dev), "no file");
        assert!(!hook_installed(None, Profile::Dev), "no home");
        let (_, hooks_path, _) = locations(Some(home.path())).unwrap();
        std::fs::create_dir_all(hooks_path.parent().unwrap()).unwrap();
        let host_line = hook_line(exe().to_str().unwrap(), "session-start", Profile::Dev, Shell::HOST).unwrap();
        std::fs::write(&hooks_path, hooks(&host_line)).unwrap();
        assert!(hook_installed(Some(home.path()), Profile::Dev));
    }
}
