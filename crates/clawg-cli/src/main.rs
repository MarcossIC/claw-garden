//! The `clawg` binary.
//!
//! Parses, dispatches, and turns a failure into an exit code and a line on
//! stderr. Nothing else — every subcommand's behaviour lives in `clawg_cli`,
//! where it is testable without running this.
//!
//! Exit codes: `0` success, `1` a runtime failure (message on stderr), `2` a
//! usage error (clap's own), except under `clawg hook` and for `clawg` alone,
//! where a usage error is `1`: a client reads `2` from a hook as "block", and a
//! client that ignores a hook's `args` runs the binary alone.

use std::path::PathBuf;
use std::process::ExitCode;

use clawg_cli::backup;
use clawg_cli::compact;
use clawg_cli::cli::{
    is_bare_invocation, is_hook_invocation, preferences_profile, sharing_profile, Cli, Command,
    PreferencesAction, ProfileArg, SetPreference, SetupClient, UnsetPreference,
    UsageAction,
};
use clawg_cli::daemon::lifecycle::now_ms;
use clawg_cli::daemon::serve;
use clawg_cli::doctor;
use clawg_cli::error::CliError;
use clawg_cli::export;
use clawg_cli::hook;
use clawg_cli::import;
use clawg_cli::review;
use clawg_cli::mcp;
use clawg_cli::memories;
use clawg_cli::metrics;
use clawg_cli::outbox;
use clawg_cli::projects;
use clawg_cli::restore;
use clawg_cli::running::Running;
use clawg_cli::secrets;
use clawg_cli::setup;
use clawg_cli::preferences::{self, language};
use clawg_cli::sharing;
use clawg_cli::status;
use clawg_cli::stop;
use clawg_cli::undelete;
use clawg_cli::update;
use clawg_cli::usage;
use clawg_cli::user_path;
use clawg_core::memory::embedder::keep_one_malloc_arena;
use clawg_core::metrics::health::Doctor;
use clawg_core::paths::data_dir;
use clawg_core::usage::store::UsageError;

/// Exit code for "the command ran and failed", as opposed to clap's `2` for
/// "the command was never valid".
const EXIT_FAILURE: u8 = 1;

fn main() -> ExitCode {
    let hook = is_hook_invocation(std::env::args_os());
    let bare = is_bare_invocation(std::env::args_os());
    let cli = match Cli::parse_args(std::env::args_os()) {
        Ok(cli) => cli,
        // A client reads 2 from a hook as "block the session or the prompt".
        Err(e) if (hook || bare) && e.use_stderr() => {
            let _ = e.print();
            return ExitCode::from(EXIT_FAILURE);
        }
        Err(e) => e.exit(),
    };
    init_logging();
    let serves = matches!(cli.command, Command::Serve { .. });
    if cli.command.loads_the_model() {
        // Before the runtime exists: the allocator setting only reaches the
        // threads that have not allocated yet.
        keep_one_malloc_arena();
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(e) => {
            eprintln!("clawg: cannot start the async runtime: {e}");
            return ExitCode::from(EXIT_FAILURE);
        }
    };

    let code = match runtime.block_on(dispatch(cli)) {
        Ok(code) => code,
        Err(message) => {
            // stderr, always: `clawg mcp` owns stdout as its protocol
            // transport, and the other subcommands print machine-readable JSON
            // there. An error on stdout would corrupt both.
            eprintln!("clawg: {message}");
            ExitCode::from(EXIT_FAILURE)
        }
    };
    if hook {
        // A stdin the client never closed, or a file a stuck disk holds up,
        // still occupies a blocking thread, which an ordinary drop of the
        // runtime would wait for past the deadline.
        runtime.shutdown_background();
    } else if serves {
        // A model load still running on a blocking thread cannot be
        // cancelled, and an ordinary drop would wait for it past what
        // `clawg stop` waits for.
        runtime.shutdown_timeout(serve::RUNTIME_TEARDOWN);
    }
    code
}

/// The profile's daemon, found running, for a command that never starts one.
async fn running(profile: &ProfileArg) -> Result<Running, CliError> {
    let profile = profile.resolve()?;
    let base_dir = data_dir(profile)?;
    Running::find(profile, &base_dir, language(&base_dir)).await
}

/// Logging to stderr, `info` by default, `RUST_LOG` overriding.
///
/// `Target::Stderr` is stated rather than relied on: it is env_logger's
/// default today, but `clawg mcp` breaks silently and confusingly if that ever
/// changes, so the requirement belongs in the code and not in a dependency's
/// defaults.
fn init_logging() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"))
        .target(env_logger::Target::Stderr)
        .init();
}

