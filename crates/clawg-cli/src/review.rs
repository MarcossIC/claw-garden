//! `clawg review`: the Cursor CLI reviews a change blind to this profile's
//! memory, and the run is recorded as a session of its own.
//!
//! The CLI runs with its home in `<data>/review/cursor`, whose `.cursor` this
//! module writes on every run: an `mcp.json` with no server, a
//! `cli-config.json` that lets it read and run only the commands it is given,
//! and a `hooks.json` with none, so the user's own Cursor setup neither runs
//! nor changes. The prompt goes in
//! on stdin, and the CLI's `stream-json` lines come back on stdout: the
//! first names the session, which is registered before any tool is called,
//! and the last carries the report and what it spent.
//!
//! Everything that decides is a pure function over text and paths; [`run`]
//! is the only part that reads, writes or starts anything.

mod fallback;
mod picker;
pub mod prefs;
mod terminal;

use std::ffi::OsString;
use std::io::{BufRead, BufReader, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use clawg_core::memory::save::MAX_CONTENT_BYTES;
use clawg_core::metrics::sessions::Usage;
use clawg_core::paths::Profile;
use clawg_core::preferences::{self, Lang};
use serde_json::{json, Value};

use crate::cli::{ReviewOpts, SetReviewModel};
use crate::client::{DaemonClient, EndedRun, ProcessSpawner, SaveArgs, SaveOutcome, SessionEvent};
use crate::error::CliError;

/// The agent id a review is recorded as, unless told another.
pub const DEFAULT_AGENT: &str = "cursor-review";

/// The commands a reviewer may run unless told others: enough to read the
/// change and its history.
pub const DEFAULT_ALLOW: [&str; 3] = ["git diff", "git log", "git show"];

/// The client a review's session is recorded under.
const CLIENT: &str = "cursor";

/// Exit code for a review that cannot start: no message to give it.
const EXIT_USAGE: u8 = 2;

/// Exit code for a review that ran and failed.
const EXIT_FAILURE: u8 = 1;

/// The text of `instructions` without the frontmatter at its top, then a
/// blank line and `message`.
pub fn prompt(instructions: &str, message: &str) -> String {
    format!("{}\n\n{}", without_frontmatter(instructions).trim(), message.trim())
}

/// `text` from after a `---` block that opens its first line, or all of it.
fn without_frontmatter(text: &str) -> &str {
    let text = text.trim_start_matches('\u{feff}');
    let mut lines = text.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        return text;
    }
    let mut taken = text.split_inclusive('\n').next().map_or(0, str::len);
    for line in lines {
        taken += line.len();
        if line.trim_end() == "---" {
            return &text[taken..];
        }
    }
    text
}

/// What a report says of the change: its last line that is not blank, when
/// it is `CLEAN`, `WARNINGS` or `BLOCKED` in any case and with or without
/// backticks or asterisks around it; `none` otherwise.
pub fn verdict(report: &str) -> &'static str {
    let last = report.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or_default();
    match last.trim_matches(|c| c == '`' || c == '*').trim().to_ascii_uppercase().as_str() {
        "CLEAN" => "clean",
        "WARNINGS" => "warnings",
        "BLOCKED" => "blocked",
        _ => "none",
    }
}

/// The last line of a run: the report, whether the CLI says it failed, and
/// what it spent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    pub report: String,
    pub is_error: bool,
    pub usage: Usage,
}

/// One line of the CLI's `stream-json`, as far as a review reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// The run started, under this session.
    Init { session_id: String },
    /// The run ended.
    Result(Outcome),
    /// Anything else: a tool call, a message, a line that is not JSON.
    Other,
}

/// Reads one line of `stream-json`. A count the CLI leaves out reads as zero.
pub fn read_line(line: &str) -> Line {
    let Ok(event) = serde_json::from_str::<Value>(line) else { return Line::Other };
    match (event["type"].as_str(), event["subtype"].as_str()) {
        (Some("system"), Some("init")) => match event["session_id"].as_str() {
            Some(session_id) => Line::Init { session_id: session_id.to_string() },
            None => Line::Other,
        },
        (Some("result"), _) => {
            let usage = &event["usage"];
            let count = |key: &str| usage[key].as_u64().unwrap_or(0);
            Line::Result(Outcome {
                report: event["result"].as_str().unwrap_or_default().to_string(),
                is_error: event["is_error"].as_bool().unwrap_or(false),
                usage: Usage {
                    input: count("inputTokens"),
                    output: count("outputTokens"),
                    cache_read: count("cacheReadTokens"),
                    cache_write: count("cacheWriteTokens"),
                    reasoning: count("reasoningTokens"),
                },
            })
        }
        _ => Line::Other,
    }
}

/// The reviewer's `.cursor/mcp.json`: no server. The review is blind to the
/// memory, which holds the reasoning of the sessions that wrote the change.
pub fn mcp_file() -> String {
    pretty(&json!({ "mcpServers": {} }))
}

/// What the reviewer may never do, whatever it is allowed: write a file,
/// with its tools or through `--output`, which `git diff`, `git log` and
/// `git show` take to truncate and write the file it names.
pub const DENY: [&str; 2] = ["Write(**)", "Shell(* --output*)"];

/// The reviewer's `.cursor/cli-config.json`: the commands it was allowed,
/// no MCP tool (a server the reviewed repository registers is refused), and
/// [`DENY`].
pub fn config_file(allow: &[String]) -> String {
    let allowed: Vec<String> = allow.iter().map(|command| format!("Shell({})", command.trim())).collect();
    pretty(&json!({ "version": 1, "permissions": { "allow": allowed, "deny": DENY } }))
}

