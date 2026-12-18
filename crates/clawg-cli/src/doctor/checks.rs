//! Each check as a pure function from facts to findings: no filesystem, no
//! store, no clock. [`super::run`] gathers the facts.
//!
//! Every check writes its `message` in the user's language, one `match` per
//! sentence; the rest of a finding is the same in every language, so a script
//! reads it alike whatever the user chose.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clawg_core::memory::backup::{parse_snapshot_time, ProbeState, SchemaPlan, StoreProbe};
use clawg_core::memory::bootstrap::is_pooling_upgrade;
use clawg_core::memory::db::{EmbeddingIdentity, StoredContract};
use clawg_core::memory::derive_project_id;
use clawg_core::memory::identity::is_candidate_for;
use clawg_core::memory::inspect::{
    duplicates, live_of, AgentRows, DeclaredSubfolder, Duplicate, FolderPrint, IdRows, Invariants, OpenDelete, OutboxFacts,
    ProjectRow, RegistryRow, RemoteRow,
};
use clawg_core::memory::portability::claude_code;
use clawg_core::memory::store_lock::StoreOwner;
use clawg_core::paths::Profile;
use clawg_core::preferences::Lang;
use serde_json::json;

use super::finding::{Finding, Severity};
use super::Analysis;
use crate::daemon::socket::SocketError;
use crate::hook_log::{Event, Outcome, Run};
use crate::mcp::server::FALLBACK_AGENT_ID;
use crate::setup::Freshness;
use crate::tool_failures::Rule;
use crate::update::version::Version;

/// Days the newest snapshot may age before `backup.age` warns. A starting
/// value, not measured: a month of memories is what goes unwarned.
pub const BACKUP_MAX_AGE_DAYS: i64 = 30;

const DAY_MS: i64 = 86_400_000;

/// A word a shell takes as one argument: as it is when it holds nothing a
/// shell reads, in single quotes otherwise.
pub fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"/._-:@+=,".contains(&b));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

fn with_profile(command: &str, profile: Profile) -> String {
    format!("{command} --profile {}", profile.as_str())
}

pub fn path(lang: Lang, analysis: &Analysis) -> Vec<Finding> {
    let installs: Vec<&Path> = analysis.installs.iter().map(|i| i.path.as_path()).collect();
    let evidence = json!({ "winner": analysis.winner, "installs": installs });
    let mut found = Vec::new();
    if analysis.shadowed {
        let winner = analysis.winner.as_deref().map(|w| w.display().to_string()).unwrap_or_default();
        let message = match lang {
            Lang::En => format!("the PATH runs {winner}, not this binary"),
            Lang::Es => format!("el PATH ejecuta {winner}, no este binario"),
        };
        found.push(Finding::new("path", Severity::Error, "shadowed", message).evidence(evidence.clone()));
    }
    if analysis.duplicates {
        let message = match lang {
            Lang::En => format!("{} copies of clawg are on the PATH; a terminal runs only the first", installs.len()),
            Lang::Es => format!("hay {} copias de clawg en el PATH; una terminal ejecuta sólo la primera", installs.len()),
        };
        found.push(Finding::new("path", Severity::Error, "duplicate", message).evidence(evidence.clone()));
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "the PATH resolves to this binary, or to no clawg at all",
            Lang::Es => "el PATH lleva a este binario, o a ningún clawg",
        };
        found.push(Finding::ok("path", message).evidence(evidence));
    }
    found
}

/// What the data directory is on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirState {
    Missing,
    /// `mode` holds the permission bits on Unix and is `None` elsewhere.
    Present { mode: Option<u32> },
}

pub fn data_dir(lang: Lang, dir: &Path, state: DirState) -> Vec<Finding> {
    let evidence = json!({ "path": dir });
    match state {
        DirState::Missing => {
            let message = match lang {
                Lang::En => "the data directory does not exist yet: nothing has run in this profile",
                Lang::Es => "el directorio de datos todavía no existe: nada corrió en este perfil",
            };
            vec![Finding::new("data_dir", Severity::Info, "missing", message).evidence(evidence)]
        }
        DirState::Present { mode: Some(mode) } if mode & 0o077 != 0 => {
            let mode = format!("{:04o}", mode & 0o7777);
            let message = match lang {
                Lang::En => format!("the data directory is {mode}, so other users of this machine may read it"),
                Lang::Es => format!("el directorio de datos tiene el modo {mode}, así que otros usuarios de esta máquina pueden leerlo"),
            };
            vec![Finding::new("data_dir", Severity::Warn, "open_mode", message)
                .evidence(json!({ "path": dir, "mode": mode }))
                .step(format!("chmod 700 {}", shell_word(&dir.to_string_lossy())))]
        }
        DirState::Present { .. } => {
            let message = match lang {
                Lang::En => "the data directory is private to its owner",
                Lang::Es => "el directorio de datos es privado de su dueño",
            };
            vec![Finding::ok("data_dir", message).evidence(evidence)]
        }
    }
}

pub fn socket(lang: Lang, path: &Path, checked: &Result<(), SocketError>) -> Vec<Finding> {
    match checked {
        Ok(()) => {
            let message = match lang {
                Lang::En => "the socket path fits",
                Lang::Es => "la ruta del socket entra",
            };
            vec![Finding::ok("socket", message).evidence(json!({ "path": path }))]
        }
        Err(SocketError::TooLong { path, len, limit }) => {
            let message = match lang {
                Lang::En => format!(
                    "the socket path is {len} bytes and must be shorter than {limit}: the daemon does not start \
                     without --port, and a bridge starts it without one"
                ),
                Lang::Es => format!(
                    "la ruta del socket mide {len} bytes y tiene que medir menos de {limit}: el daemon no arranca \
                     sin --port, y un puente lo arranca sin él"
                ),
            };
            vec![Finding::new("socket", Severity::Error, "path_unusable", message)
                .evidence(json!({ "path": path, "len": len, "limit": limit }))]
        }
        Err(e) => vec![Finding::new("socket", Severity::Error, "path_unusable", e.to_string())
            .evidence(json!({ "path": path }))],
    }
}

pub fn store_owner(lang: Lang, owner: Option<&StoreOwner>) -> Vec<Finding> {
    match owner {
        None => {
            let message = match lang {
                Lang::En => "no clawg holds the store",
                Lang::Es => "ningún clawg tiene el store",
            };
            vec![Finding::ok("store.owner", message)]
        }
        Some(o) => {
            let message = match lang {
                Lang::En => format!("{} holds the store (pid {}); the store was read beside it", o.holder, o.pid),
                Lang::Es => format!("{} tiene el store (pid {}); el store se leyó a su lado", o.holder, o.pid),
            };
            vec![Finding::new("store.owner", Severity::Info, "held", message)
                .evidence(json!({ "holder": o.holder, "pid": o.pid }))]
        }
    }
}

pub fn schema(lang: Lang, probe: &StoreProbe, profile: Profile) -> Vec<Finding> {
    let evidence = json!({ "db_version": probe.db_version, "binary_version": probe.binary_version });
    let finding = match &probe.state {
        ProbeState::Missing => {
            let message = match lang {
                Lang::En => "there is no memory.db yet: the daemon creates it on its first start",
                Lang::Es => "todavía no hay memory.db: el daemon lo crea la primera vez que arranca",
            };
            Finding::new("store.schema", Severity::Info, "missing", message)
        }
        ProbeState::Unreadable(error) => {
            let message = match lang {
                Lang::En => format!("memory.db cannot be read: {error}"),
                Lang::Es => format!("no se puede leer memory.db: {error}"),
            };
            Finding::new("store.schema", Severity::Error, "unreadable", message).evidence(json!({ "error": error }))
        }
        ProbeState::Schema(SchemaPlan::Fresh) => {
            let message = match lang {
                Lang::En => "memory.db has no migration applied: the daemon sets it up on its next start",
                Lang::Es => "memory.db no tiene ninguna migración aplicada: el daemon lo prepara la próxima vez que arranque",
            };
            Finding::new("store.schema", Severity::Info, "fresh", message)
        }
        ProbeState::Schema(SchemaPlan::UpToDate) => {
            let message = match lang {
                Lang::En => "memory.db is at the schema of this clawg",
                Lang::Es => "memory.db está en el esquema de este clawg",
            };
            Finding::ok("store.schema", message).evidence(evidence)
        }
        ProbeState::Schema(SchemaPlan::Pending { from, to }) => {
            let message = match lang {
                Lang::En => format!(
                    "memory.db is at V{from}; this clawg migrates it to V{to} on its next start, after a pre-migration snapshot"
                ),
                Lang::Es => format!(
                    "memory.db está en V{from}; este clawg lo migra a V{to} la próxima vez que arranque, después de un \
                     snapshot pre-migration"
                ),
            };
            Finding::new("store.schema", Severity::Info, "pending", message)
                .evidence(evidence)
                .changing_step(with_profile("clawg serve", profile))
        }
        ProbeState::Schema(SchemaPlan::Newer { db, binary }) => {
            let message = match lang {
                Lang::En => format!("memory.db is at V{db}, newer than the V{binary} this clawg knows: this clawg refuses it untouched"),
                Lang::Es => format!(
                    "memory.db está en V{db}, más nueva que la V{binary} que conoce este clawg: este clawg lo rechaza sin tocarlo"
                ),
            };
            Finding::new("store.schema", Severity::Error, "newer", message).evidence(evidence)
        }
        ProbeState::Schema(SchemaPlan::Diverged { version }) => {
            let message = match lang {
                Lang::En => format!("the migration V{version} of memory.db does not match this clawg: it refuses the store untouched"),
                Lang::Es => format!(
                    "la migración V{version} de memory.db no coincide con la de este clawg: rechaza el store sin tocarlo"
                ),
            };
            Finding::new("store.schema", Severity::Error, "diverged", message).evidence(evidence)
        }
    };
    vec![finding]
}

pub fn contract(lang: Lang, stored: Option<&StoredContract>, expected: &EmbeddingIdentity) -> Vec<Finding> {
    let expected_json = json!({
        "model_id": expected.model_id,
        "dim": expected.dim,
        "query_prefix": expected.query_prefix,
        "passage_prefix": expected.passage_prefix,
    });
    let Some(stored) = stored else {
        let message = match lang {
            Lang::En => "no embedding contract is recorded yet: the first model load writes it",
            Lang::Es => "todavía no hay un contrato de embeddings registrado: lo escribe la primera carga del modelo",
        };
        return vec![Finding::new("store.contract", Severity::Info, "not_recorded", message)
            .evidence(json!({ "expected": expected_json }))];
    };
    let evidence = json!({
        "stored": {
            "model_id": stored.model_id,
            "dim": stored.dim,
            "query_prefix": stored.query_prefix,
            "passage_prefix": stored.passage_prefix,
        },
        "expected": expected_json,
    });
    let same = stored.model_id == expected.model_id
        && stored.dim == expected.dim as i64
        && stored.query_prefix == expected.query_prefix
        && stored.passage_prefix == expected.passage_prefix;
    let finding = if same {
        let message = match lang {
            Lang::En => "the stored vectors were made by this clawg's embedder",
            Lang::Es => "los vectores guardados los hizo el embedder de este clawg",
        };
        Finding::ok("store.contract", message)
    } else if is_pooling_upgrade(stored, expected) {
        let message = match lang {
            Lang::En => "the stored vectors were pooled by CLS: the next start re-embeds them by mean, after a pre-reembed snapshot",
            Lang::Es => {
                "los vectores guardados se agruparon por CLS: el próximo arranque los vuelve a calcular por media, \
                 después de un snapshot pre-reembed"
            }
        };
        Finding::new("store.contract", Severity::Info, "pooling_upgrade", message)
    } else {
        let message = match lang {
            Lang::En => format!(
                "the stored vectors were made by {} ({} dimensions), not by this clawg's {}: memory stays off",
                stored.model_id, stored.dim, expected.model_id
            ),
            Lang::Es => format!(
                "los vectores guardados los hizo {} ({} dimensiones), no el {} de este clawg: la memoria queda apagada",
                stored.model_id, stored.dim, expected.model_id
            ),
        };
        Finding::new("store.contract", Severity::Error, "mismatch", message)
    };
    vec![finding.evidence(evidence)]
}

/// `names` are the files of `<data>/backups`; a name that is not a snapshot's
/// does not count. Only a store that holds rows has something to lose.
pub fn backups(lang: Lang, names: &[String], has_rows: bool, now_ms: i64, profile: Profile) -> Vec<Finding> {
    let newest = names.iter().filter_map(|n| parse_snapshot_time(n).map(|t| (t, n))).max();
    let count = names.iter().filter(|n| parse_snapshot_time(n).is_some()).count();
    let step = with_profile("clawg backup", profile);
    let finding = match newest {
        _ if !has_rows => {
            let message = match lang {
                Lang::En => "the store holds no row to lose",
                Lang::Es => "el store no tiene ninguna fila que perder",
            };
            Finding::ok("backup.age", message)
        }
        None => {
            let message = match lang {
                Lang::En => "the store holds rows and there is no snapshot of it",
                Lang::Es => "el store tiene filas y no hay ningún snapshot de él",
            };
            Finding::new("backup.age", Severity::Warn, "none", message).step(step)
        }
        Some((taken, name)) => {
            let age_days = (now_ms - taken).div_euclid(DAY_MS);
            let evidence = json!({ "newest": name, "age_days": age_days, "snapshots": count });
            let message = match lang {
                Lang::En => format!("the newest snapshot is {age_days} days old"),
                Lang::Es if age_days == 1 => "el snapshot más nuevo tiene 1 día".to_string(),
                Lang::Es => format!("el snapshot más nuevo tiene {age_days} días"),
            };
            if age_days > BACKUP_MAX_AGE_DAYS {
                Finding::new("backup.age", Severity::Warn, "stale", message).evidence(evidence).step(step)
            } else {
                Finding::ok("backup.age", message).evidence(evidence)
            }
        }
    };
    vec![finding]
}

/// `pending` is the spill file an older clawg left, `rejected` the file of
/// its lines that did not parse with how many lines it holds.
pub fn spill(lang: Lang, pending: Option<&Path>, rejected: Option<(&Path, usize)>) -> Vec<Finding> {
    let mut found = Vec::new();
    if let Some(path) = pending {
        let message = match lang {
            Lang::En => "an older clawg left saves in a spill file: the next start moves them to the outbox",
            Lang::Es => "un clawg anterior dejó saves en un archivo de desborde: el próximo arranque los pasa al outbox",
        };
        found.push(Finding::new("spill", Severity::Info, "pending", message).evidence(json!({ "path": path })));
    }
    if let Some((path, lines)) = rejected {
        let message = match lang {
            Lang::En => format!(
                "{lines} lines of saves an older clawg could not read are kept aside; nothing deletes them, \
                 and only a person can tell what they were"
            ),
            Lang::Es if lines == 1 => "1 línea de saves que un clawg anterior no pudo leer se guarda aparte; nada la \
                                       borra, y sólo una persona puede decir qué era"
                .to_string(),
            Lang::Es => format!(
                "{lines} líneas de saves que un clawg anterior no pudo leer se guardan aparte; nada las borra, \
                 y sólo una persona puede decir qué eran"
            ),
        };
        found.push(
            Finding::new("spill", Severity::Warn, "rejected", message).evidence(json!({ "path": path, "lines": lines })),
        );
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "no spill file is left",
            Lang::Es => "no queda ningún archivo de desborde",
        };
        found.push(Finding::ok("spill", message));
    }
    found
}

