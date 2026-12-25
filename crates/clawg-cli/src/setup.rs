//! `clawg setup claude-code`: connect clawg to Claude Code in one command
//! that can be repeated and undone.
//!
//! Three things are installed: the MCP server, registered through Claude
//! Code's own CLI with the absolute path of this binary and a pinned agent id;
//! the lifecycle hooks in the user `settings.json`; and the memory protocol,
//! between markers, in the user `CLAUDE.md`. `.claude.json` is read to see
//! what is already registered but never written here: Claude Code rewrites it
//! while it runs, and it holds far more than servers.
//!
//! Everything is read first, a pure [`plan`] decides, and [`apply`] only
//! carries the plan out. Nothing that differs from the plan is replaced: a
//! server or a clawg hook that does not match is reported as a conflict, and
//! what is not clawg's is never touched. The one exception is the hook as
//! earlier versions of setup wrote it, a command line for a shell, which is
//! rewritten in place when it is exactly what setup wrote.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use clawg_core::paths::{backups_dir, Profile};
use clawg_core::private_dir::ensure_private_dir;
use serde_json::{Map, Value};

use crate::update::plan::stamp;

pub mod antigravity;
pub mod cursor;
pub mod local;
pub mod telemetry;

/// The agent id the bridge and the hooks are pinned to: the name Claude Code
/// reports of itself, so a user who never pinned it keeps their memories.
pub const AGENT: &str = "claude-code";

pub const BEGIN_MARKER: &str = "<!-- BEGIN CLAWG MEMORY PROTOCOL -->";
pub const END_MARKER: &str = "<!-- END CLAWG MEMORY PROTOCOL -->";

use clawg_core::preferences::{self, Lang};

use crate::mcp::protocol::{self, Variant};
use crate::update::version::Version;

const SESSION_START_MATCHER: &str = "startup|resume|clear|compact";

/// The tool whose calls the hooks after a tool see: the shell.
const SHELL_TOOL_MATCHER: &str = "Bash";

/// Seconds a hook may take before the client cancels it, above the three
/// seconds `clawg hook` gives itself.
const HOOK_TIMEOUT_SECS: u64 = 5;

/// The client lifecycle events `clawg hook` answers, as the client names
/// them and as `clawg hook` takes them, with the matcher of the group that
/// holds each one's hook: none runs it for everything.
const HOOK_EVENTS: [(&str, &str, Option<&str>); 6] = [
    ("SessionStart", "session-start", Some(SESSION_START_MATCHER)),
    ("UserPromptSubmit", "user-prompt-submit", None),
    ("SessionEnd", "session-end", None),
    ("PostToolUse", "post-tool-use", Some(SHELL_TOOL_MATCHER)),
    ("PostToolUseFailure", "post-tool-use-failure", Some(SHELL_TOOL_MATCHER)),
    ("Stop", "stop", None),
];

/// Copies of each file kept in `backups/setup`, the newest.
const KEPT_COPIES: usize = 5;

/// How a file this module reads is expected to be laid out, as an error says it.
const CLAUDE_LAYOUT: &str = "as Claude Code writes it";

/// Whether setup installs or takes away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Install,
    Remove,
}

/// One configuration file: where it is and its text, `None` when missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    pub text: Option<String>,
}

/// Everything setup decides from, read before anything is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The binary the server and the hooks will run.
    pub exe: PathBuf,
    pub profile: Profile,
    /// `.claude.json`, where Claude Code keeps the user's servers.
    pub servers: File,
    /// The user `settings.json`, where the hooks go.
    pub settings: File,
    /// The user `CLAUDE.md`, where the protocol goes.
    pub instructions: File,
    /// The profile's preferred language, which the protocol's rules name.
    pub language: Option<Lang>,
    /// The version of the binary that writes the block, which its stamp names.
    pub version: Version,
    /// The variant of the block the person asked for; `None` keeps the one
    /// chosen before, or the default.
    pub protocol: Option<Variant>,
    /// What the usage telemetry is decided from.
    pub telemetry: telemetry::Telemetry,
}

#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    #[error("the version of this clawg binary, {0:?}, is not of the form X.Y.Z")]
    OwnVersion(String),
    #[error("the path of this clawg binary, {0}, is not absolute; run clawg by its full path")]
    RelativeExe(PathBuf),
    #[error("the path of this clawg binary, {0}, is not valid Unicode")]
    NonUnicodeExe(PathBuf),
    #[error(
        "this clawg binary, {0}, is not named clawg, the name setup finds its own server and hooks by; rename it to clawg \
         (clawg.exe on Windows), nothing was changed"
    )]
    RenamedExe(PathBuf),
    #[error("the path of this clawg binary, {0}, contains a double quote, which cmd.exe cannot quote")]
    QuotedExe(PathBuf),
    #[error(
        "the path of this clawg binary, {0}, contains two percent signs, and cmd.exe would read what is between them as a \
         variable; move clawg to another folder, nothing was changed"
    )]
    PercentExe(PathBuf),
    #[error("cannot locate the running clawg binary: {0}")]
    CurrentExe(std::io::Error),
    #[error("cannot find the home directory")]
    NoHome,
    #[error("cannot read {path}: {source}; nothing was changed")]
    Read { path: PathBuf, source: std::io::Error },
    #[error("{path} is not valid JSON ({source}); nothing was changed")]
    InvalidJson { path: PathBuf, source: serde_json::Error },
    #[error("{path} is not laid out {layout} ({what}); nothing was changed")]
    Unexpected { path: PathBuf, layout: &'static str, what: &'static str },
    #[error("{path} has one clawg protocol marker without the other; fix or remove it by hand, nothing was changed")]
    LoneMarker { path: PathBuf },
    #[error("{0} is not a folder; nothing was changed")]
    NotAFolder(PathBuf),
    #[error(
        "{0} is the home directory, whose .claude holds the user's own settings; run it in the project's folder or pass \
         --path, nothing was changed"
    )]
    HomeFolder(PathBuf),
    #[error("--protocol chooses the block of Claude Code's CLAUDE.md, and Cursor has no protocol block")]
    ProtocolForCursor,
    #[error("--telemetry turns on Claude Code's usage telemetry, and Cursor reports no usage")]
    TelemetryForCursor,
    #[error("--local and --path put Claude Code's hooks in one folder; `clawg setup cursor` installs Cursor's for the user")]
    FolderForCursor,
    #[error("--telemetry turns on Claude Code's usage telemetry; `clawg setup antigravity` does not support it")]
    TelemetryForAntigravity,
    #[error("--local and --path put Claude Code's hooks in one folder; `clawg setup antigravity` installs Antigravity's for the user")]
    FolderForAntigravity,
}

/// The registration of the profile's MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub name: &'static str,
    pub command: String,
    pub args: Vec<String>,
}

impl Server {
    fn planned(exe: &str, profile: Profile) -> Server {
        Server {
            name: profile.mcp_server_name(),
            command: exe.to_string(),
            args: ["mcp", "--profile", profile.as_str(), "--agent", AGENT].map(String::from).to_vec(),
        }
    }

    /// The arguments `claude` takes to register it for the user.
    pub fn add_args(&self) -> Vec<String> {
        let mut args: Vec<String> = ["mcp", "add", "--scope", "user", self.name, "--"].map(String::from).to_vec();
        args.push(self.command.clone());
        args.extend(self.args.iter().cloned());
        args
    }

    pub fn remove_args(&self) -> Vec<String> {
        ["mcp", "remove", "--scope", "user", self.name].map(String::from).to_vec()
    }

    /// The registration as a command line a user can paste.
    pub fn add_line(&self) -> String {
        let mut line = format!("claude mcp add --scope user {} -- {}", self.name, display_word(&self.command));
        for arg in &self.args {
            line.push(' ');
            line.push_str(arg);
        }
        line
    }
}

/// What happens to the MCP server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerStep {
    Add,
    Unchanged,
    Remove,
    Absent,
    /// Registered under the profile's name with something else, shown as found.
    Conflict(String),
}

/// What happens to one file: its new text, its removal, or nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileStep {
    Write(String),
    Delete,
    Unchanged,
}

/// What happens to the hooks, event by event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HooksStep {
    pub added: Vec<&'static str>,
    pub unchanged: Vec<&'static str>,
    pub removed: Vec<&'static str>,
    /// Events whose hook, as earlier versions of setup wrote it, is rewritten.
    pub migrated: Vec<&'static str>,
    /// Events holding a clawg hook of this profile that differs from the plan,
    /// with its command.
    pub conflicts: Vec<(&'static str, String)>,
}

/// What happens to the protocol block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockStep {
    Added,
    Rewritten,
    Unchanged,
    Removed,
    Absent,
    /// Left for the other profile's server, still registered.
    Kept,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub mode: Mode,
    pub server: Server,
    pub server_step: ServerStep,
    pub hooks: HooksStep,
    pub settings: FileStep,
    pub block: BlockStep,
    /// The variant the block holds once installed; `None` when removing.
    pub variant: Option<Variant>,
    pub instructions: FileStep,
    pub telemetry: telemetry::TelemetryPlan,
}

/// Decides every step from what was read. Fails, so that nothing is written,
/// when a file cannot be understood.
pub fn plan(state: &State, mode: Mode) -> Result<Plan, SetupError> {
    let exe = exe_text(&state.exe)?;
    let server = Server::planned(exe, state.profile);
    let servers = parse_object(&state.servers, CLAUDE_LAYOUT)?;
    let registered = |name: &str| servers.as_ref().and_then(|s| s.get("mcpServers")).and_then(|m| m.get(name));

    let found = registered(server.name);
    let server_step = match (mode, found) {
        (Mode::Install, None) => ServerStep::Add,
        (Mode::Install, Some(entry)) if matches_server(entry, &server) => ServerStep::Unchanged,
        (Mode::Remove, None) => ServerStep::Absent,
        (Mode::Remove, Some(entry)) if is_clawg_server(entry) => ServerStep::Remove,
        (_, Some(entry)) => ServerStep::Conflict(describe_command(entry)),
    };

    let (hooks, settings, hooks_changed) = hooks_in(&state.settings, exe, state.profile, mode)?;
    let (telemetry, settings_step) = match settings {
        None => {
            let absent = telemetry::TelemetryPlan {
                step: telemetry::TelemetryStep::Absent,
                secret: None,
                forget_secret: state.telemetry.secret.is_some(),
                remember_off: None,
            };
            (absent, FileStep::Unchanged)
        }
        Some(mut settings) => {
            let before = settings.clone();
            let install = mode == Mode::Install;
            let telemetry = telemetry::plan(&mut settings, &state.telemetry, state.profile, install, &state.settings.path)?;
            let changed = hooks_changed || settings != before;
            (telemetry, if changed { FileStep::Write(settings_text(settings)) } else { FileStep::Unchanged })
        }
    };

    let other = match state.profile {
        Profile::Dev => Profile::Prod,
        Profile::Prod => Profile::Dev,
    };
    let other_registered = registered(other.mcp_server_name()).is_some_and(is_clawg_server);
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

    Ok(Plan { mode, server, server_step, hooks, settings: settings_step, block, variant, instructions, telemetry })
}

/// The binary's path as the server and the hooks name it: absolute, and
/// valid Unicode, since the files are JSON.
fn exe_text(exe: &Path) -> Result<&str, SetupError> {
    if !exe.is_absolute() {
        return Err(SetupError::RelativeExe(exe.to_path_buf()));
    }
    exe.to_str().ok_or_else(|| SetupError::NonUnicodeExe(exe.to_path_buf()))
}

/// What `mode` does to `profile`'s clawg hooks in one settings file: the
/// step of each event, and the file's settings when the steps change them.
fn plan_hooks(file: &File, exe: &str, profile: Profile, mode: Mode) -> Result<(HooksStep, Option<Map<String, Value>>), SetupError> {
    let (hooks, settings, changed) = hooks_in(file, exe, profile, mode)?;
    Ok((hooks, settings.filter(|_| changed)))
}

/// The hooks' steps, the file's settings whether or not the steps change
/// them (`None` when removing from a missing file), and whether they do.
type HooksPlanned = (HooksStep, Option<Map<String, Value>>, bool);

/// [`plan_hooks`] with the file's settings whether or not the steps change
/// them, and whether they do.
fn hooks_in(file: &File, exe: &str, profile: Profile, mode: Mode) -> Result<HooksPlanned, SetupError> {
    let mut settings = parse_object(file, CLAUDE_LAYOUT)?;
    if mode == Mode::Install && settings.is_none() {
        settings = Some(Map::new());
    }
    let hooks = match (mode, settings.as_mut()) {
        (_, None) => HooksStep::default(),
        (Mode::Install, Some(s)) => install_hooks(s, exe, profile, &file.path)?,
        (Mode::Remove, Some(s)) => remove_hooks(s, profile, &file.path)?,
    };
    let changed = !(hooks.added.is_empty() && hooks.removed.is_empty() && hooks.migrated.is_empty());
    Ok((hooks, settings, changed))
}

/// A settings file's text, as setup writes it.
fn settings_text(settings: Map<String, Value>) -> String {
    serde_json::to_string_pretty(&Value::Object(settings)).expect("a JSON value serializes") + "\n"
}

/// The file's JSON object, `None` when the file is missing; `layout` says
/// how the client lays the file out, for the error.
fn parse_object(file: &File, layout: &'static str) -> Result<Option<Map<String, Value>>, SetupError> {
    let Some(text) = &file.text else { return Ok(None) };
    if text.trim().is_empty() {
        return Ok(Some(Map::new()));
    }
    match serde_json::from_str(text) {
        Ok(Value::Object(map)) => Ok(Some(map)),
        Ok(_) => Err(SetupError::Unexpected { path: file.path.clone(), layout, what: "not an object" }),
        Err(source) => Err(SetupError::InvalidJson { path: file.path.clone(), source }),
    }
}

fn matches_server(entry: &Value, planned: &Server) -> bool {
    let stdio = entry.get("type").is_none_or(|t| t == "stdio");
    let args = entry.get("args").and_then(Value::as_array).map(|a| a.iter().map(Value::as_str).collect::<Vec<_>>());
    let planned_args: Vec<Option<&str>> = planned.args.iter().map(|a| Some(a.as_str())).collect();
    stdio && entry.get("command").and_then(Value::as_str) == Some(planned.command.as_str()) && args == Some(planned_args)
}

/// A server entry that runs some `clawg` binary's bridge, which is all
/// `--remove` takes away.
fn is_clawg_server(entry: &Value) -> bool {
    let command = entry.get("command").and_then(Value::as_str).unwrap_or_default();
    let first = entry.get("args").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str);
    is_clawg_program(command) && first == Some("mcp")
}

/// A server entry or a hook as a command line: its `command`, then its `args`.
fn describe_command(entry: &Value) -> String {
    let command = entry.get("command").and_then(Value::as_str);
    let args: Vec<&str> =
        entry.get("args").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    match command {
        Some(command) => std::iter::once(command).chain(args).collect::<Vec<_>>().join(" "),
        None => entry.to_string(),
    }
}

/// Whether a program, by its file name, is a `clawg` binary.
fn is_clawg_program(program: &str) -> bool {
    let name = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let lower = name.to_ascii_lowercase();
    lower == "clawg" || lower == "clawg.exe"
}

/// What `clawg hook` takes for `event_arg` (`session-start`, …) and `profile`.
fn hook_args(event_arg: &str, profile: Profile) -> Vec<String> {
    ["hook", event_arg, "--agent", AGENT, "--profile", profile.as_str()].map(String::from).to_vec()
}