/// What the CLI's environment changes: the review's folder as its home, and
/// as the place of PowerShell's module cache, which the shell it runs
/// commands in would otherwise write under the reviewed folder, since that
/// shell does not get `LOCALAPPDATA`.
pub fn cursor_env(review_home: &Path) -> [(&'static str, PathBuf); 3] {
    [
        ("USERPROFILE", review_home.to_path_buf()),
        ("HOME", review_home.to_path_buf()),
        ("PSModuleAnalysisCachePath", review_home.join("powershell").join("ModuleAnalysisCache")),
    ]
}

/// The reviewer's `.cursor/hooks.json`: none, so no hook of clawg or of the
/// user runs in a review.
pub fn hooks_file() -> String {
    pretty(&json!({ "version": 1, "hooks": {} }))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("a JSON value serializes") + "\n"
}

/// The CLI's arguments for a run in `workspace`: print mode with every line
/// as JSON, the folder trusted and its MCP server started without asking.
/// Never `--force`: what the permissions do not allow is refused.
pub fn cursor_args(workspace: &Path, model: &str, resume: Option<&str>) -> Vec<OsString> {
    let mut args: Vec<OsString> =
        ["-p", "--trust", "--approve-mcps", "--output-format", "stream-json", "--workspace"].map(OsString::from).to_vec();
    args.push(workspace.as_os_str().to_owned());
    args.extend(["--model".into(), model.into()]);
    if let Some(resume) = resume {
        args.extend(["--resume".into(), resume.into()]);
    }
    args
}

/// Where the CLI is when `--cursor` does not say: where its installer puts
/// it on Windows, `agent` on the `PATH` elsewhere. `None` when it is not
/// there.
pub fn find_cursor(
    windows: bool,
    local_app_data: Option<&Path>,
    path: Option<&std::ffi::OsStr>,
    is_file: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if windows {
        return local_app_data.map(|dir| dir.join("cursor-agent").join("agent.cmd")).filter(|cli| is_file(cli));
    }
    std::env::split_paths(path?).map(|dir| dir.join("agent")).find(|cli| is_file(cli))
}

/// The sentence for a CLI that is not where it was looked for.
pub fn missing_cursor(lang: Lang) -> String {
    match lang {
        Lang::En => "the Cursor CLI was not found where its installer puts it; install it, or name it with --cursor".into(),
        Lang::Es => "no se encontró el CLI de Cursor donde lo deja su instalador; instalalo, o indicalo con --cursor".into(),
    }
}

/// The line after a report: what to quote of the session for the next round.
pub fn summary_line(
    lang: Lang,
    session_id: &str,
    model: &str,
    verdict: &str,
    seconds: u64,
    usage: &Usage,
    saved: Option<i64>,
) -> String {
    let verdict = verdict.to_ascii_uppercase();
    match lang {
        Lang::En => {
            let memory = saved.map_or_else(|| "memory not saved".to_string(), |id| format!("memory #{id}"));
            format!(
                "clawg review: session {session_id} · model {model} · verdict {verdict} · {seconds} s · tokens {} in, {} out, {} cache read · {memory} · next round: --resume {session_id}",
                usage.input, usage.output, usage.cache_read
            )
        }
        Lang::Es => {
            let memory = saved.map_or_else(|| "memoria sin guardar".to_string(), |id| format!("memoria #{id}"));
            format!(
                "clawg review: sesión {session_id} · modelo {model} · veredicto {verdict} · {seconds} s · tokens {} de entrada, {} de salida, {} de caché · {memory} · próxima ronda: --resume {session_id}",
                usage.input, usage.output, usage.cache_read
            )
        }
    }
}

/// The importance of a saved report: below the default, so an unverified
/// finding never outranks what a session confirmed.
const REPORT_IMPORTANCE: f64 = 3.0;

/// What a review that ran gives the memory it leaves.
#[derive(Debug, Clone, Copy)]
pub struct Reviewed<'a> {
    pub session_id: &'a str,
    pub model: &'a str,
    pub verdict: &'a str,
    /// What the review was asked to look at.
    pub message: &'a str,
    pub report: &'a str,
}

/// The memory a review leaves in its project: a first line that names it
/// as unverified findings, the warning that each is a suspicion, what was
/// reviewed and the report, cut to fit a save. A finding stays a suspicion
/// until whoever launched the review checks it, and some turn out false, so
/// the memory never reads as a confirmed bug.
pub fn report_memory(lang: Lang, reviewed: &Reviewed<'_>) -> String {
    let (message, report) = (reviewed.message.trim(), reviewed.report.trim());
    let room = MAX_CONTENT_BYTES - compose(lang, reviewed, "", "").len();
    if message.len() + report.len() <= room {
        return compose(lang, reviewed, message, report);
    }
    // The findings are what the memory is for: what was reviewed keeps at
    // most a quarter of the room, unless the report leaves it more.
    let message = fit(message, room.saturating_sub(report.len()).max(room / 4), message_cut_note(lang));
    let report = fit(report, room - message.len(), cut_note(lang));
    compose(lang, reviewed, &message, &report)
}

/// `text`, or as much of it as fits in `room` bytes with `note` after it,
/// cut at a character's edge.
fn fit(text: &str, room: usize, note: &str) -> String {
    if text.len() <= room {
        return text.to_string();
    }
    let mut end = room.saturating_sub(note.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{note}", &text[..end])
}

/// The text of [`report_memory`] around `message` and `report`.
fn compose(lang: Lang, reviewed: &Reviewed<'_>, message: &str, report: &str) -> String {
    let Reviewed { session_id, model, .. } = *reviewed;
    let verdict = reviewed.verdict.to_ascii_uppercase();
    match lang {
        Lang::En => format!(
            "Unverified findings of a clawg review: verdict {verdict}, model {model}, session {session_id}\n\n\
             A reviewer that did not read the memory reported them. Each finding is a suspicion until it is checked \
             against the code; whoever launched the review decides which to fix.\n\n\
             What was reviewed:\n{message}\n\nReport:\n{report}"
        ),
        Lang::Es => format!(
            "Hallazgos sin verificar de una revisión de clawg review: veredicto {verdict}, modelo {model}, sesión {session_id}\n\n\
             Los reportó un revisor que no leyó la memoria. Cada hallazgo es una sospecha hasta comprobarlo contra el \
             código; quien lanzó la revisión decide cuáles arreglar.\n\n\
             Qué se revisó:\n{message}\n\nInforme:\n{report}"
        ),
    }
}

/// What ends a report cut to fit a save.
fn cut_note(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "\n\n[the report was cut to fit a memory]",
        Lang::Es => "\n\n[el informe se cortó para entrar en una memoria]",
    }
}

