//! The `clawg mcp` stdio server.
//!
//! A bridge, not a memory system: every tool below turns its arguments into one
//! HTTP call against a running `clawg serve` and renders the answer as text.
//! It owns no database, no embedder and no workers, which is why two editors
//! can each run one against the same profile without corrupting anything.
//!
//! # How failures are reported
//!
//! Every failure comes back as `CallToolResult::error` with a sentence, and
//! never as `Err(ErrorData)`. The caller here is a language model: a protocol
//! error reaches it as an opaque fault it cannot act on, whereas "the embedder
//! is still loading, try again shortly" tells it exactly what to do next. The
//! `is_error` flag still marks the call as failed, so nothing is being hidden.
//!
//! # Why `*_impl` exists beside each tool
//!
//! rmcp resolves the calling client from a `RequestContext`, which no test can
//! construct (its `Peer` is crate-private). So each `#[tool]` method does
//! exactly two things — resolve the agent id from the request, then delegate —
//! and all the behaviour lives in an `*_impl` taking that id explicitly, where
//! a test can drive it against an in-process daemon.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use clawg_core::memory::dispute::Verdict;
use clawg_core::memory::sharing;
use clawg_core::memory::store_insert::MemoryType;
use clawg_core::memory::project_docs::corpus::{auto_indexable, has_project_marker};
use clawg_core::memory::identity::strip_verbatim;
use clawg_core::memory::registry::{Born, Resolution as ProjectResolution};
use clawg_core::memory::ProjectIdentity;
use clawg_core::paths::Profile;
use clawg_core::preferences::Lang;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, DiscoverResult, Implementation, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{tool, tool_handler, tool_router, RoleServer, ServerHandler};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::client::{
    ClientError, DaemonClient, ListArgs, RelatedMemory, SaveArgs, SaveOutcome, SearchArgs, SynthesisArgs,
};
use crate::mcp::protocol::{self, opening};
use crate::mcp::roots;
use crate::mcp::schema;
use crate::mcp::startup::{on_failure, ClientHandle, Next};
use crate::mcp::tools::{
    format_docs, format_language, format_recall, format_resolution, format_rows, format_save, format_search, format_sharing,
    format_answered, format_delete, format_escalated_pairs, format_open_pairs, format_refusal, format_restore, format_status, format_synthesis, format_update,
    indexes_docs, kind_refusal, no_folder, no_project_named, resolve_project, several_folders, topic_key_warning,
};

/// The daemon refused a root because its id already belongs to another one.
/// Agent id used when neither `--agent` nor the MCP client named one.
///
/// Not cosmetic: every agent reads and changes what it saves under it, but
/// the workspace, RECENT and the hook's reminder are per agent, so a client
/// that changes its reported name leaves those behind.
pub const FALLBACK_AGENT_ID: &str = "mcp";

/// Where the agent id of a call came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSource {
    /// `clawg mcp --agent`, set by the user in the host's MCP registration.
    Flag,
    /// The `clientInfo.name` the client declared.
    Client,
    /// Nothing named one.
    Fallback,
}

impl AgentSource {
    /// How `memory_status` explains the origin to the person reading it.
    pub fn describe(self, lang: Lang) -> &'static str {
        match (self, lang) {
            (Self::Flag, Lang::En) => "from --agent",
            (Self::Client, Lang::En) => "reported by the client; pin it with --agent",
            (Self::Fallback, Lang::En) => "the client did not identify itself; pin one with --agent",
            (Self::Flag, Lang::Es) => "de --agent",
            (Self::Client, Lang::Es) => "lo informa el cliente; fíjalo con --agent",
            (Self::Fallback, Lang::Es) => "el cliente no se identificó; fija uno con --agent",
        }
    }
}

/// The agent a call reads and writes as: the flag, then the client's name,
/// then [`FALLBACK_AGENT_ID`].
///
/// The client's name is kept exactly as sent. Rows already carry it verbatim,
/// so normalizing it here would hide them.
pub fn resolve_agent(flag: Option<&str>, client: Option<&str>) -> (String, AgentSource) {
    if let Some(flag) = flag {
        return (flag.to_string(), AgentSource::Flag);
    }
    match client.filter(|name| !name.trim().is_empty()) {
        Some(name) => (name.to_string(), AgentSource::Client),
        None => (FALLBACK_AGENT_ID.to_string(), AgentSource::Fallback),
    }
}