/// The hook the plan installs: the binary run directly with its arguments,
/// without a shell between the client and clawg, so no shell can misread the
/// path or print ahead of the hook's JSON.
fn planned_hook(exe: &str, event_arg: &str, profile: Profile) -> Value {
    serde_json::json!({ "type": "command", "command": exe, "args": hook_args(event_arg, profile), "timeout": HOOK_TIMEOUT_SECS })
}

/// `word` as a POSIX shell reads it back: as it is when it has nothing
/// outside `[A-Za-z0-9/._-:]`, else in double quotes with `"`, `$`, `` ` ``
/// and `\` escaped.
fn sh_word(word: &str) -> String {
    if !word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || "/._-:".contains(c)) {
        return word.to_string();
    }
    let mut quoted = String::from('"');
    for c in word.chars() {
        if matches!(c, '"' | '$' | '`' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// The command line earlier versions of setup wrote for a hook, `words`
/// being the program and its arguments: the program as a shell word.
fn legacy_command(words: &[String]) -> String {
    let mut line = sh_word(&words[0]);
    for word in &words[1..] {
        line.push(' ');
        line.push_str(word);
    }
    line
}

/// A word of a command line shown to the user, quoted when it has a space.
fn display_word(word: &str) -> String {
    if word.contains(char::is_whitespace) {
        format!("\"{word}\"")
    } else {
        word.to_string()
    }
}

/// The words of a hook's command, split as a simple shell would: on
/// whitespace, with single and double quotes and backslash escapes.
fn split_command(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                in_word = true;
                word.extend(chars.by_ref().take_while(|&c| c != '\''));
            }
            '"' => {
                in_word = true;
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => word.extend(chars.next()),
                        c => word.push(c),
                    }
                }
            }
            '\\' => {
                in_word = true;
                word.extend(chars.next());
            }
            c if c.is_whitespace() => {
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

/// A hook's program and arguments: `command` and `args` when it has `args`,
/// which the client runs without a shell, else `command` split as a shell
/// would. `None` when an argument is not text.
fn hook_words(hook: &Value) -> Option<Vec<String>> {
    let command = hook.get("command").and_then(Value::as_str)?;
    match hook.get("args") {
        None => Some(split_command(command)),
        Some(args) => std::iter::once(Some(command.to_string()))
            .chain(args.as_array()?.iter().map(|a| a.as_str().map(String::from)))
            .collect(),
    }
}

/// Whether a hook is clawg's for `event_arg` (`session-start`, …) and
/// `profile`, in either form.
fn is_clawg_hook(hook: &Value, event_arg: &str, profile: Profile) -> bool {
    hook_words(hook).is_some_and(|words| runs_clawg_hook(&words, event_arg, profile))
}

/// The events of the hooks after a shell call that `text`, a `settings.json`,
/// lacks for `profile`, when it has the hook of `session-start` for it: an
/// install from before them. A file without that hook, or that is not
/// settings, lacks nothing: it is not an install of clawg to complete. A tool
/// hook counts as `hooks_run_for` says, as it does for `setup`.
pub(crate) fn missing_tool_hooks(text: &str, profile: Profile) -> Vec<&'static str> {
    let Ok(Value::Object(settings)) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let has = |event: &str, arg: &str, matcher: Option<&str>| {
        settings
            .get("hooks")
            .and_then(|hooks| hooks.get(event))
            .and_then(Value::as_array)
            .is_some_and(|groups| hooks_run_for(groups, matcher).any(|hook| is_clawg_hook(hook, arg, profile)))
    };
    if !has("SessionStart", "session-start", None) {
        return Vec::new();
    }
    HOOK_EVENTS
        .iter()
        .filter(|(_, _, matcher)| *matcher == Some(SHELL_TOOL_MATCHER))
        .filter(|(event, arg, matcher)| !has(event, arg, *matcher))
        .map(|(event, _, _)| *event)
        .collect()
}

/// Whether `text`, a `settings.json` that runs clawg at session start for
/// `profile`, lacks the hook of `Stop`: an install from before it, which never
/// asks for the session's summary. A file without the session-start hook, or
/// that is not settings, lacks nothing.
pub(crate) fn missing_stop_hook(text: &str, profile: Profile) -> bool {
    let Ok(Value::Object(settings)) = serde_json::from_str::<Value>(text) else { return false };
    let has = |event: &str, arg: &str| {
        settings
            .get("hooks")
            .and_then(|hooks| hooks.get(event))
            .and_then(Value::as_array)
            .is_some_and(|groups| hooks_run_for(groups, None).any(|hook| is_clawg_hook(hook, arg, profile)))
    };
    has("SessionStart", "session-start") && !has("Stop", "stop")
}

/// Whether `text`, a `settings.json`, runs clawg at session start for
/// `profile`: an install of clawg.
pub(crate) fn runs_clawg_at_start(text: &str, profile: Profile) -> bool {
    let Ok(Value::Object(settings)) = serde_json::from_str::<Value>(text) else { return false };
    settings
        .get("hooks")
        .and_then(|hooks| hooks.get("SessionStart"))
        .and_then(Value::as_array)
        .is_some_and(|groups| hooks_run_for(groups, None).any(|hook| is_clawg_hook(hook, "session-start", profile)))
}

/// Whether a command's words run `clawg hook <event_arg>` for `profile`. One
/// without `--profile` belongs to no profile.
fn runs_clawg_hook(words: &[String], event_arg: &str, profile: Profile) -> bool {
    let profile_given = words.windows(2).any(|w| w[0] == "--profile" && w[1] == profile.as_str())
        || words.iter().any(|w| w.strip_prefix("--profile=") == Some(profile.as_str()));
    words.len() >= 3 && is_clawg_program(&words[0]) && words[1] == "hook" && words[2] == event_arg && profile_given
}

/// Whether a hook is, character for character, the command line earlier
/// versions of setup wrote for `event_arg` and `profile`, whatever clawg
/// binary it names. Anything else was edited by hand and is not rewritten.
fn is_legacy_hook(hook: &Value, event_arg: &str, profile: Profile) -> bool {
    let (Some(command), None) = (hook.get("command").and_then(Value::as_str), hook.get("args")) else { return false };
    let words = split_command(command);
    words.len() == 7 && is_clawg_program(&words[0]) && words[1..] == hook_args(event_arg, profile)[..] && legacy_command(&words) == command
}

/// Whether a hook runs what `planned` runs.
fn runs_as(hook: &Value, planned: &Value) -> bool {
    hook.get("command") == planned.get("command") && hook.get("args") == planned.get("args")
}

/// The hooks of an event's groups that the client runs for what the planned
/// `matcher` names, in order. Only the shell tool's matcher is checked: a tool
/// hook in a group that does not run after a shell call is not installed. A
/// `session-start` hook counts under any matcher, so an install that gave it
/// its own does not get a second group that would run clawg twice.
fn hooks_run_for<'a>(groups: &'a [Value], matcher: Option<&str>) -> impl Iterator<Item = &'a Value> {
    let shell_only = matcher == Some(SHELL_TOOL_MATCHER);
    groups
        .iter()
        .filter(move |group| !shell_only || runs_after_shell_call(group))
        .filter_map(|group| group.get("hooks").and_then(Value::as_array))
        .flatten()
}

/// Whether the client runs a tool event's group after a call to `Bash`: a
/// group without a matcher, or with an empty one or `*`, runs after every
/// tool, and `Edit|Bash` names it as one of its alternatives. A matcher of only
/// letters, digits, `_`, `-`, spaces, `,` and `|` is, for the client, a list of
/// exact names split by `|` or `,` with spaces around them, as in `Edit, Bash`;
/// any other is a regular expression, read here only by its `|` alternatives,
/// where a space is one more character to match.
fn runs_after_shell_call(group: &Value) -> bool {
    let Some(matcher) = group.get("matcher") else { return true };
    let Some(m) = matcher.as_str() else { return false };
    if m.is_empty() || m == "*" {
        return true;
    }
    let is_list = m.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ' | ',' | '|'));
    if is_list {
        m.split(['|', ',']).any(|name| name.trim() == SHELL_TOOL_MATCHER)
    } else {
        m.split('|').any(|alternative| alternative == SHELL_TOOL_MATCHER)
    }
}

/// The `hooks` object of the settings, and the array of one event in it;
/// `layout` says how the client lays the file out, for the error.
fn event_groups<'a>(
    settings: &'a mut Map<String, Value>,
    event: &str,
    create: bool,
    path: &Path,
    layout: &'static str,
) -> Result<Option<&'a mut Vec<Value>>, SetupError> {
    if !settings.contains_key("hooks") {
        if !create {
            return Ok(None);
        }
        settings.insert("hooks".into(), Value::Object(Map::new()));
    }
    let hooks = settings
        .get_mut("hooks")
        .and_then(Value::as_object_mut)
        .ok_or(SetupError::Unexpected { path: path.to_path_buf(), layout, what: "`hooks` is not an object" })?;
    if !hooks.contains_key(event) {
        if !create {
            return Ok(None);
        }
        hooks.insert(event.into(), Value::Array(Vec::new()));
    }
    hooks
        .get_mut(event)
        .and_then(Value::as_array_mut)
        .map(Some)
        .ok_or(SetupError::Unexpected { path: path.to_path_buf(), layout, what: "an event under `hooks` is not a list" })
}

fn install_hooks(settings: &mut Map<String, Value>, exe: &str, profile: Profile, path: &Path) -> Result<HooksStep, SetupError> {
    let mut step = HooksStep::default();
    for (event, arg, matcher) in HOOK_EVENTS {
        let planned = planned_hook(exe, arg, profile);
        // Checked before anything is created, so an unchanged file stays byte
        // for byte as it was.
        let (mut installed, mut legacy, mut other) = (false, false, None);
        if let Some(groups) = event_groups(settings, event, false, path, CLAUDE_LAYOUT)? {
            for hook in hooks_run_for(groups, matcher).filter(|h| is_clawg_hook(h, arg, profile)) {
                if runs_as(hook, &planned) {
                    installed = true;
                } else if is_legacy_hook(hook, arg, profile) {
                    legacy = true;
                } else if other.is_none() {
                    other = Some(describe_command(hook));
                }
            }
        }
        if let Some(other) = other {
            step.conflicts.push((event, other));
        } else if legacy {
            let groups = event_groups(settings, event, false, path, CLAUDE_LAYOUT)?.expect("found above");
            migrate_hooks(groups, matcher, &planned, installed, arg, profile);
            step.migrated.push(event);
        } else if installed {
            step.unchanged.push(event);
        } else {
            let groups = event_groups(settings, event, true, path, CLAUDE_LAYOUT)?.expect("created");
            let mut group = Map::new();
            if let Some(matcher) = matcher {
                group.insert("matcher".into(), matcher.into());
            }
            group.insert("hooks".into(), Value::Array(vec![planned]));
            groups.push(Value::Object(group));
            step.added.push(event);
        }
    }
    Ok(step)
}

/// Puts `planned` where the first hook as setup wrote it was, so its group
/// keeps its place and its matcher, and drops the others: one more would run
/// clawg twice. A group left without hooks by that goes too. Only the groups
/// [`hooks_run_for`] reads for `matcher` are touched: the others stay as they were.
fn migrate_hooks(groups: &mut Vec<Value>, matcher: Option<&str>, planned: &Value, installed: bool, event_arg: &str, profile: Profile) {
    let shell_only = matcher == Some(SHELL_TOOL_MATCHER);
    let mut placed = installed;
    groups.retain_mut(|group| {
        if shell_only && !runs_after_shell_call(group) {
            return true;
        }
        let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
        let before = hooks.len();
        hooks.retain_mut(|hook| {
            if !is_legacy_hook(hook, event_arg, profile) {
                return true;
            }
            if placed {
                return false;
            }
            *hook = planned.clone();
            placed = true;
            true
        });
        !(hooks.len() != before && hooks.is_empty())
    });
}

fn remove_hooks(settings: &mut Map<String, Value>, profile: Profile, path: &Path) -> Result<HooksStep, SetupError> {
    let mut step = HooksStep::default();
    for (event, arg, _) in HOOK_EVENTS {
        let Some(groups) = event_groups(settings, event, false, path, CLAUDE_LAYOUT)? else { continue };
        let mut removed = false;
        groups.retain_mut(|group| {
            let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
            let before = hooks.len();
            hooks.retain(|h| !is_clawg_hook(h, arg, profile));
            let emptied = hooks.len() != before;
            removed |= emptied;
            !(emptied && hooks.is_empty())
        });
        if !removed {
            continue;
        }
        step.removed.push(event);
        let hooks = settings.get_mut("hooks").and_then(Value::as_object_mut).expect("checked above");
        if hooks.get(event).and_then(Value::as_array).is_some_and(Vec::is_empty) {
            hooks.remove(event);
        }
        if hooks.is_empty() {
            settings.remove("hooks");
        }
    }
    Ok(step)
}

/// The line ending a file already uses.
fn line_ending(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// The line after the opening marker: the version of clawg that wrote the
/// block, and the variant when the person chose one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub version: Version,
    pub choice: Option<Variant>,
}

impl Stamp {
    /// The stamp a line spells, `None` for any other line.
    pub(crate) fn parse(line: &str) -> Option<Stamp> {
        let inner = line.strip_prefix("<!-- clawg ")?.strip_suffix(" -->")?;
        let (version, choice) = match inner.split_once(' ') {
            Some((version, rest)) => (version, Some(Variant::parse(rest.strip_prefix("protocol=")?)?)),
            None => (inner, None),
        };
        Some(Stamp { version: Version::parse(version).ok()?, choice })
    }

    pub(crate) fn line(self) -> String {
        match self.choice {
            Some(choice) => format!("<!-- clawg {} protocol={} -->", self.version, choice.as_str()),
            None => format!("<!-- clawg {} -->", self.version),
        }
    }
}

/// What the block holds when the person chose no variant: the lean protocol,
/// which kept every behaviour of the whole one in agent-eval at a tenth less
/// context per session.
const DEFAULT_VARIANT: Variant = Variant::Lean;

/// The protocol for `language` as `variant` has it ([`protocol::text`],
/// [`protocol::short`] or nothing) between its markers, with `stamp` after the
/// first, without a final line ending.
pub(crate) fn block(eol: &str, language: Option<Lang>, variant: Variant, stamp: Stamp) -> String {
    assemble(eol, language, variant, Some(stamp))
}

fn assemble(eol: &str, language: Option<Lang>, variant: Variant, stamp: Option<Stamp>) -> String {
    let text = match variant {
        Variant::Full => protocol::text(language).replace("\r\n", "\n"),
        Variant::Short => protocol::short(language),
        Variant::Lean => protocol::lean(language),
        Variant::Off => String::new(),
    };
    let body = text.trim_end();
    let lines = [Some(BEGIN_MARKER.to_string()), stamp.map(Stamp::line), (!body.is_empty()).then(|| body.to_string()), Some(END_MARKER.to_string())];
    lines.into_iter().flatten().collect::<Vec<_>>().join("\n").replace('\n', eol)
}

/// The stamp of an installed block, if its second line is one.
pub(crate) fn read_stamp(block: &str) -> Option<Stamp> {
    split_stamp(block).0
}

/// The block with `\n` line endings, and its stamp taken out when it reads.
fn split_stamp(block: &str) -> (Option<Stamp>, String) {
    let text = block.replace("\r\n", "\n");
    let Some((first, rest)) = text.split_once('\n') else { return (None, text) };
    let (second, after) = rest.split_once('\n').unwrap_or((rest, ""));
    match Stamp::parse(second) {
        Some(stamp) => (Some(stamp), format!("{first}\n{after}")),
        None => (None, text),
    }
}

/// The block `block` writes, without its stamp, with `\n` line endings.
fn unstamped(language: Option<Lang>, variant: Variant) -> String {
    assemble("\n", language, variant, None)
}