/// What ends a message cut to fit a save.
fn message_cut_note(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "\n\n[what was reviewed was cut to fit a memory]",
        Lang::Es => "\n\n[lo que se revisó se cortó para entrar en una memoria]",
    }
}

/// What a run of the CLI gave: the session it named, its last line, its
/// exit status, what it wrote on stderr and how long it took.
struct Ran {
    session_id: Option<String>,
    outcome: Option<Outcome>,
    succeeded: bool,
    stderr: String,
    seconds: u64,
}

impl Ran {
    /// Whether the run failed because Cursor's usage limit was reached,
    /// as its report or its stderr says.
    fn failed_at_limit(&self) -> bool {
        let outcome = self.outcome.as_ref();
        let is_completed =
            self.succeeded && outcome.is_some_and(|o| !o.is_error);
        // Only a report the CLI marks as an error can be its own words: a
        // finished review may quote the phrase.
        let report = outcome
            .filter(|o| o.is_error)
            .map(|o| o.report.as_str())
            .unwrap_or_default();
        let says_limit = [report, self.stderr.as_str()]
            .into_iter()
            .any(fallback::is_usage_limit);
        !is_completed && says_limit
    }
}

/// How a review's session closes when its run ended well.
const STATUS_COMPLETED: &str = "completed";

/// How a review's session closes when its run failed.
const STATUS_ERROR: &str = "error";

/// What every run of the CLI in one review shares.
struct Launch<'a> {
    cursor: &'a Path,
    workspace: &'a Path,
    review_home: &'a Path,
    prompt: String,
    client: &'a DaemonClient,
    agent: &'a str,
    project: Option<&'a str>,
}