/// What `doctor` found of the usage record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageState {
    /// No `usage.db`: the daemon never kept one, or `CLAWG_METRICS=off`.
    Missing,
    /// It could not be read, and why.
    Unreadable(String),
    /// The response lines the last pass could not read, by client version.
    Read(Vec<UsageUnread>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageUnread {
    pub agent: String,
    pub client_version: String,
    pub lines: u64,
}

/// Whether the last pass over the transcripts read every response: a line
/// it could not make out means the client writes them in a way this clawg
/// does not know, and its usage is missing from the record.
pub fn usage_record(lang: Lang, state: &UsageState) -> Vec<Finding> {
    match state {
        UsageState::Missing => Vec::new(),
        UsageState::Unreadable(error) => vec![usage_unreadable(lang, error)],
        UsageState::Read(unread) if unread.is_empty() => {
            let message = match lang {
                Lang::En => "the last pass read every response line",
                Lang::Es => {
                    "la última pasada leyó todas las líneas de respuesta"
                }
            };
            vec![Finding::ok(USAGE_CHECK, message)]
        }
        UsageState::Read(unread) => vec![usage_unread(lang, unread)],
    }
}

const USAGE_CHECK: &str = "usage_record";

fn usage_unreadable(lang: Lang, error: &str) -> Finding {
    let message = match lang {
        Lang::En => format!("usage.db could not be read: {error}"),
        Lang::Es => format!("no se pudo leer usage.db: {error}"),
    };
    Finding::new(USAGE_CHECK, Severity::Warn, "unreadable", message)
        .evidence(json!({ "error": error }))
}

fn usage_unread(lang: Lang, unread: &[UsageUnread]) -> Finding {
    let versions: Vec<&str> =
        unread.iter().map(|u| u.client_version.as_str()).collect();
    let (lines, shown) =
        (unread.iter().map(|u| u.lines).sum::<u64>(), versions.join(", "));
    let message = match lang {
        Lang::En => format!(
            "the last pass could not read {lines} response lines, written \
             by client version {shown}: their usage is missing from the \
             record until a clawg that reads them"
        ),
        Lang::Es => format!(
            "la última pasada no pudo leer {lines} líneas de respuesta, \
             escritas por la versión {shown} del cliente: su uso falta en \
             el registro hasta un clawg que las lea"
        ),
    };
    let evidence: Vec<_> = unread
        .iter()
        .map(|u| {
            json!({
                "agent": u.agent,
                "client_version": u.client_version,
                "lines": u.lines,
            })
        })
        .collect();
    let reason = "unread_responses";
    Finding::new(USAGE_CHECK, Severity::Warn, reason, message)
        .evidence(json!({ "unread": evidence }))
        .step("clawg update --check")
}

/// `error` is why `sharing.json` could not be used, as the user is shown it.
pub fn sharing(lang: Lang, error: Option<&str>, profile: Profile) -> Vec<Finding> {
    match error {
        None => {
            let message = match lang {
                Lang::En => "the sharing policy is readable",
                Lang::Es => "la política de compartir se puede leer",
            };
            vec![Finding::ok("sharing", message)]
        }
        Some(error) => {
            let message = match lang {
                Lang::En => format!("{error}; nothing is shared between agents until it is fixed"),
                Lang::Es => format!("{error}; los agentes no comparten nada hasta que se arregle"),
            };
            vec![Finding::new("sharing", Severity::Warn, "invalid", message)
                .evidence(json!({ "error": error }))
                .step(with_profile("clawg sharing", profile))]
        }
    }
}

/// What `preferences.json` is, as `doctor` reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreferencesState {
    Missing,
    Readable,
    /// Why it cannot be used, as the user is shown it.
    Invalid(String),
}

/// Only a file that exists is checked: without one, clawg behaves as it did
/// before preferences, and saying so in every report would be noise.
pub fn preferences(lang: Lang, state: &PreferencesState, path: &Path) -> Vec<Finding> {
    match state {
        PreferencesState::Missing => Vec::new(),
        PreferencesState::Readable => {
            let message = match lang {
                Lang::En => "the preferences are readable",
                Lang::Es => "las preferencias se pueden leer",
            };
            vec![Finding::ok("preferences", message)]
        }
        PreferencesState::Invalid(error) => {
            let message = match lang {
                Lang::En => format!("{error}; clawg goes on without a language preference until it is fixed or removed"),
                Lang::Es => format!("{error}; clawg sigue sin preferencia de idioma hasta que se arregle o se borre"),
            };
            vec![Finding::new("preferences", Severity::Warn, "invalid", message)
                .evidence(json!({ "path": path, "error": error }))]
        }
    }
}

/// What the user's `CLAUDE.md` holds of clawg's protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockState {
    Missing,
    /// The file could not be read, or has a marker without its pair.
    Unreadable(String),
    /// The block as [`Freshness`] classes it against what this clawg writes,
    /// and the version its stamp names, when it has one.
    Installed { freshness: Freshness, written_by: Option<Version> },
}

/// Whether the installed block is the one this clawg (`this_version`) writes.
/// A block that differs may hold another language's rules, an older clawg's
/// protocol or the person's edits, and the remedy is the same; one a later
/// clawg wrote is not offered one, which would take the protocol back. With no
/// block there is a finding only when `preferred` says a language was chosen.
pub fn protocol_block(lang: Lang, state: &BlockState, preferred: bool, this_version: Version, path: &Path, profile: Profile) -> Vec<Finding> {
    client_protocol_block(lang, state, preferred, preferred, this_version, path, profile, "protocol_block", "CLAUDE.md", "clawg setup claude-code")
}

/// Whether the installed Antigravity protocol block in `~/.gemini/config/GEMINI.md`
/// is the one this clawg writes. Emits `not_installed` only when Antigravity's
/// hook is installed and a preferred language was chosen, so machines that do
/// not use Antigravity see no noise.
pub fn antigravity_protocol_block(
    lang: Lang,
    state: &BlockState,
    preferred: bool,
    hook_installed: bool,
    this_version: Version,
    path: &Path,
    profile: Profile,
) -> Vec<Finding> {
    client_protocol_block(
        lang,
        state,
        preferred,
        preferred && hook_installed,
        this_version,
        path,
        profile,
        "antigravity.protocol_block",
        "GEMINI.md",
        "clawg setup antigravity",
    )
}

#[expect(clippy::too_many_arguments, reason = "shared check over Claude Code's CLAUDE.md and Antigravity's GEMINI.md")]
fn client_protocol_block(
    lang: Lang,
    state: &BlockState,
    preferred: bool,
    emit_missing: bool,
    this_version: Version,
    path: &Path,
    profile: Profile,
    check_id: &'static str,
    file_name: &str,
    setup_cmd: &str,
) -> Vec<Finding> {
    let setup = with_profile(setup_cmd, profile);
    let evidence = |written_by: Option<Version>| {
        json!({ "path": path, "written_by": written_by.map(|v| v.to_string()), "this_version": this_version.to_string() })
    };
    let finding = match state {
        BlockState::Installed { freshness: Freshness::Current, written_by } => {
            let message = match lang {
                Lang::En => format!("the protocol block of {file_name} is the one clawg setup writes"),
                Lang::Es => format!("el bloque del protocolo de {file_name} es el que escribe clawg setup"),
            };
            Finding::ok(check_id, message).evidence(evidence(*written_by))
        }
        BlockState::Installed { freshness: Freshness::Stale, written_by } => {
            let message = match (lang, preferred) {
                (Lang::En, true) => format!(
                    "the protocol block of {file_name} is not the one this clawg writes for the preferred language, \
                     so the agent may read other rules there than in the server's instructions"
                ),
                (Lang::En, false) => format!(
                    "the protocol block of {file_name} is not the one this clawg writes, \
                     so the agent may read other rules there than in the server's instructions"
                ),
                (Lang::Es, true) => format!(
                    "el bloque del protocolo de {file_name} no es el que escribe este clawg para el idioma preferido, \
                     así que el agente puede leer ahí otras reglas que en las instrucciones del servidor"
                ),
                (Lang::Es, false) => format!(
                    "el bloque del protocolo de {file_name} no es el que escribe este clawg, \
                     así que el agente puede leer ahí otras reglas que en las instrucciones del servidor"
                ),
            };
            Finding::new(check_id, Severity::Warn, "stale", message).step(setup).evidence(evidence(*written_by))
        }
        BlockState::Installed { freshness: Freshness::Newer, written_by } => {
            let by = written_by.map(|v| v.to_string()).unwrap_or_default();
            let message = match lang {
                Lang::En => format!(
                    "the protocol block of {file_name} was written by a later clawg ({by}, and this one is {this_version}), \
                    so it may hold rules this clawg does not know"
                ),
                Lang::Es => format!(
                    "el bloque del protocolo de {file_name} lo escribió un clawg posterior ({by}, y este es {this_version}), \
                    así que puede traer reglas que este clawg no conoce"
                ),
            };
            Finding::new(check_id, Severity::Info, "newer", message).evidence(evidence(*written_by))
        }
        BlockState::Missing if !emit_missing => return Vec::new(),
        BlockState::Missing => {
            let message = match lang {
                Lang::En => format!(
                    "{file_name} has no clawg protocol block; the agent reads the preferred language only in the server's instructions"
                ),
                Lang::Es => format!(
                    "{file_name} no tiene el bloque del protocolo de clawg; el agente lee el idioma preferido sólo en las \
                     instrucciones del servidor"
                ),
            };
            Finding::new(check_id, Severity::Info, "not_installed", message).step(setup).evidence(json!({ "path": path }))
        }
        BlockState::Unreadable(error) => {
            let message = match lang {
                Lang::En => format!("cannot check the protocol block: {error}"),
                Lang::Es => format!("no se puede revisar el bloque del protocolo: {error}"),
            };
            Finding::new(check_id, Severity::Warn, "unreadable", message).evidence(json!({ "path": path }))
        }
    };
    vec![finding]
}

/// Pending rows with a daemon running are being stored; without one, they
/// wait for the next start.
pub fn outbox(lang: Lang, facts: &OutboxFacts, daemon_running: bool, profile: Profile) -> Vec<Finding> {
    let mut found: Vec<Finding> = facts
        .failed
        .iter()
        .map(|f| {
            let message = match lang {
                Lang::En => format!(
                    "the save {} of {} failed after {} attempts and is not stored",
                    f.operation_id, f.agent_id, f.attempts
                ),
                Lang::Es => format!(
                    "el save {} de {} falló después de {} intentos y no está guardado",
                    f.operation_id, f.agent_id, f.attempts
                ),
            };
            Finding::new("outbox", Severity::Warn, "failed", message)
                .evidence(json!({ "operation_id": f.operation_id, "agent_id": f.agent_id, "attempts": f.attempts }))
                .changing_step(with_profile(
                    &format!("clawg outbox retry {} --agent {}", shell_word(&f.operation_id), shell_word(&f.agent_id)),
                    profile,
                ))
        })
        .collect();
    if facts.pending > 0 && !daemon_running {
        let message = match lang {
            Lang::En => format!("{} accepted saves wait in the outbox for the next start", facts.pending),
            Lang::Es if facts.pending == 1 => "1 save aceptado espera en el outbox al próximo arranque".to_string(),
            Lang::Es => format!("{} saves aceptados esperan en el outbox al próximo arranque", facts.pending),
        };
        found.push(
            Finding::new("outbox", Severity::Info, "pending", message)
                .evidence(json!({ "pending": facts.pending }))
                .step(with_profile("clawg serve", profile)),
        );
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "no save is failed or waiting",
            Lang::Es => "ningún save falló ni espera",
        };
        found.push(Finding::ok("outbox", message).evidence(json!({ "pending": facts.pending })));
    }
    found
}

/// Claude Code's own memory beside clawg's: the topic files under `dir`, by
/// project and file name, against the origins clawg imported. Named only
/// when the client runs this profile's server, so two memories are news.
pub fn native_memory(
    lang: Lang,
    dir: &Path,
    files: &[(String, String)],
    imported: &[String],
    registered: bool,
    profile: Profile,
) -> Vec<Finding> {
    if !registered || files.is_empty() {
        return Vec::new();
    }
    let imported: std::collections::HashSet<&str> = imported.iter().map(String::as_str).collect();
    let missing = files.iter().filter(|(project, file)| !imported.contains(claude_code::origin(project, file).as_str())).count();
    let projects = files.iter().map(|(project, _)| project).collect::<std::collections::BTreeSet<_>>().len();
    let evidence = json!({ "dir": dir, "projects": projects, "files": files.len(), "not_imported": missing });
    if missing == 0 {
        let message = match lang {
            Lang::En => format!("clawg has imported every file of Claude Code's own memory ({})", files.len()),
            Lang::Es => format!("clawg importó todos los archivos de la memoria propia de Claude Code ({})", files.len()),
        };
        return vec![Finding::ok("native_memory", message).evidence(evidence)];
    }
    let message = match lang {
        Lang::En => format!("Claude Code's own memory has {missing} of {} files clawg has not imported", files.len()),
        Lang::Es => format!("la memoria propia de Claude Code tiene {missing} de {} archivos que clawg no importó", files.len()),
    };
    let step = format!("clawg import --from claude-code {} --dry-run", shell_word(&dir.to_string_lossy()));
    vec![Finding::new("native_memory", Severity::Info, "not_imported", message).evidence(evidence).step(with_profile(&step, profile))]
}

pub fn agents(lang: Lang, rows: &[AgentRows]) -> Vec<Finding> {
    let listed: Vec<_> =
        rows.iter().map(|r| json!({ "agent_id": r.agent_id, "live": r.live, "total": r.total })).collect();
    let named = rows.iter().filter(|r| r.agent_id.is_some()).count();
    let message = match lang {
        Lang::En => format!("{named} agents hold rows"),
        Lang::Es if named == 1 => "1 agente tiene filas".to_string(),
        Lang::Es => format!("{named} agentes tienen filas"),
    };
    let mut found = vec![Finding::ok("agents", message).evidence(json!({ "agents": listed }))];
    if let Some(fallback) = rows.iter().find(|r| r.agent_id.as_deref() == Some(FALLBACK_AGENT_ID) && r.live > 0) {
        let message = match lang {
            Lang::En => format!(
                "{} live memories are under `{FALLBACK_AGENT_ID}`, the id a bridge takes when its client gives \
                 neither --agent nor its own name; every agent reads and changes them, but the workspace and the \
                 recent saves of the client's own agent leave them out",
                fallback.live
            ),
            Lang::Es => format!(
                "{} memorias vivas están bajo `{FALLBACK_AGENT_ID}`, el id que toma un puente cuando su cliente no da \
                 --agent ni su propio nombre; todos los agentes las leen y las cambian, pero el workspace y los saves \
                 recientes del agente del cliente las dejan afuera",
                fallback.live
            ),
        };
        found.push(
            Finding::new("agents", Severity::Warn, "fallback_agent", message)
                .evidence(json!({ "agent_id": FALLBACK_AGENT_ID, "live": fallback.live })),
        );
    }
    found
}

pub fn projects(lang: Lang, rows: &[ProjectRow]) -> Vec<Finding> {
    let mut found: Vec<Finding> = rows
        .iter()
        .filter_map(|p| {
            let root = Path::new(&p.root_path);
            let derived = derive_project_id(root);
            (!is_candidate_for(root, &p.id)).then(|| {
                let message = match lang {
                    Lang::En => format!("the project {} is recorded for a root whose id is {derived}", p.id),
                    Lang::Es => format!("el proyecto {} está registrado para una raíz cuyo id es {derived}", p.id),
                };
                Finding::new("projects", Severity::Warn, "id_mismatch", message)
                    .evidence(json!({ "project_id": p.id, "root_path": p.root_path, "derived": derived }))
            })
        })
        .collect();
    if found.is_empty() {
        let message = match lang {
            Lang::En => "every project id is one its root may be given",
            Lang::Es => "el id de cada proyecto es uno que su raíz puede recibir",
        };
        found.push(Finding::ok("projects", message).evidence(json!({ "projects": rows.len() })));
    }
    found
}

/// A project bound to more than one remote, each root that uses it named
/// with the remote it has now (`origins`, beside its row): a repository
/// cloned where another one was joined the other's project before a row
/// served only the remote bound to it, and a renamed remote leaves the same.
/// Telling them apart takes the user, so nothing is proposed.
pub fn project_remotes(lang: Lang, remotes: &[RemoteRow], origins: &[(ProjectRow, Option<String>)]) -> Vec<Finding> {
    let mut by_project: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
    for r in remotes {
        by_project.entry(&r.project_id).or_default().push(&r.remote);
    }
    let mut found = Vec::new();
    for (project_id, mut bound) in by_project.into_iter().filter(|(_, bound)| bound.len() > 1) {
        bound.sort_unstable();
        let roots: Vec<_> = origins
            .iter()
            .filter(|(row, origin)| row.id == project_id || origin.as_deref().is_some_and(|o| bound.contains(&o)))
            .map(|(row, origin)| json!({ "root_id": row.id, "root_path": row.root_path, "origin": origin }))
            .collect();
        let message = match lang {
            Lang::En => format!(
                "the project {project_id} is bound to {} remotes: a repository cloned where another one was may have \
                 joined it, or its remote was renamed",
                bound.len()
            ),
            Lang::Es => format!(
                "el proyecto {project_id} está atado a {} remotos: un repositorio clonado donde estaba otro pudo \
                 haberse unido a él, o se renombró su remoto",
                bound.len()
            ),
        };
        found.push(
            Finding::new("project_remotes", Severity::Warn, "several_remotes", message)
                .evidence(json!({ "project_id": project_id, "remotes": bound, "roots": roots })),
        );
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "no project is bound to more than one remote",
            Lang::Es => "ningún proyecto está atado a más de un remoto",
        };
        found.push(Finding::ok("project_remotes", message).evidence(json!({ "remotes": remotes.len() })));
    }
    found
}