/// How an installed block compares with what this binary writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Current,
    /// Other text, written by a later version.
    Newer,
    /// Other text: written by an earlier version, edited, or from before the stamp.
    Stale,
}

/// Whether `installed`, a block as found between the markers, is the text this
/// binary (version `own`) writes for `language` and the variant its stamp
/// says was chosen, or the default one. The stamp and the line endings do not
/// count: the same text from another version is current.
pub(crate) fn freshness(installed: &str, language: Option<Lang>, own: Version) -> Freshness {
    let (stamp, body) = split_stamp(installed);
    let variant = stamp.and_then(|s| s.choice).unwrap_or(DEFAULT_VARIANT);
    if body == unstamped(language, variant) {
        return Freshness::Current;
    }
    match stamp {
        Some(stamp) if stamp.version > own => Freshness::Newer,
        _ => Freshness::Stale,
    }
}

/// Where the block is in the file: from its first marker to the end of its
/// last. A marker without its pair is an error, since there is no knowing
/// where clawg's text ends.
pub(crate) fn find_block(file: &File) -> Result<Option<(usize, usize)>, SetupError> {
    let Some(text) = &file.text else { return Ok(None) };
    let lone = || SetupError::LoneMarker { path: file.path.clone() };
    match (text.find(BEGIN_MARKER), text.find(END_MARKER)) {
        (None, None) => Ok(None),
        (Some(begin), Some(end)) if begin < end => {
            let end = end + END_MARKER.len();
            if text[end..].contains(BEGIN_MARKER) || text[end..].contains(END_MARKER) {
                return Err(lone());
            }
            Ok(Some((begin, end)))
        }
        _ => Err(lone()),
    }
}

/// What happens to the block when installing, and the variant it holds then:
/// the one asked for, else the one the installed stamp says was chosen, else
/// the default. Only a variant that was asked for goes in the stamp.
fn install_block(
    file: &File,
    language: Option<Lang>,
    version: Version,
    requested: Option<Variant>,
) -> Result<(BlockStep, FileStep, Variant), SetupError> {
    let range = find_block(file)?;
    let found = match (&file.text, range) {
        (Some(text), Some((begin, end))) => Some(split_stamp(&text[begin..end])),
        _ => None,
    };
    let kept = found.as_ref().and_then(|(stamp, _)| stamp.and_then(|s| s.choice));
    let choice = requested.or(kept);
    let variant = choice.unwrap_or(DEFAULT_VARIANT);
    let stamp = Stamp { version, choice };
    let Some(text) = &file.text else {
        return Ok((BlockStep::Added, FileStep::Write(block("\n", language, variant, stamp) + "\n"), variant));
    };
    let eol = line_ending(text);
    let wanted = block(eol, language, variant, stamp);
    if let (Some((begin, end)), Some((_, body))) = (range, found) {
        if body == unstamped(language, variant) && kept == choice {
            return Ok((BlockStep::Unchanged, FileStep::Unchanged, variant));
        }
        return Ok((BlockStep::Rewritten, FileStep::Write(format!("{}{wanted}{}", &text[..begin], &text[end..])), variant));
    }
    let mut out = text.clone();
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push_str(eol);
        }
        out.push_str(eol);
    }
    out.push_str(&wanted);
    out.push_str(eol);
    Ok((BlockStep::Added, FileStep::Write(out), variant))
}

fn remove_block(file: &File) -> Result<(BlockStep, FileStep), SetupError> {
    let (Some((begin, end)), Some(text)) = (find_block(file)?, &file.text) else {
        return Ok((BlockStep::Absent, FileStep::Unchanged));
    };
    let eol = line_ending(text);
    let before = &text[..begin];
    let after = text[end..].strip_prefix(eol).unwrap_or(&text[end..]);
    // The blank line setup put before the block goes with it.
    let before = before.strip_suffix(eol).filter(|b| b.ends_with('\n') || b.is_empty()).unwrap_or(before);
    let out = format!("{before}{after}");
    let step = if out.is_empty() { FileStep::Delete } else { FileStep::Write(out) };
    Ok((BlockStep::Removed, step))
}

/// Where Claude Code keeps its configuration: `$CLAUDE_CONFIG_DIR` when set,
/// with `.claude.json` inside it; otherwise `~/.claude`, with `.claude.json`
/// beside it in the home directory.
pub fn locations(home: Option<&Path>, config_dir: Option<OsString>) -> Result<(PathBuf, PathBuf, PathBuf), SetupError> {
    let (dir, servers) = match config_dir.filter(|d| !d.is_empty()) {
        Some(dir) => {
            let dir = PathBuf::from(dir);
            let servers = dir.join(".claude.json");
            (dir, servers)
        }
        None => {
            let home = home.ok_or(SetupError::NoHome)?;
            (home.join(".claude"), home.join(".claude.json"))
        }
    };
    Ok((servers, dir.join("settings.json"), dir.join("CLAUDE.md")))
}

/// The version of this binary, as a block's stamp names it.
pub fn own_version() -> Result<Version, SetupError> {
    let text = clawg_core::build_info::version();
    Version::parse(text).map_err(|_| SetupError::OwnVersion(text.to_string()))
}

fn read(path: PathBuf) -> Result<File, SetupError> {
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(File { path, text: Some(text) }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(File { path, text: None }),
        Err(source) => Err(SetupError::Read { path, source }),
    }
}

/// Reads what [`plan`] decides from, the preferred language from `data_dir`;
/// `protocol` is the variant the person asked for, if any, and `telemetry`
/// whether they asked for the usage telemetry on or off.
pub fn read_state(
    exe: PathBuf,
    profile: Profile,
    home: Option<&Path>,
    config_dir: Option<OsString>,
    data_dir: &Path,
    protocol: Option<Variant>,
    telemetry: Option<bool>,
) -> Result<State, SetupError> {
    let (servers, settings, instructions) = locations(home, config_dir)?;
    Ok(State {
        exe,
        profile,
        servers: read(servers)?,
        settings: read(settings)?,
        instructions: read(instructions)?,
        language: preferences::language_in(data_dir),
        version: own_version()?,
        protocol,
        telemetry: telemetry::Telemetry::read(data_dir, telemetry),
    })
}

/// The first `claude` the PATH resolves to.
pub fn find_claude(path_entries: &[PathBuf], exists: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    path_entries
        .iter()
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| exists(candidate))
}

/// How the server step went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerOutcome {
    /// Nothing to run: unchanged, absent, a conflict or a dry run.
    NotRun,
    Ran,
    /// `claude` is not on the PATH.
    Manual,
    Failed(String),
}

/// What carrying the plan out did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub server: ServerOutcome,
    /// Copies of files as they were before being changed.
    pub backups: Vec<PathBuf>,
    /// Older copies removed to keep [`KEPT_COPIES`] of each file.
    pub pruned: Vec<PathBuf>,
    /// A file that could not be written, with why.
    pub failures: Vec<String>,
}

/// What writing the files of a plan did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    /// Copies of files as they were before being changed.
    pub backups: Vec<PathBuf>,
    /// Older copies removed to keep [`KEPT_COPIES`] of each file.
    pub pruned: Vec<PathBuf>,
    /// A file that could not be written, with why.
    pub failures: Vec<String>,
}

/// Carries the plan out: runs `claude` for the server, then writes the
/// files with [`write_files`]. A failed step does not stop the others; each
/// can be run again.
pub fn apply(plan: &Plan, state: &State, claude: Option<&Path>, base_dir: &Path, now_ms: i64) -> Applied {
    let args = match plan.server_step {
        ServerStep::Add => Some(plan.server.add_args()),
        ServerStep::Remove => Some(plan.server.remove_args()),
        _ => None,
    };
    let server = match (args, claude) {
        (None, _) => ServerOutcome::NotRun,
        (Some(_), None) => ServerOutcome::Manual,
        (Some(args), Some(claude)) => run_claude(claude, &args),
    };
    let files = [
        (&plan.settings, &state.settings, copy_name(&state.settings.path)),
        (&plan.instructions, &state.instructions, copy_name(&state.instructions.path)),
    ];
    // The secret goes first: the settings written next name it.
    let mut kept = telemetry::apply(&plan.telemetry, base_dir);
    let Written { backups, pruned, mut failures } = write_files(&files, base_dir, now_ms);
    failures.append(&mut kept);
    Applied { server, backups, pruned, failures }
}

/// Writes each file whose step changes it, through a temporary file and a
/// rename after copying the old one to `<data>/backups/setup` under the name
/// given with it, where only the newest [`KEPT_COPIES`] of each name stay. A
/// file that fails does not stop the others.
fn write_files(files: &[(&FileStep, &File, String)], base_dir: &Path, now_ms: i64) -> Written {
    let mut written = Written::default();
    for (step, file, name) in files {
        if **step == FileStep::Unchanged {
            continue;
        }
        match write_file(step, file, name, base_dir, now_ms) {
            Ok(Some(backup)) => {
                prune_copies(&copies_dir(base_dir), name, &mut written);
                written.backups.push(backup);
            }
            Ok(None) => {}
            Err(e) => written.failures.push(format!("cannot write {}: {e}", file.path.display())),
        }
    }
    written
}

fn copies_dir(base_dir: &Path) -> PathBuf {
    backups_dir(base_dir).join("setup")
}

/// The name the copies of the user file at `path` start with.
fn copy_name(path: &Path) -> String {
    path.file_name().map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned())
}

/// Of the names in the copies' directory, the copies of `name` beyond the
/// newest `keep`, oldest first. The stamp sorts as text, and a name that is
/// not `<name>-` and a stamp is not a copy setup made.
fn stale_copies(names: &[String], name: &str, keep: usize) -> Vec<String> {
    let is_copy = |n: &&String| {
        let stamp = n.strip_prefix(name).and_then(|rest| rest.strip_prefix('-'));
        stamp.is_some_and(|s| s.len() == 17 && s.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut copies: Vec<&String> = names.iter().filter(is_copy).collect();
    copies.sort();
    let stale = copies.len().saturating_sub(keep);
    copies[..stale].iter().map(|n| n.to_string()).collect()
}

fn prune_copies(dir: &Path, name: &str, written: &mut Written) {
    let names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(entries) => entries.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect(),
        Err(e) => {
            written.failures.push(format!("cannot list the copies in {}: {e}", dir.display()));
            return;
        }
    };
    for stale in stale_copies(&names, name, KEPT_COPIES) {
        let path = dir.join(stale);
        match std::fs::remove_file(&path) {
            Ok(()) => written.pruned.push(path),
            Err(e) => written.failures.push(format!("cannot remove the older copy {}: {e}", path.display())),
        }
    }
}

fn run_claude(claude: &Path, args: &[String]) -> ServerOutcome {
    match Command::new(claude).args(args).output() {
        Ok(out) if out.status.success() => ServerOutcome::Ran,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            let said = if stderr.trim().is_empty() { stdout } else { stderr };
            ServerOutcome::Failed(format!("{} ({})", said.trim(), out.status))
        }
        Err(e) => ServerOutcome::Failed(e.to_string()),
    }
}

fn write_file(step: &FileStep, file: &File, name: &str, base_dir: &Path, now_ms: i64) -> std::io::Result<Option<PathBuf>> {
    let target = link_target(&file.path)?;
    let backup = match &file.text {
        Some(text) => {
            // Setup can be the first thing run over a data directory an
            // older clawg left open, before any daemon tightens it.
            ensure_private_dir(base_dir)?;
            let dir = copies_dir(base_dir);
            ensure_private_dir(&dir)?;
            let copy = dir.join(format!("{name}-{}", stamp(now_ms)));
            create_fresh(&copy, Some(0o600))?.write_all(text.as_bytes())?;
            Some(copy)
        }
        None => None,
    };
    match (step, target) {
        (FileStep::Write(text), target) => replace(target.as_deref().unwrap_or(&file.path), text)?,
        // Taking away the link, or what it points to, would break whatever
        // manages it, such as a dotfiles repository.
        (FileStep::Delete, Some(target)) => replace(&target, "")?,
        (FileStep::Delete, None) => std::fs::remove_file(&file.path)?,
        (FileStep::Unchanged, _) => {}
    }
    Ok(backup)
}

/// The file `path` points to when it is a symbolic link, so a write lands
/// there and the link stays a link. A broken link is an error.
fn link_target(path: &Path) -> std::io::Result<Option<PathBuf>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => std::fs::canonicalize(path).map(Some),
        _ => Ok(None),
    }
}

/// Puts `text` in `path` through a temporary file beside it and a rename, so
/// a reader sees the old file or the new one and never half of it. The
/// temporary file has the mode of the file it replaces from the moment it
/// exists, and reaches the disk before the rename. A text with the telemetry
/// secret is its owner's alone: the group and the rest lose what they had.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".clawg-tmp");
    let tmp = PathBuf::from(tmp);
    let mode = match mode_of(path) {
        found if !telemetry::holds_secret(text) => found,
        found => Some(found.unwrap_or(0o600) & 0o700),
    };
    let mut out = create_fresh(&tmp, mode)?;
    out.write_all(text.as_bytes())?;
    out.sync_all()?;
    drop(out);
    std::fs::rename(&tmp, path)
}

#[cfg(unix)]
fn mode_of(path: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).ok().map(|m| m.permissions().mode() & 0o7777)
}

#[cfg(not(unix))]
fn mode_of(_path: &Path) -> Option<u32> {
    None
}

/// A new, empty file at `path`, replacing any there, with `mode` when given
/// on Unix: set at creation and again after it, since the umask may have
/// taken bits from the first.
#[cfg(unix)]
fn create_fresh(path: &Path, mode: Option<u32>) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    if let Some(mode) = mode {
        options.mode(mode);
    }
    let file = options.open(path)?;
    if let Some(mode) = mode {
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
    }
    Ok(file)
}

#[cfg(not(unix))]
fn create_fresh(path: &Path, _mode: Option<u32>) -> std::io::Result<std::fs::File> {
    std::fs::File::create(path)
}