/// Runs the CLI once with `model`, resuming `resume` when given.
async fn run_cursor(
    launch: &Launch<'_>,
    model: &str,
    resume: Option<&str>,
) -> Result<Ran, CliError> {
    let started = std::time::Instant::now();
    let mut command = Command::new(launch.cursor);
    command
        .args(cursor_args(launch.workspace, model, resume))
        .envs(cursor_env(launch.review_home))
        .current_dir(launch.workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let source = if resume.is_some() { "resume" } else { "startup" };
    let prompt = launch.prompt.clone();
    let (client, agent) = (launch.client, launch.agent);
    let mut ran =
        drive(command, prompt, client, agent, launch.project, source).await?;
    ran.seconds = started.elapsed().as_secs();
    Ok(ran)
}

/// Closes a session in the daemon as `status`. A failure is only logged:
/// the review still ends as it ran.
async fn end_session(
    client: &DaemonClient,
    session_id: &str,
    status: &str,
    ended: &EndedRun<'_>,
) {
    if let Err(e) = client.end_session_with(session_id, status, ended).await
    {
        log::warn!(
            "the review's session could not be closed in the daemon: {e}"
        );
    }
}

/// Closes the session of a run that reached its usage limit, if it
/// started one, as `error` with its model and what it spent.
async fn end_spent(client: &DaemonClient, ran: &Ran, model: &str) {
    let Some(session_id) = ran.session_id.as_deref() else { return };
    let outcome = ran.outcome.clone().unwrap_or_default();
    let said = verdict(&outcome.report);
    let ended = EndedRun { usage: outcome.usage, model, verdict: said };
    end_session(client, session_id, STATUS_ERROR, &ended).await;
}

/// Runs a review: the message from stdin, the CLI in this folder, the
/// session recorded in the profile's daemon, started if it is not running.
/// A run at Cursor's usage limit runs once more with the other group's
/// model, as a new session.
pub async fn run(opts: ReviewOpts, profile: Profile, base_dir: &Path) -> Result<ExitCode, CliError> {
    let lang = preferences::language_in(base_dir).unwrap_or(Lang::En);
    let stdin = std::io::stdin();
    let mut message = String::new();
    if !stdin.is_terminal() {
        stdin.lock().read_to_string(&mut message)?;
    }
    if message.trim().is_empty() {
        eprintln!(
            "clawg: {}",
            match lang {
                Lang::En => "review takes its message on stdin: what to review and what already ran",
                Lang::Es => "review toma su mensaje por stdin: qué revisar y lo que ya se corrió",
            }
        );
        return Ok(ExitCode::from(EXIT_USAGE));
    }
    // A choice that cannot be read stops the review: going on with the
    // default would run a model nobody chose, without a word.
    let chosen = prefs::load(base_dir).map_err(|e| CliError::Failed(e.to_string()))?;
    let instructions = std::fs::read_to_string(&opts.instructions)?;
    let cursor = cursor_cli(opts.cursor.as_deref()).ok_or_else(|| CliError::Failed(missing_cursor(lang)))?;
    let workspace = std::env::current_dir()?;

    let spawner = ProcessSpawner { base_dir: base_dir.to_path_buf() };
    let client = crate::client::ensure_running(profile, true, &spawner).await?;
    let project = crate::hook::project_of(&client, &workspace).await;
    let chosen_model =
        prefs::resolve(opts.model.as_deref(), &chosen, project.as_deref());

    let review_home = base_dir.join("review").join("cursor");
    let dot_cursor = review_home.join(".cursor");
    clawg_core::private_dir::ensure_private_dir(&review_home)?;
    clawg_core::private_dir::ensure_private_dir(&dot_cursor)?;
    std::fs::write(dot_cursor.join("mcp.json"), mcp_file())?;
    std::fs::write(dot_cursor.join("cli-config.json"), config_file(&opts.allow))?;
    std::fs::write(dot_cursor.join("hooks.json"), hooks_file())?;

    let launch = Launch {
        cursor: &cursor,
        workspace: &workspace,
        review_home: &review_home,
        prompt: prompt(&instructions, &message),
        client: &client,
        agent: &opts.agent,
        project: project.as_deref(),
    };
    let resume = opts.resume.as_deref();
    let first = run_cursor(&launch, &chosen_model, resume).await?;
    let (ran, model) = if first.failed_at_limit() {
        end_spent(&client, &first, &chosen_model).await;
        let other = fallback::fallback(&chosen_model);
        let line = fallback::falling_back(lang, &chosen_model, other);
        eprintln!("clawg: {line}");
        // The other model starts a session of its own: the one it would
        // resume is the spent model's.
        (run_cursor(&launch, other, None).await?, other.to_string())
    } else {
        (first, chosen_model)
    };
    let seconds = ran.seconds;

    let Some(session_id) = ran.session_id else {
        eprint!("{}", ran.stderr);
        eprintln!(
            "clawg: {}",
            match lang {
                Lang::En => "the Cursor CLI ended before starting a session; nothing was recorded",
                Lang::Es => "el CLI de Cursor terminó antes de empezar una sesión; no se registró nada",
            }
        );
        return Ok(ExitCode::from(EXIT_FAILURE));
    };
    let outcome = ran.outcome.unwrap_or_else(|| Outcome { is_error: true, ..Outcome::default() });
    let completed = ran.succeeded && !outcome.is_error;
    let said = verdict(&outcome.report);
    // Saved before the session closes, so the daemon ties the memory to it.
    let saved = if completed && !outcome.report.trim().is_empty() {
        let reviewed = Reviewed { session_id: &session_id, model: &model, verdict: said, message: &message, report: &outcome.report };
        save_report(&client, &opts.agent, project.as_deref(), lang, &reviewed).await
    } else {
        None
    };
    let ended = EndedRun { usage: outcome.usage, model: &model, verdict: said };
    let status = if completed { STATUS_COMPLETED } else { STATUS_ERROR };
    end_session(&client, &session_id, status, &ended).await;
    println!("{}", outcome.report.trim_end());
    println!();
    println!("{}", summary_line(lang, &session_id, &model, said, seconds, &outcome.usage, saved));
    if !completed {
        eprint!("{}", ran.stderr);
        return Ok(ExitCode::from(EXIT_FAILURE));
    }
    Ok(ExitCode::SUCCESS)
}

/// Saves the review's report in `project` as `agent`, and gives the id of
/// its first piece. A review without a project saves nothing: a memory of no
/// project would reach every project. A failure is said on stderr, and the
/// review still ends as it ran.
async fn save_report(
    client: &DaemonClient,
    agent: &str,
    project: Option<&str>,
    lang: Lang,
    reviewed: &Reviewed<'_>,
) -> Option<i64> {
    let why = match project {
        None => match lang {
            Lang::En => "the daemon gave this folder no project".to_string(),
            Lang::Es => "el daemon no le dio un proyecto a esta carpeta".to_string(),
        },
        Some(project) => {
            let args = SaveArgs {
                content: report_memory(lang, reviewed),
                agent_id: agent.to_string(),
                project_id: Some(project.to_string()),
                memory_type: Some("semantic_fact".into()),
                importance: Some(REPORT_IMPORTANCE),
                derived_from: Vec::new(),
                topic_key: None,
                user_stated: false,
            };
            match client.save(args).await {
                Ok(SaveOutcome::Saved { memories, .. } | SaveOutcome::Queued { memories, .. }) if !memories.is_empty() => {
                    return memories.first().map(|m| m.id);
                }
                Ok(SaveOutcome::Queued { reason, operation_id, .. }) => {
                    let reason = reason.unwrap_or_default();
                    let operation = operation_id.unwrap_or_default();
                    match lang {
                        Lang::En => format!("the daemon queued it ({reason}, operation {operation})"),
                        Lang::Es => format!("el daemon lo dejó en cola ({reason}, operación {operation})"),
                    }
                }
                Ok(SaveOutcome::Saved { .. }) => match lang {
                    Lang::En => "the daemon stored nothing".to_string(),
                    Lang::Es => "el daemon no guardó nada".to_string(),
                },
                Err(e) => e.to_string(),
            }
        }
    };
    eprintln!(
        "clawg: {}: {why}",
        match lang {
            Lang::En => "the report was not saved",
            Lang::Es => "el informe no se guardó",
        }
    );
    None
}

/// The Cursor CLI: `explicit`, or where its installer puts it.
fn cursor_cli(explicit: Option<&Path>) -> Option<PathBuf> {
    match explicit {
        Some(cursor) => Some(cursor.to_path_buf()),
        None => find_cursor(
            cfg!(windows),
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from).as_deref(),
            std::env::var_os("PATH").as_deref(),
            Path::is_file,
        ),
    }
}

/// The models `cursor --list-models` prints, or why there are none.
fn list_models(cursor: Option<&Path>, lang: Lang) -> Result<Vec<prefs::ListedModel>, String> {
    let cursor = cursor.ok_or_else(|| missing_cursor(lang))?;
    let out = Command::new(cursor)
        .arg("--list-models")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{}: {e}", cursor.display()))?;
    let list = prefs::parse_model_list(&String::from_utf8_lossy(&out.stdout));
    if !out.status.success() || list.is_empty() {
        let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if said.is_empty() { format!("{} --list-models: {}", cursor.display(), out.status) } else { said });
    }
    Ok(list)
}