/// Each pair of live projects that may be one ([`duplicates`]). The step
/// merges the newer into the older, the one that usually has the history, as
/// a dry run.
pub fn project_duplicates(
    lang: Lang,
    registry: &[RegistryRow],
    folders: &[FolderPrint],
    answered: &[(String, String)],
    profile: Profile,
) -> Vec<Finding> {
    let mut found = Vec::new();
    for Duplicate { reason, older, newer, root_commit } in duplicates(registry, folders, answered) {
        let (o, n, name) = (&older.id, &newer.id, &older.name);
        let message = match (reason, lang) {
            ("same_name", Lang::En) => format!(
                "projects {o} and {n} are both named \"{name}\": they may be one project, and either can be merged into the other"
            ),
            ("same_name", Lang::Es) => format!(
                "los proyectos {o} y {n} se llaman los dos \"{name}\": pueden ser uno solo, y cualquiera de los dos se puede unir en el otro"
            ),
            (_, Lang::En) => format!(
                "projects {o} and {n} have folders with the same first commit and no remote that tells them apart: \
                 they may be one project, and either can be merged into the other"
            ),
            (_, Lang::Es) => format!(
                "los proyectos {o} y {n} tienen carpetas con el mismo primer commit y ningún remoto que los distinga: \
                 pueden ser uno solo, y cualquiera de los dos se puede unir en el otro"
            ),
        };
        let mut evidence = json!({ "project_ids": [o, n], "names": [older.name, newer.name] });
        if let Some(commit) = root_commit {
            evidence["root_commit"] = json!(commit);
        }
        found.push(
            Finding::new("project_duplicates", Severity::Warn, reason, message)
                .evidence(evidence)
                .step(with_profile(&format!("clawg projects merge {n} --into {o} --dry-run"), profile)),
        );
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "no two projects look like one",
            Lang::Es => "ningún par de proyectos parece ser uno solo",
        };
        let live = registry.iter().filter(|p| p.merged_into.is_none()).count();
        found.push(Finding::ok("project_duplicates", message).evidence(json!({ "projects": live })));
    }
    found
}

/// The ids rows are saved under that `project` does not have. V27's triggers
/// adopt every id `memory` is written under, so one means a store edited by
/// hand or read before V32, whose trajectories and skills they never saw.
pub fn project_orphans(lang: Lang, registry: &[RegistryRow], rows: &[IdRows]) -> Vec<Finding> {
    let mut found = Vec::new();
    for r in rows.iter().filter(|r| !registry.iter().any(|p| p.id == r.project_id)) {
        let (id, n) = (&r.project_id, r.memories);
        let message = match (n == 1, lang) {
            (true, Lang::En) => format!("1 row is saved under {id}, which is no project"),
            (false, Lang::En) => format!("{n} rows are saved under {id}, which is no project"),
            (true, Lang::Es) => format!("1 fila está guardada bajo {id}, que no es un proyecto"),
            (false, Lang::Es) => format!("{n} filas están guardadas bajo {id}, que no es un proyecto"),
        };
        found.push(Finding::new("project_orphans", Severity::Warn, "no_project", message).evidence(json!({
            "project_id": id,
            "memories": r.memories,
        })));
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "every id rows are saved under is a project",
            Lang::Es => "cada id con filas guardadas es un proyecto",
        };
        found.push(Finding::ok("project_orphans", message).evidence(json!({ "ids": rows.len() })));
    }
    found
}

/// Rows still under a project merged into another, which a merge again of
/// the same two moves, and a merged project whose chain of merges ends in no
/// live project, which nothing repairs on its own.
pub fn project_merges(lang: Lang, registry: &[RegistryRow], rows: &[IdRows], profile: Profile) -> Vec<Finding> {
    let mut found = Vec::new();
    for r in rows {
        let Some(tombstone) = registry.iter().find(|p| p.id == r.project_id && p.merged_into.is_some()) else {
            continue;
        };
        let Some(live) = live_of(registry, &tombstone.id) else {
            continue;
        };
        let (id, into, n) = (&tombstone.id, &live.id, r.memories);
        let message = match (n == 1, lang) {
            (true, Lang::En) => format!("1 row is still under {id}, which was merged into {into}"),
            (false, Lang::En) => format!("{n} rows are still under {id}, which was merged into {into}"),
            (true, Lang::Es) => format!("1 fila sigue bajo {id}, que se unió en {into}"),
            (false, Lang::Es) => format!("{n} filas siguen bajo {id}, que se unió en {into}"),
        };
        found.push(
            Finding::new("project_merges", Severity::Warn, "rows_under_merged", message)
                .evidence(json!({
                    "project_id": id,
                    "merged_into": into,
                    "memories": r.memories,
                }))
                .step(with_profile(&format!("clawg projects merge {id} --into {into} --dry-run"), profile)),
        );
    }
    for tombstone in registry.iter().filter(|p| p.merged_into.is_some() && live_of(registry, &p.id).is_none()) {
        let (id, into) = (&tombstone.id, tombstone.merged_into.as_deref().unwrap_or_default());
        let message = match lang {
            Lang::En => format!("project {id} was merged into {into}, which leads to no live project"),
            Lang::Es => format!("el proyecto {id} se unió en {into}, que no lleva a ningún proyecto vivo"),
        };
        found.push(
            Finding::new("project_merges", Severity::Warn, "broken_merge", message)
                .evidence(json!({ "project_id": id, "merged_into": into })),
        );
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "no row is under a merged project, and every merge ends in a live one",
            Lang::Es => "ninguna fila quedó bajo un proyecto unido, y cada unión termina en uno vivo",
        };
        let merged = registry.iter().filter(|p| p.merged_into.is_some()).count();
        found.push(Finding::ok("project_merges", message).evidence(json!({ "merged": merged })));
    }
    found
}

/// Each deleted project that has live rows. A live row written under a
/// deleted project brings it back, so one means a store edited by hand, or a
/// trajectory or skill that was live under it when V32 moved it into
/// `memory`, which leaves every project as it was. Nothing repairs it on its
/// own, and so there is no step.
pub fn project_deletes(lang: Lang, registry: &[RegistryRow], rows: &[IdRows], opens: &[OpenDelete]) -> Vec<Finding> {
    let deleted: Vec<&RegistryRow> = registry.iter().filter(|p| p.deleted_at.is_some()).collect();
    let mut found = Vec::new();
    for project in &deleted {
        let Some(r) = rows.iter().find(|r| r.project_id == project.id) else {
            continue;
        };
        let n = r.live_memories;
        if n == 0 {
            continue;
        }
        let delete_id = opens.iter().rev().find(|o| o.project_id == project.id).map(|o| o.delete_id);
        let id = &project.id;
        let message = match (n == 1, lang) {
            (true, Lang::En) => format!("1 live row is saved under {id}, which is deleted"),
            (false, Lang::En) => format!("{n} live rows are saved under {id}, which is deleted"),
            (true, Lang::Es) => format!("1 fila viva está guardada bajo {id}, que está borrado"),
            (false, Lang::Es) => format!("{n} filas vivas están guardadas bajo {id}, que está borrado"),
        };
        found.push(Finding::new("project_deletes", Severity::Warn, "live_under_deleted", message).evidence(json!({
            "project_id": id,
            "delete_id": delete_id,
            "live_memories": r.live_memories,
        })));
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "no deleted project has a live row",
            Lang::Es => "ningún proyecto borrado tiene una fila viva",
        };
        found.push(Finding::ok("project_deletes", message).evidence(json!({ "deleted": deleted.len() })));
    }
    found
}

/// Each declared subfolder whose repository or project is not in `project`,
/// which only a store edited by hand has: the subfolder leads to an id no
/// project answers. A tombstone or a deleted project on either side is one,
/// as a merge and a delete leave declarations as they were. There is no step.
pub fn project_subfolders(lang: Lang, registry: &[RegistryRow], declared: &[DeclaredSubfolder]) -> Vec<Finding> {
    let known = |id: &str| registry.iter().any(|p| p.id == id);
    let mut found = Vec::new();
    for d in declared.iter().filter(|d| !known(&d.parent_id) || !known(&d.project_id)) {
        let (subpath, parent, project) = (&d.subpath, &d.parent_id, &d.project_id);
        let message = match lang {
            Lang::En => format!("subfolder {subpath} of {parent} is declared as {project}, and one of them is no project"),
            Lang::Es => format!("la subcarpeta {subpath} de {parent} está declarada como {project}, y uno de los dos no es un proyecto"),
        };
        found.push(Finding::new("project_subfolders", Severity::Warn, "broken_subfolder", message).evidence(json!({
            "repository_id": parent,
            "subpath": subpath,
            "project_id": project,
        })));
    }
    if found.is_empty() {
        let message = match lang {
            Lang::En => "every declared subfolder leads from a project to a project",
            Lang::Es => "cada subcarpeta declarada lleva de un proyecto a un proyecto",
        };
        found.push(Finding::ok("project_subfolders", message).evidence(json!({ "declared": declared.len() })));
    }
    found
}

/// One check per rule of `memory`, `ok` when nothing breaks it.
pub fn invariants(lang: Lang, inv: &Invariants) -> Vec<Finding> {
    let mut found = Vec::new();
    let mut check = |id: &'static str, healthy: &str, broken: Vec<Finding>| {
        if broken.is_empty() {
            found.push(Finding::ok(id, healthy));
        } else {
            found.extend(broken);
        }
    };
    check(
        "memory.topic",
        match lang {
            Lang::En => "each topic key has one live save",
            Lang::Es => "cada clave de tema tiene un solo save vivo",
        },
        inv.topic_versions
            .iter()
            .map(|t| {
                let message = match lang {
                    Lang::En => format!(
                        "{} live saves hold one topic key of a project, where each should have replaced the one before",
                        t.saves.len()
                    ),
                    Lang::Es => format!(
                        "{} saves vivos tienen una misma clave de tema de un proyecto, donde cada uno tendría que \
                         haber reemplazado al anterior",
                        t.saves.len()
                    ),
                };
                Finding::new("memory.topic", Severity::Warn, "several_live_saves", message)
                    .evidence(json!({ "agents": t.agents, "project_id": t.project_id, "saves": t.saves }))
            })
            .collect(),
    );
    check(
        "memory.superseded_by",
        match lang {
            Lang::En => "every superseded row names the row that replaced it",
            Lang::Es => "cada fila reemplazada nombra la fila que la reemplazó",
        },
        inv.dangling_superseded
            .iter()
            .map(|d| {
                let evidence = json!({ "id": d.id, "superseded_by": d.superseded_by, "cause": d.cause });
                if d.cause.as_deref() == Some("verdict") {
                    let message = match lang {
                        Lang::En => format!("#{} lost a verdict to a row that was purged since, and stays replaced", d.id),
                        Lang::Es => format!(
                            "#{} perdió un veredicto frente a una fila que después se purgó, y sigue reemplazada",
                            d.id
                        ),
                    };
                    Finding::new("memory.superseded_by", Severity::Info, "dangling_verdict", message).evidence(evidence)
                } else {
                    let message = match lang {
                        Lang::En => format!(
                            "#{} is superseded by a row that does not exist, so no version of its topic comes back for it",
                            d.id
                        ),
                        Lang::Es => format!(
                            "#{} está reemplazada por una fila que no existe, así que ninguna versión de su tema vuelve \
                             por ella",
                            d.id
                        ),
                    };
                    Finding::new("memory.superseded_by", Severity::Warn, "dangling", message).evidence(evidence)
                }
            })
            .collect(),
    );
    check(
        "memory.revived_from",
        match lang {
            Lang::En => "every revived row names the delete that brought it back",
            Lang::Es => "cada fila revivida nombra el borrado que la trajo de vuelta",
        },
        inv.dangling_revived
            .iter()
            .map(|d| {
                let message = match lang {
                    Lang::En => format!("#{} was brought back by the delete of #{}, which was purged since", d.id, d.revived_from),
                    Lang::Es => format!(
                        "#{} volvió por el borrado de #{}, que después se purgó",
                        d.id, d.revived_from
                    ),
                };
                Finding::new("memory.revived_from", Severity::Info, "dangling", message)
                    .evidence(json!({ "id": d.id, "revived_from": d.revived_from }))
            })
            .collect(),
    );
    check(
        "memory.content_hash",
        match lang {
            Lang::En => "no two live rows of one project hold the same text",
            Lang::Es => "no hay dos filas vivas de un proyecto con el mismo texto",
        },
        inv.hash_duplicates
            .iter()
            .map(|h| {
                let message = match lang {
                    Lang::En => format!("{} live rows of one project hold the same text", h.ids.len()),
                    Lang::Es => format!("{} filas vivas de un proyecto tienen el mismo texto", h.ids.len()),
                };
                Finding::new("memory.content_hash", Severity::Warn, "live_duplicates", message)
                    .evidence(json!({ "agents": h.agents, "project_id": h.project_id, "ids": h.ids }))
            })
            .collect(),
    );
    check(
        "memory.pieces",
        match lang {
            Lang::En => "no save keeps the opening of a purged piece",
            Lang::Es => "ningún save guarda el comienzo de una pieza purgada",
        },
        inv.purged_headers
            .iter()
            .map(|p| {
                let message = match lang {
                    Lang::En => format!(
                        "the save {} lost its first piece #{} to a purge by an older clawg, and its other pieces \
                         still keep that piece's opening in memory.db",
                        p.save_id, p.first_piece
                    ),
                    Lang::Es => format!(
                        "el save {} perdió su primera pieza #{} en un purge de un clawg anterior, y sus otras piezas \
                         todavía guardan el comienzo de esa pieza en memory.db",
                        p.save_id, p.first_piece
                    ),
                };
                Finding::new("memory.pieces", Severity::Warn, "purged_header", message)
                    .evidence(json!({ "save_id": p.save_id, "first_piece": p.first_piece }))
            })
            .collect(),
    );
    check(
        "memory.disputed",
        match lang {
            Lang::En => "every disputed row is disputed against a live row",
            Lang::Es => "cada fila en disputa está en disputa con una fila viva",
        },
        inv.lonely_disputes
            .iter()
            .map(|id| {
                let message = match lang {
                    Lang::En => format!("#{id} is disputed against no live row; the daily maintenance pass sets it back to active"),
                    Lang::Es => format!(
                        "#{id} está en disputa sin ninguna fila viva enfrente; la pasada diaria de mantenimiento la vuelve a activa"
                    ),
                };
                Finding::new("memory.disputed", Severity::Info, "no_live_rival", message).evidence(json!({ "id": id }))
            })
            .collect(),
    );
    found
}

/// Runs the message lists, newest first.
const RUNS_IN_MESSAGE: usize = 5;
/// Runs the evidence keeps in full, newest first.
const RUNS_IN_EVIDENCE: usize = 20;

/// Which clients whose session-start hook `doctor` checks have it installed for
/// this profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InstalledHooks {
    pub cursor: bool,
    pub antigravity: bool,
}

/// The record of `clawg hook session-start`: `runs` oldest first, and whether
/// this profile's Cursor hook is installed.
pub fn hook_runs(lang: Lang, every_run: &[Run], hook_installed: bool, now_ms: i64, profile: Profile) -> Vec<Finding> {
    hook_runs_for(lang, every_run, InstalledHooks { cursor: hook_installed, antigravity: false }, now_ms, profile)
}