async fn dispatch(cli: Cli) -> Result<ExitCode, CliError> {
    match cli.command {
        Command::Serve { profile, port } => {
            let profile = profile.resolve()?;
            serve::run(profile, port).await?;
            Ok(ExitCode::SUCCESS)
        }

        Command::Hook { event, agent, client, profile } => {
            let profile = profile.resolve()?;
            let base_dir = data_dir(profile)?;
            let out = hook::respond_and_record(event, client, &agent, &base_dir, tokio::io::stdin(), hook::deadline_of(event), Some(profile)).await;
            if let Some(out) = out {
                println!("{out}");
            }
            Ok(ExitCode::SUCCESS)
        }

        Command::Mcp { profile, no_autostart, agent } => {
            let profile = profile.resolve()?;
            mcp::run(profile, !no_autostart, agent).await?;
            Ok(ExitCode::SUCCESS)
        }

        Command::Status { profile } => {
            let profile = profile.resolve()?;
            let base_dir = data_dir(profile)?;
            let (text, code) = status::command(profile, &base_dir).await;
            println!("{text}");
            Ok(ExitCode::from(code))
        }

        Command::Stop { profile } => {
            let profile = profile.resolve()?;
            let base_dir = data_dir(profile)?;
            println!("{}", stop::command(language(&base_dir), profile, &base_dir).await?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Backup { profile } => {
            let base_dir = data_dir(profile.resolve()?)?;
            let snapshot = backup::command(&base_dir).await?;
            println!("{}", snapshot.display());
            // Stdout stays the snapshot's path alone, as scripts read it.
            let lang = language(&base_dir);
            match backup::copy_usage(&base_dir, &snapshot) {
                Ok(Some(copy)) => eprintln!("{}", copy.display()),
                Ok(None) => {}
                // A record of a newer clawg is left as it is: going back
                // to this version must not stop its backups.
                Err(e @ UsageError::Newer(_)) => {
                    eprintln!("{}", backup::not_copied(lang, &e));
                }
                Err(e) => {
                    let said = backup::not_copied(lang, &e);
                    return Err(CliError::Failed(said));
                }
            }
            Ok(ExitCode::SUCCESS)
        }

        Command::Restore { file, profile } => {
            let base_dir = data_dir(profile.resolve()?)?;
            println!("{}", restore::command(language(&base_dir), &base_dir, &file)?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Export { out, project, agent, include_deleted, format, profile } => {
            let base_dir = data_dir(profile.resolve()?)?;
            println!("{}", export::command(&base_dir, &out, project.as_deref(), agent, include_deleted, format)?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Import { file, undo, from, dry_run, follow, agent, map_root, project_map, profile } => {
            // The daemon is the store's only writer and has the model that
            // embeds each row; with none running, nothing is started.
            let daemon = running(&profile).await?;
            let maps = import::Maps { roots: &map_root, projects: &project_map };
            let finished =
                import::command(&daemon, file.as_deref(), undo, from, dry_run, follow, agent.as_deref(), maps).await?;
            if !finished.out.is_empty() {
                println!("{}", finished.out);
            }
            if let Some(note) = &finished.note {
                eprintln!("{note}");
            }
            Ok(if finished.ok { ExitCode::SUCCESS } else { ExitCode::from(EXIT_FAILURE) })
        }

        Command::Secrets { mask_reasons, yes, profile } => {
            let base_dir = data_dir(profile.resolve()?)?;
            println!("{}", secrets::command(&base_dir, mask_reasons, yes)?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Compact { profile } => {
            let base_dir = data_dir(profile.resolve()?)?;
            println!("{}", compact::command(&base_dir)?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Purge { id, project_delete, yes, profile } => {
            let base_dir = data_dir(profile.resolve()?)?;
            println!("{}", secrets::purge(&base_dir, id, project_delete, yes)?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Undelete { id, profile } => {
            // The model that embeds the row again lives in the daemon; with
            // none running, nothing is started and the store is not opened.
            let daemon = running(&profile).await?;
            println!("{}", undelete::run(daemon.lang, &daemon.client, id).await.map_err(|e| daemon.unavailable(e))?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Outbox { action } => {
            let daemon = running(&action.target().profile).await?;
            println!("{}", outbox::run(daemon.lang, &daemon.client, &action).await.map_err(|e| daemon.unavailable(e))?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Sharing { action, profile } => {
            let profile = sharing_profile(action.as_ref(), &profile).resolve()?;
            let base_dir = data_dir(profile)?;
            println!("{}", sharing::run(language(&base_dir), &base_dir, action.as_ref()).map_err(CliError::Failed)?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Preferences { action, profile } => {
            let profile = preferences_profile(action.as_ref(), &profile).resolve()?;
            let base_dir = data_dir(profile)?;
            let language = match action {
                None => None,
                Some(PreferencesAction::Set(SetPreference::Language { value, .. })) => Some(Some(value)),
                Some(PreferencesAction::Unset(UnsetPreference::Language { .. })) => Some(None),
                Some(PreferencesAction::Set(SetPreference::ReviewModel(opts))) => {
                    return review::set_model(opts, profile, &base_dir).await;
                }
                Some(PreferencesAction::Unset(UnsetPreference::ReviewModel { project, .. })) => {
                    return review::unset_model(project, profile, &base_dir).await;
                }
            };
            let shows = language.is_none();
            println!("{}", preferences::run(&base_dir, language).map_err(CliError::Failed)?);
            if shows {
                println!("{}", preferences::shown_review(preferences::language(&base_dir), &base_dir).map_err(CliError::Failed)?);
            }
            Ok(ExitCode::SUCCESS)
        }

        Command::Doctor { profile } => {
            let profile = profile.resolve()?;
            let report = doctor::run(profile)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report)?
            );
            Ok(if !report.summary.fails() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(EXIT_FAILURE)
            })
        }

        Command::Update { check, profile } => {
            let profile = profile.resolve()?;
            let (text, code) = update::run(check, profile).await?;
            println!("{text}");
            Ok(ExitCode::from(code))
        }

        Command::Metrics { action } => {
            let profile = action.profile().resolve()?;
            let base_dir = data_dir(profile)?;
            let doctor = || match doctor::run(profile) {
                Ok(report) => Doctor::Errors(report.summary.error as u64),
                Err(e) => Doctor::Unknown(e.to_string()),
            };
            println!("{}", metrics::command(language(&base_dir), &base_dir, &action, now_ms() as i64, doctor)?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Usage { action, by, since, profile } => {
            let profile = match &action {
                Some(
                    UsageAction::Export { profile, .. }
                    | UsageAction::Import { profile, .. },
                ) => profile,
                None => &profile,
            };
            let base_dir = data_dir(profile.resolve()?)?;
            let asked = usage::Asked { action: action.as_ref(), by, since };
            let lang = language(&base_dir);
            let now = now_ms() as i64;
            let printed = usage::command(lang, &base_dir, &asked, now);
            println!("{}", printed.map_err(CliError::Failed)?);
            Ok(ExitCode::SUCCESS)
        }

        Command::Projects { action } => {
            let daemon = running(action.profile()).await?;
            let (said, code) = projects::command(&daemon, action).await?;
            println!("{said}");
            Ok(ExitCode::from(code))
        }

        Command::Memories { action } => {
            // No autostart: reading must not launch a process, and a daemon
            // the user did not ask for would also hold the store lock.
            let daemon = running(action.profile()).await?;
            let out = memories::run(daemon.lang, &daemon.client, action, now_ms() as i64)
                .await
                .map_err(|e| daemon.unavailable(e))?;
            println!("{out}");
            Ok(ExitCode::SUCCESS)
        }

        Command::Setup { client, dry_run, remove, local, path, protocol, telemetry, profile } => {
            let profile = profile.resolve()?;
            let mode = if remove { setup::Mode::Remove } else { setup::Mode::Install };
            let folder = path.or_else(|| local.then(|| PathBuf::from(".")));
            if client == SetupClient::Cursor && protocol.is_some() {
                return Err(setup::SetupError::ProtocolForCursor.into());
            }
            if client == SetupClient::Cursor && telemetry.is_some() {
                return Err(setup::SetupError::TelemetryForCursor.into());
            }
            if client == SetupClient::Antigravity && telemetry.is_some() {
                return Err(setup::SetupError::TelemetryForAntigravity.into());
            }
            let (text, code) = match (client, folder) {
                (SetupClient::ClaudeCode, None) => setup::run(profile, mode, dry_run, protocol, telemetry)?,
                (SetupClient::ClaudeCode, Some(folder)) => setup::local::run(profile, mode, dry_run, &folder)?,
                (SetupClient::Cursor, None) => setup::cursor::run(profile, mode, dry_run)?,
                (SetupClient::Cursor, Some(_)) => return Err(setup::SetupError::FolderForCursor.into()),
                (SetupClient::Antigravity, None) => {
                    return Err(CliError::Failed("`clawg setup antigravity` is not available".into()));
                }
                (SetupClient::Antigravity, Some(_)) => return Err(setup::SetupError::FolderForAntigravity.into()),
            };
            println!("{text}");
            Ok(ExitCode::from(code))
        }

        Command::Review(opts) => {
            let profile = opts.profile.resolve()?;
            let base_dir = data_dir(profile)?;
            review::run(opts, profile, &base_dir).await
        }

        Command::Path { action } => {
            println!("{}", user_path::command(action)?);
            Ok(ExitCode::SUCCESS)
        }
    }
}