/// How a model is asked for when none was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    /// With the picker, which reads keys and draws on the terminal.
    Keys,
    /// By its number or its id, read as a line: what is shown goes somewhere
    /// the picker cannot draw on.
    Typed,
    /// Not at all: nobody is there to answer.
    Nobody,
}

fn how_to_ask(stdin_is_terminal: bool, stdout_is_terminal: bool) -> Ask {
    match (stdin_is_terminal, stdout_is_terminal) {
        (false, _) => Ask::Nobody,
        (true, true) => Ask::Keys,
        (true, false) => Ask::Typed,
    }
}

/// The picker over this process's terminal; `None` when the terminal cannot
/// be read key by key. The terminal is as it was when this returns.
fn pick_with_keys(list: &[prefs::ListedModel], in_use: &str, lang: Lang) -> Option<std::io::Result<picker::Outcome>> {
    let mut terminal = terminal::RawTerminal::enter()?;
    Some(picker::run(&mut picker::Picker::new(list, in_use), lang, &mut terminal))
}

/// What a finished picker leaves: the model to keep, or what to say of a
/// choice that was not made.
fn picked(outcome: picker::Outcome, lang: Lang) -> Result<String, String> {
    match outcome {
        picker::Outcome::Chosen(model) => Ok(model),
        picker::Outcome::Open | picker::Outcome::Cancelled => Err(prefs::says(lang, &prefs::Said::NotChosen)),
    }
}

/// Ends a choice and returns what to say of it. A model is kept in
/// `review.json`, for `project` or for the profile; a choice that was not
/// made is no failure, and leaves the file as it is.
fn conclude(choice: Result<String, String>, base_dir: &Path, lang: Lang, project: Option<&str>) -> Result<String, CliError> {
    let model = match choice {
        Ok(model) => model,
        Err(not_chosen) => return Ok(not_chosen),
    };
    // Read again: the list or a person at the terminal may have taken a
    // while, and another choice saved meanwhile is kept.
    let mut chosen = prefs::load(base_dir).map_err(|e| CliError::Failed(prefs::says(lang, &prefs::Said::Unchanged { why: &e.to_string() })))?;
    match project {
        Some(project) => {
            chosen.projects.insert(project.to_string(), model.clone());
        }
        None => chosen.model = Some(model.clone()),
    }
    prefs::save(base_dir, &chosen).map_err(|e| CliError::Failed(e.to_string()))?;
    Ok(prefs::says(lang, &prefs::Said::Set { model: &model, project: project.is_some() }))
}

/// The project id the daemon gives this folder, starting the daemon if it is
/// not running.
async fn folder_project(profile: Profile, base_dir: &Path) -> Result<Option<String>, CliError> {
    let spawner = ProcessSpawner { base_dir: base_dir.to_path_buf() };
    let client = crate::client::ensure_running(profile, true, &spawner).await?;
    Ok(crate::hook::project_of(&client, &std::env::current_dir()?).await)
}

/// `clawg preferences set review-model`: the model given, or one chosen
/// from the Cursor CLI's list, kept for the profile or this folder's project.
pub async fn set_model(opts: SetReviewModel, profile: Profile, base_dir: &Path) -> Result<ExitCode, CliError> {
    let lang = preferences::language_in(base_dir).unwrap_or(Lang::En);
    let say = |said: prefs::Said<'_>| prefs::says(lang, &said);
    let chosen = prefs::load(base_dir).map_err(|e| CliError::Failed(prefs::says(lang, &prefs::Said::Unchanged { why: &e.to_string() })))?;
    let project = match opts.project {
        true => match folder_project(profile, base_dir).await? {
            Some(project) => Some(project),
            None => return Err(CliError::Failed(say(prefs::Said::NoProject))),
        },
        false => None,
    };
    let listed = list_models(cursor_cli(opts.cursor.as_deref()).as_deref(), lang);
    let choice = match &opts.model {
        Some(raw) => {
            let model = prefs::model_id(raw).ok_or_else(|| CliError::Failed(say(prefs::Said::NotAModel { raw })))?;
            match &listed {
                Ok(list) if !list.iter().any(|m| m.id == model) => {
                    return Err(CliError::Failed(say(prefs::Said::NotInList { model: &model })));
                }
                Ok(_) => {}
                Err(why) => eprintln!("clawg: {}", say(prefs::Said::ListUnread { why })),
            }
            Ok(model)
        }
        None => {
            let Ok(list) = &listed else {
                if let Err(why) = &listed {
                    eprintln!("clawg: {}", say(prefs::Said::ListUnread { why }));
                }
                eprintln!("clawg: {}", say(prefs::Said::NeedsModel));
                return Ok(ExitCode::from(EXIT_USAGE));
            };
            let in_use = prefs::resolve(None, &chosen, project.as_deref());
            let stdin = std::io::stdin();
            let ask = how_to_ask(stdin.is_terminal(), std::io::stdout().is_terminal());
            let with_keys = match ask {
                Ask::Keys => pick_with_keys(list, &in_use, lang),
                Ask::Typed | Ask::Nobody => None,
            };
            match with_keys {
                Some(outcome) => picked(outcome?, lang),
                // No picker: the whole list, and its number or id typed.
                None => {
                    println!("{}", say(prefs::Said::ListHeader));
                    println!("{}", prefs::numbered(list, &in_use));
                    if ask == Ask::Nobody {
                        eprintln!("clawg: {}", say(prefs::Said::NeedsModel));
                        return Ok(ExitCode::from(EXIT_USAGE));
                    }
                    print!("{}", say(prefs::Said::Prompt));
                    std::io::stdout().flush()?;
                    let mut answer = String::new();
                    stdin.lock().read_line(&mut answer)?;
                    let answer = answer.trim();
                    Ok(prefs::choose(answer, list).ok_or_else(|| CliError::Failed(say(prefs::Said::NotInList { model: answer })))?)
                }
            }
        }
    };
    println!("{}", conclude(choice, base_dir, lang, project.as_deref())?);
    Ok(ExitCode::SUCCESS)
}