/// The report, one line per step, and the exit code: 1 when a step did not
/// end as planned (a conflict, the manual command, a failure). It speaks the
/// profile's preferred language; the commands and paths it names do not change.
pub fn report(plan: &Plan, state: &State, applied: Option<&Applied>) -> (String, u8) {
    let lang = state.language.unwrap_or(Lang::En);
    let dry = applied.is_none();
    let will = |en: (&str, &str), es: (&str, &str)| done_or_planned(lang, dry, en, es);
    let mut lines = Vec::new();
    let mut incomplete = false;
    let name = plan.server.name;
    let server = match lang {
        Lang::En => format!("mcp server {name}"),
        Lang::Es => format!("servidor mcp {name}"),
    };

    let server_line = match (&plan.server_step, applied.map(|a| &a.server)) {
        (ServerStep::Add | ServerStep::Remove, Some(ServerOutcome::Manual)) => {
            incomplete = true;
            let add = plan.server_step == ServerStep::Add;
            match (add, lang) {
                (true, Lang::En) => format!("{server}: claude is not on the PATH; register it with:\n  {}", plan.server.add_line()),
                (true, Lang::Es) => format!("{server}: claude no está en el PATH; regístralo con:\n  {}", plan.server.add_line()),
                (false, Lang::En) => {
                    format!("{server}: claude is not on the PATH; remove it with:\n  claude mcp remove --scope user {name}")
                }
                (false, Lang::Es) => {
                    format!("{server}: claude no está en el PATH; quítalo con:\n  claude mcp remove --scope user {name}")
                }
            }
        }
        (_, Some(ServerOutcome::Failed(why))) => {
            incomplete = true;
            match lang {
                Lang::En => format!("{server}: claude failed: {why}"),
                Lang::Es => format!("{server}: claude falló: {why}"),
            }
        }
        (ServerStep::Add, _) => {
            let step = will(("registered", "register it"), ("registrado", "se registraría"));
            format!("{server}: {step} ({})", plan.server.add_line())
        }
        (ServerStep::Remove, _) => {
            let step = will(("removed", "remove it"), ("quitado", "se quitaría"));
            format!("{server}: {step}")
        }
        (ServerStep::Unchanged, _) => match lang {
            Lang::En => format!("{server}: already registered"),
            Lang::Es => format!("{server}: ya está registrado"),
        },
        (ServerStep::Absent, _) => match lang {
            Lang::En => format!("{server}: not registered"),
            Lang::Es => format!("{server}: no está registrado"),
        },
        (ServerStep::Conflict(found), _) => {
            incomplete = true;
            let fix = match (plan.mode, lang) {
                (Mode::Install, Lang::En) => format!(
                    "`clawg setup claude-code --remove` takes away a clawg registration, `claude mcp remove --scope user {name}` any other"
                ),
                (Mode::Install, Lang::Es) => format!(
                    "`clawg setup claude-code --remove` quita un registro de clawg, `claude mcp remove --scope user {name}` cualquier otro"
                ),
                (Mode::Remove, Lang::En) => "it is not clawg's".to_string(),
                (Mode::Remove, Lang::Es) => "no es de clawg".to_string(),
            };
            match lang {
                Lang::En => format!("{server}: registered as `{found}`; left as it is ({fix})"),
                Lang::Es => format!("{server}: registrado como `{found}`; queda como está ({fix})"),
            }
        }
    };
    lines.push(server_line);

    let (hooks, conflict) = hooks_line(lang, dry, &plan.hooks, &state.settings.path, "clawg setup claude-code --remove");
    incomplete |= conflict;
    lines.push(hooks);
    let (telemetry, conflict) = telemetry::line(lang, dry, &plan.telemetry.step, state.profile, &state.settings.path);
    incomplete |= conflict;
    lines.push(telemetry);

    lines.push(block_line(lang, dry, plan.block, plan.variant, &state.instructions.path));

    if let Some(applied) = applied {
        incomplete |= file_lines(lang, &applied.backups, &applied.pruned, &applied.failures, &mut lines);
    }
    let changed = matches!(plan.server_step, ServerStep::Add | ServerStep::Remove)
        || plan.settings != FileStep::Unchanged
        || plan.instructions != FileStep::Unchanged;
    if changed && !dry {
        lines.push(
            match lang {
                Lang::En => "Open a new Claude Code session for the change to take effect.",
                Lang::Es => "Abre una sesión nueva de Claude Code para que el cambio tenga efecto.",
            }
            .to_string(),
        );
    }
    (lines.join("\n"), if incomplete { 1 } else { 0 })
}

/// A step as done, or as a dry run would do it: each language gives both, as
/// `(done, planned)`.
fn done_or_planned(lang: Lang, dry: bool, en: (&str, &str), es: (&str, &str)) -> String {
    let (done, planned) = match lang {
        Lang::En => en,
        Lang::Es => es,
    };
    match (dry, lang) {
        (false, _) => done.to_string(),
        (true, Lang::En) => format!("would {planned}"),
        (true, Lang::Es) => planned.to_string(),
    }
}

/// The report's line on the protocol block at `path`.
fn block_line(lang: Lang, dry: bool, step: BlockStep, variant: Option<Variant>, path: &Path) -> String {
    let will = |en: (&str, &str), es: (&str, &str)| done_or_planned(lang, dry, en, es);
    let block = match (step, lang) {
        (BlockStep::Added, _) => will(("added", "add it"), ("agregado", "se agregaría")),
        (BlockStep::Rewritten, _) => will(("updated", "update it"), ("actualizado", "se actualizaría")),
        (BlockStep::Removed, _) => will(("removed", "remove it"), ("quitado", "se quitaría")),
        (BlockStep::Unchanged, Lang::En) => "up to date".to_string(),
        (BlockStep::Unchanged, Lang::Es) => "al día".to_string(),
        (BlockStep::Absent, Lang::En) => "not there".to_string(),
        (BlockStep::Absent, Lang::Es) => "no está".to_string(),
        (BlockStep::Kept, Lang::En) => "kept, the other profile's server still uses it".to_string(),
        (BlockStep::Kept, Lang::Es) => "se mantiene, el servidor del otro perfil todavía lo usa".to_string(),
    };
    let instructions = path.display();
    let variant = variant.map(|v| format!(" (protocol={})", v.as_str())).unwrap_or_default();
    match lang {
        Lang::En => format!("memory protocol in {instructions}: {block}{variant}"),
        Lang::Es => format!("protocolo de memoria en {instructions}: {block}{variant}"),
    }
}

/// The report's line on the hooks of the settings file at `path`, and
/// whether a step did not end as planned; `remove` is the command that takes a
/// conflicting clawg hook away.
fn hooks_line(lang: Lang, dry: bool, hooks: &HooksStep, path: &Path, remove: &str) -> (String, bool) {
    let will = |en: (&str, &str), es: (&str, &str)| done_or_planned(lang, dry, en, es);
    let mut incomplete = false;
    let mut parts = Vec::new();
    if !hooks.added.is_empty() {
        let step = will(("added", "add"), ("agregados", "se agregarían"));
        parts.push(format!("{step} {}", hooks.added.join(", ")));
    }
    if !hooks.removed.is_empty() {
        let step = will(("removed", "remove"), ("quitados", "se quitarían"));
        parts.push(format!("{step} {}", hooks.removed.join(", ")));
    }
    if !hooks.migrated.is_empty() {
        let step = will(("migrated", "migrate"), ("pasados", "se pasarían"));
        let to = match lang {
            Lang::En => "to run without a shell",
            Lang::Es => "a correr sin shell",
        };
        parts.push(format!("{step} {} {to}", hooks.migrated.join(", ")));
    }
    if !hooks.unchanged.is_empty() {
        let unchanged = hooks.unchanged.join(", ");
        parts.push(match lang {
            Lang::En => format!("{unchanged} already there"),
            Lang::Es => format!("{unchanged} ya están"),
        });
    }
    for (event, command) in &hooks.conflicts {
        incomplete = true;
        parts.push(match lang {
            Lang::En => format!("{event} has another clawg hook, `{command}`; left as it is (`{remove}` takes it away)"),
            Lang::Es => format!("{event} tiene otro hook de clawg, `{command}`; queda como está (`{remove}` lo quita)"),
        });
    }
    if parts.is_empty() {
        parts.push(
            match lang {
                Lang::En => "none of clawg's",
                Lang::Es => "ninguno de clawg",
            }
            .to_string(),
        );
    }
    let settings = path.display();
    let line = match lang {
        Lang::En => format!("hooks in {settings}: {}", parts.join("; ")),
        Lang::Es => format!("hooks en {settings}: {}", parts.join("; ")),
    };
    (line, incomplete)
}


/// The report's lines about the files written: the copies made, the older
/// copies removed and each failure. Whether a failure kept a step from ending
/// as planned.
fn file_lines(lang: Lang, backups: &[PathBuf], pruned: &[PathBuf], failures: &[String], lines: &mut Vec<String>) -> bool {
    for backup in backups {
        let backup = backup.display();
        lines.push(match lang {
            Lang::En => format!("previous file copied to {backup}"),
            Lang::Es => format!("archivo anterior copiado a {backup}"),
        });
    }
    for copy in pruned {
        let copy = copy.display();
        lines.push(match lang {
            Lang::En => format!("older copy removed: {copy}"),
            Lang::Es => format!("copia más vieja borrada: {copy}"),
        });
    }
    lines.extend(failures.iter().cloned());
    !failures.is_empty()
}

/// `clawg setup claude-code` from start to end, given where things are.
pub fn run_in(
    state: State,
    mode: Mode,
    dry_run: bool,
    claude: Option<&Path>,
    base_dir: &Path,
    now_ms: i64,
) -> Result<(String, u8), SetupError> {
    let plan = plan(&state, mode)?;
    let applied = (!dry_run).then(|| apply(&plan, &state, claude, base_dir, now_ms));
    Ok(report(&plan, &state, applied.as_ref()))
}

/// `clawg setup claude-code` for `profile`, reading the process's
/// environment: the running binary, the home directory, `CLAUDE_CONFIG_DIR`
/// and the PATH.
pub fn run(profile: Profile, mode: Mode, dry_run: bool, protocol: Option<Variant>, telemetry: Option<bool>) -> Result<(String, u8), SetupError> {
    let base_dir = clawg_core::paths::data_dir(profile).map_err(|_| SetupError::NoHome)?;
    let home = clawg_core::paths::home_dir();
    let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR");
    let state = read_state(current_exe()?, profile, home.as_deref(), config_dir, &base_dir, protocol, telemetry)?;
    let entries: Vec<PathBuf> = std::env::var_os("PATH").map(|raw| std::env::split_paths(&raw).collect()).unwrap_or_default();
    let claude = find_claude(&entries, Path::is_file);
    run_in(state, mode, dry_run, claude.as_deref(), &base_dir, now_ms())
}

/// The time the copies are stamped with.
fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The running binary's path as a client should launch it: without the
/// `\\?\` prefix Windows may report.
pub fn current_exe() -> Result<PathBuf, SetupError> {
    let exe = std::env::current_exe().map_err(SetupError::CurrentExe)?;
    let text = exe.to_string_lossy();
    named_clawg(match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => exe,
    })
}