/// The record of `clawg hook session-start`: `runs` oldest first, and which
/// clients have their session-start hook installed. Always `info`: several
/// outcomes are no fault, and which are is not known yet. Without runs, an
/// installed hook says none is recorded, which does not prove it never ran,
/// since a line that cannot be written in time is left out; and no hook says
/// nothing.
pub fn hook_runs_for(lang: Lang, every_run: &[Run], installed: InstalledHooks, now_ms: i64, profile: Profile) -> Vec<Finding> {
    let runs: Vec<Run> = every_run.iter().filter(|run| run.event == Event::SessionStart).cloned().collect();
    let mut by_event: BTreeMap<Event, BTreeMap<Outcome, usize>> = BTreeMap::new();
    for run in every_run {
        *by_event.entry(run.event).or_default().entry(run.outcome).or_default() += 1;
    }
    if runs.is_empty() {
        if !installed.cursor && !installed.antigravity {
            return Vec::new();
        }
        let message = match (lang, installed.cursor, installed.antigravity) {
            (Lang::En, true, false) => "the Cursor hook is installed and no session start is recorded yet: open a new chat in Cursor \
                         and run `clawg doctor` again. A missing line does not tell whether the hook ran, since writing \
                         it can fail without stopping the hook",
            (Lang::Es, true, false) => "el hook de Cursor está instalado y todavía no hay ningún inicio de sesión registrado: abre un \
                         chat nuevo en Cursor y corre `clawg doctor` otra vez. Una línea que falta no dice si el hook \
                         corrió, porque escribirla puede fallar sin frenar el hook",
            (Lang::En, false, true) => "the Antigravity hook is installed and no session start is recorded yet: open a new session in \
                         Antigravity and run `clawg doctor` again. A missing line does not tell whether the hook ran, since \
                         writing it can fail without stopping the hook",
            (Lang::Es, false, true) => "el hook de Antigravity está instalado y todavía no hay ningún inicio de sesión registrado: abre \
                         una sesión nueva en Antigravity y corre `clawg doctor` otra vez. Una línea que falta no dice si el \
                         hook corrió, porque escribirla puede fallar sin frenar el hook",
            (Lang::En, true, true) => "the Cursor and Antigravity hooks are installed and no session start is recorded yet: open a new \
                         chat in Cursor or a new session in Antigravity and run `clawg doctor` again. A missing line does \
                         not tell whether a hook ran, since writing it can fail without stopping the hook",
            (Lang::Es, true, true) => "los hooks de Cursor y Antigravity están instalados y todavía no hay ningún inicio de sesión \
                         registrado: abre un chat nuevo en Cursor o una sesión nueva en Antigravity y corre `clawg doctor` \
                         otra vez. Una línea que falta no dice si un hook corrió, porque escribirla puede fallar sin frenar \
                         el hook",
            (_, false, false) => unreachable!("checked above"),
        };
        let evidence = json!({
            "cursor_hook_installed": installed.cursor,
            "antigravity_hook_installed": installed.antigravity,
            "total": 0,
            "runs": [],
            "by_event": by_event
        });
        return vec![Finding::new("hooks.runs", Severity::Info, "not_run", message)
            .evidence(evidence)
            .step(with_profile("clawg doctor", profile))];
    }
    let newest: Vec<&Run> = runs.iter().rev().take(RUNS_IN_EVIDENCE).collect();
    let listed = newest.len().min(RUNS_IN_MESSAGE);
    let heading = match (lang, listed) {
        (Lang::En, 1) => "the last session start of the hook:".to_string(),
        (Lang::En, n) => format!("the last {n} session starts of the hook, newest first:"),
        (Lang::Es, 1) => "el último inicio de sesión del hook:".to_string(),
        (Lang::Es, n) => format!("los últimos {n} inicios de sesión del hook, el más nuevo primero:"),
    };
    let lines = newest.iter().take(RUNS_IN_MESSAGE).map(|run| {
        format!("{}  {}  {}  {}", age(lang, now_ms.saturating_sub(run.at_ms)), run.client, folder_name(lang, run), what_happened(lang, run))
    });
    let message = std::iter::once(heading).chain(lines).collect::<Vec<_>>().join("\n");
    let evidence = json!({
        "cursor_hook_installed": installed.cursor,
        "antigravity_hook_installed": installed.antigravity,
        "total": runs.len(),
        "runs": newest,
        "by_event": by_event
    });
    vec![Finding::new("hooks.runs", Severity::Info, "recent", message).evidence(evidence)]
}

/// The programs the ledger of missing programs has turned into rules, each
/// with its sessions and how long ago it last failed, and the instruction
/// files (`instructions`: path and text) that name it as a word of their own,
/// since an instruction that asks for a program the machine lacks is where the
/// failures come from. Always `info`: clawg already tells the agent. Nothing
/// without rules.
pub fn tool_rules(lang: Lang, rules: &[Rule], instructions: &[(PathBuf, String)], now_ms: i64) -> Vec<Finding> {
    if rules.is_empty() {
        return Vec::new();
    }
    let named: Vec<Vec<&Path>> = rules
        .iter()
        .map(|rule| instructions.iter().filter(|(_, text)| names_word(text, &rule.program)).map(|(path, _)| path.as_path()).collect())
        .collect();
    let heading = match lang {
        Lang::En => "clawg learned that these programs are missing from this machine's Bash, and says so to the agent when a session starts:",
        Lang::Es => "clawg aprendió que estos programas no existen en el Bash de esta máquina, y se lo dice al agente cuando empieza una sesión:",
    };
    let lines = rules.iter().zip(&named).map(|(rule, files)| {
        let ago = age(lang, now_ms.saturating_sub(rule.last_failure_ms));
        let (sessions, last) = match lang {
            Lang::En => ("sessions", "last failure"),
            Lang::Es => ("sesiones", "último fallo"),
        };
        let mut line = format!("`{}`: {} {sessions}, {last} {ago}", rule.program, rule.sessions);
        if !files.is_empty() {
            let paths = files.iter().map(|path| path.display().to_string()).collect::<Vec<_>>().join(", ");
            let ask = match (lang, files.len()) {
                (Lang::En, 1) => "asks for it: install it or take it out of there",
                (Lang::En, _) => "ask for it: install it or take it out of there",
                (Lang::Es, 1) => "lo pide: conviene instalarlo o sacarlo de ahí",
                (Lang::Es, _) => "lo piden: conviene instalarlo o sacarlo de ahí",
            };
            line.push_str(&format!("; {paths} {ask}"));
        }
        line
    });
    let forget = match lang {
        Lang::En => "Deleting tool-failures.jsonl and tool-failures.1.jsonl in the data directory forgets all of it.",
        Lang::Es => "Borrar tool-failures.jsonl y tool-failures.1.jsonl del directorio de datos olvida todo.",
    };
    let message = std::iter::once(heading.to_string()).chain(lines).chain([forget.to_string()]).collect::<Vec<_>>().join("\n");
    let evidence: Vec<_> = rules
        .iter()
        .zip(&named)
        .map(|(rule, files)| {
            json!({
                "program": rule.program, "tool": rule.tool, "sessions": rule.sessions,
                "last_failure_ms": rule.last_failure_ms, "named_in": files,
            })
        })
        .collect();
    vec![Finding::new("tool_rules", Severity::Info, "learned", message).evidence(json!({ "rules": evidence }))]
}