/// `clawg preferences unset review-model`: the profile's choice, or this
/// folder's project's, taken away.
pub async fn unset_model(project: bool, profile: Profile, base_dir: &Path) -> Result<ExitCode, CliError> {
    let lang = preferences::language_in(base_dir).unwrap_or(Lang::En);
    let mut chosen = prefs::load(base_dir).map_err(|e| CliError::Failed(prefs::says(lang, &prefs::Said::Unchanged { why: &e.to_string() })))?;
    if project {
        let Some(project) = folder_project(profile, base_dir).await? else {
            return Err(CliError::Failed(prefs::says(lang, &prefs::Said::NoProject)));
        };
        chosen.projects.remove(&project);
    } else {
        chosen.model = None;
    }
    prefs::save(base_dir, &chosen).map_err(|e| CliError::Failed(e.to_string()))?;
    println!("{}", prefs::says(lang, &prefs::Said::Unset { project }));
    Ok(ExitCode::SUCCESS)
}

/// Starts `command`, gives it `prompt` on stdin and reads its lines,
/// registering the session the first one names before any other is read.
async fn drive(
    mut command: Command,
    prompt: String,
    client: &DaemonClient,
    agent: &str,
    project: Option<&str>,
    source: &str,
) -> Result<Ran, CliError> {
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut stderr = child.stderr.take().expect("stderr is piped");
    // A CLI that ends without reading closes the pipe: what it says then is
    // in its exit status and its stderr, not in this write.
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(prompt.as_bytes());
    });
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let (lines, mut read) = tokio::sync::mpsc::unbounded_channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if lines.send(read_line(&line)).is_err() {
                break;
            }
        }
    });

    let (mut session_id, mut outcome) = (None, None);
    while let Some(line) = read.recv().await {
        match line {
            Line::Init { session_id: id } if session_id.is_none() => {
                let event = SessionEvent { event: "start", source: Some(source), client: CLIENT };
                if let Err(e) = client.register_session(agent, project, &id, event).await {
                    log::warn!("the review's session could not be registered in the daemon: {e}");
                }
                session_id = Some(id);
            }
            Line::Result(result) => outcome = Some(result),
            Line::Init { .. } | Line::Other => {}
        }
    }
    let status = tokio::task::spawn_blocking(move || child.wait()).await.map_err(std::io::Error::other)??;
    let _ = writer.join();
    let _ = reader.join();
    let stderr = errors.join().unwrap_or_default();
    let succeeded = status.success();
    Ok(Ran { session_id, outcome, succeeded, stderr, seconds: 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picker_needs_both_ends_on_a_terminal() {
        assert_eq!(how_to_ask(true, true), Ask::Keys);
        assert_eq!(how_to_ask(true, false), Ask::Typed, "a person answers, but the screen is not theirs to draw on");
        assert_eq!(how_to_ask(false, true), Ask::Nobody);
        assert_eq!(how_to_ask(false, false), Ask::Nobody);
    }

    #[test]
    fn a_cancelled_choice_says_nothing_changed() {
        assert_eq!(picked(picker::Outcome::Chosen("gpt-5.6-sol-high".into()), Lang::Es), Ok("gpt-5.6-sol-high".to_string()));
        let es = picked(picker::Outcome::Cancelled, Lang::Es).unwrap_err();
        assert!(es.contains("no se cambió nada"), "{es}");
        let en = picked(picker::Outcome::Cancelled, Lang::En).unwrap_err();
        assert!(en.contains("nothing was changed"), "{en}");
        assert_eq!(picked(picker::Outcome::Open, Lang::En), Err(en.clone()), "a picker that ended without a choice chose none");

        // It is no failure, and `review.json` is left as it was: absent, or
        // byte for byte what it held.
        let dir = tempfile::tempdir().unwrap();
        let cancelled = || picked(picker::Outcome::Cancelled, Lang::En);
        assert_eq!(conclude(cancelled(), dir.path(), Lang::En, None).unwrap(), en);
        assert!(!prefs::file_in(dir.path()).exists(), "nothing was written");
        let hand_written = "{\"version\":1,\n \"model\":\"gemini-3.8-flash-low\"}";
        std::fs::write(prefs::file_in(dir.path()), hand_written).unwrap();
        assert_eq!(conclude(cancelled(), dir.path(), Lang::En, Some("repo-7142")).unwrap(), en);
        assert_eq!(std::fs::read_to_string(prefs::file_in(dir.path())).unwrap(), hand_written);
    }

    #[test]
    fn a_chosen_model_is_kept_for_the_profile_or_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let said = conclude(Ok("gpt-5.6-sol-high".into()), dir.path(), Lang::En, None).unwrap();
        assert!(said.starts_with("Review model: gpt-5.6-sol-high."), "{said}");
        let said = conclude(Ok("gemini-3.8-flash-low".into()), dir.path(), Lang::Es, Some("repo-7142")).unwrap();
        assert!(said.contains("proyecto de esta carpeta: gemini-3.8-flash-low"), "{said}");
        let kept = prefs::load(dir.path()).unwrap();
        assert_eq!(kept.model.as_deref(), Some("gpt-5.6-sol-high"), "the project's choice leaves the profile's");
        assert_eq!(kept.projects.get("repo-7142").map(String::as_str), Some("gemini-3.8-flash-low"));

        std::fs::write(prefs::file_in(dir.path()), "{ broken").unwrap();
        let refused = conclude(Ok("auto".into()), dir.path(), Lang::En, None).unwrap_err();
        assert!(refused.to_string().ends_with("nothing was changed"), "{refused}");
        assert_eq!(std::fs::read_to_string(prefs::file_in(dir.path())).unwrap(), "{ broken");
    }

    fn reviewed<'a>(message: &'a str, report: &'a str) -> Reviewed<'a> {
        Reviewed { session_id: "rev-1", model: "grok-4.7-high", verdict: "warnings", message, report }
    }

    #[test]
    fn the_saved_report_opens_with_what_it_is() {
        let text = report_memory(Lang::En, &reviewed("Range: a..b", "Findings: one.\nWARNINGS"));
        assert_eq!(
            text.lines().next(),
            Some("Unverified findings of a clawg review: verdict WARNINGS, model grok-4.7-high, session rev-1")
        );
    }

    #[test]
    fn the_saved_report_says_its_findings_are_unverified() {
        let text = report_memory(Lang::En, &reviewed("Range: a..b", "Findings: one.\nWARNINGS"));
        let (unverified, message, report) =
            (text.find("suspicion until it is checked against the code"), text.find("Range: a..b"), text.find("Findings: one.\nWARNINGS"));
        assert!(unverified.is_some() && message.is_some() && report.is_some(), "{text}");
        assert!(unverified < message && message < report, "the warning, what was reviewed, then the report: {text}");
    }

    #[test]
    fn the_saved_report_speaks_the_profiles_language() {
        let text = report_memory(Lang::Es, &reviewed("Rango: a..b", "Hallazgos: uno.\nWARNINGS"));
        assert_eq!(
            text.lines().next(),
            Some("Hallazgos sin verificar de una revisión de clawg review: veredicto WARNINGS, modelo grok-4.7-high, sesión rev-1")
        );
        assert!(text.contains("sospecha hasta comprobarlo contra el código"), "{text}");
    }

    #[test]
    fn a_long_report_is_cut_to_fit_a_save() {
        let report = "é".repeat(MAX_CONTENT_BYTES);
        for lang in [Lang::En, Lang::Es] {
            let text = report_memory(lang, &reviewed("Range: a..b", &report));
            assert!(text.len() <= MAX_CONTENT_BYTES, "{}", text.len());
            assert!(text.len() > MAX_CONTENT_BYTES - 200, "only what does not fit is cut: {}", text.len());
            assert!(text.ends_with(cut_note(lang)), "{lang:?}");
        }
        let short = report_memory(Lang::En, &reviewed("Range: a..b", "WARNINGS"));
        assert!(!short.contains(cut_note(Lang::En)), "{short}");
    }

    #[test]
    fn a_long_message_leaves_room_for_the_report() {
        let message = "é".repeat(MAX_CONTENT_BYTES);
        for (lang, warning) in [(Lang::En, "suspicion until it is checked"), (Lang::Es, "sospecha hasta comprobarlo")] {
            let text = report_memory(lang, &reviewed(&message, "Findings: one.\nWARNINGS"));
            assert!(text.len() <= MAX_CONTENT_BYTES, "{}", text.len());
            assert!(text.contains(warning), "{lang:?}");
            assert!(text.contains(message_cut_note(lang)), "{lang:?}");
            assert!(text.ends_with("Findings: one.\nWARNINGS"), "the whole report is kept: {lang:?}");

            let both = report_memory(lang, &reviewed(&message, &message));
            assert!(both.len() <= MAX_CONTENT_BYTES, "{}", both.len());
            let report_starts = both.find(message_cut_note(lang)).unwrap();
            assert!(both.len() - report_starts > MAX_CONTENT_BYTES / 2, "the report keeps most of the room: {lang:?}");
            assert!(both.ends_with(cut_note(lang)), "{lang:?}");
        }
    }

    #[test]
    fn the_summary_line_names_the_saved_memory() {
        let usage = Usage::default();
        let en = summary_line(Lang::En, "rev-1", "m", "clean", 3, &usage, Some(42));
        assert!(en.contains(" · memory #42 · next round: --resume rev-1"), "{en}");
        let en = summary_line(Lang::En, "rev-1", "m", "clean", 3, &usage, None);
        assert!(en.contains(" · memory not saved · next round: --resume rev-1"), "{en}");
        let es = summary_line(Lang::Es, "rev-1", "m", "clean", 3, &usage, Some(42));
        assert!(es.contains(" · memoria #42 · próxima ronda: --resume rev-1"), "{es}");
        let es = summary_line(Lang::Es, "rev-1", "m", "clean", 3, &usage, None);
        assert!(es.contains(" · memoria sin guardar · próxima ronda: --resume rev-1"), "{es}");
    }

    #[test]
    fn the_prompt_is_the_instructions_without_frontmatter_and_the_message() {
        let agent = "---\nname: change-reviewer\ntools: Read\n---\n\nYou review a change.\n";
        assert_eq!(prompt(agent, "Plan: p.md\nRange: a..b\n"), "You review a change.\n\nPlan: p.md\nRange: a..b");
        assert_eq!(prompt("No frontmatter here.", "go"), "No frontmatter here.\n\ngo");
        let windows = "---\r\nname: r\r\n---\r\nBody\r\n";
        assert_eq!(prompt(windows, "m"), "Body\n\nm");
        assert_eq!(prompt("---\nnever closed\n", "m"), "---\nnever closed\n\nm", "an unclosed block is text");
    }

    #[test]
    fn a_verdict_is_read_from_the_last_line() {
        assert_eq!(verdict("Findings…\n\nWARNINGS\n"), "warnings");
        assert_eq!(verdict("ok\nclean"), "clean");
        assert_eq!(verdict("x\n`BLOCKED`\n\n"), "blocked");
        assert_eq!(verdict("x\n**Blocked**"), "blocked");
    }

    #[test]
    fn a_report_without_a_verdict_line_reads_as_none() {
        assert_eq!(verdict("CLEAN\nbut then more text"), "none");
        assert_eq!(verdict(""), "none");
        assert_eq!(verdict("The verdict is CLEAN."), "none");
    }

    const INIT: &str = r#"{"type":"system","subtype":"init","apiKeySource":"login","cwd":"C:\\w","session_id":"86d7c6e0-622d-4737-a280-dc35daa236e1","model":"Gemini 3.8 Flash Low","permissionMode":"default"}"#;
    const RESULT: &str = r#"{"type":"result","subtype":"success","duration_ms":18692,"duration_api_ms":18692,"is_error":false,"result":"Report\nWARNINGS","session_id":"86d7c6e0-622d-4737-a280-dc35daa236e1","request_id":"r","usage":{"inputTokens":26476,"outputTokens":1064,"cacheReadTokens":29981,"cacheWriteTokens":0,"reasoningTokens":667}}"#;

    #[test]
    fn the_init_line_gives_the_session() {
        assert_eq!(read_line(INIT), Line::Init { session_id: "86d7c6e0-622d-4737-a280-dc35daa236e1".into() });
        assert_eq!(read_line(r#"{"type":"system","subtype":"init"}"#), Line::Other, "an init without a session");
    }

    #[test]
    fn the_result_line_gives_the_report_and_the_usage() {
        let usage = Usage { input: 26476, output: 1064, cache_read: 29981, cache_write: 0, reasoning: 667 };
        assert_eq!(read_line(RESULT), Line::Result(Outcome { report: "Report\nWARNINGS".into(), is_error: false, usage }));
        let failed = read_line(r#"{"type":"result","subtype":"error","is_error":true,"result":"boom"}"#);
        assert!(matches!(failed, Line::Result(Outcome { is_error: true, .. })), "{failed:?}");
    }

    #[test]
    fn a_missing_usage_reads_as_zero() {
        let Line::Result(bare) = read_line(r#"{"type":"result","is_error":false,"result":"r"}"#) else { panic!("a result") };
        assert_eq!(bare.usage, Usage::default());
        let Line::Result(part) = read_line(r#"{"type":"result","result":"r","usage":{"inputTokens":5}}"#) else { panic!("a result") };
        assert_eq!(part.usage, Usage { input: 5, ..Usage::default() });
    }

    #[test]
    fn other_lines_are_skipped() {
        for line in [
            "",
            "not json",
            r#"{"type":"user","message":{}}"#,
            r#"{"type":"tool_call","subtype":"started"}"#,
            r#"{"type":"assistant","message":{"role":"assistant"}}"#,
        ] {
            assert_eq!(read_line(line), Line::Other, "{line:?}");
        }
    }

    #[test]
    fn the_cursor_mcp_file_has_no_server() {
        let file: Value = serde_json::from_str(&mcp_file()).unwrap();
        assert_eq!(file, json!({ "mcpServers": {} }), "the reviewer reads no memory");
    }

    #[test]
    fn the_cursor_config_allows_no_memory_tool() {
        let file: Value = serde_json::from_str(&config_file(&["git diff".into(), " git log ".into()])).unwrap();
        assert_eq!(file["permissions"]["allow"], json!(["Shell(git diff)", "Shell(git log)"]));
        assert_eq!(file["permissions"]["deny"], json!(["Write(**)", "Shell(* --output*)"]));
    }

    #[test]
    fn the_cursor_runs_with_the_review_folder_as_its_home_and_powershell_cache() {
        let home = Path::new("/data/review/cursor");
        let env = cursor_env(home);
        let names: Vec<&str> = env.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, ["USERPROFILE", "HOME", "PSModuleAnalysisCachePath"]);
        assert!(env.iter().all(|(_, path)| path.starts_with(home)), "{env:?}");
    }

    #[test]
    fn the_cursor_hooks_file_has_no_hook() {
        let file: Value = serde_json::from_str(&hooks_file()).unwrap();
        assert_eq!(file, json!({ "version": 1, "hooks": {} }));
    }

    #[test]
    fn the_cursor_arguments_follow_the_options() {
        let workspace = Path::new("/work/repo");
        let words = |args: Vec<OsString>| args.into_iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let base = ["-p", "--trust", "--approve-mcps", "--output-format", "stream-json", "--workspace", "/work/repo"];
        assert_eq!(words(cursor_args(workspace, "gpt-5.3-codex", None)), [&base[..], &["--model", "gpt-5.3-codex"]].concat());
        let all = words(cursor_args(workspace, "gpt-5.3-codex", Some("a01efb1a")));
        assert_eq!(all, [&base[..], &["--model", "gpt-5.3-codex", "--resume", "a01efb1a"]].concat());
        assert!(!all.iter().any(|a| a == "--force" || a == "--yolo"));
    }

    #[test]
    fn the_cursor_cli_is_found_where_its_installer_puts_it() {
        let windows = Path::new("C:/Users/u/AppData/Local/cursor-agent/agent.cmd");
        let found = find_cursor(true, Some(Path::new("C:/Users/u/AppData/Local")), None, |p| p == windows);
        assert_eq!(found.as_deref(), Some(windows));
        let path = std::env::join_paths(["/usr/bin", "/home/u/.local/bin"]).unwrap();
        let unix = Path::new("/home/u/.local/bin/agent");
        assert_eq!(find_cursor(false, None, Some(&path), |p| p == unix).as_deref(), Some(unix));
    }

    #[test]
    fn a_missing_cursor_cli_names_the_option() {
        assert_eq!(find_cursor(true, Some(Path::new("C:/L")), None, |_| false), None);
        assert_eq!(find_cursor(true, None, None, |_| true), None);
        assert_eq!(find_cursor(false, None, None, |_| true), None);
        for lang in [Lang::En, Lang::Es] {
            assert!(missing_cursor(lang).contains("--cursor"), "{lang:?}");
        }
    }

}