/// `exe`, when it has the name a later run finds the server and the hooks by:
/// under another one, setup would add its hooks again and `--remove` would
/// leave them.
fn named_clawg(exe: PathBuf) -> Result<PathBuf, SetupError> {
    if is_clawg_program(&exe.to_string_lossy()) {
        Ok(exe)
    } else {
        Err(SetupError::RenamedExe(exe))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn state(servers: Option<&str>, settings: Option<&str>, instructions: Option<&str>) -> State {
        State {
            exe: exe(),
            profile: Profile::Dev,
            servers: file(".claude.json", servers),
            settings: file("settings.json", settings),
            instructions: file("CLAUDE.md", instructions),
            language: None,
            version: v("0.88.0"),
            protocol: None,
            telemetry: telemetry::Telemetry { asked: None, off_before: false, secret: None, fresh_secret: SECRET.into() },
        }
    }

    const SECRET: &str = "0123456789abcdef";

    /// The variables setup writes for the dev profile with [`SECRET`].
    fn telemetry_env() -> Value {
        serde_json::json!({
            "CLAUDE_CODE_ENABLE_TELEMETRY": "1",
            "OTEL_LOGS_EXPORTER": "otlp",
            "OTEL_EXPORTER_OTLP_LOGS_PROTOCOL": "http/json",
            "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT": "http://127.0.0.1:27381/otlp/v1/logs",
            "OTEL_EXPORTER_OTLP_LOGS_HEADERS": format!("Authorization=Bearer {SECRET}")
        })
    }

    fn settings_of(step: &FileStep) -> Value {
        serde_json::from_str(written(step)).unwrap()
    }

    #[test]
    fn setup_turns_the_usage_telemetry_on() {
        let before = r#"{"theme":"dark","env":{"EDITOR":"vim"},"model":"opus"}"#;

        let plan = plan(&state(None, Some(before), None), Mode::Install).unwrap();

        assert_eq!(plan.telemetry.step, telemetry::TelemetryStep::Added);
        assert_eq!(plan.telemetry.secret.as_deref(), Some(SECRET), "written to the data directory");
        let after = settings_of(&plan.settings);
        let mut env = serde_json::json!({ "EDITOR": "vim" });
        env.as_object_mut().unwrap().extend(telemetry_env().as_object().unwrap().clone());
        assert_eq!(after["env"], env);
        let keys: Vec<&String> = after.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["theme", "env", "model", "hooks"], "the order and the keys of others stay");
        let again = state(None, Some(written(&plan.settings)), None);
        let again = super::plan(&telemetry_kept(again), Mode::Install).unwrap();
        assert_eq!((again.telemetry.step, &again.settings), (telemetry::TelemetryStep::Unchanged, &FileStep::Unchanged));
    }

    /// `s` once the secret of a first setup is in the data directory.
    fn telemetry_kept(mut s: State) -> State {
        s.telemetry.secret = Some(SECRET.into());
        s.telemetry.fresh_secret = "another".into();
        s
    }

    #[test]
    fn a_foreign_telemetry_setting_is_a_conflict() {
        let before = r#"{"env":{"OTEL_LOGS_EXPORTER":"console","CLAUDE_CODE_ENABLE_TELEMETRY":"1"}}"#;

        let plan = plan(&state(None, Some(before), None), Mode::Install).unwrap();

        let conflict = telemetry::TelemetryStep::Conflict(vec![("OTEL_LOGS_EXPORTER", "console".into())]);
        assert_eq!(plan.telemetry.step, conflict);
        assert_eq!(plan.telemetry.secret, None);
        let after = settings_of(&plan.settings);
        assert_eq!(after["env"], serde_json::json!({"OTEL_LOGS_EXPORTER":"console","CLAUDE_CODE_ENABLE_TELEMETRY":"1"}));
        let (text, code) = report(&plan, &state(None, Some(before), None), None);
        assert_eq!(code, 1);
        assert!(text.contains("(OTEL_LOGS_EXPORTER=console); left as it is"), "{text}");
    }

    #[test]
    fn telemetry_off_takes_away_only_its_settings() {
        let installed = plan(&state(None, Some(r#"{"env":{"EDITOR":"vim"}}"#), None), Mode::Install).unwrap();
        let mut s = telemetry_kept(state(Some(&planned_server_json()), Some(written(&installed.settings)), None));
        s.telemetry.asked = Some(false);

        let off = plan(&s, Mode::Install).unwrap();

        assert_eq!(off.telemetry.step, telemetry::TelemetryStep::Removed);
        assert_eq!(off.telemetry.remember_off, Some(true));
        let after = settings_of(&off.settings);
        assert_eq!(after["env"], serde_json::json!({ "EDITOR": "vim" }));
        assert_eq!(off.hooks.unchanged.len(), HOOK_EVENTS.len(), "the hooks stay");
        assert_eq!(off.server_step, ServerStep::Unchanged);
    }

    #[test]
    fn a_later_setup_keeps_the_telemetry_off() {
        let mut s = state(None, None, None);
        s.telemetry.off_before = true;

        let plan = plan(&s, Mode::Install).unwrap();

        let off = telemetry::TelemetryPlan { step: telemetry::TelemetryStep::Off, secret: None, forget_secret: false, remember_off: None };
        assert_eq!(plan.telemetry, off);
        assert!(settings_of(&plan.settings).get("env").is_none());
    }

    #[test]
    fn a_blank_bearer_is_no_secret_to_recover() {
        for (found, kept) in [("", SECRET), ("  ", SECRET), ("recovered-0123", "recovered-0123")] {
            let mut env = telemetry_env();
            env["OTEL_EXPORTER_OTLP_LOGS_HEADERS"] = format!("Authorization=Bearer {found}").into();
            let before = serde_json::json!({ "env": env }).to_string();

            let plan = plan(&state(None, Some(&before), None), Mode::Install).unwrap();

            assert_eq!(plan.telemetry.secret.as_deref(), Some(kept), "{found:?}: written to the data directory");
            let header = settings_of(&plan.settings)["env"]["OTEL_EXPORTER_OTLP_LOGS_HEADERS"].clone();
            assert_eq!(header, format!("Authorization=Bearer {kept}"), "{found:?}");
            let removed = super::plan(&state(None, Some(&before), None), Mode::Remove).unwrap();
            assert!(settings_of(&removed.settings).get("env").is_none(), "{found:?}: none of it stays behind");
        }
    }

    #[test]
    fn turning_the_telemetry_off_or_removing_takes_the_secret_away() {
        let dir = tempfile::tempdir().unwrap();
        let on = plan(&state(None, None, None), Mode::Install).unwrap();
        assert!(!on.telemetry.forget_secret);
        let mut off = telemetry_kept(state(None, Some(written(&on.settings)), None));
        off.telemetry.asked = Some(false);
        let removed = telemetry_kept(state(None, Some(written(&on.settings)), None));
        let no_settings = telemetry_kept(state(None, None, None));
        for (s, mode) in [(off, Mode::Install), (removed, Mode::Remove), (no_settings, Mode::Remove)] {
            assert!(telemetry::apply(&on.telemetry, dir.path()).is_empty());
            assert!(telemetry::Telemetry::read(dir.path(), None).secret.is_some());

            let plan = plan(&s, mode).unwrap();
            assert!(telemetry::apply(&plan.telemetry, dir.path()).is_empty());

            assert_eq!(telemetry::Telemetry::read(dir.path(), None).secret, None, "a copy of the settings opens nothing");
            assert!(telemetry::apply(&plan.telemetry, dir.path()).is_empty(), "gone already is no failure");
        }
    }

    #[test]
    fn the_other_profiles_telemetry_keeps_its_secret() {
        let on = plan(&state(None, None, None), Mode::Install).unwrap();
        let mut s = telemetry_kept(state(None, Some(written(&on.settings)), None));
        s.telemetry.asked = Some(true);
        assert!(!plan(&s, Mode::Install).unwrap().telemetry.forget_secret, "still on");
        assert!(telemetry::holds_secret(written(&on.settings)));
        assert!(!telemetry::holds_secret(r#"{"env":{"OTEL_EXPORTER_OTLP_LOGS_HEADERS":"Authorization=Bearer x"}}"#), "someone else's");
        assert!(!telemetry::holds_secret("Use tabs.\n"));
    }

    #[test]
    fn telemetry_on_turns_it_back_on() {
        let mut s = state(None, None, None);
        s.telemetry.off_before = true;
        s.telemetry.asked = Some(true);

        let plan = plan(&s, Mode::Install).unwrap();

        assert_eq!(plan.telemetry.step, telemetry::TelemetryStep::Added);
        assert_eq!(plan.telemetry.remember_off, Some(false));
        assert_eq!(settings_of(&plan.settings)["env"], telemetry_env());
    }

    #[test]
    fn the_telemetry_choice_is_kept_apart_from_the_preferences() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let off = telemetry::TelemetryPlan {
            step: telemetry::TelemetryStep::Removed,
            secret: Some(SECRET.into()),
            forget_secret: false,
            remember_off: Some(true),
        };

        assert!(telemetry::apply(&off, &data).is_empty());

        let read = telemetry::Telemetry::read(&data, None);
        assert!(read.off_before);
        assert_eq!(read.secret.as_deref(), Some(SECRET));
        assert!(!clawg_core::paths::preferences_file(&data).exists(), "an older clawg reads preferences.json whole");
        let on = telemetry::TelemetryPlan { remember_off: Some(false), secret: None, ..off };
        assert!(telemetry::apply(&on, &data).is_empty());
        assert!(!telemetry::Telemetry::read(&data, None).off_before);
    }

    /// The block as this binary writes it, in a file with LF line endings.
    fn installed_block(language: Option<Lang>) -> String {
        block("\n", language, DEFAULT_VARIANT, Stamp { version: v("0.88.0"), choice: None })
    }

    fn written(step: &FileStep) -> &str {
        match step {
            FileStep::Write(text) => text,
            other => panic!("expected a write, got {other:?}"),
        }
    }

    /// The state a file is in once `step` is carried out.
    fn after(before: Option<&str>, step: &FileStep) -> Option<String> {
        match step {
            FileStep::Write(text) => Some(text.clone()),
            FileStep::Delete => None,
            FileStep::Unchanged => before.map(String::from),
        }
    }

    fn planned_server_json() -> String {
        serde_json::json!({ "mcpServers": { "clawg-dev": {
            "type": "stdio", "command": exe().to_str().unwrap(),
            "args": ["mcp", "--profile", "dev", "--agent", "claude-code"], "env": {}
        }}})
        .to_string()
    }

    /// The hook the plan installs for `event_arg` in the dev profile.
    fn hook(event_arg: &str) -> Value {
        serde_json::json!({
            "type": "command", "command": exe().to_str().unwrap(),
            "args": ["hook", event_arg, "--agent", "claude-code", "--profile", "dev"], "timeout": 5
        })
    }

    /// A settings file whose events hold these hooks, one group each.
    fn settings_with(hooks: &[(&str, Value)]) -> String {
        let mut events = Map::new();
        for (event, hook) in hooks {
            let groups = events.entry(event.to_string()).or_insert_with(|| Value::Array(Vec::new()));
            groups.as_array_mut().unwrap().push(serde_json::json!({ "hooks": [hook] }));
        }
        serde_json::json!({ "hooks": events }).to_string()
    }

    fn shell_hook(command: &str) -> Value {
        serde_json::json!({ "type": "command", "command": command, "timeout": 5 })
    }

    #[test]
    fn an_empty_state_plans_the_server_the_hooks_and_the_block() {
        let plan = plan(&state(None, None, None), Mode::Install).unwrap();
        assert_eq!(plan.server_step, ServerStep::Add);
        assert_eq!(
            plan.server.add_args(),
            ["mcp", "add", "--scope", "user", "clawg-dev", "--", exe().to_str().unwrap(), "mcp", "--profile", "dev", "--agent", "claude-code"]
        );
        assert_eq!(plan.hooks.added, ["SessionStart", "UserPromptSubmit", "SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
        let settings: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        assert_eq!(
            settings,
            serde_json::json!({ "hooks": {
                "SessionStart": [{ "matcher": "startup|resume|clear|compact", "hooks": [hook("session-start")] }],
                "UserPromptSubmit": [{ "hooks": [hook("user-prompt-submit")] }],
                "SessionEnd": [{ "hooks": [hook("session-end")] }],
                "PostToolUse": [{ "matcher": "Bash", "hooks": [hook("post-tool-use")] }],
                "PostToolUseFailure": [{ "matcher": "Bash", "hooks": [hook("post-tool-use-failure")] }],
                "Stop": [{ "hooks": [hook("stop")] }]
            }, "env": telemetry_env() })
        );
        assert_eq!(plan.block, BlockStep::Added);
        let md = written(&plan.instructions);
        assert!(md.starts_with(&format!("{BEGIN_MARKER}\n<!-- clawg 0.88.0 -->\n# Claw Garden memory protocol\n")), "{md}");
        assert!(md.ends_with(&format!("{END_MARKER}\n")), "{md}");
    }

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn the_block_carries_the_version_that_wrote_it() {
        let s = State { version: v("0.88.0"), ..state(None, None, None) };
        let plan_ = plan(&s, Mode::Install).unwrap();
        let md = written(&plan_.instructions);
        assert!(md.starts_with(&format!("{BEGIN_MARKER}\n<!-- clawg 0.88.0 -->\n# Claw Garden memory protocol\n")), "{md}");

        let chosen = block("\n", None, Variant::Full, Stamp { version: v("0.88.0"), choice: Some(Variant::Short) });
        assert!(chosen.starts_with(&format!("{BEGIN_MARKER}\n<!-- clawg 0.88.0 protocol=short -->\n")), "{chosen}");

        let (begin, end) = find_block(&file("CLAUDE.md", Some(md))).unwrap().unwrap();
        assert_eq!((begin, end), (0, md.len() - 1), "an earlier binary finds the stamped block by its markers");
    }

    #[test]
    fn a_stamp_reads_its_version_and_its_choice() {
        let plain = Stamp { version: v("0.88.0"), choice: None };
        let chosen = Stamp { version: v("0.9.12"), choice: Some(Variant::Off) };
        assert_eq!(Stamp::parse("<!-- clawg 0.88.0 -->"), Some(plain));
        assert_eq!(Stamp::parse("<!-- clawg 0.9.12 protocol=off -->"), Some(chosen));
        assert_eq!(Stamp::parse("<!-- clawg 0.88.0 protocol=lean -->"), Some(Stamp { choice: Some(Variant::Lean), ..plain }));
        assert_eq!(plain.line(), "<!-- clawg 0.88.0 -->");
        assert_eq!(chosen.line(), "<!-- clawg 0.9.12 protocol=off -->");
        for unreadable in [
            "<!-- clawg 0.88 -->",
            "<!-- clawg 0.88.0 protocol=tiny -->",
            "<!-- clawg 0.88.0 protocol= -->",
            "<!-- clawg 0.88.0  -->",
            "<!-- clawg -->",
            "clawg 0.88.0",
            "# Claw Garden memory protocol",
        ] {
            assert_eq!(Stamp::parse(unreadable), None, "{unreadable}");
        }

        let stamped = block("\n", None, Variant::Full, chosen);
        assert_eq!(read_stamp(&stamped), Some(chosen));
        assert_eq!(read_stamp(&stamped.replace('\n', "\r\n")), Some(chosen), "a file with CRLF line endings");
        let before_stamps = format!("{BEGIN_MARKER}\n# Claw Garden memory protocol\n{END_MARKER}");
        assert_eq!(read_stamp(&before_stamps), None, "a block of before the stamp has no version and no choice");
        let misspelled = format!("{BEGIN_MARKER}\n<!-- clawg 0.88 -->\n# Claw Garden memory protocol\n{END_MARKER}");
        assert_eq!(read_stamp(&misspelled), None);
    }

    #[test]
    fn a_block_is_current_stale_or_newer() {
        let own = v("0.88.0");
        let older = block("\n", None, DEFAULT_VARIANT, Stamp { version: v("0.87.0"), choice: None });
        assert_eq!(freshness(&older, None, own), Freshness::Current, "the same text of another version");
        assert_eq!(freshness(&older.replace('\n', "\r\n"), None, own), Freshness::Current, "the same text with CRLF");
        assert_eq!(freshness(&older, Some(Lang::Es), own), Freshness::Stale, "the other language is other text");
        let spanish = block("\n", Some(Lang::Es), DEFAULT_VARIANT, Stamp { version: own, choice: None });
        assert_eq!(freshness(&spanish, Some(Lang::Es), own), Freshness::Current);

        let before_stamps = format!(
            "{BEGIN_MARKER}\n# Claw Garden memory protocol\n\nJudge each with `resolve_conflict`: `compatible` or `scoped` if both hold.\n{END_MARKER}"
        );
        assert_eq!(freshness(&before_stamps, None, own), Freshness::Stale, "no stamp: written before the stamp");

        let later = format!("{BEGIN_MARKER}\n<!-- clawg 0.90.0 -->\nanother text\n{END_MARKER}");
        assert_eq!(freshness(&later, None, own), Freshness::Newer);
        let same = format!("{BEGIN_MARKER}\n<!-- clawg 0.88.0 -->\nanother text\n{END_MARKER}");
        assert_eq!(freshness(&same, None, own), Freshness::Stale, "this version's stamp over text it does not write");
        let unreadable = format!("{BEGIN_MARKER}\n<!-- clawg 0.99 -->\nanother text\n{END_MARKER}");
        assert_eq!(freshness(&unreadable, None, own), Freshness::Stale, "a stamp that does not read is no stamp");
    }

    #[test]
    fn each_variant_is_its_block() {
        let own = v("0.88.0");
        let stamp = |choice| Stamp { version: own, choice };
        for language in [None, Some(Lang::Es)] {
            let default = block("\n", language, DEFAULT_VARIANT, stamp(None));
            assert_eq!(default, installed_block(language));
            let full = block("\n", language, Variant::Full, stamp(Some(Variant::Full)));
            assert!(full.contains(protocol::text(language).replace("\r\n", "\n").trim_end()), "the whole protocol");

            let short = block("\n", language, Variant::Short, stamp(Some(Variant::Short)));
            assert!(short.starts_with(&format!("{BEGIN_MARKER}\n<!-- clawg 0.88.0 protocol=short -->\n")), "{short}");
            assert!(short.ends_with(&format!("\n{END_MARKER}")), "{short}");
            assert!(short.contains(protocol::short(language).trim_end()));
            assert!(short.len() < 2000 && short.len() < full.len() / 4, "{} bytes", short.len());

            let lean = block("\n", language, Variant::Lean, stamp(Some(Variant::Lean)));
            assert!(lean.starts_with(&format!("{BEGIN_MARKER}\n<!-- clawg 0.88.0 protocol=lean -->\n")), "{lean}");
            assert!(lean.ends_with(&format!("\n{END_MARKER}")), "{lean}");
            assert!(lean.contains(protocol::lean(language).trim_end()));
            assert!(lean.len() < full.len() && lean.len() > short.len(), "{} bytes", lean.len());

            let off = block("\n", language, Variant::Off, stamp(Some(Variant::Off)));
            assert_eq!(off, format!("{BEGIN_MARKER}\n<!-- clawg 0.88.0 protocol=off -->\n{END_MARKER}"));

            for (text, choice) in [(&default, None), (&full, Some(Variant::Full)), (&short, Some(Variant::Short)), (&lean, Some(Variant::Lean)), (&off, Some(Variant::Off))] {
                assert_eq!(freshness(text, language, own), Freshness::Current, "{choice:?} is what its own stamp asks for");
                assert_eq!(read_stamp(text), Some(stamp(choice)));
            }
            let forgotten = short.replacen(" protocol=short", "", 1);
            assert_eq!(freshness(&forgotten, language, own), Freshness::Stale, "a stamp without the choice means the default");
        }
        let short = block("\n", None, Variant::Short, stamp(Some(Variant::Short)));
        assert_eq!(freshness(&short, Some(Lang::Es), own), Freshness::Stale, "the other language is other text");
        let lean = block("\n", None, Variant::Lean, stamp(Some(Variant::Lean)));
        assert_eq!(freshness(&lean, Some(Lang::Es), own), Freshness::Stale, "the other language is other text");
    }

    #[test]
    fn a_stamp_with_an_unknown_variant_reads_as_stale() {
        let own = v("0.88.0");
        let unknown = "<!-- clawg 0.99.0 protocol=leaner -->";
        assert_eq!(Stamp::parse(unknown), None, "a variant this binary does not know");
        let lean = block("\n", None, Variant::Lean, Stamp { version: v("0.99.0"), choice: Some(Variant::Lean) });
        let later = lean.replacen("<!-- clawg 0.99.0 protocol=lean -->", unknown, 1);
        assert_eq!(read_stamp(&later), None, "its stamp reads as none");
        assert_eq!(freshness(&later, None, own), Freshness::Stale, "stale, not newer: the version is never read");
        let plan_ = plan(&asking_for(None, &later), Mode::Install).unwrap();
        assert_eq!((plan_.block, plan_.variant), (BlockStep::Rewritten, Some(Variant::Lean)), "setup writes the default over it");
    }

    fn asking_for(protocol: Option<Variant>, instructions: &str) -> State {
        State { protocol, ..state(None, None, Some(instructions)) }
    }

    #[test]
    fn the_protocol_option_writes_its_variant_and_a_run_without_it_keeps_it() {
        let mine = |block: &str| format!("# Mine\n\nSome rules.\n\n{block}\n\nAfter.\n");
        let before_stamps = mine(&unstamped(None, Variant::Full));

        for variant in [Variant::Short, Variant::Lean, Variant::Off, Variant::Full] {
            let chosen = plan(&asking_for(Some(variant), &before_stamps), Mode::Install).unwrap();
            assert_eq!((chosen.block, chosen.variant), (BlockStep::Rewritten, Some(variant)), "{variant:?}");
            let stamp = Stamp { version: v("0.88.0"), choice: Some(variant) };
            let after = mine(&block("\n", None, variant, stamp));
            assert_eq!(written(&chosen.instructions), after, "the text outside the markers stays");

            let again = plan(&asking_for(None, &after), Mode::Install).unwrap();
            assert_eq!((again.block, &again.instructions, again.variant), (BlockStep::Unchanged, &FileStep::Unchanged, Some(variant)));
            let same = plan(&asking_for(Some(variant), &after), Mode::Install).unwrap();
            assert_eq!(same.block, BlockStep::Unchanged, "asking for what is there changes nothing");
        }

        let from_short = mine(&block("\n", None, Variant::Short, Stamp { version: v("0.88.0"), choice: Some(Variant::Short) }));
        let back = plan(&asking_for(Some(Variant::Lean), &from_short), Mode::Install).unwrap();
        assert!(written(&back.instructions).contains("<!-- clawg 0.88.0 protocol=lean -->"), "a chosen variant is written even when it is the default");

        let none = plan(&asking_for(None, &before_stamps), Mode::Install).unwrap();
        assert_eq!((none.block, none.variant), (BlockStep::Rewritten, Some(Variant::Lean)), "no choice: the default, over the whole block of before");

        let fresh = plan(&State { protocol: Some(Variant::Short), ..state(None, None, None) }, Mode::Install).unwrap();
        assert!(written(&fresh.instructions).starts_with(&format!("{BEGIN_MARKER}\n<!-- clawg 0.88.0 protocol=short -->\n# Claw Garden memory protocol\n")));
        assert_eq!(plan(&state(None, None, None), Mode::Remove).unwrap().variant, None, "removing has no variant");

        let s = State { protocol: Some(Variant::Short), ..state(None, None, Some(&before_stamps)) };
        let (text, _) = report(&plan(&s, Mode::Install).unwrap(), &s, None);
        assert!(text.contains("would update it (protocol=short)"), "{text}");
        let (text, _) = report(&plan(&state(None, None, Some(&before_stamps)), Mode::Install).unwrap(), &state(None, None, None), None);
        assert!(text.contains("would update it (protocol=lean)"), "{text}");
    }

    #[test]
    fn a_new_version_with_the_same_text_rewrites_nothing() {
        for (choice, requested) in
            [(None, None), (Some(Variant::Short), None), (Some(Variant::Short), Some(Variant::Short)), (Some(Variant::Lean), None), (Some(Variant::Off), None)]
        {
            let variant = choice.unwrap_or(DEFAULT_VARIANT);
            let older = block("\n", None, variant, Stamp { version: v("0.87.0"), choice });
            let plan_ = plan(&asking_for(requested, &older), Mode::Install).unwrap();
            assert_eq!((plan_.block, &plan_.instructions), (BlockStep::Unchanged, &FileStep::Unchanged), "{choice:?} {requested:?}");
        }
        let crlf = block("\r\n", None, DEFAULT_VARIANT, Stamp { version: v("0.87.0"), choice: None }) + "\r\n";
        assert_eq!(plan(&asking_for(None, &crlf), Mode::Install).unwrap().block, BlockStep::Unchanged);
    }

    #[test]
    fn a_relative_binary_path_is_refused() {
        let mut s = state(None, None, None);
        s.exe = PathBuf::from("target/debug/clawg");
        assert!(matches!(plan(&s, Mode::Install), Err(SetupError::RelativeExe(_))));
    }

    #[test]
    fn a_binary_setup_would_not_find_again_is_refused() {
        assert_eq!(named_clawg(exe()).unwrap(), exe());
        assert!(matches!(named_clawg(exe().with_file_name("clawg-dev")), Err(SetupError::RenamedExe(_))));
    }

    #[test]
    fn a_matching_server_is_left_alone() {
        let plan = plan(&state(Some(&planned_server_json()), None, None), Mode::Install).unwrap();
        assert_eq!(plan.server_step, ServerStep::Unchanged);
    }

    #[test]
    fn a_different_server_is_a_conflict() {
        let servers = r#"{"mcpServers":{"clawg-dev":{"type":"stdio","command":"/old/clawg","args":["mcp","--profile","dev"]}}}"#;
        let s = state(Some(servers), None, None);
        let plan = plan(&s, Mode::Install).unwrap();
        assert_eq!(plan.server_step, ServerStep::Conflict("/old/clawg mcp --profile dev".into()));
        let (text, code) = report(&plan, &s, None);
        assert_eq!(code, 1);
        assert!(text.contains("registered as `/old/clawg mcp --profile dev`; left as it is"), "{text}");
    }

    #[test]
    fn foreign_hooks_and_keys_keep_their_order() {
        let settings = r#"{
  "theme": "dark",
  "hooks": {
    "UserPromptSubmit": [ { "hooks": [ { "type": "command", "command": "~/bin/remind.sh" } ] } ],
    "PreToolUse": [ { "matcher": "Bash", "hooks": [ { "type": "command", "command": "guard" } ] } ]
  },
  "model": "x"
}"#;
        let plan = plan(&state(None, Some(settings), None), Mode::Install).unwrap();
        let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["theme", "hooks", "model", "env"]);
        let events: Vec<&String> = value["hooks"].as_object().unwrap().keys().collect();
        assert_eq!(events, ["UserPromptSubmit", "PreToolUse", "SessionStart", "SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
        let prompt = value["hooks"]["UserPromptSubmit"].as_array().unwrap();
        assert_eq!(prompt[0]["hooks"][0]["command"], "~/bin/remind.sh");
        assert_eq!(prompt[1]["hooks"][0], hook("user-prompt-submit"));
        assert_eq!(value["hooks"]["PreToolUse"], serde_json::json!([{ "matcher": "Bash", "hooks": [{ "type": "command", "command": "guard" }] }]));
    }

    #[test]
    fn a_different_clawg_hook_is_a_conflict() {
        let settings = r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"\"/old dir/clawg\" hook session-start --agent other --profile dev"}]}]}}"#;
        let plan = plan(&state(None, Some(settings), None), Mode::Install).unwrap();
        assert_eq!(plan.hooks.conflicts, [("SessionStart", "\"/old dir/clawg\" hook session-start --agent other --profile dev".to_string())]);
        assert_eq!(plan.hooks.added, ["UserPromptSubmit", "SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
        let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        assert_eq!(value["hooks"]["SessionStart"].as_array().unwrap().len(), 1, "the conflicting hook is not replaced");

        let ended = shell_hook("/old/clawg hook session-end --agent other --profile dev");
        let ended = super::plan(&state(None, Some(&settings_with(&[("SessionEnd", ended)])), None), Mode::Install).unwrap();
        assert_eq!(ended.hooks.conflicts, [("SessionEnd", "/old/clawg hook session-end --agent other --profile dev".to_string())]);
        assert_eq!(ended.hooks.added, ["SessionStart", "UserPromptSubmit", "PostToolUse", "PostToolUseFailure", "Stop"]);

        let moved = serde_json::json!({ "type": "command", "command": "/old/clawg",
            "args": ["hook", "session-start", "--agent", "claude-code", "--profile", "dev"] });
        let moved = super::plan(&state(None, Some(&settings_with(&[("SessionStart", moved)])), None), Mode::Install).unwrap();
        let shown = "/old/clawg hook session-start --agent claude-code --profile dev".to_string();
        assert_eq!(moved.hooks.conflicts, [("SessionStart", shown)]);
    }

    #[test]
    fn the_hook_runs_the_binary_without_a_shell() {
        let exe = if cfg!(windows) {
            r"C:\Users\Ana María\AppData\Local\Programs\clawg\clawg.exe"
        } else {
            "/home/Ana María/bin/clawg"
        };
        let s = State { exe: PathBuf::from(exe), ..state(None, None, None) };
        let plan = plan(&s, Mode::Install).unwrap();
        let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        for (event, arg) in [("SessionStart", "session-start"), ("UserPromptSubmit", "user-prompt-submit"), ("SessionEnd", "session-end")] {
            let hook = &value["hooks"][event][0]["hooks"][0];
            assert_eq!(hook["command"], exe, "the path as it is, unquoted");
            assert_eq!(hook["args"], serde_json::json!(["hook", arg, "--agent", "claude-code", "--profile", "dev"]));
        }
    }

    #[test]
    fn an_old_shell_hook_of_clawg_is_migrated_in_place() {
        let settings = serde_json::json!({ "theme": "dark", "hooks": {
            "SessionStart": [{ "matcher": "startup|resume|clear|compact",
                "hooks": [shell_hook("/old/clawg hook session-start --agent claude-code --profile dev")] }],
            "UserPromptSubmit": [
                { "hooks": [shell_hook(r#""/home/Ana María/clawg" hook user-prompt-submit --agent claude-code --profile dev"#)] },
                { "hooks": [{ "type": "command", "command": "guard" }] }
            ],
            "SessionEnd": [{ "hooks": [shell_hook("/old/clawg hook session-end --agent claude-code --profile dev")] }]
        }})
        .to_string();
        let first = plan(&state(None, Some(&settings), None), Mode::Install).unwrap();
        assert_eq!(first.hooks.migrated, ["SessionStart", "UserPromptSubmit", "SessionEnd"]);
        assert_eq!(first.hooks.added, ["PostToolUse", "PostToolUseFailure", "Stop"], "the hooks of a later version are added, not migrated");
        assert!(first.hooks.conflicts.is_empty(), "{:?}", first.hooks);
        let value: Value = serde_json::from_str(written(&first.settings)).unwrap();
        assert_eq!(
            value,
            serde_json::json!({ "theme": "dark", "hooks": {
                "SessionStart": [{ "matcher": "startup|resume|clear|compact", "hooks": [hook("session-start")] }],
                "UserPromptSubmit": [{ "hooks": [hook("user-prompt-submit")] }, { "hooks": [{ "type": "command", "command": "guard" }] }],
                "SessionEnd": [{ "hooks": [hook("session-end")] }],
                "PostToolUse": [{ "matcher": "Bash", "hooks": [hook("post-tool-use")] }],
                "PostToolUseFailure": [{ "matcher": "Bash", "hooks": [hook("post-tool-use-failure")] }],
                "Stop": [{ "hooks": [hook("stop")] }]
            }, "env": telemetry_env() })
        );
        let s = state(None, Some(&settings), None);
        let (text, code) = report(&first, &s, None);
        assert_eq!(code, 0, "{text}");
        assert!(text.contains("would migrate SessionStart, UserPromptSubmit, SessionEnd to run without a shell"), "{text}");

        let second = plan(&state(None, after(Some(&settings), &first.settings).as_deref(), None), Mode::Install).unwrap();
        assert_eq!(second.hooks.unchanged, ["SessionStart", "UserPromptSubmit", "SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
        assert_eq!(second.settings, FileStep::Unchanged);

        let both = settings_with(&[
            ("SessionStart", hook("session-start")),
            ("SessionStart", shell_hook("/opt/clawg/clawg hook session-start --agent claude-code --profile dev")),
        ]);
        let plan = plan(&state(None, Some(&both), None), Mode::Install).unwrap();
        assert_eq!(plan.hooks.migrated, ["SessionStart"]);
        assert_eq!(plan.hooks.added, ["UserPromptSubmit", "SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
        let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        assert_eq!(value["hooks"]["SessionStart"], serde_json::json!([{ "hooks": [hook("session-start")] }]), "it would run twice");
    }

    #[test]
    fn an_edited_shell_hook_is_still_a_conflict() {
        for edited in [
            "/old/clawg hook session-start --agent claude-code --profile dev --verbose",
            "/old/clawg  hook session-start --agent claude-code --profile dev",
            "'/old/clawg' hook session-start --agent claude-code --profile dev",
            "/old/clawg hook session-start --agent claude-code --profile=dev",
        ] {
            let settings = settings_with(&[("SessionStart", shell_hook(edited))]);
            let plan = plan(&state(None, Some(&settings), None), Mode::Install).unwrap();
            assert_eq!(plan.hooks.conflicts, [("SessionStart", edited.to_string())], "{edited}");
            assert!(plan.hooks.migrated.is_empty(), "{edited}");
            let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
            assert_eq!(value["hooks"]["SessionStart"], serde_json::json!([{ "hooks": [shell_hook(edited)] }]), "{edited}");
        }
    }

    #[test]
    fn remove_takes_both_forms() {
        let foreign = serde_json::json!({ "type": "command", "command": "echo hi" });
        let exec = serde_json::json!({ "type": "command", "command": "/elsewhere/clawg",
            "args": ["hook", "session-start", "--agent", "a", "--profile", "dev"] });
        let settings = settings_with(&[
            ("SessionStart", exec),
            ("SessionStart", foreign.clone()),
            ("UserPromptSubmit", shell_hook("clawg hook user-prompt-submit --agent a --profile dev")),
            ("SessionEnd", hook("session-end")),
        ]);
        let plan = plan(&state(None, Some(&settings), None), Mode::Remove).unwrap();
        assert_eq!(plan.hooks.removed, ["SessionStart", "UserPromptSubmit", "SessionEnd"]);
        let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        assert_eq!(value, serde_json::json!({ "hooks": { "SessionStart": [{ "hooks": [foreign] }] } }));
    }

    #[test]
    fn a_hook_of_the_other_profile_is_not_ours() {
        let prod = "clawg hook session-start --agent claude-code --profile prod";
        let settings = format!(r#"{{"hooks":{{"SessionStart":[{{"hooks":[{{"type":"command","command":"{prod}"}}]}}]}}}}"#);
        let plan_ = plan(&state(None, Some(&settings), None), Mode::Install).unwrap();
        assert_eq!(plan_.hooks.added, ["SessionStart", "UserPromptSubmit", "SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
        let removing = plan(&state(None, Some(&settings), None), Mode::Remove).unwrap();
        assert_eq!(removing.settings, FileStep::Unchanged, "the prod hook stays");
    }

    #[test]
    fn the_block_follows_the_preferred_language() {
        let spanish = State { language: Some(Lang::Es), ..state(None, None, None) };
        let plan_ = plan(&spanish, Mode::Install).unwrap();
        let text = written(&plan_.instructions);
        assert!(text.contains("# Protocolo de memoria de Claw Garden"), "{text}");
        assert!(text.contains("Escríbela en español, y busca en español también."), "{text}");
        assert_eq!(text, format!("{}\n", installed_block(Some(Lang::Es))));
        assert_ne!(installed_block(Some(Lang::Es)), installed_block(None));
    }

    #[test]
    fn the_setup_report_speaks_spanish() {
        let installed = format!("# Mine\n\n{}\n", installed_block(None));
        let s = State { language: Some(Lang::Es), ..state(None, None, Some(&installed)) };
        let plan_ = plan(&s, Mode::Install).unwrap();
        let (dry, code) = report(&plan_, &s, None);
        assert_eq!(code, 0);
        for needed in [
            "servidor mcp clawg-dev: se registraría (claude mcp add --scope user clawg-dev -- ",
            ": se agregarían SessionStart, UserPromptSubmit, SessionEnd, PostToolUse, PostToolUseFailure, Stop",
            "protocolo de memoria en ",
            ": se actualizaría",
        ] {
            assert!(dry.contains(needed), "missing {needed:?} in:\n{dry}");
        }
        let applied = Applied {
            server: ServerOutcome::Manual,
            backups: vec![PathBuf::from("/b/settings.json.1")],
            pruned: vec![PathBuf::from("/b/settings.json.0")],
            failures: vec![],
        };
        let (text, code) = report(&plan_, &s, Some(&applied));
        assert_eq!(code, 1, "the manual command is not done");
        for needed in [
            "servidor mcp clawg-dev: claude no está en el PATH; regístralo con:\n  claude mcp add --scope user clawg-dev -- ",
            ": agregados SessionStart, UserPromptSubmit, SessionEnd, PostToolUse, PostToolUseFailure, Stop",
            ": actualizado",
            "archivo anterior copiado a /b/settings.json.1",
            "copia más vieja borrada: /b/settings.json.0",
            "Abre una sesión nueva de Claude Code para que el cambio tenga efecto.",
        ] {
            assert!(text.contains(needed), "missing {needed:?} in:\n{text}");
        }

        let servers = r#"{"mcpServers":{"clawg-dev":{"type":"stdio","command":"/old/clawg","args":["mcp","--profile","dev"]}}}"#;
        let conflict = State { language: Some(Lang::Es), ..state(Some(servers), None, None) };
        let (text, code) = report(&plan(&conflict, Mode::Install).unwrap(), &conflict, None);
        assert_eq!(code, 1);
        assert!(text.contains("registrado como `/old/clawg mcp --profile dev`; queda como está"), "{text}");
    }

    #[test]
    fn another_language_rewrites_the_block() {
        let installed = format!("# Mine\n\n{}\n", installed_block(None));
        assert_eq!(plan(&state(None, None, Some(&installed)), Mode::Install).unwrap().block, BlockStep::Unchanged);
        let spanish = State { language: Some(Lang::Es), ..state(None, None, Some(&installed)) };
        let plan_ = plan(&spanish, Mode::Install).unwrap();
        assert_eq!(plan_.block, BlockStep::Rewritten, "what a --dry-run reports, since it plans the same");
        assert_eq!(written(&plan_.instructions), format!("# Mine\n\n{}\n", installed_block(Some(Lang::Es))));
    }

    #[test]
    fn the_block_is_appended_and_rewritten_in_place() {
        let mine = "# My rules\n\nUse tabs.\n";
        let plan_ = plan(&state(None, None, Some(mine)), Mode::Install).unwrap();
        let added = written(&plan_.instructions).to_string();
        assert_eq!(added, format!("{mine}\n{}\n", installed_block(None)));

        let stale = format!("# My rules\n\n{BEGIN_MARKER}\nold protocol\n{END_MARKER}\n\nAfter.\n");
        let plan_ = plan(&state(None, None, Some(&stale)), Mode::Install).unwrap();
        assert_eq!(plan_.block, BlockStep::Rewritten);
        assert_eq!(written(&plan_.instructions), format!("# My rules\n\n{}\n\nAfter.\n", installed_block(None)));

        let crlf = "line one\r\nline two\r\n";
        let plan_ = plan(&state(None, None, Some(crlf)), Mode::Install).unwrap();
        let text = written(&plan_.instructions);
        assert!(text.starts_with("line one\r\nline two\r\n\r\n<!--"), "{text:?}");
        assert!(!text.replace("\r\n", "").contains('\n'), "every line ends in CRLF");
    }

    #[test]
    fn a_lone_marker_writes_nothing() {
        for text in [format!("x\n{BEGIN_MARKER}\ny\n"), format!("{END_MARKER}\n{BEGIN_MARKER}\n"), format!("{BEGIN_MARKER}\n{END_MARKER}\n{END_MARKER}\n")] {
            for mode in [Mode::Install, Mode::Remove] {
                let err = plan(&state(None, None, Some(&text)), mode).unwrap_err();
                assert!(matches!(err, SetupError::LoneMarker { .. }), "{text:?}: {err}");
            }
        }
    }

    #[test]
    fn an_invalid_settings_file_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let s = State {
            settings: File { path: dir.path().join("settings.json"), text: Some(r#"{"hooks": {"#.into()) },
            instructions: File { path: dir.path().join("CLAUDE.md"), text: None },
            ..state(None, None, None)
        };
        let err = run_in(s, Mode::Install, false, None, dir.path(), 0).unwrap_err();
        assert!(err.to_string().contains("is not valid JSON"), "{err}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "nothing was written");

        let not_a_list = r#"{"hooks":{"SessionStart":{}}}"#;
        assert!(matches!(plan(&state(None, Some(not_a_list), None), Mode::Install), Err(SetupError::Unexpected { .. })));
    }

    #[test]
    fn a_second_run_changes_nothing() {
        let settings = r#"{"theme":"dark"}"#;
        let mine = "Use tabs.\n";
        let first = plan(&state(None, Some(settings), Some(mine)), Mode::Install).unwrap();
        let s = state(
            Some(&planned_server_json()),
            after(Some(settings), &first.settings).as_deref(),
            after(Some(mine), &first.instructions).as_deref(),
        );
        let second = plan(&s, Mode::Install).unwrap();
        assert_eq!(second.server_step, ServerStep::Unchanged);
        assert_eq!(second.hooks.unchanged, ["SessionStart", "UserPromptSubmit", "SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
        assert_eq!((&second.settings, &second.instructions), (&FileStep::Unchanged, &FileStep::Unchanged));
        let (text, code) = report(&second, &s, Some(&Applied { server: ServerOutcome::NotRun, backups: vec![], pruned: vec![], failures: vec![] }));
        assert_eq!(code, 0);
        assert!(!text.contains("Open a new"), "{text}");
    }

    #[test]
    fn a_run_over_an_install_without_the_session_end_hook_adds_only_it() {
        let earlier = settings_text(
            serde_json::json!({ "theme": "dark", "hooks": {
                "SessionStart": [{ "matcher": "startup|resume|clear|compact", "hooks": [hook("session-start")] }],
                "UserPromptSubmit": [{ "hooks": [hook("user-prompt-submit")] }]
            }})
            .as_object()
            .unwrap()
            .clone(),
        );
        let s = state(Some(&planned_server_json()), Some(&earlier), None);
        let plan = plan(&s, Mode::Install).unwrap();
        assert_eq!(plan.hooks.added, ["SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
        assert_eq!(plan.hooks.unchanged, ["SessionStart", "UserPromptSubmit"]);
        assert!(plan.hooks.migrated.is_empty() && plan.hooks.conflicts.is_empty(), "{:?}", plan.hooks);

        let text = written(&plan.settings);
        let kept = earlier.strip_suffix("\n  }\n}\n").expect("the end of the hooks and of the file");
        let added = text.strip_prefix(kept).unwrap_or_else(|| panic!("what was there is as it was, byte for byte:\n{text}"));
        let value: Value = serde_json::from_str(text).unwrap();
        assert_eq!(value["hooks"]["SessionEnd"], serde_json::json!([{ "hooks": [hook("session-end")] }]), "no matcher");
        assert!(added.starts_with(",\n    \"SessionEnd\": ["), "{added}");

        let (report, code) = report(&plan, &s, None);
        assert_eq!(code, 0, "{report}");
        assert!(report.contains("would add SessionEnd, PostToolUse, PostToolUseFailure, Stop; SessionStart, UserPromptSubmit already there"), "{report}");
    }

    #[test]
    fn a_run_over_an_install_without_the_tool_hooks_adds_only_them() {
        let earlier = settings_text(
            serde_json::json!({ "theme": "dark", "hooks": {
                "SessionStart": [{ "matcher": "startup|resume|clear|compact", "hooks": [hook("session-start")] }],
                "UserPromptSubmit": [{ "hooks": [hook("user-prompt-submit")] }],
                "SessionEnd": [{ "hooks": [hook("session-end")] }]
            }})
            .as_object()
            .unwrap()
            .clone(),
        );
        let s = state(Some(&planned_server_json()), Some(&earlier), None);
        let plan = plan(&s, Mode::Install).unwrap();
        assert_eq!(plan.hooks.added, ["PostToolUse", "PostToolUseFailure", "Stop"]);
        assert_eq!(plan.hooks.unchanged, ["SessionStart", "UserPromptSubmit", "SessionEnd"]);
        assert!(plan.hooks.migrated.is_empty() && plan.hooks.conflicts.is_empty(), "{:?}", plan.hooks);

        let text = written(&plan.settings);
        let kept = earlier.strip_suffix("\n  }\n}\n").expect("the end of the hooks and of the file");
        let added = text.strip_prefix(kept).unwrap_or_else(|| panic!("what was there is as it was, byte for byte:\n{text}"));
        assert!(added.starts_with(",\n    \"PostToolUse\": ["), "{added}");

        let (report, code) = report(&plan, &s, None);
        assert_eq!(code, 0, "{report}");
        assert!(report.contains("would add PostToolUse, PostToolUseFailure, Stop; SessionStart, UserPromptSubmit, SessionEnd already there"), "{report}");
    }

    #[test]
    fn a_tool_hook_counts_only_under_a_matcher_that_runs_after_a_shell_call() {
        let with = |tool_groups: Value| {
            let settings = serde_json::json!({ "hooks": {
                "SessionStart": [{ "matcher": "startup", "hooks": [hook("session-start")] }],
                "UserPromptSubmit": [{ "hooks": [hook("user-prompt-submit")] }],
                "SessionEnd": [{ "hooks": [hook("session-end")] }],
                "PostToolUse": tool_groups.clone(),
                "PostToolUseFailure": tool_groups,
                "Stop": [{ "hooks": [hook("stop")] }]
            }})
            .to_string();
            let plan = plan(&state(None, Some(&settings), None), Mode::Install).unwrap();
            let missing = missing_tool_hooks(&settings, Profile::Dev);
            (plan, missing)
        };

        let (elsewhere, missing) = with(serde_json::json!([{ "matcher": "Edit", "hooks": [hook("post-tool-use"), hook("post-tool-use-failure")] }]));
        assert_eq!(elsewhere.hooks.added, ["PostToolUse", "PostToolUseFailure"], "{:?}", elsewhere.hooks);
        assert_eq!(elsewhere.hooks.unchanged, ["SessionStart", "UserPromptSubmit", "SessionEnd", "Stop"], "a session-start hook counts under any matcher");
        assert!(elsewhere.hooks.conflicts.is_empty(), "{:?}", elsewhere.hooks);
        assert_eq!(missing, ["PostToolUse", "PostToolUseFailure"]);
        let value: Value = serde_json::from_str(written(&elsewhere.settings)).unwrap();
        assert_eq!(value["hooks"]["PostToolUse"][1], serde_json::json!({ "matcher": "Bash", "hooks": [hook("post-tool-use")] }));

        // A space in a regular expression is one more character to match.
        let (regex, missing) = with(serde_json::json!([{ "matcher": "Notebook.*| Bash", "hooks": [hook("post-tool-use"), hook("post-tool-use-failure")] }]));
        assert_eq!(regex.hooks.added, ["PostToolUse", "PostToolUseFailure"], "{:?}", regex.hooks);
        assert_eq!(missing, ["PostToolUse", "PostToolUseFailure"]);

        for matcher in [Some("Edit|Bash"), Some("Edit| Bash"), Some("Edit , Bash"), Some("*"), Some(""), None] {
            let mut group = serde_json::json!({ "hooks": [hook("post-tool-use"), hook("post-tool-use-failure")] });
            if let Some(m) = matcher {
                group["matcher"] = m.into();
            }
            let (there, missing) = with(serde_json::json!([group]));
            assert!(there.hooks.added.is_empty(), "{matcher:?}: {:?}", there.hooks);
            assert!(missing.is_empty(), "{matcher:?}: {missing:?}");
        }
    }

    #[test]
    fn an_old_tool_hook_is_migrated_only_under_a_matcher_that_runs_after_a_shell_call() {
        let old = |arg: &str| shell_hook(&format!("/old/clawg hook {arg} --agent claude-code --profile dev"));
        let settings = serde_json::json!({ "hooks": {
            "SessionStart": [{ "hooks": [hook("session-start")] }],
            "PostToolUse": [
                { "matcher": "Edit", "hooks": [old("post-tool-use")] },
                { "matcher": "Bash", "hooks": [old("post-tool-use")] }
            ]
        }})
        .to_string();
        let plan = plan(&state(None, Some(&settings), None), Mode::Install).unwrap();
        assert_eq!(plan.hooks.migrated, ["PostToolUse"], "{:?}", plan.hooks);
        let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        assert_eq!(
            value["hooks"]["PostToolUse"],
            serde_json::json!([
                { "matcher": "Edit", "hooks": [old("post-tool-use")] },
                { "matcher": "Bash", "hooks": [hook("post-tool-use")] }
            ]),
            "a group that never runs after a shell call is left as it was"
        );
    }

    #[test]
    fn the_tool_hooks_match_bash_only() {
        let plan = plan(&state(None, None, None), Mode::Install).unwrap();
        let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        for (event, arg) in [("PostToolUse", "post-tool-use"), ("PostToolUseFailure", "post-tool-use-failure")] {
            assert_eq!(value["hooks"][event], serde_json::json!([{ "matcher": "Bash", "hooks": [hook(arg)] }]), "{event}");
        }
        assert_eq!(value["hooks"]["SessionStart"][0]["matcher"], "startup|resume|clear|compact");
        for event in ["UserPromptSubmit", "SessionEnd"] {
            assert!(value["hooks"][event][0].get("matcher").is_none(), "{event} runs for everything");
        }

        let other = shell_hook("/old/clawg hook post-tool-use --agent other --profile dev");
        let conflicting = super::plan(&state(None, Some(&settings_with(&[("PostToolUse", other)])), None), Mode::Install).unwrap();
        assert_eq!(conflicting.hooks.conflicts, [("PostToolUse", "/old/clawg hook post-tool-use --agent other --profile dev".to_string())]);
        assert!(conflicting.hooks.added.contains(&"PostToolUseFailure"), "{:?}", conflicting.hooks);
    }

    #[test]
    fn remove_takes_the_tool_hooks_too() {
        let foreign = serde_json::json!({ "type": "command", "command": "echo hi" });
        let settings = serde_json::json!({ "hooks": {
            "SessionStart": [{ "matcher": "startup|resume|clear|compact", "hooks": [hook("session-start")] }],
            "PostToolUse": [{ "matcher": "Bash", "hooks": [hook("post-tool-use")] }, { "matcher": "Edit", "hooks": [foreign.clone()] }],
            "PostToolUseFailure": [{ "matcher": "Bash", "hooks": [hook("post-tool-use-failure")] }],
            "Stop": [{ "hooks": [hook("stop")] }]
        }})
        .to_string();
        let plan = plan(&state(None, Some(&settings), None), Mode::Remove).unwrap();
        assert_eq!(plan.hooks.removed, ["SessionStart", "PostToolUse", "PostToolUseFailure", "Stop"]);
        let value: Value = serde_json::from_str(written(&plan.settings)).unwrap();
        assert_eq!(value, serde_json::json!({ "hooks": { "PostToolUse": [{ "matcher": "Edit", "hooks": [foreign] }] } }));
    }

    #[test]
    fn dry_run_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let s = State {
            settings: File { path: dir.path().join("settings.json"), text: None },
            instructions: File { path: dir.path().join("CLAUDE.md"), text: None },
            ..state(None, None, None)
        };
        let (text, code) = run_in(s, Mode::Install, true, Some(Path::new("/nonexistent/claude")), dir.path(), 0).unwrap();
        assert_eq!(code, 0);
        assert!(text.contains("would register it"), "{text}");
        assert!(text.contains("would add SessionStart, UserPromptSubmit, SessionEnd, PostToolUse, PostToolUseFailure, Stop"), "{text}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn remove_after_setup_gives_back_the_files() {
        let foreign = r#"{
  "hooks": {
    "SessionStart": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "echo hi"
          }
        ]
      }
    ]
  }
}
"#;
        for (settings, mine) in [(None, None), (Some(foreign), Some("Use tabs.\n")), (Some("{}"), Some(""))] {
            let installed = plan(&state(None, settings, mine), Mode::Install).unwrap();
            let s = state(
                Some(&planned_server_json()),
                after(settings, &installed.settings).as_deref(),
                after(mine, &installed.instructions).as_deref(),
            );
            let removed = plan(&telemetry_kept(s.clone()), Mode::Remove).unwrap();
            assert_eq!(removed.server_step, ServerStep::Remove);
            assert_eq!(removed.telemetry.step, telemetry::TelemetryStep::Removed);
            assert_eq!(removed.hooks.removed, ["SessionStart", "UserPromptSubmit", "SessionEnd", "PostToolUse", "PostToolUseFailure", "Stop"]);
            let settings_back = after(s.settings.text.as_deref(), &removed.settings);
            let expected_settings = match settings {
                None | Some("{}") => Some("{}\n".to_string()),
                Some(text) => Some(text.to_string()),
            };
            assert_eq!(settings_back, expected_settings, "{settings:?}");
            let md_back = after(s.instructions.text.as_deref(), &removed.instructions);
            assert_eq!(md_back.as_deref(), mine.filter(|m| !m.is_empty()), "{mine:?}");
        }
    }

    #[test]
    fn remove_keeps_the_block_while_the_other_profile_is_registered() {
        let both = r#"{"mcpServers":{"clawg":{"command":"/opt/clawg/clawg","args":["mcp","--profile","prod"]},"clawg-dev":{"command":"/x/clawg","args":["mcp"]}}}"#;
        let md = format!("{}\n", installed_block(None));
        let plan = plan(&state(Some(both), None, Some(&md)), Mode::Remove).unwrap();
        assert_eq!(plan.server_step, ServerStep::Remove);
        assert_eq!((plan.block, &plan.instructions), (BlockStep::Kept, &FileStep::Unchanged));
    }

    #[test]
    fn remove_leaves_a_foreign_server() {
        let servers = r#"{"mcpServers":{"clawg-dev":{"command":"npx","args":["other-server"]}}}"#;
        let plan = plan(&state(Some(servers), None, None), Mode::Remove).unwrap();
        assert_eq!(plan.server_step, ServerStep::Conflict("npx other-server".into()));
        assert_eq!(plan.block, BlockStep::Absent);
    }

    #[test]
    fn without_claude_the_command_is_printed() {
        let dir = tempfile::tempdir().unwrap();
        let s = State {
            settings: File { path: dir.path().join("claude").join("settings.json"), text: None },
            instructions: File { path: dir.path().join("claude").join("CLAUDE.md"), text: None },
            ..state(None, None, None)
        };
        let (text, code) = run_in(s, Mode::Install, false, None, dir.path(), 0).unwrap();
        assert_eq!(code, 1);
        let line = format!("claude mcp add --scope user clawg-dev -- {} mcp --profile dev --agent claude-code", exe().display());
        assert!(text.contains(&format!("claude is not on the PATH; register it with:\n  {line}")), "{text}");
        assert!(dir.path().join("claude").join("settings.json").is_file(), "the hooks are installed anyway");
        assert!(dir.path().join("claude").join("CLAUDE.md").is_file());
    }

    #[test]
    fn apply_copies_the_previous_file_first() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        std::fs::write(&settings, r#"{"theme":"dark"}"#).unwrap();
        let s = State {
            settings: File { path: settings.clone(), text: Some(r#"{"theme":"dark"}"#.into()) },
            instructions: File { path: dir.path().join("CLAUDE.md"), text: None },
            servers: File { path: dir.path().join(".claude.json"), text: Some(planned_server_json()) },
            ..state(None, None, None)
        };
        let data = dir.path().join("data");
        let (text, code) = run_in(s, Mode::Install, false, None, &data, 1_700_000_000_000).unwrap();
        assert_eq!(code, 0, "{text}");
        let copy = data.join("backups").join("setup").join(format!("settings.json-{}", stamp(1_700_000_000_000)));
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), r#"{"theme":"dark"}"#);
        assert!(text.contains(&format!("previous file copied to {}", copy.display())), "{text}");
        let value: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(value["hooks"]["SessionStart"][0]["hooks"][0], hook("session-start"));
        assert!(temporaries(dir.path()).is_empty());
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[cfg(unix)]
    fn chmod(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// The names in `dir` a write left behind.
    fn temporaries(dir: &Path) -> Vec<std::ffi::OsString> {
        let names = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name());
        names.filter(|n| n.to_string_lossy().ends_with(".clawg-tmp")).collect()
    }

    /// The files as read from `config`, as `read_state` reads them.
    #[cfg(unix)]
    fn state_in(config: &Path, servers: Option<&str>) -> State {
        let read = |name: &str| super::read(config.join(name)).unwrap();
        State {
            servers: File { path: config.join(".claude.json"), text: servers.map(String::from) },
            settings: read("settings.json"),
            instructions: read("CLAUDE.md"),
            ..state(None, None, None)
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_is_written_through_its_link() {
        let dir = tempfile::tempdir().unwrap();
        let (config, dotfiles, data) = (dir.path().join("config"), dir.path().join("dotfiles"), dir.path().join("data"));
        std::fs::create_dir_all(&config).unwrap();
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::write(dotfiles.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
        chmod(&dotfiles.join("settings.json"), 0o600);
        std::fs::write(dotfiles.join("CLAUDE.md"), "").unwrap();
        std::os::unix::fs::symlink(dotfiles.join("settings.json"), config.join("settings.json")).unwrap();
        std::os::unix::fs::symlink(dotfiles.join("CLAUDE.md"), config.join("CLAUDE.md")).unwrap();

        let (text, code) = run_in(state_in(&config, Some(&planned_server_json())), Mode::Install, false, None, &data, 0).unwrap();
        assert_eq!(code, 0, "{text}");
        for name in ["settings.json", "CLAUDE.md"] {
            let link = config.join(name);
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "{name} is still a link");
            assert_eq!(std::fs::read_link(&link).unwrap(), dotfiles.join(name));
        }
        let value: Value = serde_json::from_str(&std::fs::read_to_string(dotfiles.join("settings.json")).unwrap()).unwrap();
        assert_eq!(value["hooks"]["SessionStart"][0]["hooks"][0], hook("session-start"));
        assert_eq!(mode(&dotfiles.join("settings.json")), 0o600);
        assert!(std::fs::read_to_string(dotfiles.join("CLAUDE.md")).unwrap().starts_with(BEGIN_MARKER));
        assert!(temporaries(&config).is_empty() && temporaries(&dotfiles).is_empty());

        let (text, code) = run_in(state_in(&config, None), Mode::Remove, false, None, &data, 1).unwrap();
        assert_eq!(code, 0, "{text}");
        assert!(std::fs::symlink_metadata(config.join("CLAUDE.md")).unwrap().file_type().is_symlink(), "removing the block keeps the link");
        assert_eq!(std::fs::read_to_string(dotfiles.join("CLAUDE.md")).unwrap(), "", "and leaves what it points to empty");

        let dangling = dir.path().join("elsewhere");
        std::fs::create_dir_all(&dangling).unwrap();
        std::fs::remove_file(config.join("CLAUDE.md")).unwrap();
        std::os::unix::fs::symlink(dangling.join("missing").join("CLAUDE.md"), config.join("CLAUDE.md")).unwrap();
        let (text, code) = run_in(state_in(&config, Some(&planned_server_json())), Mode::Install, false, None, &data, 2).unwrap();
        assert_eq!(code, 1, "{text}");
        assert!(text.contains(&format!("cannot write {}", config.join("CLAUDE.md").display())), "{text}");
        assert!(std::fs::symlink_metadata(config.join("CLAUDE.md")).unwrap().file_type().is_symlink(), "a broken link is left as it is");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_keeps_its_mode_and_copies_are_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let (config, data) = (dir.path().join("config"), dir.path().join("data"));
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
        chmod(&config.join("settings.json"), 0o640);
        std::fs::write(config.join("CLAUDE.md"), "Use tabs.\n").unwrap();
        chmod(&config.join("CLAUDE.md"), 0o600);

        let (text, code) = run_in(state_in(&config, Some(&planned_server_json())), Mode::Install, false, None, &data, 0).unwrap();
        assert_eq!(code, 0, "{text}");
        assert_eq!(mode(&config.join("settings.json")), 0o600, "it names the telemetry secret now");
        assert_eq!(mode(&config.join("CLAUDE.md")), 0o600);
        let copies: Vec<PathBuf> = std::fs::read_dir(data.join("backups").join("setup")).unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(copies.len(), 2, "{copies:?}");
        for copy in copies {
            assert_eq!(mode(&copy), 0o600, "{}", copy.display());
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_settings_with_the_telemetry_secret_lose_their_mode() {
        let dir = tempfile::tempdir().unwrap();
        let (config, data) = (dir.path().join("config"), dir.path().join("data"));
        std::fs::create_dir_all(&config).unwrap();
        let settings = config.join("settings.json");
        let server = planned_server_json();

        let (text, code) = run_in(state_in(&config, Some(&server)), Mode::Install, false, None, &data, 0).unwrap();
        assert_eq!(code, 0, "{text}");
        assert_eq!(mode(&settings), 0o600, "a new file with the secret");

        std::fs::write(&settings, r#"{"theme":"dark"}"#).unwrap();
        chmod(&settings, 0o644);
        let mut s = state_in(&config, Some(&server));
        s.telemetry.asked = Some(false);
        let (text, code) = run_in(s, Mode::Install, false, None, &data, 1).unwrap();
        assert_eq!(code, 0, "{text}");
        assert_eq!(mode(&settings), 0o644, "without it the mode stays");
    }

    #[cfg(unix)]
    #[test]
    fn setup_copies_go_in_a_private_directory() {
        let dir = tempfile::tempdir().unwrap();
        let (config, data) = (dir.path().join("config"), dir.path().join("data"));
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        chmod(&data, 0o755);

        let (text, code) = run_in(state_in(&config, Some(&planned_server_json())), Mode::Install, false, None, &data, 0).unwrap();

        assert_eq!(code, 0, "{text}");
        assert_eq!(mode(&data), 0o700);
        assert_eq!(mode(&data.join("backups")), 0o700);
        assert_eq!(mode(&data.join("backups").join("setup")), 0o700);
    }

    #[test]
    fn stale_copies_are_the_oldest_beyond_the_limit() {
        let copy = |name: &str, ms: i64| format!("{name}-{}", stamp(ms));
        let mut names: Vec<String> = (1..=7).rev().map(|ms| copy("settings.json", ms)).collect();
        names.extend([copy("CLAUDE.md", 0), "settings.json-old".into(), "settings.json.bak".into(), copy("settings.json", 8) + "x"]);
        assert_eq!(stale_copies(&names, "settings.json", 5), [copy("settings.json", 1), copy("settings.json", 2)]);
        assert!(stale_copies(&names, "CLAUDE.md", 5).is_empty());
    }

    #[test]
    fn only_the_newest_copies_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let copies = data.join("backups").join("setup");
        std::fs::create_dir_all(&copies).unwrap();
        for ms in 1..=6 {
            std::fs::write(copies.join(format!("settings.json-{}", stamp(ms))), "old").unwrap();
        }
        std::fs::write(copies.join(format!("CLAUDE.md-{}", stamp(1))), "old").unwrap();
        std::fs::write(copies.join("notes.txt"), "mine").unwrap();
        let s = State {
            settings: File { path: dir.path().join("settings.json"), text: Some("{}".into()) },
            instructions: File { path: dir.path().join("CLAUDE.md"), text: None },
            servers: File { path: dir.path().join(".claude.json"), text: Some(planned_server_json()) },
            ..state(None, None, None)
        };
        let (text, code) = run_in(s, Mode::Install, false, None, &data, 1_700_000_000_000).unwrap();
        assert_eq!(code, 0, "{text}");
        let mut left: Vec<String> = std::fs::read_dir(&copies).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let mut expected: Vec<String> = (3..=6).map(|ms| format!("settings.json-{}", stamp(ms))).collect();
        expected.extend([format!("settings.json-{}", stamp(1_700_000_000_000)), format!("CLAUDE.md-{}", stamp(1)), "notes.txt".into()]);
        expected.sort();
        assert_eq!(left, expected);
        for ms in [1, 2] {
            let gone = copies.join(format!("settings.json-{}", stamp(ms)));
            assert!(text.contains(&format!("older copy removed: {}", gone.display())), "{text}");
        }
    }

    #[test]
    fn locations_follow_claude_config_dir() {
        let home = Path::new("/home/u");
        assert_eq!(
            locations(Some(home), None).unwrap(),
            (home.join(".claude.json"), home.join(".claude").join("settings.json"), home.join(".claude").join("CLAUDE.md"))
        );
        let cfg = PathBuf::from("/cfg");
        assert_eq!(
            locations(None, Some(cfg.clone().into_os_string())).unwrap(),
            (cfg.join(".claude.json"), cfg.join("settings.json"), cfg.join("CLAUDE.md"))
        );
        assert!(matches!(locations(None, Some(OsString::new())), Err(SetupError::NoHome)));
    }

    #[test]
    fn find_claude_takes_the_first_on_the_path() {
        let name = if cfg!(windows) { "claude.exe" } else { "claude" };
        let entries = [PathBuf::new(), PathBuf::from("/a"), PathBuf::from("/b")];
        let found = find_claude(&entries, |p| p.starts_with("/b") || p == Path::new("/c").join(name));
        assert_eq!(found, Some(PathBuf::from("/b").join(name)));
        assert_eq!(find_claude(&entries, |_| false), None);
    }

    #[test]
    fn a_hook_command_splits_like_a_shell() {
        assert_eq!(split_command(r#""/my dir/clawg" hook  session-start --profile 'dev'"#), ["/my dir/clawg", "hook", "session-start", "--profile", "dev"]);
        assert_eq!(split_command(r"a\ b c"), ["a b", "c"]);
        assert_eq!(split_command(r#""" x"#), ["", "x"]);
        let ours = |hook: Value| is_clawg_hook(&hook, "session-start", Profile::Dev);
        assert!(ours(shell_hook(r#""C:/Program Files/clawg/clawg.exe" hook session-start --agent a --profile=dev"#)));
        assert!(!ours(shell_hook("clawg hook session-start --agent a")), "no profile");
        assert!(!ours(shell_hook("clawgx hook session-start --profile dev")));
        assert!(!ours(shell_hook("clawg hook user-prompt-submit --profile dev")));
        assert!(ours(serde_json::json!({ "command": r"C:\x\clawg.exe", "args": ["hook", "session-start", "--profile=dev"] })));
        assert!(!ours(serde_json::json!({ "command": "clawg hook session-start --profile dev", "args": [] })), "args make command a program");
        assert!(!ours(serde_json::json!({ "command": "/x/clawg", "args": ["hook", "session-start", "--profile", 1] })));
    }

    #[test]
    fn the_old_command_is_quoted_as_setup_quoted_it() {
        let args = |program: &str| [program, "hook", "session-start"].map(String::from);
        assert_eq!(legacy_command(&args("/opt/clawg/clawg")), "/opt/clawg/clawg hook session-start");
        assert_eq!(legacy_command(&args("C:/Users/me/clawg.exe")), "C:/Users/me/clawg.exe hook session-start");
        assert_eq!(legacy_command(&args("/home/a b/clawg")), "\"/home/a b/clawg\" hook session-start");
        assert_eq!(legacy_command(&args("/x/$HOME`/clawg")), "\"/x/\\$HOME\\`/clawg\" hook session-start");
        for word in ["/opt/clawg/clawg", "/home/a b/clawg", "/x/$HOME`/clawg"] {
            assert_eq!(split_command(&legacy_command(&args(word)))[0], word, "a quoted word reads back as itself");
        }
    }
}