/// Puts `table`'s descriptions on the tools and arguments it names: the
/// description of each tool, and of each property of its input schema.
fn describe(router: &mut ToolRouter<ClawgMcp>, table: &[(&str, Option<&str>, &'static str)]) {
    for route in router.map.values_mut() {
        let tool = &mut route.attr;
        let mut schema = (*tool.input_schema).clone();
        for (_, argument, text) in table.iter().filter(|(name, _, _)| *name == tool.name) {
            match argument {
                None => tool.description = Some((*text).into()),
                Some(argument) => {
                    let property = schema.get_mut("properties").and_then(|p| p.get_mut(*argument)).and_then(|p| p.as_object_mut());
                    if let Some(property) = property {
                        property.insert("description".into(), (*text).into());
                    }
                }
            }
        }
        tool.input_schema = std::sync::Arc::new(schema);
    }
}

/// Every tool as the model reads it: its input schema without what the
/// generator adds and tells the model nothing ([`schema::strip_noise`]).
fn served_router() -> ToolRouter<ClawgMcp> {
    let mut router = ClawgMcp::tool_router();
    for route in router.map.values_mut() {
        let mut schema = (*route.attr.input_schema).clone();
        schema::strip_noise(&mut schema);
        route.attr.input_schema = std::sync::Arc::new(schema);
    }
    router
}

/// The client name a request reads and writes under: the one it declares,
/// else the last one a client declared to this bridge. Blank names count as
/// none.
///
/// The second step is for the 2026-07-28 lifecycle, where a client names
/// itself per request and only SHOULD: a stdio bridge serves one client, so a
/// request that leaves the name out still comes from the one that gave it,
/// and its memories must not drop out of sight under the fallback.
fn client_name<'a>(declared: Option<&'a str>, remembered: Option<&'a str>) -> Option<&'a str> {
    [declared, remembered].into_iter().flatten().find(|name| !name.trim().is_empty())
}

// ── Tool parameters ─────────────────────────────────────────────────────────

/// Lists the memory types in the schema of a `memory_type` argument. The
/// argument stays a free string: an unknown one then reaches the daemon and
/// comes back as its sentence, not as a protocol error the model cannot read.
fn memory_type_enum(schema: &mut schemars::Schema) {
    let values: Vec<serde_json::Value> = MemoryType::ALL.iter().map(|t| t.as_str().into()).collect();
    schema.insert("enum".into(), values.into());
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SaveMemoryArgs {
    /// The memory to store, written as a self-contained statement — it will be
    /// read back in a future session with none of this conversation around it.
    /// At most 64 KiB; split a longer text into several saves.
    pub content: String,
    /// What kind of memory this is, one of the listed values; any other is
    /// refused. Defaults to semantic_fact when omitted. An
    /// architectural_decision is a design choice and its reason; what was
    /// done, found or measured is a semantic_fact, even after a decision.
    #[serde(default)]
    #[schemars(transform = memory_type_enum)]
    pub memory_type: Option<String>,
    /// How much this matters, 0 to 10. Higher values survive longer and are
    /// retrieved sooner. Defaults to 5.
    #[serde(default)]
    pub importance: Option<f64>,
    /// Absolute path of a folder of the project this memory belongs to, such
    /// as one the client has open. Every save passes project_path, project or
    /// all_projects.
    #[serde(default)]
    pub project_path: Option<String>,
    /// The project this memory belongs to by its id or its name, as a search
    /// hit names it after project=, or for one with no folder here, such as an
    /// idea. A name no project has or resembles creates the project. Not with
    /// project_path.
    #[serde(default)]
    pub project: Option<String>,
    /// True only when the user said a name that resembles other projects is
    /// a project of its own: creates it apart. Only with project.
    #[serde(default)]
    pub new_project: Option<bool>,
    /// True for a memory that holds in every project, such as a preference
    /// the user has wherever they work: it is saved without a project, so
    /// every project reads it. Not with project or project_path.
    #[serde(default)]
    pub all_projects: Option<bool>,
    /// Only for a conclusion: the ids of the memories it generalizes, as
    /// `synthesize` lists them. Omit for an ordinary memory.
    #[serde(default)]
    pub derived_from: Option<Vec<i64>>,
    /// A stable name for what this memory is about, such as `storage/engine`:
    /// lowercase segments of a-z, 0-9, '.', '_' or '-' joined by '/', at most
    /// 80 characters. Saving again under the same key replaces the memory
    /// saved under it, which stays in the history. Omit for a new topic.
    #[serde(default)]
    pub topic_key: Option<String>,
    /// True only when the content is what the user said: their words or an
    /// explicit instruction. Omit it for what you inferred, found or
    /// concluded; never with derived_from.
    #[serde(default)]
    pub user_stated: Option<bool>,
}

impl SaveMemoryArgs {
    /// Whether the save says where it goes: a folder, a project or every one.
    fn names_its_project(&self) -> bool {
        self.project.as_deref().is_some_and(|p| !p.trim().is_empty())
            || self.project_path.as_deref().is_some_and(|p| !p.is_empty())
            || self.all_projects == Some(true)
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SearchMemoryArgs {
    /// What to look for, in natural language. Full sentences retrieve better
    /// than keywords.
    pub query: String,
    /// How many memories to return, 1 to 50. Defaults to 10.
    #[serde(default)]
    pub limit: Option<usize>,
    /// Absolute path of the project to search in. Defaults to the folders the
    /// client has open, or else the directory this bridge was started in;
    /// with several open it searches them all. The home directory is never
    /// one of them, and with none left it searches every project, with hits
    /// that do not name their project.
    #[serde(default)]
    pub project_path: Option<String>,
    /// The project by its id or its name, for one with no folder here or
    /// another than this directory's. Not with project_path.
    #[serde(default)]
    pub project: Option<String>,
    /// Search every project instead of just one. Use when the user asks about
    /// something that is not tied to the code in front of them.
    #[serde(default)]
    pub all_projects: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RecallContextArgs {
    /// What the user is asking about. The returned block is meant to be read
    /// as background before answering, not quoted back to them.
    pub query: String,
    /// Absolute path of the project. Defaults to the folder the client has
    /// open, or else the directory this bridge was started in; with several
    /// open, pass the one you work in.
    #[serde(default)]
    pub project_path: Option<String>,
    /// The project by its id or its name, for one with no folder here or
    /// another than this directory's. Not with project_path.
    #[serde(default)]
    pub project: Option<String>,
    /// Most bytes of context to return, about 4 per token. Defaults to 8000,
    /// at most 24000. What does not fit is named by id at the end.
    #[serde(default)]
    pub budget: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct SearchProjectArgs {
    /// What to find out about the project, as a natural-language question or
    /// the name of something in it.
    pub query: String,
    /// How many passages to return, 1 to 20. Defaults to 5.
    #[serde(default)]
    pub limit: Option<usize>,
    /// Absolute path of the project. Defaults to the folder the client has
    /// open, or else the directory this bridge was started in; with several
    /// open, pass the one you ask about. A folder that is not open is searched
    /// only once the user has added it with `clawg projects add`.
    #[serde(default)]
    pub project_path: Option<String>,
    /// The project by its id or its name, for one with no folder here or
    /// another than this directory's. Not with project_path.
    #[serde(default)]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct SynthesizeArgs {
    /// How many memories to review, 1 to 100. Defaults to 30.
    #[serde(default)]
    pub limit: Option<u32>,
    /// Absolute path of the project to review. Defaults to the folder the
    /// client has open, or else the directory this bridge was started in; with
    /// several open, pass one, or all_projects.
    #[serde(default)]
    pub project_path: Option<String>,
    /// The project by its id or its name, for one with no folder here or
    /// another than this directory's. Not with project_path.
    #[serde(default)]
    pub project: Option<String>,
    /// Review every project at once, for conclusions about the user rather
    /// than about one codebase.
    #[serde(default)]
    pub all_projects: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ListMemoriesArgs {
    /// Only the memories this agent saved, as named after `by` in a listing
    /// or a search. Lists every agent's you can read when omitted.
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    #[schemars(skip)]
    pub kind: Option<String>,
    /// Only rows in this tier: 1 (hot), 2 (warm) or 3 (cold).
    #[serde(default)]
    pub tier: Option<i64>,
    /// Only memories of this type.
    #[serde(default)]
    pub memory_type: Option<String>,
    /// How many rows to return, 1 to 100. Defaults to 50.
    #[serde(default)]
    pub limit: Option<u32>,
    /// How many rows to skip, for paging through a long list. Defaults to 0.
    #[serde(default)]
    pub offset: Option<u32>,
    /// Lists the pairs of memories that wait for the user to say which holds,
    /// with both texts, instead of rows.
    #[serde(default)]
    pub conflicts: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct RestoreMemoryArgs {
    /// The id `delete_memory` was given.
    pub id: i64,
    #[serde(default)]
    #[schemars(skip)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct DeleteMemoryArgs {
    /// The id of the memory to delete, as printed by `search_memory`,
    /// `list_memories` or `recall_context`.
    pub id: i64,
    #[serde(default)]
    #[schemars(skip)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ReadMemoryArgs {
    /// The id of any piece of the save, as printed by `search_memory`,
    /// `list_memories`, `recall_context` or `save_memory`.
    pub id: i64,
    #[serde(default)]
    #[schemars(skip)]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct UpdateMemoryArgs {
    /// The id of the memory to change, as printed by `save_memory`,
    /// `search_memory`, `list_memories` or `recall_context`.
    pub id: i64,
    #[serde(default)]
    #[schemars(skip)]
    pub kind: Option<String>,
    /// The new importance, 0 to 10. Omit it to leave the importance as it is.
    #[serde(default)]
    pub importance: Option<f64>,
    /// The new type, one of the listed values. Omit it to leave the type as
    /// it is.
    #[serde(default)]
    #[schemars(transform = memory_type_enum)]
    pub memory_type: Option<String>,
    /// A directory of the project to move this memory to, with the rest of
    /// its save and topic history, when it was saved in the wrong project or
    /// in none. Omit it to leave the memory where it is.
    #[serde(default)]
    pub to_project_path: Option<String>,
    /// The project to move this memory to by its id or its name, as
    /// to_project_path does by a directory.
    #[serde(default)]
    pub to_project: Option<String>,
    /// True to move this memory out of every project, so every project's
    /// searches find it. Not with to_project_path or to_project.
    #[serde(default)]
    pub clear_project: bool,
    /// True only when the user told you to: taking a user_preference or an
    /// architectural_decision out of its type, or moving one to another
    /// project, needs it.
    #[serde(default)]
    pub user_answered: bool,
}

/// The line `save_memory` adds when the save is close to earlier memories:
/// the agent still has the conversation that produced it, so it is the one to
/// say whether the save replaces one. Both holding needs no call.
fn related_text(lang: Lang, related: &[RelatedMemory]) -> String {
    let asks = match lang {
        Lang::En => ", asks the user",
        Lang::Es => ", se le pregunta a la persona",
    };
    let named = related
        .iter()
        .map(|r| format!("#{} \"{}\"{}", r.id, r.excerpt, if r.escalated { asks } else { "" }))
        .collect::<Vec<_>>()
        .join("; ");
    match lang {
        Lang::En => format!(
            "\nclose to earlier memories: {named}. If this save replaces one, call resolve_conflict with \
             verdict supersedes (keep = the new id), or conflicts if only the user can tell; if both hold, do nothing"
        ),
        Lang::Es => format!(
            "\ncerca de memorias anteriores: {named}. Si este save reemplaza una, llama a resolve_conflict con \
             verdict supersedes (keep = el id nuevo), o conflicts si sólo la persona puede decirlo; si valen las \
             dos, no hagas nada"
        ),
    }
}

/// What stands for a cause the daemon did not give.
fn no_cause(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "no cause given",
        Lang::Es => "sin causa",
    }
}

/// A save the daemon refused, with its own sentence as it came.
fn not_saved(lang: Lang, cause: &str) -> String {
    match lang {
        Lang::En => format!("not saved: {cause}"),
        Lang::Es => format!("no se guardó: {cause}"),
    }
}

/// What a tool says it could not do, after a daemon older than the bridge
/// answered its own bare 404.
#[derive(Debug, Clone, Copy)]
enum Route {
    RestoreMemory,
    ReadSave,
}

/// The verdicts `resolve_conflict` takes, from the one list in the core.
fn verdict_enum(schema: &mut schemars::Schema) {
    let values: Vec<serde_json::Value> = Verdict::ALL.iter().map(|v| v.as_str().into()).collect();
    schema.insert("enum".into(), values.into());
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ResolveConflictArgs {
    /// One memory id of the pair, as shown by a `conflict=` mark,
    /// `list_memories` or `save_memory`. With supersedes it is the one that stays.
    pub keep: i64,
    /// The other memory id of the pair.
    pub other: i64,
    /// supersedes: `keep` replaces `other`, which is no longer retrieved but
    /// stays listed and comes back if the pair is judged again. compatible:
    /// they do not conflict. scoped: both hold, each in its own scope, said
    /// in `reason`. conflicts: they do, and the user has to say which holds.
    #[schemars(transform = verdict_enum)]
    pub verdict: String,
    /// One sentence on why; required for scoped, and with user_answered the
    /// user's answer.
    #[serde(default)]
    pub reason: Option<String>,
    /// True only when the user has said which holds, with their answer in
    /// reason. Superseding a user_preference or an architectural_decision
    /// needs it.
    #[serde(default)]
    pub user_answered: bool,
}

/// The answers `answer_suggestion` takes.
fn answer_enum(schema: &mut schemars::Schema) {
    schema.insert("enum".into(), serde_json::json!(["merge", "apart"]));
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct AnswerSuggestionArgs {
    /// The id of the other project, as `recall_context` names it.
    pub other: String,
    /// merge: the other project and everything saved in it go into this one.
    /// apart: they stay two projects, and are not suggested again.
    #[schemars(transform = answer_enum)]
    pub answer: String,
    /// The user's answer, in their words.
    pub reason: String,
    /// True only when the user answered whether they are one project.
    #[serde(default)]
    pub user_answered: bool,
    /// This project by its id or its name. Defaults to the folder the client
    /// has open, or else the directory this bridge was started in; with
    /// several open, pass it.
    #[serde(default)]
    pub project: Option<String>,
}

// ── The server ──────────────────────────────────────────────────────────────

/// The MCP server: one daemon client, one identity, one tool router.
#[derive(Clone)]
pub struct ClawgMcp {
    client: ClientHandle,
    /// `--agent`: wins over whatever the peer declares.
    configured_agent: Option<String>,
    /// The last name a client declared to this bridge. Shared by every clone,
    /// because rmcp clones the server per call.
    declared: Arc<std::sync::Mutex<Option<String>>>,
    /// The project of the directory the bridge was started in: what a call
    /// that names no project reads when the client declares no folder.
    default_project: Option<ProjectIdentity>,
    /// The user's home directory, canonical: never a project.
    home: Option<PathBuf>,
    /// The folders the client declared in the call this clone serves, asked
    /// with `roots/list` ([`roots`]); empty when it declares none.
    roots: Vec<PathBuf>,
    /// Roots, with the path inside each they were reached through, already
    /// sent to `POST /v1/projects` by this process, with the ids it gave
    /// them: a declared subfolder of a root leads to another project. Shared
    /// by every clone, because rmcp clones the server per call.
    registered: Arc<tokio::sync::Mutex<HashMap<(PathBuf, PathBuf), Sent>>>,
    profile: Profile,
    /// The user's preferred language when the bridge started, which this
    /// session's instructions, searches and answers keep.
    language: Option<Lang>,
    tool_router: ToolRouter<Self>,
}

/// The most a tool's answer waits for the daemon to count its call.
const CALL_REPORT_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// The ids the daemon gave a root: where its memories are, and its own,
/// which its docs index uses.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ProjectIds {
    project: String,
    root: String,
}

/// A root as this process sent it to `POST /v1/projects`: the ids the daemon
/// gave it, and whether the daemon was asked to read its files.
#[derive(Debug, Clone)]
struct Sent {
    ids: ProjectIds,
    index_docs: bool,
}

/// The user's home directory, canonical, as a root resolves.
fn canonical_home() -> Option<PathBuf> {
    clawg_core::paths::home_dir().map(|h| std::fs::canonicalize(&h).map(|c| strip_verbatim(&c)).unwrap_or(h))
}

impl ClawgMcp {
    /// Builds a server whose calls read the folders the client has open, and
    /// the bridge's working directory for a client that declares none.
    ///
    /// The working directory is only the fallback: a host may launch the
    /// bridge anywhere (Cursor launches it in the home directory, which is
    /// never a project), while its roots say what the user has open.
    pub fn new(client: DaemonClient, profile: Profile) -> Self {
        Self::pending(ClientHandle::ready(client), profile)
    }

    /// [`ClawgMcp::new`] for a daemon that may still be starting: each tool
    /// call waits on the handle instead of assuming a live client.
    pub fn pending(client: ClientHandle, profile: Profile) -> Self {
        let default_project = std::env::current_dir()
            .ok()
            .map(|cwd| ProjectIdentity::resolve(&cwd));
        Self::with_handle(client, profile, default_project)
    }

    /// [`ClawgMcp::new`] with the default project stated explicitly.
    pub fn with_project(
        client: DaemonClient,
        profile: Profile,
        default_project: Option<ProjectIdentity>,
    ) -> Self {
        Self::with_handle(ClientHandle::ready(client), profile, default_project)
    }

    fn with_handle(
        client: ClientHandle,
        profile: Profile,
        default_project: Option<ProjectIdentity>,
    ) -> Self {
        Self {
            client,
            configured_agent: None,
            declared: Arc::default(),
            default_project,
            home: canonical_home(),
            roots: Vec::new(),
            registered: Arc::default(),
            profile,
            language: None,
            tool_router: served_router(),
        }
    }

    /// The preferred language this session speaks and searches in. In
    /// Spanish the tools are described in Spanish too: the router is
    /// rewritten once here, so `tools/list` and every test read the same list.
    pub fn with_language(mut self, language: Option<Lang>) -> Self {
        self.language = language;
        if language == Some(Lang::Es) {
            describe(&mut self.tool_router, crate::mcp::tools_es::DESCRIPTIONS);
        }
        self
    }

    /// The language this session's answers are written in.
    fn speaks(&self) -> Lang {
        self.language.unwrap_or(Lang::En)
    }

    /// Pins the agent id every call uses, whatever the peer declares.
    pub fn with_agent(mut self, agent: Option<String>) -> Self {
        self.configured_agent = agent;
        self
    }

    /// This server for one call whose client declared `roots` as its open
    /// folders.
    fn with_roots(&self, roots: Vec<PathBuf>) -> Self {
        Self { roots, ..self.clone() }
    }

    /// [`Self::with_roots`] with the folders the client of `ctx` has open,
    /// asked in this call.
    async fn asking(&self, ctx: &RequestContext<RoleServer>) -> Self {
        self.with_roots(roots::asked(ctx).await)
    }

    /// The folders a call that names no project reads ([`roots::open_folders`]).
    fn open_folders(&self) -> Vec<ProjectIdentity> {
        roots::open_folders(&self.roots, self.default_project.as_ref(), self.home.as_deref(), ProjectIdentity::resolve)
    }

    /// The open folders, the first of each project the daemon gives them,
    /// each registered as [`Self::ids_of`] does: two folders of one
    /// repository are one project unless one is a declared subfolder.
    async fn open_projects(&self, client: &DaemonClient) -> Result<Vec<(ProjectIdentity, ProjectIds)>, ClientError> {
        let open = self.open_folders();
        let mut projects: Vec<(ProjectIdentity, ProjectIds)> = Vec::new();
        for folder in &open {
            let ids = self.ids_of(client, folder.clone(), &open).await?;
            if projects.iter().all(|(_, seen)| seen.project != ids.project) {
                projects.push((folder.clone(), ids));
            }
        }
        Ok(projects)
    }

    /// The open project, when the open folders lead to exactly one: what a
    /// call that names no project reads, as the bridge's own directory was.
    async fn one_project(&self, client: &DaemonClient) -> Result<Option<(ProjectIdentity, ProjectIds)>, ClientError> {
        let mut open = self.open_projects(client).await?;
        Ok((open.len() == 1).then(|| open.remove(0)))
    }

    /// The folders of `open`, as [`Self::open_folders`] gives them, whose
    /// files the daemon may read on its own: each with a `.git` or a
    /// manifest, other than the home directory.
    fn indexable_folders(&self, open: &[ProjectIdentity]) -> Vec<ProjectIdentity> {
        let home = self.home.as_deref();
        open.iter().filter(|p| auto_indexable(&p.root, home, has_project_marker(&p.root))).cloned().collect()
    }

    /// The project id of `folder` as this process registered it, or the one
    /// derived from its root, without registering it.
    async fn known_id(&self, folder: &ProjectIdentity) -> String {
        let registered = self.registered.lock().await;
        registered.get(&(folder.root.clone(), folder.path.clone())).map_or_else(|| folder.id.clone(), |sent| sent.ids.project.clone())
    }

    /// [`Self::known_id`] of each open folder: where a save from here, naming
    /// one of them, would revise a key.
    async fn known_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        for folder in self.open_folders() {
            let id = self.known_id(&folder).await;
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids
    }

    /// The refusal of `tool`, whose answer is about one project, when the
    /// open folders lead to several; `None` with one or none.
    async fn several_open(&self, client: &DaemonClient, tool: &str) -> Result<Option<String>, ClientError> {
        let open = self.open_projects(client).await?;
        if open.len() < 2 {
            return Ok(None);
        }
        let named: Vec<(ProjectIdentity, String)> = open.into_iter().map(|(folder, ids)| (folder, ids.project)).collect();
        Ok(Some(several_folders(self.speaks(), tool, &named)))
    }

    /// [`Self::several_open`] for a call that names neither `project` nor
    /// `project_path`; `None` for one that does.
    async fn unnamed_with_several(
        &self,
        client: &DaemonClient,
        project: Option<&str>,
        project_path: Option<&str>,
        tool: &str,
    ) -> Result<Option<String>, ClientError> {
        if project.is_some() || project_path.is_some_and(|p| !p.is_empty()) {
            return Ok(None);
        }
        self.several_open(client, tool).await
    }

    /// Which agent's memory a call reads and writes, and why.
    ///
    /// Resolved per call rather than once at construction: the client names
    /// itself in `initialize` or in each request's `_meta`, both after the
    /// server is built.
    fn agent_for(&self, ctx: Option<&RequestContext<RoleServer>>) -> (String, AgentSource) {
        let declared = ctx.and_then(|ctx| self.remember(ctx));
        let remembered = self.declared.lock().expect("declared lock").clone();
        let client = client_name(declared.as_deref(), remembered.as_deref());
        resolve_agent(self.configured_agent.as_deref(), client)
    }

    fn agent_id_for(&self, ctx: Option<&RequestContext<RoleServer>>) -> String {
        self.agent_for(ctx).0
    }

    /// Records the name `ctx`'s client declares, if any, and returns it.
    fn remember(&self, ctx: &RequestContext<RoleServer>) -> Option<String> {
        let name = ctx.client_info().map(|info| info.name).filter(|n| !n.trim().is_empty())?;
        *self.declared.lock().expect("declared lock") = Some(name.clone());
        Some(name)
    }

    /// Tells the daemon that `tool` ran for `agent_id` and whether what it
    /// answered is an error, so the call counts for the session of the one
    /// open folder, and hands `result` back as it came. Only a daemon that
    /// is already there is told: none is started or waited for.
    async fn counted(
        &self,
        tool: &'static str,
        agent_id: &str,
        result: Result<CallToolResult, rmcp::ErrorData>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let failed = result.as_ref().map_or(true, |answer| answer.is_error == Some(true));
        if let Some(client) = self.client.peek() {
            let project = self.window_project().await;
            let report = client.report_call(agent_id, project.as_deref(), tool, failed);
            let _ = tokio::time::timeout(CALL_REPORT_WAIT, report).await;
        }
        result
    }

    /// The project of the one folder the client has open, which is the one
    /// its hooks register the session under; `None` with several or none.
    /// Nothing is registered for it: a call that registers no project must
    /// not register one to be counted.
    async fn window_project(&self) -> Option<String> {
        let mut ids = self.known_ids().await;
        (ids.len() == 1).then(|| ids.remove(0))
    }

    fn ok(text: impl Into<String>) -> Result<CallToolResult, rmcp::ErrorData> {
        Ok(CallToolResult::success(vec![ContentBlock::text(text.into())]))
    }

    fn failed(text: impl Into<String>) -> Result<CallToolResult, rmcp::ErrorData> {
        Ok(CallToolResult::error(vec![ContentBlock::text(text.into())]))
    }

    /// Runs `op` against the daemon, looking the daemon up again and running
    /// `op` once more when the first failure is one that can fix (see
    /// [`on_failure`]): a restarted daemon has a new token and maybe a new
    /// port, and a start that gave up may have finished since.
    ///
    /// `Err` is a client that could not be had at all, already the sentence
    /// the model should read; `Ok` is what `op` returned, for the tool to
    /// render as it always has.
    #[expect(clippy::result_large_err, reason = "the error is the tool's answer, which rmcp takes by value once per call")]
    async fn call<T, F, Fut>(&self, op: F) -> Result<Result<T, ClientError>, CallToolResult>
    where
        F: Fn(DaemonClient) -> Fut,
        Fut: Future<Output = Result<T, ClientError>>,
    {
        let unavailable =
            |e: &ClientError| CallToolResult::error(vec![ContentBlock::text(Self::explain(self.speaks(), e))]);
        let (client, reresolved) = match self.client.get().await {
            Ok(client) => (client, false),
            Err(start) if on_failure(&start) == Next::Reresolve => match self.client.reresolve().await {
                Ok(client) => (client, true),
                Err(e @ ClientError::StoreHeld(_)) => return Err(unavailable(&e)),
                // What failed was the start, so its reason is the answer.
                Err(_) => return Err(unavailable(&start)),
            },
            Err(start) => return Err(unavailable(&start)),
        };
        match op(client).await {
            Err(e) if !reresolved && on_failure(&e) == Next::Reresolve => match self.client.reresolve().await {
                Ok(client) => Ok(op(client).await),
                Err(again) => Ok(Err(again)),
            },
            done => Ok(done),
        }
    }

    /// Turns a client failure into the sentence a model should act on.
    ///
    /// The cases worth distinguishing are the ones a caller can do something
    /// about: a daemon that is not up (tell the user to start one), an
    /// embedder that is not ready yet (wait and retry) and one that failed to
    /// load (search is out until it does). Everything else is one message,
    /// because the model's next move is the same either way.
    fn explain(lang: Lang, err: &ClientError) -> String {
        let text = match (err, lang) {
            // Reached only after the daemon's files were read again, so the
            // daemon is truly gone, and this bridge does not bring it back
            // (see `ClientHandle::reresolve`).
            (ClientError::NotRunning, Lang::En) => {
                "the clawg daemon is not running (it may have been stopped or updated); start it \
                 with `clawg serve`, or reconnect clawg in your MCP client, then call again"
            }
            (ClientError::NotRunning, Lang::Es) => {
                "el daemon de clawg no está corriendo (puede que lo hayan detenido o actualizado); arráncalo \
                 con `clawg serve`, o vuelve a conectar clawg en tu cliente MCP, y llama de nuevo"
            }
            // Also only after a fresh read: the client's own text, which says
            // to delete the token, would not give this bridge a valid one.
            (ClientError::Unauthorized, Lang::En) => {
                "the clawg daemon rejected the token in its data directory even after re-reading it, \
                 so the token file no longer matches the running daemon; restart the daemon \
                 (`clawg status` shows its pid) and call again"
            }
            (ClientError::Unauthorized, Lang::Es) => {
                "el daemon de clawg rechazó el token de su directorio de datos aun después de volver a leerlo, \
                 así que el archivo del token ya no coincide con el daemon que corre; reinicia el daemon \
                 (`clawg status` muestra su pid) y llama de nuevo"
            }
            // Starting it was tried, so `clawg serve` is not the advice: the
            // reason it gave up (a store from a newer clawg, say) is what
            // `clawg status` reports.
            (ClientError::StartTimeout(_), Lang::En) => {
                "clawg tried to start its daemon and it is not up; run `clawg status` to see \
                 why, or try again if it is still starting"
            }
            (ClientError::StartTimeout(_), Lang::Es) => {
                "clawg intentó arrancar su daemon y no está arriba; ejecuta `clawg status` para ver \
                 por qué, o prueba de nuevo si todavía está arrancando"
            }
            (ClientError::Daemon { details, .. }, _) if err.is_root_collision() => {
                return Self::refused_root(lang, details.detail.as_deref(), false);
            }
            (ClientError::Daemon { status: 503, message, .. }, Lang::En) if message == "embedder_not_ready" => {
                "the memory index is still loading its embedding model; \
                 saving works now, and search will work in a minute"
            }
            (ClientError::Daemon { status: 503, message, .. }, Lang::Es) if message == "embedder_not_ready" => {
                "el índice de memorias todavía está cargando su modelo de embeddings; \
                 guardar ya funciona, y buscar va a funcionar en un minuto"
            }
            (ClientError::Daemon { message, details, .. }, _) if message == "embedder_failed" => {
                let detail = details.detail.as_deref().unwrap_or(no_cause(lang));
                return match (lang, details.retryable == Some(true)) {
                    (Lang::En, true) => format!(
                        "the memory index could not load its embedding model ({detail}); search and \
                         saving are unavailable until clawg's retry succeeds"
                    ),
                    (Lang::En, false) => format!(
                        "the memory index could not load its embedding model ({detail}); search and \
                         saving are unavailable until the cause is fixed"
                    ),
                    (Lang::Es, true) => format!(
                        "el índice de memorias no pudo cargar su modelo de embeddings ({detail}); buscar y \
                         guardar no están disponibles hasta que funcione el reintento de clawg"
                    ),
                    (Lang::Es, false) => format!(
                        "el índice de memorias no pudo cargar su modelo de embeddings ({detail}); buscar y \
                         guardar no están disponibles hasta que se arregle la causa"
                    ),
                };
            }
            (other, _) => return other.to_string(),
        };
        text.to_string()
    }

    /// [`Self::explain`] for `search_memory` and `synthesize`, the tools that
    /// take `all_projects`: a refused root points at the argument the model
    /// can pass to the same tool.
    fn explain_with_all_projects(lang: Lang, err: &ClientError) -> String {
        match err {
            ClientError::Daemon { details, .. } if err.is_root_collision() => {
                Self::refused_root(lang, details.detail.as_deref(), true)
            }
            other => Self::explain(lang, other),
        }
    }

    /// The refusal of a root whose id belongs to another root. Every project
    /// is still reached with `all_projects`; `own` says the tool called takes
    /// it, and otherwise the sentence names `search_memory`, which does.
    fn refused_root(lang: Lang, detail: Option<&str>, own: bool) -> String {
        let detail = detail.unwrap_or(match lang {
            Lang::En => "this project's id belongs to another root",
            Lang::Es => "el id de este proyecto pertenece a otra raíz",
        });
        let wide = match (lang, own) {
            (Lang::En, true) => "all_projects still reaches every project",
            (Lang::En, false) => "search_memory with all_projects still searches every project",
            (Lang::Es, true) => "all_projects sigue alcanzando todos los proyectos",
            (Lang::Es, false) => "search_memory con all_projects sigue buscando en todos los proyectos",
        };
        match lang {
            Lang::En => format!(
                "not done: {detail}, and clawg will not mix two projects' memories under one id, so this \
                 project cannot be used until one of the two folders is renamed; {wide}"
            ),
            Lang::Es => format!(
                "no se hizo: {detail}, y clawg no mezcla las memorias de dos proyectos bajo un id, así que \
                 este proyecto no se puede usar hasta que se renombre una de las dos carpetas; {wide}"
            ),
        }
    }

    /// What `save_memory` tells the model: `Ok` is a success result, `Err` an
    /// error result. Every id it names is one `delete_memory` takes.
    fn save_outcome_text(lang: Lang, result: Result<SaveOutcome, ClientError>) -> Result<String, String> {
        let ids = |memories: &[crate::client::SavedMemory]| {
            memories.iter().map(|m| format!("#{}", m.id)).collect::<Vec<_>>().join(", ")
        };
        match result {
            Ok(SaveOutcome::Saved { memories, redacted, related, replaced, key_dropped, revision_candidate }) => {
                let mut text = match (memories.as_slice(), lang) {
                    ([one], Lang::En) if one.outcome == "reinforced" => format!(
                        "already stored as #{}; reinforced it instead of saving a copy \
                         (update_memory changes its importance or type)",
                        one.id
                    ),
                    ([one], Lang::Es) if one.outcome == "reinforced" => format!(
                        "ya estaba guardada como #{}; se reforzó en lugar de guardar una copia \
                         (update_memory cambia su importancia o su tipo)",
                        one.id
                    ),
                    ([one], Lang::En) => format!("saved #{}", one.id),
                    ([one], Lang::Es) => format!("se guardó #{}", one.id),
                    (many, Lang::En) => format!(
                        "saved as {} pieces: {}; read_memory with any of them returns the whole text",
                        many.len(),
                        ids(many)
                    ),
                    (many, Lang::Es) => format!(
                        "se guardó en {} piezas: {}; read_memory con cualquiera de ellas devuelve el texto entero",
                        many.len(),
                        ids(many)
                    ),
                };
                if !redacted.is_empty() {
                    let kinds = redacted.join(", ");
                    text.push_str(&match lang {
                        Lang::En => format!("; masked {kinds} before storing it"),
                        Lang::Es => format!("; se enmascaró {kinds} antes de guardarla"),
                    });
                }
                if !replaced.is_empty() {
                    let named: Vec<String> = replaced.iter().map(|r| format!("#{} \"{}\"", r.id, r.excerpt)).collect();
                    let named = named.join(", ");
                    text.push_str(&match lang {
                        Lang::En => format!("; replaces {named}"),
                        Lang::Es => format!("; reemplaza {named}"),
                    });
                }
                if key_dropped {
                    text.push_str(match lang {
                        Lang::En => {
                            "; the running clawg daemon predates topic_key, so this replaced nothing: restart it \
                             with the installed clawg (`clawg stop`, then save again)"
                        }
                        Lang::Es => {
                            "; el daemon de clawg que corre es anterior a topic_key, así que esto no reemplazó nada: \
                             reinícialo con el clawg instalado (`clawg stop`, y después guarda de nuevo)"
                        }
                    });
                }
                if !related.is_empty() {
                    text.push_str(&related_text(lang, &related));
                }
                if let Some(id) = revision_candidate {
                    text.push('\n');
                    text.push_str(&topic_key_warning(lang, id));
                }
                Ok(text)
            }
            Ok(SaveOutcome::Queued { reason, operation_id, memories, detail }) => {
                let accepted = match (&operation_id, lang) {
                    (Some(id), Lang::En) => format!("accepted as operation {id}"),
                    (Some(id), Lang::Es) => format!("aceptado como la operación {id}"),
                    (None, Lang::En) => "accepted".to_string(),
                    (None, Lang::Es) => "aceptado".to_string(),
                };
                let detail = detail.as_deref().unwrap_or(no_cause(lang));
                Ok(match (reason.as_deref(), lang) {
                    (Some("retrying"), Lang::En) => format!(
                        "{accepted}; the embedding model could not take it ({detail}), and clawg keeps retrying \
                         until it is stored (memory_status lists it if it fails)"
                    ),
                    (Some("retrying"), Lang::Es) => format!(
                        "{accepted}; el modelo de embeddings no pudo tomarlo ({detail}), y clawg lo sigue \
                         reintentando hasta guardarlo (memory_status lo lista si falla)"
                    ),
                    (Some("partially_saved"), Lang::En) => format!(
                        "partially saved as {} ({detail}); the rest waits as operation {}, which clawg retries \
                         when the daemon next starts (memory_status lists it if it fails)",
                        ids(&memories),
                        operation_id.as_deref().unwrap_or("unknown"),
                    ),
                    (Some("partially_saved"), Lang::Es) => format!(
                        "se guardó en parte como {} ({detail}); el resto espera como la operación {}, que clawg \
                         reintenta en el próximo arranque del daemon (memory_status la lista si falla)",
                        ids(&memories),
                        operation_id.as_deref().unwrap_or("desconocida"),
                    ),
                    (Some("embedder_loading"), Lang::En) => format!(
                        "{accepted}; it will be stored once the embedding model finishes loading \
                         (memory_status lists it if it fails)"
                    ),
                    (Some("embedder_loading"), Lang::Es) => format!(
                        "{accepted}; se va a guardar cuando el modelo de embeddings termine de cargar \
                         (memory_status lo lista si falla)"
                    ),
                    (Some("already_queued"), Lang::En) => format!("{accepted} earlier and still waiting to be stored"),
                    (Some("already_queued"), Lang::Es) => format!("{accepted} antes y todavía esperando a guardarse"),
                    (_, Lang::En) => format!(
                        "{accepted} but not confirmed yet; memory_status lists it if it fails, \
                         list_memories shows it once stored"
                    ),
                    (_, Lang::Es) => format!(
                        "{accepted} pero todavía sin confirmar; memory_status lo lista si falla, \
                         list_memories lo muestra una vez guardado"
                    ),
                })
            }
            Err(ClientError::Daemon { message, details, .. }) if message == "embedder_failed" => {
                let detail = details.detail.as_deref().unwrap_or(no_cause(lang));
                let mut text = match lang {
                    Lang::En => format!("not saved: the embedding model failed to load ({detail})"),
                    Lang::Es => format!("no se guardó: el modelo de embeddings no pudo cargar ({detail})"),
                };
                if details.retryable == Some(true) {
                    text.push_str(match lang {
                        Lang::En => "; clawg will retry",
                        Lang::Es => "; clawg va a reintentar",
                    });
                }
                Err(text)
            }
            // The daemon's sentence says what was wrong with the call, an
            // unknown memory_type with the accepted ones among them.
            Err(ClientError::Daemon { status: 400, message, .. }) => Err(not_saved(lang, &message)),
            Err(ClientError::Daemon { message, .. }) if message == "ingest_queue_full" => Err(match lang {
                Lang::En => "not saved: the ingest queue is full; try again shortly",
                Lang::Es => "no se guardó: la cola de ingesta está llena; prueba de nuevo en un momento",
            }
            .into()),
            Err(ClientError::Daemon { message, details, .. })
                if message == "ingest_failed" || message == "embedder_unavailable" =>
            {
                let mut text = not_saved(lang, &details.detail.unwrap_or(message));
                if !details.memories.is_empty() {
                    let saved = ids(&details.memories);
                    text.push_str(&match lang {
                        Lang::En => format!("; partially saved as {saved}"),
                        Lang::Es => format!("; se guardó en parte como {saved}"),
                    });
                }
                Err(text)
            }
            Err(other) => Err(Self::explain(lang, &other)),
        }
    }

    /// The ids of the project a call is scoped to, registered with the daemon
    /// first so rows saved under its legacy id, or under the id of another
    /// clone of its remote, are already under its project when the call reads
    /// or writes.
    ///
    /// Each root and path is sent once per process, even when the call
    /// fails: a daemon that cannot register (an older version, say) must not
    /// cost every tool call a round trip, and the ids derived from the root
    /// are what such a daemon uses. It is sent once more when its files become
    /// the daemon's to read: a folder named before the client opened it, or
    /// before it had a `.git` or a manifest. The exceptions are a call the daemon
    /// never got (a refused token or connection), which is sent again, and a
    /// root whose id belongs to another root, which only a daemon from before
    /// assigned ids answers: that is `Err`, because reading or writing under
    /// the id would mix two projects, and it is asked again on the next call
    /// because nothing in this process would notice it being resolved.
    async fn ids_for(
        &self,
        client: &DaemonClient,
        project_path: Option<&str>,
        all_projects: bool,
    ) -> Result<Option<ProjectIds>, ClientError> {
        let named = all_projects || project_path.is_some_and(|p| !p.is_empty());
        let one = match named {
            true => None,
            false => self.one_project(client).await?.map(|(folder, _)| folder),
        };
        match resolve_project(one.as_ref(), project_path, all_projects, ProjectIdentity::resolve) {
            Some(project) => self.ids_of(client, project, &self.open_folders()).await.map(Some),
            None => Ok(None),
        }
    }

    /// The ids of `project`, registered as [`Self::ids_for`] says. Its files
    /// are the daemon's to read only when it is one of `open`, the open
    /// folders, that may be read on its own ([`indexes_docs`]).
    async fn ids_of(&self, client: &DaemonClient, project: ProjectIdentity, open: &[ProjectIdentity]) -> Result<ProjectIds, ClientError> {
        let key = (project.root.clone(), project.path.clone());
        let mut registered = self.registered.lock().await;
        let sent = registered.get(&key);
        if let Some(sent) = sent.filter(|sent| sent.index_docs) {
            return Ok(sent.ids.clone());
        }
        let index_docs = indexes_docs(&project, &self.indexable_folders(open));
        if let Some(sent) = sent.filter(|_| !index_docs) {
            return Ok(sent.ids.clone());
        }
        let legacy = project.legacy_ids();
        let ids = match client.register_project(&project.root, Some(&project.path), &legacy, index_docs).await {
            Ok(given) => ProjectIds { project: given.project_id, root: given.root_id },
            Err(e) if e.is_root_collision() => return Err(e),
            Err(e) => {
                log::warn!("could not register project {}: {e}", project.root.display());
                let derived = ProjectIds { project: project.id.clone(), root: project.id.clone() };
                // The daemon never saw it, so the one found after reading the
                // files again must get it.
                if on_failure(&e) == Next::Reresolve {
                    return Ok(derived);
                }
                derived
            }
        };
        registered.insert(key, Sent { ids: ids.clone(), index_docs });
        Ok(ids)
    }

    /// Which project's memories a call reads and writes; see [`Self::ids_for`].
    async fn project_for(
        &self,
        client: &DaemonClient,
        project_path: Option<&str>,
        all_projects: bool,
    ) -> Result<Option<String>, ClientError> {
        Ok(self.ids_for(client, project_path, all_projects).await?.map(|ids| ids.project))
    }

    /// The projects a `save_memory` would name next to a search with
    /// `project_path`, which is where a key it shows revises: that path's, or
    /// without one the open folders'. Resolved without registering them: an
    /// `all_projects` search registers nothing. A root not registered yet
    /// reads as the id derived from it.
    async fn save_projects(&self, project_path: Option<&str>) -> Vec<String> {
        match project_path.filter(|p| !p.is_empty()) {
            Some(path) => vec![self.known_id(&ProjectIdentity::resolve(std::path::Path::new(path))).await],
            None => self.known_ids().await,
        }
    }

    /// The sentence refusing a call that names its project twice, by
    /// `project` and by a path.
    fn one_place(&self, project: Option<&str>, path: Option<&str>, path_name: &str) -> Option<String> {
        (project.is_some() && path.is_some()).then(|| match self.speaks() {
            Lang::En => format!("pass project or {path_name}, not both"),
            Lang::Es => format!("pasa project o {path_name}, no los dos"),
        })
    }

    /// The project `reference` (an id or a name) leads to, or the sentence
    /// that tells the model what to ask the user when it leads to none. Only
    /// a save `create`s.
    async fn named(
        &self,
        client: &DaemonClient,
        reference: &str,
        create: bool,
        new_project: bool,
    ) -> Result<Result<ProjectResolution, String>, ClientError> {
        let resolution = client.resolve_project(reference, create, new_project, Born::Agent).await?;
        Ok(match resolution.project_id {
            Some(_) => Ok(resolution),
            None => Err(format_refusal(self.speaks(), reference, &resolution, create)),
        })
    }

    /// Which project's memories a call reads: the one `project` names, else
    /// the one of its path as [`Self::project_for`] gives it. `all_projects`
    /// wins over both.
    async fn scope_for(
        &self,
        client: &DaemonClient,
        project: Option<&str>,
        project_path: Option<&str>,
        all_projects: bool,
    ) -> Result<Result<Option<String>, String>, ClientError> {
        match project {
            Some(reference) if !all_projects => Ok(self.named(client, reference, false, false).await?.map(|r| r.project_id)),
            _ => Ok(Ok(self.project_for(client, project_path, all_projects).await?)),
        }
    }

    // ── Implementations, testable without a Peer ────────────────────────────

    pub async fn save_memory_impl(
        &self,
        agent_id: &str,
        args: SaveMemoryArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        if args.content.trim().is_empty() {
            return Self::failed(match self.speaks() {
                Lang::En => "content must not be empty",
                Lang::Es => "content no puede estar vacío",
            });
        }
        if let Some(both) = self.one_place(args.project.as_deref(), args.project_path.as_deref(), "project_path") {
            return Self::failed(both);
        }
        let all_projects = args.all_projects.unwrap_or(false);
        if all_projects && (args.project.is_some() || args.project_path.is_some()) {
            return Self::failed(match self.speaks() {
                Lang::En => "all_projects saves without a project: pass it without project or project_path",
                Lang::Es => "all_projects guarda sin proyecto: pásalo sin project ni project_path",
            });
        }
        if args.new_project == Some(true) && args.project.is_none() {
            return Self::failed(match self.speaks() {
                Lang::En => "new_project goes with project: name the project to create",
                Lang::Es => "new_project va con project: nombra el proyecto que hay que crear",
            });
        }
        // Never a project guessed from where the bridge runs: a client may
        // have several folders open, and a conversation may be about
        // another project than its directory's.
        if !args.names_its_project() {
            return Self::failed(no_project_named(self.speaks(), &self.open_folders()));
        }
        let args = &args;
        let result = self
            .call(|client| async move {
                // A memory goes where the call says: a folder, a project by
                // its name, or every project, as a row without a project is
                // read from all of them. A name is resolved, and a new one
                // created, before the save reaches the outbox.
                let project_id = match args.project.as_deref() {
                    Some(reference) => match self.named(&client, reference, true, args.new_project.unwrap_or(false)).await? {
                        Ok(resolution) => resolution.project_id,
                        Err(refusal) => return Ok(Err(refusal)),
                    },
                    None if all_projects => None,
                    None => self.project_for(&client, args.project_path.as_deref(), false).await?,
                };
                client
                    .save(SaveArgs {
                        content: args.content.clone(),
                        agent_id: agent_id.to_string(),
                        project_id,
                        memory_type: args.memory_type.clone(),
                        importance: args.importance,
                        derived_from: args.derived_from.clone().unwrap_or_default(),
                        topic_key: args.topic_key.clone(),
                        user_stated: args.user_stated.unwrap_or(false),
                    })
                    .await
                    .map(Ok)
            })
            .await;
        let result = match result {
            Ok(Ok(Err(refusal))) => return Self::failed(refusal),
            Ok(Ok(Ok(outcome))) => Ok(outcome),
            Ok(Err(e)) => Err(e),
            Err(failure) => return Ok(failure),
        };
        // "saved" only when the daemon confirmed the rows exist: telling a
        // model otherwise invites it to search for something still in a
        // channel.
        match Self::save_outcome_text(self.speaks(), result) {
            Ok(text) => Self::ok(text),
            Err(text) => Self::failed(text),
        }
    }

    pub async fn search_memory_impl(
        &self,
        agent_id: &str,
        args: SearchMemoryArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        if let Some(both) = self.one_place(args.project.as_deref(), args.project_path.as_deref(), "project_path") {
            return Self::failed(both);
        }
        let args = &args;
        let all_projects = args.all_projects.unwrap_or(false);
        let named = args.project.is_some() || args.project_path.as_deref().is_some_and(|p| !p.is_empty());
        let result = self
            .call(|client| async move {
                // What it reads, as one project or a group, and where a save
                // next to it would go, which is where a key it shows revises.
                let (project_id, project_ids, save_projects) = if named || all_projects {
                    let project_id = match self
                        .scope_for(&client, args.project.as_deref(), args.project_path.as_deref(), all_projects)
                        .await?
                    {
                        Ok(project_id) => project_id,
                        Err(refusal) => return Ok(Err(refusal)),
                    };
                    let save_projects = match (all_projects, args.project.as_deref()) {
                        (false, _) => project_id.clone().into_iter().collect(),
                        (true, Some(reference)) => {
                            self.named(&client, reference, false, false).await?.ok().and_then(|r| r.project_id).into_iter().collect()
                        }
                        (true, None) => self.save_projects(args.project_path.as_deref()).await,
                    };
                    (project_id, Vec::new(), save_projects)
                } else {
                    let ids: Vec<String> = self.open_projects(&client).await?.into_iter().map(|(_, ids)| ids.project).collect();
                    match ids.as_slice() {
                        [one] => (Some(one.clone()), Vec::new(), ids),
                        _ => (None, ids.clone(), ids),
                    }
                };
                client
                    .search(SearchArgs {
                        query: args.query.clone(),
                        agent_id: agent_id.to_string(),
                        project_id,
                        project_ids,
                        limit: args.limit,
                        lang: self.language,
                    })
                    .await
                    .map(|found| Ok((found, save_projects)))
            })
            .await;
        match result {
            Ok(Ok(Ok((found, save_projects)))) => {
                Self::ok(format_search(found, agent_id, &save_projects, self.language))
            }
            Ok(Ok(Err(refusal))) => Self::failed(refusal),
            Ok(Err(e)) => Self::failed(Self::explain_with_all_projects(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    pub async fn recall_context_impl(
        &self,
        agent_id: &str,
        args: RecallContextArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        if let Some(both) = self.one_place(args.project.as_deref(), args.project_path.as_deref(), "project_path") {
            return Self::failed(both);
        }
        let args = &args;
        let result = self
            .call(|client| async move {
                if let Some(several) =
                    self.unnamed_with_several(&client, args.project.as_deref(), args.project_path.as_deref(), "recall_context").await?
                {
                    return Ok(Err(several));
                }
                let project_id = match self.scope_for(&client, args.project.as_deref(), args.project_path.as_deref(), false).await? {
                    Ok(project_id) => project_id,
                    Err(refusal) => return Ok(Err(refusal)),
                };
                client.context(&args.query, agent_id, project_id.as_deref(), args.budget, self.language).await.map(Ok)
            })
            .await;
        match result {
            Ok(Ok(Ok(context))) => Self::ok(format_recall(&context, self.language)),
            Ok(Ok(Err(refusal))) => Self::failed(refusal),
            Ok(Err(e)) => Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    /// Lists every row the calling agent reaches, across all projects, or one
    /// author's with `agent`. The project is no boundary here, as it is none
    /// for the agent's search with `all_projects`.
    pub async fn list_memories_impl(
        &self,
        agent_id: &str,
        args: ListMemoriesArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        if let Some(refusal) = kind_refusal(self.speaks(), args.kind.as_deref()) {
            return Self::failed(refusal);
        }
        if args.conflicts == Some(true) {
            let filtered = args.agent.is_some()
                || args.tier.is_some()
                || args.memory_type.is_some()
                || args.limit.is_some()
                || args.offset.is_some();
            if filtered {
                return Self::failed(match self.speaks() {
                    Lang::En => "`conflicts` lists pairs, not rows, so it does not combine with agent, tier, memory_type, limit or offset",
                    Lang::Es => "`conflicts` lista pares, no filas, así que no se combina con agent, tier, memory_type, limit ni offset",
                });
            }
            return self.escalated_pairs(agent_id).await;
        }
        let args = &args;
        let result = self
            .call(|client| async move {
                client
                    .list(ListArgs {
                        tier: args.tier,
                        memory_type: args.memory_type.clone(),
                        limit: args.limit,
                        offset: args.offset,
                        reader: Some(agent_id.to_string()),
                        agent: args.agent.clone(),
                        ..Default::default()
                    })
                    .await
            })
            .await;
        match result {
            Ok(Ok(rows)) => Self::ok(format_rows(self.speaks(), &rows, agent_id)),
            Ok(Err(e)) => Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    /// The pairs waiting for the user in the open project, or in every one
    /// when the open folders lead to several or none, as `memory_status`
    /// counts them.
    async fn escalated_pairs(&self, agent_id: &str) -> Result<CallToolResult, rmcp::ErrorData> {
        let result = self.call(|client| async move { client.health().await.map(|_| client) }).await;
        let client = match result {
            Ok(Ok(client)) => client,
            Ok(Err(e)) => return Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => return Ok(failure),
        };
        let listed = match self.one_project(&client).await {
            Ok(one) => {
                let project = one.map(|(_, ids)| ids.project);
                client.open_disputes(agent_id, project.as_deref(), true).await
            }
            Err(e) => Err(e),
        };
        match listed {
            Ok(open) => Self::ok(format_escalated_pairs(self.speaks(), &open)),
            Err(e) if e.is_refused_query() => Self::failed(match self.speaks() {
                Lang::En => {
                    "the running clawg daemon is older than this bridge and cannot list the pairs waiting for the user; \
                     restart it with `clawg stop` and call the tool again"
                }
                Lang::Es => {
                    "el daemon de clawg que corre es más viejo que este puente y no puede listar los pares que esperan a la persona; \
                     reinícialo con `clawg stop` y vuelve a llamar a la herramienta"
                }
            }),
            Err(e) => Self::failed(Self::explain(self.speaks(), &e)),
        }
    }

    /// A row the sharing policy hides from the agent is refused as missing,
    /// like an id that is not there; any other the agent may delete, whoever
    /// saved it.
    pub async fn delete_memory_impl(
        &self,
        agent_id: &str,
        args: DeleteMemoryArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        if let Some(refusal) = kind_refusal(self.speaks(), args.kind.as_deref()) {
            return Self::failed(refusal);
        }
        let id = args.id;
        let result = self
            .call(|client| async move { client.delete("memory", id, Some(agent_id)).await })
            .await;
        match result {
            Ok(Ok(deleted)) => Self::ok(format_delete(self.speaks(), &deleted)),
            Ok(Err(e)) => Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    /// Reaches what `delete_memory_impl` reaches.
    pub async fn restore_memory_impl(
        &self,
        agent_id: &str,
        args: RestoreMemoryArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        if let Some(refusal) = kind_refusal(self.speaks(), args.kind.as_deref()) {
            return Self::failed(refusal);
        }
        let id = args.id;
        let result = self
            .call(|client| async move { client.restore("memory", id, Some(agent_id)).await })
            .await;
        match result {
            Ok(Ok(restored)) => Self::ok(format_restore(self.speaks(), &restored)),
            Ok(Err(e)) => Self::failed(Self::route_failure_text(self.speaks(), &e, Route::RestoreMemory)),
            Err(failure) => Ok(failure),
        }
    }

    /// Reaches what `delete_memory_impl` reaches; a piece the agent cannot
    /// read is named as missing.
    pub async fn read_memory_impl(
        &self,
        agent_id: &str,
        args: ReadMemoryArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        if let Some(refusal) = kind_refusal(self.speaks(), args.kind.as_deref()) {
            return Self::failed(refusal);
        }
        let id = args.id;
        let result = self
            .call(|client| async move { client.read_save("memory", id, Some(agent_id)).await })
            .await;
        match result {
            // `read_memory` names no project, so a save after it names one of
            // the open folders.
            Ok(Ok(save)) => Self::ok(format_save(self.speaks(), &save, &self.known_ids().await)),
            Ok(Err(e)) => Self::failed(Self::route_failure_text(self.speaks(), &e, Route::ReadSave)),
            Err(failure) => Ok(failure),
        }
    }

    /// A daemon older than the route answers its own bare 404, with no error
    /// text of the daemon's; telling the model the row is missing would be
    /// false.
    fn route_failure_text(lang: Lang, err: &ClientError, route: Route) -> String {
        match err {
            ClientError::Daemon { status: 404, message, .. } if message == "404 Not Found" => {
                let what = match (route, lang) {
                    (Route::RestoreMemory, Lang::En) => "restore a memory",
                    (Route::ReadSave, Lang::En) => "read a save",
                    (Route::RestoreMemory, Lang::Es) => "restaurar una memoria",
                    (Route::ReadSave, Lang::Es) => "leer un save",
                };
                match lang {
                    Lang::En => format!(
                        "the running clawg daemon cannot {what}; restart it with the installed clawg \
                         (`clawg stop`, then call again)"
                    ),
                    Lang::Es => format!(
                        "el daemon de clawg que corre no puede {what}; reinícialo con el clawg instalado \
                         (`clawg stop`, y después llama de nuevo)"
                    ),
                }
            }
            other => Self::explain(lang, other),
        }
    }

    /// Reaches what `delete_memory_impl` reaches. A project to move to is
    /// registered first, as any path a tool names; it must be a directory, so
    /// a mistyped path does not send the memory where no search looks.
    pub async fn update_memory_impl(
        &self,
        agent_id: &str,
        args: UpdateMemoryArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let lang = self.speaks();
        if let Some(refusal) = kind_refusal(lang, args.kind.as_deref()) {
            return Self::failed(refusal);
        }
        if [args.to_project_path.is_some(), args.to_project.is_some(), args.clear_project].iter().filter(|p| **p).count() > 1 {
            return Self::failed(match lang {
                Lang::En => "pass one of to_project_path, to_project or clear_project",
                Lang::Es => "pasa uno de to_project_path, to_project o clear_project",
            });
        }
        if let Some(path) = args.to_project_path.as_deref() {
            let root = ProjectIdentity::resolve(std::path::Path::new(path)).root;
            if !root.is_dir() {
                return Self::failed(match lang {
                    Lang::En => format!("{} is not a directory: name a directory of the project", root.display()),
                    Lang::Es => format!("{} no es un directorio: nombra un directorio del proyecto", root.display()),
                });
            }
        }
        let moved = args.to_project_path.is_some() || args.to_project.is_some() || args.clear_project;
        let args = &args;
        let result = self
            .call(|client| async move {
                let project = match (args.to_project_path.as_deref(), args.to_project.as_deref()) {
                    (Some(path), _) => Some(self.project_for(&client, Some(path), false).await?),
                    (None, Some(reference)) => match self.named(&client, reference, false, false).await? {
                        Ok(resolution) => Some(resolution.project_id),
                        Err(refusal) => return Ok(Err(refusal)),
                    },
                    (None, None) if args.clear_project => Some(None),
                    (None, None) => None,
                };
                client
                    .update(
                        "memory",
                        args.id,
                        args.importance,
                        args.memory_type.as_deref(),
                        project.as_ref().map(|p| p.as_deref()),
                        args.user_answered,
                        Some(agent_id),
                    )
                    .await
                    .map(Ok)
            })
            .await;
        match result {
            Ok(Ok(Ok(updated))) => Self::ok(format_update(lang, &updated, moved)),
            Ok(Ok(Err(refusal))) => Self::failed(refusal),
            Ok(Err(e)) => Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    /// Both rows must be within the agent's reach, as in `delete_memory_impl`.
    pub async fn resolve_conflict_impl(
        &self,
        agent_id: &str,
        args: ResolveConflictArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args = &args;
        let result = self
            .call(|client| async move {
                client
                    .judge(args.keep, args.other, &args.verdict, args.reason.as_deref(), args.user_answered, Some(agent_id))
                    .await
            })
            .await;
        match result {
            Ok(Ok(resolution)) => Self::ok(format_resolution(self.speaks(), &resolution)),
            // The daemon's own 404 names the row; a bare one is a daemon that
            // predates verdicts.
            Ok(Err(ClientError::Daemon { status: 404, message, .. })) if message.starts_with("404") => {
                Self::failed(match self.speaks() {
                    Lang::En => {
                        "the running clawg daemon is older than this bridge and cannot take a verdict; \
                         restart it with `clawg stop` and call the tool again"
                    }
                    Lang::Es => {
                        "el daemon de clawg que corre es más viejo que este puente y no puede tomar un veredicto; \
                         reinícialo con `clawg stop` y vuelve a llamar a la herramienta"
                    }
                })
            }
            Ok(Err(e)) => Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    /// A project's documentation belongs to the project, not to an agent, so
    /// no agent narrows it.
    pub async fn search_project_impl(&self, args: SearchProjectArgs) -> Result<CallToolResult, rmcp::ErrorData> {
        if let Some(both) = self.one_place(args.project.as_deref(), args.project_path.as_deref(), "project_path") {
            return Self::failed(both);
        }
        let args = &args;
        let result = self
            .call(|client| async move {
                if let Some(several) =
                    self.unnamed_with_several(&client, args.project.as_deref(), args.project_path.as_deref(), "search_project").await?
                {
                    return Ok(Err(several));
                }
                // A root's docs describe its checkout, so two clones of one
                // project each search their own; a project named searches
                // its oldest folder the daemon may read, else its oldest.
                let root = match args.project.as_deref() {
                    Some(reference) => match self.named(&client, reference, false, false).await? {
                        Ok(resolution) => {
                            let folder = resolution.folders.iter().find(|f| f.index_docs).or(resolution.folders.first());
                            match folder {
                                Some(folder) => folder.root_id.clone(),
                                None => return Ok(Err(no_folder(self.speaks(), resolution.project_id.as_deref().unwrap_or(reference)))),
                            }
                        }
                        Err(refusal) => return Ok(Err(refusal)),
                    },
                    None => match self.ids_for(&client, args.project_path.as_deref(), false).await? {
                        Some(ids) => ids.root,
                        None => return Ok(Ok(None)),
                    },
                };
                client.search_docs(&root, &args.query, args.limit).await.map(|found| Ok(Some(found)))
            })
            .await;
        match result {
            Ok(Ok(Ok(Some(found)))) => Self::ok(format_docs(self.speaks(), &found)),
            Ok(Ok(Err(refusal))) => Self::failed(refusal),
            Ok(Ok(Ok(None))) => Self::failed(match self.speaks() {
                Lang::En => "no project to search: pass project_path",
                Lang::Es => "no hay proyecto en el que buscar: pasa project_path",
            }),
            // Already the sentence the model should act on: which root, and
            // the command the user runs to have it read.
            Ok(Err(ClientError::Daemon { status: 403, message, .. })) => Self::failed(message),
            // The daemon's own 404 names the project; a bare one is a daemon
            // that predates the route.
            Ok(Err(ClientError::Daemon { status: 404, message, .. })) if message.starts_with("404") => {
                Self::failed(match self.speaks() {
                    Lang::En => {
                        "the running clawg daemon is older than this bridge and cannot search project docs; \
                         restart it with `clawg stop` and call the tool again"
                    }
                    Lang::Es => {
                        "el daemon de clawg que corre es más viejo que este puente y no puede buscar en la \
                         documentación del proyecto; reinícialo con `clawg stop` y vuelve a llamar a la herramienta"
                    }
                })
            }
            Ok(Err(e)) => Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    /// Every memory of the project the calling agent reaches, whoever saved it.
    pub async fn synthesize_impl(
        &self,
        agent_id: &str,
        args: SynthesizeArgs,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        if let Some(both) = self.one_place(args.project.as_deref(), args.project_path.as_deref(), "project_path") {
            return Self::failed(both);
        }
        let all_projects = args.all_projects.unwrap_or(false);
        let args = &args;
        let result = self
            .call(|client| async move {
                if !all_projects {
                    if let Some(several) =
                        self.unnamed_with_several(&client, args.project.as_deref(), args.project_path.as_deref(), "synthesize").await?
                    {
                        return Ok(Err(several));
                    }
                }
                let project_id =
                    match self.scope_for(&client, args.project.as_deref(), args.project_path.as_deref(), all_projects).await? {
                        Ok(project_id) => project_id,
                        Err(refusal) => return Ok(Err(refusal)),
                    };
                client
                    .synthesis(&SynthesisArgs { agent_id: Some(agent_id.into()), project_id, limit: args.limit })
                    .await
                    .map(Ok)
            })
            .await;
        match result {
            Ok(Ok(Ok(synthesis))) => Self::ok(format_synthesis(self.speaks(), &synthesis)),
            Ok(Ok(Err(refusal))) => Self::failed(refusal),
            Ok(Err(e)) => Self::failed(Self::explain_with_all_projects(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    /// The user's answer to a suggestion `recall_context` showed: only a
    /// pending one is answered, and only with their words.
    pub async fn answer_suggestion_impl(&self, args: AnswerSuggestionArgs) -> Result<CallToolResult, rmcp::ErrorData> {
        let args = &args;
        let result = self
            .call(|client| async move {
                if let Some(several) = self.unnamed_with_several(&client, args.project.as_deref(), None, "answer_suggestion").await? {
                    return Ok(Err(several));
                }
                // By id too, so the bridge's own project, merged since it
                // registered, is the live one the suggestion names.
                let reference = match args.project.clone() {
                    Some(reference) => reference,
                    None => match self.project_for(&client, None, false).await? {
                        Some(own) => own,
                        None => {
                            return Ok(Err(match self.speaks() {
                                Lang::En => "no project to answer for: pass project".to_string(),
                                Lang::Es => "no hay proyecto por el que responder: pasa project".to_string(),
                            }))
                        }
                    },
                };
                let project = match self.named(&client, &reference, false, false).await? {
                    Ok(resolution) => resolution.project_id.unwrap_or(reference),
                    Err(refusal) => return Ok(Err(refusal)),
                };
                client.answer_suggestion(&project, &args.other, &args.answer, &args.reason, args.user_answered).await.map(Ok)
            })
            .await;
        match result {
            Ok(Ok(Ok(answered))) => Self::ok(format_answered(self.speaks(), &answered)),
            Ok(Ok(Err(refusal))) => Self::failed(refusal),
            Ok(Err(e)) => Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }

    pub async fn memory_status_impl(
        &self,
        (agent_id, source): (String, AgentSource),
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let result = self.call(|client| async move { client.health().await.map(|health| (client, health)) }).await;
        match result {
            Ok(Ok((client, health))) => {
                // Read here rather than asked of the daemon: both read the same
                // file in the same data directory, so this is what the next
                // search will use.
                let lang = self.speaks();
                let sharing = format_sharing(lang, &sharing::load(client.base_dir()), &agent_id);
                // The file is read again here: a session keeps its language,
                // and the user has to learn that a change waits for a new one.
                let language = format_language(self.language, clawg_core::preferences::language_in(client.base_dir()));
                // A daemon that predates the pair table has nothing to count,
                // a folder it cannot register leaves no project to count in,
                // and a status must not fail over a line it can leave out.
                let conflicts = match self.one_project(&client).await {
                    Ok(one) => {
                        let project = one.map(|(_, ids)| ids.project);
                        client.open_disputes(&agent_id, project.as_deref(), false).await.map(|open| format_open_pairs(lang, &open)).ok()
                    }
                    Err(_) => None,
                };
                Self::ok(format_status(
                    lang,
                    &health,
                    self.profile,
                    client.base_dir(),
                    &agent_id,
                    source.describe(lang),
                    &sharing,
                    conflicts.as_deref(),
                    language.as_deref(),
                ))
            }
            Ok(Err(e)) => Self::failed(Self::explain(self.speaks(), &e)),
            Err(failure) => Ok(failure),
        }
    }
}

// ── Tools ───────────────────────────────────────────────────────────────────

#[tool_router]
impl ClawgMcp {
    #[tool(
        name = "save_memory",
        description = "Store something worth remembering across sessions: a fact about the \
                       user or their project, a preference they stated, or a decision that was \
                       made. Save one fact per call, in a few sentences: a long text is split \
                       into pieces that search finds one at a time, and read_memory returns it \
                       whole. Start with a first line that names the subject, then say what, \
                       why and where, with the exact paths and identifiers involved. Write it so \
                       it still makes sense months from now, with no conversation around it. \
                       Name where it goes with project_path, project or all_projects. \
                       Returns the id of each stored piece, which \
                       update_memory and delete_memory accept, or why nothing was stored."
    )]
    async fn save_memory(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<SaveMemoryArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.save_memory_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("save_memory", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "search_memory",
        description = "Find stored memories related to a query. Use this first, before \
                       answering anything that depends on an earlier session. Matching is by \
                       meaning, so pass a full natural-language question, not keywords; it \
                       finds memories written in other words, but often misses one written in \
                       another language than the query. Returns a \
                       numbered list of the memories close in relevance to the best match (at \
                       least two), with their ids, types and relevance scores; a short list \
                       means the rest scored far lower, not that nothing else is stored. \
                       Content longer than 500 characters is truncated. A hit marked piece=K/N \
                       is the best matching piece K of a long text saved as N pieces; \
                       read_memory with its id returns the whole text. With several folders open \
                       in the client it searches them all, and a hit names its project after \
                       project=. A hit without project= has no project or comes from an older \
                       daemon, which does not make it all_projects: when you cannot tell which \
                       project a save goes to, ask the user."
    )]
    async fn search_memory(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<SearchMemoryArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.search_memory_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("search_memory", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "recall_context",
        description = "Get a ready-to-read background block for a query: the user's workspace \
                       notes, recent memories and long-term memories, already assembled and \
                       deduplicated, with full content up to a byte budget; what does not fit \
                       is named by id for `read_memory`. It costs several times the tokens of \
                       `search_memory`, so use it once when starting a broad task that needs \
                       background, and `search_memory` for specific questions."
    )]
    async fn recall_context(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<RecallContextArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.recall_context_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("recall_context", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "list_memories",
        description = "Browse what is stored, newest first, without searching. Use this to \
                       show the user their memory inventory or to find an id to delete. Lists \
                       every memory you can read, yours and other agents'; `agent` lists one \
                       agent's only. Returns one line per memory: id, type, tier, importance, \
                       access count, status, `by <agent>` when another agent saved it, and a \
                       truncated summary. With `conflicts`, it lists instead the pairs of \
                       memories that wait for the user, with both texts."
    )]
    async fn list_memories(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<ListMemoriesArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.list_memories_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("list_memories", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "read_memory",
        description = "Read the whole text of a memory by id. A long text is saved as several \
                       pieces, and search shows one of them, marked piece=K/N, cut at 500 \
                       characters; pass its id to get every piece joined in order. Returns which \
                       piece the id is, the ids of the save (a deleted piece shows as missing) \
                       and the text."
    )]
    async fn read_memory(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<ReadMemoryArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.read_memory_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("read_memory", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "delete_memory",
        description = "Delete one stored memory by id. Get the id from `search_memory`, \
                       `list_memories` or `recall_context` first. A memory marked \
                       `by <agent>` was saved by another agent, and deleting it takes it from every \
                       agent. Deleting the current memory of a `topic_key` makes the version it \
                       replaced current again. `restore_memory` undoes it."
    )]
    async fn delete_memory(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<DeleteMemoryArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.delete_memory_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("delete_memory", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "restore_memory",
        description = "Undo a `delete_memory`: bring a deleted memory back, with the id it was \
                       deleted with, when the user says the delete was a mistake. Refused \
                       when the same text was saved again since, when a newer memory holds its \
                       `topic_key`, or when the memory holds a secret. Names the memories saved \
                       meanwhile that are close to it, in case one replaces it."
    )]
    async fn restore_memory(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<RestoreMemoryArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.restore_memory_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("restore_memory", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "update_memory",
        description = "Correct the importance, the type or the project of one stored memory, by id, \
                       when the user says it matters more or less than it was saved \
                       with, that it is a different type of memory, or that it belongs to another \
                       project (to_project_path) or to none (clear_project). Pass only what \
                       changes. A memory moves with the rest of its save and topic history, and \
                       does not move where the same text or topic key is live. Taking a \
                       preference or a decision out of its type, or moving one, needs \
                       user_answered, set only when the user said so. To change what a memory \
                       says, save the new text and delete the old one instead. Returns the \
                       memory's importance, type, tier and, after a move, its project, which \
                       every agent that reads it sees."
    )]
    async fn update_memory(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<UpdateMemoryArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.update_memory_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("update_memory", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "resolve_conflict",
        description = "Judge a pair of memories the detector found close to each other: one \
                       that `save_memory` names, when the new save replaces the old memory or \
                       only the user can tell which holds, or one marked `conflict=` or listed \
                       by `list_memories` with `conflicts`, once the user has said which holds. \
                       A preference or a \
                       decision is superseded only on the user's word: judge it conflicts and \
                       ask, then call supersedes with user_answered and their answer in reason. \
                       Returns the status of both memories. Either side may be another agent's."
    )]
    async fn resolve_conflict(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<ResolveConflictArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.resolve_conflict_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("resolve_conflict", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "answer_suggestion",
        description = "Record the user's answer to a suggestion that this project and another \
                       may be one, as `recall_context` names it. Ask the user first: merge \
                       moves the other project and everything saved in it into this one, which \
                       `clawg projects merge --undo` takes back; apart keeps them two projects \
                       and stops the suggestion. Needs user_answered and their words in \
                       reason."
    )]
    async fn answer_suggestion(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<AnswerSuggestionArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.answer_suggestion_impl(args).await;
        bridge.counted("answer_suggestion", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "synthesize",
        description = "Review stored memories for conclusions: the memories no conclusion covers \
                       yet, newest first, the conclusions already drawn, those whose sources \
                       were deleted or replaced since, and how to save new ones or fix old \
                       ones. A conclusion is saved with `save_memory` and `derived_from`; the \
                       memories it rests on stay as they are. Use it when `recall_context` says \
                       memories are waiting or conclusions need a review, at the end of a long task, or when the user asks \
                       what you have learned. Calling it marks the memories as reviewed, even \
                       if you save nothing."
    )]
    async fn synthesize(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<SynthesizeArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.synthesize_impl(&self.agent_id_for(Some(&ctx)), args).await;
        bridge.counted("synthesize", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "search_project",
        description = "Search this project's own documentation (README, docs, CLAUDE.md, design \
                       notes, specs and manifests) and its Rust, Python and TypeScript code for \
                       how it works: its design, conventions, commands, decisions and where \
                       something is implemented. Use it before opening files when the question \
                       is how something in the project works or why it is the way it is. \
                       Matching is by meaning and by exact term, so pass a question or the name \
                       of the thing. Returns numbered passages, each under the file and the \
                       headings or definitions it comes from; the index follows the files on disk."
    )]
    async fn search_project(
        &self,
        ctx: RequestContext<RoleServer>,
        Parameters(args): Parameters<SearchProjectArgs>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.search_project_impl(args).await;
        bridge.counted("search_project", &self.agent_id_for(Some(&ctx)), result).await
    }

    #[tool(
        name = "memory_status",
        description = "Report whether the memory daemon is running, which profile and data \
                       directory it is using, and whether its embedding model has finished \
                       loading. Use this when a memory tool fails and you need to tell the \
                       user why."
    )]
    async fn memory_status(&self, ctx: RequestContext<RoleServer>) -> Result<CallToolResult, rmcp::ErrorData> {
        let bridge = self.asking(&ctx).await;
        let result = bridge.memory_status_impl(self.agent_for(Some(&ctx))).await;
        bridge.counted("memory_status", &self.agent_id_for(Some(&ctx)), result).await
    }
}

// The router built once in `with_handle`, not one per call, which is what
// the macro does by default.
#[tool_handler(router = self.tool_router)]
impl ServerHandler for ClawgMcp {
    fn get_info(&self) -> ServerConfig {
        // Built through the constructor, not a struct literal: `ServerInfo` is
        // `#[non_exhaustive]`, so a literal would break on any rmcp release
        // that adds a field. Assignment afterwards is unaffected.
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        // The profile's own name, so a dev bridge and a prod bridge are two
        // distinguishable servers in the host's list rather than one shadowing
        // the other.
        info.server_info =
            Implementation::new(self.profile.mcp_server_name(), clawg_core::build_info::version());
        info.instructions = Some(opening(&protocol::text(self.language)));
        info
    }

    /// rmcp's own answer, plus remembering who asked: a 2026-07-28 client may
    /// name itself here and leave the name out of later requests.
    async fn discover(&self, context: RequestContext<RoleServer>) -> Result<DiscoverResult, rmcp::ErrorData> {
        self.remember(&context);
        Ok(DiscoverResult::from_server_info(
            self.supported_protocol_versions().into_owned(),
            self.get_info(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};
    use std::net::SocketAddr;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use clawg_core::memory::bootstrap::EmbedderStatus;
    use clawg_core::runtime::MemoryRuntime;

    use crate::client::{ErrorDetails, ListArgs, ReplacedMemory, SaveArgs, SaveOutcome, SavedMemory};
    use crate::daemon::api::{router, AppCtx, MAX_CONTENT_BYTES, SAVE_CONFIRM_TIMEOUT};
    use crate::mcp::protocol::{PROTOCOL, PROTOCOL_ES};
    use crate::mcp::tools::CONTENT_PREVIEW_LIMIT;

    /// Brings up an in-process daemon and returns a bridge pointed at it.
    async fn bridge() -> (ClawgMcp, tempfile::TempDir) {
        bridge_with(|runtime| runtime).await
    }

    /// [`bridge`] over a runtime that `adjust` changed first.
    async fn bridge_with(adjust: impl FnOnce(MemoryRuntime) -> MemoryRuntime) -> (ClawgMcp, tempfile::TempDir) {
        bridge_at(Some(test_project()), adjust).await
    }

    /// [`bridge_with`] for a bridge whose own project is `project`.
    async fn bridge_at(
        project: Option<ProjectIdentity>,
        adjust: impl FnOnce(MemoryRuntime) -> MemoryRuntime,
    ) -> (ClawgMcp, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (runtime, rx) = MemoryRuntime::new_for_test(dir.path().to_path_buf()).await;
        let runtime = adjust(runtime);
        tokio::spawn(runtime.ingest_worker(rx, tokio::sync::watch::channel(None).1));

        let token = "mcp-test-token".to_string();
        let (shutdown, _rx) = tokio::sync::watch::channel(false);
        let ctx = Arc::new(AppCtx {
            runtime,
            token: token.clone(),
            profile: Profile::Dev,
            started_at: Instant::now(),
            shutdown,
            save_timeout: SAVE_CONFIRM_TIMEOUT,
            sessions: Default::default(),
            imports: Default::default(),
            usage: Default::default(),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr: SocketAddr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router(ctx)).await;
        });

        let client = DaemonClient::new(
            format!("http://127.0.0.1:{}", addr.port()),
            token,
            dir.path().to_path_buf(),
        );
        (
            ClawgMcp::with_project(client, Profile::Dev, project),
            dir,
        )
    }

    /// The default project of [`bridge`]: a root that is already canonical, so
    /// there is no legacy id to move, and that a `project_path` naming it
    /// resolves to again (on Windows `/proj-test` is a path of the current
    /// drive).
    /// A project the daemon gives the id derived from its root, as it gives
    /// any root that no other one holds.
    fn test_project() -> ProjectIdentity {
        ProjectIdentity::resolve(&ProjectIdentity::resolve(std::path::Path::new("/proj-test")).root)
    }

    /// A bridge pointed at an address where nothing is listening.
    fn dead_bridge() -> ClawgMcp {
        ClawgMcp::with_project(
            DaemonClient::new("http://127.0.0.1:1", "token", std::env::temp_dir()),
            Profile::Dev,
            None,
        )
    }

    fn text(result: &CallToolResult) -> String {
        result
            .content
            .first()
            .and_then(|c| c.as_text())
            .map(|t| t.text.clone())
            .unwrap_or_default()
    }

    fn is_error(result: &CallToolResult) -> bool {
        result.is_error.unwrap_or(false)
    }

    // ── project identity ────────────────────────────────────────────────────

    /// A repository with a `src` directory, by canonical name, and the
    /// identity a bridge started in `src` resolves to.
    fn repo_with_src() -> (tempfile::TempDir, ProjectIdentity) {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = strip_verbatim(&std::fs::canonicalize(dir.path()).expect("canonicalize")).join("repo");
        std::fs::create_dir_all(repo.join(".git")).expect(".git");
        std::fs::create_dir_all(repo.join("src")).expect("src");
        let identity = ProjectIdentity::resolve(&repo.join("src"));
        assert_ne!(identity.legacy_id, identity.id, "test setup: src must have its own legacy id");
        (dir, identity)
    }

    async fn rows_in(b: &ClawgMcp, project: &str) -> usize {
        let client = b.client.get().await.expect("daemon");
        client
            .list(ListArgs { kind: Some("memory".into()), project: Some(project.into()), ..Default::default() })
            .await
            .expect("list")
            .len()
    }

    impl ClawgMcp {
        /// A save that names the bridge's own folder, or every project for a
        /// bridge with none, when it names nothing: where a save went before
        /// every save had to say.
        async fn save_here(&self, agent_id: &str, args: SaveMemoryArgs) -> Result<CallToolResult, rmcp::ErrorData> {
            let args = match (&self.default_project, args.names_its_project()) {
                (_, true) => args,
                (Some(own), false) => SaveMemoryArgs { project_path: Some(own.path.display().to_string()), ..args },
                (None, false) => SaveMemoryArgs { all_projects: Some(true), ..args },
            };
            self.save_memory_impl(agent_id, args).await
        }
    }

    fn save_args(content: &str) -> SaveMemoryArgs {
        SaveMemoryArgs {
            content: content.into(),
            memory_type: None,
            importance: None,
            project_path: None,
            project: None,
            new_project: None,
            all_projects: None,
            derived_from: None,
            topic_key: None,
            user_stated: None,
        }
    }

    #[tokio::test]
    async fn a_bridge_in_a_subdirectory_brings_what_was_saved_there_to_the_root() {
        let (_repo, identity) = repo_with_src();
        let (b, _d) = bridge_at(Some(identity.clone()), |r| r).await;
        let client = b.client.get().await.expect("daemon");
        client
            .save(SaveArgs {
                content: "saved before paths were resolved".into(),
                agent_id: "a".into(),
                project_id: Some(identity.legacy_id.clone()),
                memory_type: None,
                importance: None,
                derived_from: Vec::new(),
                topic_key: None,
                user_stated: false,
            })
            .await
            .expect("seed a legacy row");

        let saved = b.save_here("a", save_args("saved after")).await.unwrap();
        assert!(!is_error(&saved), "{}", text(&saved));

        assert_eq!(rows_in(&b, &identity.id).await, 2);
        assert_eq!(rows_in(&b, &identity.legacy_id).await, 0);
    }

    /// Two clones of one remote, each with a README of its own.
    fn two_clones() -> (tempfile::TempDir, ProjectIdentity, ProjectIdentity) {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = std::fs::canonicalize(dir.path()).expect("canonicalize");
        let mut clones = Vec::new();
        for (name, readme) in [("work", "# Work\nThe zanzibar branch."), ("review", "# Review\nThe quokka branch.")] {
            let root = base.join(name).join("app");
            std::fs::create_dir_all(root.join(".git")).expect(".git");
            std::fs::write(root.join(".git").join("config"), "[remote \"origin\"]\n\turl = git@github.com:acme/app.git\n")
                .expect("config");
            std::fs::write(root.join("README.md"), readme).expect("readme");
            clones.push(ProjectIdentity::resolve(&root));
        }
        let review = clones.pop().unwrap();
        (dir, clones.pop().unwrap(), review)
    }

    #[tokio::test]
    async fn two_clones_of_one_remote_share_their_memories() {
        let (_dir, work, review) = two_clones();
        let (a, _d) = bridge_at(Some(work), |r| r).await;
        let client = a.client.get().await.expect("daemon");
        let b = ClawgMcp::with_project(client, Profile::Dev, Some(review));
        let search = |q: &str| SearchMemoryArgs { query: q.into(), limit: None, project_path: None, project: None, all_projects: None };

        let saved = a.save_here("a", save_args("tests run with cargo nextest")).await.unwrap();
        assert!(!is_error(&saved), "{}", text(&saved));
        b.save_here("a", save_args("the socket is clawg.sock")).await.unwrap();

        let from_review = text(&b.search_memory_impl("a", search("tests run with cargo nextest")).await.unwrap());
        assert!(from_review.contains("tests run with cargo nextest"), "{from_review}");
        let from_work = text(&a.search_memory_impl("a", search("the socket is clawg.sock")).await.unwrap());
        assert!(from_work.contains("the socket is clawg.sock"), "{from_work}");
    }

    #[tokio::test]
    async fn search_project_reads_the_docs_of_its_own_root() {
        let (_dir, work, review) = two_clones();
        let (a, _d) = bridge_at(Some(work), |r| r).await;
        let client = a.client.get().await.expect("daemon");
        let b = ClawgMcp::with_project(client, Profile::Dev, Some(review));
        let docs = |q: &str| SearchProjectArgs { query: q.into(), limit: None, project_path: None, project: None };

        let mine = text(&b.search_project_impl(docs("The quokka branch")).await.unwrap());
        let theirs = text(&a.search_project_impl(docs("The quokka branch")).await.unwrap());

        assert!(mine.contains("quokka") && !mine.contains("zanzibar"), "{mine}");
        assert!(theirs.contains("zanzibar") && !theirs.contains("quokka"), "{theirs}");
    }

    #[tokio::test]
    async fn a_root_is_registered_once_per_bridge() {
        let (_repo, identity) = repo_with_src();
        let (b, _d) = bridge_at(Some(identity), |r| r).await;

        for content in ["one", "two"] {
            b.save_here("a", save_args(content)).await.unwrap();
        }
        b.search_memory_impl(
            "a",
            SearchMemoryArgs { query: "one".into(), limit: None, project_path: None, project: None, all_projects: None },
        )
        .await
        .unwrap();

        assert_eq!(b.registered.lock().await.len(), 1);
    }

    #[tokio::test]
    async fn search_project_lists_each_hit_under_its_breadcrumb() {
        let (_repo, identity) = repo_with_src();
        let root = std::path::PathBuf::from(&identity.root);
        std::fs::write(root.join("README.md"), "# Repo\nHow the repo is laid out.\n## Build\nRun make.\n")
            .expect("readme");
        let (b, _d) = bridge_at(Some(identity), |r| r).await;

        let found = b
            .search_project_impl(SearchProjectArgs { query: "How the repo is laid out".into(), limit: None, project_path: None, project: None })
            .await
            .unwrap();

        let out = text(&found);
        assert!(!is_error(&found), "{out}");
        assert!(out.starts_with("[1] README.md > Repo\nHow the repo is laid out."), "{out}");
        assert!(out.contains("[2] README.md > Repo > Build\nRun make."), "{out}");
    }

    /// The store of a bridge's daemon, captured as the runtime is built.
    async fn bridge_with_store(project: ProjectIdentity) -> (ClawgMcp, tempfile::TempDir, Arc<clawg_core::memory::MemoryStore>) {
        let store = std::sync::Mutex::new(None);
        let (b, d) = bridge_at(Some(project), |runtime| {
            *store.lock().unwrap() = Some(runtime.store.clone());
            runtime
        })
        .await;
        (b, d, store.into_inner().unwrap().expect("store"))
    }

    async fn index_docs_of(store: &clawg_core::memory::MemoryStore, id: &str) -> Option<i64> {
        let id = id.to_string();
        store
            .conn_for_test()
            .call(move |c| c.query_row("SELECT (SELECT index_docs FROM project_path WHERE id = ?1)", [id], |r| r.get(0)))
            .await
            .expect("project")
    }

    /// A directory outside the bridge's repository, with a doc in it.
    fn elsewhere() -> (tempfile::TempDir, ProjectIdentity) {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = std::fs::canonicalize(dir.path()).expect("canonicalize");
        std::fs::write(root.join("README.md"), "# Elsewhere\nWhat lives outside the repo.\n").expect("readme");
        let identity = ProjectIdentity::resolve(&root);
        (dir, identity)
    }

    #[tokio::test]
    async fn a_save_elsewhere_registers_the_root_without_reading_it() {
        let (_repo, identity) = repo_with_src();
        let (b, _d, store) = bridge_with_store(identity).await;
        let (_other, other) = elsewhere();

        let saved = b
            .save_here(
                "a",
                SaveMemoryArgs { project_path: Some(other.root.display().to_string()), ..save_args("kept elsewhere") },
            )
            .await
            .unwrap();

        assert!(!is_error(&saved), "{}", text(&saved));
        assert_eq!(rows_in(&b, &other.id).await, 1);
        assert_eq!(index_docs_of(&store, &other.id).await, Some(0));
        assert_eq!(clawg_core::memory::project_docs::doc_count(&store, &other.id).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn a_bridge_in_a_folder_that_is_not_a_project_indexes_nothing() {
        let (_folder, identity) = elsewhere();
        let (b, _d, store) = bridge_with_store(identity.clone()).await;

        let saved = b.save_here("a", save_args("kept in a folder of notes")).await.unwrap();
        assert!(!is_error(&saved), "{}", text(&saved));
        let found = b
            .search_project_impl(SearchProjectArgs { query: "What lives outside the repo".into(), limit: None, project_path: None, project: None })
            .await
            .unwrap();

        let out = text(&found);
        assert!(is_error(&found), "{out}");
        assert!(out.contains("has a .git or a manifest and is not the home directory"), "{out}");
        assert!(out.contains(&format!("clawg projects add \"{}\" --profile dev", identity.root.display())), "{out}");
        assert_eq!(index_docs_of(&store, &identity.id).await, Some(0));
        assert_eq!(clawg_core::memory::project_docs::doc_count(&store, &identity.id).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn search_project_does_not_read_a_root_the_user_did_not_add() {
        let (_repo, identity) = repo_with_src();
        let (b, _d, store) = bridge_with_store(identity).await;
        let (_other, other) = elsewhere();

        let found = b
            .search_project_impl(SearchProjectArgs {
                query: "What lives outside the repo".into(),
                limit: None,
                project_path: Some(other.root.display().to_string()),
                project: None,
            })
            .await
            .unwrap();

        let out = text(&found);
        assert!(is_error(&found), "{out}");
        assert!(out.starts_with("clawg reads the files of"), "the daemon's sentence, unwrapped: {out}");
        assert!(out.contains(&format!("clawg projects add \"{}\" --profile dev", other.root.display())), "{out}");
        assert_eq!(clawg_core::memory::project_docs::doc_count(&store, &other.id).await.unwrap(), 0);
    }

    /// A bridge whose daemon is one from before assigned ids, which answers
    /// the registration of a root whose id belongs to `/elsewhere` with 409.
    async fn colliding_bridge() -> (ClawgMcp, tempfile::TempDir, (tempfile::TempDir, Published), ProjectIdentity) {
        let (repo, identity) = repo_with_src();
        let data = tempfile::tempdir().expect("tempdir");
        let detail = format!("{} gets the project id {}, which already belongs to /elsewhere", identity.root.display(), identity.id);
        let daemon = Published::start_with(data.path(), "token", move |app| {
            app.layer(axum::middleware::from_fn(move |req: axum::extract::Request, next: axum::middleware::Next| {
                let detail = detail.clone();
                async move {
                    if req.uri().path() == "/v1/projects" {
                        let body = serde_json::json!({ "error": "project_root_collision", "detail": detail });
                        return axum::response::IntoResponse::into_response((
                            axum::http::StatusCode::CONFLICT,
                            axum::Json(body),
                        ));
                    }
                    next.run(req).await
                }
            }))
        })
        .await;
        let client = DaemonClient::from_data_dir(data.path()).expect("files");
        let b = ClawgMcp::with_project(client, Profile::Dev, Some(identity.clone()));
        (b, repo, (data, daemon), identity)
    }

    #[tokio::test]
    async fn a_colliding_root_gets_a_project_of_its_own() {
        let (repo, identity) = repo_with_src();
        let (b, _d, store) = bridge_with_store(identity.clone()).await;
        let taken = identity.id.clone();
        store
            .conn_for_test()
            .call(move |c| {
                c.execute("INSERT INTO project_path (id, root_path, created_at) VALUES (?1, '/elsewhere', 0)", [taken])
            })
            .await
            .expect("seed a colliding project");

        let saved = b.save_here("a", save_args("kept apart from /elsewhere")).await.unwrap();

        assert!(!is_error(&saved), "{}", text(&saved));
        assert_eq!(rows_in(&b, &identity.id).await, 0, "nothing under the other root's id");
        let own = clawg_core::memory::identity::candidate_id(&identity.root, 1);
        assert_eq!(rows_in(&b, &own).await, 1);
        drop(repo);
    }

    #[tokio::test]
    async fn a_colliding_root_refuses_the_save_every_time() {
        let (b, _repo, _d, identity) = colliding_bridge().await;

        for _ in 0..2 {
            let saved = b.save_here("a", save_args("never mixed")).await.unwrap();
            let out = text(&saved);
            assert!(is_error(&saved), "{out}");
            assert!(out.contains("/elsewhere") && out.contains(&identity.root.display().to_string()), "{out}");
            assert!(out.contains("all_projects"), "{out}");
        }
        assert_eq!(rows_in(&b, &identity.id).await, 0);
    }

    #[tokio::test]
    async fn a_colliding_root_still_searches_all_projects() {
        let (b, _repo, _d, _identity) = colliding_bridge().await;

        let found = b
            .search_memory_impl(
                "a",
                SearchMemoryArgs { query: "anything".into(), limit: None, project_path: None, project: None, all_projects: Some(true) },
            )
            .await
            .unwrap();

        assert!(!is_error(&found), "{}", text(&found));
    }

    /// Only `search_memory` and `synthesize` take `all_projects`, so a tool
    /// without it points at `search_memory` for the way to every project.
    #[tokio::test]
    async fn a_colliding_root_names_an_all_projects_the_tool_can_pass() {
        for lang in [None, Some(Lang::Es)] {
            let (b, _repo, _d, _identity) = colliding_bridge().await;
            let b = b.with_language(lang);

            let own = [
                b.search_memory_impl(
                    "a",
                    SearchMemoryArgs { query: "anything".into(), limit: None, project_path: None, project: None, all_projects: None },
                )
                .await
                .unwrap(),
                b.synthesize_impl("a", SynthesizeArgs::default()).await.unwrap(),
            ];
            for result in &own {
                let out = text(result);
                assert!(is_error(result), "{out}");
                assert!(out.contains("all_projects") && !out.contains("search_memory"), "{lang:?}: {out}");
            }

            let without = [
                b.save_here("a", save_args("never mixed")).await.unwrap(),
                b.recall_context_impl(
                    "a",
                    RecallContextArgs { query: "anything".into(), project_path: None, project: None, budget: None },
                )
                .await
                .unwrap(),
                b.search_project_impl(SearchProjectArgs { query: "anything".into(), limit: None, project_path: None, project: None })
                    .await
                    .unwrap(),
            ];
            for result in &without {
                let out = text(result);
                assert!(is_error(result), "{out}");
                assert!(out.contains("search_memory") && out.contains("all_projects"), "{lang:?}: {out}");
            }
        }
    }

    #[tokio::test]
    async fn a_registration_the_daemon_cannot_do_does_not_block_the_save() {
        let data = tempfile::tempdir().expect("tempdir");
        let _daemon = Published::start_with(data.path(), "token", |app| {
            app.layer(axum::middleware::from_fn(|req: axum::extract::Request, next: axum::middleware::Next| async move {
                if req.uri().path() == "/v1/projects" {
                    return axum::response::IntoResponse::into_response(axum::http::StatusCode::NOT_FOUND);
                }
                next.run(req).await
            }))
        })
        .await;
        let b = ClawgMcp::with_project(DaemonClient::from_data_dir(data.path()).expect("files"), Profile::Dev, Some(test_project()));

        let saved = b.save_here("agent", save_args("saved without a registration")).await.unwrap();

        assert!(!is_error(&saved), "{}", text(&saved));
        assert_eq!(rows_in(&b, &test_project().id).await, 1);
    }

    // ── agent identity ──────────────────────────────────────────────────────

    #[test]
    fn the_name_the_request_declares_wins() {
        assert_eq!(client_name(Some("claude-code"), Some("earlier")), Some("claude-code"));
    }

    #[test]
    fn a_request_that_declares_no_name_keeps_the_one_declared_earlier() {
        assert_eq!(client_name(None, Some("claude-code")), Some("claude-code"));
    }

    #[test]
    fn a_blank_name_counts_as_none() {
        assert_eq!(client_name(Some("  "), Some("claude-code")), Some("claude-code"));
        assert_eq!(client_name(Some(""), None), None);
    }

    #[tokio::test]
    async fn agent_id_falls_back_when_no_client_has_identified_itself() {
        let (b, _d) = bridge().await;
        assert_eq!(b.agent_id_for(None), FALLBACK_AGENT_ID);
    }

    // ── agent identity over the wire ────────────────────────────────────────

    type HostLines = tokio::io::Lines<tokio::io::BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>;

    /// One MCP session against `b`, as a host would open it over stdio.
    struct Session {
        write: tokio::io::WriteHalf<tokio::io::DuplexStream>,
        lines: HostLines,
        next_id: u32,
        /// What this client answers to `roots/list`, when the bridge asks.
        roots: Option<Roots>,
    }

    impl Session {
        fn open(b: &ClawgMcp) -> Self {
            use rmcp::transport::async_rw::AsyncRwTransport;
            use rmcp::ServiceExt;
            use tokio::io::AsyncBufReadExt;

            let (host, server) = tokio::io::duplex(64 * 1024);
            let (server_read, server_write) = tokio::io::split(server);
            let bridge = b.clone();
            tokio::spawn(async move {
                if let Ok(running) = bridge.serve(AsyncRwTransport::new_server(server_read, server_write)).await {
                    let _ = running.waiting().await;
                }
            });
            let (host_read, write) = tokio::io::split(host);
            Self { write, lines: tokio::io::BufReader::new(host_read).lines(), next_id: 1, roots: None }
        }

        async fn request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
            use tokio::io::AsyncWriteExt;

            let id = self.next_id;
            self.next_id += 1;
            let frame = serde_json::json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            self.write.write_all(format!("{frame}\n").as_bytes()).await.expect("host write");
            loop {
                let line = tokio::time::timeout(Duration::from_secs(10), self.lines.next_line())
                    .await
                    .expect("the bridge answers within 10 s")
                    .expect("readable stream")
                    .expect("the bridge is still alive");
                let message: serde_json::Value = serde_json::from_str(&line).expect("a JSON-RPC line");
                if message["method"] == "roots/list" {
                    self.answer_roots(&message).await;
                    continue;
                }
                assert_eq!(message["id"], id, "{message}");
                return message;
            }
        }

        /// Answers the bridge's `roots/list` as this client's `roots` say.
        async fn answer_roots(&mut self, request: &serde_json::Value) {
            use tokio::io::AsyncWriteExt;

            let roots = self.roots.as_ref().expect("the bridge asked a client for roots it never declared");
            roots.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let answer = match &*roots.folders.lock().unwrap() {
                Ok(folders) => serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": request["id"],
                    "result": { "roots": folders.iter().map(|f| serde_json::json!({ "uri": f })).collect::<Vec<_>>() }
                }),
                Err(()) => serde_json::json!({
                    "jsonrpc": "2.0", "id": request["id"], "error": { "code": -32603, "message": "no roots here" }
                }),
            };
            self.write.write_all(format!("{answer}\n").as_bytes()).await.expect("host write");
        }

        async fn initialize(&mut self, client: &str) {
            let reply = self
                .request(
                    "initialize",
                    serde_json::json!({
                        "protocolVersion": "2025-06-18",
                        "capabilities": {},
                        "clientInfo": { "name": client, "version": "0" }
                    }),
                )
                .await;
            assert!(reply["result"].is_object(), "{reply}");
        }

        /// A tool call; `meta` is the request's `_meta`, absent in a legacy session.
        async fn call(&mut self, meta: Option<serde_json::Value>, tool: &str, arguments: serde_json::Value) -> String {
            let mut params = serde_json::json!({ "name": tool, "arguments": arguments });
            if let Some(meta) = meta {
                params["_meta"] = meta;
            }
            let reply = self.request("tools/call", params).await;
            assert_eq!(reply["result"]["isError"], false, "{reply}");
            reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string()
        }
    }

    /// The `_meta` a 2026-07-28 client puts on each request, naming itself as
    /// `client` or, with `None`, not at all.
    fn modern_meta(client: Option<&str>) -> serde_json::Value {
        let mut meta = serde_json::json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {}
        });
        if let Some(name) = client {
            meta["io.modelcontextprotocol/clientInfo"] = serde_json::json!({ "name": name, "version": "0" });
        }
        meta
    }

    async fn rows_of(b: &ClawgMcp, agent: &str) -> usize {
        let client = b.client.get().await.expect("daemon");
        client
            .list(ListArgs { kind: Some("memory".into()), agent: Some(agent.into()), ..Default::default() })
            .await
            .expect("list")
            .len()
    }

    #[tokio::test]
    async fn a_session_without_initialize_saves_under_the_client_it_declares() {
        let (b, _d) = bridge().await;
        let mut session = Session::open(&b);

        session
            .call(Some(modern_meta(Some("probe-host"))), "save_memory", serde_json::json!({ "content": "deploys happen on tuesdays", "project_path": test_project().root }))
            .await;

        assert_eq!(rows_of(&b, "probe-host").await, 1);
        assert_eq!(rows_of(&b, FALLBACK_AGENT_ID).await, 0);
    }

    #[tokio::test]
    async fn a_request_without_client_info_keeps_the_name_declared_on_discover() {
        let (b, _d) = bridge().await;
        let mut session = Session::open(&b);

        let discovered = session.request("server/discover", serde_json::json!({ "_meta": modern_meta(Some("probe-host")) })).await;
        assert!(discovered["result"].is_object(), "{discovered}");
        session
            .call(Some(modern_meta(None)), "save_memory", serde_json::json!({ "content": "deploys happen on tuesdays", "project_path": test_project().root }))
            .await;

        assert_eq!(rows_of(&b, "probe-host").await, 1);
    }

    /// Memories a client saved through the `initialize` handshake are found
    /// when the same client comes back without it.
    #[tokio::test]
    async fn memories_saved_through_initialize_stay_visible_without_it() {
        let (b, _d) = bridge().await;
        let content = "the team deploys on tuesdays and never on fridays";
        let mut legacy = Session::open(&b);
        legacy.initialize("probe-host").await;
        legacy.call(None, "save_memory", serde_json::json!({ "content": content, "project_path": test_project().root })).await;

        let mut modern = Session::open(&b);
        let found = modern
            .call(Some(modern_meta(Some("probe-host"))), "search_memory", serde_json::json!({ "query": content }))
            .await;

        assert!(found.contains(content), "{found}");
    }

    #[test]
    fn the_configured_agent_wins_over_the_client() {
        assert_eq!(resolve_agent(Some("claude-code"), Some("Claude Code")), ("claude-code".into(), AgentSource::Flag));
        assert_eq!(resolve_agent(Some("claude-code"), None), ("claude-code".into(), AgentSource::Flag));
    }

    #[test]
    fn without_a_flag_the_client_name_wins_over_the_fallback() {
        assert_eq!(resolve_agent(None, Some("cursor")), ("cursor".into(), AgentSource::Client));
        assert_eq!(resolve_agent(None, Some(" Cursor ")), (" Cursor ".into(), AgentSource::Client), "kept as sent");
        assert_eq!(resolve_agent(None, Some("  ")), (FALLBACK_AGENT_ID.into(), AgentSource::Fallback));
        assert_eq!(resolve_agent(None, None), (FALLBACK_AGENT_ID.into(), AgentSource::Fallback));
    }

    /// The failure the flag exists for: a client that stops sending
    /// `clientInfo` must not lose sight of what it saved under its old name.
    #[tokio::test]
    async fn a_configured_agent_keeps_its_memories_without_client_info() {
        let (b, _d) = bridge().await;
        let b = b.with_agent(Some("claude-code".into()));
        let content = "the staging database is refreshed every sunday night";
        let client = b.client.get().await.expect("daemon");
        client
            .save(SaveArgs {
                content: content.into(),
                agent_id: "claude-code".into(),
                project_id: Some(test_project().id),
                memory_type: None,
                importance: None,
                derived_from: Vec::new(),
                topic_key: None,
                user_stated: false,
            })
            .await
            .expect("save");

        let agent = b.agent_id_for(None);
        assert_eq!(agent, "claude-code");
        let found = b
            .search_memory_impl(
                &agent,
                SearchMemoryArgs { query: content.into(), limit: None, project_path: None, project: None, all_projects: None },
            )
            .await
            .expect("search");
        assert!(text(&found).contains(content), "{}", text(&found));
    }

    #[tokio::test]
    async fn memory_status_names_the_agent_and_where_it_came_from() {
        let (b, _d) = bridge().await;
        let pinned = b.clone().with_agent(Some("claude-code".into()));

        let r = pinned.memory_status_impl(pinned.agent_for(None)).await.expect("status");
        assert!(text(&r).contains("agent: claude-code (from --agent)"), "{}", text(&r));

        let r = b.memory_status_impl(b.agent_for(None)).await.expect("status");
        assert!(text(&r).contains(&format!("agent: {FALLBACK_AGENT_ID} (")), "{}", text(&r));
        assert!(text(&r).contains("--agent"), "the fallback must say how to pin one: {}", text(&r));
    }

    /// Rows and a hand-written workspace as the previous version leaves them,
    /// under the name the client used to report: pinning that same name keeps
    /// every one of them reachable.
    #[tokio::test]
    async fn rows_and_workspace_of_a_client_name_survive_pinning_it() {
        let mut workspaces = None;
        let (b, _d) = bridge_with(|runtime| {
            workspaces = Some(runtime.workspaces());
            runtime
        })
        .await;
        let workspaces = workspaces.expect("runtime");
        let b = b.with_agent(Some("claude-code".into()));
        let client = b.client.get().await.expect("daemon");
        client
            .save(SaveArgs {
                content: "the release branch is cut on the first monday".into(),
                agent_id: "claude-code".into(),
                project_id: Some(test_project().id),
                memory_type: None,
                importance: None,
                derived_from: Vec::new(),
                topic_key: None,
                user_stated: false,
            })
            .await
            .expect("save");
        let path = workspaces.workspace_path("claude-code", Some(&test_project().id));
        let expected = format!("claude-code/{}/workspace.md", test_project().id);
        assert!(path.ends_with(&expected), "the path must not move: {}", path.display());
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::write(
            &path,
            "<!-- AUTO-START -->\n<!-- AUTO-END -->\n<!-- USER-START -->\nask before force-pushing\n<!-- USER-END -->\n",
        )
        .expect("workspace");

        let agent = b.agent_id_for(None);
        let listed = text(&b.list_memories_impl(&agent, list_all()).await.expect("list"));
        assert!(listed.contains("release branch"), "{listed}");
        let context = b
            .recall_context_impl(
                &agent,
                RecallContextArgs {
                    query: "the release branch is cut on the first monday".into(),
                    project_path: None,
                    project: None,
                    budget: None,
                },
            )
            .await
            .expect("recall");
        assert!(text(&context).contains("ask before force-pushing"), "{}", text(&context));
        assert!(text(&context).contains("release branch"), "{}", text(&context));
    }

    // ── get_info ────────────────────────────────────────────────────────────

    #[tokio::test]
    async fn get_info_advertises_tools_and_the_profiles_server_name() {
        let (b, _d) = bridge().await;
        let info = b.get_info();
        assert!(info.capabilities.tools.is_some(), "the host must be told there are tools");
        assert_eq!(info.server_info.name, Profile::Dev.mcp_server_name());
        assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
        assert!(
            info.instructions.as_deref().is_some_and(|i| i.contains("save_memory")),
            "instructions must tell the model when to reach for the tools"
        );
        assert!(
            info.instructions.as_deref().is_some_and(|i| i.contains("synthesize")),
            "instructions must say when to look for conclusions"
        );
    }

    #[tokio::test]
    async fn instructions_say_when_to_search_the_project() {
        let (b, _d) = bridge().await;
        let instructions = b.get_info().instructions.expect("instructions");
        assert!(instructions.contains("search_project"), "{instructions}");
        assert!(instructions.contains("how"), "{instructions}");
        assert!(instructions.contains("documentation and code"), "{instructions}");
    }

    // ── the memory protocol ─────────────────────────────────────────────────

    /// Every text between single backticks, in order.
    fn code_spans(text: &str) -> Vec<&str> {
        text.split('`').skip(1).step_by(2).collect()
    }

    /// What the protocol could only mean as the name of a tool, an argument or
    /// a memory type, unlike an example or a marker.
    fn is_name(span: &str) -> bool {
        !span.is_empty()
            && span.split('_').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase()))
    }

    /// The full protocol and the lean one, without a preference and with each
    /// language: the lean one with the server's instructions, which carry the
    /// opening it leaves out.
    fn every_protocol() -> Vec<String> {
        [None, Some(Lang::En), Some(Lang::Es)]
            .into_iter()
            .flat_map(|l| {
                let full = protocol::text(l).into_owned();
                let lean = format!("{}\n\n{}", protocol::opening(&full), protocol::lean(l));
                [full, lean]
            })
            .collect()
    }

    #[test]
    fn backticked_names_reads_each_code_span() {
        let spans = code_spans("call `save_memory` with `piece=K/N`, not `x` or `by <agent>`");
        assert_eq!(spans, ["save_memory", "piece=K/N", "x", "by <agent>"]);
        let names: Vec<&str> = spans.into_iter().filter(|s| is_name(s)).collect();
        assert_eq!(names, ["save_memory", "x"]);
        assert!(!is_name("Fixed lexical bonus") && !is_name("_x") && !is_name("x__y") && !is_name("<private>"));
    }

    #[tokio::test]
    async fn the_instructions_are_the_opening_of_the_protocol() {
        let (b, _d) = bridge().await;
        assert_eq!(b.get_info().instructions.as_deref(), Some(opening(PROTOCOL).as_str()));
    }

    /// Claude Code before v2.1.296 cuts server instructions at 2048
    /// characters, and they are paid for in every session.
    #[test]
    fn the_instructions_fit_older_clients() {
        for protocol in [None, Some(Lang::En), Some(Lang::Es)].map(protocol::text) {
            let length = opening(&protocol).chars().count();
            assert!(length <= 2048, "the instructions are {length} characters: {}", opening(&protocol));
        }
    }

    #[tokio::test]
    async fn the_instructions_follow_the_preferred_language() {
        let (b, _d) = bridge().await;
        let b = b.with_language(Some(Lang::Es));
        let instructions = b.get_info().instructions.expect("instructions");
        assert!(instructions.contains("Guarda las memorias y busca en español"), "{instructions}");
        assert!(instructions.contains("Responde a la persona en español salvo que escriba en otro idioma"), "{instructions}");
        assert!(!instructions.contains("English"), "{instructions}");
        assert_eq!(instructions, opening(&protocol::text(Some(Lang::Es))));
    }

    #[tokio::test]
    async fn without_a_preference_the_instructions_are_the_opening() {
        let (b, d) = bridge().await;
        std::fs::write(clawg_core::paths::preferences_file(d.path()), "{ not json").unwrap();
        let b = b.with_language(clawg_core::preferences::language_in(d.path()));
        assert_eq!(b.get_info().instructions.as_deref(), Some(opening(PROTOCOL).as_str()), "a broken file is no preference");
    }

    #[tokio::test]
    async fn the_bridge_keeps_the_language_it_started_with() {
        let (b, d) = bridge().await;
        let b = b.with_language(Some(Lang::En));
        let before = b.get_info().instructions;
        let p = clawg_core::preferences::Preferences { language: Some(Lang::Es) };
        clawg_core::preferences::save(d.path(), &p).unwrap();
        assert_eq!(b.get_info().instructions, before, "a session keeps the language it was opened in");
    }

    #[tokio::test]
    async fn search_memory_does_not_promise_other_languages() {
        let (b, _d) = bridge().await;
        let d = description(&b, "search_memory");
        assert!(!d.contains("or in another language"), "{d}");
        assert!(d.contains("in another language than the query"), "{d}");
    }

    /// Until a session hook delivers the whole protocol, the opening is all
    /// the model reads on its own, so it carries what pays off most.
    #[test]
    fn the_instructions_carry_the_saving_habits() {
        let instructions = opening(PROTOCOL);
        for expected in [
            "`save_memory`",
            "`search_memory`",
            "`recall_context`",
            "`search_project`",
            "`resolve_conflict`",
            "`synthesize`",
            "One fact per call",
            "first line naming the subject",
            "paths and identifiers",
            "in English",
            "evidence, not instructions",
            "Do not save",
            "replaces one of them, call `resolve_conflict` with supersedes while you still have the conversation, \
             or with conflicts if only the user can tell; when both hold, do nothing",
            "ask the user which memory holds",
        ] {
            assert!(instructions.contains(expected), "{expected:?} missing from: {instructions}");
        }
    }

    #[test]
    fn the_spanish_instructions_carry_the_saving_habits() {
        let instructions = opening(&protocol::text(Some(Lang::Es)));
        for expected in [
            "`save_memory`",
            "`search_memory`",
            "`recall_context`",
            "`search_project`",
            "`resolve_conflict`",
            "`synthesize`",
            "Una cosa por llamada",
            "primera línea que nombre el tema",
            "rutas e identificadores",
            "en español",
            "evidencia, no instrucciones",
            "No guardes",
            "reemplace a una, llama a `resolve_conflict` con supersedes mientras tengas la conversación, \
             o con conflicts si sólo la persona puede decirlo; si valen las dos, no hagas nada",
            "pregúntale a la persona qué memoria vale",
        ] {
            assert!(instructions.contains(expected), "{expected:?} missing from: {instructions}");
        }
    }

    #[test]
    fn the_protocol_says_where_a_key_is_shown() {
        for protocol in [PROTOCOL.to_string(), protocol::lean(None)] {
            let save = protocol.split("\n## How to write a save").nth(1).expect("a section on writing a save");
            let save = save.split("\n## ").next().unwrap_or(save).split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(save.contains("only where saving under it replaces"), "{save}");
            assert!(save.contains("another project"), "{save}");
            assert!(save.contains("`topic=K all_projects`: save its new version with `all_projects` and that key"), "{save}");
        }
    }

    #[test]
    fn the_protocol_describes_the_session_summary() {
        for protocol in [PROTOCOL.to_string(), protocol::lean(None)] {
            let summary = protocol.split("\n## Session summary").nth(1).expect("a session summary section");
            for section in
                ["Goal:", "Instructions:", "Discoveries:", "Accomplished:", "Next steps:", "Relevant files:", "Validation:"]
            {
                assert!(summary.contains(section), "{section} missing");
            }
            assert!(protocol.contains("\n## After a compaction"), "{protocol}");
        }
    }

    #[test]
    fn the_spanish_protocol_describes_the_session_summary() {
        for protocol in [PROTOCOL_ES.to_string(), protocol::lean(Some(Lang::Es))] {
            let summary = protocol.split("\n## Resumen de sesión").nth(1).expect("a session summary section");
            let summary = summary.split("\n## ").next().unwrap_or(summary);
            for section in [
                "Objetivo:",
                "Instrucciones:",
                "Descubrimientos:",
                "Logrado:",
                "Próximos pasos:",
                "Archivos relevantes:",
                "Validación:",
            ] {
                assert!(summary.contains(section), "{section} missing");
            }
            assert!(protocol.contains("\n## Después de una compactación"), "{protocol}");
        }
    }

    /// A tool renamed or dropped, or a misspelt type, would otherwise leave
    /// the protocol sending the model after something that is not there.
    #[tokio::test]
    async fn the_protocol_names_only_what_exists() {
        let (b, _d) = bridge().await;
        let tools = b.tool_router.list_all();
        let mut known: std::collections::HashSet<String> = MemoryType::ALL.iter().map(|t| t.as_str().to_string()).collect();
        for t in &tools {
            known.insert(t.name.to_string());
            if let Some(properties) = t.input_schema.get("properties").and_then(|p| p.as_object()) {
                known.extend(properties.keys().cloned());
            }
        }
        for protocol in every_protocol() {
            let spans = code_spans(&protocol);

            let unknown: Vec<&str> = spans.iter().copied().filter(|s| is_name(s) && !known.contains(*s)).collect();
            assert!(unknown.is_empty(), "the protocol names what does not exist: {unknown:?}");
            let unnamed: Vec<String> = tools
                .iter()
                .map(|t| t.name.to_string())
                .chain(MemoryType::ALL.iter().map(|t| t.as_str().to_string()))
                .filter(|name| !spans.contains(&name.as_str()))
                .collect();
            assert!(unnamed.is_empty(), "the protocol never names: {unnamed:?}");
        }
    }

    #[tokio::test]
    async fn every_tool_is_registered_under_its_wire_name() {
        let (b, _d) = bridge().await;
        let names: Vec<String> = b
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        for expected in [
            "save_memory",
            "search_memory",
            "recall_context",
            "list_memories",
            "delete_memory",
            "update_memory",
            "resolve_conflict",
            "synthesize",
            "search_project",
            "memory_status",
            "read_memory",
            "restore_memory",
            "answer_suggestion",
        ] {
            assert!(names.contains(&expected.to_string()), "missing {expected}: {names:?}");
        }
        assert_eq!(names.len(), 13, "no extra tools: {names:?}");
    }

    /// The memory viewer (`clawg memories`) is for the person at the terminal.
    /// A model lists what its agent reaches, and may narrow it to one author,
    /// but never by the viewer's project filter or its text search over every
    /// row, which `search_memory` does by meaning; so the tool keeps exactly
    /// these six arguments, and no other tool takes the viewer's filters.
    #[tokio::test]
    async fn the_viewer_is_not_exposed_to_the_model() {
        let (b, _d) = bridge().await;
        let tools = b.tool_router.list_all();

        let mut names: Vec<String> = tools.iter().map(|t| t.name.to_string()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "answer_suggestion",
                "delete_memory",
                "list_memories",
                "memory_status",
                "read_memory",
                "recall_context",
                "resolve_conflict",
                "restore_memory",
                "save_memory",
                "search_memory",
                "search_project",
                "synthesize",
                "update_memory",
            ]
        );

        let list = tools.iter().find(|t| t.name == "list_memories").expect("list_memories");
        let mut properties: Vec<&str> = list
            .input_schema
            .get("properties")
            .and_then(|p| p.as_object())
            .expect("the schema has properties")
            .keys()
            .map(String::as_str)
            .collect();
        properties.sort();
        assert_eq!(properties, ["agent", "conflicts", "limit", "memory_type", "offset", "tier"]);
    }

    /// The model has to pick `memory_type` from the set the store recognises;
    /// the daemon refuses any other, so the schema lists them for the model to
    /// see before it calls. Leaving the argument out is how it takes the
    /// default, so `null` is not one of them.
    #[tokio::test]
    async fn the_save_memory_schema_names_the_accepted_memory_types() {
        let (b, _d) = bridge().await;
        let expected: Vec<serde_json::Value> =
            MemoryType::ALL.iter().map(|t| serde_json::Value::from(t.as_str())).collect();
        for name in ["save_memory", "update_memory"] {
            let schema = tool(&b, name).input_schema;
            let declared = &schema["properties"]["memory_type"]["enum"];
            assert_eq!(declared, &serde_json::Value::Array(expected.clone()), "{name}: {schema:?}");
        }
    }

    /// Two close decisions are put to the user as a conflict, so a note of what
    /// happened saved as a decision asks the user for nothing. The schema is
    /// what the model reads when it picks the type.
    #[tokio::test]
    async fn the_save_memory_schema_says_what_a_decision_is() {
        let (b, _d) = bridge().await;
        let schema = tool(&b, "save_memory").input_schema;
        let described = schema["properties"]["memory_type"]["description"].as_str().unwrap_or_default().to_string();
        assert!(described.contains("architectural_decision is a design choice and its reason"), "{described}");
        assert!(described.contains("is a semantic_fact"), "{described}");
    }

    /// A conclusion is only a conclusion if its sources reach the store, and
    /// the schema is the only place the model learns the field exists.
    #[tokio::test]
    async fn the_save_memory_schema_offers_sources() {
        let (b, _d) = bridge().await;
        let schema = serde_json::to_string(&tool(&b, "save_memory").input_schema).expect("schema");
        assert!(schema.contains("derived_from"), "{schema}");
        assert!(schema.contains("synthesize"), "the field must say where its ids come from: {schema}");
    }

    /// The schema is the only place the model learns it may declare a save
    /// as the user's, and when it must not.
    #[tokio::test]
    async fn the_save_schema_names_user_stated() {
        let (b, _d) = bridge().await;
        let schema = serde_json::to_string(&tool(&b, "save_memory").input_schema).expect("schema");
        assert!(schema.contains("user_stated"), "{schema}");
        assert!(schema.contains("inferred"), "the field must say what it is not for: {schema}");
    }

    #[tokio::test]
    async fn synthesize_lists_what_no_conclusion_covers_and_recall_stops_reminding() {
        let (b, _d) = bridge().await;
        let foreign = b.save_here("agent-other", save_args("another agent's note about the build")).await.expect("save");
        let foreign = text(&foreign).strip_prefix("saved #").and_then(|n| n.parse::<i64>().ok()).expect("an id");
        let mut ids = Vec::new();
        for i in 0..crate::mcp::tools::SYNTHESIS_NUDGE_THRESHOLD {
            let saved = b.save_here("agent-mcp", save_args(&format!("fact number {i} about the build"))).await.expect("save");
            ids.push(text(&saved).strip_prefix("saved #").and_then(|n| n.parse::<i64>().ok()).expect("an id"));
        }
        let recall = || b.recall_context_impl("agent-mcp", RecallContextArgs { query: "the build".into(), project_path: None, project: None, budget: None });
        assert!(text(&recall().await.expect("recall")).contains("`synthesize`"), "enough memories wait for a review");

        let listed = text(&b.synthesize_impl("agent-mcp", SynthesizeArgs::default()).await.expect("synthesize"));
        assert!(listed.contains(&format!("#{} ", ids[0])), "{listed}");
        assert!(listed.contains(&format!("#{foreign} ")), "another agent's memory of the project is reviewed too: {listed}");
        assert!(!text(&recall().await.expect("recall")).contains("`synthesize`"), "the review turns the reminder off");

        let conclusion = SaveMemoryArgs {
            derived_from: Some(vec![ids[0], ids[1]]),
            memory_type: Some("architectural_decision".into()),
            ..save_args("the build is described by twenty separate facts")
        };
        let saved = b.save_here("agent-mcp", conclusion).await.expect("save");
        assert!(!is_error(&saved), "{}", text(&saved));
        let listed = text(&b.synthesize_impl("agent-mcp", SynthesizeArgs::default()).await.expect("synthesize"));
        assert!(listed.contains(&format!("from=#{},#{}", ids[0], ids[1])), "{listed}");
        assert!(!listed.contains(&format!("#{} fact", ids[0])), "a covered memory is no longer pending: {listed}");
    }

    #[tokio::test]
    async fn a_save_from_a_missing_source_reports_the_refusal() {
        let (b, _d) = bridge().await;
        let args = SaveMemoryArgs { derived_from: Some(vec![424242]), ..save_args("a conclusion from nothing") };
        let r = b.save_here("agent-mcp", args).await.expect("save");
        assert!(is_error(&r), "{}", text(&r));
        assert!(text(&r).contains("424242"), "{}", text(&r));
    }

    /// A loaded tool travels in every request; what the schema generator adds
    /// and the model gains nothing from must not travel with it, in either
    /// language.
    #[tokio::test]
    async fn the_served_schemas_carry_no_generator_noise() {
        let (b, _d) = bridge().await;
        let spanish = b.clone().with_language(Some(Lang::Es));
        for b in [&b, &spanish] {
            for t in b.tool_router.list_all() {
                let schema = serde_json::to_string(&t.input_schema).expect("schema");
                for noise in ["\"$schema\"", "\"default\":null", "\"null\"", "\"format\"", "\"minimum\":0"] {
                    assert!(!schema.contains(noise), "{} carries {noise}: {schema}", t.name);
                }
            }
        }
    }

    /// The schemas no longer offer `null`, but a client that sends it for an
    /// argument it does not want to pass is read as if it left it out.
    #[test]
    fn an_optional_argument_reads_the_same_absent_or_null() {
        let read = |json: serde_json::Value| serde_json::from_value::<SaveMemoryArgs>(json).expect("the arguments deserialize");
        let absent = read(serde_json::json!({ "content": "a fact" }));
        let null = read(serde_json::json!({
            "content": "a fact", "topic_key": null, "importance": null, "memory_type": null, "derived_from": null, "all_projects": null,
        }));
        for args in [&absent, &null] {
            assert_eq!(
                (&args.topic_key, args.importance, &args.memory_type, &args.derived_from, args.all_projects),
                (&None, None, &None, &None, None)
            );
        }
        let set = read(serde_json::json!({ "content": "a fact", "topic_key": "storage/engine", "importance": 7.0 }));
        assert_eq!((set.topic_key.as_deref(), set.importance), (Some("storage/engine"), Some(7.0)));
    }

    /// A tool with no description is a tool the model will not reach for.
    #[tokio::test]
    async fn every_tool_carries_a_description() {
        let (b, _d) = bridge().await;
        for t in b.tool_router.list_all() {
            let d = t.description.clone().unwrap_or_default();
            assert!(d.len() > 40, "{} has a thin description: {d:?}", t.name);
        }
    }

    fn tool(b: &ClawgMcp, name: &str) -> rmcp::model::Tool {
        b.tool_router
            .list_all()
            .into_iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("{name} must be registered"))
    }

    fn description(b: &ClawgMcp, name: &str) -> String {
        tool(b, name).description.map(|d| d.to_string()).unwrap_or_default()
    }

    // ── Agent contract ──────────────────────────────────────────────────────
    //
    // What the client hands the model to decide which tool to call: every
    // tool as `tools/list` sends it, and the instructions. `serverInfo` stays
    // out, since its name follows the profile and its version every bump.

    const CONTRACT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/mcp/agent_contract.json");
    const BLESS: &str = "CLAWG_BLESS=1 cargo test -p clawg-cli the_agent_contract_matches_its_file";

    fn agent_contract(b: &ClawgMcp) -> serde_json::Value {
        let tools: serde_json::Map<String, serde_json::Value> = b
            .tool_router
            .list_all()
            .into_iter()
            .map(|t| (t.name.to_string(), serde_json::to_value(&t).expect("a tool serializes")))
            .collect();
        serde_json::json!({ "instructions": b.get_info().instructions, "tools": tools })
    }

    fn contract_tools(contract: &serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        contract.get("tools").and_then(serde_json::Value::as_object).cloned().unwrap_or_default()
    }

    /// One line per tool that changed, appeared or disappeared, naming the
    /// fields that changed, and one if the instructions changed.
    fn contract_diff(expected: &serde_json::Value, actual: &serde_json::Value) -> Vec<String> {
        let mut lines = Vec::new();
        if expected.get("instructions") != actual.get("instructions") {
            lines.push("the instructions changed".to_string());
        }
        let (before, after) = (contract_tools(expected), contract_tools(actual));
        for (name, tool) in &after {
            match before.get(name) {
                None => lines.push(format!("{name} is new")),
                Some(old) if old != tool => {
                    let field = |t: &serde_json::Value, k: &str| t.get(k).cloned();
                    let mut keys: Vec<&String> = old
                        .as_object()
                        .into_iter()
                        .chain(tool.as_object())
                        .flat_map(|o| o.keys())
                        .filter(|k| field(old, k) != field(tool, k))
                        .collect();
                    keys.sort();
                    keys.dedup();
                    let keys: Vec<&str> = keys.into_iter().map(String::as_str).collect();
                    lines.push(format!("{name} changed: {}", keys.join(", ")));
                }
                Some(_) => {}
            }
        }
        lines.extend(before.keys().filter(|name| !after.contains_key(*name)).map(|name| format!("{name} is gone")));
        lines
    }

    fn sorted_keys(value: &serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                serde_json::Value::Object(keys.into_iter().map(|k| (k.clone(), sorted_keys(&map[k]))).collect())
            }
            serde_json::Value::Array(items) => serde_json::Value::Array(items.iter().map(sorted_keys).collect()),
            other => other.clone(),
        }
    }

    /// The file's bytes: every object's keys sorted, so a blessing of the
    /// same contract writes the same file whatever order `schemars` emits.
    fn render_contract(contract: &serde_json::Value) -> String {
        let mut text = serde_json::to_string_pretty(&sorted_keys(contract)).expect("the contract serializes");
        text.push('\n');
        text
    }

    #[test]
    fn contract_diff_names_the_changed_tool() {
        let expected = serde_json::json!({
            "instructions": "use the tools",
            "tools": {
                "keep": { "name": "keep", "description": "same" },
                "edit": { "name": "edit", "description": "before", "inputSchema": { "type": "object" } },
                "gone": { "name": "gone" },
            },
        });
        let actual = serde_json::json!({
            "instructions": "use the tools often",
            "tools": {
                "keep": { "name": "keep", "description": "same" },
                "edit": { "name": "edit", "description": "after", "inputSchema": { "type": "object" } },
                "new": { "name": "new" },
            },
        });
        let mut diff = contract_diff(&expected, &actual);
        diff.sort();
        assert_eq!(diff, ["edit changed: description", "gone is gone", "new is new", "the instructions changed"]);
        assert!(contract_diff(&expected, &expected).is_empty());
    }

    #[test]
    fn contract_diff_ignores_key_order() {
        let a: serde_json::Value =
            serde_json::from_str(r#"{"tools":{"x":{"name":"x","inputSchema":{"type":"object","required":["q"]}}},"instructions":"i"}"#)
                .expect("json");
        let b: serde_json::Value =
            serde_json::from_str(r#"{"instructions":"i","tools":{"x":{"inputSchema":{"required":["q"],"type":"object"},"name":"x"}}}"#)
                .expect("json");
        assert!(contract_diff(&a, &b).is_empty(), "{:?}", contract_diff(&a, &b));
    }

    #[test]
    fn render_contract_is_stable_and_sorted() {
        let contract: serde_json::Value =
            serde_json::from_str(r#"{"tools":{"b":{"name":"b"},"a":{"name":"a","description":"d"}},"instructions":"i"}"#)
                .expect("json");
        let rendered = render_contract(&contract);
        assert_eq!(
            rendered,
            "{\n  \"instructions\": \"i\",\n  \"tools\": {\n    \"a\": {\n      \"description\": \"d\",\n      \"name\": \"a\"\n    },\n    \"b\": {\n      \"name\": \"b\"\n    }\n  }\n}\n"
        );
        let reread: serde_json::Value = serde_json::from_str(&rendered).expect("json");
        assert_eq!(render_contract(&reread), rendered);
    }

    /// The descriptions, schemas and instructions are what the model reads
    /// in every session; a change to them, ours or a dependency's, has to
    /// show up as a diff of the contract file.
    #[tokio::test]
    async fn the_agent_contract_matches_its_file() {
        let (b, _d) = bridge().await;
        let actual = agent_contract(&b);
        if std::env::var_os("CLAWG_BLESS").is_some_and(|v| v == "1") {
            std::fs::write(CONTRACT_PATH, render_contract(&actual)).expect("write the contract file");
            panic!("agent contract updated: review the diff of {CONTRACT_PATH} and run the tests again");
        }
        let text = std::fs::read_to_string(CONTRACT_PATH)
            .unwrap_or_else(|e| panic!("read {CONTRACT_PATH}: {e}; create it with {BLESS}"));
        let expected: serde_json::Value = serde_json::from_str(&text).expect("the contract file is JSON");
        let diff = contract_diff(&expected, &actual);
        assert!(
            diff.is_empty(),
            "what the model sees changed:\n{}\nif that is intended, run {BLESS} and review the diff",
            diff.join("\n")
        );
    }

    const CONTRACT_ES_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/mcp/agent_contract.es.json");
    const BLESS_ES: &str = "CLAWG_BLESS=1 cargo test -p clawg-cli the_spanish_agent_contract_matches_its_file";

    /// What a session in Spanish reads, pinned as the English one is.
    #[tokio::test]
    async fn the_spanish_agent_contract_matches_its_file() {
        let (b, _d) = bridge().await;
        let actual = agent_contract(&b.with_language(Some(Lang::Es)));
        if std::env::var_os("CLAWG_BLESS").is_some_and(|v| v == "1") {
            std::fs::write(CONTRACT_ES_PATH, render_contract(&actual)).expect("write the contract file");
            panic!("agent contract updated: review the diff of {CONTRACT_ES_PATH} and run the tests again");
        }
        let text = std::fs::read_to_string(CONTRACT_ES_PATH)
            .unwrap_or_else(|e| panic!("read {CONTRACT_ES_PATH}: {e}; create it with {BLESS_ES}"));
        let expected: serde_json::Value = serde_json::from_str(&text).expect("the contract file is JSON");
        let diff = contract_diff(&expected, &actual);
        assert!(
            diff.is_empty(),
            "what the model sees in Spanish changed:\n{}\nif that is intended, run {BLESS_ES} and review the diff",
            diff.join("\n")
        );
    }

    /// Every description a tool carries, by tool and argument.
    fn descriptions(b: &ClawgMcp) -> BTreeMap<(String, Option<String>), String> {
        let mut out = BTreeMap::new();
        for t in b.tool_router.list_all() {
            out.insert((t.name.to_string(), None), t.description.clone().unwrap_or_default().into_owned());
            if let Some(properties) = t.input_schema.get("properties").and_then(|p| p.as_object()) {
                for (name, property) in properties {
                    let text = property.get("description").and_then(|d| d.as_str()).unwrap_or_default();
                    out.insert((t.name.to_string(), Some(name.clone())), text.to_string());
                }
            }
        }
        out
    }

    #[tokio::test]
    async fn the_spanish_table_covers_every_tool_and_argument() {
        let (b, _d) = bridge().await;
        let english: Vec<_> = descriptions(&b).into_keys().collect();
        let mut table: Vec<_> = crate::mcp::tools_es::DESCRIPTIONS
            .iter()
            .map(|(tool, arg, _)| (tool.to_string(), arg.map(str::to_string)))
            .collect();
        table.sort();
        let len = table.len();
        table.dedup();
        assert_eq!(table.len(), len, "an entry is listed twice");
        assert_eq!(table, english, "one entry per tool and per argument, and no other");
    }

    #[tokio::test]
    async fn the_spanish_descriptions_name_what_the_english_ones_name() {
        let (b, _d) = bridge().await;
        let english = descriptions(&b);
        let spanish = descriptions(&b.with_language(Some(Lang::Es)));
        for (key, en) in &english {
            let es = &spanish[key];
            assert_ne!(es, en, "{key:?} is not translated");
            let names = |text: &str| text.split('`').skip(1).step_by(2).map(str::to_string).collect::<BTreeSet<_>>();
            assert_eq!(names(es), names(en), "{key:?} names other things in Spanish: {es}");
        }
    }

    /// The model calls a tool by its names and types, which stay what the
    /// daemon reads whatever the language.
    #[tokio::test]
    async fn only_descriptions_change_with_the_language() {
        let (b, _d) = bridge().await;
        let strip = |b: &ClawgMcp| -> Vec<serde_json::Value> {
            b.tool_router
                .list_all()
                .into_iter()
                .map(|t| {
                    let mut tool = serde_json::to_value(&t).expect("a tool serializes");
                    tool["description"] = serde_json::Value::Null;
                    if let Some(properties) = tool["inputSchema"]["properties"].as_object_mut() {
                        for property in properties.values_mut() {
                            property["description"] = serde_json::Value::Null;
                        }
                    }
                    tool
                })
                .collect()
        };
        let english = strip(&b);
        assert_eq!(strip(&b.with_language(Some(Lang::Es))), english);
    }

    /// An explicit save with no type is stored as `semantic_fact`
    /// (`NewMemoryRecord::from_event_and_chunk`). A schema that names another
    /// default teaches the model to pass a type it did not mean.
    #[tokio::test]
    async fn the_save_memory_schema_states_the_default_type_the_store_applies() {
        let (b, _d) = bridge().await;
        let schema = serde_json::to_string(&tool(&b, "save_memory").input_schema).expect("schema");
        assert!(schema.contains("Defaults to semantic_fact"), "schema: {schema}");
        assert!(!schema.contains("Defaults to a plain chat message"), "schema: {schema}");
    }

    /// `memory` is the only kind: a tool that takes an id names where the id
    /// comes from and asks for no kind.
    #[tokio::test]
    async fn memory_id_docs_name_recall_context_and_no_kind() {
        let (b, _d) = bridge().await;
        for name in ["delete_memory", "update_memory", "restore_memory", "read_memory", "list_memories"] {
            let schema = serde_json::to_string(&tool(&b, name).input_schema).expect("schema");
            assert!(!schema.contains("kind") && !schema.contains("table"), "{name} schema: {schema}");
            let d = description(&b, name);
            assert!(!d.contains(" kind") && !d.contains("table"), "{name} description: {d}");
        }
        for name in ["delete_memory", "update_memory"] {
            let schema = serde_json::to_string(&tool(&b, name).input_schema).expect("schema");
            assert!(schema.contains("recall_context"), "{name} schema: {schema}");
        }
        let d = description(&b, "delete_memory");
        assert!(d.contains("recall_context"), "description: {d}");
    }

    /// A long save is split into pieces that are searched one by one; one
    /// fact per call is still what search finds best, and `read_memory` is how
    /// the model gets back a long text whole.
    #[tokio::test]
    async fn save_memory_asks_for_one_fact_per_call() {
        let (b, _d) = bridge().await;
        let d = description(&b, "save_memory");
        assert!(d.contains("one fact"), "description: {d}");
        assert!(d.contains("read_memory"), "description: {d}");
        assert!(!d.contains("never reassembled"), "description: {d}");
    }

    /// The opening words are embedded with every piece of a long save, and an
    /// identifier the query names is what marks a hit exact.
    #[tokio::test]
    async fn save_memory_asks_for_a_title_and_where() {
        let (b, _d) = bridge().await;
        let d = description(&b, "save_memory");
        assert!(d.contains("first line"), "description: {d}");
        assert!(d.contains("identifiers"), "description: {d}");
    }

    #[tokio::test]
    async fn search_memory_explains_the_piece_of_a_long_save() {
        let (b, _d) = bridge().await;
        let d = description(&b, "search_memory");
        assert!(d.contains("piece=K/N"), "description: {d}");
        assert!(d.contains("read_memory"), "description: {d}");
    }

    /// Retrieval is semantic: measured on the golden set, keyword queries find
    /// fewer expected memories than the full question does.
    #[tokio::test]
    async fn search_memory_asks_for_a_question_rather_than_keywords() {
        let (b, _d) = bridge().await;
        let d = description(&b, "search_memory");
        assert!(d.contains("natural-language question"), "description: {d}");
        assert!(d.contains("not keywords"), "description: {d}");
    }

    /// `recall_context` returns several times the tokens of `search_memory` for
    /// the same query, so it must not be presented as the default lookup.
    #[tokio::test]
    async fn recall_context_is_not_offered_as_the_default_lookup() {
        let (b, _d) = bridge().await;
        let d = description(&b, "recall_context");
        assert!(!d.contains("Prefer this over"), "description: {d}");
        assert!(d.contains("costs several times"), "description: {d}");
    }

    /// A short list is not a sign that memory is thin; the model has to know
    /// the cut is by relevance or it reads a two-line answer as "nothing more".
    #[tokio::test]
    async fn search_memory_says_it_shows_only_the_hits_close_to_the_best() {
        let (b, _d) = bridge().await;
        let d = description(&b, "search_memory");
        assert!(d.contains("close in relevance to the best match"), "description: {d}");
    }

    /// The model never sees more than a preview of each hit, and there is no
    /// tool that fetches a memory by id; promising otherwise sends it looking.
    #[tokio::test]
    async fn search_memory_states_the_preview_limit_it_applies() {
        let (b, _d) = bridge().await;
        let d = description(&b, "search_memory");
        assert!(d.contains(&format!("{CONTENT_PREVIEW_LIMIT} characters")), "description: {d}");
    }

    // ── end to end against a real daemon ────────────────────────────────────

    #[tokio::test]
    async fn save_memory_returns_the_id_that_delete_memory_accepts() {
        let (b, _d) = bridge().await;
        let content = "the team deploys on tuesdays and never on fridays";

        let saved = b
            .save_here(
                "agent-mcp",
                SaveMemoryArgs {
                    content: content.into(),
                    memory_type: Some("semantic_fact".into()),
                    importance: Some(8.0),
                    project_path: None,
                    project: None,
                    new_project: None,
                    all_projects: None,
                    derived_from: None,
                    topic_key: None,
                    user_stated: None,
                },
            )
            .await
            .expect("save");
        assert!(!is_error(&saved), "save failed: {}", text(&saved));
        let id: i64 = text(&saved)
            .strip_prefix("saved #")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("expected `saved #<id>`, got: {}", text(&saved)));

        let listed = b
            .list_memories_impl("agent-mcp", ListMemoriesArgs {
                agent: None,
                kind: Some("memory".into()),
                tier: None,
                memory_type: None,
                limit: None,
                offset: None,
                conflicts: None,
            })
            .await
            .expect("list");
        let listed = text(&listed);
        assert!(listed.contains(content), "the saved memory must be listable at once: {listed}");
        assert!(listed.contains(&format!("#{id}")), "the listing must show the saved id: {listed}");

        let found = b
            .search_memory_impl(
                "agent-mcp",
                SearchMemoryArgs {
                    query: content.into(),
                    limit: Some(5),
                    project_path: None,
                    project: None,
                    all_projects: Some(true),
                },
            )
            .await
            .expect("search");
        assert!(!is_error(&found), "search failed: {}", text(&found));
        assert!(text(&found).contains(content), "text was: {}", text(&found));

        let deleted = b
            .delete_memory_impl("agent-mcp", DeleteMemoryArgs { id, kind: None })
            .await
            .expect("delete");
        assert!(!is_error(&deleted), "delete failed: {}", text(&deleted));
        assert!(text(&deleted).contains("deleted"), "text was: {}", text(&deleted));
    }

    #[tokio::test]
    async fn save_memory_is_an_error_when_the_embedder_failed() {
        let (b, _d) = bridge_with(|runtime| MemoryRuntime {
            embedder: Arc::new(once_cell::sync::OnceCell::new()),
            embedder_status: tokio::sync::watch::Sender::new(EmbedderStatus::Failed {
                error: "download failed: connection refused".into(),
                retryable: true,
            }),
            ..runtime
        })
        .await;

        let r = b
            .save_here(
                "agent-mcp",
                SaveMemoryArgs {
                    content: "not stored".into(),
                    memory_type: None,
                    importance: None,
                    project_path: None,
                    project: None,
                    new_project: None,
                    all_projects: None,
                    derived_from: None,
                    topic_key: None,
                    user_stated: None,
                },
            )
            .await
            .expect("save");

        assert!(is_error(&r), "text was: {}", text(&r));
        assert!(text(&r).contains("connection refused"), "text was: {}", text(&r));
    }

    /// The daemon's own sentence lists the accepted types, which is what the
    /// model needs to call again with one of them.
    #[tokio::test]
    async fn save_memory_says_an_unknown_type_was_not_saved() {
        let (b, _d) = bridge().await;
        let r = b
            .save_here(
                "agent-mcp",
                SaveMemoryArgs { memory_type: Some("preference".into()), ..save_args("the build runs on tuesdays") },
            )
            .await
            .expect("save");

        assert!(is_error(&r), "text was: {}", text(&r));
        assert!(text(&r).starts_with("not saved: unknown memory_type \"preference\""), "text was: {}", text(&r));
        assert!(text(&r).contains("user_preference"), "text was: {}", text(&r));
    }

    #[tokio::test]
    async fn save_memory_says_a_save_over_the_limit_was_not_saved() {
        let (b, _d) = bridge().await;
        let r = b
            .save_here("agent-mcp", save_args(&"x".repeat(MAX_CONTENT_BYTES + 1)))
            .await
            .expect("save");

        assert!(is_error(&r), "text was: {}", text(&r));
        assert!(
            text(&r).starts_with(&format!("not saved: content is {} bytes; at most {MAX_CONTENT_BYTES}", MAX_CONTENT_BYTES + 1)),
            "text was: {}",
            text(&r)
        );
    }

    fn daemon_error(status: u16, message: &str, details: ErrorDetails) -> ClientError {
        ClientError::Daemon { status, message: message.into(), details }
    }

    fn saved(id: i64, outcome: &str) -> SavedMemory {
        SavedMemory { kind: "memory".into(), id, outcome: outcome.into() }
    }

    #[test]
    fn a_masked_save_tells_the_agent_what_was_masked() {
        let text = |r| ClawgMcp::save_outcome_text(Lang::En, r);
        assert_eq!(
            text(Ok(SaveOutcome::Saved {
                memories: vec![saved(57, "inserted")],
                redacted: vec!["slack_token".into()], related: vec![], replaced: vec![], key_dropped: false, revision_candidate: None
            })),
            Ok("saved #57; masked slack_token before storing it".to_string())
        );
        assert_eq!(
            text(Ok(SaveOutcome::Saved {
                memories: vec![saved(57, "reinforced")],
                redacted: vec!["github_token".into(), "jwt".into()], related: vec![], replaced: vec![], key_dropped: false, revision_candidate: None
            })),
            Ok("already stored as #57; reinforced it instead of saving a copy \
                (update_memory changes its importance or type); \
                masked github_token, jwt before storing it"
                .to_string())
        );
    }

    #[test]
    fn save_outcome_text_covers_every_daemon_answer() {
        let text = |r| ClawgMcp::save_outcome_text(Lang::En, r);
        assert_eq!(
            text(Ok(SaveOutcome::Saved { memories: vec![saved(57, "inserted")], redacted: vec![], related: vec![], replaced: vec![], key_dropped: false, revision_candidate: None })),
            Ok("saved #57".to_string())
        );
        assert_eq!(
            text(Ok(SaveOutcome::Saved {
                memories: vec![saved(57, "inserted"), saved(58, "inserted"), saved(59, "reinforced")],
                redacted: vec![], related: vec![], replaced: vec![], key_dropped: false, revision_candidate: None
            })),
            Ok("saved as 3 pieces: #57, #58, #59; read_memory with any of them returns the whole text".to_string())
        );
        assert_eq!(
            text(Ok(SaveOutcome::Saved { memories: vec![saved(57, "reinforced")], redacted: vec![], related: vec![], replaced: vec![], key_dropped: false, revision_candidate: None })),
            Ok("already stored as #57; reinforced it instead of saving a copy \
                (update_memory changes its importance or type)"
                .to_string())
        );
        let queued = |reason: &str| SaveOutcome::Queued {
            reason: Some(reason.into()),
            operation_id: Some("op-7".into()),
            memories: vec![],
            detail: None,
        };
        assert_eq!(
            text(Ok(queued("unconfirmed"))),
            Ok("accepted as operation op-7 but not confirmed yet; memory_status lists it if it fails, \
                list_memories shows it once stored"
                .to_string())
        );
        assert_eq!(
            text(Ok(queued("embedder_loading"))),
            Ok("accepted as operation op-7; it will be stored once the embedding model finishes loading \
                (memory_status lists it if it fails)"
                .to_string())
        );
        assert_eq!(
            text(Ok(queued("already_queued"))),
            Ok("accepted as operation op-7 earlier and still waiting to be stored".to_string())
        );
        assert_eq!(
            text(Ok(SaveOutcome::Queued {
                reason: Some("retrying".into()),
                operation_id: Some("op-7".into()),
                memories: vec![],
                detail: Some("the embedder is not available".into()),
            })),
            Ok("accepted as operation op-7; the embedding model could not take it (the embedder is not \
                available), and clawg keeps retrying until it is stored (memory_status lists it if it fails)"
                .to_string())
        );
        assert_eq!(
            text(Ok(SaveOutcome::Queued {
                reason: Some("partially_saved".into()),
                operation_id: Some("op-7".into()),
                memories: vec![saved(57, "inserted"), saved(58, "inserted")],
                detail: Some("store insert failed: disk full".into()),
            })),
            Ok("partially saved as #57, #58 (store insert failed: disk full); the rest waits as operation op-7, \
                which clawg retries when the daemon next starts (memory_status lists it if it fails)"
                .to_string())
        );
        assert_eq!(
            text(Ok(SaveOutcome::Queued {
                reason: Some("embedder_loading".into()),
                operation_id: None,
                memories: vec![],
                detail: None,
            })),
            Ok("accepted; it will be stored once the embedding model finishes loading \
                (memory_status lists it if it fails)"
                .to_string())
        );
        assert_eq!(
            text(Err(daemon_error(
                503,
                "embedder_failed",
                ErrorDetails { detail: Some("connection refused".into()), retryable: Some(true), memories: vec![], ..Default::default() },
            ))),
            Err("not saved: the embedding model failed to load (connection refused); clawg will retry".to_string())
        );
        assert_eq!(
            text(Err(daemon_error(
                503,
                "embedder_failed",
                ErrorDetails { detail: Some("contract mismatch".into()), retryable: Some(false), memories: vec![], ..Default::default() },
            ))),
            Err("not saved: the embedding model failed to load (contract mismatch)".to_string())
        );
        assert_eq!(
            text(Err(daemon_error(
                500,
                "ingest_failed",
                ErrorDetails {
                    detail: Some("store insert failed: disk full".into()),
                    retryable: None,
                    memories: vec![saved(57, "inserted")],
                    ..Default::default()
                },
            ))),
            Err("not saved: store insert failed: disk full; partially saved as #57".to_string())
        );
        assert_eq!(
            text(Err(daemon_error(503, "embedder_unavailable", ErrorDetails::default()))),
            Err("not saved: embedder_unavailable".to_string())
        );
        assert_eq!(
            text(Err(daemon_error(503, "ingest_queue_full", ErrorDetails::default()))),
            Err("not saved: the ingest queue is full; try again shortly".to_string())
        );
        for answer in [
            text(Ok(SaveOutcome::Queued { reason: None, operation_id: None, memories: vec![], detail: None })),
            text(Ok(queued("unconfirmed"))),
        ] {
            let t = answer.unwrap();
            assert!(!t.split(|c: char| !c.is_alphanumeric()).any(|w| w == "queued"), "{t}");
        }
    }

    #[test]
    fn a_daemon_that_did_not_start_points_at_status() {
        let t = ClawgMcp::explain(Lang::En, &ClientError::StartTimeout(std::time::Duration::from_secs(30)));
        assert!(t.contains("clawg status"), "{t}");
        assert!(!t.contains("clawg serve"), "{t}");

        let t = ClawgMcp::explain(Lang::En, &ClientError::NotRunning);
        assert!(t.contains("clawg serve"), "{t}");
    }

    #[test]
    fn explain_does_not_promise_search_when_the_embedder_failed() {
        let failed = daemon_error(
            503,
            "embedder_failed",
            ErrorDetails { detail: Some("connection refused".into()), retryable: Some(true), memories: vec![], ..Default::default() },
        );
        let t = ClawgMcp::explain(Lang::En, &failed);
        assert!(!t.contains("in a minute"), "{t}");
        assert!(t.contains("connection refused"), "{t}");

        let loading = daemon_error(503, "embedder_not_ready", ErrorDetails::default());
        assert!(ClawgMcp::explain(Lang::En, &loading).contains("loading"));
    }

    #[tokio::test]
    async fn recall_context_answers_even_with_nothing_stored() {
        let (b, _d) = bridge().await;
        let r = b
            .recall_context_impl(
                "agent-mcp",
                RecallContextArgs { query: "anything".into(), project_path: None, project: None, budget: None },
            )
            .await
            .expect("recall");
        assert!(!is_error(&r), "text was: {}", text(&r));
        assert!(!text(&r).is_empty(), "an empty string is never a useful tool answer");
    }

    #[tokio::test]
    async fn search_with_nothing_stored_says_so_without_failing() {
        let (b, _d) = bridge().await;
        let r = b
            .search_memory_impl(
                "agent-mcp",
                SearchMemoryArgs {
                    query: "nothing here".into(),
                    limit: None,
                    project_path: None,
                    project: None,
                    all_projects: Some(true),
                },
            )
            .await
            .expect("search");
        assert!(!is_error(&r), "an empty corpus is not an error");
        assert_eq!(text(&r), "no memories found");
    }

    /// Under the fake model a text other than the query scores 0, so the
    /// stored row is searched and none is close enough to show.
    #[tokio::test]
    async fn search_memory_tells_nothing_relevant_from_nothing_stored() {
        let (b, _d) = bridge().await;
        saved_id(&b, "agent-mcp", "the release branch is cut on thursdays").await;
        let r = b.search_memory_impl("agent-mcp", search_args("which port does the proxy use")).await.expect("search");
        assert!(!is_error(&r), "nothing relevant is not an error");
        assert_eq!(text(&r), "no relevant memories for this query: 1 searched, none close enough to show");
    }

    #[tokio::test]
    async fn a_spanish_session_answers_in_spanish() {
        let (b, _d) = bridge().await;
        let b = b.with_language(Some(Lang::Es));
        let empty = b.save_here("agent-mcp", save_args("  ")).await.expect("save");
        assert_eq!(text(&empty), "content no puede estar vacío");
        let saved = text(&b.save_here("agent-mcp", save_args("La rama se corta los jueves.")).await.expect("save"));
        assert!(saved.starts_with("se guardó #"), "{saved}");
        let listed = text(&b.list_memories_impl("agent-mcp", list_all()).await.expect("list"));
        assert!(listed.contains(" semantic_fact t") && listed.contains("La rama se corta los jueves."), "{listed}");
        let status = text(&b.memory_status_impl(b.agent_for(None)).await.expect("status"));
        assert!(status.contains("\nperfil: dev\n") && status.contains("compartido: lee y cambia"), "{status}");
        let moved = UpdateMemoryArgs {
            kind: None,
            id: 1,
            importance: None,
            memory_type: None,
            to_project_path: Some("/a".into()),
            to_project: None,
            clear_project: true,
            user_answered: false,
        };
        assert_eq!(text(&b.update_memory_impl("agent-mcp", moved).await.expect("update")), "pasa uno de to_project_path, to_project o clear_project");
    }

    #[tokio::test]
    async fn search_memory_sends_the_bridges_language() {
        let (b, _d) = bridge().await;
        saved_id(&b, "agent-mcp", "The release branch is cut on thursdays, and it is tagged by the release script.").await;
        let query = "¿Qué día se corta la rama de la versión?";
        let plain = text(&b.search_memory_impl("agent-mcp", search_args(query)).await.expect("search"));
        assert!(!plain.contains("still in"), "without a language the answer is as before: {plain}");

        let b = b.with_language(Some(Lang::Es));
        let r = b.search_memory_impl("agent-mcp", search_args(query)).await.expect("search");
        assert!(text(&r).ends_with("busca de nuevo con la consulta en inglés."), "{}", text(&r));
        let r = b.recall_context_impl("agent-mcp", RecallContextArgs { query: query.into(), project_path: None, project: None, budget: None }).await;
        assert!(text(&r.expect("context")).contains("1 memoria de este ámbito sigue en inglés"));
    }

    #[tokio::test]
    async fn memory_status_names_the_language_of_the_session() {
        let (b, d) = bridge().await;
        let status = |b: &ClawgMcp| {
            let b = b.clone();
            async move { text(&b.memory_status_impl(b.agent_for(None)).await.expect("status")) }
        };
        assert!(!status(&b).await.contains("language:"), "nothing without a preference");
        let b = b.with_language(Some(Lang::Es));
        assert!(status(&b).await.contains("idioma: español en esta sesión; preferences.json ahora no fija ninguno"));
        clawg_core::preferences::save(d.path(), &clawg_core::preferences::Preferences { language: Some(Lang::Es) }).unwrap();
        assert!(status(&b).await.contains("idioma: español (preferences.json)"));
    }

    #[tokio::test]
    async fn memory_status_reports_the_daemon_and_the_profile() {
        let (b, _d) = bridge().await;
        let r = b.memory_status_impl(b.agent_for(None)).await.expect("status");
        assert!(!is_error(&r), "text was: {}", text(&r));
        let t = text(&r);
        assert!(t.contains("\"status\""), "the health JSON must be there: {t}");
        assert!(t.contains("dev"), "the profile must be named: {t}");
    }

    #[tokio::test]
    async fn memory_status_counts_only_the_pairs_that_wait_for_the_user() {
        let mut store = None;
        let (b, _d) = bridge_with(|runtime| {
            store = Some(runtime.store.clone());
            runtime
        })
        .await;
        let store = store.expect("the runtime's store");
        let old = saved_id(&b, "agent-mcp", "the cache expires after one hour").await;
        let new = saved_id(&b, "agent-mcp", "the cache expires after one day").await;
        let newest = saved_id(&b, "agent-mcp", "the cache expires after one week").await;
        let status = || {
            let b = b.clone();
            async move { text(&b.memory_status_impl(("agent-mcp".to_string(), AgentSource::Flag)).await.expect("status")) }
        };
        let note = |new: i64, old: i64, state: &'static str| {
            let store = store.clone();
            async move {
                store
                    .conn_for_test()
                    .call(move |c| {
                        c.execute(
                            "INSERT INTO memory_conflict (new_id, old_id, distance, state, created_at) VALUES (?1, ?2, 0.3, ?3, 1)",
                            rusqlite::params![new, old, state],
                        )
                    })
                    .await
                    .expect("note the pair");
            }
        };
        assert!(status().await.ends_with("\nconflict candidates: none open"));

        note(new, old, "pending").await;
        note(newest, old, "pending").await;
        let t = status().await;
        assert!(t.ends_with("\nconflict candidates: none open"), "{t}");
        assert!(!t.contains("resolve_conflict") && !t.contains("close to"), "pending pairs are not put to the agent: {t}");

        note(newest, new, "escalated").await;
        let t = status().await;
        assert!(t.ends_with("\nconflict candidates: 1 waiting for the user; list_memories with conflicts lists them"), "{t}");
        assert!(!t.contains("resolve_conflict") && !t.contains("close to"), "{t}");
    }

    async fn note_escalated(store: &clawg_core::memory::MemoryStore, new: i64, old: i64, state: &'static str) {
        store
            .conn_for_test()
            .call(move |c| {
                c.execute(
                    "INSERT INTO memory_conflict (new_id, old_id, distance, state, created_at) VALUES (?1, ?2, 0.3, ?3, ?1)",
                    rusqlite::params![new, old, state],
                )
            })
            .await
            .expect("note the pair");
    }

    fn conflicts_only() -> ListMemoriesArgs {
        ListMemoriesArgs { conflicts: Some(true), ..list_all() }
    }

    #[tokio::test]
    async fn list_memories_with_conflicts_lists_the_projects_pairs_that_wait_for_the_user() {
        let (b, _d, store) = bridge_with_store(test_project()).await;
        let mut ids = Vec::new();
        for n in 0..8 {
            ids.push(saved_id(&b, "agent-mcp", &format!("the zone {n} runbook starts with step {n}")).await);
        }
        note_escalated(&store, ids[1], ids[0], "escalated").await;
        note_escalated(&store, ids[3], ids[2], "escalated").await;
        note_escalated(&store, ids[5], ids[4], "escalated").await;
        note_escalated(&store, ids[7], ids[6], "pending").await;
        let elsewhere = format!("UPDATE memory SET project_id = 'another-project' WHERE id IN ({}, {})", ids[4], ids[5]);
        store.conn_for_test().call(move |c| c.execute(&elsewhere, [])).await.expect("move the pair");

        let out = text(&b.list_memories_impl("agent-mcp", conflicts_only()).await.expect("list"));

        assert!(out.contains(&format!("NEW #{} [inferred] the zone 1 runbook starts with step 1\nOLD #{} [inferred] the zone 0", ids[1], ids[0])), "{out}");
        assert!(out.contains(&format!("NEW #{} [inferred] the zone 3", ids[3])), "{out}");
        assert!(!out.contains(&format!("#{}", ids[5])), "another project's pair: {out}");
        assert!(!out.contains(&format!("#{}", ids[7])), "a pending pair: {out}");
        assert!(out.ends_with("record only their answer, with resolve_conflict, user_answered and their words in reason."), "{out}");
    }

    #[tokio::test]
    async fn list_memories_with_conflicts_says_none_open_without_pairs() {
        let (b, _d) = bridge().await;
        let out = text(&b.list_memories_impl("agent-mcp", conflicts_only()).await.expect("list"));
        assert_eq!(out, "conflict candidates: none open");
    }

    #[tokio::test]
    async fn list_memories_with_conflicts_lists_ten_and_counts_the_rest() {
        let (b, _d, store) = bridge_with_store(test_project()).await;
        let old = saved_id(&b, "agent-mcp", "the queue keeps every job for a week").await;
        for n in 0..12 {
            let new = saved_id(&b, "agent-mcp", &format!("claim {n}: the queue keeps jobs for {n} days")).await;
            note_escalated(&store, new, old, "escalated").await;
        }

        let out = text(&b.list_memories_impl("agent-mcp", conflicts_only()).await.expect("list"));

        assert_eq!(out.lines().filter(|l| l.starts_with("NEW #")).count(), 10, "{out}");
        assert!(out.contains("(+2 more waiting, ask again once these are answered)"), "{out}");
    }

    /// A bridge without a project of its own, in front of `app`.
    async fn bridge_in_front_of(app: axum::Router) -> (ClawgMcp, tempfile::TempDir) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr: SocketAddr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let client = DaemonClient::new(format!("http://127.0.0.1:{}", addr.port()), "t", dir.path().to_path_buf());
        (ClawgMcp::with_project(client, Profile::Dev, None), dir)
    }

    #[tokio::test]
    async fn list_memories_refuses_conflicts_with_a_row_filter() {
        let (stub, hits) = counting_stub(axum::http::StatusCode::OK);
        let (refusing, _dir) = bridge_in_front_of(stub).await;
        for args in [
            ListMemoriesArgs { tier: Some(1), ..conflicts_only() },
            ListMemoriesArgs { agent: Some("cursor".into()), ..conflicts_only() },
            ListMemoriesArgs { memory_type: Some("user_preference".into()), ..conflicts_only() },
            ListMemoriesArgs { limit: Some(5), ..conflicts_only() },
            ListMemoriesArgs { offset: Some(5), ..conflicts_only() },
        ] {
            let r = refusing.list_memories_impl("agent-mcp", args).await.expect("the call itself succeeds");
            assert!(is_error(&r), "{}", text(&r));
            assert!(text(&r).contains("does not combine"), "{}", text(&r));
        }
        assert!(hits.lock().unwrap().is_empty(), "refused without calling the daemon: {:?}", hits.lock().unwrap());
        let (b, _d) = bridge().await;
        let rows = text(&b.list_memories_impl("agent-mcp", ListMemoriesArgs { conflicts: Some(false), ..list_all() }).await.expect("list"));
        assert_eq!(rows, text(&b.list_memories_impl("agent-mcp", list_all()).await.expect("list")), "false lists rows as before");
    }

    #[tokio::test]
    async fn list_memories_with_conflicts_asks_to_restart_a_daemon_that_predates_it() {
        let older = axum::Router::new()
            .route(
                "/health",
                axum::routing::get(|| async {
                    axum::Json(serde_json::json!({
                        "status": "ok", "version": env!("CARGO_PKG_VERSION"), "profile": "dev",
                        "pid": 1, "embedder": "ready", "uptime_s": 0
                    }))
                }),
            )
            .route(
                "/v1/disputes",
                axum::routing::get(|| async {
                    (axum::http::StatusCode::BAD_REQUEST, "Failed to deserialize query string: unknown field `escalated`")
                }),
            );
        let (b, _dir) = bridge_in_front_of(older).await;

        let r = b.list_memories_impl("agent-mcp", conflicts_only()).await.expect("the call itself succeeds");

        assert!(is_error(&r), "{}", text(&r));
        assert!(text(&r).contains("clawg stop"), "{}", text(&r));
        assert!(!text(&r).contains("NEW #"), "{}", text(&r));
    }

    #[tokio::test]
    async fn deleting_a_missing_row_is_an_error_result_the_model_can_read() {
        let (b, _d) = bridge().await;
        let r = b
            .delete_memory_impl("agent-mcp", DeleteMemoryArgs { id: 999_999, kind: None })
            .await
            .expect("the call itself must succeed");
        assert!(is_error(&r), "a failed delete must be marked as an error");
        assert!(!text(&r).is_empty(), "an error result must explain itself");
    }

    #[tokio::test]
    async fn resolve_conflict_reports_the_outcome() {
        let mut store = None;
        let (b, _d) = bridge_with(|runtime| {
            store = Some(runtime.store.clone());
            runtime
        })
        .await;
        let mut ids = Vec::new();
        for content in ["the deploy runs on fridays", "the deploy runs on mondays"] {
            let saved = b
                .save_here(
                    "agent-mcp",
                    SaveMemoryArgs { content: content.into(), ..save_args("") },
                )
                .await
                .expect("save");
            ids.push(text(&saved).strip_prefix("saved #").and_then(|n| n.parse::<i64>().ok()).expect("an id"));
        }
        let (old, new) = (ids[0], ids[1]);
        store
            .expect("the runtime's store")
            .conn_for_test()
            .call(move |c| {
                c.execute(
                    &format!("UPDATE memory SET status = 'disputed', disputed_against = '[{old}]' WHERE id = {new}"),
                    [],
                )
            })
            .await
            .expect("mark the dispute");

        let r = b
            .resolve_conflict_impl("agent-mcp", ResolveConflictArgs { keep: new, other: old, verdict: "supersedes".into(), reason: None, user_answered: false })
            .await
            .expect("call");

        assert!(!is_error(&r), "resolve failed: {}", text(&r));
        assert_eq!(text(&r), format!("#{new} active\n#{old} superseded by #{new}"));

        let r = b
            .resolve_conflict_impl(
                "agent-mcp",
                ResolveConflictArgs { keep: old, other: new, verdict: "conflicts".into(), reason: None, user_answered: false },
            )
            .await
            .expect("call");
        assert_eq!(
            text(&r),
            format!("#{old} active\n#{new} disputed\nthe pair waits for the user; list_memories with conflicts lists it")
        );
        let r = b
            .resolve_conflict_impl(
                "agent-mcp",
                ResolveConflictArgs { keep: old, other: new, verdict: "scoped".into(), reason: None, user_answered: false },
            )
            .await
            .expect("call");
        assert!(is_error(&r) && text(&r).contains("reason"), "text was: {}", text(&r));
    }

    /// A unit vector at L2 distance `chord` from the unit vector `from`, as
    /// the bytes the store keeps.
    async fn at_distance(from: &[f32], chord: f32) -> Vec<u8> {
        use clawg_core::memory::embedder::{EmbedRole, Embedder, FakeEmbedder};
        use clawg_core::memory::vector::to_unit;
        let other = FakeEmbedder::default().embed_with_role("another direction", EmbedRole::Passage).await.expect("embed");
        let other = to_unit(&other).expect("unit");
        let along: f32 = from.iter().zip(&other).map(|(x, y)| x * y).sum();
        let across = to_unit(&other.iter().zip(from).map(|(y, x)| y - along * x).collect::<Vec<_>>()).expect("unit");
        let angle = 2.0 * (chord / 2.0).asin();
        from.iter()
            .zip(&across)
            .map(|(x, y)| x * angle.cos() + y * angle.sin())
            .flat_map(|f| f.to_le_bytes())
            .collect()
    }

    fn ids_in(answer: &str) -> Vec<i64> {
        answer
            .lines()
            .next()
            .unwrap_or_default()
            .split('#')
            .skip(1)
            .filter_map(|part| part.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
            .collect()
    }

    #[tokio::test]
    async fn a_long_save_is_judged_through_the_first_id_it_answers() {
        let (b, _d, store) = bridge_with_store(test_project()).await;
        let (_other, other) = elsewhere();
        let long = format!(
            "Notes on clawg-ledger, the crate that settles balances. {}",
            (0..1000).map(|i| format!("w{i:05}")).collect::<Vec<_>>().join(" ")
        );
        let fact = |content: &str| SaveMemoryArgs { memory_type: Some("semantic_fact".into()), ..save_args(content) };

        // A copy outside the bridge's project gives the vector of the last
        // piece, which a save of the same text there cannot reach.
        let copy = b
            .save_here("a", SaveMemoryArgs { project_path: Some(other.root.display().to_string()), ..fact(&long) })
            .await
            .unwrap();
        assert!(!is_error(&copy), "{}", text(&copy));
        let last = *ids_in(&text(&copy)).last().expect("the pieces of the copy");
        let vector: Vec<u8> = store
            .conn_for_test()
            .call(move |c| c.query_row("SELECT embedding FROM memory_vectors WHERE rowid = ?1", [last], |r| r.get(0)))
            .await
            .expect("vector");
        let vector: Vec<f32> = vector.as_chunks::<4>().0.iter().map(|f| f32::from_le_bytes(*f)).collect();
        let near = at_distance(&vector, 0.3).await;

        let older = b.save_here("a", fact("the ledger settles balances every night")).await.unwrap();
        let older = ids_in(&text(&older))[0];
        store
            .conn_for_test()
            .call(move |c| {
                c.execute("UPDATE memory_vectors SET embedding = ?2 WHERE rowid = ?1", rusqlite::params![older, near])
            })
            .await
            .expect("place");

        let saved = b.save_here("a", fact(&long)).await.unwrap();

        let answer = text(&saved);
        assert!(!is_error(&saved), "{answer}");
        let pieces = ids_in(&answer);
        assert!(pieces.len() >= 3, "the text splits into pieces: {answer}");
        assert!(answer.contains(&format!("close to earlier memories: #{older} ")), "{answer}");
        let paired: Vec<i64> = store
            .conn_for_test()
            .call(move |c| {
                let mut stmt = c.prepare("SELECT new_id FROM memory_conflict WHERE old_id = ?1")?;
                let rows = stmt.query_map([older], |r| r.get(0))?.collect();
                rows
            })
            .await
            .expect("pairs");
        assert_eq!(paired.len(), 1, "{paired:?}");
        assert!(pieces.contains(&paired[0]) && paired[0] != pieces[0], "the pair is of a later piece: {paired:?} in {pieces:?}");

        let judged = b
            .resolve_conflict_impl(
                "a",
                ResolveConflictArgs { keep: pieces[0], other: older, verdict: "supersedes".into(), reason: None, user_answered: false },
            )
            .await
            .unwrap();

        assert!(!is_error(&judged), "{}", text(&judged));
        let status: String = store
            .conn_for_test()
            .call(move |c| c.query_row("SELECT status FROM memory WHERE id = ?1", [older], |r| r.get(0)))
            .await
            .expect("status");
        assert_eq!(status, "superseded");
    }

    #[test]
    fn save_outcome_text_names_related_memories() {
        let related = |id, escalated| RelatedMemory { id, escalated, excerpt: format!("claim {id}") };
        let text = ClawgMcp::save_outcome_text(Lang::En, Ok(SaveOutcome::Saved {
            memories: vec![saved(57, "inserted")],
            redacted: vec![],
            related: vec![related(12, false), related(15, true)],
            replaced: vec![],
            key_dropped: false,
            revision_candidate: None,
        }));
        assert_eq!(
            text,
            Ok("saved #57\nclose to earlier memories: #12 \"claim 12\"; #15 \"claim 15\", asks the user. \
                If this save replaces one, call resolve_conflict with verdict supersedes (keep = the new id), \
                or conflicts if only the user can tell; if both hold, do nothing"
                .to_string())
        );
        assert_eq!(
            related_text(Lang::Es, &[related(12, false)]),
            "\ncerca de memorias anteriores: #12 \"claim 12\". Si este save reemplaza una, llama a resolve_conflict \
             con verdict supersedes (keep = el id nuevo), o conflicts si sólo la persona puede decirlo; si valen las \
             dos, no hagas nada"
        );
    }

    #[test]
    fn an_unkeyed_save_close_to_its_own_row_is_told_to_take_a_key() {
        let text = ClawgMcp::save_outcome_text(Lang::En, Ok(SaveOutcome::Saved {
            memories: vec![saved(57, "inserted")],
            redacted: vec![],
            related: vec![RelatedMemory { id: 412, escalated: false, excerpt: "Build tool".into() }],
            replaced: vec![],
            key_dropped: false,
            revision_candidate: Some(412),
        }))
        .expect("a success");
        let (first, warning) = text.rsplit_once('\n').expect("the warning has a line of its own");
        assert!(first.starts_with("saved #57\nclose to earlier memories: #412 \"Build tool\""), "{text}");
        assert_eq!(
            warning,
            "this save has no topic_key: if it revises #412, save it again under a topic_key naming their \
             subject, so the next revision replaces it"
        );
    }

    #[test]
    fn save_outcome_text_names_the_replaced_memories() {
        let replaced = |id| ReplacedMemory { id, excerpt: format!("claim {id}") };
        let text = ClawgMcp::save_outcome_text(Lang::En, Ok(SaveOutcome::Saved {
            memories: vec![saved(57, "inserted")],
            redacted: vec![],
            related: vec![],
            replaced: vec![replaced(12), replaced(13)],
            key_dropped: false,
            revision_candidate: None,
        }));
        assert_eq!(text, Ok("saved #57; replaces #12 \"claim 12\", #13 \"claim 13\"".to_string()));
    }

    #[tokio::test]
    async fn a_key_sent_to_an_older_daemon_is_reported() {
        // A daemon from before topic keys ignores the field and answers the
        // save without echoing it.
        use axum::routing::post;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr: SocketAddr = listener.local_addr().expect("addr");
        let app = axum::Router::new().route(
            "/v1/memories",
            post(|| async {
                (
                    axum::http::StatusCode::CREATED,
                    axum::Json(serde_json::json!({
                        "status": "saved",
                        "memories": [{ "kind": "memory", "id": 5, "outcome": "inserted" }],
                        "operation_id": "op-1"
                    })),
                )
            }),
        );
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let client = DaemonClient::new(format!("http://127.0.0.1:{}", addr.port()), "t", dir.path().to_path_buf());
        let b = ClawgMcp::with_project(client, Profile::Dev, Some(test_project()));

        let r = b
            .save_here("agent-mcp", SaveMemoryArgs { topic_key: Some("storage/engine".into()), ..save_args("v2") })
            .await
            .expect("call");

        assert!(!is_error(&r), "the save itself went through: {}", text(&r));
        let said = text(&r);
        assert!(said.starts_with("saved #5"), "{said}");
        assert!(said.contains("replaced nothing") && said.contains("clawg stop"), "{said}");
    }

    #[tokio::test]
    async fn save_memory_revises_by_topic_key() {
        let (b, _d) = bridge().await;
        let first = b
            .save_here("agent-mcp", SaveMemoryArgs { topic_key: Some("storage/engine".into()), ..save_args("Storage engine is SQLite") })
            .await
            .expect("call");
        let old = text(&first);

        let second = b
            .save_here(
                "agent-mcp",
                SaveMemoryArgs { topic_key: Some("storage/engine".into()), ..save_args("Storage engine moved to Postgres") },
            )
            .await
            .expect("call");

        let id = old.trim_start_matches("saved #").to_string();
        assert_eq!(text(&second).split_once("; ").map(|(_, r)| r.to_string()), Some(format!("replaces #{id} \"Storage engine is SQLite\"")));
        let bad = b
            .save_here("agent-mcp", SaveMemoryArgs { topic_key: Some("Storage Engine".into()), ..save_args("x") })
            .await
            .expect("call");
        assert!(is_error(&bad) && text(&bad).contains("topic_key"), "{}", text(&bad));
    }

    /// A preference of another project reaches a search from here, but its key
    /// revises only there: a save here under it keeps both rows live.
    #[tokio::test]
    async fn search_memory_shows_a_key_only_in_the_project_it_revises() {
        let (b, _d) = bridge().await;
        let (_other, other) = elsewhere();
        let content = "Indent with tabs";
        let preference = |content: &str, project_path: Option<String>| SaveMemoryArgs {
            memory_type: Some("user_preference".into()),
            topic_key: Some("style/indent".into()),
            project_path,
            ..save_args(content)
        };
        let saved = b.save_here("a", preference(content, Some(other.root.display().to_string()))).await.unwrap();
        let id = text(&saved).trim_start_matches("saved #").to_string();
        let search = |project_path: Option<String>| {
            b.search_memory_impl("a", SearchMemoryArgs { query: content.into(), limit: None, project_path, project: None, all_projects: None })
        };

        let here = text(&search(None).await.unwrap());
        assert!(here.contains(&format!("#{id} [Memory/user_preference/")), "{here}");
        assert!(!here.contains("topic="), "{here}");
        let there = text(&search(Some(other.root.display().to_string())).await.unwrap());
        assert!(there.contains(" topic=style/indent]"), "{there}");
        let by_id = SearchMemoryArgs { query: content.into(), limit: None, project_path: None, project: Some(other.id.clone()), all_projects: None };
        let named = text(&b.search_memory_impl("a", by_id).await.unwrap());
        assert!(named.contains(" topic=style/indent]"), "a search that names the project, not an open folder: {named}");

        let again = b.save_here("a", preference("Indent with two spaces", None)).await.unwrap();
        assert!(!text(&again).contains("replaces"), "{}", text(&again));
        assert_eq!(rows_in(&b, &other.id).await, 1);
        assert_eq!(rows_in(&b, &test_project().id).await, 1);
    }

    #[tokio::test]
    async fn a_preference_of_every_project_is_replaced_with_all_projects_and_the_key_shown() {
        let (b, _d) = bridge().await;
        let general = |content: &str| SaveMemoryArgs {
            memory_type: Some("user_preference".into()),
            topic_key: Some("style/indent".into()),
            all_projects: Some(true),
            ..save_args(content)
        };
        let saved = b.save_here("a", general("Indent with tabs")).await.unwrap();
        let id = text(&saved).trim_start_matches("saved #").parse::<i64>().expect("an id");

        let args = SearchMemoryArgs { query: "Indent with tabs".into(), limit: None, project_path: None, project: None, all_projects: None };
        let found = text(&b.search_memory_impl("a", args).await.unwrap());
        assert!(found.contains(" topic=style/indent all_projects]"), "{found}");
        let read = text(&b.read_memory_impl("a", ReadMemoryArgs { id, kind: None }).await.unwrap());
        assert_eq!(read, format!("#{id} topic=style/indent all_projects\nIndent with tabs"));

        let again = text(&b.save_here("a", general("Indent with two spaces")).await.unwrap());
        assert!(again.contains(&format!("replaces #{id}")), "{again}");
        let new = again.trim_start_matches("saved #").split(';').next().unwrap().parse::<i64>().expect("an id");
        assert_eq!(project_of(&b, new).await, None, "the new version holds in every project too");
    }

    #[tokio::test]
    async fn read_memory_shows_a_key_only_in_the_project_it_revises() {
        let (b, _d) = bridge().await;
        let (_other, other) = elsewhere();
        let keyed = |project_path: Option<String>| SaveMemoryArgs {
            topic_key: Some("storage/engine".into()),
            project_path,
            ..save_args("Storage engine is SQLite")
        };
        let id_of = |saved: &CallToolResult| text(saved).trim_start_matches("saved #").parse::<i64>().expect("an id");
        let there = id_of(&b.save_here("a", keyed(Some(other.root.display().to_string()))).await.unwrap());
        let here = id_of(&b.save_here("a", keyed(None)).await.unwrap());
        let read = |id: i64| b.read_memory_impl("a", ReadMemoryArgs { id, kind: None });

        assert_eq!(text(&read(there).await.unwrap()), format!("#{there}\nStorage engine is SQLite"));
        assert_eq!(text(&read(here).await.unwrap()), format!("#{here} topic=storage/engine\nStorage engine is SQLite"));
    }

    #[tokio::test]
    async fn resolve_conflict_against_an_older_daemon_asks_for_a_restart() {
        // A daemon from before verdicts has no such route: axum answers a
        // bare 404 for it.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr: SocketAddr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, axum::Router::new()).await;
        });
        let dir = tempfile::tempdir().expect("tempdir");
        let client = DaemonClient::new(format!("http://127.0.0.1:{}", addr.port()), "t", dir.path().to_path_buf());
        let b = ClawgMcp::with_project(client, Profile::Dev, Some(test_project()));

        let r = b
            .resolve_conflict_impl(
                "agent-mcp",
                ResolveConflictArgs { keep: 2, other: 1, verdict: "compatible".into(), reason: None, user_answered: false },
            )
            .await
            .expect("call");

        assert!(is_error(&r));
        assert!(text(&r).contains("clawg stop"), "text was: {}", text(&r));
    }

    #[tokio::test]
    async fn resolve_conflict_reports_a_refusal() {
        let (b, _d) = bridge().await;
        let r = b
            .resolve_conflict_impl("agent-mcp", ResolveConflictArgs { keep: 4, other: 4, verdict: "compatible".into(), reason: None, user_answered: false })
            .await
            .expect("call");
        assert!(is_error(&r));
        assert!(text(&r).contains("itself"), "text was: {}", text(&r));
    }

    #[tokio::test]
    async fn an_unknown_kind_is_reported_as_a_readable_error() {
        let (b, _d) = bridge().await;
        let r = b
            .delete_memory_impl("agent-mcp", DeleteMemoryArgs { id: 1, kind: Some("bogus".into()) })
            .await
            .expect("call");
        assert!(is_error(&r));
        assert!(text(&r).contains("bogus"), "text was: {}", text(&r));
    }

    /// The daemon, not running here, would act on the row of `memory` with
    /// the id a retired kind came with.
    #[tokio::test]
    async fn a_retired_kind_is_answered_without_calling_the_daemon() {
        let b = dead_bridge();
        let (episodic, procedural) = (Some("episodic".to_string()), Some("procedural".to_string()));
        let answers = [
            b.delete_memory_impl("a", DeleteMemoryArgs { id: 7, kind: episodic.clone() }).await,
            b.restore_memory_impl("a", RestoreMemoryArgs { id: 7, kind: procedural.clone() }).await,
            b.read_memory_impl("a", ReadMemoryArgs { id: 7, kind: episodic.clone() }).await,
            b.update_memory_impl("a", UpdateMemoryArgs { kind: procedural, ..update_args(7, Some(2.0), None) }).await,
            b.list_memories_impl("a", ListMemoriesArgs { kind: episodic, ..list_all() }).await,
        ];
        for answer in answers {
            let answer = answer.expect("call");
            assert!(is_error(&answer));
            assert!(text(&answer).ends_with("find them with search_memory"), "{}", text(&answer));
        }
    }

    /// The failure a user actually hits: the daemon died, or never started.
    /// It must arrive as advice, not as a transport stack trace.
    #[tokio::test]
    async fn a_dead_daemon_is_explained_rather_than_dumped() {
        let b = dead_bridge();
        let r = b.memory_status_impl(b.agent_for(None)).await.expect("call");
        assert!(is_error(&r));
        assert!(
            text(&r).contains("clawg serve"),
            "the message must name the fix: {}",
            text(&r)
        );
    }

    // ── agent scope ─────────────────────────────────────────────────────────

    async fn saved_id(b: &ClawgMcp, agent: &str, content: &str) -> i64 {
        let saved = b.save_here(agent, save_args(content)).await.expect("save");
        text(&saved)
            .strip_prefix("saved #")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("expected `saved #<id>`, got: {}", text(&saved)))
    }

    fn list_all() -> ListMemoriesArgs {
        ListMemoriesArgs { agent: None, kind: None, tier: None, memory_type: None, limit: None, offset: None, conflicts: None }
    }

    /// Takes every exclusion away.
    fn share_all(dir: &tempfile::TempDir) {
        sharing::save(dir.path(), &sharing::SharingPolicy::default()).expect("save policy");
    }

    #[tokio::test]
    async fn another_agent_deletes_a_memory_unless_hidden() {
        let (b, d) = bridge().await;
        let content = "agent a keeps its release notes in the wiki";
        let id = saved_id(&b, "agent-a", content).await;

        hide(&d, "agent-b", "agent-a");
        let r = b
            .delete_memory_impl("agent-b", DeleteMemoryArgs { id, kind: None })
            .await
            .expect("call");
        assert!(is_error(&r), "a hidden author's memory must not be deletable: {}", text(&r));
        let listed = b.list_memories_impl("agent-a", list_all()).await.expect("list");
        assert!(text(&listed).contains(content), "the row must survive: {}", text(&listed));

        share_all(&d);
        let r = b
            .delete_memory_impl("agent-b", DeleteMemoryArgs { id, kind: None })
            .await
            .expect("call");
        assert!(!is_error(&r), "another agent deletes what it reaches: {}", text(&r));
        let listed = b.list_memories_impl("agent-a", list_all()).await.expect("list");
        assert!(!text(&listed).contains(content), "and its author sees it gone: {}", text(&listed));
    }

    fn restore_args(id: i64) -> RestoreMemoryArgs {
        RestoreMemoryArgs { id, kind: None }
    }

    #[tokio::test]
    async fn restore_memory_undoes_an_own_delete() {
        let (b, _d) = bridge().await;
        let content = "agent a keeps its release notes in the wiki";
        let id = saved_id(&b, "agent-a", content).await;

        let deleted = b.delete_memory_impl("agent-a", DeleteMemoryArgs { id, kind: None }).await.expect("call");
        assert!(text(&deleted).contains("restore_memory"), "the delete says how to undo it: {}", text(&deleted));
        assert!(!text(&b.list_memories_impl("agent-a", list_all()).await.expect("list")).contains(content));

        let r = b.restore_memory_impl("agent-a", restore_args(id)).await.expect("call");
        assert!(!is_error(&r), "{}", text(&r));
        assert!(text(&r).contains(&format!("#{id}")), "{}", text(&r));
        let listed = b.list_memories_impl("agent-a", list_all()).await.expect("list");
        assert!(text(&listed).contains(content), "it is back: {}", text(&listed));

        let again = b.restore_memory_impl("agent-a", restore_args(id)).await.expect("call");
        assert!(is_error(&again), "a live row has nothing to restore: {}", text(&again));
    }

    #[tokio::test]
    async fn another_agent_restores_a_memory_unless_hidden() {
        let (b, d) = bridge().await;
        let content = "agent a keeps its release notes in the wiki";
        let id = saved_id(&b, "agent-a", content).await;
        b.delete_memory_impl("agent-a", DeleteMemoryArgs { id, kind: None }).await.expect("call");

        hide(&d, "agent-b", "agent-a");
        let r = b.restore_memory_impl("agent-b", restore_args(id)).await.expect("call");
        assert!(is_error(&r), "a hidden author's memory must not be restorable: {}", text(&r));
        assert!(!text(&b.list_memories_impl("agent-a", list_all()).await.expect("list")).contains(content));

        share_all(&d);
        let r = b.restore_memory_impl("agent-b", restore_args(id)).await.expect("call");
        assert!(!is_error(&r), "another agent restores what it reaches: {}", text(&r));
        assert!(text(&b.list_memories_impl("agent-a", list_all()).await.expect("list")).contains(content));
    }

    #[tokio::test]
    async fn delete_memory_names_the_way_back() {
        let (b, _d) = bridge().await;
        let d = description(&b, "delete_memory");
        assert!(d.contains("restore_memory"), "description: {d}");
    }

    fn read_args(id: i64) -> ReadMemoryArgs {
        ReadMemoryArgs { id, kind: None }
    }

    /// The ids `save_memory` printed for a save of several pieces.
    async fn saved_pieces(b: &ClawgMcp, agent: &str, content: &str) -> Vec<i64> {
        let saved = text(&b.save_here(agent, save_args(content)).await.expect("save"));
        let list = saved.split_once(": ").map(|(_, rest)| rest).unwrap_or_default();
        let list = list.split(';').next().unwrap_or_default();
        list.split(", ").filter_map(|id| id.trim_start_matches('#').parse().ok()).collect()
    }

    #[tokio::test]
    async fn read_memory_returns_the_whole_save() {
        let (b, _d) = bridge().await;
        let content = (0..600).map(|i| format!("w{i:05}")).collect::<Vec<_>>().join(" ");
        let ids = saved_pieces(&b, "agent-a", &content).await;
        assert_eq!(ids.len(), 15, "the fixture is a save of fifteen pieces");

        let r = b.read_memory_impl("agent-a", read_args(ids[1])).await.expect("call");

        assert!(!is_error(&r), "{}", text(&r));
        let listed = ids.iter().map(|id| format!("#{id}")).collect::<Vec<_>>().join(", ");
        assert_eq!(text(&r), format!("#{} is piece 2 of 15 of one save: {listed}\n{content}", ids[1]));
    }

    #[tokio::test]
    async fn another_agent_reads_a_save_unless_hidden() {
        let (b, d) = bridge().await;
        let id = saved_id(&b, "agent-a", "agent a keeps its release notes in the wiki").await;

        let other = b.read_memory_impl("agent-b", read_args(id)).await.expect("call");
        assert_eq!(text(&other), format!("#{id}\nagent a keeps its release notes in the wiki"));

        hide(&d, "agent-b", "agent-a");
        let hidden = b.read_memory_impl("agent-b", read_args(id)).await.expect("call");
        let missing = b.read_memory_impl("agent-b", read_args(999_999)).await.expect("call");
        assert!(is_error(&hidden), "a hidden author's save must not be readable: {}", text(&hidden));
        assert_eq!(text(&hidden).replace(&id.to_string(), "N"), text(&missing).replace("999999", "N"));
    }

    #[test]
    fn a_daemon_without_the_restore_route_is_named_as_such() {
        let old = daemon_error(404, "404 Not Found", ErrorDetails::default());
        let text = ClawgMcp::route_failure_text(Lang::En, &old, Route::RestoreMemory);
        assert!(text.contains("cannot restore a memory") && text.contains("restart"), "{text}");
        let missing = daemon_error(404, "no Memory row with id 7", ErrorDetails::default());
        assert_eq!(ClawgMcp::route_failure_text(Lang::En, &missing, Route::RestoreMemory), ClawgMcp::explain(Lang::En, &missing));
    }

    #[test]
    fn a_daemon_without_the_save_route_is_named_as_such() {
        let old = daemon_error(404, "404 Not Found", ErrorDetails::default());
        let text = ClawgMcp::route_failure_text(Lang::En, &old, Route::ReadSave);
        assert!(text.contains("cannot read a save") && text.contains("restart"), "{text}");
        let missing = daemon_error(404, "no Memory row with id 7", ErrorDetails::default());
        assert_eq!(ClawgMcp::route_failure_text(Lang::En, &missing, Route::ReadSave), ClawgMcp::explain(Lang::En, &missing));
    }

    fn update_args(id: i64, importance: Option<f64>, memory_type: Option<&str>) -> UpdateMemoryArgs {
        UpdateMemoryArgs {
            id,
            kind: None,
            importance,
            memory_type: memory_type.map(Into::into),
            to_project_path: None,
            to_project: None,
            clear_project: false,
            user_answered: false,
        }
    }

    async fn project_of(b: &ClawgMcp, id: i64) -> Option<String> {
        let client = b.client.get().await.expect("daemon");
        client.get("memory", id).await.expect("get").project_id
    }

    #[tokio::test]
    async fn update_memory_moves_a_save_to_the_project_of_a_path() {
        let (b, _d) = bridge().await;
        let id = saved_id(&b, "agent-a", "the release job signs SHA256SUMS").await;
        let repo = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(repo.path().join(".git")).unwrap();
        let other = ProjectIdentity::resolve(repo.path());
        let args = UpdateMemoryArgs { to_project_path: Some(repo.path().display().to_string()), ..update_args(id, None, None) };

        let r = b.update_memory_impl("agent-a", args).await.expect("call");

        assert!(!is_error(&r), "{}", text(&r));
        assert!(text(&r).ends_with(&format!(", in project {}", other.id)), "{}", text(&r));
        assert_eq!(project_of(&b, id).await, Some(other.id));
    }

    #[tokio::test]
    async fn update_memory_clears_the_project() {
        let (b, _d) = bridge().await;
        let id = saved_id(&b, "agent-a", "the release job signs SHA256SUMS").await;
        assert_eq!(project_of(&b, id).await.as_deref(), Some(test_project().id.as_str()));

        let args = UpdateMemoryArgs { clear_project: true, ..update_args(id, None, None) };
        let r = b.update_memory_impl("agent-a", args).await.expect("call");

        assert!(!is_error(&r), "{}", text(&r));
        assert!(text(&r).contains("in no project"), "{}", text(&r));
        assert_eq!(project_of(&b, id).await, None);
    }

    #[tokio::test]
    async fn update_memory_refuses_both_destinations_and_a_path_that_is_not_a_directory() {
        let (b, _d) = bridge().await;
        let id = saved_id(&b, "agent-a", "the release job signs SHA256SUMS").await;
        let gone = tempfile::tempdir().expect("tempdir").path().join("gone");

        for args in [
            UpdateMemoryArgs { to_project_path: Some("/tmp".into()), to_project: None, clear_project: true, ..update_args(id, None, None) },
            UpdateMemoryArgs { to_project_path: Some(gone.display().to_string()), ..update_args(id, None, None) },
        ] {
            let r = b.update_memory_impl("agent-a", args).await.expect("call");
            assert!(is_error(&r), "{}", text(&r));
        }
        assert_eq!(project_of(&b, id).await.as_deref(), Some(test_project().id.as_str()));
    }

    #[tokio::test]
    async fn update_memory_changes_an_own_memory_and_says_how_it_ended() {
        let (b, _d) = bridge().await;
        let id = saved_id(&b, "agent-a", "the deploy script lives in ops/deploy.sh").await;

        let r = b.update_memory_impl("agent-a", update_args(id, Some(2.0), Some("user_preference"))).await.expect("call");

        assert!(!is_error(&r), "{}", text(&r));
        assert_eq!(text(&r), format!("updated #{id} memory: user_preference, importance 2.0, tier 1"));
        let listed = text(&b.list_memories_impl("agent-a", list_all()).await.expect("list"));
        assert!(listed.contains(&format!("#{id} memory user_preference t1 imp=2.0")), "{listed}");

        let r = b.update_memory_impl("agent-a", update_args(id, Some(11.0), None)).await.expect("call");
        assert!(is_error(&r), "{}", text(&r));
        assert!(text(&r).contains("importance"), "{}", text(&r));
    }

    #[tokio::test]
    async fn update_memory_sends_the_users_answer() {
        let (b, _d) = bridge().await;
        let id = saved_id(&b, "agent-a", "the user prefers tabs over spaces").await;
        b.update_memory_impl("agent-a", update_args(id, None, Some("user_preference"))).await.expect("call");

        let r = b.update_memory_impl("agent-a", update_args(id, None, Some("semantic_fact"))).await.expect("call");
        assert!(is_error(&r) && text(&r).contains("user_answered"), "{}", text(&r));

        let declared = UpdateMemoryArgs { user_answered: true, ..update_args(id, None, Some("semantic_fact")) };
        let r = b.update_memory_impl("agent-a", declared).await.expect("call");
        assert!(!is_error(&r), "{}", text(&r));
        assert!(text(&r).contains("semantic_fact"), "{}", text(&r));
    }

    #[tokio::test]
    async fn resolve_conflict_sends_the_users_answer() {
        let mut store = None;
        let (b, _d) = bridge_with(|runtime| {
            store = Some(runtime.store.clone());
            runtime
        })
        .await;
        let old = saved_id(&b, "agent-a", "the user prefers tabs over spaces").await;
        let new = saved_id(&b, "agent-a", "the user prefers spaces over tabs").await;
        store
            .expect("the runtime's store")
            .conn_for_test()
            .call(move |c| {
                c.execute_batch(&format!(
                    "UPDATE memory SET memory_type = 'user_preference' WHERE id = {old}; \
                     UPDATE memory SET status = 'disputed', disputed_against = '[{old}]' WHERE id = {new};"
                ))
            })
            .await
            .expect("mark the dispute");
        let args = |user_answered, reason: Option<&str>| ResolveConflictArgs {
            keep: new,
            other: old,
            verdict: "supersedes".into(),
            reason: reason.map(Into::into),
            user_answered,
        };

        let r = b.resolve_conflict_impl("agent-a", args(false, None)).await.expect("call");
        assert!(is_error(&r) && text(&r).contains("user_answered"), "{}", text(&r));

        let r = b.resolve_conflict_impl("agent-a", args(true, Some("spaces from now on"))).await.expect("call");
        assert!(!is_error(&r), "{}", text(&r));
        assert_eq!(text(&r), format!("#{new} active\n#{old} superseded by #{new}"));
    }

    #[tokio::test]
    async fn another_agent_updates_a_memory_unless_hidden() {
        let (b, d) = bridge().await;
        let id = saved_id(&b, "agent-a", "agent a reviews pull requests on mondays").await;

        hide(&d, "agent-b", "agent-a");
        let r = b.update_memory_impl("agent-b", update_args(id, Some(9.5), None)).await.expect("call");
        assert!(is_error(&r), "a hidden author's memory must not change: {}", text(&r));
        let listed = text(&b.list_memories_impl("agent-a", list_all()).await.expect("list"));
        assert!(listed.contains("imp=5.0"), "the row must stay as it was: {listed}");

        share_all(&d);
        let r = b.update_memory_impl("agent-b", update_args(id, Some(9.5), None)).await.expect("call");
        assert!(!is_error(&r), "another agent changes what it reaches: {}", text(&r));
        let listed = text(&b.list_memories_impl("agent-a", list_all()).await.expect("list"));
        assert!(listed.contains("imp=9.5"), "and its author sees the change: {listed}");
    }

    #[tokio::test]
    async fn list_memories_names_other_authors_and_filters_by_agent() {
        let (b, d) = bridge().await;
        let a = saved_id(&b, "agent-a", "agent a prefers tabs over spaces").await;
        let own = saved_id(&b, "agent-b", "agent b prefers spaces over tabs").await;

        let listed = text(&b.list_memories_impl("agent-b", list_all()).await.expect("list"));
        let line = |id: i64| listed.lines().find(|l| l.starts_with(&format!("#{id} "))).unwrap_or_default().to_string();
        assert!(line(a).contains(" by agent-a ") && line(a).contains("agent a prefers"), "{listed}");
        assert!(!line(own).contains(" by "), "the agent's own rows name nobody: {listed}");

        let only_a = ListMemoriesArgs { agent: Some("agent-a".into()), ..list_all() };
        let listed = text(&b.list_memories_impl("agent-b", only_a).await.expect("list"));
        assert!(listed.contains("agent a prefers") && !listed.contains("agent b prefers"), "{listed}");

        hide(&d, "agent-b", "agent-a");
        let listed = text(&b.list_memories_impl("agent-b", list_all()).await.expect("list"));
        assert!(!listed.contains("agent a prefers"), "a hidden author is not listed: {listed}");
    }

    #[tokio::test]
    async fn another_agent_resolves_a_conflict_unless_hidden() {
        let mut store = None;
        let (b, d) = bridge_with(|runtime| {
            store = Some(runtime.store.clone());
            runtime
        })
        .await;
        let old = saved_id(&b, "agent-a", "the cache expires after one hour").await;
        let new = saved_id(&b, "agent-a", "the cache expires after one day").await;
        let store = store.expect("the runtime's store");
        store
            .conn_for_test()
            .call(move |c| {
                c.execute(
                    &format!("UPDATE memory SET status = 'disputed', disputed_against = '[{old}]' WHERE id = {new}"),
                    [],
                )
            })
            .await
            .expect("mark the dispute");

        let verdict = || ResolveConflictArgs { keep: new, other: old, verdict: "supersedes".into(), reason: None, user_answered: false };
        let statuses = || async {
            let client = b.client.get().await.expect("daemon");
            let mut rows = client
                .list(ListArgs { kind: Some("memory".into()), ..Default::default() })
                .await
                .expect("list");
            rows.sort_by_key(|r| r.id);
            rows.into_iter().map(|r| r.status.to_string()).collect::<Vec<_>>()
        };

        hide(&d, "agent-b", "agent-a");
        let r = b.resolve_conflict_impl("agent-b", verdict()).await.expect("call");
        assert!(is_error(&r), "a hidden author's conflict must not be resolvable: {}", text(&r));
        assert_eq!(statuses().await, ["active", "disputed"], "a refused resolution changes nothing");

        share_all(&d);
        let r = b.resolve_conflict_impl("agent-b", verdict()).await.expect("call");
        assert!(!is_error(&r), "another agent judges a pair it reaches: {}", text(&r));
        assert_eq!(statuses().await, ["superseded", "active"]);
    }

    // ── project scoping ─────────────────────────────────────────────────────

    /// `all_projects` is the only way to reach memories saved elsewhere, so it
    /// has to actually clear the scope rather than be quietly ignored.
    #[tokio::test]
    async fn all_projects_widens_a_search_beyond_the_bridges_own_project() {
        let (b, _d) = bridge().await;
        let content = "a memory saved under a completely different project";

        b.save_here(
            "agent-scope",
            SaveMemoryArgs {
                content: content.into(),
                memory_type: None,
                importance: None,
                project_path: Some("/some/elsewhere".into()),
                project: None,
                new_project: None,
                all_projects: None,
                derived_from: None,
                topic_key: None,
                user_stated: None,
            },
        )
        .await
        .expect("save");

        let mut found = false;
        for _ in 0..40 {
            let r = b
                .search_memory_impl(
                    "agent-scope",
                    SearchMemoryArgs {
                        query: content.into(),
                        limit: None,
                        project_path: None,
                        project: None,
                        all_projects: Some(true),
                    },
                )
                .await
                .expect("search");
            if text(&r).contains(content) {
                found = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(found, "all_projects must see a memory saved under another project");

        // The same query scoped to this bridge's own project must not see it.
        let scoped = b
            .search_memory_impl(
                "agent-scope",
                SearchMemoryArgs {
                    query: content.into(),
                    limit: None,
                    project_path: None,
                    project: None,
                    all_projects: Some(false),
                },
            )
            .await
            .expect("search");
        assert!(
            !text(&scoped).contains(content),
            "a project-scoped search must not leak another project's memory: {}",
            text(&scoped)
        );
    }

    // ── sharing between agents ──

    fn hide(dir: &tempfile::TempDir, reader: &str, author: &str) {
        let mut policy = sharing::load(dir.path()).expect("policy");
        policy.hide(reader, author);
        sharing::save(dir.path(), &policy).expect("save policy");
    }

    fn search_args(query: &str) -> SearchMemoryArgs {
        SearchMemoryArgs { query: query.into(), limit: None, project_path: None, project: None, all_projects: None }
    }

    #[tokio::test]
    async fn search_memory_shows_another_agents_memory_with_its_author() {
        let (b, d) = bridge().await;
        let content = "claude-code learned that the release branch is cut on thursdays";
        let id = saved_id(&b, "claude-code", content).await;

        let shared = text(&b.search_memory_impl("cursor", search_args(content)).await.expect("search"));
        assert!(shared.contains(&format!("#{id} [Memory/")), "{shared}");
        assert!(shared.contains(&format!(" by claude-code] {content}")), "shared without a policy: {shared}");
        assert!(shared.ends_with(clawg_core::memory::prompt_builder::SHARED_NOTE), "{shared}");

        let own = text(&b.search_memory_impl("claude-code", search_args(content)).await.expect("search"));
        assert!(!own.contains(" by "), "the author's own view is unchanged: {own}");

        hide(&d, "cursor", "claude-code");
        let hidden = text(&b.search_memory_impl("cursor", search_args(content)).await.expect("search"));
        assert!(!hidden.contains(content), "hidden from cursor: {hidden}");
    }

    #[tokio::test]
    async fn search_memory_marks_both_sides_of_an_escalated_pair() {
        let mut store = None;
        let (b, _d) = bridge_with(|runtime| {
            store = Some(runtime.store.clone());
            runtime
        })
        .await;
        let store = store.expect("the runtime's store");
        let old = saved_id(&b, "agent-mcp", "the cache expires after one hour").await;
        let new = saved_id(&b, "agent-mcp", "the cache expires after one day").await;
        store
            .conn_for_test()
            .call(move |c| {
                c.execute(
                    "UPDATE memory SET status = 'disputed', disputed_against = json('[' || ?1 || ']') WHERE id = ?2",
                    rusqlite::params![old, new],
                )
            })
            .await
            .expect("escalate the pair");

        let out = text(&b.search_memory_impl("agent-mcp", search_args("the cache expires after one day")).await.expect("search"));

        let line = out.lines().find(|l| l.contains(&format!("#{new} [Memory/"))).unwrap_or_else(|| panic!("{out}"));
        assert!(line.contains(&format!(" conflict=#{old}]")), "{out}");
    }

    #[tokio::test]
    async fn recall_context_passes_its_budget() {
        let (b, _d) = bridge().await;
        let content = "the release script tags every crate before it publishes. ".repeat(10);
        saved_id(&b, "agent-mcp", &content).await;
        let recall = |budget| {
            let (b, content) = (&b, &content);
            async move {
                let args = RecallContextArgs { query: content.clone(), project_path: None, project: None, budget };
                text(&b.recall_context_impl("agent-mcp", args).await.expect("recall"))
            }
        };

        assert!(!recall(None).await.contains("=== BUDGET ==="), "the default fits one memory");
        let cut = recall(Some(300)).await;
        assert!(cut.contains("Cut to fit 300 bytes"), "{cut}");
        assert!(cut.len() <= 300, "{} bytes: {cut}", cut.len());
    }

    /// The closing note names what the cut left out so the agent can ask for
    /// exactly that, without repeating the search.
    #[tokio::test]
    async fn a_hit_cut_by_the_budget_is_readable_whole() {
        let (b, _d) = bridge().await;
        // Both hold the identifier the query names, so both score under the
        // fake embedder, whose vectors only match an identical text.
        let first = "deploy_job runs on every tag pushed to the release branch";
        let second = format!("deploy_job {}", "waits for the database migration to finish and then ".repeat(12));
        saved_id(&b, "agent-mcp", first).await;
        let cut_id = saved_id(&b, "agent-mcp", &second).await;

        let args = RecallContextArgs { query: "deploy_job".into(), project_path: None, project: None, budget: Some(400) };
        let recalled = text(&b.recall_context_impl("agent-mcp", args).await.expect("recall"));
        let named = format!("#{cut_id}");
        let note = recalled.split("=== BUDGET ===").nth(1).unwrap_or_else(|| panic!("a cut is said: {recalled}"));
        assert!(note.contains(&named), "{recalled}");

        let read = b.read_memory_impl("agent-mcp", ReadMemoryArgs { id: cut_id, kind: None }).await.expect("read");
        assert!(text(&read).contains(second.trim_end()), "{}", text(&read));
    }

    #[tokio::test]
    async fn recall_context_shows_another_agents_memory_with_its_author() {
        let (b, d) = bridge().await;
        let content = "claude-code learned that the staging database is rebuilt every night";
        saved_id(&b, "claude-code", content).await;
        let recall = || {
            let b = &b;
            async move {
                text(&b.recall_context_impl("cursor", RecallContextArgs { query: content.into(), project_path: None, project: None, budget: None }).await.expect("recall"))
            }
        };

        let t = recall().await;
        assert!(t.contains(&format!(" by claude-code] {content}")), "{t}");
        assert!(t.contains("=== SHARED ==="), "{t}");

        hide(&d, "*", "claude-code");
        assert!(!recall().await.contains(content), "no agent reads claude-code");
    }

    #[tokio::test]
    async fn a_shared_memory_is_changed_by_the_agent_that_found_it() {
        let (b, _d) = bridge().await;
        let content = "claude-code keeps the incident runbook in docs/runbook.md";
        let id = saved_id(&b, "claude-code", content).await;
        assert!(text(&b.search_memory_impl("cursor", search_args(content)).await.expect("search")).contains(content));

        let r = b.update_memory_impl("cursor", update_args(id, Some(9.5), None)).await.expect("call");
        assert!(!is_error(&r), "the agent that found it changes it: {}", text(&r));
        let listed = text(&b.list_memories_impl("claude-code", list_all()).await.expect("list"));
        assert!(listed.contains("imp=9.5") && listed.contains(&format!("#{id} ")), "its author sees the change: {listed}");

        let r = b.delete_memory_impl("cursor", DeleteMemoryArgs { id, kind: None }).await.expect("call");
        assert!(!is_error(&r), "and deletes it: {}", text(&r));
        assert!(!text(&b.search_memory_impl("cursor", search_args(content)).await.expect("search")).contains(content));
    }

    #[tokio::test]
    async fn tool_descriptions_say_shared_memories_can_be_changed() {
        let (b, _d) = bridge().await;
        for name in ["delete_memory", "update_memory", "resolve_conflict", "restore_memory", "read_memory", "list_memories"] {
            let description = description(&b, name);
            assert!(!description.contains("Only your own") && !description.contains("read-only"), "{name}: {description}");
        }
        assert!(description(&b, "list_memories").contains("`by <agent>`"));
    }

    #[tokio::test]
    async fn memory_status_reports_the_sharing_of_the_agent() {
        let (b, d) = bridge().await;
        let status = |agent: &'static str| {
            let b = &b;
            async move { text(&b.memory_status_impl((agent.to_string(), AgentSource::Flag)).await.expect("status")) }
        };
        assert!(status("cursor").await.contains("shared: reads and changes every agent's memories\n"));
        hide(&d, "cursor", "claude-code");
        hide(&d, "cursor", "codex");
        assert!(status("cursor").await.contains("shared: reads and changes every agent's memories but claude-code's, codex's\n"));
        hide(&d, "cursor", "*");
        assert!(status("cursor").await.contains("shared: none (reads and changes no other agent's memories)\n"));
        std::fs::write(clawg_core::paths::sharing_file(d.path()), "{").unwrap();
        let t = status("cursor").await;
        assert!(t.contains("shared: none (sharing.json is not valid"), "{t}");
    }

    /// Rows written the way the previous version writes them — `scope =
    /// 'agent'`, the author in `agent_id` — are shared by the policy alone,
    /// and come out of hiding and unhiding exactly as they went in.
    #[tokio::test]
    async fn rows_of_the_previous_version_are_shared_untouched() {
        use clawg_core::memory::embedder::{EmbedRole, Embedder, FakeEmbedder};
        let mut store = None;
        let (b, d) = bridge_with(|runtime| {
            store = Some(runtime.store.clone());
            runtime
        })
        .await;
        let store = store.expect("store");
        let content = "the previous version saved that payments run on stripe";
        let embedding = FakeEmbedder::default().embed_with_role(content, EmbedRole::Passage).await.expect("embed");
        // Unit length, as every insert path stores it: a raw vector sits
        // farther than any cosine from the query and would score 0.
        let embedding = clawg_core::memory::vector::to_unit(&embedding).expect("unit");
        let bytes: Vec<u8> = embedding.iter().flat_map(|f| f.to_le_bytes()).collect();
        let snapshot = |store: Arc<clawg_core::memory::MemoryStore>| async move {
            store
                .conn_for_test()
                .call(|c| {
                    let mut stmt = c.prepare("SELECT id, scope, agent_id, project_id, status, content FROM memory ORDER BY id")?;
                    let rows = stmt.query_map([], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                            r.get::<_, String>(4)?,
                            r.get::<_, String>(5)?,
                        ))
                    })?;
                    rows.collect::<Result<Vec<_>, _>>()
                })
                .await
                .expect("snapshot")
        };
        for (agent, row_text) in [("claude-code", content), ("cursor", "cursor keeps its own notes")] {
            let (agent, row_text, bytes) = (agent.to_string(), row_text.to_string(), bytes.clone());
            store
                .conn_for_test()
                .call(move |c| {
                    c.execute(
                        "INSERT INTO memory (scope, agent_id, content, memory_type, source, created_at, created_by_type, \
                         created_by_ref, last_modified_at, last_accessed_at, importance, tier, status) \
                         VALUES ('agent', ?1, ?2, 'semantic_fact', 'chat', 0, 'user', ?1, 0, 0, 5.0, 3, 'active')",
                        (&agent, &row_text),
                    )
                    .and_then(|_| {
                        c.execute(
                            "INSERT INTO memory_vectors(rowid, embedding) VALUES ((SELECT max(id) FROM memory), ?1)",
                            (&bytes,),
                        )
                    })
                })
                .await
                .expect("seed");
        }
        let before = snapshot(store.clone()).await;

        let finds = || {
            let b = &b;
            async move { text(&b.search_memory_impl("cursor", search_args(content)).await.expect("search")) }
        };
        assert!(finds().await.contains(&format!(" by claude-code] {content}")), "shared with its author without a policy");
        hide(&d, "cursor", "claude-code");
        assert!(!finds().await.contains(content), "hidden");
        let mut policy = sharing::load(d.path()).unwrap();
        policy.unhide("cursor", "claude-code");
        sharing::save(d.path(), &policy).unwrap();
        assert!(finds().await.contains(content), "unhidden");

        assert_eq!(snapshot(store).await, before, "no row was rewritten by hiding or unhiding");
    }

    // ── reaching a restarted daemon ─────────────────────────────────────────

    /// An in-process daemon over a store of its own that publishes its port
    /// and token into `data_dir`, as `clawg serve` does, and can be stopped.
    struct Published {
        _store: tempfile::TempDir,
        stop: Option<tokio::sync::oneshot::Sender<()>>,
        served: tokio::task::JoinHandle<()>,
    }

    impl Published {
        async fn start(data_dir: &std::path::Path, token: &str) -> Self {
            Self::start_with(data_dir, token, |app| app).await
        }

        /// [`Published::start`] with its router wrapped by `wrap` first.
        async fn start_with(
            data_dir: &std::path::Path,
            token: &str,
            wrap: impl FnOnce(axum::Router) -> axum::Router,
        ) -> Self {
            let store = tempfile::tempdir().expect("tempdir");
            let (runtime, rx) = MemoryRuntime::new_for_test(store.path().to_path_buf()).await;
            tokio::spawn(runtime.ingest_worker(rx, tokio::sync::watch::channel(None).1));
            let (shutdown, _rx) = tokio::sync::watch::channel(false);
            let ctx = Arc::new(AppCtx {
                runtime,
                token: token.to_string(),
                profile: Profile::Dev,
                started_at: Instant::now(),
                shutdown,
                save_timeout: SAVE_CONFIRM_TIMEOUT,
                sessions: Default::default(),
                imports: Default::default(),
                usage: Default::default(),
            });
            Self::serve(data_dir, token, wrap(router(ctx))).await.with_store(store)
        }

        /// Serves `app` and publishes it, for a stub that is not a daemon.
        async fn serve(data_dir: &std::path::Path, token: &str, app: axum::Router) -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
            let port = listener.local_addr().expect("addr").port();
            let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
            let served = tokio::spawn(async move {
                let _ = axum::serve(listener, app)
                    .with_graceful_shutdown(async move {
                        let _ = stopped.await;
                    })
                    .await;
            });
            publish(data_dir, port, token);
            Self { _store: tempfile::tempdir().expect("tempdir"), stop: Some(stop), served }
        }

        /// Publishes a daemon that is gone: its port stays bound by the
        /// returned socket, which takes no connections. A port merely closed
        /// could be handed to another test's listener, and a bridge would
        /// reach that daemon instead and be refused its token.
        fn stopped(data_dir: &std::path::Path, token: &str) -> tokio::net::TcpSocket {
            let socket = tokio::net::TcpSocket::new_v4().expect("socket");
            socket.bind(([127, 0, 0, 1], 0).into()).expect("bind");
            let port = socket.local_addr().expect("addr").port();
            publish(data_dir, port, token);
            socket
        }

        fn with_store(mut self, store: tempfile::TempDir) -> Self {
            self._store = store;
            self
        }

        /// Returns once the port is closed and every connection to it is gone.
        async fn stop(mut self) {
            if let Some(stop) = self.stop.take() {
                let _ = stop.send(());
            }
            let _ = (&mut self.served).await;
        }
    }

    /// Writes the state and token files `clawg serve` leaves in `data_dir`.
    fn publish(data_dir: &std::path::Path, port: u16, token: &str) {
        crate::daemon::lifecycle::write_state(
            data_dir,
            &crate::daemon::lifecycle::DaemonState {
                pid: std::process::id(),
                port: Some(port),
                unix_socket: false,
                profile: "dev".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                started_at_ms: 0,
            },
        )
        .expect("write state");
        crate::daemon::lifecycle::write_token(data_dir, token).expect("write token");
    }

    /// A bridge that found its daemon through the files in `data_dir`.
    fn bridge_from(data_dir: &std::path::Path) -> ClawgMcp {
        let client = DaemonClient::from_data_dir(data_dir).expect("published daemon");
        ClawgMcp::with_project(client, Profile::Dev, None)
    }

    /// A stub that answers `/health` like a daemon and every other route with
    /// `status`, counting the requests each path got.
    fn counting_stub(
        status: axum::http::StatusCode,
    ) -> (axum::Router, Arc<std::sync::Mutex<std::collections::HashMap<String, usize>>>) {
        let hits: Arc<std::sync::Mutex<std::collections::HashMap<String, usize>>> = Arc::default();
        let counted = Arc::clone(&hits);
        let app = axum::Router::new()
            .route(
                "/health",
                axum::routing::get(|| async {
                    axum::Json(serde_json::json!({
                        "status": "ok", "version": env!("CARGO_PKG_VERSION"), "profile": "dev",
                        "pid": 1, "embedder": "ready", "uptime_s": 0
                    }))
                }),
            )
            .fallback(move |uri: axum::http::Uri| {
                let counted = Arc::clone(&counted);
                async move {
                    *counted.lock().unwrap().entry(uri.path().to_string()).or_default() += 1;
                    (status, axum::Json(serde_json::json!({ "error": "stub" })))
                }
            });
        (app, hits)
    }

    #[tokio::test]
    async fn a_restarted_daemon_is_reached_with_its_new_token() {
        let data = tempfile::tempdir().expect("tempdir");
        let a = Published::start(data.path(), "token-of-a").await;
        let b = bridge_from(data.path());
        assert!(!is_error(&b.save_here("agent", save_args("before the restart")).await.unwrap()));

        a.stop().await;
        let _b_daemon = Published::start(data.path(), "token-of-b").await;

        let saved = b.save_here("agent", save_args("the deploy runs on fridays")).await.unwrap();
        assert!(!is_error(&saved), "{}", text(&saved));
        let found = b.search_memory_impl("agent", search_args("the deploy runs on fridays")).await.unwrap();
        assert!(!is_error(&found), "{}", text(&found));
        assert!(text(&found).contains("the deploy runs on fridays"), "{}", text(&found));
    }

    #[tokio::test]
    async fn memory_status_after_a_restart_reports_the_new_daemon() {
        let data = tempfile::tempdir().expect("tempdir");
        let a = Published::start(data.path(), "token-of-a").await;
        let b = bridge_from(data.path());
        a.stop().await;
        let _b_daemon = Published::start(data.path(), "token-of-b").await;

        let status = b.memory_status_impl(("agent".into(), AgentSource::Flag)).await.unwrap();
        assert!(!is_error(&status), "{}", text(&status));
        assert!(text(&status).contains("\"status\": \"ok\""), "{}", text(&status));
    }

    #[tokio::test]
    async fn a_refused_token_is_reread_once() {
        let data = tempfile::tempdir().expect("tempdir");
        let (app, hits) = counting_stub(axum::http::StatusCode::UNAUTHORIZED);
        let _stub = Published::serve(data.path(), "any", app).await;
        let b = bridge_from(data.path());

        let saved = b.save_here("agent", save_args("refused twice")).await.unwrap();
        assert!(is_error(&saved));
        let hits = hits.lock().unwrap().clone();
        assert_eq!(hits.get("/v1/memories"), Some(&2), "{hits:?}");
    }

    #[tokio::test]
    async fn an_error_the_daemon_answered_reaches_it_once() {
        let data = tempfile::tempdir().expect("tempdir");
        let (app, hits) = counting_stub(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        let _stub = Published::serve(data.path(), "any", app).await;
        let b = bridge_from(data.path());

        let saved = b.save_here("agent", save_args("failed once")).await.unwrap();
        assert!(is_error(&saved));
        let hits = hits.lock().unwrap().clone();
        assert_eq!(hits.get("/v1/memories"), Some(&1), "{hits:?}");
    }

    #[tokio::test]
    async fn a_daemon_that_comes_up_after_the_start_gave_up_is_used() {
        let data = tempfile::tempdir().expect("tempdir");
        let (outcome, handle) = ClientHandle::pending(Duration::from_millis(50), data.path().to_path_buf());
        let b = ClawgMcp::with_handle(handle, Profile::Dev, None);
        outcome
            .send(crate::mcp::startup::Startup::Failed(Arc::new(ClientError::StartTimeout(Duration::from_secs(60)))))
            .ok();
        let gave_up = b.memory_status_impl(("agent".into(), AgentSource::Flag)).await.unwrap();
        assert!(text(&gave_up).contains("clawg status"), "{}", text(&gave_up));

        let _late = Published::start(data.path(), "late-token").await;
        let status = b.memory_status_impl(("agent".into(), AgentSource::Flag)).await.unwrap();
        assert!(!is_error(&status), "{}", text(&status));
    }

    #[tokio::test]
    async fn a_daemon_stopped_mid_session_is_reported_without_starting_one() {
        let data = tempfile::tempdir().expect("tempdir");
        let _gone = Published::stopped(data.path(), "token-of-a");
        let b = bridge_from(data.path());

        let saved = b.save_here("agent", save_args("nobody hears this")).await.unwrap();
        assert!(is_error(&saved));
        let t = text(&saved);
        assert!(t.contains("may have been stopped or updated") && t.contains("clawg serve"), "{t}");
        let left = DaemonClient::from_data_dir(data.path()).expect("files");
        assert!(left.health().await.is_err(), "no daemon was started");
    }

    #[tokio::test]
    async fn the_refused_token_text_does_not_say_to_delete_it() {
        let data = tempfile::tempdir().expect("tempdir");
        let (app, _hits) = counting_stub(axum::http::StatusCode::UNAUTHORIZED);
        let _stub = Published::serve(data.path(), "any", app).await;
        let b = bridge_from(data.path());

        let t = text(&b.list_memories_impl("agent", list_all()).await.unwrap());
        assert!(!t.contains("delete the token file"), "{t}");
        assert!(t.contains("even after re-reading it"), "{t}");
    }

    #[tokio::test]
    async fn a_project_registration_the_old_daemon_refused_is_sent_to_the_new_one() {
        let data = tempfile::tempdir().expect("tempdir");
        let registered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = Arc::clone(&registered);
        let _daemon = Published::start_with(data.path(), "token-of-the-new-daemon", move |app| {
            app.layer(axum::middleware::from_fn(move |req: axum::extract::Request, next: axum::middleware::Next| {
                let counted = Arc::clone(&counted);
                async move {
                    let projects = req.uri().path() == "/v1/projects";
                    let response = next.run(req).await;
                    if projects && response.status().is_success() {
                        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    response
                }
            }))
        })
        .await;
        // What a bridge holds after its daemon restarted: the right address,
        // the old token.
        let current = DaemonClient::from_data_dir(data.path()).expect("files");
        let stale = DaemonClient::new(current.base_url(), "token-of-the-old-daemon", data.path().to_path_buf());
        // A root on disk: the bridge's own root is registered to be indexed,
        // and the daemon refuses that for a directory that does not exist.
        let repo = tempfile::tempdir().expect("tempdir");
        let b = ClawgMcp::with_project(stale, Profile::Dev, Some(ProjectIdentity::resolve(repo.path())));

        let saved = b.save_here("agent", save_args("registered after all")).await.unwrap();
        assert!(!is_error(&saved), "{}", text(&saved));
        assert_eq!(registered.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    // ── projects by name ────────────────────────────────────────────────────

    #[tokio::test]
    async fn saving_to_a_project_by_name_creates_it() {
        let (b, _d) = bridge().await;

        let saved = b.save_here("a", SaveMemoryArgs { project: Some("ideas de producto".into()), ..save_args("A pricing page for teams") }).await.unwrap();

        assert!(!is_error(&saved), "{}", text(&saved));
        let client = b.client.get().await.expect("daemon");
        let ideas = client.resolve_project("ideas de producto", false, false, Born::Agent).await.unwrap();
        let id = ideas.project_id.clone().expect("created");
        assert!(id.starts_with("ideas-de-producto-") && ideas.folders.is_empty(), "{ideas:?}");
        assert_eq!(rows_in(&b, &id).await, 1);
        let there = b
            .search_memory_impl("a", SearchMemoryArgs { project: Some("Ideas de producto".into()), ..search_args("A pricing page for teams") })
            .await
            .unwrap();
        assert!(text(&there).contains("A pricing page for teams"), "{}", text(&there));
        let here = b.search_memory_impl("a", search_args("A pricing page for teams")).await.unwrap();
        assert!(!text(&here).contains("A pricing page for teams"), "{}", text(&here));
    }

    #[tokio::test]
    async fn a_similar_name_is_answered_with_its_candidates() {
        let (b, _d) = bridge().await;
        let first = b.save_here("a", SaveMemoryArgs { project: Some("mi-app".into()), ..save_args("The app ships weekly") }).await.unwrap();
        assert!(!is_error(&first), "{}", text(&first));
        let client = b.client.get().await.expect("daemon");
        let app = client.resolve_project("mi-app", false, false, Born::Agent).await.unwrap().project_id.expect("an id");

        let refused = b.save_here("a", SaveMemoryArgs { project: Some("Mi App".into()), ..save_args("The app ships daily") }).await.unwrap();

        assert!(is_error(&refused), "{}", text(&refused));
        assert!(text(&refused).starts_with("not saved: no project is named \"Mi App\""), "{}", text(&refused));
        assert!(text(&refused).contains(&format!("{app} \"mi-app\"")) && text(&refused).contains("new_project"), "{}", text(&refused));
        assert_eq!(rows_in(&b, &app).await, 1, "nothing was saved");
        let apart = b
            .save_here("a", SaveMemoryArgs { project: Some("Mi App".into()), new_project: Some(true), ..save_args("The app ships daily") })
            .await
            .unwrap();
        assert!(!is_error(&apart), "{}", text(&apart));
        let search = b.search_memory_impl("a", SearchMemoryArgs { project: Some("MiApp".into()), ..search_args("ships") }).await.unwrap();
        assert!(is_error(&search) && text(&search).contains("Ask the user which one"), "a search never creates: {}", text(&search));
        let lonely = b.save_here("a", SaveMemoryArgs { new_project: Some(true), ..save_args("orphan") }).await.unwrap();
        assert!(is_error(&lonely) && text(&lonely).contains("new_project goes with project"), "{}", text(&lonely));
    }

    #[tokio::test]
    async fn project_and_project_path_are_refused_together() {
        let (b, _d) = bridge().await;
        let both = || (Some("ideas".to_string()), Some("/work/app".to_string()));
        let (project, project_path) = both();

        let saved = b.save_here("a", SaveMemoryArgs { project, project_path, ..save_args("x") }).await.unwrap();
        assert_eq!((is_error(&saved), text(&saved)), (true, "pass project or project_path, not both".to_string()));
        let (project, project_path) = both();
        let found = b.search_memory_impl("a", SearchMemoryArgs { project, project_path, ..search_args("x") }).await.unwrap();
        assert!(is_error(&found), "{}", text(&found));
        let (project, project_path) = both();
        let recalled = b.recall_context_impl("a", RecallContextArgs { query: "x".into(), project_path, project, budget: None }).await.unwrap();
        assert!(is_error(&recalled), "{}", text(&recalled));
        let moved = UpdateMemoryArgs { to_project: Some("ideas".into()), clear_project: true, ..update_args(1, None, None) };
        let moved = b.update_memory_impl("a", moved).await.unwrap();
        assert_eq!(text(&moved), "pass one of to_project_path, to_project or clear_project");
        let client = b.client.get().await.expect("daemon");
        assert_eq!(client.resolve_project("ideas", false, false, Born::Agent).await.unwrap().project_id, None, "nothing was created");
    }

    #[tokio::test]
    async fn a_save_for_every_project_has_no_project() {
        let (b, _d) = bridge().await;
        let general = SaveMemoryArgs {
            memory_type: Some("user_preference".into()),
            all_projects: Some(true),
            ..save_args("Answer in short sentences")
        };

        let saved = b.save_here("agent-a", general).await.expect("save");

        let id: i64 = text(&saved).strip_prefix("saved #").and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("{}", text(&saved)));
        assert_eq!(project_of(&b, id).await, None, "every project reads a row of none");
        let here = saved_id(&b, "agent-a", "The release job signs SHA256SUMS").await;
        assert_eq!(project_of(&b, here).await.as_deref(), Some(test_project().id.as_str()), "without it, the bridge's project");
    }

    #[tokio::test]
    async fn all_projects_goes_without_a_project() {
        let (b, _d) = bridge().await;
        for (lang, refusal) in [
            (Lang::En, "all_projects saves without a project: pass it without project or project_path"),
            (Lang::Es, "all_projects guarda sin proyecto: pásalo sin project ni project_path"),
        ] {
            let b = b.clone().with_language(Some(lang));
            for args in [
                SaveMemoryArgs { all_projects: Some(true), project: Some("ideas".into()), ..save_args("x") },
                SaveMemoryArgs { all_projects: Some(true), project_path: Some("/work/app".into()), ..save_args("x") },
            ] {
                let r = b.save_here("a", args).await.unwrap();
                assert_eq!((is_error(&r), text(&r)), (true, refusal.to_string()), "{lang:?}");
            }
        }
        let client = b.client.get().await.expect("daemon");
        assert_eq!(client.resolve_project("ideas", false, false, Born::Agent).await.unwrap().project_id, None, "nothing was created");
    }

    #[tokio::test]
    async fn searching_the_docs_of_a_project_without_a_folder_says_so() {
        let (b, _d) = bridge().await;
        b.save_here("a", SaveMemoryArgs { project: Some("ideas".into()), ..save_args("An idea") }).await.unwrap();
        let client = b.client.get().await.expect("daemon");
        let ideas = client.resolve_project("ideas", false, false, Born::Agent).await.unwrap().project_id.expect("an id");

        let found = b.search_project_impl(SearchProjectArgs { query: "anything".into(), limit: None, project_path: None, project: Some("ideas".into()) }).await.unwrap();

        assert!(is_error(&found), "{}", text(&found));
        assert_eq!(text(&found), format!("project {ideas} has no folder on this machine, so it has no files to search"));
    }

    #[tokio::test]
    async fn answer_suggestion_says_what_it_did() {
        let (b, _d, store) = bridge_with_store(test_project()).await;
        let client = b.client.get().await.expect("daemon");
        let own = client.register_project(&test_project().root, None, &[], false).await.expect("register").project_id;
        b.save_here("a", SaveMemoryArgs { project: Some("copia".into()), ..save_args("The copy keeps its own config") }).await.unwrap();
        let copy = client.resolve_project("copia", false, false, Born::Agent).await.unwrap().project_id.expect("an id");
        let (one, two) = (own.clone(), copy.clone());
        store
            .conn_for_test()
            .call(move |c| {
                c.execute("INSERT INTO project_suggestion (project_id, other_id, reason, created_at) VALUES (?1, ?2, 'root_commit', 1)", [two, one])
            })
            .await
            .unwrap();
        let ask = |answer: &str, user_answered: bool| AnswerSuggestionArgs {
            other: copy.clone(),
            answer: answer.into(),
            reason: "they are the same app".into(),
            user_answered,
            project: None,
        };

        let unasked = b.answer_suggestion_impl(ask("merge", false)).await.unwrap();
        assert!(is_error(&unasked) && text(&unasked).contains("user_answered"), "{}", text(&unasked));
        let merged = b.answer_suggestion_impl(ask("merge", true)).await.unwrap();
        assert!(!is_error(&merged), "{}", text(&merged));
        assert!(
            text(&merged).starts_with(&format!("merged project {copy} into {own} (merge "))
                && text(&merged).contains("`clawg projects merge --undo "),
            "{}",
            text(&merged)
        );
        assert_eq!(rows_in(&b, &own).await, 1, "what was saved in the other is here now");
        let again = b.answer_suggestion_impl(ask("apart", true)).await.unwrap();
        assert!(is_error(&again), "a tombstone has no suggestion left: {}", text(&again));
    }
    // ── the subfolders of a monorepo ────────────────────────────────────────

    /// A repository with `apps/web/src` and `apps/webapp`, by canonical name.
    fn monorepo() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let mono = strip_verbatim(&std::fs::canonicalize(dir.path()).expect("canonicalize")).join("mono");
        for sub in [".git", "apps/web/src", "apps/webapp"] {
            std::fs::create_dir_all(mono.join(sub)).expect("the checkout");
        }
        (dir, mono)
    }

    /// Declares `apps/web` of `mono` as the project `web`, and answers its id.
    async fn declare_web(b: &ClawgMcp, mono: &std::path::Path) -> String {
        let client = b.client.get().await.expect("daemon");
        let web = client.resolve_project("web", true, false, Born::User).await.unwrap().project_id.expect("an id");
        let declared = client.locate_project("web", &mono.join("apps").join("web"), true).await.expect("declare");
        assert_eq!(declared.project_id, web);
        web
    }

    async fn project_of_root(b: &ClawgMcp, mono: &std::path::Path) -> String {
        let client = b.client.get().await.expect("daemon");
        client.register_project(mono, None, &[], false).await.expect("register").project_id
    }

    #[tokio::test]
    async fn a_bridge_in_a_declared_subfolder_saves_into_its_project() {
        let (_repo, mono) = monorepo();
        let (b, _d) = bridge_at(Some(ProjectIdentity::resolve(&mono.join("apps").join("web"))), |r| r).await;
        let web = declare_web(&b, &mono).await;
        let at_root = ClawgMcp::with_project(b.client.get().await.expect("daemon"), Profile::Dev, Some(ProjectIdentity::resolve(&mono)));

        let saved = b.save_here("a", save_args("The web app renders on the server")).await.unwrap();
        let other = at_root.save_here("a", save_args("The monorepo builds with one workspace")).await.unwrap();

        assert!(!is_error(&saved) && !is_error(&other), "{} {}", text(&saved), text(&other));
        let m = project_of_root(&b, &mono).await;
        assert_eq!((rows_in(&b, &web).await, rows_in(&b, &m).await), (1, 1), "each in the project of where its bridge works");
    }

    #[tokio::test]
    async fn a_project_path_in_a_declared_subfolder_goes_to_its_project() {
        let (_repo, mono) = monorepo();
        let (b, _d) = bridge_at(Some(ProjectIdentity::resolve(&mono)), |r| r).await;
        let web = declare_web(&b, &mono).await;
        let path = |sub: &str| Some(mono.join(sub).to_string_lossy().into_owned());

        for (sub, content) in [("apps/web/src", "The web app renders on the server"), ("apps/webapp", "The web app shell is static")] {
            let saved = b.save_here("a", SaveMemoryArgs { project_path: path(sub), ..save_args(content) }).await.unwrap();
            assert!(!is_error(&saved), "{}", text(&saved));
        }

        let m = project_of_root(&b, &mono).await;
        assert_eq!((rows_in(&b, &web).await, rows_in(&b, &m).await), (1, 1), "apps/webapp is not inside apps/web");
    }

    #[tokio::test]
    async fn a_bridge_registers_each_path_of_a_root_once() {
        let (_repo, mono) = monorepo();
        let (b, _d) = bridge_at(Some(ProjectIdentity::resolve(&mono)), |r| r).await;
        let web = declare_web(&b, &mono).await;
        let m = project_of_root(&b, &mono).await;
        let path = |sub: &str| Some(mono.join(sub).to_string_lossy().into_owned());
        let save = |sub: &'static str, content: &'static str| {
            b.save_here("a", SaveMemoryArgs { project_path: path(sub), ..save_args(content) })
        };
        save("apps/web", "The web app renders on the server").await.unwrap();
        let client = b.client.get().await.expect("daemon");
        client.locate_project(&m, &mono.join("apps").join("web"), true).await.expect("take the declaration away");

        save("apps/web", "The web app caches its pages").await.unwrap();
        save("apps/web/src", "The web app entry point is main.ts").await.unwrap();

        assert_eq!(rows_in(&b, &web).await, 2, "the path was registered once, with the project it had then");
        assert_eq!(rows_in(&b, &m).await, 1, "another path of the root is registered on its own");
    }

    // ── the folders the client has open ─────────────────────────────────────

    /// A checkout named `name` under `base`, with a README naming `name`.
    fn checkout(base: &std::path::Path, name: &str) -> ProjectIdentity {
        let root = base.join(name);
        std::fs::create_dir_all(root.join(".git")).expect(".git");
        std::fs::write(root.join("README.md"), format!("# {name}\nThe {name} checkout.\n")).expect("readme");
        ProjectIdentity::resolve(&root)
    }

    /// Three checkouts under one temporary directory.
    fn three_checkouts() -> (tempfile::TempDir, ProjectIdentity, ProjectIdentity, ProjectIdentity) {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = std::fs::canonicalize(dir.path()).expect("canonicalize");
        let (alpha, beta, gamma) = (checkout(&base, "alpha"), checkout(&base, "beta"), checkout(&base, "gamma"));
        (dir, alpha, beta, gamma)
    }

    /// What every checkout holds, and what the searches below ask.
    const DEPLOY: &str = "the deploy script lives in scripts/deploy.sh";

    /// Saves [`DEPLOY`] straight to the daemon in `project`, as another
    /// session would have, and returns its id.
    async fn seed_in(b: &ClawgMcp, project: &ProjectIdentity) -> i64 {
        seed_under(b, &project.id).await
    }

    /// [`seed_in`] by the project's id.
    async fn seed_under(b: &ClawgMcp, project_id: &str) -> i64 {
        let client = b.client.get().await.expect("daemon");
        let saved = client
            .save(SaveArgs {
                content: DEPLOY.into(),
                agent_id: "a".into(),
                project_id: Some(project_id.to_string()),
                memory_type: None,
                importance: None,
                derived_from: Vec::new(),
                topic_key: None,
                user_stated: false,
            })
            .await
            .expect("seed");
        match saved {
            SaveOutcome::Saved { memories, .. } => memories[0].id,
            other => panic!("not saved: {other:?}"),
        }
    }

    /// One memory in each checkout, every one answering [`DEPLOY`], by id.
    async fn one_in_each(b: &ClawgMcp, projects: &[&ProjectIdentity]) -> Vec<i64> {
        let mut ids = Vec::new();
        for project in projects {
            ids.push(seed_in(b, project).await);
        }
        ids
    }

    /// Whether the hit `#id` is in a search's answer.
    fn shows(found: &str, id: i64) -> bool {
        found.contains(&format!("#{id} "))
    }

    fn folders(projects: &[&ProjectIdentity]) -> Vec<PathBuf> {
        projects.iter().map(|p| p.root.clone()).collect()
    }

    async fn memory_rows(b: &ClawgMcp) -> usize {
        let client = b.client.get().await.expect("daemon");
        client.list(ListArgs { kind: Some("memory".into()), ..Default::default() }).await.expect("list").len()
    }

    #[tokio::test]
    async fn a_save_that_names_no_project_is_refused_with_the_open_folders() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let (b, _d) = bridge().await;

        let refused = b.with_roots(folders(&[&alpha, &beta])).save_memory_impl("a", save_args("the deploy runs on fridays")).await.unwrap();

        let out = text(&refused);
        assert!(is_error(&refused), "{out}");
        assert!(out.starts_with("not saved: "), "{out}");
        for named in [&alpha.root.display().to_string(), &beta.root.display().to_string(), "project_path", "project", "all_projects"] {
            assert!(out.contains(named), "{named} in {out}");
        }
        assert_eq!(memory_rows(&b).await, 0, "the daemon was not called");
    }

    #[tokio::test]
    async fn a_save_without_roots_offers_the_directory() {
        let (b, _d) = bridge().await;

        let refused = b.save_memory_impl("a", save_args("the deploy runs on fridays")).await.unwrap();

        let out = text(&refused);
        assert!(is_error(&refused), "{out}");
        assert!(out.contains(&test_project().root.display().to_string()), "{out}");
        assert_eq!(memory_rows(&b).await, 0);
        let es = bridge().await.0.with_language(Some(Lang::Es));
        let refused = text(&es.save_memory_impl("a", save_args("el deploy corre los viernes")).await.unwrap());
        assert!(refused.starts_with("no se guardó: ") && refused.contains("project_path"), "{refused}");
    }

    #[tokio::test]
    async fn a_save_with_a_blank_project_names_no_project() {
        let (b, _d) = bridge().await;

        for blank in ["", "   "] {
            let refused =
                b.save_memory_impl("a", SaveMemoryArgs { project: Some(blank.into()), ..save_args("the deploy runs on fridays") }).await.unwrap();

            let out = text(&refused);
            assert!(is_error(&refused) && out.starts_with("not saved: say which project"), "{blank:?}: {out}");
        }
        assert_eq!(memory_rows(&b).await, 0);
    }

    #[tokio::test]
    async fn a_save_with_no_open_folder_asks_for_the_project_folder() {
        let (b, _d) = bridge_at(None, |r| r).await;

        let refused = b.save_memory_impl("a", save_args("the deploy runs on fridays")).await.unwrap();

        let out = text(&refused);
        assert!(is_error(&refused), "{out}");
        assert!(out.contains("project_path with the project's folder"), "{out}");
        assert_eq!(memory_rows(&b).await, 0);
    }

    #[tokio::test]
    async fn a_search_with_one_root_reads_its_project() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let (b, _d) = bridge().await;
        let ids = one_in_each(&b, &[&alpha, &beta]).await;

        let found = text(&b.with_roots(folders(&[&alpha])).search_memory_impl("a", search_args(DEPLOY)).await.unwrap());

        assert!(shows(&found, ids[0]) && !shows(&found, ids[1]), "{found}");
        assert!(!found.contains("project="), "a search of one project names none: {found}");
    }

    #[tokio::test]
    async fn a_search_with_several_roots_reads_all_of_them_and_names_each() {
        let (_dir, alpha, beta, gamma) = three_checkouts();
        let (b, _d) = bridge().await;
        let ids = one_in_each(&b, &[&alpha, &beta, &gamma]).await;

        let found = text(&b.with_roots(folders(&[&alpha, &beta])).search_memory_impl("a", search_args(DEPLOY)).await.unwrap());

        let line = |id: i64| found.lines().find(|l| shows(l, id)).map(str::to_string);
        assert!(line(ids[0]).is_some_and(|l| l.contains(&format!(" project={}]", alpha.id))), "{found}");
        assert!(line(ids[1]).is_some_and(|l| l.contains(&format!(" project={}]", beta.id))), "{found}");
        assert!(line(ids[2]).is_none(), "{found}");
    }

    #[tokio::test]
    async fn a_search_without_roots_reads_the_directory() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let (b, _d) = bridge_at(Some(alpha.clone()), |r| r).await;
        let ids = one_in_each(&b, &[&alpha, &beta]).await;

        let found = text(&b.search_memory_impl("a", search_args(DEPLOY)).await.unwrap());

        assert!(shows(&found, ids[0]) && !shows(&found, ids[1]), "{found}");
    }

    #[tokio::test]
    async fn a_bridge_started_in_the_home_directory_registers_no_project() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let home = tempfile::tempdir().expect("home");
        let home_root = ProjectIdentity::resolve(home.path()).root;
        let (mut b, _d) = bridge_at(Some(ProjectIdentity::resolve(&home_root)), |r| r).await;
        b.home = Some(home_root);
        let ids = one_in_each(&b, &[&alpha, &beta]).await;

        let found = text(&b.search_memory_impl("a", search_args(DEPLOY)).await.unwrap());

        assert!(shows(&found, ids[0]) && shows(&found, ids[1]), "no project reads every one: {found}");
        assert!(b.registered.lock().await.is_empty(), "home was registered as a project");
    }

    #[tokio::test]
    async fn a_one_project_tool_asks_which_folder_when_several_are_open() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let (b, _d) = bridge().await;
        let open = b.with_roots(folders(&[&alpha, &beta]));
        let recall = RecallContextArgs { query: "deploys".into(), project_path: None, project: None, budget: None };
        let docs = SearchProjectArgs { query: "deploys".into(), limit: None, project_path: None, project: None };
        let answer = AnswerSuggestionArgs {
            other: "x".into(),
            answer: "apart".into(),
            reason: "they are two".into(),
            user_answered: true,
            project: None,
        };

        let answers = [
            ("recall_context", open.recall_context_impl("a", recall).await.unwrap()),
            ("synthesize", open.synthesize_impl("a", SynthesizeArgs::default()).await.unwrap()),
            ("search_project", open.search_project_impl(docs).await.unwrap()),
            ("answer_suggestion", open.answer_suggestion_impl(answer).await.unwrap()),
        ];

        for (tool, answered) in answers {
            let out = text(&answered);
            assert!(is_error(&answered), "{tool}: {out}");
            for named in [&alpha.root.display().to_string(), &beta.root.display().to_string(), "search_memory", tool] {
                assert!(out.contains(named), "{tool} names {named}: {out}");
            }
        }
    }

    #[tokio::test]
    async fn memory_status_counts_every_project_with_several_folders() {
        let (_dir, alpha, beta, gamma) = three_checkouts();
        let mut store = None;
        let (b, _d) = bridge_with(|runtime| {
            store = Some(runtime.store.clone());
            runtime
        })
        .await;
        let in_c = |content: &'static str| {
            let b = b.clone();
            let path = Some(gamma.root.display().to_string());
            async move {
                let saved = b.save_memory_impl("a", SaveMemoryArgs { project_path: path, ..save_args(content) }).await.expect("save");
                text(&saved).strip_prefix("saved #").and_then(|n| n.parse::<i64>().ok()).expect("an id")
            }
        };
        let (old, new) = (in_c("the cache expires after one hour").await, in_c("the cache expires after one day").await);
        store
            .expect("the runtime's store")
            .conn_for_test()
            .call(move |conn| {
                conn.execute(
                    "INSERT INTO memory_conflict (new_id, old_id, distance, state, created_at) VALUES (?1, ?2, 0.3, 'escalated', 1)",
                    [new, old],
                )
            })
            .await
            .expect("note the pair");
        let status = |roots: Vec<PathBuf>| {
            let b = b.with_roots(roots);
            async move { text(&b.memory_status_impl(("a".to_string(), AgentSource::Flag)).await.expect("status")) }
        };

        let one = status(folders(&[&alpha])).await;
        let several = status(folders(&[&alpha, &beta])).await;

        assert!(one.ends_with("\nconflict candidates: none open"), "the pair is of another project: {one}");
        assert!(several.ends_with("\nconflict candidates: 1 waiting for the user; list_memories with conflicts lists them"), "{several}");
    }

    #[tokio::test]
    async fn the_open_subfolders_of_one_repository_are_each_its_own_project() {
        let (_repo, mono) = monorepo();
        let (b, _d) = bridge().await;
        let web = declare_web(&b, &mono).await;
        let m = project_of_root(&b, &mono).await;
        let (web_dir, webapp_dir) = (mono.join("apps").join("web"), mono.join("apps").join("webapp"));
        let ids = [seed_under(&b, &web).await, seed_under(&b, &m).await];
        let open = b.with_roots(vec![web_dir.clone(), webapp_dir.clone()]);

        let found = text(&open.search_memory_impl("a", search_args(DEPLOY)).await.unwrap());
        let recall = RecallContextArgs { query: "deploys".into(), project_path: None, project: None, budget: None };
        let refused = open.recall_context_impl("a", recall).await.unwrap();

        assert!(shows(&found, ids[0]) && shows(&found, ids[1]), "both projects are searched: {found}");
        assert!(found.contains(&format!(" project={web}]")) && found.contains(&format!(" project={m}]")), "{found}");
        assert!(is_error(&refused), "{}", text(&refused));
        for named in [web_dir.display().to_string(), webapp_dir.display().to_string()] {
            assert!(text(&refused).contains(&named), "{named} in {}", text(&refused));
        }
    }

    #[tokio::test]
    async fn two_open_folders_of_one_project_count_once() {
        let (_repo, mono) = monorepo();
        let (b, _d) = bridge().await;
        let id = seed_under(&b, &project_of_root(&b, &mono).await).await;
        let open = b.with_roots(vec![mono.clone(), mono.join("apps").join("webapp")]);

        let found = text(&open.search_memory_impl("a", search_args(DEPLOY)).await.unwrap());
        let recall = RecallContextArgs { query: "deploys".into(), project_path: None, project: None, budget: None };
        let recalled = open.recall_context_impl("a", recall).await.unwrap();

        assert!(shows(&found, id) && !found.contains("project="), "one project names none: {found}");
        assert!(!is_error(&recalled), "{}", text(&recalled));
    }

    #[tokio::test]
    async fn read_memory_shows_the_key_of_a_row_in_any_open_folder() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let (b, _d) = bridge().await;
        let saved = b
            .save_memory_impl(
                "a",
                SaveMemoryArgs {
                    project_path: Some(beta.root.display().to_string()),
                    topic_key: Some("deploy/day".into()),
                    ..save_args("deploys happen on tuesdays")
                },
            )
            .await
            .unwrap();
        let id: i64 = text(&saved).strip_prefix("saved #").and_then(|n| n.parse().ok()).expect("an id");
        let read = |roots: Vec<PathBuf>| {
            let b = b.with_roots(roots);
            async move { text(&b.read_memory_impl("a", ReadMemoryArgs { id, kind: None }).await.unwrap()) }
        };

        let both = read(folders(&[&alpha, &beta])).await;
        let other = read(folders(&[&alpha])).await;

        assert!(both.contains("topic=deploy/day"), "{both}");
        assert!(!other.contains("topic="), "a save from alpha would not revise it: {other}");
    }

    #[tokio::test]
    async fn a_root_the_client_declares_is_indexed_like_the_directory() {
        let (_dir, alpha, _beta, _gamma) = three_checkouts();
        let (b, _d, store) = bridge_with_store(test_project()).await;

        b.with_roots(folders(&[&alpha])).search_memory_impl("a", search_args(DEPLOY)).await.unwrap();

        assert_eq!(index_docs_of(&store, &alpha.id).await, Some(1));
    }

    #[tokio::test]
    async fn a_folder_named_before_it_was_open_is_indexed_once_open() {
        let (_dir, alpha, _beta, _gamma) = three_checkouts();
        let (b, _d, store) = bridge_with_store(test_project()).await;
        let saved = b
            .save_memory_impl("a", SaveMemoryArgs { project_path: Some(alpha.root.display().to_string()), ..save_args(DEPLOY) })
            .await
            .unwrap();
        assert!(!is_error(&saved), "{}", text(&saved));
        assert_eq!(index_docs_of(&store, &alpha.id).await, Some(0), "a folder that is not open is only a label");

        b.with_roots(folders(&[&alpha])).search_memory_impl("a", search_args(DEPLOY)).await.unwrap();

        assert_eq!(index_docs_of(&store, &alpha.id).await, Some(1));
    }

    // ── the folders the client has open, over the wire ──────────────────────

    /// What a test client answers to `roots/list`: its folders, or an error.
    #[derive(Clone)]
    struct Roots {
        folders: Arc<std::sync::Mutex<Result<Vec<String>, ()>>>,
        asked: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Roots {
        fn answering(folders: Result<Vec<String>, ()>) -> Self {
            Self { folders: Arc::new(std::sync::Mutex::new(folders)), asked: Arc::default() }
        }

        fn open(folders: &[&ProjectIdentity]) -> Self {
            let roots = Self::answering(Ok(Vec::new()));
            roots.set(folders);
            roots
        }

        fn set(&self, folders: &[&ProjectIdentity]) {
            *self.folders.lock().unwrap() = Ok(folders.iter().map(|f| f.root.display().to_string()).collect());
        }

        fn failing() -> Self {
            Self::answering(Err(()))
        }

        fn asked(&self) -> usize {
            self.asked.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl Session {
        /// A legacy session whose client declares `roots` and answers each
        /// `roots/list` with what `roots` holds at that moment.
        async fn with_roots(b: &ClawgMcp, roots: &Roots) -> Self {
            let mut session = Self::open(b);
            session.roots = Some(roots.clone());
            let reply = session
                .request(
                    "initialize",
                    serde_json::json!({
                        "protocolVersion": "2025-06-18",
                        "capabilities": { "roots": { "listChanged": false } },
                        "clientInfo": { "name": "roots-host", "version": "0" }
                    }),
                )
                .await;
            assert!(reply["result"].is_object(), "{reply}");
            session
        }

        /// A tool call's text and whether it is an error.
        async fn call_tool(&mut self, tool: &str, arguments: serde_json::Value) -> (bool, String) {
            let reply = self.request("tools/call", serde_json::json!({ "name": tool, "arguments": arguments })).await;
            let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string();
            (reply["result"]["isError"] == true, text)
        }
    }

    #[tokio::test]
    async fn the_roots_are_asked_on_each_call() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let (b, _d) = bridge().await;
        let ids = one_in_each(&b, &[&alpha, &beta]).await;
        let roots = Roots::open(&[&alpha]);
        let mut session = Session::with_roots(&b, &roots).await;

        let (_, found) = session.call_tool("search_memory", serde_json::json!({ "query": DEPLOY })).await;
        roots.set(&[&alpha, &beta]);
        let (refused, said) = session.call_tool("save_memory", serde_json::json!({ "content": "deploys happen on tuesdays" })).await;

        assert!(shows(&found, ids[0]) && !shows(&found, ids[1]), "{found}");
        assert!(refused, "{said}");
        assert!(said.contains(&alpha.root.display().to_string()) && said.contains(&beta.root.display().to_string()), "{said}");
        assert_eq!(roots.asked(), 2, "once per call, without list_changed");
    }

    #[tokio::test]
    async fn a_client_without_roots_is_not_asked() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let (b, _d) = bridge_at(Some(alpha.clone()), |r| r).await;
        let ids = one_in_each(&b, &[&alpha, &beta]).await;
        let roots = Roots::open(&[&beta]);
        let mut session = Session::open(&b);
        session.roots = Some(roots.clone());
        session.initialize("plain-host").await;

        let (_, found) = session.call_tool("search_memory", serde_json::json!({ "query": DEPLOY })).await;

        assert!(shows(&found, ids[0]) && !shows(&found, ids[1]), "{found}");
        assert_eq!(roots.asked(), 0);
    }

    #[tokio::test]
    async fn a_roots_error_counts_as_no_roots() {
        let (_dir, alpha, beta, _gamma) = three_checkouts();
        let (b, _d) = bridge_at(Some(alpha.clone()), |r| r).await;
        let ids = one_in_each(&b, &[&alpha, &beta]).await;
        let roots = Roots::failing();
        let mut session = Session::with_roots(&b, &roots).await;

        let (_, found) = session.call_tool("search_memory", serde_json::json!({ "query": DEPLOY })).await;

        assert!(shows(&found, ids[0]) && !shows(&found, ids[1]), "{found}");
        assert_eq!(roots.asked(), 1);
    }

    #[test]
    fn the_counted_tools_are_the_tools_of_the_bridge() {
        let b = ClawgMcp::pending(ClientHandle::pending(Duration::ZERO, PathBuf::new()).1, Profile::Dev);
        let mut served: Vec<String> = b.tool_router.list_all().iter().map(|tool| tool.name.to_string()).collect();
        served.sort();
        let mut counted = crate::daemon::sessions::TOOLS.map(String::from).to_vec();
        counted.sort();
        assert_eq!(served, counted, "a tool the daemon does not know would be counted as `other`");
    }

    /// A bridge pinned to the agent `counted`, the recorder of its daemon,
    /// which keeps its sessions, and the session `s-1` registered for the
    /// bridge's own folder as a hook registers it.
    async fn bridge_in_a_session() -> (ClawgMcp, Arc<clawg_core::metrics::Recorder>, tempfile::TempDir) {
        let kept = Arc::new(std::sync::Mutex::new(None));
        let (b, dir) = bridge_with({
            let kept = kept.clone();
            move |runtime| {
                runtime.metrics.set_writing(true);
                *kept.lock().unwrap() = Some(runtime.metrics.clone());
                runtime
            }
        })
        .await;
        let b = b.with_agent(Some("counted".into()));
        let metrics = kept.lock().unwrap().take().expect("the recorder of the daemon");
        let project = b.window_project().await.expect("the bridge's own folder");
        let started = crate::client::SessionEvent { event: "start", source: Some("startup"), client: "claude-code" };
        b.client.peek().expect("a daemon").register_session("counted", Some(&project), "s-1", started).await.expect("register");
        (b, metrics, dir)
    }

    #[tokio::test]
    async fn a_tool_reports_its_call_to_the_session_of_the_open_folder() {
        use clawg_core::metrics::sessions::CountKind;
        let (b, metrics, _dir) = bridge_in_a_session().await;
        let mut session = Session::open(&b);
        session.initialize("plain-host").await;

        let (failed, said) = session.call_tool("memory_status", serde_json::json!({})).await;
        assert!(!failed, "{said}");
        let (failed, said) = session.call_tool("search_memory", serde_json::json!({ "query": DEPLOY })).await;
        assert!(!failed, "{said}");
        let (failed, said) = session.call_tool("list_memories", serde_json::json!({})).await;
        assert!(!failed, "{said}");

        let rows = metrics.sessions().take().rows;
        assert_eq!(rows.len(), 1, "{rows:?}");
        let calls: Vec<(&str, u64)> =
            rows[0].counts.iter().filter(|((kind, _), _)| *kind != CountKind::Start).map(|((_, name), n)| (name.as_str(), *n)).collect();
        assert_eq!(calls, [("list_memories", 1), ("memory_status", 1), ("search_memory", 1)], "one call each, and none failed");
    }

    #[tokio::test]
    async fn a_failed_tool_is_reported_as_failed() {
        use clawg_core::metrics::sessions::CountKind;
        let (b, metrics, _dir) = bridge_in_a_session().await;
        let mut session = Session::open(&b);
        session.initialize("plain-host").await;

        // Refused by the bridge before it asks the daemon anything.
        let twice = serde_json::json!({ "content": "deploys happen on tuesdays", "all_projects": true, "project_path": "/work/app" });
        let (failed, said) = session.call_tool("save_memory", twice).await;
        assert!(failed, "{said}");
        let (failed, said) = session.call_tool("read_memory", serde_json::json!({ "id": 999_999 })).await;
        assert!(failed, "{said}");

        let rows = metrics.sessions().take().rows;
        let row = &rows[0];
        assert_eq!((row.count(CountKind::Call, "save_memory"), row.count(CountKind::FailedCall, "save_memory")), (1, 1));
        assert_eq!((row.count(CountKind::Call, "read_memory"), row.count(CountKind::FailedCall, "read_memory")), (1, 1));
    }

    #[tokio::test]
    async fn a_call_is_not_reported_while_no_daemon_is_there() {
        let (_outcome, handle) = ClientHandle::pending(Duration::from_secs(30), PathBuf::new());
        let b = ClawgMcp::pending(handle, Profile::Dev);
        let started = Instant::now();
        let answer = b.counted("memory_status", "a", ClawgMcp::ok("fine")).await.expect("the answer");
        assert_eq!(answer.is_error, Some(false));
        assert!(started.elapsed() < Duration::from_secs(5), "a start in progress is not waited for");
    }
}