/// Whether `text` holds `word` as a word of its own: ASCII letters, digits, `_`
/// and `-` before or after it make it part of another (`fd` is not in `fdisk`
/// or in `fd-find`), and the case is exact.
fn names_word(text: &str, word: &str) -> bool {
    let is_word = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    let bytes = text.as_bytes();
    text.match_indices(word).any(|(at, _)| {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(at + word.len()).copied();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// A `settings.json` of Claude Code as it was read: the user's, or the one
/// `--local` writes in a folder.
pub struct SettingsFile {
    pub path: PathBuf,
    pub text: String,
    /// The `.claude/settings.local.json` of a folder.
    pub local: bool,
}

/// Each of `files` that runs clawg at session start for `profile` and lacks the
/// hook of `PostToolUse` or of `PostToolUseFailure`: `clawg update` does not run
/// `setup`, so an install from before them keeps seeing no failed call. Always
/// `info`; the next step is the setup that adds only what is missing.
pub fn tool_hooks(lang: Lang, files: &[SettingsFile], profile: Profile) -> Vec<Finding> {
    files
        .iter()
        .filter_map(|file| {
            let missing = crate::setup::missing_tool_hooks(&file.text, profile);
            if missing.is_empty() {
                return None;
            }
            let step = with_profile(if file.local { "clawg setup claude-code --local" } else { "clawg setup claude-code" }, profile);
            let (path, list) = (file.path.display(), missing.join(", "));
            let message = match lang {
                Lang::En => format!(
                    "{path} runs clawg when a session starts but has no hook for {list}: clawg does not see the programs \
                     that fail in Bash until `{step}` adds them"
                ),
                Lang::Es => format!(
                    "{path} corre clawg al empezar una sesión pero no tiene el hook de {list}: clawg no ve los programas \
                     que fallan en Bash hasta que `{step}` los agregue"
                ),
            };
            Some(
                Finding::new("tool_hooks", Severity::Info, "not_installed", message)
                    .step(step)
                    .evidence(json!({ "path": file.path, "missing": missing })),
            )
        })
        .collect()
}

/// Each of `files` that runs clawg at session start for `profile` and lacks the
/// hook of `Stop`: an install from before it never asks the agent for the
/// session's summary. Always `info`; the next step is the setup that adds it.
pub fn stop_hook(lang: Lang, files: &[SettingsFile], profile: Profile) -> Vec<Finding> {
    files
        .iter()
        .filter(|file| crate::setup::missing_stop_hook(&file.text, profile))
        .map(|file| {
            let step = with_profile(if file.local { "clawg setup claude-code --local" } else { "clawg setup claude-code" }, profile);
            let path = file.path.display();
            let message = match lang {
                Lang::En => format!(
                    "{path} runs clawg when a session starts but has no hook for Stop: clawg does not ask the agent for the \
                     session's summary until `{step}` adds it"
                ),
                Lang::Es => format!(
                    "{path} corre clawg al empezar una sesión pero no tiene el hook de Stop: clawg no le pide al agente el \
                     resumen de la sesión hasta que `{step}` lo agregue"
                ),
            };
            Finding::new("stop_hook", Severity::Info, "not_installed", message)
                .step(step)
                .evidence(json!({ "path": file.path }))
        })
        .collect()
}

/// Whether the profile's daemon runs and, as `daemon.json` says, on which
/// TCP port: what the usage telemetry needs to arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonPort {
    NotRunning,
    /// Running, with the TCP port it bound, `None` over its socket alone.
    Running(Option<u16>),
}

/// The user `settings.json` among `files` that runs clawg for `profile`
/// and whose usage telemetry cannot reach its daemon: the variables are
/// missing and `--telemetry off` was not chosen (`clawg update` does not run
/// `setup`), or they point at the profile's port and the running daemon is
/// not on it. Always `info`.
pub fn usage_telemetry(lang: Lang, files: &[SettingsFile], off_chosen: bool, daemon: DaemonPort, profile: Profile) -> Vec<Finding> {
    let Some(file) = files.iter().find(|f| !f.local && crate::setup::runs_clawg_at_start(&f.text, profile)) else {
        return Vec::new();
    };
    let path = file.path.display();
    let ours = crate::setup::telemetry::endpoint(profile);
    match crate::setup::telemetry::endpoint_in(&file.text) {
        None if !off_chosen => {
            let step = with_profile("clawg setup claude-code", profile);
            let message = match lang {
                Lang::En => format!(
                    "{path} runs clawg but does not send it Claude Code's usage telemetry: `clawg usage` has no cost and \
                     misses the requests outside the conversation until `{step}` turns it on"
                ),
                Lang::Es => format!(
                    "{path} corre clawg pero no le manda la telemetría de uso de Claude Code: `clawg usage` no tiene el \
                     costo ni ve las peticiones fuera de la conversación hasta que `{step}` la encienda"
                ),
            };
            vec![Finding::new("usage_telemetry", Severity::Info, "not_installed", message)
                .step(step)
                .evidence(json!({ "path": file.path }))]
        }
        Some(endpoint) if endpoint == ours => {
            let port = profile.default_port();
            let DaemonPort::Running(bound) = daemon else { return Vec::new() };
            if bound == Some(port) {
                return Vec::new();
            }
            let message = match lang {
                Lang::En => format!(
                    "{path} sends Claude Code's usage telemetry to port {port}, and the running daemon is not on it: \
                     the requests are lost until the daemon starts on the profile's port"
                ),
                Lang::Es => format!(
                    "{path} manda la telemetría de uso de Claude Code al puerto {port}, y el daemon que corre no está en \
                     él: las peticiones se pierden hasta que el daemon arranque en el puerto del perfil"
                ),
            };
            vec![Finding::new("usage_telemetry", Severity::Info, "other_port", message)
                .evidence(json!({ "path": file.path, "endpoint": endpoint, "daemon_port": bound }))]
        }
        _ => Vec::new(),
    }
}

/// How long ago, in words, for a clock that may have gone back.
fn age(lang: Lang, elapsed_ms: i64) -> String {
    let minutes = elapsed_ms.max(0) / 60_000;
    let (hours, days) = (minutes / 60, minutes / (24 * 60));
    match lang {
        Lang::En => match minutes {
            0 => "just now".to_string(),
            1..=59 => format!("{minutes} min ago"),
            _ if days == 0 => format!("{hours} h ago"),
            _ if days == 1 => "1 day ago".to_string(),
            _ => format!("{days} days ago"),
        },
        Lang::Es => match minutes {
            0 => "ahora".to_string(),
            1..=59 => format!("hace {minutes} min"),
            _ if days == 0 => format!("hace {hours} h"),
            _ if days == 1 => "hace 1 día".to_string(),
            _ => format!("hace {days} días"),
        },
    }
}

/// The last part of the run's folder, whichever separator it came with, or
/// how many folders there were.
fn folder_name(lang: Lang, run: &Run) -> String {
    match (&run.folder, run.roots) {
        (Some(folder), _) => {
            let last = folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default();
            if last.is_empty() { folder.clone() } else { last.to_string() }
        }
        (None, Some(n)) if n > 1 => match lang {
            Lang::En => format!("({n} folders)"),
            Lang::Es => format!("({n} carpetas)"),
        },
        _ => match lang {
            Lang::En => "(no folder)".to_string(),
            Lang::Es => "(sin carpeta)".to_string(),
        },
    }
}

fn size(lang: Lang, bytes: usize) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let kb = format!("{:.1} KB", bytes as f64 / 1024.0);
    match lang {
        Lang::En => kb,
        Lang::Es => kb.replace('.', ","),
    }
}

/// What became of the memory in a run, in words; what was printed besides is
/// said when there was something.
fn what_happened(lang: Lang, run: &Run) -> String {
    let reason = match (run.outcome, lang) {
        (Outcome::Injected, Lang::En) => return format!("injected {}", size(lang, run.bytes)),
        (Outcome::Injected, Lang::Es) => return format!("inyectó {}", size(lang, run.bytes)),
        (Outcome::EmptyContext, Lang::En) => "no memories to show",
        (Outcome::EmptyContext, Lang::Es) => "sin memorias para mostrar",
        (Outcome::SeveralFolders, Lang::En) => "several folders",
        (Outcome::SeveralFolders, Lang::Es) => "varias carpetas",
        (Outcome::NoFolder, Lang::En) => "no folder",
        (Outcome::NoFolder, Lang::Es) => "sin carpeta",
        (Outcome::NoDaemon, Lang::En) => "the daemon did not answer",
        (Outcome::NoDaemon, Lang::Es) => "el daemon no respondió",
        (Outcome::ProjectRefused, Lang::En) => "the project was refused",
        (Outcome::ProjectRefused, Lang::Es) => "se rechazó el proyecto",
        (Outcome::DaemonError, Lang::En) => "the daemon failed",
        (Outcome::DaemonError, Lang::Es) => "el daemon falló",
        (Outcome::TimedOut, Lang::En) => "it ran out of time",
        (Outcome::TimedOut, Lang::Es) => "se acabó el tiempo",
        (Outcome::BadInput, Lang::En) => "the input could not be read",
        (Outcome::BadInput, Lang::Es) => "la entrada no se pudo leer",
        (Outcome::OtherClient, Lang::En) => "a Claude Code hook that Cursor runs",
        (Outcome::OtherClient, Lang::Es) => "un hook de Claude Code que corre Cursor",
        (Outcome::SummaryAsked, Lang::En) => "asked for the session summary",
        (Outcome::SummaryAsked, Lang::Es) => "pidió el resumen de la sesión",
        (Outcome::SummaryNotDue, Lang::En) => "no summary was due",
        (Outcome::SummaryNotDue, Lang::Es) => "no tocaba pedir el resumen",
        (Outcome::Ended, Lang::En) => "the session ended",
        (Outcome::Ended, Lang::Es) => "la sesión terminó",
    };
    match (lang, run.bytes) {
        (Lang::En, 0) => format!("nothing: {reason}"),
        (Lang::Es, 0) => format!("nada: {reason}"),
        (Lang::En, bytes) => format!("nothing: {reason}; printed {}", size(lang, bytes)),
        (Lang::Es, bytes) => format!("nada: {reason}; imprimió {}", size(lang, bytes)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clawg_core::memory::backup::{snapshot_name, Reason};
    use clawg_core::memory::inspect::{
        DanglingRevived, DanglingSuperseded, FailedSave, HashDuplicates, PurgedHeader, TopicVersions,
    };
    use clawg_core::memory::identity::candidate_id;
    use clawg_core::memory::store_lock::StoreHolder;

    const P: Profile = Profile::Dev;
    const L: Lang = Lang::En;

    fn kinds(found: &[Finding]) -> Vec<(&'static str, Severity, &'static str)> {
        found.iter().map(|f| (f.check_id, f.severity, f.reason_code)).collect()
    }

    #[test]
    fn native_memory_is_named_until_every_file_is_imported() {
        let dir = Path::new("/home/u/.claude/projects");
        let files: Vec<(String, String)> = [("-work-app", "a.md"), ("-work-app", "b.md"), ("-work-web", "c.md")]
            .iter()
            .map(|(p, f)| (p.to_string(), f.to_string()))
            .collect();
        let imported = |origins: &[&str]| origins.iter().map(|o| o.to_string()).collect::<Vec<_>>();

        let missing = native_memory(L, dir, &files, &imported(&["claude-code:-work-app/a.md", "engram:x"]), true, P);
        assert_eq!(kinds(&missing), [("native_memory", Severity::Info, "not_imported")]);
        assert_eq!(missing[0].evidence, json!({ "dir": dir, "projects": 2, "files": 3, "not_imported": 2 }));
        assert_eq!(
            missing[0].safe_next_step.as_deref(),
            Some("clawg import --from claude-code /home/u/.claude/projects --dry-run --profile dev")
        );
        assert!(!missing[0].requires_confirmation, "a dry run writes nothing");
        assert_eq!(missing[0].message, "Claude Code's own memory has 2 of 3 files clawg has not imported");
        let es = native_memory(Lang::Es, dir, &files, &[], true, P);
        assert_eq!(es[0].message, "la memoria propia de Claude Code tiene 3 de 3 archivos que clawg no importó");

        let all = imported(&["claude-code:-work-app/a.md", "claude-code:-work-app/b.md", "claude-code:-work-web/c.md"]);
        assert_eq!(kinds(&native_memory(L, dir, &files, &all, true, P)), [("native_memory", Severity::Ok, "healthy")]);
        assert!(native_memory(L, dir, &files, &[], false, P).is_empty(), "without the server, two memories are no news");
        assert!(native_memory(L, dir, &[], &[], true, P).is_empty(), "nothing to import");
        let spaced = native_memory(L, Path::new("/home/u/my claude/projects"), &files, &[], true, P);
        assert!(spaced[0].safe_next_step.as_deref().unwrap().contains("'/home/u/my claude/projects'"), "{spaced:?}");
    }

    #[test]
    fn shell_words_are_quoted_only_when_a_shell_would_read_them() {
        assert_eq!(shell_word("op-1"), "op-1");
        assert_eq!(shell_word("/home/u/.clawg-dev"), "/home/u/.clawg-dev");
        assert_eq!(shell_word("a b"), "'a b'");
        assert_eq!(shell_word("it's;rm"), r"'it'\''s;rm'");
        assert_eq!(shell_word(""), "''");
    }

    #[test]
    fn data_dir_findings() {
        let dir = Path::new("/home/u/.clawg-dev");
        assert_eq!(kinds(&data_dir(L, dir, DirState::Missing)), [("data_dir", Severity::Info, "missing")]);
        assert_eq!(kinds(&data_dir(L, dir, DirState::Present { mode: Some(0o40700) })), [("data_dir", Severity::Ok, "healthy")]);
        assert_eq!(kinds(&data_dir(L, dir, DirState::Present { mode: None })), [("data_dir", Severity::Ok, "healthy")]);
        let open = data_dir(L, dir, DirState::Present { mode: Some(0o40755) });
        assert_eq!(kinds(&open), [("data_dir", Severity::Warn, "open_mode")]);
        assert_eq!(open[0].evidence["mode"], "0755");
        assert_eq!(open[0].safe_next_step.as_deref(), Some("chmod 700 /home/u/.clawg-dev"));
    }

    #[test]
    fn socket_findings() {
        let path = Path::new("/tmp/clawg.sock");
        assert_eq!(kinds(&socket(L, path, &Ok(()))), [("socket", Severity::Ok, "healthy")]);
        let long = socket(L, path, &Err(SocketError::TooLong { path: path.into(), len: 120, limit: 108 }));
        assert_eq!(kinds(&long), [("socket", Severity::Error, "path_unusable")]);
        assert_eq!((long[0].evidence["len"].as_u64(), long[0].evidence["limit"].as_u64()), (Some(120), Some(108)));
    }

    #[test]
    fn owner_findings() {
        assert_eq!(kinds(&store_owner(L, None)), [("store.owner", Severity::Ok, "healthy")]);
        let owner = StoreOwner { holder: StoreHolder::Daemon, pid: 42, started_at_ms: 0 };
        let held = store_owner(L, Some(&owner));
        assert_eq!(kinds(&held), [("store.owner", Severity::Info, "held")]);
        assert_eq!((held[0].evidence["holder"].as_str(), held[0].evidence["pid"].as_u64()), (Some("daemon"), Some(42)));
    }

    #[test]
    fn schema_findings_follow_the_plan() {
        let at = |state| StoreProbe { state, db_version: Some(10), binary_version: 17 };
        let cases = [
            (ProbeState::Missing, Severity::Info, "missing"),
            (ProbeState::Unreadable("not a database".into()), Severity::Error, "unreadable"),
            (ProbeState::Schema(SchemaPlan::Fresh), Severity::Info, "fresh"),
            (ProbeState::Schema(SchemaPlan::UpToDate), Severity::Ok, "healthy"),
            (ProbeState::Schema(SchemaPlan::Pending { from: 10, to: 17 }), Severity::Info, "pending"),
            (ProbeState::Schema(SchemaPlan::Newer { db: 20, binary: 17 }), Severity::Error, "newer"),
            (ProbeState::Schema(SchemaPlan::Diverged { version: 9 }), Severity::Error, "diverged"),
        ];
        for (state, severity, reason) in cases {
            assert_eq!(kinds(&schema(L, &at(state), P)), [("store.schema", severity, reason)]);
        }
        let pending = schema(L, &at(ProbeState::Schema(SchemaPlan::Pending { from: 10, to: 17 })), P);
        assert_eq!(pending[0].safe_next_step.as_deref(), Some("clawg serve --profile dev"));
        assert!(pending[0].requires_confirmation, "a start migrates the store");
    }

    #[test]
    fn contract_findings() {
        let expected = clawg_core::memory::embedder::expected_contract();
        let stored = |model_id: &str, dim: i64, prefix: &str| StoredContract {
            model_id: model_id.into(),
            dim,
            query_prefix: prefix.into(),
            passage_prefix: prefix.into(),
        };
        assert_eq!(kinds(&contract(L, None, &expected)), [("store.contract", Severity::Info, "not_recorded")]);
        let same = stored(&expected.model_id, expected.dim as i64, &expected.query_prefix);
        assert_eq!(kinds(&contract(L, Some(&same), &expected)), [("store.contract", Severity::Ok, "healthy")]);
        let cls = stored(clawg_core::memory::embedder::LEGACY_CLS_MODEL_ID, expected.dim as i64, &expected.query_prefix);
        assert_eq!(kinds(&contract(L, Some(&cls), &expected)), [("store.contract", Severity::Info, "pooling_upgrade")]);
        for other in [
            stored("other-model", expected.dim as i64, &expected.query_prefix),
            stored(&expected.model_id, 768, &expected.query_prefix),
            stored(&expected.model_id, expected.dim as i64, "passage: "),
        ] {
            let found = contract(L, Some(&other), &expected);
            assert_eq!(kinds(&found), [("store.contract", Severity::Error, "mismatch")]);
            assert_eq!(found[0].evidence["stored"]["model_id"], other.model_id);
        }
    }

    #[test]
    fn backup_findings() {
        let now = 1_791_827_476_123;
        let ago = |days: i64, reason| snapshot_name(now - days * DAY_MS, reason);
        let fresh = vec![ago(40, Reason::PreMigration), ago(2, Reason::Manual), "notes.txt".to_string()];
        let found = backups(L, &fresh, true, now, P);
        assert_eq!(kinds(&found), [("backup.age", Severity::Ok, "healthy")]);
        assert_eq!((found[0].evidence["age_days"].as_i64(), found[0].evidence["snapshots"].as_u64()), (Some(2), Some(2)));

        let stale = backups(L, &[ago(90, Reason::Manual)], true, now, P);
        assert_eq!(kinds(&stale), [("backup.age", Severity::Warn, "stale")]);
        assert_eq!(stale[0].evidence["age_days"], 90);
        assert_eq!(stale[0].safe_next_step.as_deref(), Some("clawg backup --profile dev"));
        assert!(!stale[0].requires_confirmation);

        assert_eq!(kinds(&backups(L, &["notes.txt".into()], true, now, P)), [("backup.age", Severity::Warn, "none")]);
        assert_eq!(kinds(&backups(L, &[], false, now, P)), [("backup.age", Severity::Ok, "healthy")]);
    }

    #[test]
    fn spill_findings() {
        assert_eq!(kinds(&spill(L, None, None)), [("spill", Severity::Ok, "healthy")]);
        let both = spill(L, Some(Path::new("/d/ingest-pending.jsonl")), Some((Path::new("/d/ingest-pending.rejected.jsonl"), 3)));
        assert_eq!(kinds(&both), [("spill", Severity::Info, "pending"), ("spill", Severity::Warn, "rejected")]);
        assert_eq!(both[1].evidence["lines"], 3);
    }

    #[test]
    fn sharing_findings() {
        assert_eq!(kinds(&sharing(L, None, P)), [("sharing", Severity::Ok, "healthy")]);
        let bad = sharing(L, Some("sharing.json has version 2; this clawg reads version 1"), P);
        assert_eq!(kinds(&bad), [("sharing", Severity::Warn, "invalid")]);
        assert_eq!(bad[0].safe_next_step.as_deref(), Some("clawg sharing --profile dev"));
    }

    #[test]
    fn preferences_findings() {
        let path = Path::new("/d/preferences.json");
        assert!(preferences(L, &PreferencesState::Missing, path).is_empty(), "no file, no finding");
        assert_eq!(kinds(&preferences(L, &PreferencesState::Readable, path)), [("preferences", Severity::Ok, "healthy")]);
        let bad = preferences(L, &PreferencesState::Invalid("preferences.json has version 2; this clawg reads version 1".into()), path);
        assert_eq!(kinds(&bad), [("preferences", Severity::Warn, "invalid")]);
        assert!(bad[0].message.contains("version 2") && bad[0].message.contains("without a language preference"), "{}", bad[0].message);
        assert_eq!(bad[0].safe_next_step, None, "the file is the user's to fix");
        assert_eq!(bad[0].evidence["path"], "/d/preferences.json");
    }

    #[test]
    fn protocol_block_findings() {
        let path = Path::new("/home/u/.claude/CLAUDE.md");
        let own = Version::parse("0.88.0").unwrap();
        let installed = |freshness, written_by: Option<&str>| BlockState::Installed {
            freshness,
            written_by: written_by.map(|v| Version::parse(v).unwrap()),
        };
        let check = |state: &BlockState, preferred| protocol_block(L, state, preferred, own, path, P);
        for preferred in [true, false] {
            let ok = check(&installed(Freshness::Current, Some("0.87.0")), preferred);
            assert_eq!(kinds(&ok), [("protocol_block", Severity::Ok, "healthy")]);
            assert_eq!(ok[0].evidence, json!({ "path": path, "written_by": "0.87.0", "this_version": "0.88.0" }));

            let stale = check(&installed(Freshness::Stale, None), preferred);
            assert_eq!(kinds(&stale), [("protocol_block", Severity::Warn, "stale")]);
            assert_eq!(stale[0].safe_next_step.as_deref(), Some("clawg setup claude-code --profile dev"));
            assert_eq!(stale[0].evidence, json!({ "path": path, "written_by": null, "this_version": "0.88.0" }));
            assert!(stale[0].message.contains("not the one this clawg writes"), "{}", stale[0].message);
            assert!(stale[0].message.contains("than in the server's instructions"), "{}", stale[0].message);
            assert_eq!(stale[0].message.contains("preferred language"), preferred, "{}", stale[0].message);

            let newer = check(&installed(Freshness::Newer, Some("0.90.0")), preferred);
            assert_eq!(kinds(&newer), [("protocol_block", Severity::Info, "newer")]);
            assert_eq!(newer[0].safe_next_step, None, "the step would take the protocol back to an older text");
            assert!(newer[0].message.contains("later clawg") && newer[0].message.contains("0.90.0"), "{}", newer[0].message);
            assert_eq!(newer[0].evidence["written_by"], "0.90.0");

            let unreadable = check(&BlockState::Unreadable("a lone marker".into()), preferred);
            assert_eq!(kinds(&unreadable), [("protocol_block", Severity::Warn, "unreadable")]);
            assert_eq!(unreadable[0].evidence["path"], "/home/u/.claude/CLAUDE.md");
        }
        let missing = check(&BlockState::Missing, true);
        assert_eq!(kinds(&missing), [("protocol_block", Severity::Info, "not_installed")]);
        assert_eq!(missing[0].safe_next_step.as_deref(), Some("clawg setup claude-code --profile dev"));
        assert!(check(&BlockState::Missing, false).is_empty(), "no block and no preference: nothing to say");
    }

    #[test]
    fn outbox_findings() {
        let facts = OutboxFacts {
            pending: 2,
            failed: vec![FailedSave { operation_id: "op 1".into(), agent_id: "claude-code".into(), attempts: 3 }],
        };
        let found = outbox(L, &facts, false, P);
        assert_eq!(kinds(&found), [("outbox", Severity::Warn, "failed"), ("outbox", Severity::Info, "pending")]);
        assert_eq!(
            found[0].safe_next_step.as_deref(),
            Some("clawg outbox retry 'op 1' --agent claude-code --profile dev")
        );
        assert!(found[0].requires_confirmation);
        assert_eq!(kinds(&outbox(L, &OutboxFacts { pending: 2, failed: vec![] }, true, P)), [("outbox", Severity::Ok, "healthy")]);
        assert_eq!(kinds(&outbox(L, &OutboxFacts::default(), false, P)), [("outbox", Severity::Ok, "healthy")]);
    }

    #[test]
    fn agent_findings() {
        let rows = |mcp_live| {
            vec![
                AgentRows { agent_id: None, live: 1, total: 1 },
                AgentRows { agent_id: Some("claude-code".into()), live: 5, total: 7 },
                AgentRows { agent_id: Some(FALLBACK_AGENT_ID.into()), live: mcp_live, total: 2 },
            ]
        };
        let clean = agents(L, &rows(0));
        assert_eq!(kinds(&clean), [("agents", Severity::Ok, "healthy")]);
        assert_eq!(clean[0].evidence["agents"][1], json!({ "agent_id": "claude-code", "live": 5, "total": 7 }));
        let split = agents(L, &rows(2));
        assert_eq!(kinds(&split), [("agents", Severity::Ok, "healthy"), ("agents", Severity::Warn, "fallback_agent")]);
        assert_eq!(split[1].evidence["live"], 2);
    }

    #[test]
    fn project_findings() {
        let root = if cfg!(windows) { r"C:\work\proj" } else { "/work/proj" };
        let good = ProjectRow { id: derive_project_id(Path::new(root)), root_path: root.into() };
        assert_eq!(kinds(&projects(L, std::slice::from_ref(&good))), [("projects", Severity::Ok, "healthy")]);
        let bad = ProjectRow { id: "proj-0000".into(), root_path: root.into() };
        let found = projects(L, &[good, bad]);
        assert_eq!(kinds(&found), [("projects", Severity::Warn, "id_mismatch")]);
        assert_eq!(found[0].evidence["project_id"], "proj-0000");
    }

    #[test]
    fn a_project_id_assigned_to_its_root_is_ok() {
        let root = if cfg!(windows) { r"C:\work\proj" } else { "/work/proj" };
        let assigned = ProjectRow { id: candidate_id(Path::new(root), 3), root_path: root.into() };
        assert_eq!(kinds(&projects(L, &[assigned])), [("projects", Severity::Ok, "healthy")]);
    }

    #[test]
    fn project_remote_findings() {
        let remote = |remote: &str, project_id: &str| RemoteRow { remote: remote.into(), project_id: project_id.into() };
        let root = |id: &str, root_path: &str, origin: Option<&str>| {
            (ProjectRow { id: id.into(), root_path: root_path.into() }, origin.map(str::to_string))
        };
        let healthy = [remote("github.com/acme/a", "app-1a2b"), remote("github.com/acme/w", "w-3c4d")];
        let roots = [root("app-1a2b", "/work/app", Some("github.com/acme/a")), root("w-3c4d", "/else/w", None)];
        let ok = project_remotes(L, &healthy, &roots);
        assert_eq!(kinds(&ok), [("project_remotes", Severity::Ok, "healthy")]);
        assert_eq!(ok[0].evidence["remotes"], 2);

        let fused = [remote("github.com/acme/b", "app-1a2b"), remote("github.com/acme/a", "app-1a2b"), remote("github.com/acme/w", "w-3c4d")];
        let roots = [
            root("app-1a2b", "/work/app", Some("github.com/acme/b")),
            root("app-5e6f", "/review/a", Some("github.com/acme/a")),
            root("w-3c4d", "/else/w", Some("github.com/acme/w")),
        ];
        let found = project_remotes(L, &fused, &roots);
        assert_eq!(kinds(&found), [("project_remotes", Severity::Warn, "several_remotes")]);
        assert_eq!(
            found[0].evidence,
            json!({
                "project_id": "app-1a2b",
                "remotes": ["github.com/acme/a", "github.com/acme/b"],
                "roots": [
                    { "root_id": "app-1a2b", "root_path": "/work/app", "origin": "github.com/acme/b" },
                    { "root_id": "app-5e6f", "root_path": "/review/a", "origin": "github.com/acme/a" },
                ],
            })
        );
        assert_eq!(found[0].safe_next_step, None);
    }

    #[test]
    fn invariant_findings() {
        let healthy = invariants(L, &Invariants::default());
        assert_eq!(
            kinds(&healthy),
            [
                ("memory.topic", Severity::Ok, "healthy"),
                ("memory.superseded_by", Severity::Ok, "healthy"),
                ("memory.revived_from", Severity::Ok, "healthy"),
                ("memory.content_hash", Severity::Ok, "healthy"),
                ("memory.pieces", Severity::Ok, "healthy"),
                ("memory.disputed", Severity::Ok, "healthy"),
            ]
        );
        let broken = Invariants {
            topic_versions: vec![TopicVersions { agents: vec![Some("a".into()), None], project_id: None, saves: vec![1, 4] }],
            dangling_superseded: vec![
                DanglingSuperseded { id: 2, superseded_by: Some(9), cause: Some("revision".into()) },
                DanglingSuperseded { id: 3, superseded_by: Some(9), cause: Some("verdict".into()) },
                DanglingSuperseded { id: 5, superseded_by: None, cause: None },
            ],
            dangling_revived: vec![DanglingRevived { id: 6, revived_from: 8 }],
            hash_duplicates: vec![HashDuplicates { agents: vec![Some("a".into())], project_id: None, ids: vec![10, 11] }],
            purged_headers: vec![PurgedHeader { save_id: 3, first_piece: 40 }],
            lonely_disputes: vec![12],
        };
        let found = invariants(L, &broken);
        assert_eq!(
            kinds(&found),
            [
                ("memory.topic", Severity::Warn, "several_live_saves"),
                ("memory.superseded_by", Severity::Warn, "dangling"),
                ("memory.superseded_by", Severity::Info, "dangling_verdict"),
                ("memory.superseded_by", Severity::Warn, "dangling"),
                ("memory.revived_from", Severity::Info, "dangling"),
                ("memory.content_hash", Severity::Warn, "live_duplicates"),
                ("memory.pieces", Severity::Warn, "purged_header"),
                ("memory.disputed", Severity::Info, "no_live_rival"),
            ]
        );
        assert_eq!(found[0].evidence["saves"], json!([1, 4]));
        assert_eq!(found[0].evidence["agents"], json!(["a", null]), "the authors, a row no agent saved as null");
        assert_eq!(found[6].evidence["save_id"], 3);
    }

    fn registered(rows: &[(&str, &str, i64, Option<&str>)]) -> Vec<RegistryRow> {
        rows.iter()
            .map(|(id, name, created_at, merged_into)| RegistryRow {
                id: id.to_string(),
                name: name.to_string(),
                created_at: *created_at,
                merged_into: merged_into.map(str::to_string),
                deleted_at: None,
            })
            .collect()
    }

    fn print(root_id: &str, project_id: &str, remote: Option<&str>, root_commit: &str) -> FolderPrint {
        FolderPrint {
            root_id: root_id.into(),
            project_id: Some(project_id.into()),
            remote: remote.map(str::to_string),
            root_commit: Some(root_commit.into()),
        }
    }

    fn id_rows(project_id: &str, memories: i64) -> IdRows {
        IdRows { project_id: project_id.into(), memories, live_memories: memories }
    }

    /// Two that share a name, two whose folders share a first commit, two
    /// forks and a tombstone of one of them.
    fn lookalikes() -> (Vec<RegistryRow>, Vec<FolderPrint>) {
        let registry = registered(&[
            ("api-1a2b", "App", 1, None),
            ("app-3c4d", "app", 5, None),
            ("lib-5e6f", "lib", 2, None),
            ("lib2-7a8b", "lib2", 6, None),
            ("forka-0001", "forka", 3, None),
            ("forkb-0002", "forkb", 4, None),
            ("old-0003", "old", 0, Some("lib-5e6f")),
        ]);
        let prints = vec![
            print("lib-5e6f", "lib-5e6f", Some("github.com/acme/lib"), "c1"),
            print("lib2-7a8b", "lib2-7a8b", None, "c1"),
            print("old-0003", "old-0003", None, "c1"),
            print("forka-0001", "forka-0001", Some("github.com/acme/fork"), "c2"),
            print("forkb-0002", "forkb-0002", Some("github.com/other/fork"), "c2"),
        ];
        (registry, prints)
    }

    #[test]
    fn the_duplicates_are_named_by_name_and_by_first_commit() {
        let (registry, prints) = lookalikes();

        let found = project_duplicates(L, &registry, &prints, &[], P);

        let named: Vec<(&str, &serde_json::Value, Option<&str>)> =
            found.iter().map(|f| (f.reason_code, &f.evidence["project_ids"], f.safe_next_step.as_deref())).collect();
        assert_eq!(
            named,
            vec![
                (
                    "same_name",
                    &json!(["api-1a2b", "app-3c4d"]),
                    Some("clawg projects merge app-3c4d --into api-1a2b --dry-run --profile dev")
                ),
                (
                    "same_first_commit",
                    &json!(["lib-5e6f", "lib2-7a8b"]),
                    Some("clawg projects merge lib2-7a8b --into lib-5e6f --dry-run --profile dev")
                ),
            ],
            "a fork, with a remote of its own, is not one; a tombstone is its target: {found:#?}"
        );
        assert!(found.iter().all(|f| f.severity == Severity::Warn && !f.requires_confirmation));
        assert_eq!(found[1].evidence["root_commit"], "c1");
        assert_eq!(project_duplicates(L, &registered(&[("a-0001", "a", 1, None)]), &[], &[], P)[0].reason_code, "healthy");
    }

    #[test]
    fn a_pair_kept_apart_is_no_duplicate() {
        let (registry, prints) = lookalikes();
        let answered = [("lib-5e6f".to_string(), "lib2-7a8b".to_string())];

        let found = project_duplicates(L, &registry, &prints, &answered, P);

        let reasons: Vec<&str> = found.iter().map(|f| f.reason_code).collect();
        assert_eq!(reasons, vec!["same_name"]);
    }

    #[test]
    fn an_id_without_a_project_is_named() {
        let registry = registered(&[("web-3c4d", "web", 1, None)]);

        let found = project_orphans(L, &registry, &[id_rows("orphan-9f9f", 1), id_rows("web-3c4d", 2)]);

        assert_eq!(found.len(), 1);
        assert_eq!((found[0].reason_code, found[0].safe_next_step.as_deref()), ("no_project", None));
        assert_eq!(found[0].evidence, json!({ "project_id": "orphan-9f9f", "memories": 1 }));
        assert_eq!(project_orphans(L, &registry, &[id_rows("web-3c4d", 2)])[0].reason_code, "healthy");
    }

    #[test]
    fn rows_under_a_merged_project_and_a_broken_chain_are_named() {
        let registry = registered(&[
            ("web-3c4d", "web", 1, None),
            ("app-1a2b", "app", 2, Some("web-3c4d")),
            ("loop-0001", "loop", 3, Some("loop-0002")),
            ("loop-0002", "loop", 4, Some("loop-0001")),
            ("lost-0003", "lost", 5, Some("gone-0004")),
        ]);

        let found = project_merges(L, &registry, &[id_rows("app-1a2b", 1), id_rows("web-3c4d", 3)], P);

        let named: Vec<(&str, &serde_json::Value)> = found.iter().map(|f| (f.reason_code, &f.evidence["project_id"])).collect();
        assert_eq!(
            named,
            vec![
                ("rows_under_merged", &json!("app-1a2b")),
                ("broken_merge", &json!("loop-0001")),
                ("broken_merge", &json!("loop-0002")),
                ("broken_merge", &json!("lost-0003")),
            ]
        );
        assert_eq!(found[0].evidence["merged_into"], "web-3c4d");
        assert_eq!(found[0].safe_next_step.as_deref(), Some("clawg projects merge app-1a2b --into web-3c4d --dry-run --profile dev"));
        assert_eq!(found[3].safe_next_step, None);
        assert_eq!(project_merges(L, &registry[..2], &[id_rows("web-3c4d", 3)], P)[0].reason_code, "healthy");
    }

    /// Every finding a check can give, for the facts that give it.
    fn every_finding(lang: Lang) -> Vec<Finding> {
        let analysis = |shadowed, duplicates| Analysis {
            installs: vec![super::super::Install { path: "/old/clawg".into(), is_current: false }],
            winner: Some("/old/clawg".into()),
            shadowed,
            duplicates,
        };
        let dir = Path::new("/home/u/.clawg-dev");
        let sock = Path::new("/tmp/clawg.sock");
        let probe = |state| StoreProbe { state, db_version: Some(10), binary_version: 17 };
        let expected = clawg_core::memory::embedder::expected_contract();
        let stored = |model_id: &str| StoredContract {
            model_id: model_id.into(),
            dim: expected.dim as i64,
            query_prefix: expected.query_prefix.clone(),
            passage_prefix: expected.passage_prefix.clone(),
        };
        let now = 1_791_827_476_123;
        let snapshot = |days: i64| clawg_core::memory::backup::snapshot_name(now - days * DAY_MS, clawg_core::memory::backup::Reason::Manual);
        let path = Path::new("/d/preferences.json");
        let owner = StoreOwner { holder: StoreHolder::Daemon, pid: 42, started_at_ms: 0 };
        let failed = OutboxFacts {
            pending: 2,
            failed: vec![FailedSave { operation_id: "op".into(), agent_id: "a".into(), attempts: 3 }],
        };
        let agent_rows = [AgentRows { agent_id: Some(FALLBACK_AGENT_ID.into()), live: 2, total: 2 }];
        let root = if cfg!(windows) { r"C:\work\proj" } else { "/work/proj" };
        let broken = Invariants {
            topic_versions: vec![TopicVersions { agents: vec![None], project_id: None, saves: vec![1, 4] }],
            dangling_superseded: vec![
                DanglingSuperseded { id: 2, superseded_by: Some(9), cause: Some("revision".into()) },
                DanglingSuperseded { id: 3, superseded_by: Some(9), cause: Some("verdict".into()) },
            ],
            dangling_revived: vec![DanglingRevived { id: 6, revived_from: 8 }],
            hash_duplicates: vec![HashDuplicates { agents: vec![None], project_id: None, ids: vec![10, 11] }],
            purged_headers: vec![PurgedHeader { save_id: 3, first_piece: 40 }],
            lonely_disputes: vec![12],
        };
        let mut all = Vec::new();
        all.extend(path_check(lang, &analysis(true, true)));
        all.extend(path_check(lang, &analysis(false, false)));
        all.extend(data_dir(lang, dir, DirState::Missing));
        all.extend(data_dir(lang, dir, DirState::Present { mode: Some(0o40755) }));
        all.extend(data_dir(lang, dir, DirState::Present { mode: Some(0o40700) }));
        all.extend(socket(lang, sock, &Ok(())));
        all.extend(socket(lang, sock, &Err(SocketError::TooLong { path: sock.into(), len: 120, limit: 108 })));
        all.extend(store_owner(lang, None));
        all.extend(store_owner(lang, Some(&owner)));
        for state in [
            ProbeState::Missing,
            ProbeState::Unreadable("not a database".into()),
            ProbeState::Schema(SchemaPlan::Fresh),
            ProbeState::Schema(SchemaPlan::UpToDate),
            ProbeState::Schema(SchemaPlan::Pending { from: 10, to: 17 }),
            ProbeState::Schema(SchemaPlan::Newer { db: 20, binary: 17 }),
            ProbeState::Schema(SchemaPlan::Diverged { version: 9 }),
        ] {
            all.extend(schema(lang, &probe(state), P));
        }
        all.extend(contract(lang, None, &expected));
        all.extend(contract(lang, Some(&stored(&expected.model_id)), &expected));
        all.extend(contract(lang, Some(&stored(clawg_core::memory::embedder::LEGACY_CLS_MODEL_ID)), &expected));
        all.extend(contract(lang, Some(&stored("other-model")), &expected));
        all.extend(backups(lang, &[], false, now, P));
        all.extend(backups(lang, &[], true, now, P));
        all.extend(backups(lang, &[snapshot(1)], true, now, P));
        all.extend(backups(lang, &[snapshot(90)], true, now, P));
        all.extend(spill(lang, None, None));
        all.extend(spill(lang, Some(Path::new("/d/spill")), Some((Path::new("/d/rejected"), 1))));
        all.extend(spill(lang, None, Some((Path::new("/d/rejected"), 3))));
        all.extend(sharing(lang, None, P));
        all.extend(sharing(lang, Some("sharing.json is not valid"), P));
        all.extend(preferences(lang, &PreferencesState::Readable, path));
        all.extend(preferences(lang, &PreferencesState::Invalid("preferences.json is not valid".into()), path));
        let own = Version::parse("0.88.0").unwrap();
        let installed = |freshness, written_by: Option<&str>| BlockState::Installed {
            freshness,
            written_by: written_by.map(|v| Version::parse(v).unwrap()),
        };
        let ag_path = Path::new("/home/u/.gemini/config/GEMINI.md");
        for state in [
            installed(Freshness::Current, Some("0.88.0")),
            installed(Freshness::Stale, None),
            installed(Freshness::Newer, Some("0.90.0")),
            BlockState::Missing,
            BlockState::Unreadable("a lone marker".into()),
        ] {
            for preferred in [true, false] {
                all.extend(protocol_block(lang, &state, preferred, own, path, P));
                all.extend(antigravity_protocol_block(lang, &state, preferred, true, own, ag_path, P));
            }
        }
        all.extend(hook_runs_for(lang, &[], InstalledHooks { cursor: false, antigravity: true }, NOW, P));
        all.extend(hook_runs_for(lang, &[], InstalledHooks { cursor: true, antigravity: true }, NOW, P));
        all.extend(outbox(lang, &failed, false, P));
        all.extend(outbox(lang, &OutboxFacts { pending: 1, failed: vec![] }, false, P));
        all.extend(outbox(lang, &OutboxFacts::default(), false, P));
        all.extend(agents(lang, &agent_rows));
        all.extend(agents(lang, &[]));
        all.extend(projects(lang, &[ProjectRow { id: "proj-0000".into(), root_path: root.into() }]));
        all.extend(projects(lang, &[]));
        let fused = [
            RemoteRow { remote: "github.com/acme/a".into(), project_id: "proj-0000".into() },
            RemoteRow { remote: "github.com/acme/b".into(), project_id: "proj-0000".into() },
        ];
        all.extend(project_remotes(lang, &fused, &[(ProjectRow { id: "proj-0000".into(), root_path: root.into() }, None)]));
        all.extend(project_remotes(lang, &[], &[]));
        all.extend(invariants(lang, &broken));
        all.extend(invariants(lang, &Invariants::default()));
        let (lookalike, prints) = lookalikes();
        all.extend(project_duplicates(lang, &lookalike, &prints, &[], P));
        all.extend(project_duplicates(lang, &[], &[], &[], P));
        let registry = registered(&[("web-3c4d", "web", 1, None), ("app-1a2b", "app", 2, Some("web-3c4d")), ("lost-0003", "lost", 5, Some("gone-0004"))]);
        all.extend(project_orphans(lang, &registry, &[id_rows("orphan-9f9f", 1), id_rows("other-9f9e", 2)]));
        all.extend(project_orphans(lang, &registry, &[]));
        all.extend(project_merges(lang, &registry, &[id_rows("app-1a2b", 1), id_rows("app-1a2b", 2)], P));
        all.extend(project_merges(lang, &registry[..1], &[], P));
        let gone = RegistryRow { deleted_at: Some(9), ..registered(&[("gone-1a2b", "gone", 7, None)]).remove(0) };
        let opens = [OpenDelete { project_id: "gone-1a2b".into(), delete_id: 4 }];
        all.extend(project_deletes(lang, std::slice::from_ref(&gone), &[id_rows("gone-1a2b", 1)], &opens));
        all.extend(project_deletes(lang, &[gone], &[], &opens));
        let lost = DeclaredSubfolder { parent_id: "web-3c4d".into(), subpath: "apps/web".into(), project_id: "nowhere-9f9f".into() };
        all.extend(project_subfolders(lang, &registry, &[lost]));
        all.extend(project_subfolders(lang, &registry, &[]));
        all
    }

    fn path_check(lang: Lang, analysis: &Analysis) -> Vec<Finding> {
        path(lang, analysis)
    }

    #[test]
    fn the_findings_are_the_same_in_both_languages_but_their_message() {
        let (en, es) = (every_finding(Lang::En), every_finding(Lang::Es));
        assert_eq!(en.len(), es.len());
        for (en, es) in en.iter().zip(&es) {
            assert_ne!(en.message, es.message, "{} {} has one message in both languages", en.check_id, en.reason_code);
            assert_eq!(Finding { message: String::new(), ..en.clone() }, Finding { message: String::new(), ..es.clone() });
        }
    }

    #[test]
    fn a_finding_in_spanish_agrees_with_its_number() {
        let es = every_finding(Lang::Es);
        let messages: Vec<&str> = es.iter().map(|f| f.message.as_str()).collect();
        for expected in [
            "el snapshot más nuevo tiene 1 día",
            "el snapshot más nuevo tiene 90 días",
            "1 línea de saves que un clawg anterior no pudo leer se guarda aparte",
            "3 líneas de saves que un clawg anterior no pudo leer se guardan aparte",
            "1 save aceptado espera en el outbox",
            "2 saves aceptados esperan en el outbox",
            "1 agente tiene filas",
            "0 agentes tienen filas",
            "1 fila está guardada bajo orphan-9f9f",
            "2 filas están guardadas bajo other-9f9e",
            "1 fila sigue bajo app-1a2b",
            "2 filas siguen bajo app-1a2b",
        ] {
            assert!(messages.iter().any(|m| m.starts_with(expected)), "no message starts with {expected:?}: {messages:#?}");
        }
    }

    fn deleted(id: &str, name: &str, created_at: i64, merged_into: Option<&str>) -> RegistryRow {
        RegistryRow { deleted_at: Some(9), ..registered(&[(id, name, created_at, merged_into)]).remove(0) }
    }

    #[test]
    fn a_deleted_project_is_no_duplicate_nor_orphan() {
        let mut registry = registered(&[("web-3c4d", "web", 1, None), ("lib2-7a8b", "lib2", 6, None)]);
        registry.extend([
            deleted("app-1a2b", "web", 2, None),
            deleted("lib-5e6f", "lib", 3, None),
            registered(&[("old-0003", "old", 0, Some("lib-5e6f"))]).remove(0),
        ]);
        let prints = vec![
            print("lib-5e6f", "lib-5e6f", None, "c1"),
            print("lib2-7a8b", "lib2-7a8b", None, "c1"),
            print("old-0003", "old-0003", None, "c1"),
        ];

        // It has the name of a live project and the first commit of another,
        // and a tombstone leads to it: it is none of their duplicate.
        assert_eq!(project_duplicates(L, &registry, &prints, &[], P)[0].reason_code, "healthy");
        // Its rows, live or not, are saved under a project.
        let found = project_orphans(L, &registry, &[id_rows("app-1a2b", 3), id_rows("lib-5e6f", 1)]);
        assert_eq!(found[0].reason_code, "healthy", "{found:?}");
        // A chain of merges that ends in it is not broken.
        let found = project_merges(L, &registry, &[], P);
        assert_eq!(found[0].reason_code, "healthy", "{found:?}");
    }

    #[test]
    fn live_rows_under_a_deleted_project_are_named() {
        let mut registry = registered(&[("web-3c4d", "web", 1, None)]);
        registry.extend([deleted("gone-1a2b", "gone", 2, None), deleted("quiet-3c4d", "quiet", 3, None)]);
        let rows = [
            IdRows { project_id: "gone-1a2b".into(), memories: 3, live_memories: 1 },
            IdRows { project_id: "quiet-3c4d".into(), memories: 3, live_memories: 0 },
            id_rows("web-3c4d", 2),
        ];
        let opens = [OpenDelete { project_id: "gone-1a2b".into(), delete_id: 4 }];

        let found = project_deletes(L, &registry, &rows, &opens);

        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].reason_code, found[0].severity, found[0].safe_next_step.as_deref()), ("live_under_deleted", Severity::Warn, None));
        assert_eq!(
            found[0].evidence,
            json!({ "project_id": "gone-1a2b", "delete_id": 4, "live_memories": 1 })
        );
        let without = project_deletes(L, &registry, &rows, &[]);
        assert_eq!(without[0].evidence["delete_id"], serde_json::Value::Null, "a deleted project with no open delete");
        let healthy = project_deletes(L, &registry, &[id_rows("web-3c4d", 2)], &opens);
        assert_eq!((healthy[0].reason_code, &healthy[0].evidence), ("healthy", &json!({ "deleted": 2 })));
    }

    #[test]
    fn a_declaration_whose_projects_are_gone_is_named() {
        let mut registry = registered(&[("mono-1a2b", "mono", 1, None), ("old-0002", "old", 2, Some("mono-1a2b"))]);
        registry.push(deleted("web-3c4d", "web", 3, None));
        let declared = |parent: &str, subpath: &str, project: &str| DeclaredSubfolder {
            parent_id: parent.into(),
            subpath: subpath.into(),
            project_id: project.into(),
        };
        let all = [
            declared("mono-1a2b", "apps/web", "web-3c4d"),
            declared("old-0002", "apps/api", "mono-1a2b"),
            declared("mono-1a2b", "libs/ui", "ui-9f9f"),
            declared("gone-0004", "docs", "mono-1a2b"),
        ];

        let found = project_subfolders(L, &registry, &all);

        assert_eq!(found.len(), 2, "a tombstone or a deleted project on a side is no finding: {found:?}");
        assert_eq!((found[0].reason_code, found[0].severity, found[0].safe_next_step.as_deref()), ("broken_subfolder", Severity::Warn, None));
        assert_eq!(found[0].evidence, json!({ "repository_id": "mono-1a2b", "subpath": "libs/ui", "project_id": "ui-9f9f" }));
        assert_eq!(found[1].evidence["repository_id"], "gone-0004");
        let healthy = project_subfolders(L, &registry, &all[..2]);
        assert_eq!((healthy[0].reason_code, &healthy[0].evidence), ("healthy", &json!({ "declared": 2 })));
    }

    const MIN: i64 = 60_000;
    const NOW: i64 = 1_000_000 * MIN;

    fn hook_run(minutes_ago: i64, outcome: Outcome) -> Run {
        Run {
            at_ms: NOW - minutes_ago * MIN,
            client: "cursor".into(),
            agent: "cursor".into(),
            source: None,
            outcome,
            bytes: 0,
            elapsed_ms: 5,
            roots: Some(1),
            folder: Some("/c:/Users/me/claw-garden".into()),
            cursor_version: Some("3.28.0".into()),
            input_keys: vec!["workspace_roots".into()],
            event: Event::SessionStart,
        }
    }

    #[test]
    fn the_hook_runs_count_each_event_and_list_only_the_starts() {
        let mut runs = vec![hook_run(9, Outcome::Injected), hook_run(3, Outcome::Injected)];
        for (minutes_ago, event, outcome) in [
            (8, Event::UserPromptSubmit, Outcome::EmptyContext),
            (7, Event::UserPromptSubmit, Outcome::EmptyContext),
            (6, Event::Stop, Outcome::SummaryAsked),
            (5, Event::Stop, Outcome::SummaryNotDue),
            (1, Event::SessionEnd, Outcome::Ended),
        ] {
            runs.push(Run { event, ..hook_run(minutes_ago, outcome) });
        }
        let found = hook_runs(Lang::En, &runs, true, NOW, Profile::Prod);
        assert_eq!(found[0].evidence["total"], 2, "only the session starts are listed");
        assert_eq!(found[0].evidence["runs"].as_array().unwrap().len(), 2);
        assert_eq!(found[0].message.lines().count(), 3, "{}", found[0].message);
        assert_eq!(
            found[0].evidence["by_event"],
            json!({
                "session_start": { "injected": 2 },
                "user_prompt_submit": { "empty_context": 2 },
                "stop": { "summary_asked": 1, "summary_not_due": 1 },
                "session_end": { "ended": 1 },
            })
        );
        let only_prompts = vec![Run { event: Event::UserPromptSubmit, ..hook_run(1, Outcome::EmptyContext) }];
        let not_run = &hook_runs(Lang::En, &only_prompts, true, NOW, Profile::Prod)[0];
        assert_eq!(not_run.reason_code, "not_run");
        assert!(not_run.message.contains("no session start is recorded"), "the other events are runs too: {}", not_run.message);
    }

    #[test]
    fn recent_runs_are_listed_newest_first_five_in_the_message_and_twenty_in_the_evidence() {
        let runs: Vec<Run> = (0..25).map(|i| hook_run(25 - i, Outcome::NoDaemon)).collect();
        let found = hook_runs(L, &runs, false, NOW, P);

        assert_eq!(kinds(&found), [("hooks.runs", Severity::Info, "recent")]);
        let lines: Vec<&str> = found[0].message.lines().collect();
        assert_eq!(lines.len(), 6, "a heading and five runs: {}", found[0].message);
        assert!(lines[1].starts_with("1 min ago"), "{lines:?}");
        assert!(lines[5].starts_with("5 min ago"), "{lines:?}");
        let evidence = found[0].evidence["runs"].as_array().unwrap();
        assert_eq!(evidence.len(), 20);
        assert_eq!((evidence[0]["at_ms"].as_i64(), evidence[19]["at_ms"].as_i64()), (Some(NOW - MIN), Some(NOW - 20 * MIN)));
        assert_eq!(found[0].evidence["total"], 25);
        assert_eq!(evidence[0]["folder"], "/c:/Users/me/claw-garden", "the evidence is the run in full");
    }

    #[test]
    fn a_run_reads_as_age_client_folder_and_what_happened() {
        let mut injected = hook_run(5, Outcome::Injected);
        injected.bytes = 3_277;
        let mut several = hook_run(125, Outcome::SeveralFolders);
        (several.roots, several.folder) = (Some(4), None);
        let mut down = hook_run(26 * 60, Outcome::NoDaemon);
        down.folder = Some(r"C:\Users\me\pdf-service\".into());

        let es = hook_runs(Lang::Es, &[down.clone(), several.clone(), injected.clone()], false, NOW, P);
        let lines: Vec<&str> = es[0].message.lines().skip(1).collect();
        assert_eq!(lines[0], "hace 5 min  cursor  claw-garden  inyectó 3,2 KB");
        assert_eq!(lines[1], "hace 2 h  cursor  (4 carpetas)  nada: varias carpetas");
        assert_eq!(lines[2], "hace 1 día  cursor  pdf-service  nada: el daemon no respondió");
        let en = hook_runs(L, &[injected], false, NOW, P);
        assert_eq!(en[0].message.lines().nth(1), Some("5 min ago  cursor  claw-garden  injected 3.2 KB"));
    }

    #[test]
    fn a_folder_is_named_by_its_last_part() {
        let named = |folder: Option<&str>, roots: Option<usize>| {
            let mut run = hook_run(1, Outcome::Injected);
            (run.folder, run.roots) = (folder.map(String::from), roots);
            folder_name(L, &run)
        };
        assert_eq!(named(Some("/c:/Users/me/claw-garden"), Some(1)), "claw-garden");
        assert_eq!(named(Some(r"C:\Users\me\pdf-service\"), None), "pdf-service");
        assert_eq!(named(Some("/"), None), "/");
        assert_eq!(named(None, Some(4)), "(4 folders)");
        assert_eq!(named(None, Some(0)), "(no folder)");
        assert_eq!(named(None, None), "(no folder)");
    }

    #[test]
    fn ages_are_counted_in_words() {
        let at = |lang, ms: i64| age(lang, ms);
        assert_eq!(at(Lang::Es, 20_000), "ahora");
        assert_eq!(at(Lang::Es, -5 * MIN), "ahora", "a clock that went back");
        assert_eq!(at(Lang::Es, 59 * MIN), "hace 59 min");
        assert_eq!(at(Lang::Es, 3 * 60 * MIN), "hace 3 h");
        assert_eq!(at(Lang::Es, 24 * 60 * MIN), "hace 1 día");
        assert_eq!(at(Lang::Es, 49 * 60 * MIN), "hace 2 días");
        assert_eq!(at(Lang::En, 20_000), "just now");
        assert_eq!(at(Lang::En, 24 * 60 * MIN), "1 day ago");
        assert_eq!(at(Lang::En, 72 * 60 * MIN), "3 days ago");
    }

    #[test]
    fn every_outcome_has_words_and_none_raises_the_severity() {
        use Outcome::*;
        for outcome in [Injected, EmptyContext, SeveralFolders, NoFolder, NoDaemon, ProjectRefused, DaemonError, TimedOut, BadInput, OtherClient] {
            for lang in [Lang::En, Lang::Es] {
                let found = hook_runs(lang, &[hook_run(1, outcome)], true, NOW, P);
                assert_eq!(found[0].severity, Severity::Info, "{outcome:?}");
                let line = found[0].message.lines().nth(1).unwrap();
                assert!(!line.contains('_'), "{outcome:?} reads as an identifier: {line}");
            }
        }
        let mut printed = hook_run(1, Outcome::NoDaemon);
        printed.bytes = 300;
        let line = hook_runs(L, &[printed], false, NOW, P)[0].message.lines().nth(1).unwrap().to_string();
        assert!(line.ends_with("nothing: the daemon did not answer; printed 300 B"), "{line}");
    }

    #[test]
    fn a_run_stamped_at_the_extremes_does_not_panic() {
        for at_ms in [i64::MIN, i64::MAX, 0] {
            let mut run = hook_run(1, Outcome::Injected);
            run.at_ms = at_ms;
            assert_eq!(hook_runs(L, &[run], false, NOW, P)[0].severity, Severity::Info);
        }
    }

    #[test]
    fn bad_input_does_not_claim_the_input_was_not_json() {
        for (lang, said) in [(Lang::En, "the input could not be read"), (Lang::Es, "la entrada no se pudo leer")] {
            let line = hook_runs(lang, &[hook_run(1, Outcome::BadInput)], false, NOW, P)[0].message.lines().nth(1).unwrap().to_string();
            assert!(line.ends_with(said), "{line}");
            assert!(!line.contains("JSON"), "{line}");
        }
    }

    #[test]
    fn an_installed_hook_with_no_runs_says_so_and_none_installed_says_nothing() {
        assert_eq!(hook_runs(L, &[], false, NOW, P), []);
        let found = hook_runs(L, &[], true, NOW, P);
        assert_eq!(kinds(&found), [("hooks.runs", Severity::Info, "not_run")]);
        assert!(found[0].message.contains("installed") && found[0].message.contains("new chat"), "{}", found[0].message);
        assert!(found[0].message.contains("does not tell whether the hook ran"), "the record is best effort: {}", found[0].message);
        assert!(!found[0].message.contains("not running"), "{}", found[0].message);
        assert_eq!(found[0].safe_next_step.as_deref(), Some("clawg doctor --profile dev"));
        assert!(!found[0].requires_confirmation);
        let es = hook_runs(Lang::Es, &[], true, NOW, P);
        assert!(es[0].message.contains("chat nuevo"), "{}", es[0].message);
        assert!(es[0].message.contains("no dice si el hook corrió"), "{}", es[0].message);
        assert!(!es[0].message.contains("no está corriendo"), "{}", es[0].message);
        let with_runs_and_no_hook = hook_runs(L, &[hook_run(1, Outcome::Injected)], false, NOW, P);
        assert_eq!(kinds(&with_runs_and_no_hook), [("hooks.runs", Severity::Info, "recent")]);
    }

    fn rule(program: &str, sessions: usize, days_ago: i64) -> Rule {
        Rule { tool: "Bash".into(), program: program.into(), sessions, last_failure_ms: NOW - days_ago * DAY_MS }
    }

    #[test]
    fn the_learned_rules_are_listed_with_the_files_that_ask_for_them() {
        let rules = [rule("eza", 2, 3), rule("fd", 3, 1), rule("bat", 2, 5)];
        let user = PathBuf::from("/home/u/.claude/CLAUDE.md");
        let project = PathBuf::from("/work/app/CLAUDE.md");
        let instructions = [
            (user.clone(), "Use `eza` instead of ls. Run fdisk -l to list disks. Never use rm.".to_string()),
            (project.clone(), "Search with fd, not find. Both eza and fd are installed on my machines.".to_string()),
        ];

        let found = tool_rules(L, &rules, &instructions, NOW);

        assert_eq!(kinds(&found), [("tool_rules", Severity::Info, "learned")]);
        let finding = &found[0];
        assert_eq!(finding.safe_next_step, None);
        let lines: Vec<&str> = finding.message.lines().collect();
        assert!(lines[0].starts_with("clawg learned that these programs are missing from this machine's Bash"), "{}", finding.message);
        assert_eq!(
            lines[1],
            "`eza`: 2 sessions, last failure 3 days ago; /home/u/.claude/CLAUDE.md, /work/app/CLAUDE.md ask for it: install it or take it out of there"
        );
        assert_eq!(
            lines[2],
            "`fd`: 3 sessions, last failure 1 day ago; /work/app/CLAUDE.md asks for it: install it or take it out of there",
            "fdisk does not name fd"
        );
        assert_eq!(lines[3], "`bat`: 2 sessions, last failure 5 days ago", "no file asks for it");
        assert!(lines[4].contains("tool-failures.jsonl") && lines[4].contains("tool-failures.1.jsonl") && lines[4].contains("forgets all"), "{}", lines[4]);
        assert_eq!(
            finding.evidence,
            json!({ "rules": [
                { "program": "eza", "tool": "Bash", "sessions": 2, "last_failure_ms": NOW - 3 * DAY_MS, "named_in": [user, project] },
                { "program": "fd", "tool": "Bash", "sessions": 3, "last_failure_ms": NOW - DAY_MS, "named_in": [project] },
                { "program": "bat", "tool": "Bash", "sessions": 2, "last_failure_ms": NOW - 5 * DAY_MS, "named_in": [] },
            ]})
        );

        let spanish = tool_rules(Lang::Es, &rules[..1], &instructions[..1], NOW);
        let lines: Vec<&str> = spanish[0].message.lines().collect();
        assert!(lines[0].starts_with("clawg aprendió que estos programas no existen en el Bash de esta máquina"), "{}", spanish[0].message);
        assert_eq!(
            lines[1],
            "`eza`: 2 sesiones, último fallo hace 3 días; /home/u/.claude/CLAUDE.md lo pide: conviene instalarlo o sacarlo de ahí"
        );
        assert!(lines[2].contains("Borrar tool-failures.jsonl y tool-failures.1.jsonl"), "{}", lines[2]);
    }

    #[test]
    fn no_rules_no_finding() {
        assert_eq!(tool_rules(L, &[], &[(PathBuf::from("/home/u/CLAUDE.md"), "use eza".to_string())], NOW), []);
    }

    fn settings_of(hooks: serde_json::Value) -> String {
        json!({ "theme": "dark", "hooks": hooks }).to_string()
    }

    fn clawg_hook(event_arg: &str, profile: &str) -> serde_json::Value {
        json!({ "type": "command", "command": "/opt/clawg/clawg",
            "args": ["hook", event_arg, "--agent", "claude-code", "--profile", profile], "timeout": 5 })
    }

    fn settings(path: &str, local: bool, text: String) -> SettingsFile {
        SettingsFile { path: PathBuf::from(path), text, local }
    }

    #[test]
    fn a_session_start_hook_without_the_tool_hooks_is_reported() {
        let old = settings_of(json!({
            "SessionStart": [{ "hooks": [clawg_hook("session-start", "dev")] }],
            "UserPromptSubmit": [{ "hooks": [clawg_hook("user-prompt-submit", "dev")] }]
        }));
        let found = tool_hooks(L, &[settings("/home/u/.claude/settings.json", false, old.clone())], P);
        assert_eq!(kinds(&found), [("tool_hooks", Severity::Info, "not_installed")]);
        assert_eq!(found[0].safe_next_step.as_deref(), Some("clawg setup claude-code --profile dev"));
        assert!(!found[0].requires_confirmation);
        assert!(found[0].message.contains("/home/u/.claude/settings.json") && found[0].message.contains("PostToolUse, PostToolUseFailure"), "{}", found[0].message);
        assert_eq!(found[0].evidence, json!({ "path": "/home/u/.claude/settings.json", "missing": ["PostToolUse", "PostToolUseFailure"] }));

        let local = tool_hooks(L, &[settings("/work/app/.claude/settings.local.json", true, old)], P);
        assert_eq!(local[0].safe_next_step.as_deref(), Some("clawg setup claude-code --local --profile dev"));
        let es = tool_hooks(Lang::Es, &[settings("/home/u/.claude/settings.json", false, settings_of(json!({ "SessionStart": [{ "hooks": [clawg_hook("session-start", "dev")] }] })))], P);
        assert!(es[0].message.contains("no tiene el hook de PostToolUse, PostToolUseFailure"), "{}", es[0].message);

        let half = settings_of(json!({
            "SessionStart": [{ "hooks": [clawg_hook("session-start", "dev")] }],
            "PostToolUse": [{ "matcher": "Bash", "hooks": [clawg_hook("post-tool-use", "dev")] }]
        }));
        let half = tool_hooks(L, &[settings("s.json", false, half)], P);
        assert_eq!(half[0].evidence["missing"], json!(["PostToolUseFailure"]));

        let elsewhere = settings_of(json!({
            "SessionStart": [{ "hooks": [clawg_hook("session-start", "dev")] }],
            "PostToolUse": [{ "matcher": "Edit", "hooks": [clawg_hook("post-tool-use", "dev")] }],
            "PostToolUseFailure": [{ "hooks": [clawg_hook("post-tool-use-failure", "dev")] }, { "matcher": "Bash", "hooks": [clawg_hook("post-tool-use-failure", "dev")] }]
        }));
        let elsewhere = tool_hooks(L, &[settings("s.json", false, elsewhere)], P);
        assert_eq!(elsewhere[0].evidence["missing"], json!(["PostToolUse"]), "a tool hook counts only under the Bash matcher");

        let complete = settings_of(json!({
            "SessionStart": [{ "hooks": [clawg_hook("session-start", "dev")] }],
            "PostToolUse": [{ "matcher": "Bash", "hooks": [clawg_hook("post-tool-use", "dev")] }],
            "PostToolUseFailure": [{ "matcher": "Bash", "hooks": [clawg_hook("post-tool-use-failure", "dev")] }]
        }));
        let other_profile = settings_of(json!({ "SessionStart": [{ "hooks": [clawg_hook("session-start", "prod")] }] }));
        let no_session_start = settings_of(json!({ "UserPromptSubmit": [{ "hooks": [clawg_hook("user-prompt-submit", "dev")] }] }));
        for quiet in [complete, other_profile, no_session_start, "not json".to_string(), "{}".to_string()] {
            assert_eq!(tool_hooks(L, &[settings("s.json", false, quiet.clone())], P), [], "{quiet}");
        }
    }

    fn with_telemetry(endpoint: Option<&str>) -> String {
        let mut value: serde_json::Value =
            serde_json::from_str(&settings_of(json!({ "SessionStart": [{ "hooks": [clawg_hook("session-start", "dev")] }] }))).unwrap();
        if let Some(endpoint) = endpoint {
            value["env"] = json!({ "OTEL_EXPORTER_OTLP_LOGS_ENDPOINT": endpoint });
        }
        value.to_string()
    }

    #[test]
    fn the_usage_telemetry_is_named_when_it_cannot_arrive() {
        let user = |text: String| [settings("/home/u/.claude/settings.json", false, text)];
        let ours = "http://127.0.0.1:27381/otlp/v1/logs";

        let missing = usage_telemetry(L, &user(with_telemetry(None)), false, DaemonPort::NotRunning, P);
        assert_eq!(kinds(&missing), [("usage_telemetry", Severity::Info, "not_installed")]);
        assert_eq!(missing[0].safe_next_step.as_deref(), Some("clawg setup claude-code --profile dev"));
        let es = usage_telemetry(Lang::Es, &user(with_telemetry(None)), false, DaemonPort::NotRunning, P);
        assert!(es[0].message.contains("no le manda la telemetría"), "{}", es[0].message);
        for lang in [L, Lang::Es] {
            for (endpoint, daemon) in [(None, DaemonPort::NotRunning), (Some(ours), DaemonPort::Running(None))] {
                let said = &usage_telemetry(lang, &user(with_telemetry(endpoint)), false, daemon, P)[0].message;
                assert!(!said.contains("  "), "one space between words: {said}");
            }
        }

        for daemon in [DaemonPort::Running(Some(40000)), DaemonPort::Running(None)] {
            let elsewhere = usage_telemetry(L, &user(with_telemetry(Some(ours))), false, daemon, P);
            assert_eq!(kinds(&elsewhere), [("usage_telemetry", Severity::Info, "other_port")], "{daemon:?}");
            assert_eq!(elsewhere[0].safe_next_step, None);
        }

        let off = usage_telemetry(L, &user(with_telemetry(None)), true, DaemonPort::NotRunning, P);
        let arriving = usage_telemetry(L, &user(with_telemetry(Some(ours))), false, DaemonPort::Running(Some(27381)), P);
        let down = usage_telemetry(L, &user(with_telemetry(Some(ours))), false, DaemonPort::NotRunning, P);
        let other_profile = usage_telemetry(L, &user(with_telemetry(Some("http://127.0.0.1:27380/otlp/v1/logs"))), false, DaemonPort::NotRunning, P);
        let not_clawg = usage_telemetry(L, &user("{}".to_string()), false, DaemonPort::NotRunning, P);
        let local = usage_telemetry(L, &[settings("/work/app/.claude/settings.local.json", true, with_telemetry(None))], false, DaemonPort::NotRunning, P);
        for (name, quiet) in [("off", off), ("arriving", arriving), ("down", down), ("other profile", other_profile), ("not clawg", not_clawg), ("local", local)] {
            assert_eq!(quiet, [], "{name}");
        }
    }

    #[test]
    fn a_settings_without_the_stop_hook_is_named() {
        let old = settings_of(json!({ "SessionStart": [{ "hooks": [clawg_hook("session-start", "dev")] }] }));
        let found = stop_hook(L, &[settings("/home/u/.claude/settings.json", false, old.clone())], P);
        assert_eq!(kinds(&found), [("stop_hook", Severity::Info, "not_installed")]);
        assert_eq!(found[0].safe_next_step.as_deref(), Some("clawg setup claude-code --profile dev"));
        assert!(found[0].message.contains("/home/u/.claude/settings.json") && found[0].message.contains("Stop"), "{}", found[0].message);
        assert_eq!(found[0].evidence, json!({ "path": "/home/u/.claude/settings.json" }));
        let local = stop_hook(L, &[settings("/work/app/.claude/settings.local.json", true, old.clone())], P);
        assert_eq!(local[0].safe_next_step.as_deref(), Some("clawg setup claude-code --local --profile dev"));
        let es = stop_hook(Lang::Es, &[settings("s.json", false, old)], P);
        assert!(es[0].message.contains("no tiene el hook de Stop"), "{}", es[0].message);

        let complete = settings_of(json!({
            "SessionStart": [{ "hooks": [clawg_hook("session-start", "dev")] }],
            "Stop": [{ "hooks": [clawg_hook("stop", "dev")] }]
        }));
        let other_profile = settings_of(json!({ "SessionStart": [{ "hooks": [clawg_hook("session-start", "prod")] }] }));
        for quiet in [complete, other_profile, "not json".to_string(), "{}".to_string()] {
            assert_eq!(stop_hook(L, &[settings("s.json", false, quiet.clone())], P), [], "{quiet}");
        }
    }

    #[test]
    fn usage_record_warns_of_unread_responses_with_their_version() {
        let unread = vec![UsageUnread {
            agent: "claude-code".into(),
            client_version: "9.0.0".into(),
            lines: 3,
        }];

        let found = usage_record(Lang::En, &UsageState::Read(unread));

        assert_eq!(found.len(), 1);
        let said = (found[0].severity, found[0].reason_code);
        assert_eq!(said, (Severity::Warn, "unread_responses"));
        assert!(found[0].message.contains("9.0.0"), "{}", found[0].message);
        assert_eq!(found[0].evidence["unread"][0]["lines"], 3);
        let none = usage_record(Lang::En, &UsageState::Read(Vec::new()));
        assert_eq!(none[0].severity, Severity::Ok);
        assert!(usage_record(Lang::En, &UsageState::Missing).is_empty());
        let broken = UsageState::Unreadable("dañado".into());
        let said = usage_record(Lang::Es, &broken);
        assert_eq!(said[0].reason_code, "unreadable");
    }

    #[test]
    fn an_installed_antigravity_hook_with_no_runs_is_reported() {
        let none = InstalledHooks::default();
        assert_eq!(hook_runs_for(L, &[], none, NOW, P), []);

        let ag = InstalledHooks { cursor: false, antigravity: true };
        let found = hook_runs_for(L, &[], ag, NOW, P);
        assert_eq!(kinds(&found), [("hooks.runs", Severity::Info, "not_run")]);
        assert!(found[0].message.contains("Antigravity"), "{}", found[0].message);
        assert!(found[0].message.contains("does not tell whether the hook ran"), "{}", found[0].message);
        assert_eq!(found[0].safe_next_step.as_deref(), Some("clawg doctor --profile dev"));
        assert_eq!(found[0].evidence["cursor_hook_installed"], false);
        assert_eq!(found[0].evidence["antigravity_hook_installed"], true);

        let es = hook_runs_for(Lang::Es, &[], ag, NOW, P);
        assert!(es[0].message.contains("Antigravity"), "{}", es[0].message);
        assert!(es[0].message.contains("no dice si el hook corrió"), "{}", es[0].message);

        let both = InstalledHooks { cursor: true, antigravity: true };
        let found_both = hook_runs_for(L, &[], both, NOW, P);
        assert!(found_both[0].message.contains("Cursor") && found_both[0].message.contains("Antigravity"), "{}", found_both[0].message);
        assert_eq!(found_both[0].evidence["cursor_hook_installed"], true);
        assert_eq!(found_both[0].evidence["antigravity_hook_installed"], true);
    }

    #[test]
    fn antigravity_protocol_block_findings() {
        let path = Path::new("/home/u/.gemini/config/GEMINI.md");
        let own = Version::parse("0.110.0").unwrap();
        let installed = |freshness, written_by: Option<&str>| BlockState::Installed {
            freshness,
            written_by: written_by.map(|v| Version::parse(v).unwrap()),
        };
        for preferred in [true, false] {
            let ok = antigravity_protocol_block(L, &installed(Freshness::Current, Some("0.109.0")), preferred, false, own, path, P);
            assert_eq!(kinds(&ok), [("antigravity.protocol_block", Severity::Ok, "healthy")]);
            assert_eq!(ok[0].evidence, json!({ "path": path, "written_by": "0.109.0", "this_version": "0.110.0" }));
            assert!(ok[0].message.contains("GEMINI.md"), "{}", ok[0].message);

            let stale = antigravity_protocol_block(L, &installed(Freshness::Stale, None), preferred, false, own, path, P);
            assert_eq!(kinds(&stale), [("antigravity.protocol_block", Severity::Warn, "stale")]);
            assert_eq!(stale[0].safe_next_step.as_deref(), Some("clawg setup antigravity --profile dev"));
            assert_eq!(stale[0].evidence, json!({ "path": path, "written_by": null, "this_version": "0.110.0" }));
            assert!(stale[0].message.contains("GEMINI.md"), "{}", stale[0].message);
            assert_eq!(stale[0].message.contains("preferred language"), preferred, "{}", stale[0].message);

            let newer = antigravity_protocol_block(L, &installed(Freshness::Newer, Some("0.120.0")), preferred, false, own, path, P);
            assert_eq!(kinds(&newer), [("antigravity.protocol_block", Severity::Info, "newer")]);
            assert_eq!(newer[0].safe_next_step, None);
            assert_eq!(newer[0].evidence["written_by"], "0.120.0");

            let unreadable = antigravity_protocol_block(L, &BlockState::Unreadable("a lone marker".into()), preferred, false, own, path, P);
            assert_eq!(kinds(&unreadable), [("antigravity.protocol_block", Severity::Warn, "unreadable")]);
            assert_eq!(unreadable[0].evidence["path"], "/home/u/.gemini/config/GEMINI.md");
        }

        // Without Antigravity hook installed, a missing block never produces noise even with a preferred language.
        assert!(antigravity_protocol_block(L, &BlockState::Missing, true, false, own, path, P).is_empty());
        assert!(antigravity_protocol_block(L, &BlockState::Missing, false, false, own, path, P).is_empty());
        assert!(antigravity_protocol_block(L, &BlockState::Missing, false, true, own, path, P).is_empty());

        // With Antigravity hook installed AND a preferred language, missing block reports not_installed.
        let missing = antigravity_protocol_block(L, &BlockState::Missing, true, true, own, path, P);
        assert_eq!(kinds(&missing), [("antigravity.protocol_block", Severity::Info, "not_installed")]);
        assert_eq!(missing[0].safe_next_step.as_deref(), Some("clawg setup antigravity --profile dev"));
    }
}
