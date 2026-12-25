//! The `clawg` binary itself, run as child processes.
//!
//! Everything in `api.rs` runs the daemon inside the test process, so what
//! only exists between processes goes unseen there: a hard kill, the store
//! lock between two daemons, the files a bridge reads to find its daemon, and
//! MCP over a real stdin and stdout. Each test here gets its own home through
//! `CLAWG_TEST_HOME` and the fake model through `CLAWG_TEST_EMBEDDER`, which
//! only a `testing` build (this one) reads. Every daemon the tests start binds
//! `--port 0`, and one started without `--port` (by a bridge, by `update`)
//! keeps to its socket (`CLAWG_TEST_DEFAULT_PORT=off`).
//!
//! Children are ended through their own handle when their guard drops, also
//! when a test panics, and never by name: a `clawg` the user's editor runs
//! must survive the suite.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use clawg_cli::client::{Call, DaemonClient};
use clawg_core::metrics::store::{MetricsDb, METRICS_FILE};
use clawg_core::usage::store::{UsageDb, USAGE_FILE};
use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_clawg");

/// Generous: a cold debug binary on a loaded CI runner opens SQLite, runs
/// every migration and binds before it answers.
const START_BUDGET: Duration = Duration::from_secs(60);

const REPLY_BUDGET: Duration = Duration::from_secs(30);

/// A temporary home with its `.clawg-dev` data directory.
struct Sandbox {
    home: PathBuf,
    _owned: Option<tempfile::TempDir>,
}

impl Sandbox {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        Self { home: dir.path().to_path_buf(), _owned: Some(dir) }
    }

    /// A second view of a home another sandbox owns.
    fn at(home: &Path) -> Self {
        Self { home: home.to_path_buf(), _owned: None }
    }

    fn data_dir(&self) -> PathBuf {
        self.home.join(".clawg-dev")
    }

    /// Where the children's stderr goes, outside the data directory so a
    /// restore never touches it.
    fn log(&self, name: &str) -> PathBuf {
        self.home.join(format!("{name}.log"))
    }

    fn command(&self, args: &[&str]) -> Command {
        self.command_of(Path::new(BIN), args)
    }

    fn command_of(&self, bin: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(bin);
        cmd.args(args)
            .env("CLAWG_TEST_HOME", &self.home)
            .env("CLAWG_TEST_EMBEDDER", "fake")
            .env_remove("CLAWG_PROFILE")
            .env_remove("CLAWG_TEST_DEFAULT_PORT")
            // Never the configuration of the Claude Code the tests run under.
            .env_remove("CLAUDE_CONFIG_DIR")
            .env("RUST_LOG", "info")
            .current_dir(&self.home)
            .stdin(Stdio::null())
            .envs(socket_only());
        cmd
    }

    /// Runs a command that ends on its own.
    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run clawg")
    }

    async fn serve(&self) -> Daemon {
        self.serve_with("fake").await
    }

    async fn serve_with(&self, embedder: &str) -> Daemon {
        self.serve_binary(Path::new(BIN), embedder).await
    }

    /// A daemon run from the copy of the binary at `bin`.
    async fn serve_binary(&self, bin: &Path, embedder: &str) -> Daemon {
        let log = self.log(&format!("serve-{}", now_ns()));
        let child = self
            .command_of(bin, &["serve", "--profile", "dev", "--port", "0"])
            .env("CLAWG_TEST_EMBEDDER", embedder)
            .stdout(Stdio::null())
            .stderr(File::create(&log).expect("log file"))
            .spawn_copy()
            .expect("spawn clawg serve");
        Daemon::watch(child, log).answering(&self.data_dir()).await
    }

    /// A daemon run as `args` say, `--port` or not, with `env` on top.
    async fn serve_as(&self, args: &[&str], env: &[(&str, &str)]) -> Daemon {
        let log = self.log(&format!("serve-{}", now_ns()));
        let child = self
            .command(args)
            .envs(env.iter().copied())
            .stdout(Stdio::null())
            .stderr(File::create(&log).expect("log file"))
            .spawn()
            .expect("spawn clawg serve");
        Daemon::watch(child, log).answering(&self.data_dir()).await
    }

    /// A bridge started in an empty folder of its own, so the root it
    /// registers has nothing to index.
    fn bridge(&self) -> Bridge {
        self.bridge_of(Path::new(BIN))
    }

    /// A bridge run from the copy of the binary at `bin`.
    fn bridge_of(&self, bin: &Path) -> Bridge {
        self.bridge_with(bin, &["mcp", "--profile", "dev", "--no-autostart", "--agent", "smoke"])
    }

    /// A bridge that starts a daemon when none answers. That daemon is no
    /// child of the test: a `StopOnDrop` ends it.
    fn bridge_starting_its_daemon(&self) -> Bridge {
        self.bridge_with(Path::new(BIN), &["mcp", "--profile", "dev", "--agent", "smoke"])
    }

    fn bridge_with(&self, bin: &Path, args: &[&str]) -> Bridge {
        let root = self.home.join(format!("project-{}", now_ns()));
        std::fs::create_dir_all(&root).expect("project dir");
        self.bridge_in(bin, args, &root)
    }

    /// A bridge started in `root`, as a client starts it in the folder it has
    /// open.
    fn bridge_in(&self, bin: &Path, args: &[&str], root: &Path) -> Bridge {
        let log = self.log(&format!("mcp-{}", now_ns()));
        let mut child = self
            .command_of(bin, args)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(File::create(&log).expect("log file"))
            .spawn_copy()
            .expect("spawn clawg mcp");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Bridge { child, stdin, lines, log }
    }
}

/// What keeps a daemon started without `--port` (by a bridge, by `update`)
/// to its socket instead of the profile's port on this machine.
fn socket_only() -> Vec<(&'static str, &'static str)> {
    vec![("CLAWG_TEST_DEFAULT_PORT", "off")]
}

fn now_ns() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A `clawg serve` child.
///
/// A thread reaps it as soon as it exits: on Unix an unreaped child stays a
/// zombie, and `clawg stop`, which polls the pid, would wait it out.
struct Daemon {
    child: Arc<Mutex<Child>>,
    pid: u32,
    log: PathBuf,
    token: String,
    client: Option<DaemonClient>,
}

impl Daemon {
    fn watch(child: Child, log: PathBuf) -> Self {
        let pid = child.id();
        let child = Arc::new(Mutex::new(child));
        let reaper = Arc::downgrade(&child);
        std::thread::spawn(move || {
            while let Some(child) = reaper.upgrade() {
                if !matches!(child.lock().expect("child lock").try_wait(), Ok(None)) {
                    return;
                }
                drop(child);
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        Self { child, pid, log, token: String::new(), client: None }
    }

    fn exit_status(&self) -> Option<ExitStatus> {
        self.child.lock().expect("child lock").try_wait().expect("try_wait")
    }

    fn log_text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// Once `daemon.json` names this child and its `/health` answers.
    async fn answering(mut self, data_dir: &Path) -> Self {
        let deadline = Instant::now() + START_BUDGET;
        loop {
            if let Some(status) = self.exit_status() {
                panic!("clawg serve exited with {status} before answering:\n{}", self.log_text());
            }
            if let Some(client) = published(data_dir, self.pid) {
                if client.send(health_call()).await.is_ok_and(|a| a.status.is_success()) {
                    self.token = std::fs::read_to_string(data_dir.join("token")).unwrap_or_default().trim().to_string();
                    self.client = Some(client);
                    return self;
                }
            }
            assert!(Instant::now() < deadline, "clawg serve did not answer:\n{}", self.log_text());
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn client(&self) -> &DaemonClient {
        self.client.as_ref().expect("the daemon answered")
    }

    async fn health(&self) -> Value {
        let answer = self.client().send(health_call()).await.expect("health");
        serde_json::from_slice(&answer.body).expect("health json")
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let call = Call::new(reqwest::Method::POST, path).json(&body).expect("request body");
        let answer = self.client().send(call).await.expect("request");
        (answer.status.as_u16(), serde_json::from_slice(&answer.body).unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        let answer = self.client().send(Call::new(reqwest::Method::GET, path)).await.expect("request");
        (answer.status.as_u16(), serde_json::from_slice(&answer.body).unwrap_or(Value::Null))
    }

    async fn list(&self) -> String {
        let call = Call::new(reqwest::Method::GET, "/v1/memories").query([("limit", "100")]);
        let answer = self.client().send(call).await.expect("list");
        assert!(answer.status.is_success(), "{}", answer.status);
        String::from_utf8(answer.body).expect("list body")
    }

    /// Until the model is loaded. `/health` answers before it is, and a save
    /// sent meanwhile is queued (202) instead of stored (201).
    async fn wait_until_ready(&self) {
        let deadline = Instant::now() + START_BUDGET;
        loop {
            let health = self.health().await;
            if health["embedder"] == "ready" {
                return;
            }
            assert!(Instant::now() < deadline, "the model did not load: {health}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Until no accepted save is still waiting to be stored.
    async fn wait_until_ingested(&self) {
        let deadline = Instant::now() + START_BUDGET;
        loop {
            let health = self.health().await;
            let pending = health["ingest"]["pending"].as_u64();
            if pending == Some(0) && health["embedder"] == "ready" {
                return;
            }
            assert!(Instant::now() < deadline, "saves still pending: {health}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Ends the process abruptly, with no shutdown of any kind: SIGKILL on
    /// Unix, TerminateProcess on Windows.
    fn kill(&self) {
        let mut child = self.child.lock().expect("child lock");
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Until the process has ended.
    async fn wait_for_exit(&self, budget: Duration) -> ExitStatus {
        let deadline = Instant::now() + budget;
        loop {
            if let Some(status) = self.exit_status() {
                return status;
            }
            assert!(Instant::now() < deadline, "clawg serve is still running:\n{}", self.log_text());
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.kill();
    }
}

fn health_call() -> Call {
    Call::new(reqwest::Method::GET, "/health").without_bearer()
}

/// `daemon.json` as JSON, if it is there.
fn state_of(data_dir: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(data_dir.join("daemon.json")).ok()?).ok()
}

/// A client of the daemon, once `daemon.json` names `pid`: clawg's own, so it
/// goes by the socket when the daemon published one and by its port otherwise.
fn published(data_dir: &Path, pid: u32) -> Option<DaemonClient> {
    if state_of(data_dir)?["pid"].as_u64() != Some(u64::from(pid)) {
        return None;
    }
    DaemonClient::from_data_dir(data_dir)
}

/// A `clawg mcp` child with the test as its host.
struct Bridge {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    log: PathBuf,
}

impl Bridge {
    fn send(&mut self, frame: Value) {
        writeln!(self.stdin, "{frame}").expect("write to the bridge");
        self.stdin.flush().expect("flush");
    }

    /// The bridge's answer to request `id`. Every line on its stdout must be
    /// a JSON-RPC frame: anything else is a write that corrupts the protocol.
    fn reply(&mut self, id: &Value) -> Value {
        let deadline = Instant::now() + REPLY_BUDGET;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(left).unwrap_or_else(|_| {
                panic!(
                    "no answer to {id} from clawg mcp:\n{}",
                    std::fs::read_to_string(&self.log).unwrap_or_default()
                )
            });
            let frame: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("stdout carried a line that is not JSON-RPC ({e}): {line}"));
            if &frame["id"] == id {
                return frame;
            }
        }
    }

    fn request(&mut self, id: u32, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        self.reply(&json!(id))
    }

    fn initialize(&mut self) -> Value {
        let reply = self.request(
            1,
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": { "name": "smoke-host", "version": "0" }
            }),
        );
        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
        reply
    }

    fn call(&mut self, id: u32, tool: &str, arguments: Value) -> Value {
        self.request(id, "tools/call", json!({ "name": tool, "arguments": arguments }))
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `_meta` a 2026-07-28 host puts on every request instead of `initialize`.
fn modern_params() -> Value {
    json!({ "_meta": {
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "smoke-host", "version": "0" }
    }})
}

fn tool_text(reply: &Value) -> String {
    reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string()
}

fn tool_failed(reply: &Value) -> bool {
    reply["result"]["isError"].as_bool().unwrap_or(false) || reply.get("error").is_some()
}

fn tool_names(reply: &Value) -> Vec<String> {
    reply["result"]["tools"]
        .as_array()
        .map(|tools| tools.iter().filter_map(|t| t["name"].as_str().map(String::from)).collect())
        .unwrap_or_default()
}

// ── Kill ────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_save_accepted_before_a_hard_kill_is_stored_after_the_restart() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve_with("stalled").await;
    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "the smoke test survives a hard kill", "agent_id": "smoke" }),
        )
        .await;
    assert_eq!(status, 202, "the model is still loading, so the save waits: {body}");

    daemon.kill();
    drop(daemon);

    let daemon = sandbox.serve().await;
    daemon.wait_until_ingested().await;
    assert!(daemon.list().await.contains("the smoke test survives a hard kill"));
    let (status, hits) = daemon
        .post(
            "/v1/search",
            json!({ "query": "the smoke test survives a hard kill", "agent_id": "smoke" }),
        )
        .await;
    assert_eq!(status, 200, "{hits}");
    assert!(hits.to_string().contains("the smoke test survives a hard kill"), "{hits}");
}

// ── Data directory mode ─────────────────────────────────────────────────────

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[tokio::test]
async fn a_daemon_names_its_version_first() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;

    let log = daemon.log_text();
    let first = log.lines().next().unwrap_or_default();
    assert!(first.contains(&format!("clawg serve {} starting, profile dev", env!("CARGO_PKG_VERSION"))), "{log}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_daemon_on_a_fresh_home_leaves_a_private_data_directory() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;

    assert_eq!(mode_of(&sandbox.data_dir()), 0o700);
    assert!(!daemon.log_text().contains("made it"), "a new directory is born private:\n{}", daemon.log_text());
}

#[cfg(unix)]
#[tokio::test]
async fn an_open_data_directory_is_tightened_and_keeps_its_rows() {
    use std::os::unix::fs::PermissionsExt;
    let sandbox = Sandbox::new();
    let first = sandbox.serve().await;
    first.wait_until_ready().await;
    let (status, body) = first.post("/v1/memories", json!({ "content": "kept across the tightening", "agent_id": "smoke" })).await;
    assert_eq!(status, 201, "{body}");
    first.wait_until_ingested().await;
    assert_eq!(sandbox.run(&["stop", "--profile", "dev"]).status.code(), Some(0));
    first.wait_for_exit(Duration::from_secs(10)).await;
    std::fs::set_permissions(sandbox.data_dir(), std::fs::Permissions::from_mode(0o755)).expect("chmod");

    let second = sandbox.serve().await;

    assert_eq!(mode_of(&sandbox.data_dir()), 0o700);
    assert!(second.log_text().contains("was 0755; made it 0700"), "{}", second.log_text());
    second.wait_until_ingested().await;
    assert!(second.list().await.contains("kept across the tightening"));
}

// ── Lock ────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_second_daemon_on_the_same_data_directory_is_refused_and_names_the_first() {
    let sandbox = Sandbox::new();
    let first = sandbox.serve().await;

    let second = sandbox.run(&["serve", "--profile", "dev", "--port", "0"]);

    assert_eq!(second.status.code(), Some(1), "{}", stderr_of(&second));
    let err = stderr_of(&second);
    assert!(err.contains(&format!("pid {}", first.pid)), "the owner must be named: {err}");
    assert!(first.exit_status().is_none(), "the first daemon keeps running");
    assert!(first.health().await["status"].is_string());
}

// ── status and stop ────────────────────────────────────────────────────────

#[tokio::test]
async fn the_daemon_client_ignores_an_http_proxy() {
    let sandbox = Sandbox::new();
    let _daemon = sandbox.serve().await;
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").expect("bind the stand-in proxy");
    proxy.set_nonblocking(true).expect("non-blocking accept");
    let url = format!("http://{}", proxy.local_addr().expect("proxy address"));

    let status = sandbox
        .command(&["status", "--profile", "dev"])
        .env("HTTP_PROXY", &url)
        .env("http_proxy", &url)
        .env("ALL_PROXY", &url)
        .env("all_proxy", &url)
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .expect("run clawg status");

    assert_eq!(status.status.code(), Some(0), "{}", stderr_of(&status));
    let report: Value = serde_json::from_slice(&status.stdout).expect("status prints JSON");
    assert_eq!(report["running"], true);
    assert!(proxy.accept().is_err(), "the loopback traffic went to the proxy");
}

#[tokio::test]
async fn status_and_stop_follow_the_daemon_process() {
    let sandbox = Sandbox::new();
    let before = sandbox.run(&["status", "--profile", "dev"]);
    assert_eq!(before.status.code(), Some(1), "no daemon yet: {}", stdout_of(&before));

    let daemon = sandbox.serve().await;
    let running = sandbox.run(&["status", "--profile", "dev"]);
    assert_eq!(running.status.code(), Some(0), "{}", stderr_of(&running));
    let report: Value = serde_json::from_slice(&running.stdout).expect("status prints JSON");
    assert_eq!(report["running"], true);
    let data_dir = report["data_dir"].as_str().expect("data_dir");
    assert_eq!(Path::new(data_dir), sandbox.data_dir(), "the test home, never the user's");

    let stop = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(stop.status.code(), Some(0), "{}", stderr_of(&stop));
    assert!(stdout_of(&stop).contains(&format!("pid {}", daemon.pid)), "{}", stdout_of(&stop));
    let exit = daemon.wait_for_exit(Duration::from_secs(5)).await;
    assert!(exit.success(), "a requested stop is a clean exit: {exit}\n{}", daemon.log_text());
    assert!(!sandbox.data_dir().join("daemon.json").exists(), "the state file goes with it");

    let after = sandbox.run(&["status", "--profile", "dev"]);
    assert_eq!(after.status.code(), Some(1));
}

#[tokio::test]
async fn status_shows_the_docs_index_and_the_log_says_when_a_refresh_starts() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let root = sandbox.home.join("indexed-project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("README.md"), "# Indexed\nThe status names this project.\n").unwrap();
    let (status, registered) = daemon
        .post("/v1/projects", json!({ "root_path": root.to_string_lossy(), "assigned": true, "index_docs": true }))
        .await;
    assert_eq!(status, 200, "{registered}");
    let id = registered["root_id"].as_str().expect("root_id").to_string();

    let deadline = Instant::now() + Duration::from_secs(10);
    let entry = loop {
        let out = sandbox.run(&["status", "--profile", "dev"]);
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        let report: Value = serde_json::from_slice(&out.stdout).expect("status prints JSON");
        let ended = report["health"]["docs_index"]
            .as_array()
            .and_then(|entries| entries.iter().find(|e| e["project_id"] == id.as_str() && e.get("last").is_some()).cloned());
        if let Some(entry) = ended {
            break entry;
        }
        assert!(Instant::now() < deadline, "status never showed the refresh of {id}: {report}\n{}", daemon.log_text());
        tokio::time::sleep(Duration::from_millis(100)).await;
    };

    assert_eq!(entry["indexing"], false, "{entry}");
    assert_eq!((entry["last"]["trigger"].as_str(), entry["last"]["report"]["indexed"].as_u64()), (Some("registration"), Some(1)), "{entry}");
    assert!(entry["last"]["finished_at_ms"].is_i64(), "{entry}");
    let started = format!("docs refresh of {id}: started by registration: 1 to index, 0 unchanged, 0 to remove");
    let log = daemon.log_text();
    assert!(log.contains(&started), "{log}");
    let done = log.find(&format!("indexed the docs of {id}")).expect("the refresh logged its end");
    assert!(log.find(&started).is_some_and(|at| at < done), "the start is logged before the end:\n{log}");
}

/// `systemctl stop` or a plain `kill` asks with SIGTERM: the daemon stops as
/// it does for `clawg stop`, and leaves no state file sending clients nowhere.
#[cfg(unix)]
#[tokio::test]
async fn sigterm_stops_the_daemon_in_order() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    let pid = libc::pid_t::try_from(daemon.pid).expect("pid");

    // SAFETY: plain FFI call on this test's own child.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);

    let exit = daemon.wait_for_exit(Duration::from_secs(30)).await;
    assert!(exit.success(), "a SIGTERM is an orderly stop: {exit}\n{}", daemon.log_text());
    assert!(!sandbox.data_dir().join("daemon.json").exists(), "{}", daemon.log_text());
    assert!(!sandbox.data_dir().join("token").exists(), "{}", daemon.log_text());
    assert!(daemon.log_text().contains("checkpointed the WAL"), "{}", daemon.log_text());
}

/// A model load runs on a blocking thread nothing can cancel; the process
/// must still end within what `clawg stop` waits for.
#[tokio::test]
async fn stop_ends_a_daemon_whose_model_load_never_returns() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve_with("blocked").await;
    let deadline = Instant::now() + START_BUDGET;
    while !daemon.log_text().contains("the test model load blocks") {
        assert!(Instant::now() < deadline, "the load did not start:\n{}", daemon.log_text());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let stop = sandbox.run(&["stop", "--profile", "dev"]);

    assert_eq!(stop.status.code(), Some(0), "{}\n{}", stderr_of(&stop), daemon.log_text());
    let exit = daemon.wait_for_exit(Duration::from_secs(5)).await;
    assert!(exit.success(), "{exit}\n{}", daemon.log_text());
}

// ── Metrics ─────────────────────────────────────────────────────────────────

fn metrics_report(sandbox: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["metrics", "report", "--profile", "dev"];
    all.extend_from_slice(args);
    let out = sandbox.run(&all);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    serde_json::from_slice(&out.stdout).expect("report prints JSON")
}

/// The run's `http.duration` count of `route` over `transport`, as
/// `GET /v1/metrics` answers it.
fn run_count(metrics: &Value, route: &str, transport: &str) -> u64 {
    metrics["run"]["histograms"]
        .as_array()
        .expect("histograms")
        .iter()
        .filter(|h| h["name"] == "http.duration" && h["labels"]["route"] == route && h["labels"]["transport"] == transport)
        .map(|h| h["count"].as_u64().unwrap_or(0))
        .sum()
}

#[tokio::test]
async fn a_daemon_records_its_requests_and_report_reads_them_after_stop() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let data_dir = sandbox.data_dir();
    let port = state_of(&data_dir).and_then(|s| s["port"].as_u64()).expect("--port 0 serves TCP too");
    let tcp = DaemonClient::new(format!("http://127.0.0.1:{port}"), daemon.token.clone(), data_dir.clone());

    let save = json!({ "content": "the metrics smoke test saves this", "agent_id": "smoke" });
    let search = json!({ "query": "metrics smoke test", "agent_id": "smoke" });
    assert_eq!(daemon.post("/v1/memories", save.clone()).await.0, 201);
    assert_eq!(daemon.post("/v1/search", search.clone()).await.0, 200);
    for (path, body) in [("/v1/memories", &save), ("/v1/search", &search)] {
        let call = Call::new(reqwest::Method::POST, path).json(body).expect("request body");
        assert!(tcp.send(call).await.expect("over TCP").status.is_success());
    }

    let answer = daemon.client().send(Call::new(reqwest::Method::GET, "/v1/metrics")).await.expect("metrics");
    assert_eq!(answer.status.as_u16(), 200);
    let metrics: Value = serde_json::from_slice(&answer.body).expect("metrics JSON");
    assert_eq!(metrics["writing"], true, "{metrics}");
    assert_eq!(run_count(&metrics, "/v1/search", "unix"), 1, "{metrics}");
    assert_eq!(run_count(&metrics, "/v1/search", "tcp"), 1, "{metrics}");
    assert!(run_count(&metrics, "/v1/memories", "unix") >= 1, "{metrics}");

    let stop = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(stop.status.code(), Some(0), "{}", stderr_of(&stop));
    daemon.wait_for_exit(Duration::from_secs(5)).await;
    assert!(data_dir.join("metrics.db").is_file());

    let report = metrics_report(&sandbox, &["--metric", "http.duration", "--label", "route=/v1/search"]);
    assert_eq!(report["groups"][0]["key"], clawg_core::build_info::version(), "{report}");
    assert_eq!(report["groups"][0]["count"], 2, "both transports: {report}");
    assert_eq!(report["groups"][0]["not_stopped"], 0, "{report}");
    assert_eq!(report["runs"], json!({ "total": 1, "not_stopped": 0 }), "{report}");
    let unix = metrics_report(&sandbox, &["--metric", "http.duration", "--label", "route=/v1/search", "--label", "transport=unix"]);
    assert_eq!(unix["groups"][0]["count"], 1, "{unix}");
    let memory = metrics_report(&sandbox, &["--metric", "process.rss_bytes", "--by", "day"]);
    assert_eq!(memory["kind"], "gauge", "{memory}");
    assert!(memory["groups"][0]["max"].as_f64().is_some_and(|b| b > 0.0), "{memory}");
}

#[tokio::test]
async fn a_daemon_probes_its_store_without_being_asked() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    // The gauges of the minute go to the writer at the turn of the minute,
    // and Prometheus text keeps each one's last value whatever minute it was.
    let mut text = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        let answer = daemon
            .client()
            .send(Call::new(reqwest::Method::GET, "/v1/metrics?format=prometheus"))
            .await
            .expect("metrics");
        assert_eq!(answer.status.as_u16(), 200);
        text = String::from_utf8(answer.body.to_vec()).expect("text");
        if text.contains("clawg_db_probe_wait_seconds_count") && text.contains("clawg_outbox_pending") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    for series in [
        "clawg_db_probe_wait_seconds_count ",
        "clawg_db_cache_used_bytes ",
        "clawg_db_file_bytes{file=\"db\"} ",
        "clawg_db_file_bytes{file=\"wal\"} ",
        "clawg_outbox_pending 0",
        "clawg_outbox_failed 0",
    ] {
        assert!(text.contains(series), "{series} in:\n{text}");
    }
    assert!(!text.contains("clawg_outbox_oldest_pending_s"), "no row waits:\n{text}");
}

/// Every stage the daemon measures, read from a real one: a save of several
/// pieces, a search, a context, a docs index, a backup and its stop. The fake
/// model has no session to batch, so `embedder.batch`, `embedder.batch_tokens`
/// and `embedder.wait` are left to the tests of the embedder.
#[tokio::test]
async fn a_daemon_measures_its_pipeline_and_keeps_its_events() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    let words: Vec<String> = (0..700).map(|i| format!("word{i}")).collect();
    let (status, saved) = daemon.post("/v1/memories", json!({ "content": words.join(" "), "agent_id": "smoke" })).await;
    assert_eq!(status, 201, "{saved}");
    assert!(saved["memories"].as_array().is_some_and(|m| m.len() > 1), "a save of several pieces: {saved}");
    assert_eq!(daemon.post("/v1/search", json!({ "query": "word1 word2", "agent_id": "smoke" })).await.0, 200);
    assert_eq!(daemon.post("/v1/context", json!({ "query": "word3", "agent_id": "smoke" })).await.0, 200);

    let root = sandbox.home.join("docs-project");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("README.md"), "# Docs\nThe pipeline is measured.\n").unwrap();
    let (status, registered) = daemon
        .post("/v1/projects", json!({ "root_path": root.to_string_lossy(), "assigned": true, "index_docs": true }))
        .await;
    assert_eq!(status, 200, "{registered}");
    let (status, found) =
        daemon.post("/v1/projects/docs/search", json!({ "project_id": registered["root_id"], "query": "pipeline" })).await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(daemon.post("/v1/backup", json!({})).await.0, 200);

    let mut text = String::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        let answer = daemon
            .client()
            .send(Call::new(reqwest::Method::GET, "/v1/metrics?format=prometheus"))
            .await
            .expect("metrics");
        text = String::from_utf8(answer.body.to_vec()).expect("text");
        if text.contains("clawg_docs_refresh_duration_seconds_count") && text.contains("clawg_db_cache_used_bytes") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    for series in [
        "clawg_db_probe_wait_seconds_count ",
        "clawg_db_cache_used_bytes ",
        "clawg_db_file_bytes{file=\"db\"} ",
        "clawg_outbox_pending ",
        "clawg_search_duration_seconds_count{arm=\"total\"} ",
        "clawg_search_duration_seconds_count{arm=\"knn_memory\"} ",
        "clawg_search_hits ",
        "clawg_search_withheld ",
        "clawg_context_retrieval_state{state=\"searched\"} ",
        "clawg_context_prompt_bytes_count ",
        "clawg_ingest_stage_seconds_count{stage=\"embed\"} ",
        "clawg_ingest_stage_seconds_count{stage=\"link\"} ",
        "clawg_ingest_end_to_end_seconds_count ",
        "clawg_ingest_outcome{outcome=\"stored\"} ",
        "clawg_ingest_pieces ",
        "clawg_ingest_queue_depth ",
        "clawg_embedder_load_seconds_count{phase=\"session\"} ",
        "clawg_docs_refresh_duration_seconds_count ",
        "clawg_docs_refresh_files{state=\"indexed\"} ",
    ] {
        assert!(text.contains(series), "{series} in:\n{text}");
    }
    let answer = daemon.client().send(Call::new(reqwest::Method::GET, "/v1/metrics")).await.expect("metrics");
    let metrics: Value = serde_json::from_slice(&answer.body).expect("metrics JSON");
    let kinds: Vec<&str> = metrics["run"]["events"].as_array().unwrap().iter().filter_map(|e| e["kind"].as_str()).collect();
    assert!(kinds.contains(&"model_load") && kinds.contains(&"backup"), "{metrics}");

    let stop = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(stop.status.code(), Some(0), "{}", stderr_of(&stop));
    daemon.wait_for_exit(Duration::from_secs(5)).await;

    let report = metrics_report(&sandbox, &["--events"]);
    let events = report["runs"][0]["events"].as_array().expect("the run's events");
    let kinds: Vec<&str> = events.iter().filter_map(|e| e["kind"].as_str()).collect();
    for kind in ["model_load", "backup", "shutdown"] {
        assert!(kinds.contains(&kind), "{kind} in {report}");
    }
    let shutdown = events.iter().find(|e| e["kind"] == "shutdown").unwrap();
    assert_eq!(shutdown["detail"]["within_bounds"], "yes", "{report}");
    let load = events.iter().find(|e| e["kind"] == "model_load").unwrap();
    assert_eq!((load["detail"]["cause"].as_str(), load["detail"]["outcome"].as_str()), (Some("start"), Some("loaded")));
    let stage = metrics_report(&sandbox, &["--metric", "ingest.stage", "--label", "stage=store"]);
    assert!(stage["groups"][0]["count"].as_u64().is_some_and(|n| n >= 1), "{stage}");
}

#[tokio::test]
async fn a_killed_daemon_leaves_its_run_not_stopped() {
    let sandbox = Sandbox::new();
    let killed = sandbox.serve().await;
    killed.kill();
    drop(killed);

    // Read from the file: `report` knows a metric only once a minute of it is
    // written, and a kill writes none. No stopped run to compare with, since
    // past `METRICS_CLOSE` a stop leaves its run without an end too.
    let db = MetricsDb::open_read_only(&sandbox.data_dir().join(METRICS_FILE)).expect("metrics.db");
    let runs = db.runs_since(0).expect("runs");
    assert_eq!(runs.iter().map(|run| run.stopped_at_ms).collect::<Vec<_>>(), [None]);
}

#[tokio::test]
async fn metrics_off_leaves_no_metrics_file() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve_as(&["serve", "--profile", "dev", "--port", "0"], &[("CLAWG_METRICS", "off")]).await;
    let answer = daemon.client().send(Call::new(reqwest::Method::GET, "/v1/metrics")).await.expect("metrics");
    let metrics: Value = serde_json::from_slice(&answer.body).expect("metrics JSON");
    assert_eq!(metrics["writing"], false, "{metrics}");
    assert_eq!(sandbox.run(&["stop", "--profile", "dev"]).status.code(), Some(0));
    daemon.wait_for_exit(Duration::from_secs(5)).await;

    assert!(!sandbox.data_dir().join("metrics.db").exists());
    let out = sandbox.run(&["metrics", "report", "--profile", "dev", "--metric", "http.duration"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("CLAWG_METRICS=off"), "{}", stderr_of(&out));
}

// ── Usage record ────────────────────────────────────────────────────────────

/// A response line of a Claude Code transcript.
fn transcript_line(id: &str, at: &str, output: u64) -> String {
    let line = json!({
        "type": "assistant", "uuid": format!("line-{id}"),
        "sessionId": "sess-1", "version": "2.1.330", "cwd": "/work/app",
        "timestamp": at,
        "message": {
            "id": id, "model": "claude-opus-4-5",
            "content": [{ "type": "text", "text": "done" }],
            "usage": { "input_tokens": 3, "output_tokens": output,
                       "cache_read_input_tokens": 1000,
                       "cache_creation_input_tokens": 50 }
        }
    });
    format!("{line}\n")
}

/// Writes `lines` as the transcript of `session` in the sandbox's Claude
/// Code configuration.
fn write_transcript(sandbox: &Sandbox, session: &str, lines: &[String]) {
    let projects = sandbox.home.join(".claude").join("projects");
    let folder = projects.join("-work-app");
    std::fs::create_dir_all(&folder).expect("transcripts folder");
    let path = folder.join(format!("{session}.jsonl"));
    std::fs::write(path, lines.concat()).expect("transcript");
}

fn usage_db(sandbox: &Sandbox) -> UsageDb {
    UsageDb::open_read_only(&sandbox.data_dir().join(USAGE_FILE))
        .expect("usage.db")
}

#[tokio::test]
async fn usage_is_off_with_metrics() {
    let sandbox = Sandbox::new();
    let line = transcript_line("msg_1", "2026-12-03T10:00:00Z", 10);
    write_transcript(&sandbox, "sess-1", &[line]);
    let args = ["serve", "--profile", "dev", "--port", "0"];
    let daemon = sandbox.serve_as(&args, &[("CLAWG_METRICS", "off")]).await;
    daemon.wait_until_ready().await;
    stop(&sandbox, &daemon).await;

    assert!(!sandbox.data_dir().join(USAGE_FILE).exists());
}

#[tokio::test]
async fn a_review_is_in_the_usage_record() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let stream = [
        review_init("rev-u"),
        review_result("rev-u", "Fine.\nCLEAN", false),
    ];
    let cursor = fake_cursor(&fake, &stream, "", 0);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    let args = [
        "--instructions",
        instructions.to_str().unwrap(),
        "--cursor",
        cursor.to_str().unwrap(),
    ];
    let out = review(&sandbox, &root, &args, "review it");
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    stop(&sandbox, &daemon).await;

    let db = usage_db(&sandbox);
    let rows = db.responses_since(0).expect("responses");
    let row = rows.iter().find(|r| r.session_id == "rev-u");
    let row = row.unwrap_or_else(|| panic!("no row of the review: {rows:?}"));
    assert_eq!(row.agent, "cursor-review");
    assert_eq!(row.model, "gpt-5.3-codex-high");
    let tokens = (row.tokens.input, row.tokens.output, row.tokens.cache_read);
    assert_eq!(tokens, (Some(2100), Some(120), Some(900)));
    assert_eq!(row.machine_id, db.machine_id());
}

#[tokio::test]
async fn every_round_of_a_review_is_in_the_usage_record() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let stream = [
        review_init("rev-r"),
        review_result("rev-r", "Fine.\nCLEAN", false),
    ];
    let cursor = fake_cursor(&fake, &stream, "", 0);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    let first = [
        "--instructions",
        instructions.to_str().unwrap(),
        "--cursor",
        cursor.to_str().unwrap(),
    ];
    let resumed = [&first[..], &["--resume", "rev-r"]].concat();
    for args in [&first[..], &resumed[..]] {
        let out = review(&sandbox, &root, args, "review it");
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    }
    stop(&sandbox, &daemon).await;

    let rows = usage_db(&sandbox).responses_since(0).expect("responses");
    let rounds = rows.iter().filter(|r| r.session_id == "rev-r").count();
    assert_eq!(rounds, 2, "{rows:?}");
}

/// Runs a daemon over the sandbox's transcripts until its record holds
/// `responses` responses, then stops it.
async fn record_transcripts(sandbox: &Sandbox, responses: usize) {
    let daemon = sandbox.serve().await;
    let path = sandbox.data_dir().join(USAGE_FILE);
    let deadline = Instant::now() + REPLY_BUDGET;
    loop {
        let db = UsageDb::open_read_only(&path).ok();
        let kept = db.and_then(|db| db.responses_since(0).ok());
        if kept.is_some_and(|rows| rows.len() >= responses) {
            break;
        }
        assert!(Instant::now() < deadline, "the record did not fill");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    stop(sandbox, &daemon).await;
}

/// Two responses three minutes apart and a line no reader makes out.
fn two_responses() -> Vec<String> {
    let unread = json!({
        "type": "assistant", "uuid": "odd", "version": "2.1.330",
        "message": { "id": "msg_odd", "usage": "many" }
    });
    vec![
        transcript_line("msg_1", "2026-12-03T10:00:00Z", 10),
        transcript_line("msg_2", "2026-12-03T10:03:00Z", 20),
        format!("{unread}\n"),
    ]
}

fn usage_report(sandbox: &Sandbox, args: &[&str]) -> Value {
    let all = [&["usage", "--profile", "dev"][..], args].concat();
    let out = sandbox.run(&all);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    serde_json::from_slice(&out.stdout).expect("the usage report is JSON")
}

#[tokio::test]
async fn the_usage_report_reads_the_file_without_a_daemon() {
    let sandbox = Sandbox::new();
    write_transcript(&sandbox, "sess-1", &two_responses());
    record_transcripts(&sandbox, 2).await;

    let report = usage_report(&sandbox, &["--by", "model"]);

    let group = &report["groups"][0];
    assert_eq!(group["key"], "claude-opus-4-5", "{report}");
    assert_eq!(group["responses"], 2, "{report}");
    let tokens = &group["tokens"];
    assert_eq!(tokens["output"]["sum"], 30, "{report}");
    assert_eq!(tokens["cache_read"]["sum"], 2000, "{report}");
    assert_eq!(tokens["reasoning"]["sum"], Value::Null, "{report}");
    assert_eq!(tokens["reasoning"]["unknown_responses"], 2, "{report}");
    assert_eq!(group["active_ms"], 180_000, "{report}");
    let unread = json!([
        { "agent": "claude-code", "client_version": "2.1.330", "lines": 1 }
    ]);
    assert_eq!(report["unread"], unread, "{report}");
    let by_day = usage_report(&sandbox, &[]);
    assert_eq!(by_day["groups"][0]["responses"], 2, "{by_day}");
    let last_hour = usage_report(&sandbox, &["--since", "1h"]);
    assert_eq!(last_hour["total"]["responses"], 0, "{last_hour}");
}

#[tokio::test]
async fn usage_travels_to_another_profile() {
    let sandbox = Sandbox::new();
    write_transcript(&sandbox, "sess-1", &two_responses());
    record_transcripts(&sandbox, 2).await;
    let file = sandbox.home.join("usage-export.db");
    let file_arg = file.to_str().unwrap();
    let out = sandbox.run(&["usage", "export", file_arg, "--profile", "dev"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    #[cfg(unix)]
    assert_eq!(mode_of(&file), 0o600);

    let other = Sandbox::new();
    let out = other.run(&["usage", "import", file_arg, "--profile", "dev"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));

    for by in ["model", "machine", "day"] {
        let here = usage_report(&sandbox, &["--by", by]);
        let there = usage_report(&other, &["--by", by]);
        assert_eq!(here, there, "by {by}");
    }
}

#[tokio::test]
async fn importing_usage_twice_adds_nothing() {
    let sandbox = Sandbox::new();
    write_transcript(&sandbox, "sess-1", &two_responses());
    record_transcripts(&sandbox, 2).await;
    let file = sandbox.home.join("usage-export.db");
    let file_arg = file.to_str().unwrap();
    let out = sandbox.run(&["usage", "export", file_arg, "--profile", "dev"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let other = Sandbox::new();
    let import = || {
        let out =
            other.run(&["usage", "import", file_arg, "--profile", "dev"]);
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        serde_json::from_slice::<Value>(&out.stdout).expect("JSON")
    };

    let first = import();
    let before = usage_report(&other, &["--by", "session"]);
    let second = import();

    let added =
        |said: &Value| (said["responses"].clone(), said["unread"].clone());
    assert_eq!(added(&first), (json!(2), json!(1)));
    assert_eq!(added(&second), (json!(0), json!(0)), "nothing is added again");
    assert_eq!(usage_report(&other, &["--by", "session"]), before);
}

/// `clawg backup` of the sandbox: the snapshot it printed and the copy of
/// the usage record it named on stderr.
fn backup_with_usage(sandbox: &Sandbox) -> (PathBuf, PathBuf) {
    let out = sandbox.run(&["backup", "--profile", "dev"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let snapshot = PathBuf::from(stdout_of(&out).trim());
    let copy = stderr_of(&out)
        .lines()
        .map(PathBuf::from)
        .find(|line| line.is_file())
        .unwrap_or_else(|| panic!("no usage copy: {}", stderr_of(&out)));
    (snapshot, copy)
}

#[tokio::test]
async fn a_backup_holds_the_usage_record() {
    let sandbox = Sandbox::new();
    write_transcript(&sandbox, "sess-1", &two_responses());
    record_transcripts(&sandbox, 2).await;

    let (snapshot, copy) = backup_with_usage(&sandbox);

    assert_eq!(copy.parent(), snapshot.parent(), "beside the snapshot");
    let name = copy.file_name().unwrap().to_string_lossy().into_owned();
    let stamp = snapshot.file_name().unwrap().to_string_lossy();
    let named = stamp.strip_prefix("memory-").map(|r| format!("usage-{r}"));
    assert_eq!(Some(name), named);
    let held = UsageDb::open_read_only(&copy).expect("a usage copy");
    assert_eq!(held.responses_since(0).expect("responses").len(), 2);
}

#[tokio::test]
async fn a_usage_record_of_a_newer_clawg_does_not_stop_a_backup() {
    let sandbox = Sandbox::new();
    write_transcript(&sandbox, "sess-1", &two_responses());
    record_transcripts(&sandbox, 2).await;
    let record = sandbox.data_dir().join(USAGE_FILE);
    let conn = rusqlite::Connection::open(&record).unwrap();
    conn.pragma_update(None, "user_version", 99).unwrap();
    drop(conn);

    let out = sandbox.run(&["backup", "--profile", "dev"]);

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(PathBuf::from(stdout_of(&out).trim()).is_file());
    assert!(stderr_of(&out).contains("usage"), "{}", stderr_of(&out));
}

#[tokio::test]
async fn a_restore_leaves_the_usage_record() {
    let sandbox = Sandbox::new();
    let mut lines = two_responses();
    write_transcript(&sandbox, "sess-1", &lines);
    record_transcripts(&sandbox, 2).await;
    let (snapshot, _) = backup_with_usage(&sandbox);
    lines.push(transcript_line("msg_3", "2026-12-03T10:04:00Z", 5));
    write_transcript(&sandbox, "sess-1", &lines);
    record_transcripts(&sandbox, 3).await;
    let record = sandbox.data_dir().join(USAGE_FILE);
    let before = std::fs::read(&record).expect("usage.db");

    let snapshot = snapshot.to_str().unwrap();
    let restore = sandbox.run(&["restore", snapshot, "--profile", "dev"]);

    assert_eq!(restore.status.code(), Some(0), "{}", stderr_of(&restore));
    assert_eq!(std::fs::read(&record).expect("usage.db"), before);
    assert_eq!(usage_report(&sandbox, &[])["total"]["responses"], 3);
}

#[tokio::test]
async fn a_usage_snapshot_is_imported() {
    let sandbox = Sandbox::new();
    write_transcript(&sandbox, "sess-1", &two_responses());
    record_transcripts(&sandbox, 2).await;
    let (_, copy) = backup_with_usage(&sandbox);
    let other = Sandbox::new();
    let line = transcript_line("msg_other", "2026-12-04T09:00:00Z", 7);
    write_transcript(&other, "sess-9", &[line.replace("sess-1", "sess-9")]);
    record_transcripts(&other, 1).await;

    let copy = copy.to_str().unwrap();
    let out = other.run(&["usage", "import", copy, "--profile", "dev"]);

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let said: Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(said["responses"], 2, "{said}");
    let report = usage_report(&other, &["--by", "machine"]);
    assert_eq!(report["total"]["responses"], 3, "{report}");
    let machines = report["groups"].as_array().map(Vec::len);
    assert_eq!(machines, Some(2), "each machine keeps its id: {report}");
}

#[tokio::test]
async fn doctor_warns_of_unread_responses() {
    let sandbox = Sandbox::new();
    let odd = json!({
        "type": "assistant", "uuid": "odd", "version": "9.9.9",
        "timestamp": "2026-12-03T10:00:00Z",
        "message": { "id": "msg_odd", "model": "claude-opus-4-5", "usage": [] }
    });
    let lines = vec![
        transcript_line("msg_1", "2026-12-03T10:00:00Z", 10),
        format!("{odd}\n"),
    ];
    write_transcript(&sandbox, "sess-1", &lines);
    record_transcripts(&sandbox, 1).await;

    let (output, report) = doctor(&sandbox);

    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    let found = findings(&report, "usage_record");
    assert_eq!(found, [("warn", "unread_responses")], "{report}");
    let checks = report["checks"].as_array().unwrap();
    let check = checks.iter().find(|f| f["check_id"] == "usage_record");
    let check = check.expect("the usage check");
    assert!(check["message"].as_str().unwrap().contains("9.9.9"), "{check}");
}

// ── Sessions ────────────────────────────────────────────────────────────────

const SMOKE_HOOK: [&str; 4] = ["--agent", "smoke", "--profile", "dev"];

/// Runs the hook of `event` for the agent the smoke bridge is pinned to.
fn session_hook(sandbox: &Sandbox, event: &str, input: Value) {
    let out = hook(sandbox, &[&[event], &SMOKE_HOOK[..]].concat(), &input.to_string());
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
}

fn sessions_report(sandbox: &Sandbox, args: &[&str]) -> Value {
    let mut all = vec!["metrics", "sessions", "--profile", "dev"];
    all.extend_from_slice(args);
    let out = sandbox.run(&all);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    serde_json::from_slice(&out.stdout).expect("the sessions report prints JSON")
}

async fn stop(sandbox: &Sandbox, daemon: &Daemon) {
    let stop = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(stop.status.code(), Some(0), "{}", stderr_of(&stop));
    daemon.wait_for_exit(Duration::from_secs(5)).await;
}

#[tokio::test]
async fn a_daemon_keeps_each_session_across_a_restart_and_reports_them() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    session_hook(&sandbox, "session-start", json!({ "session_id": "session-s", "cwd": root, "source": "startup" }));
    let mut bridge = sandbox.bridge_in(Path::new(BIN), &["mcp", "--profile", "dev", "--no-autostart", "--agent", "smoke"], &root);
    bridge.initialize();
    let status = bridge.call(2, "memory_status", json!({}));
    assert!(!tool_failed(&status), "{status}");
    let search = bridge.call(3, "search_memory", json!({ "query": "where does the deploy script live" }));
    assert!(!tool_failed(&search), "{search}");
    session_hook(&sandbox, "user-prompt-submit", json!({ "session_id": "session-s", "cwd": root, "prompt": "go on" }));
    session_hook(&sandbox, "session-start", json!({ "session_id": "session-s2", "cwd": root, "source": "clear" }));

    stop(&sandbox, &daemon).await;
    let before = sessions_report(&sandbox, &["--session", "session-s2"]);
    assert_eq!(before["rows"].as_array().map(Vec::len), Some(1), "{before}");

    let daemon = sandbox.serve().await;
    session_hook(&sandbox, "user-prompt-submit", json!({ "session_id": "session-s2", "cwd": root, "prompt": "and now" }));
    stop(&sandbox, &daemon).await;

    let first = sessions_report(&sandbox, &["--session", "session-s"]);
    let rows = first["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{first}");
    assert_eq!(rows[0]["calls"], json!({ "memory_status": { "count": 1, "failed": 0 }, "search_memory": { "count": 1, "failed": 0 } }), "{first}");
    assert_eq!((&rows[0]["prompts"], &rows[0]["starts"]), (&json!(1), &json!({ "startup": 1 })), "{first}");
    assert_eq!((&rows[0]["agent_id"], &rows[0]["client"]), (&json!("smoke"), &json!("claude-code")), "{first}");
    assert_eq!(rows[0]["empty_searches"], 1, "an empty store has no hit: {first}");

    let second = sessions_report(&sandbox, &["--session", "session-s2"]);
    let rows = second["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "a restart closes nothing: {second}");
    assert_eq!(rows[0]["started_at_ms"], before["rows"][0]["started_at_ms"], "the row from before the restart: {second}");
    assert_eq!((&rows[0]["prompts"], &rows[0]["starts"]), (&json!(1), &json!({ "clear": 1 })), "{second}");

    let by_project = sessions_report(&sandbox, &[]);
    let groups = by_project["groups"].as_array().expect("groups");
    assert_eq!(groups.len(), 1, "{by_project}");
    assert_eq!(groups[0]["key"], rows[0]["project_id"], "{by_project}");
    assert!(groups[0]["key"].is_string(), "{by_project}");
    assert_eq!((&groups[0]["sessions"], &groups[0]["prompts"]), (&json!(2), &json!(2)), "{by_project}");
    assert_eq!(groups[0]["calls"]["search_memory"]["count"], 1, "{by_project}");
}

#[tokio::test]
async fn metrics_health_prints_the_weeks() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    session_hook(&sandbox, "session-start", json!({ "session_id": "session-h", "cwd": root, "source": "startup" }));
    stop(&sandbox, &daemon).await;

    let out = sandbox.run(&["metrics", "health", "--profile", "dev", "--weeks", "1"]);

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let report: Value = serde_json::from_slice(&out.stdout).expect("the health report prints JSON");
    let weeks = report["weeks"].as_array().expect("weeks");
    assert_eq!(weeks.len(), 1, "{report}");
    assert_eq!(weeks[0]["whole_summary"]["of"], 1, "the start asked for its context: {report}");
    assert_eq!(weeks[0]["starts"], 1, "the hook recorded the start: {report}");
    assert!(report["doctor"].get("errors").is_some() || report["doctor"].get("unknown").is_some(), "{report}");
}

#[tokio::test]
async fn a_session_end_closes_the_session_and_what_follows_opens_another() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    session_hook(&sandbox, "session-start", json!({ "session_id": "session-s", "cwd": root, "source": "startup" }));
    // Run where nothing is a project: the end is found by the session's id.
    let end = json!({ "session_id": "session-s", "reason": "clear", "hook_event_name": "SessionEnd" });
    let out = hook(&sandbox, &[&["session-end"], &SMOKE_HOOK[..]].concat(), &end.to_string());
    assert_eq!((out.status.code(), stdout_of(&out).as_str()), (Some(0), ""), "{}", stderr_of(&out));
    session_hook(&sandbox, "user-prompt-submit", json!({ "session_id": "session-s", "cwd": root, "prompt": "once more" }));
    stop(&sandbox, &daemon).await;

    let report = sessions_report(&sandbox, &["--session", "session-s"]);
    let rows = report["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 2, "{report}");
    assert_eq!((&rows[0]["end_reason"], &rows[0]["starts"], &rows[0]["prompts"]), (&json!("clear"), &json!({ "startup": 1 }), &json!(0)), "{report}");
    assert!(rows[0]["ended_at_ms"].as_i64() >= rows[0]["started_at_ms"].as_i64(), "{report}");
    assert_eq!((&rows[1]["end_reason"], &rows[1]["prompts"]), (&Value::Null, &json!(1)), "a closed session is not reopened: {report}");
    assert!(rows[1]["started_at_ms"].as_i64() > rows[0]["started_at_ms"].as_i64(), "{report}");
    let by_project = sessions_report(&sandbox, &[]);
    assert_eq!(by_project["groups"][0]["ended"], json!({ "clear": 1 }), "{by_project}");
    assert_eq!(by_project["groups"][0]["open"], 1, "{by_project}");
}

// ── Reviews ─────────────────────────────────────────────────────────────────

const REVIEW_INSTRUCTIONS: &str = "---\nname: reviewer\ntools: Read\n---\n\nYou review a change.\nEnd with CLEAN, WARNINGS or BLOCKED.\n";

fn review_init(session_id: &str) -> String {
    json!({ "type": "system", "subtype": "init", "session_id": session_id, "model": "Fake Model", "cwd": "x" }).to_string()
}

fn review_result(session_id: &str, report: &str, is_error: bool) -> String {
    json!({
        "type": "result", "subtype": "success", "is_error": is_error, "duration_ms": 1200, "result": report,
        "session_id": session_id,
        "usage": { "inputTokens": 2100, "outputTokens": 120, "cacheReadTokens": 900, "cacheWriteTokens": 0 }
    })
    .to_string()
}

/// A stand-in for the Cursor CLI in `dir`: it keeps its stdin, its
/// arguments and the home it was given, writes `stream` on stdout and
/// `stderr` on stderr, and exits with `code`.
fn fake_cursor(dir: &Path, stream: &[String], stderr: &str, code: i32) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("stream.jsonl"), stream.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();
    let d = dir.display();
    if cfg!(windows) {
        let path = dir.join("agent.cmd");
        let say = if stderr.is_empty() { String::new() } else { format!("echo {stderr} 1>&2\r\n") };
        let script = format!(
            "@echo off\r\nfindstr \"^\" > \"{d}\\prompt.txt\"\r\necho %* > \"{d}\\args.txt\"\r\necho %USERPROFILE%> \"{d}\\home.txt\"\r\ntype \"{d}\\stream.jsonl\"\r\n{say}exit /b {code}\r\n"
        );
        std::fs::write(&path, script).unwrap();
        path
    } else {
        let path = dir.join("agent");
        let say = if stderr.is_empty() { String::new() } else { format!("echo '{stderr}' 1>&2\n") };
        let script = format!(
            "#!/bin/sh\ncat > '{d}/prompt.txt'\necho \"$@\" > '{d}/args.txt'\nprintf '%s\\n' \"$HOME\" > '{d}/home.txt'\ncat '{d}/stream.jsonl'\n{say}exit {code}\n"
        );
        std::fs::write(&path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

/// A repository folder with the reviewer's instructions, where a review runs.
fn review_repo(sandbox: &Sandbox) -> (PathBuf, PathBuf) {
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let instructions = root.join("reviewer.md");
    std::fs::write(&instructions, REVIEW_INSTRUCTIONS).unwrap();
    (root, instructions)
}

/// `clawg review` in `root` with `message` on stdin.
fn review(sandbox: &Sandbox, root: &Path, args: &[&str], message: &str) -> Output {
    let mut child = sandbox
        .command(&[&["review", "--profile", "dev"], args].concat())
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn clawg review");
    // A refused review exits before reading stdin, and the write may then find the pipe closed.
    let _ = child.stdin.take().expect("stdin").write_all(message.as_bytes());
    child.wait_with_output().expect("clawg review")
}

fn read_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default().replace("\r\n", "\n")
}

#[tokio::test]
async fn a_review_runs_the_cursor_cli_and_records_its_session() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let tool_call = json!({ "type": "tool_call", "subtype": "started" }).to_string();
    let stream = [review_init("rev-1"), tool_call, review_result("rev-1", "Findings: one.\nWARNINGS", false)];
    let cursor = fake_cursor(&fake, &stream, "", 0);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    // A hook in the same folder says which project the daemon gives it.
    session_hook(&sandbox, "session-start", json!({ "session_id": "editor", "cwd": root, "source": "startup" }));

    let args = ["--instructions", instructions.to_str().unwrap(), "--cursor", cursor.to_str().unwrap()];
    let out = review(&sandbox, &root, &args, "Review: the last two commits\nRange: a..b\n");
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert_eq!(
        read_text(&fake.join("prompt.txt")).trim_end(),
        "You review a change.\nEnd with CLEAN, WARNINGS or BLOCKED.\n\nReview: the last two commits\nRange: a..b",
        "the prompt goes in on stdin"
    );
    let printed = stdout_of(&out).replace("\r\n", "\n");
    assert!(printed.contains("Findings: one.\nWARNINGS"), "{printed}");
    assert!(printed.contains("clawg review: session rev-1 · model gpt-5.3-codex-high · verdict WARNINGS"), "{printed}");
    assert!(printed.contains("tokens 2100 in, 120 out, 900 cache read"), "{printed}");

    let review_home = sandbox.data_dir().join("review").join("cursor");
    assert_eq!(read_text(&fake.join("home.txt")).trim(), review_home.to_str().unwrap(), "the CLI runs with the review's home");
    for file in ["mcp.json", "cli-config.json", "hooks.json"] {
        assert!(review_home.join(".cursor").join(file).is_file(), "{file}");
    }
    #[cfg(unix)]
    assert_eq!(mode_of(&review_home), 0o700);
    let mcp: Value = serde_json::from_str(&read_text(&review_home.join(".cursor").join("mcp.json"))).unwrap();
    assert_eq!(mcp, json!({ "mcpServers": {} }), "the reviewer is given no memory");
    let config: Value = serde_json::from_str(&read_text(&review_home.join(".cursor").join("cli-config.json"))).unwrap();
    let allowed = config["permissions"]["allow"].as_array().expect("allow");
    assert!(allowed.iter().all(|rule| !rule.as_str().unwrap_or_default().starts_with("Mcp(")), "{config}");

    stop(&sandbox, &daemon).await;
    let report = sessions_report(&sandbox, &["--session", "rev-1"]);
    let rows = report["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), 1, "{report}");
    let row = &rows[0];
    assert_eq!((&row["agent_id"], &row["client"]), (&json!("cursor-review"), &json!("cursor")), "{report}");
    let editor = sessions_report(&sandbox, &["--session", "editor"]);
    assert!(row["project_id"].is_string(), "{report}");
    assert_eq!(row["project_id"], editor["rows"][0]["project_id"], "the project of the folder: {report} {editor}");
    assert_eq!((&row["starts"], &row["end_reason"]), (&json!({ "startup": 1 }), &json!("completed")), "{report}");
    assert_eq!(row["tokens"], json!({ "input": 2100, "output": 120, "cache_read": 900 }), "{report}");
    assert_eq!((&row["models"], &row["verdicts"]), (&json!({ "gpt-5.3-codex-high": 1 }), &json!({ "warnings": 1 })), "{report}");
}

#[tokio::test]
async fn a_review_whose_cursor_fails_ends_its_session_as_error() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let cursor = fake_cursor(&fake, &[review_init("rev-err"), review_result("rev-err", "the model refused", true)], "", 0);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    let args = ["--instructions", instructions.to_str().unwrap(), "--cursor", cursor.to_str().unwrap(), "--model", "GPT-5.3-Codex"];
    let out = review(&sandbox, &root, &args, "review it");
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    assert!(review_memories(&sandbox).await.is_empty(), "a failed review saves nothing");
    stop(&sandbox, &daemon).await;
    let report = sessions_report(&sandbox, &["--session", "rev-err"]);
    let row = &report["rows"][0];
    assert_eq!((&row["end_reason"], &row["models"]), (&json!("error"), &json!({ "gpt-5.3-codex": 1 })), "{report}");
}

/// The live memories the reviewer's agent holds, through the running daemon.
async fn review_memories(sandbox: &Sandbox) -> Vec<clawg_cli::client::MemoryRow> {
    let client = DaemonClient::from_data_dir(&sandbox.data_dir()).expect("a way in");
    let args = clawg_cli::client::ListArgs { agent: Some("cursor-review".into()), ..Default::default() };
    client.list(args).await.expect("list")
}

#[tokio::test]
async fn a_review_saves_its_report_in_the_project() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let cursor = fake_cursor(&fake, &[review_init("rev-save"), review_result("rev-save", "Findings: one.\nWARNINGS", false)], "", 0);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    session_hook(&sandbox, "session-start", json!({ "session_id": "editor", "cwd": root, "source": "startup" }));

    let args = ["--instructions", instructions.to_str().unwrap(), "--cursor", cursor.to_str().unwrap()];
    let out = review(&sandbox, &root, &args, "Review: the last two commits\nRange: a..b\n");
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));

    let saved = review_memories(&sandbox).await;
    assert_eq!(saved.len(), 1, "{saved:?}");
    let memory = &saved[0];
    assert_eq!(memory.memory_type.as_ref().map(|t| t.as_str()), Some("semantic_fact"));
    assert_eq!(memory.importance, 3.0);
    assert!(memory.summary.starts_with("Unverified findings of a clawg review: verdict WARNINGS"), "{}", memory.summary);
    assert!(memory.summary.contains("Range: a..b") && memory.summary.contains("Findings: one."), "{}", memory.summary);
    let printed = stdout_of(&out);
    assert!(printed.contains(&format!("memory #{} · next round", memory.id)), "{printed}");

    stop(&sandbox, &daemon).await;
    let editor = sessions_report(&sandbox, &["--session", "editor"]);
    assert_eq!(memory.project_id.as_deref(), editor["rows"][0]["project_id"].as_str(), "the project of the folder: {editor}");
    let report = sessions_report(&sandbox, &["--session", "rev-save"]);
    assert_eq!(report["rows"][0]["saves"], json!({ "semantic_fact": 1 }), "the save is the review's: {report}");
}

#[tokio::test]
async fn a_review_whose_cursor_fails_before_starting_leaves_no_row() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let cursor = fake_cursor(&sandbox.home.join("fake-cursor"), &[], "not logged in", 1);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    let args = ["--instructions", instructions.to_str().unwrap(), "--cursor", cursor.to_str().unwrap()];
    let out = review(&sandbox, &root, &args, "review it");
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("not logged in"), "the CLI's own words: {}", stderr_of(&out));
    stop(&sandbox, &daemon).await;
    let by_project = sessions_report(&sandbox, &[]);
    assert_eq!(by_project["groups"], json!([]), "{by_project}");
}

#[tokio::test]
async fn a_resumed_review_starts_as_resume() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let cursor = fake_cursor(&fake, &[review_init("rev-1"), review_result("rev-1", "Second round.\nCLEAN", false)], "", 0);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    let args = ["--instructions", instructions.to_str().unwrap(), "--cursor", cursor.to_str().unwrap(), "--resume", "rev-1"];
    let out = review(&sandbox, &root, &args, "what changed since your report");
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(read_text(&fake.join("args.txt")).contains("--resume rev-1"), "{}", read_text(&fake.join("args.txt")));
    stop(&sandbox, &daemon).await;
    let report = sessions_report(&sandbox, &["--session", "rev-1"]);
    let row = &report["rows"][0];
    assert_eq!((&row["starts"], &row["verdicts"]), (&json!({ "resume": 1 }), &json!({ "clean": 1 })), "{report}");
}

// ── Reviews at Cursor's usage limit ──────────────────────────────────

const AT_LIMIT: &str =
    "ActionRequiredError: Your team has reached its usage limit";
const SPENT_MODEL: &str = "gpt-5.3-codex-high";
const FALLBACK_MODEL: &str = "grok-4.7-high";

/// One run of a stand-in CLI: its stdout lines, its stderr and its exit
/// code.
type FakeRun = (Vec<String>, &'static str, i32);

/// A stand-in for the Cursor CLI in `dir` that answers each run with the
/// next of `runs` and exits 9 after the last. Each run adds a line with its
/// arguments to `args.txt`.
fn fake_cursor_runs(dir: &Path, runs: &[FakeRun]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    for (n, (stream, stderr, _)) in runs.iter().enumerate() {
        let lines: String =
            stream.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(dir.join(format!("stream{n}.jsonl")), lines)
            .unwrap();
        std::fs::write(dir.join(format!("stderr{n}.txt")), stderr).unwrap();
    }
    let d = dir.display();
    if cfg!(windows) {
        let checks: String = (0..runs.len())
            .map(|n| format!("if not exist \"{d}\\ran{n}\" goto run{n}\r\n"))
            .collect();
        let bodies: String = runs
            .iter()
            .enumerate()
            .map(|(n, (_, _, code))| {
                format!(
                    ":run{n}\r\necho.> \"{d}\\ran{n}\"\r\n\
                     type \"{d}\\stream{n}.jsonl\"\r\n\
                     type \"{d}\\stderr{n}.txt\" 1>&2\r\n\
                     exit /b {code}\r\n"
                )
            })
            .collect();
        let script = format!(
            "@echo off\r\nfindstr \"^\" > \"{d}\\prompt.txt\"\r\n\
             echo %* >> \"{d}\\args.txt\"\r\n{checks}exit /b 9\r\n{bodies}"
        );
        let path = dir.join("agent.cmd");
        std::fs::write(&path, script).unwrap();
        return path;
    }
    let runs_text: String = runs
        .iter()
        .enumerate()
        .map(|(n, (_, _, code))| {
            format!(
                "if [ ! -e '{d}/ran{n}' ]; then : > '{d}/ran{n}'; \
                 cat '{d}/stream{n}.jsonl'; \
                 cat '{d}/stderr{n}.txt' 1>&2; exit {code}; fi\n"
            )
        })
        .collect();
    let script = format!(
        "#!/bin/sh\ncat > '{d}/prompt.txt'\n\
         echo \"$@\" >> '{d}/args.txt'\n{runs_text}exit 9\n"
    );
    let path = dir.join("agent");
    std::fs::write(&path, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(&path, mode).unwrap();
    }
    path
}

/// A run that starts `session_id` and stops at the usage limit.
fn run_at_limit(session_id: &str) -> FakeRun {
    let stream = vec![
        review_init(session_id),
        review_result(session_id, AT_LIMIT, true),
    ];
    (stream, "", 1)
}

/// A run that starts `session_id` and reports `report`.
fn run_that_reports(session_id: &str, report: &str) -> FakeRun {
    let stream = vec![
        review_init(session_id),
        review_result(session_id, report, false),
    ];
    (stream, "", 0)
}

/// The arguments of each run of the stand-in CLI in `dir`.
fn runs_of(dir: &Path) -> Vec<String> {
    read_text(&dir.join("args.txt")).lines().map(str::to_string).collect()
}

/// A review at the limit of its first model, then answered by its
/// fallback, with `extra` arguments. Gives the folder of the stand-in.
async fn review_at_limit(extra: &[&str]) -> (Sandbox, PathBuf, Output) {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let runs = [
        run_at_limit("rev-spent"),
        run_that_reports("rev-other", "Findings: one.\nWARNINGS"),
    ];
    let cursor = fake_cursor_runs(&fake, &runs);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let paths = [instructions.to_str().unwrap(), cursor.to_str().unwrap()];
    let args = [&["--instructions", paths[0], "--cursor", paths[1]], extra];
    let out = review(&sandbox, &root, &args.concat(), "review it");
    stop(&sandbox, &daemon).await;
    (sandbox, fake, out)
}

#[tokio::test]
async fn a_review_at_its_limit_runs_the_other_groups_model() {
    let (_sandbox, fake, out) = review_at_limit(&[]).await;
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let printed = stdout_of(&out).replace("\r\n", "\n");
    assert!(printed.contains("Findings: one.\nWARNINGS"), "{printed}");
    let summary = format!("session rev-other · model {FALLBACK_MODEL}");
    assert!(printed.contains(&summary), "{printed}");
    assert!(!printed.contains(AT_LIMIT), "{printed}");
    let runs = runs_of(&fake);
    assert_eq!(runs.len(), 2, "{runs:?}");
    let models = [SPENT_MODEL, FALLBACK_MODEL];
    for (run, model) in runs.iter().zip(models) {
        assert!(run.contains(&format!("--model {model}")), "{runs:?}");
    }
}

#[tokio::test]
async fn a_review_at_its_limit_records_the_failed_try() {
    let (sandbox, fake, _out) = review_at_limit(&[]).await;
    assert_eq!(runs_of(&fake).len(), 2, "the fallback ran");
    let report = sessions_report(&sandbox, &["--session", "rev-spent"]);
    let row = &report["rows"][0];
    let expected = (&json!("error"), &json!({ SPENT_MODEL: 1 }));
    assert_eq!((&row["end_reason"], &row["models"]), expected, "{report}");
    let tokens = json!({ "input": 2100, "output": 120, "cache_read": 900 });
    assert_eq!(row["tokens"], tokens, "{report}");
}

#[tokio::test]
async fn a_review_whose_cli_says_the_limit_only_on_stderr_falls_back() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let runs = [
        (Vec::new(), AT_LIMIT, 1),
        run_that_reports("rev-s", "ok\nCLEAN"),
    ];
    let cursor = fake_cursor_runs(&fake, &runs);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let args = [
        "--instructions",
        instructions.to_str().unwrap(),
        "--cursor",
        cursor.to_str().unwrap(),
    ];
    let out = review(&sandbox, &root, &args, "review it");
    stop(&sandbox, &daemon).await;
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert_eq!(runs_of(&fake).len(), 2, "{:?}", runs_of(&fake));
}

#[tokio::test]
async fn a_finished_review_that_quotes_the_limit_is_not_retried() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let quoted = vec![
        review_init("rev-q"),
        review_result("rev-q", AT_LIMIT, false),
    ];
    let runs = [(quoted, "", 1), run_that_reports("rev-r", "ok\nCLEAN")];
    let cursor = fake_cursor_runs(&fake, &runs);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let args = [
        "--instructions",
        instructions.to_str().unwrap(),
        "--cursor",
        cursor.to_str().unwrap(),
    ];
    let out = review(&sandbox, &root, &args, "review it");
    stop(&sandbox, &daemon).await;
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    assert_eq!(runs_of(&fake).len(), 1, "{:?}", runs_of(&fake));
}

#[tokio::test]
async fn a_review_at_its_limit_records_the_fallback() {
    let (sandbox, _fake, _out) = review_at_limit(&[]).await;
    let report = sessions_report(&sandbox, &["--session", "rev-other"]);
    let row = &report["rows"][0];
    let expected = (&json!("completed"), &json!({ FALLBACK_MODEL: 1 }));
    assert_eq!((&row["end_reason"], &row["models"]), expected, "{report}");
    let tokens = json!({ "input": 2100, "output": 120, "cache_read": 900 });
    assert_eq!(row["tokens"], tokens, "{report}");
}

#[tokio::test]
async fn a_review_at_its_limit_says_which_model_it_used() {
    let (_sandbox, _fake, out) = review_at_limit(&[]).await;
    let said = stderr_of(&out);
    let line = said.lines().find(|line| line.contains("usage limit"));
    let line = line.unwrap_or_else(|| panic!("no limit line: {said}"));
    assert!(line.contains(SPENT_MODEL), "{said}");
    assert!(line.contains(FALLBACK_MODEL), "{said}");
}

#[tokio::test]
async fn a_review_with_both_groups_at_their_limit_stops() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let runs = [
        run_at_limit("rev-a"),
        run_at_limit("rev-b"),
        run_that_reports("rev-c", "never\nCLEAN"),
    ];
    let cursor = fake_cursor_runs(&fake, &runs);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let args = [
        "--instructions",
        instructions.to_str().unwrap(),
        "--cursor",
        cursor.to_str().unwrap(),
    ];
    let out = review(&sandbox, &root, &args, "review it");
    stop(&sandbox, &daemon).await;
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    assert_eq!(runs_of(&fake).len(), 2, "no third try");
    let report = sessions_report(&sandbox, &["--session", "rev-b"]);
    let row = &report["rows"][0];
    assert_eq!(row["end_reason"], json!("error"), "{report}");
}

#[tokio::test]
async fn a_review_that_fails_for_another_reason_is_not_retried() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let refused = vec![
        review_init("rev-no"),
        review_result("rev-no", "the model refused", true),
    ];
    let runs = [(refused, "", 1), run_that_reports("rev-yes", "ok\nCLEAN")];
    let cursor = fake_cursor_runs(&fake, &runs);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let args = [
        "--instructions",
        instructions.to_str().unwrap(),
        "--cursor",
        cursor.to_str().unwrap(),
    ];
    let out = review(&sandbox, &root, &args, "review it");
    stop(&sandbox, &daemon).await;
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    assert_eq!(runs_of(&fake).len(), 1, "{:?}", runs_of(&fake));
}

#[tokio::test]
async fn a_resumed_review_at_its_limit_starts_a_new_session() {
    let (sandbox, fake, out) =
        review_at_limit(&["--resume", "rev-spent"]).await;
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let runs = runs_of(&fake);
    assert!(runs[0].contains("--resume rev-spent"), "{runs:?}");
    assert!(!runs[1].contains("--resume"), "{runs:?}");
    let report = sessions_report(&sandbox, &["--session", "rev-other"]);
    let starts = &report["rows"][0]["starts"];
    assert_eq!(starts, &json!({ "startup": 1 }), "{report}");
}

#[tokio::test]
async fn a_review_with_a_model_flag_falls_back_too() {
    let spent = "gemini-4-carbon-high";
    let (_sandbox, fake, out) = review_at_limit(&["--model", spent]).await;
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let runs = runs_of(&fake);
    assert!(runs[0].contains(&format!("--model {spent}")), "{runs:?}");
    let other = format!("--model {FALLBACK_MODEL}");
    assert!(runs[1].contains(&other), "{runs:?}");
}

#[test]
fn a_review_without_a_message_is_refused() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let cursor = fake_cursor(&fake, &[review_init("never")], "", 0);
    let args = ["--instructions", instructions.to_str().unwrap(), "--cursor", cursor.to_str().unwrap()];
    let out = review(&sandbox, &root, &args, "  \n");
    assert_eq!(out.status.code(), Some(2), "{}", stderr_of(&out));
    assert!(!fake.join("prompt.txt").exists(), "the CLI never ran");
}


/// A stand-in for the Cursor CLI whose answer is the model list.
fn fake_model_list(sandbox: &Sandbox) -> PathBuf {
    let lines = ["Available models", "", "auto - Auto (default)", "gpt-5.3-codex-high - Codex 5.3 High", "gemini-3.8-flash-low - Gemini 3.8 Flash Low", "gpt-5.6-sol-high - GPT-5.6 Sol High"];
    fake_cursor(&sandbox.home.join("fake-list"), &lines.map(String::from), "", 0)
}

fn review_file(sandbox: &Sandbox) -> Value {
    serde_json::from_str(&read_text(&sandbox.data_dir().join("review.json"))).expect("review.json")
}

/// `clawg preferences` run in `root`.
fn preferences_in(sandbox: &Sandbox, root: &Path, args: &[&str]) -> Output {
    sandbox.command(&[&["preferences"], args, &["--profile", "dev"]].concat()).current_dir(root).output().expect("clawg preferences")
}

#[tokio::test]
async fn a_review_uses_the_preferred_model() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let list = fake_model_list(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let cursor = fake_cursor(&fake, &[review_init("rev-p"), review_result("rev-p", "ok\nCLEAN", false)], "", 0);
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let list = list.to_str().unwrap();

    let out = preferences_in(&sandbox, &root, &["set", "review-model", "gemini-3.8-flash-low", "--cursor", list]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let args = ["--instructions", instructions.to_str().unwrap(), "--cursor", cursor.to_str().unwrap()];
    let out = review(&sandbox, &root, &args, "review it");
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(read_text(&fake.join("args.txt")).contains("--model gemini-3.8-flash-low"), "{}", read_text(&fake.join("args.txt")));

    let out = preferences_in(&sandbox, &root, &["set", "review-model", "gpt-5.6-sol-high", "--project", "--cursor", list]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let out = review(&sandbox, &root, &args, "review it again");
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(read_text(&fake.join("args.txt")).contains("--model gpt-5.6-sol-high"), "the project's choice comes first");

    stop(&sandbox, &daemon).await;
    let report = sessions_report(&sandbox, &["--session", "rev-p"]);
    let models: Vec<&Value> = report["rows"].as_array().expect("rows").iter().map(|row| &row["models"]).collect();
    assert_eq!(models, [&json!({ "gemini-3.8-flash-low": 1 }), &json!({ "gpt-5.6-sol-high": 1 })], "{report}");
}

#[tokio::test]
async fn the_review_model_is_set_and_unset_for_the_profile_and_the_project() {
    let sandbox = Sandbox::new();
    let (root, _) = review_repo(&sandbox);
    let list = fake_model_list(&sandbox);
    let list = list.to_str().unwrap();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;

    let set = |args: &[&str]| {
        let out = preferences_in(&sandbox, &root, args);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {}", stderr_of(&out));
        stdout_of(&out)
    };
    assert!(set(&["set", "review-model", "GPT-5.3-Codex-High", "--cursor", list]).contains("gpt-5.3-codex-high"));
    set(&["set", "review-model", "gemini-3.8-flash-low", "--project", "--cursor", list]);
    let file = review_file(&sandbox);
    assert_eq!(file["model"], "gpt-5.3-codex-high", "{file}");
    let projects = file["projects"].as_object().expect("projects");
    assert_eq!(projects.values().collect::<Vec<_>>(), [&json!("gemini-3.8-flash-low")], "{file}");
    let shown = set(&[]);
    assert!(shown.contains("review model: gpt-5.3-codex-high") && shown.contains("gemini-3.8-flash-low"), "{shown}");

    set(&["unset", "review-model", "--project"]);
    assert_eq!(review_file(&sandbox), json!({ "version": 1, "model": "gpt-5.3-codex-high" }));
    set(&["unset", "review-model"]);
    assert_eq!(review_file(&sandbox), json!({ "version": 1 }));
    assert!(set(&[]).contains("gpt-5.3-codex-high (the default)"));
}

#[test]
fn a_review_model_outside_the_list_is_refused() {
    let sandbox = Sandbox::new();
    let (root, _) = review_repo(&sandbox);
    let list = fake_model_list(&sandbox);
    let out = preferences_in(&sandbox, &root, &["set", "review-model", "gpt-9-imaginary", "--cursor", list.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("set review-model` without a model"), "{}", stderr_of(&out));
    assert!(!sandbox.data_dir().join("review.json").exists(), "nothing was written");
    let out = preferences_in(&sandbox, &root, &["set", "review-model", "gpt 5", "--cursor", list.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "not an id: {}", stderr_of(&out));
}

#[test]
fn a_review_model_is_kept_when_the_list_cannot_be_read() {
    let sandbox = Sandbox::new();
    let (root, _) = review_repo(&sandbox);
    let missing = sandbox.home.join("no-cursor-here").join("agent");
    let out = preferences_in(&sandbox, &root, &["set", "review-model", "gpt-5.6-sol-high", "--cursor", missing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("could not be read"), "{}", stderr_of(&out));
    assert_eq!(review_file(&sandbox)["model"], "gpt-5.6-sol-high");
}

#[test]
fn choosing_a_review_model_without_a_terminal_lists_them_and_exits_2() {
    let sandbox = Sandbox::new();
    let (root, _) = review_repo(&sandbox);
    let list = fake_model_list(&sandbox);
    let out = preferences_in(&sandbox, &root, &["set", "review-model", "--cursor", list.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr_of(&out));
    let shown = stdout_of(&out);
    assert!(shown.contains("*  2. gpt-5.3-codex-high - Codex 5.3 High"), "the default is the one in use: {shown}");
    assert!(shown.contains("   3. gemini-3.8-flash-low - Gemini 3.8 Flash Low"), "{shown}");
    assert!(stderr_of(&out).contains("set review-model MODEL"), "{}", stderr_of(&out));
    assert!(!sandbox.data_dir().join("review.json").exists());
}

#[test]
fn choosing_a_review_model_without_a_list_exits_2() {
    let sandbox = Sandbox::new();
    let (root, _) = review_repo(&sandbox);
    let missing = sandbox.home.join("no-cursor-here").join("agent");
    let out = preferences_in(&sandbox, &root, &["set", "review-model", "--cursor", missing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("could not be read") && stderr_of(&out).contains("set review-model MODEL"), "{}", stderr_of(&out));
    assert!(!sandbox.data_dir().join("review.json").exists());
}

#[test]
fn a_review_model_is_kept_when_the_cursor_cli_fails_to_list() {
    let sandbox = Sandbox::new();
    let (root, _) = review_repo(&sandbox);
    let failing = fake_cursor(&sandbox.home.join("fake-failing"), &[], "not logged in", 1);
    let out = preferences_in(&sandbox, &root, &["set", "review-model", "gpt-5.6-sol-high", "--cursor", failing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("not logged in"), "the CLI's own words: {}", stderr_of(&out));
    assert_eq!(review_file(&sandbox)["model"], "gpt-5.6-sol-high");
}

#[test]
fn the_review_model_of_a_project_starts_the_daemon() {
    let sandbox = Sandbox::new();
    let (root, _) = review_repo(&sandbox);
    let list = fake_model_list(&sandbox);
    let _stop = StopOnDrop { home: sandbox.home.clone() };
    let out = preferences_in(&sandbox, &root, &["set", "review-model", "gpt-5.6-sol-high", "--project", "--cursor", list.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let projects = review_file(&sandbox)["projects"].clone();
    assert_eq!(projects.as_object().map(|p| p.len()), Some(1), "{projects}");
    let stop = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(stop.status.code(), Some(0), "a daemon was started: {}", stderr_of(&stop));
}

#[test]
fn a_review_model_set_on_a_broken_file_changes_nothing() {
    let sandbox = Sandbox::new();
    let (root, _) = review_repo(&sandbox);
    std::fs::create_dir_all(sandbox.data_dir()).unwrap();
    std::fs::write(sandbox.data_dir().join("review.json"), "{ half an edit").unwrap();
    let missing = sandbox.home.join("no-cursor-here").join("agent");
    let out = preferences_in(&sandbox, &root, &["set", "review-model", "gpt-5.6-sol-high", "--cursor", missing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("nothing was changed"), "{}", stderr_of(&out));
    assert_eq!(read_text(&sandbox.data_dir().join("review.json")), "{ half an edit");
}

#[tokio::test]
async fn a_review_with_a_broken_review_file_is_refused() {
    let sandbox = Sandbox::new();
    let (root, instructions) = review_repo(&sandbox);
    let fake = sandbox.home.join("fake-cursor");
    let cursor = fake_cursor(&fake, &[review_init("never")], "", 0);
    std::fs::create_dir_all(sandbox.data_dir()).unwrap();
    std::fs::write(sandbox.data_dir().join("review.json"), r#"{"version":1,"modelo":"x"}"#).unwrap();
    let args = ["--instructions", instructions.to_str().unwrap(), "--cursor", cursor.to_str().unwrap()];
    let out = review(&sandbox, &root, &args, "review it");
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("review.json"), "{}", stderr_of(&out));
    assert!(!fake.join("prompt.txt").exists(), "the CLI never ran");
}

#[tokio::test]
async fn a_stop_hook_blocks_once_and_exits_0() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    // The root the hook registers is canonical; on Windows a temp dir under a
    // short 8.3 name is not, and would be another project.
    let resolved = clawg_core::memory::ProjectIdentity::resolve(&root).root;
    let (status, registered) = daemon.post("/v1/projects", json!({ "root_path": resolved.to_string_lossy(), "assigned": true })).await;
    assert_eq!(status, 200, "{registered}");
    session_hook(&sandbox, "session-start", json!({ "session_id": "session-s", "cwd": root, "source": "startup" }));
    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "the release job runs on tuesdays", "agent_id": "smoke", "project_id": registered["project_id"], "memory_type": "semantic_fact" }),
        )
        .await;
    assert!(status == 201 || status == 202, "{body}");

    let input = json!({ "session_id": "session-s", "stop_hook_active": false, "hook_event_name": "Stop" }).to_string();
    let out = hook(&sandbox, &[&["stop"], &SMOKE_HOOK[..]].concat(), &input);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let answer: Value = serde_json::from_str(stdout_of(&out).trim()).expect("one JSON object");
    assert_eq!(answer["decision"], "block", "{answer}");
    assert!(answer["reason"].as_str().is_some_and(|r| r.contains("session_summary")), "{answer}");

    let again = hook(&sandbox, &[&["stop"], &SMOKE_HOOK[..]].concat(), &input);
    assert_eq!((again.status.code(), stdout_of(&again).as_str()), (Some(0), ""), "{}", stderr_of(&again));
    stop(&sandbox, &daemon).await;
}

#[tokio::test]
async fn a_debug_binary_refuses_prod_even_with_a_test_home() {
    let sandbox = Sandbox::new();
    let out = sandbox.run(&["status", "--profile", "prod"]);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_of(&out));
    assert!(stderr_of(&out).contains("debug build"), "{}", stderr_of(&out));
    assert!(!sandbox.home.join(".clawg").exists());
}

// ── backup and restore ─────────────────────────────────────────────────────

#[tokio::test]
async fn a_restored_backup_brings_back_its_rows_and_keeps_the_replaced_store() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let (status, body) = daemon
        .post("/v1/memories", json!({ "content": "kept by the backup", "agent_id": "smoke" }))
        .await;
    assert_eq!(status, 201, "{body}");

    let backup = sandbox.run(&["backup", "--profile", "dev"]);
    assert_eq!(backup.status.code(), Some(0), "{}", stderr_of(&backup));
    let snapshot = stdout_of(&backup).trim().to_string();
    assert!(Path::new(&snapshot).is_file(), "backup prints the snapshot it wrote: {snapshot}");

    let (status, body) = daemon
        .post("/v1/memories", json!({ "content": "saved after the backup", "agent_id": "smoke" }))
        .await;
    assert_eq!(status, 201, "{body}");

    let refused = sandbox.run(&["restore", &snapshot, "--profile", "dev"]);
    assert_eq!(refused.status.code(), Some(1), "restore needs the daemon stopped");
    assert!(stderr_of(&refused).contains("clawg stop"), "{}", stderr_of(&refused));

    assert_eq!(sandbox.run(&["stop", "--profile", "dev"]).status.code(), Some(0));
    daemon.wait_for_exit(Duration::from_secs(5)).await;
    let restore = sandbox.run(&["restore", &snapshot, "--profile", "dev"]);
    assert_eq!(restore.status.code(), Some(0), "{}", stderr_of(&restore));
    assert!(stdout_of(&restore).contains("pre-restore"), "{}", stdout_of(&restore));

    let daemon = sandbox.serve().await;
    let rows = daemon.list().await;
    assert!(rows.contains("kept by the backup"), "{rows}");
    assert!(!rows.contains("saved after the backup"), "{rows}");
}

// ── export and import ──────────────────────────────────────────────────────

#[tokio::test]
async fn export_and_import_round_trip_through_the_binary() {
    let source = Sandbox::new();
    let daemon = source.serve().await;
    daemon.wait_until_ready().await;
    for content in ["exported while the daemon runs", "a second exported memory"] {
        let (status, body) = daemon.post("/v1/memories", json!({ "content": content, "agent_id": "smoke" })).await;
        assert_eq!(status, 201, "{body}");
    }
    let file = source.home.join("memories.jsonl");
    let exported = source.run(&["export", "--out", &file.to_string_lossy(), "--profile", "dev"]);
    assert_eq!(exported.status.code(), Some(0), "{}", stderr_of(&exported));
    assert!(stdout_of(&exported).starts_with("wrote 2 memories"), "{}", stdout_of(&exported));
    #[cfg(unix)]
    assert_eq!(mode_of(&file), 0o600);
    let again = source.run(&["export", "--out", &file.to_string_lossy(), "--profile", "dev"]);
    assert_eq!(again.status.code(), Some(1), "an existing file is not overwritten");

    let target = Sandbox::new();
    let refused = target.run(&["import", &file.to_string_lossy(), "--profile", "dev"]);
    assert_eq!(refused.status.code(), Some(1), "import needs a running daemon");
    assert!(!target.data_dir().join("daemon.json").exists(), "and starts none");

    let receiver = target.serve().await;
    receiver.wait_until_ready().await;
    let imported = target.run(&["import", &file.to_string_lossy(), "--agent", "moved", "--profile", "dev"]);
    assert_eq!(imported.status.code(), Some(0), "{}", stderr_of(&imported));
    assert!(stdout_of(&imported).starts_with("imported 2 of 2 memories"), "{}", stdout_of(&imported));
    let rows = receiver.list().await;
    assert!(rows.contains("exported while the daemon runs") && rows.contains("\"agent_id\":\"moved\""), "{rows}");

    let view = target.home.join("memories.md");
    let markdown = target.run(&["export", "--out", &view.to_string_lossy(), "--format", "markdown", "--profile", "dev"]);
    assert_eq!(markdown.status.code(), Some(0), "{}", stderr_of(&markdown));
    let text = std::fs::read_to_string(&view).expect("the view");
    assert!(text.contains("> a second exported memory"), "{text}");
}

/// A job reads the file at its path, and ends with the report the synchronous
/// import gives for the same export.
#[tokio::test]
async fn a_job_import_ends_done_with_the_report_of_the_synchronous_import() {
    let source = Sandbox::new();
    let daemon = source.serve().await;
    daemon.wait_until_ready().await;
    for content in ["exported while the daemon runs", "a second exported memory"] {
        let (status, body) = daemon.post("/v1/memories", json!({ "content": content, "agent_id": "smoke" })).await;
        assert_eq!(status, 201, "{body}");
    }
    let file = source.home.join("memories.jsonl");
    let exported = source.run(&["export", "--out", &file.to_string_lossy(), "--profile", "dev"]);
    assert_eq!(exported.status.code(), Some(0), "{}", stderr_of(&exported));

    let (by_body, by_path) = (Sandbox::new(), Sandbox::new());
    let (synchronous, job) = (by_body.serve().await, by_path.serve().await);
    synchronous.wait_until_ready().await;
    job.wait_until_ready().await;
    let text = std::fs::read_to_string(&file).expect("the export");
    let (status, expected) = synchronous.post("/v1/import", json!({ "text": text, "agent": "moved" })).await;
    assert_eq!(status, 200, "{expected}");

    let (status, accepted) = job.post("/v1/imports", json!({ "path": file.to_string_lossy(), "agent": "moved" })).await;
    assert_eq!(status, 202, "{accepted}");
    let id = accepted["job_id"].as_u64().expect("a job id");
    let deadline = Instant::now() + START_BUDGET;
    let done = loop {
        let (status, state) = job.get(&format!("/v1/imports/{id}")).await;
        assert_eq!(status, 200, "{state}");
        if state["phase"] == "done" {
            break state;
        }
        assert!(Instant::now() < deadline, "the job never ended: {state}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };

    let unmarked = |mut report: Value| {
        report["snapshot"] = Value::Null;
        report["import_id"] = Value::Null;
        report
    };
    assert_eq!(unmarked(done["report"].clone()), unmarked(expected), "{done}");
    assert!(job.list().await.contains("exported while the daemon runs"));
}

// ── clawg import follows its job ────────────────────────────────────────────

/// A clawg export of `rows` memories, each saying something of its own.
fn export_of(sandbox: &Sandbox, rows: usize) -> PathBuf {
    let mut text = String::from(r#"{"kind":"header","format":"clawg-memories","version":1,"exported_at":0,"clawg":"0.0.0"}"#);
    text.push('\n');
    for i in 1..=rows {
        let at = 10 + i;
        text.push_str(&format!(
            r#"{{"kind":"memory","id":{i},"scope":"agent","agent_id":"a","content":"Deploys of service number {i} go out on Tuesdays","memory_type":"semantic_fact","source":"explicit","created_at":{at},"created_by_type":"agent","last_modified_at":{at},"last_accessed_at":{at},"access_count":0,"importance":5.0,"tier":3,"status":"active"}}"#
        ));
        text.push('\n');
    }
    let file = sandbox.home.join(format!("export-{rows}.jsonl"));
    std::fs::write(&file, text).expect("the export");
    file
}

/// The phases of a job, in the order of the steps they show.
const PHASES: [&str; 10] =
    ["planning", "preparing", "translating", "loading", "deciding", "embedding", "snapshot", "writing", "linking", "done"];

/// The phase each stderr line starts with, in the order they came.
fn phases_in(stderr: &str) -> Vec<&'static str> {
    stderr
        .lines()
        .filter_map(|line| PHASES.iter().copied().find(|phase| line.split([':', ' ']).next() == Some(phase)))
        .collect()
}

/// Until job `id` of `daemon` is in `phase`.
async fn wait_for_job(daemon: &Daemon, id: u64, phase: &str) -> Value {
    let deadline = Instant::now() + START_BUDGET;
    loop {
        let (status, state) = daemon.get(&format!("/v1/imports/{id}")).await;
        if status == 200 && state["phase"] == phase {
            return state;
        }
        assert!(Instant::now() < deadline, "job {id} never was {phase}: {status} {state}\n{}", daemon.log_text());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `--follow` writes the phases to stderr, in order, and leaves stdout as it
/// was: the report of the import, which a script reads.
#[tokio::test]
async fn follow_prints_the_phases_in_order_on_stderr_and_the_same_report_on_stdout() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let file = export_of(&sandbox, 40).to_string_lossy().into_owned();

    let plain = sandbox.run(&["import", &file, "--dry-run", "--profile", "dev"]);
    let followed = sandbox.run(&["import", &file, "--dry-run", "--follow", "--profile", "dev"]);
    assert_eq!(plain.status.code(), Some(0), "{}", stderr_of(&plain));
    assert_eq!(followed.status.code(), Some(0), "{}", stderr_of(&followed));
    assert!(stdout_of(&plain).starts_with("would import 40 of 40 memories"), "{}", stdout_of(&plain));
    assert_eq!(stdout_of(&followed), stdout_of(&plain), "the report is the same with or without --follow");
    assert_eq!(phases_in(&stderr_of(&plain)), Vec::<&str>::new(), "no terminal and no --follow: no progress");

    let seen = phases_in(&stderr_of(&followed));
    assert_eq!(seen.first(), Some(&"planning"), "{}", stderr_of(&followed));
    assert_eq!(seen.last(), Some(&"done"), "{}", stderr_of(&followed));
    let order: Vec<usize> = seen.iter().map(|seen| PHASES.iter().position(|phase| phase == seen).expect("a phase")).collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "each phase once, in the order of the steps: {seen:?}");

    let real = sandbox.run(&["import", &file, "--follow", "--profile", "dev"]);
    assert_eq!(real.status.code(), Some(0), "{}", stderr_of(&real));
    assert!(stdout_of(&real).starts_with("imported 40 of 40 memories in the file"), "{}", stdout_of(&real));
    assert_eq!(phases_in(&stderr_of(&real)).last(), Some(&"done"), "{}", stderr_of(&real));
}

/// The daemon holds the job, not the command that follows it.
#[tokio::test]
async fn killing_clawg_import_does_not_stop_the_job() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let file = export_of(&sandbox, 2000).to_string_lossy().into_owned();
    let mut child = sandbox
        .command(&["import", &file, "--follow", "--profile", "dev"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn clawg import");

    let deadline = Instant::now() + START_BUDGET;
    while daemon.get("/v1/imports/1").await.0 != 200 {
        assert!(Instant::now() < deadline, "the daemon never accepted the job:\n{}", daemon.log_text());
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // It asks again only after a second, so it is still following.
    assert!(child.try_wait().expect("try_wait").is_none(), "the command ended before it was killed");
    child.kill().expect("kill the command");
    let _ = child.wait();

    let done = wait_for_job(&daemon, 1, "done").await;
    assert_eq!(done["report"]["inserted"], 2000, "{done}");
}

/// A daemon that answers `/health` and, for everything else, what an axum
/// router does with a route it does not have: a `404` with no body. It notes
/// each request it gets.
struct DaemonWithoutJobs {
    requests: Arc<Mutex<Vec<(String, String)>>>,
}

impl DaemonWithoutJobs {
    async fn publish(sandbox: &Sandbox, version: &str) -> Self {
        use axum::extract::{Request, State};
        use axum::middleware::{from_fn_with_state, Next};
        use axum::response::Response;
        type Requests = Arc<Mutex<Vec<(String, String)>>>;
        let requests = Arc::new(Mutex::new(Vec::new()));
        async fn note(State(requests): State<Requests>, request: Request, next: Next) -> Response {
            let (parts, body) = request.into_parts();
            let body = axum::body::to_bytes(body, 1 << 20).await.expect("the request body");
            let line = format!("{} {}", parts.method, parts.uri.path());
            requests.lock().expect("requests").push((line, String::from_utf8_lossy(&body).into_owned()));
            next.run(Request::from_parts(parts, axum::body::Body::from(body))).await
        }
        let health = json!({ "status": "ok", "version": version, "profile": "dev", "pid": 1, "embedder": "ready", "uptime_s": 1 });
        let app = axum::Router::new()
            .route("/health", axum::routing::get(move || { let health = health.clone(); async move { axum::Json(health) } }))
            .layer(from_fn_with_state(requests.clone(), note));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let data_dir = sandbox.data_dir();
        std::fs::create_dir_all(&data_dir).expect("data dir");
        let state = clawg_cli::daemon::lifecycle::DaemonState {
            pid: std::process::id(),
            port: Some(port),
            unix_socket: false,
            profile: "dev".into(),
            version: version.into(),
            started_at_ms: 0,
        };
        clawg_cli::daemon::lifecycle::write_state(&data_dir, &state).expect("daemon.json");
        clawg_cli::daemon::lifecycle::write_token(&data_dir, "0123456789abcdef0123456789abcdef").expect("token");
        Self { requests }
    }

    fn requests(&self) -> Vec<(String, String)> {
        self.requests.lock().expect("requests").clone()
    }
}

// The stand-in daemon runs on a worker while the test waits for the command.
#[tokio::test(flavor = "multi_thread")]
async fn import_against_a_daemon_without_the_job_route_exits_1_without_sending_the_file() {
    let sandbox = Sandbox::new();
    let daemon = DaemonWithoutJobs::publish(&sandbox, "0.0.1").await;
    let file = export_of(&sandbox, 3).to_string_lossy().into_owned();

    let import = sandbox.run(&["import", &file, "--profile", "dev"]);

    assert_eq!(import.status.code(), Some(1), "{}", stderr_of(&import));
    assert!(stdout_of(&import).is_empty(), "{}", stdout_of(&import));
    let said = stderr_of(&import);
    assert!(said.contains("older than this clawg") && said.contains("0.0.1") && said.contains("'clawg stop'"), "{said}");
    let requests = daemon.requests();
    let asked: Vec<&str> = requests.iter().map(|(line, _)| line.as_str()).collect();
    assert_eq!(asked, ["GET /health", "POST /v1/imports", "GET /health"], "nothing else is asked");
    let body = &requests[1].1;
    assert!(body.contains("export-3.jsonl") && !body.contains("Deploys of service"), "the path went, not the file: {body}");
}

/// Ctrl-C asks the daemon to stop the job, waits for it and says what was
/// written.
#[cfg(unix)]
#[tokio::test]
async fn ctrl_c_sends_the_delete_and_prints_what_was_written() {
    use std::io::Read;
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let file = export_of(&sandbox, 50_000).to_string_lossy().into_owned();
    let mut child = sandbox
        .command(&["import", &file, "--follow", "--profile", "dev"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn clawg import");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr"));
    let mut first = String::new();
    stderr.read_line(&mut first).expect("the first phase");
    assert!(first.starts_with("planning"), "{first}");
    let pid = libc::pid_t::try_from(child.id()).expect("pid");

    // SAFETY: plain FFI call on this test's own child.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGINT) }, 0);

    let status = child.wait().expect("the command ends");
    let (mut out, mut rest) = (String::new(), String::new());
    child.stdout.take().expect("stdout").read_to_string(&mut out).expect("stdout text");
    stderr.read_to_string(&mut rest).expect("stderr text");
    assert_eq!(status.code(), Some(1), "{out}\n{rest}");
    assert!(out.contains("nothing was written") || out.contains("`clawg import --undo "), "{out}\n{rest}");
    wait_for_job(&daemon, 1, "cancelled").await;
}

#[tokio::test]
async fn an_engram_export_imports_through_the_binary() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let app = sandbox.home.join("app");
    std::fs::create_dir_all(app.join(".git")).expect("repo");
    let long = (0..700).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" ");
    let observation = |id: i64, sync_id: &str, project: Option<&str>, title: &str, content: &str| {
        json!({
            "id": id, "sync_id": sync_id, "session_id": "s1", "type": "decision", "title": title, "content": content,
            "project": project, "scope": "project", "revision_count": 1, "duplicate_count": 1,
            "created_at": "2025-01-01 10:00:00", "updated_at": "2025-01-01 10:00:00",
        })
    };
    let export = json!({
        "version": "0.2.0",
        "sessions": [{ "id": "s1", "project": "app", "started_at": "2025-01-01 09:00:00", "ended_at": "2025-01-01 12:00:00",
                       "summary": "Wired the importer" }],
        "observations": [
            observation(1, "a", Some("app"), "Notes on clawg-ledger", &long),
            observation(2, "b", None, "Port", "the daemon listens on 27380"),
        ],
        "prompts": [{ "id": 1, "sync_id": "p1", "session_id": "s1", "content": "how does the importer work?",
                      "project": "app", "created_at": "2025-01-01 09:30:00" }],
    });
    let file = sandbox.home.join("engram.json");
    std::fs::write(&file, export.to_string()).expect("the export");
    let (file, map) = (file.to_string_lossy().into_owned(), format!("app={}", app.display()));
    let import = |more: &[&str]| {
        let mut argv = vec!["import", "--from", "engram", file.as_str(), "--project-map", map.as_str()];
        argv.extend_from_slice(more);
        argv.extend_from_slice(&["--profile", "dev"]);
        sandbox.run(&argv)
    };

    let dry = import(&["--dry-run"]);
    assert_eq!(dry.status.code(), Some(0), "{}", stderr_of(&dry));
    assert!(stdout_of(&dry).starts_with("would import "), "{}", stdout_of(&dry));
    assert!(stdout_of(&dry).contains("from engram 0.2.0: notes 4,"), "{}", stdout_of(&dry));
    assert!(!daemon.list().await.contains("Wired the importer"), "a dry run writes nothing");

    let done = import(&[]);
    assert_eq!(done.status.code(), Some(0), "{}", stderr_of(&done));
    assert!(stdout_of(&done).contains("`clawg restore` brings it back"), "{}", stdout_of(&done));
    let rows = daemon.list().await;
    assert!(rows.contains("Wired the importer") && rows.contains("\"agent_id\":\"migrated\""), "{rows}");

    let again = import(&[]);
    assert_eq!(again.status.code(), Some(0), "{}", stderr_of(&again));
    assert!(stdout_of(&again).starts_with("imported 0 of "), "{}", stdout_of(&again));
    assert!(stdout_of(&again).contains("notes already here, by the project they are in:"), "{}", stdout_of(&again));

    let mixed = sandbox.run(&["import", "--from", "engram", &file, "--map-root", "/a=.", "--profile", "dev"]);
    assert_eq!(mixed.status.code(), Some(2), "a map of a clawg export is a usage error: {}", stderr_of(&mixed));
}

/// Claude Code's memory of `project` under the sandbox's projects directory,
/// written by hand as the client writes it: an index, a preference with its
/// type nested under `metadata`, one with it at the top, and a fact.
fn claude_code_memory(sandbox: &Sandbox, project: &str) -> PathBuf {
    let projects = sandbox.home.join(".claude").join("projects");
    let memory = projects.join(project).join("memory");
    std::fs::create_dir_all(&memory).expect("memory dir");
    let files = [
        ("MEMORY.md", "- [Tabs](tabs.md) — Makefiles\n- [Review](review.md)\n- [Port](port.md)\n"),
        ("tabs.md", "---\nname: Tabs in Makefiles\ndescription: indentation\nmetadata:\n  type: feedback\n---\n\nIndent Makefiles with tabs.\n"),
        ("review.md", "---\nname: Small reviews\ntype: user\n---\nThe user reviews one commit at a time.\n"),
        ("port.md", "---\nname: Daemon port\ntype: reference\nmood: calm\n---\nThe daemon listens on 27380.\n"),
    ];
    for (name, text) in files {
        std::fs::write(memory.join(name), text).expect("a memory file");
    }
    projects
}

#[tokio::test]
async fn a_claude_code_memory_imports_through_the_binary() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let app = sandbox.home.join("app");
    std::fs::create_dir_all(app.join(".git")).expect("repo");
    let projects = claude_code_memory(&sandbox, "-sandbox-app").to_string_lossy().into_owned();
    let map = format!("-sandbox-app={}", app.display());
    let import = |more: &[&str]| {
        let mut argv = vec!["import", "--from", "claude-code", projects.as_str(), "--project-map", map.as_str()];
        argv.extend_from_slice(more);
        argv.extend_from_slice(&["--profile", "dev"]);
        sandbox.run(&argv)
    };
    let imported = |rows: &str| ["Indent Makefiles with tabs.", "one commit at a time", "listens on 27380"].map(|t| rows.contains(t));

    let dry = import(&["--dry-run"]);
    assert_eq!(dry.status.code(), Some(0), "{}", stderr_of(&dry));
    let said = stdout_of(&dry);
    assert!(said.starts_with("would import 3 of 3 "), "{said}");
    assert!(said.contains("from claude-code: notes 3,"), "{said}");
    assert!(said.contains("observation feedback → user_preference: 1"), "{said}");
    assert!(said.contains("observation reference → semantic_fact: 1"), "{said}");
    assert!(said.contains("frontmatter.mood 1"), "what the adapter does not know is counted: {said}");
    assert_eq!(imported(&daemon.list().await), [false; 3], "a dry run writes nothing");

    let done = import(&[]);
    assert_eq!(done.status.code(), Some(0), "{}", stderr_of(&done));
    assert!(stdout_of(&done).contains("this is import 1;"), "{}", stdout_of(&done));
    let rows = daemon.list().await;
    assert_eq!(imported(&rows), [true; 3], "{rows}");
    assert_eq!(rows.matches("\"agent_id\":\"migrated\"").count(), 3, "{rows}");
    assert_eq!(rows.matches("\"memory_type\":\"user_preference\"").count(), 2, "{rows}");
    assert!(!rows.contains("architectural_decision"), "{rows}");

    let again = import(&[]);
    assert_eq!(again.status.code(), Some(0), "{}", stderr_of(&again));
    assert!(stdout_of(&again).starts_with("imported 0 of "), "a second import adds nothing: {}", stdout_of(&again));
    let again_dry = import(&["--dry-run"]);
    assert!(stdout_of(&again_dry).starts_with("would import 0 of "), "{}", stdout_of(&again_dry));

    let undone = sandbox.run(&["import", "--undo", "1", "--profile", "dev"]);
    assert_eq!(undone.status.code(), Some(0), "{}", stderr_of(&undone));
    assert!(stdout_of(&undone).starts_with("took back import 1: removed 3 memories"), "{}", stdout_of(&undone));
    assert_eq!(imported(&daemon.list().await), [false; 3], "the undo leaves the store as before the import");

    let mixed = sandbox.run(&["import", "--from", "claude-code", &projects, "--map-root", "/a=.", "--profile", "dev"]);
    assert_eq!(mixed.status.code(), Some(2), "a map of a clawg export is a usage error: {}", stderr_of(&mixed));
}

#[tokio::test]
async fn projects_move_moves_and_undoes_a_seeded_store() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    for content in ["an unfiled note about the parser", "an unfiled note about the lexer"] {
        let (status, body) = daemon.post("/v1/memories", json!({ "content": content, "agent_id": "smoke" })).await;
        assert_eq!(status, 201, "{body}");
    }
    let repo = sandbox.home.join("repo");
    std::fs::create_dir_all(repo.join(".git")).expect("repo");
    let to = repo.to_string_lossy().into_owned();
    let run = |args: &[&str]| {
        let mut argv = vec!["projects", "move"];
        argv.extend_from_slice(args);
        argv.extend_from_slice(&["--profile", "dev"]);
        let output = sandbox.run(&argv);
        assert_eq!(output.status.code(), Some(0), "{argv:?}: {}", stderr_of(&output));
        stdout_of(&output)
    };

    let dry = run(&["--from-none", "--to", &to, "--dry-run"]);
    assert!(dry.starts_with("would move 2 memories to project repo-"), "{dry}");
    assert!(!daemon.list().await.contains("\"project_id\":\"repo-"), "a dry run moves nothing");

    let moved = run(&["--from-none", "--to", &to]);
    assert!(moved.starts_with("moved 2 memories to project repo-"), "{moved}");
    assert!(moved.contains("-pre-move.db; `clawg restore` brings it back"), "{moved}");
    assert!(moved.contains("this is move 1"), "{moved}");
    assert_eq!(daemon.list().await.matches("\"project_id\":\"repo-").count(), 2);

    let undone = run(&["--undo", "1"]);
    assert!(undone.starts_with("moved 2 memories to no project"), "{undone}");
    assert!(!daemon.list().await.contains("\"project_id\":\"repo-"));
}

// ── The data directory's socket ────────────────────────────────────────────

const SERVE_WITHOUT_PORT: [&str; 3] = ["serve", "--profile", "dev"];

#[tokio::test]
async fn a_daemon_without_a_port_serves_status_stop_bridge_and_hooks_over_its_socket() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let project = clawg_core::memory::ProjectIdentity::resolve(&root).id;
    let daemon = sandbox.serve_as(&SERVE_WITHOUT_PORT, &[]).await;
    let socket = sandbox.data_dir().join("clawg.sock");
    assert!(socket.exists());
    let state = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert_eq!(state["unix_socket"], true, "{state}");
    assert!(state.get("port").is_none(), "no TCP was asked for: {state}");

    let status = sandbox.run(&["status", "--profile", "dev"]);
    assert_eq!(status.status.code(), Some(0), "{}", stderr_of(&status));
    let report: Value = serde_json::from_slice(&status.stdout).expect("status prints JSON");
    assert_eq!(report["running"], true);
    assert_eq!(report["daemon"]["unix_socket"], true, "{report}");

    let mut bridge = sandbox.bridge();
    bridge.initialize();
    let saved = bridge.call(2, "save_memory", json!({ "content": "the bridge reaches the daemon over its socket", "all_projects": true }));
    assert!(!tool_failed(&saved), "{saved}");

    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "the deploy script lives in ops/deploy.sh", "agent_id": "smoke", "project_id": project }),
        )
        .await;
    assert!(status == 201 || status == 202, "{body}");
    daemon.wait_until_ingested().await;
    let input = json!({ "session_id": "s", "cwd": root, "hook_event_name": "SessionStart", "source": "startup" });
    let out = hook(&sandbox, &["session-start", "--agent", "smoke", "--profile", "dev"], &input.to_string());
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(stdout_of(&out).contains("ops/deploy.sh"), "the hook reached the daemon: {}", stdout_of(&out));

    let stop = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(stop.status.code(), Some(0), "{}", stderr_of(&stop));
    assert!(daemon.wait_for_exit(Duration::from_secs(5)).await.success());
    assert!(!socket.exists(), "the socket goes with the daemon");
    assert!(!sandbox.data_dir().join("daemon.json").exists());
}

#[tokio::test]
async fn an_orphan_socket_left_by_a_kill_does_not_keep_the_next_daemon_out() {
    let sandbox = Sandbox::new();
    let first = sandbox.serve_as(&SERVE_WITHOUT_PORT, &[]).await;
    first.kill();
    drop(first);
    assert!(sandbox.data_dir().join("clawg.sock").exists(), "a kill leaves the socket behind");

    let second = sandbox.serve_as(&SERVE_WITHOUT_PORT, &[]).await;

    assert_eq!(second.health().await["status"], "ok");
}

#[tokio::test]
async fn a_socket_path_over_the_limit_is_refused_by_name() {
    let (_owned, home) = home_over_the_socket_limit();
    let sandbox = Sandbox::at(&home);
    let socket = sandbox.data_dir().join("clawg.sock");

    let refused = sandbox.run(&SERVE_WITHOUT_PORT);

    assert_eq!(refused.status.code(), Some(1), "{}", stderr_of(&refused));
    assert!(stderr_of(&refused).contains(&socket.display().to_string()), "{}", stderr_of(&refused));
    let daemon = sandbox.serve().await;
    assert_eq!(state_of(&sandbox.data_dir()).expect("daemon.json")["unix_socket"], false);
    assert!(daemon.log_text().contains("serving over TCP alone"), "{}", daemon.log_text());
}

#[tokio::test]
async fn a_taken_profile_port_leaves_the_daemon_on_its_socket() {
    let sandbox = Sandbox::new();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = taken.local_addr().expect("addr").port().to_string();

    let daemon = sandbox.serve_as(&SERVE_WITHOUT_PORT, &[("CLAWG_TEST_DEFAULT_PORT", &port)]).await;

    let state = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert_eq!(state["unix_socket"], true, "{state}");
    assert!(state.get("port").is_none(), "a port it does not have is not published: {state}");
    assert!(daemon.log_text().contains(&format!("127.0.0.1:{port}")), "{}", daemon.log_text());
}

#[tokio::test]
async fn a_taken_explicit_port_is_fatal_and_publishes_nothing() {
    let sandbox = Sandbox::new();
    let taken = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = taken.local_addr().expect("addr").port().to_string();

    let refused = sandbox.run(&["serve", "--profile", "dev", "--port", &port]);

    assert_eq!(refused.status.code(), Some(1), "{}", stderr_of(&refused));
    assert!(stderr_of(&refused).contains(&port), "{}", stderr_of(&refused));
    assert!(!sandbox.data_dir().join("daemon.json").exists());
    assert!(!sandbox.data_dir().join("token").exists());
}

/// The thread that accepts on Windows blocks in `accept`; if the shutdown did
/// not wake it, the socket would stay open and the file could not be removed.
#[tokio::test]
async fn a_shutdown_ends_the_socket_listener_within_its_bounds() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    let socket = sandbox.data_dir().join("clawg.sock");
    assert!(socket.exists());

    let started = Instant::now();
    let stop = sandbox.run(&["stop", "--profile", "dev"]);

    assert_eq!(stop.status.code(), Some(0), "{}\n{}", stderr_of(&stop), daemon.log_text());
    assert!(started.elapsed() < clawg_cli::stop::STOP_TIMEOUT, "stop took {:?}", started.elapsed());
    let exit = daemon.wait_for_exit(Duration::from_secs(5)).await;
    assert!(exit.success(), "{exit}\n{}", daemon.log_text());
    assert!(!socket.exists(), "the socket goes with the daemon:\n{}", daemon.log_text());
}

#[tokio::test]
async fn a_bridge_starts_its_daemon_through_the_binary() {
    let sandbox = Sandbox::new();
    let _stop = StopOnDrop { home: sandbox.home.clone() };
    let mut bridge = sandbox.bridge_starting_its_daemon();

    bridge.initialize();
    let status = bridge.call(2, "memory_status", json!({}));

    assert!(!tool_failed(&status), "{status}");
    let state = state_of(&sandbox.data_dir()).expect("the bridge started a daemon");
    assert_eq!(state["unix_socket"], true, "{state}");
    assert!(state.get("port").is_none(), "{state}");
}

#[tokio::test]
async fn an_autostart_rotates_a_full_serve_log() {
    let sandbox = Sandbox::new();
    let _stop = StopOnDrop { home: sandbox.home.clone() };
    let logs = sandbox.data_dir().join("logs");
    std::fs::create_dir_all(&logs).expect("logs dir");
    let full = vec![b'x'; clawg_cli::serve_log::SERVE_LOG_LIMIT as usize + 1];
    std::fs::write(logs.join("serve.log"), &full).expect("full log");
    let mut bridge = sandbox.bridge_starting_its_daemon();

    bridge.initialize();
    let status = bridge.call(2, "memory_status", json!({}));

    assert!(!tool_failed(&status), "{status}");
    assert_eq!(std::fs::read(logs.join("serve.log.1")).expect("the old log moved aside"), full);
    let log = std::fs::read_to_string(logs.join("serve.log")).expect("a new log");
    let first = log.lines().next().unwrap_or_default();
    let opening: String = first.chars().take(200).collect();
    assert!(first.contains(&format!("clawg serve {} starting", env!("CARGO_PKG_VERSION"))), "{opening}");
}

// ── MCP over real stdio ────────────────────────────────────────────────────

#[tokio::test]
async fn a_bridge_on_real_stdio_answers_initialize_and_the_tools_reach_the_daemon() {
    let sandbox = Sandbox::new();
    let _daemon = sandbox.serve().await;
    let mut bridge = sandbox.bridge();

    let init = bridge.initialize();
    assert_eq!(init["result"]["serverInfo"]["name"], "clawg-dev", "{init}");
    assert_eq!(init["result"]["serverInfo"]["version"], env!("CARGO_PKG_VERSION"), "{init}");

    let tools = bridge.request(2, "tools/list", json!({}));
    assert_eq!(tool_names(&tools).len(), 13, "{tools}");

    let status = bridge.call(3, "memory_status", json!({}));
    assert!(!tool_failed(&status), "{status}");
    assert!(tool_text(&status).contains("\"status\""), "{status}");

    let saved = bridge.call(4, "save_memory", json!({ "content": "the bridge speaks real stdio", "all_projects": true }));
    assert!(!tool_failed(&saved), "{saved}");
    let found = bridge.call(5, "search_memory", json!({ "query": "the bridge speaks real stdio" }));
    assert!(!tool_failed(&found), "{found}");
    assert!(tool_text(&found).contains("the bridge speaks real stdio"), "{found}");
}

#[tokio::test]
async fn a_bridge_on_real_stdio_serves_a_host_that_never_initializes() {
    let sandbox = Sandbox::new();
    let _daemon = sandbox.serve().await;
    let mut bridge = sandbox.bridge();

    let discover = bridge.request(1, "server/discover", modern_params());
    let versions = discover["result"]["supportedVersions"].to_string();
    assert!(versions.contains("2026-07-28") && versions.contains("2025-06-18"), "{discover}");

    let tools = bridge.request(2, "tools/list", modern_params());
    assert_eq!(tool_names(&tools).len(), 13, "{tools}");

    let mut params = modern_params();
    params["name"] = json!("memory_status");
    params["arguments"] = json!({});
    let status = bridge.request(3, "tools/call", params);
    assert!(!tool_failed(&status), "{status}");
}

#[tokio::test]
async fn a_bridge_left_open_reaches_the_daemon_after_a_restart() {
    let sandbox = Sandbox::new();
    let first = sandbox.serve().await;
    let mut bridge = sandbox.bridge();
    bridge.initialize();
    assert!(!tool_failed(&bridge.call(2, "memory_status", json!({}))));

    assert_eq!(sandbox.run(&["stop", "--profile", "dev"]).status.code(), Some(0));
    first.wait_for_exit(Duration::from_secs(5)).await;
    let second = sandbox.serve().await;
    assert_ne!(first.token, second.token, "a restart issues a new token");

    let reply = bridge.call(3, "memory_status", json!({}));
    assert!(!tool_failed(&reply), "the open bridge must find the new daemon: {reply}");
}

// ── Client hooks ───────────────────────────────────────────────────────────

/// Runs `clawg hook` with `input` on stdin, as a client does.
fn hook(sandbox: &Sandbox, args: &[&str], input: &str) -> Output {
    hook_in(sandbox, &sandbox.home, args, input)
}

/// [`hook`] run in `dir`, as Cursor runs a user hook in `~/.cursor`.
fn hook_in(sandbox: &Sandbox, dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = sandbox
        .command(&[&["hook"], args].concat())
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn clawg hook");
    // A usage error exits before stdin is read, and the write may then find
    // the pipe closed; the exit code is what such a test checks.
    match child.stdin.take().expect("stdin").write_all(input.as_bytes()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => panic!("write stdin: {e}"),
        _ => {}
    }
    child.wait_with_output().expect("clawg hook")
}

#[tokio::test]
async fn a_hook_without_a_daemon_prints_nothing() {
    let sandbox = Sandbox::new();
    let input = json!({ "cwd": sandbox.home, "source": "startup" }).to_string();
    let out = hook(&sandbox, &["session-start", "--agent", "smoke", "--profile", "dev"], &input);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert_eq!(stdout_of(&out), "");
    assert!(!sandbox.data_dir().join("daemon.json").exists(), "no daemon was started");
}

#[tokio::test]
async fn session_start_without_a_daemon_still_names_the_language() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let input = json!({ "cwd": sandbox.home, "source": "startup" }).to_string();

    let out = hook(&sandbox, &["session-start", "--agent", "smoke", "--profile", "dev"], &input);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let printed: Value = serde_json::from_str(&stdout_of(&out)).expect("the hook's envelope");
    let context = printed["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default();
    assert!(context.starts_with("clawg: el idioma de la persona es el español."), "{printed}");
    assert!(!sandbox.data_dir().join("daemon.json").exists(), "no daemon was started");

    let out = hook(&sandbox, &["user-prompt-submit", "--agent", "smoke", "--profile", "dev"], &input);
    assert_eq!((out.status.code(), stdout_of(&out)), (Some(0), String::new()), "only the session's start names it");
}

#[tokio::test]
async fn session_start_names_an_old_protocol_block() {
    let sandbox = Sandbox::new();
    let claude = sandbox.home.join(".claude");
    std::fs::create_dir_all(&claude).unwrap();
    let md = claude.join("CLAUDE.md");
    let old = "# Mine\n\n<!-- BEGIN CLAWG MEMORY PROTOCOL -->\nJudge each with `resolve_conflict`.\n<!-- END CLAWG MEMORY PROTOCOL -->\n";
    std::fs::write(&md, old).unwrap();
    let input = json!({ "cwd": sandbox.home, "source": "startup" }).to_string();
    let start = || hook(&sandbox, &["session-start", "--agent", "claude-code", "--profile", "dev"], &input);
    let context = |out: &Output| {
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(out));
        let printed: Value = serde_json::from_str(&stdout_of(out)).expect("the hook's envelope");
        printed["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default().to_string()
    };

    let notice = context(&start());
    assert!(notice.starts_with("clawg: the memory protocol block in the user CLAUDE.md is not the one this clawg ("), "{notice}");
    assert!(notice.contains(env!("CARGO_PKG_VERSION")), "{notice}");
    assert!(notice.ends_with("Tell the user once that `clawg setup claude-code --profile dev` rewrites it."), "{notice}");
    assert!(!sandbox.data_dir().join("daemon.json").exists(), "no daemon was started");
    assert_eq!(std::fs::read_to_string(&md).unwrap(), old, "the hook writes nothing of the user's");

    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let spanish = context(&start());
    assert!(spanish.starts_with("clawg: el idioma de la persona es el español."), "{spanish}");
    assert!(spanish.contains("\n\nclawg: el bloque del protocolo de memoria del CLAUDE.md del usuario no es el que escribe este clawg"), "{spanish}");
    assert!(spanish.ends_with("`clawg setup claude-code --profile dev` lo reescribe."), "{spanish}");

    let prompt = hook(&sandbox, &["user-prompt-submit", "--agent", "claude-code", "--profile", "dev"], &input);
    assert_eq!((prompt.status.code(), stdout_of(&prompt)), (Some(0), String::new()), "only the session's start says it");
    let cursor = hook_in(&sandbox, &dot_cursor(&sandbox), &["session-start", "--agent", "cursor", "--client", "cursor", "--profile", "dev"], &cursor_session_start(&[&sandbox.home]));
    assert!(!stdout_of(&cursor).contains("CLAUDE.md"), "Cursor has no block: {}", stdout_of(&cursor));

    // Once `setup` has rewritten the block, the hook has nothing to say about it.
    let empty = sandbox.home.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let out = sandbox
        .command(&["setup", "claude-code", "--profile", "dev"])
        .env("CLAUDE_CONFIG_DIR", &claude)
        .env("PATH", &empty)
        .output()
        .expect("run clawg setup");
    assert!(std::fs::read_to_string(&md).unwrap().contains("<!-- clawg "), "{}", stderr_of(&out));
    let current = context(&start());
    assert!(!current.contains("CLAUDE.md"), "{current}");
}

#[tokio::test]
async fn a_hook_with_input_that_is_not_json_prints_nothing() {
    let sandbox = Sandbox::new();
    let _daemon = sandbox.serve().await;
    for event in ["session-start", "user-prompt-submit"] {
        let out = hook(&sandbox, &[event, "--agent", "smoke", "--profile", "dev"], "not json");
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
        assert_eq!(stdout_of(&out), "");
    }
}

/// What the shell says when a program is not installed.
const NOT_FOUND: &str = "Exit code 127\n/usr/bin/bash: line 1: eza: command not found";

/// What Claude Code sends to the hook after a Bash call failed.
fn bash_failed(session: &str, command: &str, error: &str) -> String {
    json!({
        "session_id": session, "hook_event_name": "PostToolUseFailure", "tool_name": "Bash",
        "tool_input": { "command": command }, "tool_use_id": "t1", "error": error,
    })
    .to_string()
}

/// What it sends after a Bash call that ended well, with `response` as the
/// tool's answer.
fn bash_ended(session: &str, command: &str, response: Value) -> String {
    json!({
        "session_id": session, "hook_event_name": "PostToolUse", "tool_name": "Bash",
        "tool_input": { "command": command }, "tool_use_id": "t2", "tool_response": response,
    })
    .to_string()
}

fn context_of(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(out));
    let printed: Value = serde_json::from_str(&stdout_of(out)).expect("the hook's envelope");
    printed["hookSpecificOutput"]["additionalContext"].as_str().unwrap_or_default().to_string()
}

#[tokio::test]
async fn a_post_tool_hook_answers_without_a_daemon_and_leaves_the_store_alone() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let args = |event: &'static str| [event, "--agent", "claude-code", "--profile", "dev"];

    let failed = hook(&sandbox, &args("post-tool-use-failure"), &bash_failed("s1", "eza -la src", NOT_FOUND));
    let printed: Value = serde_json::from_str(&stdout_of(&failed)).expect("the hook's envelope");
    assert_eq!(printed["hookSpecificOutput"]["hookEventName"], "PostToolUseFailure");
    let line = context_of(&failed);
    assert!(line.contains("`eza` no existe en el Bash de esta máquina"), "{line}");

    let response = json!({ "stdout": "", "stderr": "/usr/bin/bash: line 1: fd: command not found", "interrupted": false });
    let piped = hook(&sandbox, &args("post-tool-use"), &bash_ended("s1", "fd -e rs | head", response));
    let printed: Value = serde_json::from_str(&stdout_of(&piped)).expect("the hook's envelope");
    assert_eq!(printed["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    assert!(context_of(&piped).contains("`fd` no existe"), "a failure that ended with code 0");

    let fine = hook(&sandbox, &args("post-tool-use"), &bash_ended("s1", "rg todo", json!({ "stdout": "a.rs:1: todo" })));
    assert_eq!((fine.status.code(), stdout_of(&fine)), (Some(0), String::new()), "a call that went well says nothing");

    let data = sandbox.data_dir();
    assert!(!data.join("memory.db").exists() && !data.join("daemon.json").exists(), "no store, no daemon");
    assert!(!data.join(clawg_cli::hook_log::FILE).exists(), "these events leave no run");
    let ledger = std::fs::read_to_string(data.join(clawg_cli::tool_failures::FILE)).expect("the ledger");
    assert_eq!(ledger.lines().count(), 2, "one line for each failure and none for the call that went well: {ledger}");
}

/// A Bash call that failed because `program` is not installed, in `session`.
fn missing(sandbox: &Sandbox, session: &str, program: &str) {
    let said = format!("Exit code 127\n/usr/bin/bash: line 1: {program}: command not found");
    let out = hook(sandbox, &["post-tool-use-failure", "--agent", "claude-code", "--profile", "dev"], &bash_failed(session, program, &said));
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
}

/// What `session-start` prints for `session`, with no daemon.
fn start_of(sandbox: &Sandbox, session: &str) -> String {
    let input = json!({ "session_id": session, "cwd": sandbox.home, "source": "startup" }).to_string();
    context_of(&hook(sandbox, &["session-start", "--agent", "claude-code", "--profile", "dev"], &input))
}

#[tokio::test]
async fn two_sessions_teach_the_third() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    // A name no machine has, so that a PATH with the program cannot silence it.
    let program = "eza-absent-xyz";

    missing(&sandbox, "s1", program);
    missing(&sandbox, "s2", program);
    let start = start_of(&sandbox, "s3");

    assert!(start.starts_with("clawg: el idioma de la persona es el español."), "{start}");
    assert!(start.contains("\n\nclawg: estos programas no están instalados en el Bash de esta máquina;"), "{start}");
    assert!(start.contains(&format!("`{program}` (2 sesiones, último fallo hoy)")), "{start}");
    assert!(!sandbox.data_dir().join("daemon.json").exists(), "no daemon was needed");

    std::fs::remove_file(sandbox.data_dir().join(clawg_cli::tool_failures::FILE)).unwrap();
    assert!(!start_of(&sandbox, "s4").contains(program), "forgetting the ledger forgets the rule");
}

#[tokio::test]
async fn two_sessions_with_the_shell_words_in_stdout_teach_the_third() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let program = "eza-absent-xyz";
    let command = format!("{program} -1 -f src | wc -l");
    let response = json!({
        "stdout": format!("/usr/bin/bash: line 1: {program}: command not found\n0"),
        "stderr": "", "interrupted": false, "isImage": false, "noOutputExpected": false,
    });

    for session in ["s1", "s2"] {
        let out = hook(&sandbox, &["post-tool-use", "--agent", "claude-code", "--profile", "dev"], &bash_ended(session, &command, response.clone()));
        assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    }
    let start = start_of(&sandbox, "s3");

    assert!(start.contains(&format!("`{program}` (2 sesiones, último fallo hoy)")), "{start}");
}

#[tokio::test]
async fn one_session_teaches_nothing() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));

    missing(&sandbox, "s1", "eza-absent-xyz");
    missing(&sandbox, "s1", "eza-absent-xyz");
    let start = start_of(&sandbox, "s2");

    assert!(start.starts_with("clawg: el idioma de la persona es el español."), "{start}");
    assert!(!start.contains("clawg: estos programas") && !start.contains("eza-absent-xyz"), "two failures of one session are one: {start}");
}

#[tokio::test]
async fn a_hook_usage_error_exits_1() {
    let sandbox = Sandbox::new();
    for args in [&["session-start"][..], &["pre-compact", "--agent", "a"], &["session-start", "--agent", "a", "--profile", "prod"]] {
        let out = hook(&sandbox, args, "{}");
        assert_eq!(out.status.code(), Some(1), "2 would block the client: {args:?} {}", stderr_of(&out));
        assert!(!stderr_of(&out).is_empty(), "{args:?}");
    }
}

/// What a client that does not know a hook's `args` runs.
#[tokio::test]
async fn a_bare_clawg_exits_1() {
    let sandbox = Sandbox::new();
    let out = sandbox.command(&[]).output().expect("run clawg");
    assert_eq!(out.status.code(), Some(1), "2 would block the client: {}", stderr_of(&out));
    assert!(stderr_of(&out).contains("Usage"), "{}", stderr_of(&out));
    assert!(stdout_of(&out).is_empty(), "{}", stdout_of(&out));
    let typo = sandbox.command(&["statsu"]).output().expect("run clawg");
    assert_eq!(typo.status.code(), Some(2), "any other usage error stays 2");
}

#[tokio::test]
async fn session_start_injects_the_saved_memories() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let project = clawg_core::memory::ProjectIdentity::resolve(&root).id;
    let daemon = sandbox.serve().await;
    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "the deploy script lives in ops/deploy.sh", "agent_id": "smoke", "project_id": project }),
        )
        .await;
    assert!(status == 201 || status == 202, "{body}");
    daemon.wait_until_ingested().await;

    let input = json!({ "session_id": "s", "cwd": root, "hook_event_name": "SessionStart", "source": "startup" });
    let out = hook(&sandbox, &["session-start", "--agent", "smoke", "--profile", "dev"], &input.to_string());
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let reply: Value = serde_json::from_str(&stdout_of(&out)).expect("one JSON object");
    assert_eq!(reply["hookSpecificOutput"]["hookEventName"], "SessionStart");
    let context = reply["hookSpecificOutput"]["additionalContext"].as_str().expect("context");
    assert!(context.contains("ops/deploy.sh"), "{context}");

    let other = hook(&sandbox, &["session-start", "--agent", "other", "--profile", "dev"], &input.to_string());
    assert_eq!(stdout_of(&other), "", "another agent's session has nothing of its own");

    let transcript = sandbox.home.join("transcript.jsonl");
    std::fs::write(&transcript, "").unwrap();
    let prompt = json!({ "cwd": root, "prompt": "go on", "transcript_path": transcript });
    let out = hook(&sandbox, &["user-prompt-submit", "--agent", "smoke", "--profile", "dev"], &prompt.to_string());
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert_eq!(stdout_of(&out), "", "the session just started and a save just landed");
}

#[tokio::test]
async fn two_clones_share_their_memories_through_a_real_daemon() {
    let sandbox = Sandbox::new();
    let clone = |name: &str| {
        let root = sandbox.home.join(name).join("app");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join(".git").join("config"), "[remote \"origin\"]\n\turl = git@github.com:acme/app.git\n")
            .unwrap();
        root
    };
    let (work, review) = (clone("work"), clone("review"));
    let daemon = sandbox.serve().await;
    let (status, registered) =
        daemon.post("/v1/projects", json!({ "root_path": work.to_string_lossy(), "assigned": true })).await;
    assert_eq!(status, 200, "{registered}");
    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "the deploy script lives in ops/deploy.sh", "agent_id": "smoke", "project_id": registered["project_id"] }),
        )
        .await;
    assert!(status == 201 || status == 202, "{body}");
    daemon.wait_until_ingested().await;

    let input = json!({ "session_id": "s", "cwd": review, "hook_event_name": "SessionStart", "source": "startup" });
    let out = hook(&sandbox, &["session-start", "--agent", "smoke", "--profile", "dev"], &input.to_string());

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let reply: Value = serde_json::from_str(&stdout_of(&out)).expect("one JSON object");
    let context = reply["hookSpecificOutput"]["additionalContext"].as_str().expect("context");
    assert!(context.contains("ops/deploy.sh"), "the other clone's memory: {context}");

    let listed = sandbox.command(&["memories", "list", "--here", "--profile", "dev"]).current_dir(&review).output().unwrap();
    assert_eq!(listed.status.code(), Some(0), "{}", stderr_of(&listed));
    assert!(stdout_of(&listed).contains("ops/deploy.sh"), "{}", stdout_of(&listed));
}

#[tokio::test]
async fn a_hook_registers_the_session_of_the_saves() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let project = clawg_core::memory::ProjectIdentity::resolve(&root).id;
    let daemon = sandbox.serve().await;
    let save = |content: &'static str| {
        daemon.post("/v1/memories", json!({ "content": content, "agent_id": "smoke", "project_id": project }))
    };
    let session_of = |list: &str, content: &str| -> Value {
        let list: Value = serde_json::from_str(list).expect("list json");
        let item = list["items"].as_array().unwrap().iter().find(|i| i["summary"] == content).cloned();
        item.unwrap_or_else(|| panic!("{content} not listed: {list}"))["source_session_id"].clone()
    };

    let start = json!({ "session_id": "s1", "cwd": root, "hook_event_name": "SessionStart", "source": "startup" });
    let out = hook(&sandbox, &["session-start", "--agent", "smoke", "--profile", "dev"], &start.to_string());
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let (status, body) = save("the deploy script lives in ops/deploy.sh").await;
    assert!(status == 201 || status == 202, "{body}");

    let prompt = json!({ "session_id": "s2", "cwd": root, "prompt": "go on", "hook_event_name": "UserPromptSubmit" });
    let out = hook(&sandbox, &["user-prompt-submit", "--agent", "smoke", "--profile", "dev"], &prompt.to_string());
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let (status, body) = save("the release notes live in docs/releases").await;
    assert!(status == 201 || status == 202, "{body}");
    daemon.wait_until_ingested().await;

    let list = daemon.list().await;
    assert_eq!(session_of(&list, "the deploy script lives in ops/deploy.sh"), "s1", "{list}");
    assert_eq!(session_of(&list, "the release notes live in docs/releases"), "s2", "a later prompt of another session wins: {list}");
}

/// A folder as Cursor writes it in `workspace_roots`: on Windows with a `/`
/// before the drive and `/` between the parts (`/C:/Users/u/repo`).
fn as_cursor_writes(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        format!("/{}", text.replace('\\', "/"))
    } else {
        text
    }
}

/// What Cursor hands a user hook at `sessionStart`, with `roots` as the
/// window's folders written as Cursor writes them: the fields its
/// documentation lists, and no `cwd`.
fn cursor_session_start(roots: &[&Path]) -> String {
    let roots: Vec<String> = roots.iter().map(|root| as_cursor_writes(root)).collect();
    json!({
        "conversation_id": "668320d2-2fd8-4888-b33c-2a466fec86e7",
        "generation_id": "490b90b7-a2ce-4c2c-bb76-cb77b125df2f",
        "model": "auto",
        "hook_event_name": "sessionStart",
        "cursor_version": "3.28.0",
        "workspace_roots": roots,
        "user_email": "user@example.com",
        "transcript_path": null,
        "session_id": "668320d2-2fd8-4888-b33c-2a466fec86e7",
    })
    .to_string()
}

/// The folder of every project the daemon has.
async fn project_roots(daemon: &Daemon) -> Vec<PathBuf> {
    let (status, listing) = daemon.get("/v1/projects").await;
    assert_eq!(status, 200, "{listing}");
    let projects = listing["projects"].as_array().expect("projects");
    let folders = projects.iter().flat_map(|p| p["folders"].as_array().expect("folders").iter());
    folders.map(|f| PathBuf::from(f["root_path"].as_str().expect("root_path"))).collect()
}

/// A home with the `~/.cursor` a user hook of Cursor runs in.
fn dot_cursor(sandbox: &Sandbox) -> PathBuf {
    let dir = sandbox.home.join(".cursor");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn a_cursor_session_start_reads_its_one_root_and_not_its_directory() {
    let sandbox = Sandbox::new();
    let (root, cursor) = (sandbox.home.join("repo"), dot_cursor(&sandbox));
    std::fs::create_dir_all(&root).unwrap();
    let project = clawg_core::memory::ProjectIdentity::resolve(&root).id;
    let daemon = sandbox.serve().await;
    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "the deploy script lives in ops/deploy.sh", "agent_id": "smoke", "project_id": project }),
        )
        .await;
    assert!(status == 201 || status == 202, "{body}");
    daemon.wait_until_ingested().await;

    let args = ["session-start", "--agent", "smoke", "--client", "cursor", "--profile", "dev"];
    let out = hook_in(&sandbox, &cursor, &args, &cursor_session_start(&[&root]));

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let reply: Value = serde_json::from_str(&stdout_of(&out)).expect("one JSON object");
    let keys: Vec<&String> = reply.as_object().expect("an object").keys().collect();
    assert_eq!(keys, ["additional_context"], "{reply}");
    assert!(reply["additional_context"].as_str().expect("text").contains("ops/deploy.sh"), "{reply}");
    let roots = project_roots(&daemon).await;
    assert!(roots.iter().all(|r| r.file_name() != Some(".cursor".as_ref())), "{roots:?}");
}

#[tokio::test]
async fn a_cursor_session_with_two_roots_registers_no_project() {
    let sandbox = Sandbox::new();
    let (web, api, cursor) = (sandbox.home.join("web"), sandbox.home.join("api"), dot_cursor(&sandbox));
    for dir in [&web, &api] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let daemon = sandbox.serve().await;

    let args = ["session-start", "--agent", "smoke", "--client", "cursor", "--profile", "dev"];
    let out = hook_in(&sandbox, &cursor, &args, &cursor_session_start(&[&web, &api]));

    assert_eq!((out.status.code(), stdout_of(&out)), (Some(0), String::new()), "{}", stderr_of(&out));
    assert_eq!(project_roots(&daemon).await, Vec::<PathBuf>::new(), "neither root, nor the hook's directory");
}

#[tokio::test]
async fn a_claude_code_hook_that_cursor_runs_does_nothing() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let (root, cursor) = (sandbox.home.join("repo"), dot_cursor(&sandbox));
    std::fs::create_dir_all(&root).unwrap();
    let daemon = sandbox.serve().await;

    let out = hook_in(&sandbox, &cursor, &["session-start", "--agent", "claude-code", "--profile", "dev"], &cursor_session_start(&[&root]));

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert_eq!(stdout_of(&out), "", "not even the language line");
    assert_eq!(project_roots(&daemon).await, Vec::<PathBuf>::new());
}

/// The lines of the hook's record, as JSON, and the file's text.
fn hook_runs(sandbox: &Sandbox) -> (Vec<Value>, String) {
    let text = std::fs::read_to_string(sandbox.data_dir().join("hook-runs.jsonl")).unwrap_or_default();
    (text.lines().map(|l| serde_json::from_str(l).expect("a line of JSON")).collect(), text)
}

#[tokio::test]
async fn a_cursor_session_start_leaves_its_line_and_no_input_value() {
    let sandbox = Sandbox::new();
    let (root, cursor) = (sandbox.home.join("repo"), dot_cursor(&sandbox));
    std::fs::create_dir_all(&root).unwrap();
    let project = clawg_core::memory::ProjectIdentity::resolve(&root).id;
    let daemon = sandbox.serve().await;
    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "the deploy script lives in ops/deploy.sh", "agent_id": "smoke", "project_id": project }),
        )
        .await;
    assert!(status == 201 || status == 202, "{body}");
    daemon.wait_until_ingested().await;

    let args = ["session-start", "--agent", "smoke", "--client", "cursor", "--profile", "dev"];
    let out = hook_in(&sandbox, &cursor, &args, &cursor_session_start(&[&root]));
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));

    let (runs, text) = hook_runs(&sandbox);
    assert_eq!(runs.len(), 1, "{text}");
    let run = &runs[0];
    assert_eq!((run["client"].as_str(), run["agent"].as_str(), run["outcome"].as_str()), (Some("cursor"), Some("smoke"), Some("injected")));
    assert_eq!(run["roots"], 1);
    assert_eq!(run["folder"], as_cursor_writes(&root), "the root as Cursor wrote it");
    assert_eq!(run["cursor_version"], "3.28.0");
    assert_eq!(run["bytes"], stdout_of(&out).trim_end().len());
    assert!(run["input_keys"].as_array().unwrap().contains(&json!("user_email")), "{run}");
    for value in ["user@example.com", "ops/deploy.sh", "668320d2"] {
        assert!(!text.contains(value), "{value:?} in {text}");
    }
}

#[tokio::test]
async fn two_roots_leave_their_count_and_not_their_paths() {
    let sandbox = Sandbox::new();
    let (web, api, cursor) = (sandbox.home.join("web"), sandbox.home.join("api"), dot_cursor(&sandbox));
    let _daemon = sandbox.serve().await;

    let args = ["session-start", "--agent", "cursor", "--client", "cursor", "--profile", "dev"];
    let out = hook_in(&sandbox, &cursor, &args, &cursor_session_start(&[&web, &api]));
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));

    let (runs, text) = hook_runs(&sandbox);
    assert_eq!(runs.len(), 1, "{text}");
    assert_eq!((runs[0]["outcome"].as_str(), runs[0]["roots"].as_u64(), runs[0]["bytes"].as_u64()), (Some("several_folders"), Some(2), Some(0)));
    assert!(runs[0]["folder"].is_null(), "{text}");
    for value in [web.to_str().unwrap(), api.to_str().unwrap(), "user@example.com"] {
        assert!(!text.contains(value), "{value:?} in {text}");
    }
}

#[tokio::test]
async fn a_hook_does_not_create_the_data_directory_to_record() {
    let sandbox = Sandbox::new();
    let cursor = dot_cursor(&sandbox);
    let args = ["session-start", "--agent", "cursor", "--client", "cursor", "--profile", "dev"];
    let out = hook_in(&sandbox, &cursor, &args, &cursor_session_start(&[&sandbox.home]));
    assert_eq!((out.status.code(), stdout_of(&out), stderr_of(&out)), (Some(0), String::new(), String::new()));
    assert!(!sandbox.data_dir().exists(), "nothing was created to hold the record");
}

/// Opening a FIFO that no one reads blocks for good, as a stuck disk does.
#[cfg(unix)]
#[tokio::test]
async fn a_record_that_cannot_be_written_does_not_hold_up_the_answer() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let made = Command::new("mkfifo").arg(sandbox.data_dir().join("hook-runs.jsonl")).status().expect("run mkfifo");
    assert!(made.success());

    let mut child = sandbox
        .command(&["hook", "session-start", "--agent", "a", "--profile", "dev"])
        .current_dir(&sandbox.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn clawg hook");
    child.stdin.take().expect("stdin").write_all(br#"{"cwd":"/"}"#).expect("write stdin");
    let limit = Instant::now() + REPLY_BUDGET;
    while child.try_wait().expect("wait for the hook").is_none() {
        if Instant::now() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the hook waited for a write that nothing will finish");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let out = child.wait_with_output().expect("clawg hook");
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(stdout_of(&out).contains("español"), "the answer still arrives: {}", stdout_of(&out));
}

/// Opening a FIFO that no one writes blocks for good, as a stuck disk does.
/// With no answer from the daemon's files, the language line goes out alone.
#[cfg(unix)]
#[tokio::test]
async fn a_daemon_state_that_cannot_be_read_does_not_hold_up_the_answer() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let made = Command::new("mkfifo").arg(sandbox.data_dir().join("daemon.json")).status().expect("run mkfifo");
    assert!(made.success());

    let mut child = sandbox
        .command(&["hook", "session-start", "--agent", "a", "--profile", "dev"])
        .current_dir(&sandbox.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn clawg hook");
    child.stdin.take().expect("stdin").write_all(br#"{"cwd":"/"}"#).expect("write stdin");
    let limit = Instant::now() + REPLY_BUDGET;
    while child.try_wait().expect("wait for the hook").is_none() {
        if Instant::now() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the hook waited for a read that nothing will finish");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let out = child.wait_with_output().expect("clawg hook");
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(stdout_of(&out).contains("español"), "the answer still arrives: {}", stdout_of(&out));
}

/// Finding the project reads a `.git` that is not a directory, and opening a
/// FIFO that no one writes blocks for good, as a stuck disk does.
#[cfg(unix)]
#[tokio::test]
async fn a_project_that_cannot_be_read_does_not_hold_up_the_answer() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).expect("create the project");
    let made = Command::new("mkfifo").arg(root.join(".git")).status().expect("run mkfifo");
    assert!(made.success());
    let _daemon = sandbox.serve().await;

    let mut child = sandbox
        .command(&["hook", "session-start", "--agent", "a", "--profile", "dev"])
        .current_dir(&sandbox.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn clawg hook");
    let input = json!({ "cwd": root }).to_string();
    child.stdin.take().expect("stdin").write_all(input.as_bytes()).expect("write stdin");
    let limit = Instant::now() + REPLY_BUDGET;
    while child.try_wait().expect("wait for the hook").is_none() {
        if Instant::now() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the hook waited for a read that nothing will finish");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let out = child.wait_with_output().expect("clawg hook");
    assert_eq!((out.status.code(), stdout_of(&out)), (Some(0), String::new()), "{}", stderr_of(&out));
}

/// Opening a FIFO that no one writes blocks for good, as a stuck disk does.
#[cfg(unix)]
#[tokio::test]
async fn a_preference_that_cannot_be_read_does_not_hold_up_the_answer() {
    let sandbox = Sandbox::new();
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let preferences = sandbox.data_dir().join("preferences.json");
    std::fs::remove_file(&preferences).expect("remove the preferences");
    let made = Command::new("mkfifo").arg(&preferences).status().expect("run mkfifo");
    assert!(made.success());

    let mut child = sandbox
        .command(&["hook", "session-start", "--agent", "a", "--profile", "dev"])
        .current_dir(&sandbox.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn clawg hook");
    child.stdin.take().expect("stdin").write_all(br#"{"cwd":"/"}"#).expect("write stdin");
    let limit = Instant::now() + REPLY_BUDGET;
    while child.try_wait().expect("wait for the hook").is_none() {
        if Instant::now() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the hook waited for a read that nothing will finish");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    let out = child.wait_with_output().expect("clawg hook");
    assert_eq!((out.status.code(), stdout_of(&out)), (Some(0), String::new()), "{}", stderr_of(&out));
}

// ── doctor ─────────────────────────────────────────────────────────────────

/// `clawg doctor` with a PATH that holds no `clawg` and no Claude Code
/// configuration, so its findings are about the sandbox alone.
fn doctor(sandbox: &Sandbox) -> (Output, Value) {
    let empty = sandbox.home.join("empty-path");
    std::fs::create_dir_all(&empty).expect("empty PATH directory");
    let output = sandbox
        .command(&["doctor", "--profile", "dev"])
        .env("PATH", &empty)
        .env_remove("CLAUDE_CONFIG_DIR")
        .output()
        .expect("run clawg doctor");
    let report = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("doctor prints JSON ({e}): {}\n{}", stdout_of(&output), stderr_of(&output)));
    (output, report)
}

fn findings<'a>(report: &'a Value, check_id: &str) -> Vec<(&'a str, &'a str)> {
    report["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .filter(|f| f["check_id"] == check_id)
        .map(|f| (f["severity"].as_str().unwrap(), f["reason_code"].as_str().unwrap()))
        .collect()
}

/// Every file of the data directory with its bytes, the logs aside.
fn store_files(data_dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(data_dir)
        .expect("data directory")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.is_file())
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).expect("read")))
        .collect();
    files.sort();
    files
}

#[tokio::test]
async fn doctor_lists_the_hook_runs_and_still_exits_0() {
    let sandbox = Sandbox::new();
    std::fs::create_dir_all(sandbox.data_dir()).unwrap();
    let cursor = dot_cursor(&sandbox);
    let root = sandbox.home.join("repo");
    let cursor_args = ["session-start", "--agent", "cursor", "--client", "cursor", "--profile", "dev"];
    hook_in(&sandbox, &cursor, &cursor_args, &cursor_session_start(&[&root]));
    hook_in(&sandbox, &cursor, &cursor_args, &cursor_session_start(&[&root, &sandbox.home]));
    let claude = json!({ "cwd": root, "source": "startup" }).to_string();
    hook(&sandbox, &["session-start", "--agent", "claude-code", "--profile", "dev"], &claude);

    let (output, report) = doctor(&sandbox);

    assert_eq!(output.status.code(), Some(0), "{report}");
    assert_eq!(findings(&report, "hooks.runs"), [("info", "recent")]);
    let found = report["checks"].as_array().unwrap().iter().find(|f| f["check_id"] == "hooks.runs").unwrap();
    let message = found["message"].as_str().unwrap();
    assert_eq!(message.lines().count(), 4, "a heading and three runs: {message}");
    let runs = found["evidence"]["runs"].as_array().unwrap();
    let clients: Vec<&str> = runs.iter().map(|r| r["client"].as_str().unwrap()).collect();
    assert_eq!(clients, ["claude-code", "cursor", "cursor"], "newest first");
    assert!(!report.to_string().contains("user@example.com"));
}

#[tokio::test]
async fn doctor_says_when_the_installed_hook_has_no_runs() {
    let sandbox = Sandbox::new();
    let (_, before) = doctor(&sandbox);
    assert_eq!(findings(&before, "hooks.runs"), [], "no Cursor hook and no runs: nothing to say");

    let setup = sandbox.run(&["setup", "cursor", "--profile", "dev"]);
    assert_eq!(setup.status.code(), Some(0), "{}", stderr_of(&setup));
    let (output, after) = doctor(&sandbox);

    assert_eq!(output.status.code(), Some(0), "{after}");
    assert_eq!(findings(&after, "hooks.runs"), [("info", "not_run")]);
}

#[tokio::test]
async fn doctor_names_what_the_ledger_learned_and_the_hooks_that_are_missing() {
    let sandbox = Sandbox::new();
    let program = "eza-absent-xyz";
    std::fs::create_dir_all(sandbox.data_dir()).unwrap();
    missing(&sandbox, "s1", program);
    missing(&sandbox, "s2", program);
    let ledger = sandbox.data_dir().join(clawg_cli::tool_failures::FILE);
    let learned = std::fs::read(&ledger).expect("the ledger");
    let claude = sandbox.home.join(".claude");
    std::fs::create_dir_all(&claude).unwrap();
    std::fs::write(claude.join("CLAUDE.md"), format!("Use {program} instead of ls.\n")).unwrap();
    let hook = json!({ "type": "command", "command": BIN,
        "args": ["hook", "session-start", "--agent", "claude-code", "--profile", "dev"], "timeout": 5 });
    std::fs::write(claude.join("settings.json"), json!({ "hooks": { "SessionStart": [{ "hooks": [hook] }] } }).to_string()).unwrap();

    let (output, report) = doctor(&sandbox);

    assert_eq!(output.status.code(), Some(0), "neither finding fails the command: {report}");
    assert_eq!(findings(&report, "tool_rules"), [("info", "learned")]);
    let rules = report["checks"].as_array().unwrap().iter().find(|f| f["check_id"] == "tool_rules").unwrap();
    let rule = &rules["evidence"]["rules"][0];
    assert_eq!((rule["program"].as_str(), rule["sessions"].as_u64()), (Some(program), Some(2)), "{rules}");
    assert_eq!(rule["named_in"], json!([claude.join("CLAUDE.md")]), "{rules}");
    assert_eq!(findings(&report, "tool_hooks"), [("info", "not_installed")]);
    let hooks = report["checks"].as_array().unwrap().iter().find(|f| f["check_id"] == "tool_hooks").unwrap();
    assert_eq!(hooks["safe_next_step"], "clawg setup claude-code --profile dev");
    assert_eq!(std::fs::read(&ledger).unwrap(), learned, "doctor does not write the ledger");
}

#[tokio::test]
async fn doctor_has_nothing_to_say_without_rules_or_an_install() {
    let sandbox = Sandbox::new();
    let (_, report) = doctor(&sandbox);
    assert_eq!((findings(&report, "tool_rules"), findings(&report, "tool_hooks")), (vec![], vec![]));
}

#[tokio::test]
async fn doctor_reads_a_running_daemons_store_without_changing_it() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let (status, body) = daemon.post("/v1/memories", json!({ "content": "doctor reads this store", "agent_id": "smoke" })).await;
    assert_eq!(status, 201, "{body}");

    let (output, report) = doctor(&sandbox);
    assert_eq!(output.status.code(), Some(0), "a warning does not fail: {report}");
    assert_eq!(report["data_dir"].as_str().map(PathBuf::from), Some(sandbox.data_dir()));
    assert_eq!(findings(&report, "store.owner"), [("info", "held")]);
    let owner = report["checks"].as_array().unwrap().iter().find(|f| f["check_id"] == "store.owner").unwrap();
    assert_eq!(owner["evidence"]["pid"], daemon.pid);
    assert_eq!(findings(&report, "store.schema"), [("ok", "healthy")]);
    assert_eq!(findings(&report, "store.contract"), [("ok", "healthy")], "the stand-in model's contract: {report}");
    assert_eq!(findings(&report, "backup.age"), [("warn", "none")]);
    assert_eq!(findings(&report, "socket"), [("ok", "healthy")]);
    assert_eq!(findings(&report, "memory.topic"), [("ok", "healthy")]);
    assert_eq!(findings(&report, "outbox"), [("ok", "healthy")]);
    assert_eq!(report["summary"]["error"], 0, "{report}");

    assert_eq!(sandbox.run(&["stop", "--profile", "dev"]).status.code(), Some(0));
    daemon.wait_for_exit(Duration::from_secs(5)).await;
    let before = store_files(&sandbox.data_dir());
    let (output, report) = doctor(&sandbox);
    assert_eq!(output.status.code(), Some(0), "{report}");
    assert_eq!(findings(&report, "store.owner"), [("ok", "healthy")]);
    assert_eq!(findings(&report, "agents"), [("ok", "healthy")]);
    assert_eq!(store_files(&sandbox.data_dir()), before, "a stopped store gains no file and no byte");
}

#[tokio::test]
async fn doctor_names_native_memory_not_imported() {
    let sandbox = Sandbox::new();
    let projects = claude_code_memory(&sandbox, "-sandbox-app");
    let (_, report) = doctor(&sandbox);
    assert!(findings(&report, "native_memory").is_empty(), "no server registered, no finding: {report}");

    let servers = json!({ "mcpServers": { "clawg-dev": { "type": "stdio", "command": BIN, "args": ["mcp", "--profile", "dev"] } } });
    std::fs::write(sandbox.home.join(".claude.json"), servers.to_string()).expect(".claude.json");
    let (output, report) = doctor(&sandbox);
    assert_eq!(output.status.code(), Some(0), "an info finding does not fail: {report}");
    assert_eq!(findings(&report, "native_memory"), [("info", "not_imported")], "{report}");
    let finding = report["checks"].as_array().unwrap().iter().find(|f| f["check_id"] == "native_memory").unwrap();
    assert_eq!(finding["evidence"]["files"], 3, "{finding}");
    assert_eq!(finding["evidence"]["not_imported"], 3, "{finding}");
    assert_eq!(finding["evidence"]["dir"].as_str().map(PathBuf::from), Some(projects.clone()), "{finding}");
    let step = finding["safe_next_step"].as_str().expect("a step");
    assert!(step.starts_with("clawg import --from claude-code ") && step.ends_with(" --dry-run --profile dev"), "{step}");
    assert!(!stdout_of(&output).contains("Indent Makefiles"), "doctor reads no memory's text");

    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let import = sandbox.run(&["import", "--from", "claude-code", &projects.to_string_lossy(), "--profile", "dev"]);
    assert_eq!(import.status.code(), Some(0), "{}", stderr_of(&import));
    let (_, report) = doctor(&sandbox);
    assert_eq!(findings(&report, "native_memory"), [("ok", "healthy")], "{report}");

    std::fs::write(projects.join("-sandbox-app").join("memory").join("new.md"), "A memory written since.").expect("new file");
    let (_, report) = doctor(&sandbox);
    assert_eq!(findings(&report, "native_memory"), [("info", "not_imported")], "a new memory is named again: {report}");
}

#[tokio::test]
async fn preferences_set_and_unset_write_the_profiles_file() {
    let sandbox = Sandbox::new();
    let file = sandbox.data_dir().join("preferences.json");
    let shown = sandbox.run(&["preferences", "--profile", "dev"]);
    assert_eq!(
        (shown.status.code(), stdout_of(&shown).trim().replace("\r\n", "\n")),
        (Some(0), "no language preference: clawg uses English
review model: gpt-5.3-codex-high (the default)".to_string())
    );

    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    assert!(stdout_of(&set).starts_with("Idioma: español."), "{}", stdout_of(&set));
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("the file")).unwrap();
    assert_eq!(written, json!({ "version": 1, "language": "es" }));
    assert_eq!(
        stdout_of(&sandbox.run(&["preferences", "--profile", "dev"])).trim().replace("\r\n", "\n"),
        "idioma: español
modelo del revisor: gpt-5.3-codex-high (el de por defecto)"
    );

    let unset = sandbox.run(&["preferences", "unset", "language", "--profile", "dev"]);
    assert_eq!(unset.status.code(), Some(0), "{}", stderr_of(&unset));
    assert!(stdout_of(&unset).starts_with("No language preference: clawg uses English."), "{}", stdout_of(&unset));
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).expect("the file")).unwrap();
    assert_eq!(written, json!({ "version": 1 }));

    let bad = sandbox.run(&["preferences", "set", "language", "fr", "--profile", "dev"]);
    assert_ne!(bad.status.code(), Some(0), "an unknown language is a usage error");
}

#[tokio::test]
async fn doctor_names_a_broken_preferences_file() {
    let sandbox = Sandbox::new();
    let (_, report) = doctor(&sandbox);
    assert!(findings(&report, "preferences").is_empty(), "no file, no finding: {report}");

    std::fs::create_dir_all(sandbox.data_dir()).expect("data dir");
    std::fs::write(sandbox.data_dir().join("preferences.json"), r#"{"version":1,"language":"fr"}"#).expect("write");
    let (_, report) = doctor(&sandbox);
    assert_eq!(findings(&report, "preferences"), [("warn", "invalid")]);
    assert!(findings(&report, "protocol_block").is_empty(), "no preference to hold the block to: {report}");

    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_ne!(set.status.code(), Some(0), "an invalid file is never overwritten");
    std::fs::write(sandbox.data_dir().join("preferences.json"), r#"{"version":1,"language":"es"}"#).expect("write");
    let (_, report) = doctor(&sandbox);
    assert_eq!(findings(&report, "preferences"), [("ok", "healthy")]);
    assert_eq!(findings(&report, "protocol_block"), [("info", "not_installed")], "{report}");
}

#[tokio::test]
async fn doctor_marks_an_old_block_stale_without_a_preference() {
    let sandbox = Sandbox::new();
    let claude = sandbox.home.join(".claude");
    std::fs::create_dir_all(&claude).expect("claude dir");
    let md = claude.join("CLAUDE.md");

    std::fs::write(&md, "# Mine\n").expect("write");
    let (_, report) = doctor(&sandbox);
    assert!(findings(&report, "protocol_block").is_empty(), "no block and no preference: {report}");

    let old = "# Mine\n\n<!-- BEGIN CLAWG MEMORY PROTOCOL -->\nJudge each with `resolve_conflict`: `compatible` if both hold.\n<!-- END CLAWG MEMORY PROTOCOL -->\n";
    std::fs::write(&md, old).expect("write");
    let (_, report) = doctor(&sandbox);
    assert_eq!(findings(&report, "protocol_block"), [("warn", "stale")], "{report}");
    let finding = report["checks"].as_array().unwrap().iter().find(|f| f["check_id"] == "protocol_block").unwrap();
    assert_eq!(finding["safe_next_step"], "clawg setup claude-code --profile dev");
    assert_eq!(finding["evidence"]["written_by"], Value::Null);
    assert_eq!(finding["evidence"]["this_version"], env!("CARGO_PKG_VERSION"));

    let later = old.replace("<!-- BEGIN CLAWG MEMORY PROTOCOL -->\n", "<!-- BEGIN CLAWG MEMORY PROTOCOL -->\n<!-- clawg 99.0.0 -->\n");
    std::fs::write(&md, later).expect("write");
    let (_, report) = doctor(&sandbox);
    assert_eq!(findings(&report, "protocol_block"), [("info", "newer")], "{report}");

    // What `setup` writes is what `doctor` holds the block to, whichever variant was chosen.
    let empty = sandbox.home.join("empty-path");
    for choice in [&[][..], &["--protocol", "short"], &["--protocol", "lean"], &["--protocol", "off"], &["--protocol", "full"]] {
        std::fs::write(&md, old).expect("write");
        let out = sandbox
            .command(&[&["setup", "claude-code", "--profile", "dev"], choice].concat())
            .env("CLAUDE_CONFIG_DIR", &claude)
            .env("PATH", &empty)
            .output()
            .expect("run clawg setup");
        assert!(std::fs::read_to_string(&md).unwrap().contains(&format!("<!-- clawg {}", env!("CARGO_PKG_VERSION"))), "{}", stderr_of(&out));
        let (_, report) = doctor(&sandbox);
        assert_eq!(findings(&report, "protocol_block"), [("ok", "healthy")], "{choice:?}: {report}");
    }
}

/// Every finding but its message, so two reports of the same facts compare.
fn without_messages(report: &Value) -> Vec<Value> {
    let mut checks = report["checks"].as_array().expect("checks").clone();
    for finding in &mut checks {
        finding["message"] = Value::Null;
    }
    checks
}

#[tokio::test]
async fn doctor_speaks_the_preferred_language() {
    let sandbox = Sandbox::new();
    std::fs::create_dir_all(sandbox.data_dir()).expect("data dir");
    std::fs::write(sandbox.data_dir().join("preferences.json"), r#"{"version":1,"language":"en"}"#).expect("write");
    let (en_output, en) = doctor(&sandbox);
    std::fs::write(sandbox.data_dir().join("preferences.json"), r#"{"version":1,"language":"es"}"#).expect("write");
    let (es_output, es) = doctor(&sandbox);

    assert_eq!(es_output.status.code(), en_output.status.code());
    assert_eq!(without_messages(&es), without_messages(&en), "only the messages change");
    let message = |report: &Value, id: &str| {
        let checks = report["checks"].as_array().unwrap();
        checks.iter().find(|f| f["check_id"] == id).unwrap()["message"].as_str().unwrap().to_string()
    };
    assert_eq!(message(&en, "store.schema"), "there is no memory.db yet: the daemon creates it on its first start");
    assert_eq!(message(&es, "store.schema"), "todavía no hay memory.db: el daemon lo crea la primera vez que arranca");
    assert_eq!(message(&es, "preferences"), "las preferencias se pueden leer");
}

#[tokio::test]
async fn stop_speaks_the_preferred_language() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));

    let stopped = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(stopped.status.code(), Some(0), "{}", stderr_of(&stopped));
    assert!(stdout_of(&stopped).starts_with("se detuvo el daemon dev (pid "), "{}", stdout_of(&stopped));
    daemon.wait_for_exit(Duration::from_secs(5)).await;

    let again = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(again.status.code(), Some(1));
    assert!(
        stderr_of(&again).contains("clawg: no hay ningún daemon de clawg corriendo para el perfil dev"),
        "{}",
        stderr_of(&again)
    );

    std::fs::write(sandbox.data_dir().join("preferences.json"), "{ not json").expect("write");
    let broken = sandbox.run(&["stop", "--profile", "dev"]);
    assert_eq!(broken.status.code(), Some(1), "a broken file changes no exit code");
    assert!(stderr_of(&broken).contains("clawg: no clawg daemon is running for profile dev"), "{}", stderr_of(&broken));
}

#[tokio::test]
async fn doctor_prints_no_row_content() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    for content in ["the quartz heron config lives in a.toml", "the quartz heron config lives in b.toml"] {
        let (status, body) = daemon
            .post("/v1/memories", json!({ "content": content, "agent_id": "smoke", "topic_key": "heron/config" }))
            .await;
        assert_eq!(status, 201, "{body}");
    }
    assert_eq!(sandbox.run(&["stop", "--profile", "dev"]).status.code(), Some(0));
    daemon.wait_for_exit(Duration::from_secs(5)).await;
    // Two live versions of one topic, which no clawg writes on its own.
    let c = rusqlite::Connection::open(sandbox.data_dir().join("memory.db")).expect("open the store");
    let revived = c
        .execute("UPDATE memory SET status = 'active', superseded_by = NULL, supersede_cause = NULL WHERE status = 'superseded'", [])
        .expect("revive the replaced version");
    assert_eq!(revived, 1);
    drop(c);

    let (output, report) = doctor(&sandbox);
    assert_eq!(output.status.code(), Some(0), "{report}");
    assert_eq!(findings(&report, "memory.topic"), [("warn", "several_live_saves")]);
    let topic = report["checks"].as_array().unwrap().iter().find(|f| f["check_id"] == "memory.topic").unwrap();
    assert_eq!(topic["evidence"]["saves"].as_array().map(Vec::len), Some(2), "{topic}");
    let printed = stdout_of(&output);
    for text in ["quartz heron", "a.toml", "b.toml", "heron/config"] {
        assert!(!printed.contains(text), "doctor printed {text:?}: {printed}");
    }
}

// ── Cleanup ────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_test_that_fails_midway_leaves_no_daemon_holding_the_store() {
    let sandbox = Sandbox::new();
    let home = sandbox.home.clone();
    let failed = tokio::spawn(async move {
        let _daemon = Sandbox::at(&home).serve().await;
        panic!("a test failing while its daemon runs");
    })
    .await;
    assert!(failed.is_err_and(|e| e.is_panic()));

    // Only a daemon that is gone has let go of the store lock.
    let daemon = sandbox.serve().await;
    assert!(daemon.exit_status().is_none());
}

// ── Bytes after the executable ─────────────────────────────────────────────

/// A copy of the test binary with `0x00 CLAWG-TEST-STAMP <json>` after its
/// image, which only a `testing` build reads.
fn stamped_copy(dir: &Path, json: &str) -> PathBuf {
    let copy = dir.join(format!("clawg-copy{}", std::env::consts::EXE_SUFFIX));
    write_executable(&copy, &stamped_bytes(json));
    copy
}

/// The test binary with `0x00 CLAWG-TEST-STAMP <json>` after its image.
fn stamped_bytes(json: &str) -> Vec<u8> {
    let mut bytes = std::fs::read(BIN).expect("read the test binary");
    bytes.push(0);
    bytes.extend_from_slice(format!("CLAWG-TEST-STAMP {json}").as_bytes());
    bytes
}

/// Runs a copy of the binary this process wrote. While the copy was open for
/// writing, a child another test forked meanwhile inherited that descriptor
/// and holds it until it execs, and running the copy in that moment fails
/// with "text file busy", so the run is tried again.
trait RunCopy {
    fn spawn_copy(&mut self) -> std::io::Result<Child>;
    fn output_copy(&mut self) -> std::io::Result<Output>;
}

impl RunCopy for Command {
    fn spawn_copy(&mut self) -> std::io::Result<Child> {
        retry_while_busy(|| self.spawn())
    }

    fn output_copy(&mut self) -> std::io::Result<Output> {
        retry_while_busy(|| self.output())
    }
}

fn retry_while_busy<T>(mut run: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 0..50 {
        match run() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => std::thread::sleep(Duration::from_millis(20)),
            done => return done,
        }
    }
    run()
}

fn write_executable(path: &Path, bytes: &[u8]) {
    std::fs::write(path, bytes).expect("write the copy");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
}

fn run_binary(sandbox: &Sandbox, bin: &Path, args: &[&str]) -> Output {
    Command::new(bin)
        .args(args)
        .env("CLAWG_TEST_HOME", &sandbox.home)
        .env_remove("CLAWG_PROFILE")
        .envs(socket_only())
        .current_dir(&sandbox.home)
        .stdin(Stdio::null())
        .output_copy()
        .expect("run clawg")
}

#[tokio::test]
async fn trailing_bytes_after_the_executable_image_do_not_change_execution() {
    let sandbox = Sandbox::new();
    let copy = stamped_copy(&sandbox.home, "{}");

    for args in [&["--version"][..], &["status", "--profile", "dev"][..]] {
        let original = run_binary(&sandbox, Path::new(BIN), args);
        let stamped = run_binary(&sandbox, &copy, args);
        assert_eq!(original.status.code(), stamped.status.code(), "{args:?}: {}", stderr_of(&stamped));
        assert_eq!(original.stdout, stamped.stdout, "{args:?}");
        assert_eq!(original.stderr, stamped.stderr, "{args:?}");
    }
}

#[tokio::test]
async fn a_test_build_reads_its_version_from_the_stamp() {
    let sandbox = Sandbox::new();
    let copy = stamped_copy(&sandbox.home, r#"{"version":"0.0.1"}"#);

    let out = run_binary(&sandbox, &copy, &["--version"]);

    assert_eq!(stdout_of(&out).trim(), "clawg 0.0.1", "{}", stderr_of(&out));
    let unstamped = run_binary(&sandbox, Path::new(BIN), &["--version"]);
    assert_eq!(stdout_of(&unstamped).trim(), format!("clawg {}", env!("CARGO_PKG_VERSION")));
}

// ── update --check ─────────────────────────────────────────────────────────

/// The target the stamped copies claim to be distributed for.
const STAMPED_TARGET: &str = if cfg!(windows) {
    "x86_64-pc-windows-msvc"
} else if cfg!(target_os = "macos") {
    "aarch64-apple-darwin"
} else {
    "x86_64-unknown-linux-gnu"
};

/// A release server on an ephemeral port that answers the listing with
/// `releases` and counts the requests it gets.
struct ReleaseServer {
    base: String,
    hits: Arc<std::sync::atomic::AtomicUsize>,
}

impl ReleaseServer {
    async fn start(releases: Value) -> Self {
        Self::serving(releases, std::collections::HashMap::new()).await
    }

    /// Also serves `files`, by name, as the downloads of any release tag.
    async fn serving(releases: Value, files: std::collections::HashMap<String, Vec<u8>>) -> Self {
        use axum::extract::{Path as UrlPath, State};
        use axum::http::StatusCode;
        use axum::routing::get;
        let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = hits.clone();
        let app = axum::Router::new()
            .route(
                "/repos/MarcossIC/claw-garden/releases",
                get(move || {
                    counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let body = releases.to_string();
                    async move { ([("content-type", "application/json")], body) }
                }),
            )
            .route(
                "/MarcossIC/claw-garden/releases/download/{tag}/{name}",
                get(
                    |State(files): State<Arc<std::collections::HashMap<String, Vec<u8>>>>,
                     UrlPath((_tag, name)): UrlPath<(String, String)>| async move {
                        match files.get(&name) {
                            Some(bytes) => Ok(bytes.clone()),
                            None => Err(StatusCode::NOT_FOUND),
                        }
                    },
                ),
            )
            .with_state(Arc::new(files));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        Self { base, hits }
    }

    /// An address nothing listens on.
    async fn down() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        format!("http://{}", listener.local_addr().expect("addr"))
    }

    fn hits(&self) -> usize {
        self.hits.load(std::sync::atomic::Ordering::SeqCst)
    }
}

fn listing(tags: &[&str]) -> Value {
    Value::Array(
        tags.iter()
            .map(|tag| json!({ "tag_name": tag, "draft": false, "prerelease": false, "assets": [] }))
            .collect(),
    )
}

fn update(sandbox: &Sandbox, bin: &Path, server: &str, args: &[&str]) -> Output {
    Command::new(bin)
        .arg("update")
        .args(args)
        .env("CLAWG_TEST_HOME", &sandbox.home)
        .env("CLAWG_TEST_RELEASE_URL", server)
        .env_remove("CLAWG_PROFILE")
        .envs(socket_only())
        .current_dir(&sandbox.home)
        .stdin(Stdio::null())
        .output_copy()
        .expect("run clawg update")
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn update_check_reports_a_newer_version_and_an_up_to_date_one() {
    let sandbox = Sandbox::new();
    let installed = stamped_copy(
        &sandbox.home,
        &format!(r#"{{"version":"0.18.0","dist_target":"{STAMPED_TARGET}"}}"#),
    );
    let before = std::fs::read(&installed).expect("read the installed binary");

    let newer = ReleaseServer::start(listing(&["v0.18.0", "v0.19.0"])).await;
    let out = update(&sandbox, &installed, &newer.base, &["--check"]);
    assert_eq!(out.status.code(), Some(100), "{}", stderr_of(&out));
    assert!(stdout_of(&out).contains("0.19.0"), "{}", stdout_of(&out));
    assert_eq!(newer.hits(), 1);

    let same = ReleaseServer::start(listing(&["v0.18.0", "v0.17.0"])).await;
    let out = update(&sandbox, &installed, &same.base, &["--check"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(stdout_of(&out).contains("up to date"), "{}", stdout_of(&out));

    let out = update(&sandbox, &installed, &ReleaseServer::down().await, &["--check"]);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_of(&out));
    assert!(!stderr_of(&out).is_empty());

    assert_eq!(std::fs::read(&installed).expect("read again"), before, "--check changes nothing");
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn update_refuses_a_binary_without_a_stamp() {
    let sandbox = Sandbox::new();
    let server = ReleaseServer::start(listing(&["v99.0.0"])).await;

    for args in [&["--check"][..], &[][..]] {
        let out = update(&sandbox, Path::new(BIN), &server.base, args);
        assert_eq!(out.status.code(), Some(1), "{}", stdout_of(&out));
        assert!(stderr_of(&out).contains("built locally"), "{}", stderr_of(&out));
    }
    assert_eq!(server.hits(), 0, "a refused binary asks nothing");
}

// ── update ─────────────────────────────────────────────────────────────────

/// A release whose files are signed on the spot, with the public key that
/// verifies them.
struct SignedRelease {
    listing: Value,
    files: std::collections::HashMap<String, Vec<u8>>,
    /// The text of the `.pub` file.
    public: String,
    /// What the release's executable holds.
    binary: Vec<u8>,
}

fn stamp_json(version: &str, extra: &str) -> String {
    format!(r#"{{"version":"{version}","dist_target":"{STAMPED_TARGET}"{extra}}}"#)
}

/// A release `version` whose executable is the test binary stamped as that
/// version, with `extra` fields (`,"migrations_up_to":7`) in its stamp.
fn signed_release(version: &str, extra: &str) -> SignedRelease {
    use sha2::{Digest, Sha256};
    let asset = format!("clawg-{STAMPED_TARGET}{}", if cfg!(windows) { ".exe" } else { "" });
    let binary = stamped_bytes(&stamp_json(version, extra));
    let hash: String = Sha256::digest(&binary).iter().map(|b| format!("{b:02x}")).collect();
    let sums = format!("{hash}  {asset}\n");
    let pair = minisign::KeyPair::generate_unencrypted_keypair().expect("key pair");
    let public = pair.pk.to_box().expect("public key").into_string();
    let signature = minisign::sign(
        None,
        &pair.sk,
        std::io::Cursor::new(sums.as_bytes()),
        Some(&format!("clawg v{version} SHA256SUMS")),
        None,
    )
    .expect("sign")
    .into_string();
    let listing = json!([{
        "tag_name": format!("v{version}"),
        "draft": false,
        "prerelease": false,
        "assets": [{ "name": asset }, { "name": "SHA256SUMS" }, { "name": "SHA256SUMS.minisig" }],
    }]);
    let files = std::collections::HashMap::from([
        (asset, binary.clone()),
        ("SHA256SUMS".to_string(), sums.into_bytes()),
        ("SHA256SUMS.minisig".to_string(), signature.into_bytes()),
    ]);
    SignedRelease { listing, files, public, binary }
}

/// Where the installed copy lives, as an installer would leave it.
fn install(sandbox: &Sandbox, stamp: &str) -> PathBuf {
    let dir = sandbox.home.join("bin");
    std::fs::create_dir_all(&dir).expect("bin dir");
    let installed = dir.join(format!("clawg{}", std::env::consts::EXE_SUFFIX));
    write_executable(&installed, &stamped_bytes(stamp));
    installed
}

/// `clawg update`, from `installed`, against `server`, trusting `public`.
fn update_from(sandbox: &Sandbox, installed: &Path, server: &str, public: &str) -> Output {
    Command::new(installed)
        .arg("update")
        .env("CLAWG_TEST_HOME", &sandbox.home)
        .env("CLAWG_TEST_EMBEDDER", "fake")
        .env("CLAWG_TEST_RELEASE_URL", server)
        .env("CLAWG_TEST_RELEASE_KEYS", json!([public]).to_string())
        .env_remove("CLAWG_PROFILE")
        .envs(socket_only())
        .current_dir(&sandbox.home)
        .stdin(Stdio::null())
        .output_copy()
        .expect("run clawg update")
}

/// Stops, when it drops, whatever daemon the profile has: the one `update`
/// starts is not a child of the test.
struct StopOnDrop {
    home: PathBuf,
}

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        let _ = Command::new(BIN)
            .args(["stop", "--profile", "dev"])
            .env("CLAWG_TEST_HOME", &self.home)
            .env_remove("CLAWG_PROFILE")
            .stdin(Stdio::null())
            .output();
    }
}

/// `/health` of the daemon the data directory names.
async fn published_health(data_dir: &Path) -> Value {
    let client = DaemonClient::from_data_dir(data_dir).expect("a way in");
    let answer = client.send(health_call()).await.expect("health");
    serde_json::from_slice(&answer.body).expect("health json")
}

/// The files beside the installed binary whose name starts with `prefix`.
fn beside(installed: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(installed.parent().expect("dir"))
        .expect("read the install dir")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(prefix)))
        .collect();
    found.sort();
    found
}

/// The newest migration this build of clawg knows.
fn last_migration() -> i32 {
    clawg_core::memory::backup::known_migrations()
        .iter()
        .map(|m| m.version)
        .max()
        .expect("the binary has migrations")
}

/// What the daemon the data directory names answers to `method` on `path`.
async fn published_send(data_dir: &Path, method: reqwest::Method, path: &str) -> String {
    let client = DaemonClient::from_data_dir(data_dir).expect("a way in");
    let answer = client.send(Call::new(method, path)).await.expect("request");
    assert!(answer.status.is_success(), "{path}: {}", answer.status);
    String::from_utf8(answer.body).expect("body")
}

async fn published_get(data_dir: &Path, path: &str) -> String {
    published_send(data_dir, reqwest::Method::GET, path).await
}

async fn published_delete(data_dir: &Path, path: &str) -> Value {
    serde_json::from_str(&published_send(data_dir, reqwest::Method::DELETE, path).await).expect("delete json")
}

const SEEDED: [&str; 2] = [
    "the lighthouse keeper logs every ship that passes",
    "the harbour master closes the gate at midnight",
];

/// A daemon of the installed copy with `SEEDED` saved through it.
async fn seeded_store(sandbox: &Sandbox) -> (PathBuf, Daemon) {
    let installed = install(sandbox, &stamp_json("0.18.0", ""));
    let old = sandbox.serve_binary(&installed, "fake").await;
    old.wait_until_ready().await;
    for text in SEEDED {
        let (status, body) = old.post("/v1/memories", json!({ "content": text, "agent_id": "smoke" })).await;
        assert_eq!(status, 201, "{body}");
    }
    old.wait_until_ingested().await;
    (installed, old)
}

/// The schema the installed binary of a store with a pending migration is
/// frozen at. Fixed, not "the last one minus one": the rows are inserted by
/// SQL against this schema, so a later migration only adds one more pending.
const OLD_SCHEMA: i32 = 15;

/// A daemon of an installed copy frozen at `schema`, over a store `seed`
/// wrote into while no daemon held it.
async fn store_at(sandbox: &Sandbox, schema: i32, seed: impl FnOnce(&rusqlite::Connection)) -> (PathBuf, Daemon) {
    let installed = install(sandbox, &stamp_json("0.18.0", &format!(r#","migrations_up_to":{schema}"#)));
    // The first start only creates the store at that schema.
    let first = sandbox.serve_binary(&installed, "fake").await;
    let stopped = sandbox.command_of(&installed, &["stop", "--profile", "dev"]).output_copy().expect("run clawg stop");
    assert!(stopped.status.success(), "{}", stderr_of(&stopped));
    first.wait_for_exit(Duration::from_secs(10)).await;

    let db = rusqlite::Connection::open(sandbox.data_dir().join("memory.db")).expect("open the store");
    seed(&db);
    drop(db);
    (installed.clone(), sandbox.serve_binary(&installed, "fake").await)
}

/// A daemon of an installed copy frozen at [`OLD_SCHEMA`], over a store with
/// `SEEDED` in it.
async fn store_behind(sandbox: &Sandbox) -> (PathBuf, Daemon) {
    store_at(sandbox, OLD_SCHEMA, |db| {
        for text in SEEDED {
            db.execute(
                "INSERT INTO memory (agent_id, content, created_at, last_modified_at, last_accessed_at) \
                 VALUES ('smoke', ?1, 0, 0, 0)",
                [text],
            )
            .expect("seed a row");
        }
    })
    .await
}

/// The last schema before `supersede_cause`. A store at it holds revisions
/// and verdicts with no cause recorded, and the migration has to tell them
/// apart by what they left in `topic_key` and `memory_conflict`.
const UNCAUSED_SCHEMA: i32 = 16;

type Row = (i64, String, String, Option<i64>, Option<String>, bool);
type Seed = (i64, &'static str, &'static str, Option<i64>, Option<&'static str>, bool);

/// `(id, content, status, superseded_by, topic_key, deleted)`. 2 revised 1;
/// 4 revised 3 until a verdict undid it; 6 won a verdict over 5; 8 revised 7
/// and was deleted.
const UNCAUSED_ROWS: [Seed; 8] = [
    (1, "storage engine is SQLite", "superseded", Some(2), Some("storage/engine"), false),
    (2, "storage engine moved to Postgres", "active", None, Some("storage/engine"), false),
    (3, "the daemon listens on port 27380", "active", None, Some("api/port"), false),
    (4, "the daemon listens on port 27390", "superseded", Some(3), Some("api/port"), false),
    (5, "backups are written weekly", "superseded", Some(6), None, false),
    (6, "backups are written every night", "active", None, None, false),
    (7, "logs rotate at 10 MB", "superseded", Some(8), Some("logs/rotation"), false),
    (8, "logs rotate at 50 MB", "active", None, Some("logs/rotation"), true),
];

fn seed_uncaused(db: &rusqlite::Connection) {
    for (id, content, status, by, key, deleted) in UNCAUSED_ROWS {
        db.execute(
            "INSERT INTO memory (id, agent_id, content, status, superseded_by, topic_key, deleted_at, \
             created_at, last_modified_at, last_accessed_at) \
             VALUES (?1, 'smoke', ?2, ?3, ?4, ?5, ?6, ?1, ?1, ?1)",
            rusqlite::params![id, content, status, by, key, deleted.then_some(100)],
        )
        .expect("seed a row");
    }
    db.execute_batch(
        "INSERT INTO memory_conflict (new_id, old_id, distance, state, verdict, created_at, judged_at) \
         VALUES (4, 3, NULL, 'judged', 'supersedes', 4, 4), (6, 5, 0.2, 'judged', 'supersedes', 6, 6);",
    )
    .expect("seed the verdicts");
}

/// The rows of the store at `path`, as [`UNCAUSED_ROWS`] lists them.
fn rows_in(path: &Path) -> Vec<Row> {
    let db = rusqlite::Connection::open(path).expect("open the store");
    db.prepare(
        "SELECT id, content, status, superseded_by, topic_key, deleted_at IS NOT NULL FROM memory ORDER BY id",
    )
    .and_then(|mut q| {
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
            .and_then(Iterator::collect)
    })
    .expect("read the rows")
}

/// The `pre-migration` snapshots in the data directory.
fn pre_migrations(data_dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(data_dir.join("backups"))
        .map(|rd| rd.map(|e| e.expect("entry").path()).collect())
        .unwrap_or_default();
    found.retain(|p| {
        let name = p.file_name().expect("name").to_string_lossy().into_owned();
        clawg_core::memory::backup::parse_snapshot_name(&name) == Some(clawg_core::memory::backup::Reason::PreMigration)
    });
    found.sort();
    found
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_over_a_pending_migration_leaves_a_pre_migration_snapshot_and_the_data() {
    let sandbox = Sandbox::new();
    let (installed, old) = store_behind(&sandbox).await;
    let release = signed_release("0.19.0", "");
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(0), "{}\n{}", stdout_of(&out), stderr_of(&out));
    old.wait_for_exit(Duration::from_secs(10)).await;
    let health = published_health(&sandbox.data_dir()).await;
    assert_eq!(health["version"], "0.19.0", "{health}");

    let snapshots = pre_migrations(&sandbox.data_dir());
    assert_eq!(snapshots.len(), 1, "{snapshots:?}");
    let report = stdout_of(&out);
    assert!(report.contains(&snapshots[0].display().to_string()), "the snapshot is named: {report}");
    let before = rusqlite::Connection::open(&snapshots[0]).expect("open the snapshot");
    let version: i32 = before
        .query_row("SELECT max(version) FROM refinery_schema_history", [], |r| r.get(0))
        .expect("snapshot schema");
    assert_eq!(version, OLD_SCHEMA, "the snapshot is the store as the old binary left it");

    let rows = published_get(&sandbox.data_dir(), "/v1/memories?limit=100").await;
    for text in SEEDED {
        assert!(rows.contains(text), "{text:?} survived the migration: {rows}");
    }
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_over_a_store_without_supersede_causes_keeps_its_rows_and_tells_revisions_from_verdicts() {
    let sandbox = Sandbox::new();
    let (installed, old) = store_at(&sandbox, UNCAUSED_SCHEMA, seed_uncaused).await;
    let release = signed_release("0.19.0", "");
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(0), "{}\n{}", stdout_of(&out), stderr_of(&out));
    old.wait_for_exit(Duration::from_secs(10)).await;
    let health = published_health(&sandbox.data_dir()).await;
    assert_eq!(health["version"], "0.19.0", "{health}");

    let seeded: Vec<Row> = UNCAUSED_ROWS
        .iter()
        .map(|&(id, content, status, by, key, deleted)| {
            (id, content.to_string(), status.to_string(), by, key.map(str::to_string), deleted)
        })
        .collect();
    let snapshots = pre_migrations(&sandbox.data_dir());
    assert_eq!(snapshots.len(), 1, "{snapshots:?}");
    let version: i32 = rusqlite::Connection::open(&snapshots[0])
        .and_then(|db| db.query_row("SELECT max(version) FROM refinery_schema_history", [], |r| r.get(0)))
        .expect("snapshot schema");
    assert_eq!(version, UNCAUSED_SCHEMA, "the snapshot is the store as the old binary left it");
    assert_eq!(rows_in(&snapshots[0]), seeded, "the snapshot holds every row");

    let store = sandbox.data_dir().join("memory.db");
    assert_eq!(rows_in(&store), seeded, "the migration changed no row");
    let added: Vec<(Option<String>, Option<i64>)> = rusqlite::Connection::open(&store)
        .expect("open the store")
        .prepare("SELECT supersede_cause, revived_from FROM memory ORDER BY id")
        .and_then(|mut q| q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).and_then(Iterator::collect))
        .expect("read the causes");
    let causes: Vec<Option<&str>> = added.iter().map(|(cause, _)| cause.as_deref()).collect();
    assert_eq!(
        causes,
        [Some("revision"), None, None, Some("verdict"), Some("verdict"), None, Some("revision"), None]
    );
    assert!(added.iter().all(|(_, from)| from.is_none()), "{added:?}");

    let revised = published_delete(&sandbox.data_dir(), "/v1/memories/memory/2").await;
    assert_eq!(revised["revived"][0]["id"], 1, "the version before is current again: {revised}");
    assert!(revised.get("hidden").is_none(), "{revised}");
    let undone = published_delete(&sandbox.data_dir(), "/v1/memories/memory/3").await;
    assert!(undone.get("revived").is_none(), "a revision a verdict undid stays replaced: {undone}");
    assert_eq!(undone["hidden"], json!([4]), "{undone}");
    let judged = published_delete(&sandbox.data_dir(), "/v1/memories/memory/6").await;
    assert_eq!(judged["hidden"], json!([5]), "{judged}");
}

/// The last schema with `episodic_trajectory` and `procedural_skill`.
const LEGACY_KINDS_SCHEMA: i32 = 31;

/// A memory, four trajectories (one replaced by another, one deleted) and
/// two skills, one disputing the other, as a version that still wrote them
/// left them.
fn seed_legacy_kinds(db: &rusqlite::Connection) {
    db.execute_batch(
        "INSERT INTO memory (id, agent_id, content, created_at, last_modified_at, last_accessed_at)
           VALUES (1, 'smoke', 'the release notes live in CHANGELOG.md', 1, 1, 1);
         INSERT INTO episodic_trajectory (id, agent_id, session_id, task, tool_calls, resolution, success_score, created_at,
           last_modified_at, last_accessed_at, status, superseded_by, deleted_at) VALUES
           (1, 'smoke', 's-1', 'clean the build cache', '[\"rm\"]', 'cargo clean', 1.0, 2, 2, 2, 'active', NULL, NULL),
           (2, 'smoke', 's-2', 'run the suite', '[\"test\"]', NULL, 0.0, 3, 3, 3, 'superseded', 3, NULL),
           (3, 'smoke', 's-3', 'run the suite', '[\"test\"]', 'it passed', 1.0, 4, 4, 4, 'active', NULL, NULL),
           (4, 'smoke', 's-4', 'rotate the logs', '[]', NULL, 0.0, 5, 5, 5, 'active', NULL, 9);
         INSERT INTO procedural_skill (id, agent_id, skill_name, trigger, tool_sequence, success_count, promoted_at,
           source_trajectory_ids, created_at, last_modified_at, last_accessed_at, status, dispute_count, disputed_against,
           last_disputed_at) VALUES
           (1, 'smoke', 'run-the-suite', 'before a commit', '[\"test\"]', 2, 6, '[2,3]', 6, 6, 6, 'disputed', 1, '[2]', 8),
           (2, 'smoke', 'run-the-fast-suite', 'before a push', '[\"test\"]', 1, 7, '[3]', 7, 7, 7, 'active', 0, NULL, NULL);",
    )
    .expect("seed the rows of both tables");
}

#[tokio::test]
async fn doctor_passes_over_a_store_whose_trajectories_and_skills_moved() {
    let sandbox = Sandbox::new();
    let (installed, old) = store_at(&sandbox, LEGACY_KINDS_SCHEMA, seed_legacy_kinds).await;
    old.wait_until_ready().await;
    let stopped = sandbox.command_of(&installed, &["stop", "--profile", "dev"]).output_copy().expect("run clawg stop");
    assert!(stopped.status.success(), "{}", stderr_of(&stopped));
    old.wait_for_exit(Duration::from_secs(10)).await;

    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let (status, listed) = daemon.get("/v1/memories?limit=100").await;
    assert_eq!(sandbox.run(&["stop", "--profile", "dev"]).status.code(), Some(0));
    daemon.wait_for_exit(Duration::from_secs(10)).await;

    assert_eq!(status, 200, "{listed}");
    let firsts: Vec<&str> = listed["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|r| r["summary"].as_str().expect("summary").lines().next().unwrap_or_default())
        .collect();
    assert_eq!(
        firsts,
        ["run-the-fast-suite", "run-the-suite", "run the suite", "run the suite", "clean the build cache", "the release notes live in CHANGELOG.md"],
        "every live row is a memory, newest first: {listed}"
    );
    let (output, report) = doctor(&sandbox);
    assert_eq!(output.status.code(), Some(0), "{report}");
    let store = |f: &&Value| f["check_id"].as_str().is_some_and(|id| id.starts_with("store.") || id.starts_with("memory."));
    let raised: Vec<&Value> = report["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .filter(store)
        .filter(|f| matches!(f["severity"].as_str(), Some("warn" | "error")))
        .collect();
    assert!(raised.is_empty(), "{raised:?}");
    assert_eq!(findings(&report, "store.schema"), [("ok", "healthy")], "{report}");
    assert_eq!(report["summary"]["error"], 0, "{report}");
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_binary_that_migrated_and_failed_gets_its_pre_migration_restored() {
    let sandbox = Sandbox::new();
    let (installed, old) = store_behind(&sandbox).await;
    let original = std::fs::read(&installed).expect("read the installed binary");
    let release = signed_release("0.19.0", r#","serve_fault":"after_open""#);
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(1), "{}\n{}", stdout_of(&out), stderr_of(&out));
    let report = stderr_of(&out);
    assert!(report.contains("starting the new daemon"), "{report}");
    assert!(report.contains("Everything was put back: clawg 0.18.0 is installed"), "{report}");
    let snapshots = pre_migrations(&sandbox.data_dir());
    assert_eq!(snapshots.len(), 1, "{snapshots:?}");
    assert!(report.contains(&format!("The store was restored from {}", snapshots[0].display())), "{report}");
    assert!(report.contains("What the new daemon had migrated is kept at"), "{report}");
    assert!(report.contains("Its daemon is running again"), "{report}");
    assert_eq!(std::fs::read(&installed).expect("read the installed binary"), original);
    assert!(beside(&installed, "clawg.new-").is_empty(), "the staged file is gone");

    old.wait_for_exit(Duration::from_secs(10)).await;
    let health = published_health(&sandbox.data_dir()).await;
    assert_eq!(health["version"], "0.18.0", "the old binary's daemon answers: {health}");
    let kept: Vec<PathBuf> = std::fs::read_dir(sandbox.data_dir().join("backups"))
        .expect("backups")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.to_string_lossy().ends_with("-pre-restore.db"))
        .collect();
    assert_eq!(kept.len(), 1, "the migrated store is kept: {kept:?}");
    let migrated = rusqlite::Connection::open(&kept[0]).expect("open the kept store");
    let version: i32 = migrated
        .query_row("SELECT max(version) FROM refinery_schema_history", [], |r| r.get(0))
        .expect("kept schema");
    assert_eq!(version, last_migration(), "the kept store is the one the new daemon migrated");
    // Read from the file: a daemon frozen at an old schema runs the current
    // queries, which name columns that schema lacks, so its list is a 500.
    let restored = rusqlite::Connection::open(sandbox.data_dir().join("memory.db")).expect("open the store");
    let version: i32 = restored
        .query_row("SELECT max(version) FROM refinery_schema_history", [], |r| r.get(0))
        .expect("store schema");
    assert_eq!(version, OLD_SCHEMA, "the store is the one from before the migration");
    let rows: Vec<String> = restored
        .prepare("SELECT content FROM memory ORDER BY id")
        .and_then(|mut q| q.query_map([], |r| r.get(0)).and_then(Iterator::collect))
        .expect("read the rows");
    assert_eq!(rows, SEEDED, "the seeded rows are back");
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_whose_candidate_refuses_the_store_leaves_the_old_binary_and_its_daemon() {
    let sandbox = Sandbox::new();
    // The installed binary knows every migration and has migrated the store;
    // the candidate knows one less, as an older release would.
    let (installed, old) = seeded_store(&sandbox).await;
    let original = std::fs::read(&installed).expect("read the installed binary");
    let behind = format!(r#","migrations_up_to":{}"#, last_migration() - 1);
    let release = signed_release("0.19.0", &behind);
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };
    let backups_before = std::fs::read_dir(sandbox.data_dir().join("backups")).map(|rd| rd.count()).unwrap_or(0);

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(1), "{}
{}", stdout_of(&out), stderr_of(&out));
    let report = stderr_of(&out);
    assert!(report.contains("newer than the"), "the refusal is named: {report}");
    assert!(report.contains("Everything was put back: clawg 0.18.0 is installed"), "{report}");
    assert!(report.contains("Its daemon is running again"), "{report}");
    assert_eq!(std::fs::read(&installed).expect("read the installed binary"), original);
    assert!(beside(&installed, "clawg.new-").is_empty(), "the staged file is gone");

    old.wait_for_exit(Duration::from_secs(10)).await;
    let health = published_health(&sandbox.data_dir()).await;
    assert_eq!(health["version"], "0.18.0", "{health}");
    let backups_after = std::fs::read_dir(sandbox.data_dir().join("backups")).map(|rd| rd.count()).unwrap_or(0);
    assert_eq!(backups_after, backups_before, "the refused store was not snapshotted or touched");
    let rows = published_get(&sandbox.data_dir(), "/v1/memories?limit=100").await;
    for text in SEEDED {
        assert!(rows.contains(text), "{text:?} is still there: {rows}");
    }
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_binary_that_does_not_start_brings_the_old_one_and_its_daemon_back() {
    let sandbox = Sandbox::new();
    let installed = install(&sandbox, &stamp_json("0.18.0", ""));
    let original = std::fs::read(&installed).expect("read the installed binary");
    let old = sandbox.serve_binary(&installed, "fake").await;
    let release = signed_release("0.19.0", r#","serve_fault":"before_open""#);
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(1), "{}\n{}", stdout_of(&out), stderr_of(&out));
    let report = stderr_of(&out);
    assert!(report.contains("starting the new daemon"), "{report}");
    assert!(report.contains("Everything was put back: clawg 0.18.0 is installed"), "{report}");
    assert!(report.contains("Its daemon is running again"), "{report}");
    assert_eq!(std::fs::read(&installed).expect("read the installed binary"), original);
    assert!(beside(&installed, "clawg.new-").is_empty(), "the staged file is gone");
    assert!(beside(&installed, &format!("clawg{}.old-", std::env::consts::EXE_SUFFIX)).is_empty());

    old.wait_for_exit(Duration::from_secs(10)).await;
    let health = published_health(&sandbox.data_dir()).await;
    assert_eq!(health["version"], "0.18.0", "the old binary's daemon answers: {health}");
    assert_ne!(health["pid"].as_u64(), Some(u64::from(old.pid)), "started again, not the one that was stopped");
}

// The daemon runs from another copy than the one that updates, as after a
// file replaced under a running daemon: it reports a version the installed
// binary does not have, and the one brought back must be waited for by the
// installed binary's own version.
// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn a_stale_daemon_is_brought_back_by_the_installed_binary_when_the_new_one_does_not_start() {
    let sandbox = Sandbox::new();
    let installed = install(&sandbox, &stamp_json("0.18.0", ""));
    let original = std::fs::read(&installed).expect("read the installed binary");
    let other = sandbox.home.join("other").join(installed.file_name().expect("name"));
    std::fs::create_dir_all(other.parent().expect("dir")).expect("other dir");
    write_executable(&other, &stamped_bytes(&stamp_json("0.17.0", "")));
    let old = sandbox.serve_binary(&other, "fake").await;
    let release = signed_release("0.19.0", r#","serve_fault":"before_open""#);
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    // The wait for a daemon of the wrong version lasts ten minutes, so the
    // update is given a deadline instead of being waited on.
    let (out_log, err_log) = (sandbox.log("update-out"), sandbox.log("update-err"));
    let mut update = Command::new(&installed)
        .arg("update")
        .env("CLAWG_TEST_HOME", &sandbox.home)
        .env("CLAWG_TEST_EMBEDDER", "fake")
        .env("CLAWG_TEST_RELEASE_URL", &server.base)
        .env("CLAWG_TEST_RELEASE_KEYS", json!([release.public]).to_string())
        .env_remove("CLAWG_PROFILE")
        .envs(socket_only())
        .current_dir(&sandbox.home)
        .stdin(Stdio::null())
        .stdout(File::create(&out_log).expect("log file"))
        .stderr(File::create(&err_log).expect("log file"))
        .spawn_copy()
        .expect("run clawg update");
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    let status = loop {
        if let Some(status) = update.try_wait().expect("wait for the update") {
            break status;
        }
        if std::time::Instant::now() > deadline {
            let _ = update.kill();
            let _ = update.wait();
            panic!(
                "the update did not finish in 120 s\n{}",
                std::fs::read_to_string(&err_log).unwrap_or_default()
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };

    let report = std::fs::read_to_string(&err_log).expect("update stderr");
    assert_eq!(status.code(), Some(1), "{}\n{report}", std::fs::read_to_string(&out_log).unwrap_or_default());
    assert!(report.contains("Everything was put back: clawg 0.18.0 is installed"), "{report}");
    assert!(report.contains("Its daemon is running again"), "{report}");
    assert_eq!(std::fs::read(&installed).expect("read the installed binary"), original);

    old.wait_for_exit(Duration::from_secs(10)).await;
    let health = published_health(&sandbox.data_dir()).await;
    assert_eq!(health["version"], "0.18.0", "the installed binary's daemon answers: {health}");
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn a_full_update_with_a_daemon_replaces_the_binary_and_a_bridge_reaches_the_new_daemon() {
    let sandbox = Sandbox::new();
    let installed = install(&sandbox, &stamp_json("0.18.0", ""));
    let original = std::fs::read(&installed).expect("read the installed binary");
    let old = sandbox.serve_binary(&installed, "fake").await;
    let mut bridge = sandbox.bridge_of(&installed);
    bridge.initialize();
    assert!(!tool_failed(&bridge.call(2, "memory_status", json!({}))));
    let release = signed_release("0.19.0", "");
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(0), "{}\n{}", stdout_of(&out), stderr_of(&out));
    let report = stdout_of(&out);
    assert!(report.contains("0.18.0") && report.contains("0.19.0"), "{report}");
    old.wait_for_exit(Duration::from_secs(10)).await;
    let health = published_health(&sandbox.data_dir()).await;
    assert_eq!(health["version"], "0.19.0", "{health}");
    assert_ne!(health["pid"].as_u64(), Some(u64::from(old.pid)), "a new daemon, not the old one");

    assert_eq!(std::fs::read(&installed).expect("read the installed binary"), release.binary);
    let aside = beside(&installed, &format!("clawg{}.old-", std::env::consts::EXE_SUFFIX));
    assert_eq!(aside.len(), 1, "{aside:?}");
    assert_eq!(std::fs::read(&aside[0]).expect("read the old binary"), original);
    assert!(beside(&installed, "clawg.new-").is_empty(), "the staged file is gone");

    let state = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert!(state.get("port").is_none(), "the new daemon was started without a port: {state}");

    let reply = bridge.call(3, "memory_status", json!({}));
    assert!(!tool_failed(&reply), "the open bridge must find the new daemon: {reply}");
}

/// A home whose socket path is over the limit of `sun_path` and under
/// Windows' `MAX_PATH`: a daemon started there with `--port` serves TCP alone.
fn home_over_the_socket_limit() -> (tempfile::TempDir, PathBuf) {
    let owned = tempfile::tempdir().expect("tempdir");
    let used = owned.path().join(".clawg-dev").join("clawg.sock").as_os_str().len();
    let home = owned.path().join("h".repeat(130usize.saturating_sub(used)));
    std::fs::create_dir_all(&home).unwrap();
    (owned, home)
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn an_update_keeps_the_port_of_a_daemon_that_serves_tcp_alone() {
    let (_owned, home) = home_over_the_socket_limit();
    let sandbox = Sandbox::at(&home);
    let installed = install(&sandbox, &stamp_json("0.18.0", ""));
    let old = sandbox.serve_binary(&installed, "fake").await;
    let before = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert!(before.get("unix_socket").is_none_or(|v| v == false), "the path does not fit: {before}");
    let release = signed_release("0.19.0", "");
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(0), "{}\n{}", stdout_of(&out), stderr_of(&out));
    old.wait_for_exit(Duration::from_secs(10)).await;
    let after = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert_eq!(after["port"], before["port"], "the new daemon kept the port of the old one: {after}");
    assert!(after.get("unix_socket").is_none_or(|v| v == false), "{after}");
    assert_eq!(published_health(&sandbox.data_dir()).await["version"], "0.19.0");
}

// The server runs in this process while the binary is waited on.
#[tokio::test(flavor = "multi_thread")]
async fn an_undone_update_restarts_a_daemon_that_served_tcp_alone_on_its_port() {
    let (_owned, home) = home_over_the_socket_limit();
    let sandbox = Sandbox::at(&home);
    let installed = install(&sandbox, &stamp_json("0.18.0", ""));
    let old = sandbox.serve_binary(&installed, "fake").await;
    let before = state_of(&sandbox.data_dir()).expect("daemon.json");
    let release = signed_release("0.19.0", r#","serve_fault":"before_open""#);
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(1), "{}\n{}", stdout_of(&out), stderr_of(&out));
    let report = stderr_of(&out);
    assert!(report.contains("Its daemon is running again"), "{report}");
    old.wait_for_exit(Duration::from_secs(10)).await;
    let after = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert_eq!(after["port"], before["port"], "the daemon started again kept its port: {after}");
    assert_eq!(published_health(&sandbox.data_dir()).await["version"], "0.18.0");
}

// ── Clients older than the socket ──────────────────────────────────────────

/// A stamp's extra field that makes the copy speak TCP alone, as a clawg
/// older than the socket.
const OLDER_TRANSPORT: &str = r#","transport":"tcp""#;

#[tokio::test(flavor = "multi_thread")]
async fn an_older_updater_installs_the_socket_version_and_sees_it_answer() {
    let sandbox = Sandbox::new();
    let installed = install(&sandbox, &stamp_json("0.18.0", OLDER_TRANSPORT));
    let old = sandbox.serve_binary(&installed, "fake").await;
    let before = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert_eq!(before["unix_socket"], false, "{before}");
    let release = signed_release("0.19.0", "");
    let server = ReleaseServer::serving(release.listing.clone(), release.files.clone()).await;
    let _stop = StopOnDrop { home: sandbox.home.clone() };

    let out = update_from(&sandbox, &installed, &server.base, &release.public);

    assert_eq!(out.status.code(), Some(0), "{}\n{}", stdout_of(&out), stderr_of(&out));
    old.wait_for_exit(Duration::from_secs(10)).await;
    let after = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert_eq!(after["unix_socket"], true, "{after}");
    assert_eq!(after["port"], before["port"], "the older updater passed the port on and watched it: {after}");
    assert_eq!(published_health(&sandbox.data_dir()).await["version"], "0.19.0");
}

#[tokio::test]
async fn an_older_bridge_reaches_a_new_daemon_over_the_profile_port() {
    let sandbox = Sandbox::new();
    let port = std::net::TcpListener::bind("127.0.0.1:0").expect("bind").local_addr().expect("addr").port();
    let _daemon = sandbox.serve_as(&SERVE_WITHOUT_PORT, &[("CLAWG_TEST_DEFAULT_PORT", &port.to_string())]).await;
    let state = state_of(&sandbox.data_dir()).expect("daemon.json");
    assert_eq!((state["unix_socket"].clone(), state["port"].clone()), (json!(true), json!(port)), "{state}");
    let older = stamped_copy(&sandbox.home, &stamp_json(env!("CARGO_PKG_VERSION"), OLDER_TRANSPORT));
    let mut bridge = sandbox.bridge_of(&older);

    bridge.initialize();
    let saved = bridge.call(2, "save_memory", json!({ "content": "an older bridge still reaches the daemon", "all_projects": true }));

    assert!(!tool_failed(&saved), "{saved}");
}

// ── Client setup ───────────────────────────────────────────────────────────

/// `clawg setup` with Claude Code's configuration in `<home>/claude-config`
/// and `path` as the whole PATH, so neither the real configuration nor a
/// real `claude` is ever reached.
fn setup(sandbox: &Sandbox, args: &[&str], path: &Path) -> Output {
    sandbox
        .command(&[&["setup", "claude-code", "--profile", "dev"], args].concat())
        .env("CLAUDE_CONFIG_DIR", sandbox.home.join("claude-config"))
        .env("PATH", path)
        .output()
        .expect("run clawg setup")
}

#[tokio::test]
async fn setup_dry_run_writes_nothing() {
    let sandbox = Sandbox::new();
    let empty = sandbox.home.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let out = setup(&sandbox, &["--dry-run"], &empty);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let text = stdout_of(&out);
    assert!(text.contains("mcp server clawg-dev: would register it"), "{text}");
    assert!(text.contains("would add SessionStart, UserPromptSubmit, SessionEnd, PostToolUse, PostToolUseFailure"), "{text}");
    assert!(!sandbox.home.join("claude-config").exists());
    assert!(!sandbox.data_dir().exists());
}

#[cfg(unix)]
#[tokio::test]
async fn setup_without_claude_prints_the_command_and_installs_the_rest() {
    let sandbox = Sandbox::new();
    let empty = sandbox.home.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let out = setup(&sandbox, &[], &empty);
    assert_eq!(out.status.code(), Some(1), "{}", stderr_of(&out));
    let text = stdout_of(&out);
    let bin = std::fs::canonicalize(BIN).unwrap();
    let line = format!("claude mcp add --scope user clawg-dev -- {} mcp --profile dev --agent claude-code", bin.display());
    assert!(text.contains(&line), "{text}");
    let settings: Value = serde_json::from_str(&std::fs::read_to_string(sandbox.home.join("claude-config").join("settings.json")).unwrap()).unwrap();
    let hook = &settings["hooks"]["SessionStart"][0]["hooks"][0];
    assert_eq!(hook["command"], json!(bin), "{settings}");
    assert_eq!(hook["args"], json!(["hook", "session-start", "--agent", "claude-code", "--profile", "dev"]), "{settings}");
    let md = std::fs::read_to_string(sandbox.home.join("claude-config").join("CLAUDE.md")).unwrap();
    assert!(md.starts_with("<!-- BEGIN CLAWG MEMORY PROTOCOL -->"), "{md}");
}

#[cfg(unix)]
#[tokio::test]
async fn setup_registers_through_a_fake_claude_and_remove_undoes_it() {
    let sandbox = Sandbox::new();
    let fake = sandbox.home.join("fake-bin");
    std::fs::create_dir_all(&fake).unwrap();
    write_executable(&fake.join("claude"), b"#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"${0%/*}/calls\"\n");
    let config = sandbox.home.join("claude-config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("CLAUDE.md"), "# Mine\n").unwrap();

    let out = setup(&sandbox, &[], &fake);
    assert_eq!(out.status.code(), Some(0), "{}{}", stdout_of(&out), stderr_of(&out));
    let bin = std::fs::canonicalize(BIN).unwrap();
    let calls = std::fs::read_to_string(fake.join("calls")).unwrap();
    let expected = format!(
        "mcp\nadd\n--scope\nuser\nclawg-dev\n--\n{}\nmcp\n--profile\ndev\n--agent\nclaude-code\n",
        bin.display()
    );
    assert_eq!(calls, expected);
    assert!(stdout_of(&out).contains("previous file copied to"), "{}", stdout_of(&out));

    // What `claude mcp add` would have written.
    let registered = json!({ "mcpServers": { "clawg-dev": {
        "type": "stdio", "command": bin, "args": ["mcp", "--profile", "dev", "--agent", "claude-code"], "env": {} } } });
    std::fs::write(config.join(".claude.json"), registered.to_string()).unwrap();
    let again = setup(&sandbox, &[], &fake);
    assert_eq!(again.status.code(), Some(0), "{}", stdout_of(&again));
    assert!(stdout_of(&again).contains("mcp server clawg-dev: already registered"), "{}", stdout_of(&again));
    assert_eq!(std::fs::read_to_string(fake.join("calls")).unwrap(), expected, "claude is not run again");

    let removed = setup(&sandbox, &["--remove"], &fake);
    assert_eq!(removed.status.code(), Some(0), "{}", stdout_of(&removed));
    let calls = std::fs::read_to_string(fake.join("calls")).unwrap();
    assert!(calls.ends_with("mcp\nremove\n--scope\nuser\nclawg-dev\n"), "{calls}");
    assert_eq!(std::fs::read_to_string(config.join("CLAUDE.md")).unwrap(), "# Mine\n");
    assert_eq!(std::fs::read_to_string(config.join("settings.json")).unwrap(), "{}\n");
}

#[tokio::test]
async fn setup_cursor_installs_and_remove_undoes_it() {
    let sandbox = Sandbox::new();
    let cursor = sandbox.home.join(".cursor");
    let setup = |args: &[&str]| sandbox.run(&[&["setup", "cursor", "--profile", "dev"], args].concat());

    let dry = setup(&["--dry-run"]);
    assert_eq!(dry.status.code(), Some(0), "{}", stderr_of(&dry));
    assert!(stdout_of(&dry).contains("mcp server clawg-dev in"), "{}", stdout_of(&dry));
    assert!(!cursor.exists() && !sandbox.data_dir().exists(), "a dry run writes nothing");

    std::fs::create_dir_all(&cursor).unwrap();
    let mine = serde_json::to_string_pretty(&json!({ "mcpServers": { "docs": { "url": "http://localhost:3000/mcp" } } })).unwrap() + "\n";
    std::fs::write(cursor.join("mcp.json"), &mine).unwrap();
    let out = setup(&[]);
    assert_eq!(out.status.code(), Some(0), "{}{}", stdout_of(&out), stderr_of(&out));
    let servers: Value = serde_json::from_str(&std::fs::read_to_string(cursor.join("mcp.json")).unwrap()).unwrap();
    let server = &servers["mcpServers"]["clawg-dev"];
    let command = Path::new(server["command"].as_str().expect("command"));
    assert!(command.is_absolute() && command.file_stem() == Some("clawg".as_ref()), "{servers}");
    assert_eq!(server["args"], json!(["mcp", "--profile", "dev", "--agent", "cursor"]), "{servers}");
    assert_eq!(servers["mcpServers"]["docs"], json!({ "url": "http://localhost:3000/mcp" }));
    let hooks: Value = serde_json::from_str(&std::fs::read_to_string(cursor.join("hooks.json")).unwrap()).unwrap();
    let line = hooks["hooks"]["sessionStart"][0]["command"].as_str().expect("the hook");
    assert!(line.ends_with(" hook session-start --agent cursor --client cursor --profile dev"), "{hooks}");
    let end = hooks["hooks"]["sessionEnd"][0]["command"].as_str().expect("the hook of the end");
    assert!(end.ends_with(" hook session-end --agent cursor --client cursor --profile dev"), "{hooks}");

    let removed = setup(&["--remove"]);
    assert_eq!(removed.status.code(), Some(0), "{}", stdout_of(&removed));
    assert_eq!(std::fs::read_to_string(cursor.join("mcp.json")).unwrap(), mine);
    let hooks: Value = serde_json::from_str(&std::fs::read_to_string(cursor.join("hooks.json")).unwrap()).unwrap();
    assert_eq!(hooks, json!({ "version": 1 }));
}

#[tokio::test]
async fn setup_local_installs_in_the_folder_and_remove_undoes_it() {
    let sandbox = Sandbox::new();
    let app = sandbox.home.join("work").join("app");
    std::fs::create_dir_all(&app).unwrap();
    let config = sandbox.home.join("claude-config");
    let local = |args: &[&str], dir: &Path| {
        sandbox
            .command(&[&["setup", "claude-code", "--profile", "dev"], args].concat())
            .env("CLAUDE_CONFIG_DIR", &config)
            .current_dir(dir)
            .output()
            .expect("run clawg setup")
    };

    let out = local(&["--local"], &app);
    assert_eq!(out.status.code(), Some(0), "{}{}", stdout_of(&out), stderr_of(&out));
    let file = app.join(".claude").join("settings.local.json");
    let settings: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let hook = &settings["hooks"]["SessionStart"][0]["hooks"][0];
    assert_eq!(settings["hooks"]["SessionStart"][0]["matcher"], "startup|resume|clear|compact", "{settings}");
    // The same file can be written more than one way on Windows (case, a
    // junction, the `\\?\` prefix), so the paths are compared resolved.
    let command = hook["command"].as_str().expect("the hook's command");
    assert!(Path::new(command).is_absolute(), "{settings}");
    let resolved = |path: &str| std::fs::canonicalize(path).unwrap_or_else(|e| panic!("{path}: {e}\n{settings}"));
    assert_eq!(resolved(command), resolved(BIN), "{settings}");
    assert_eq!(hook["args"], json!(["hook", "session-start", "--agent", "claude-code", "--profile", "dev"]), "{settings}");
    assert_eq!(settings["hooks"]["UserPromptSubmit"][0]["hooks"][0]["args"][1], "user-prompt-submit", "{settings}");
    assert_eq!(settings["hooks"]["SessionEnd"][0]["hooks"][0]["args"][1], "session-end", "{settings}");
    for (event, arg) in [("PostToolUse", "post-tool-use"), ("PostToolUseFailure", "post-tool-use-failure")] {
        assert_eq!(settings["hooks"][event][0]["matcher"], "Bash", "{settings}");
        assert_eq!(settings["hooks"][event][0]["hooks"][0]["args"][1], arg, "{settings}");
    }
    assert!(!config.exists(), "the user's settings, server and protocol are not touched");

    let elsewhere = local(&["--path", "work/app", "--remove"], &sandbox.home);
    assert_eq!(elsewhere.status.code(), Some(0), "{}{}", stdout_of(&elsewhere), stderr_of(&elsewhere));
    assert!(!app.join(".claude").exists(), "{}", stdout_of(&elsewhere));

    let copies = || std::fs::read_dir(sandbox.data_dir().join("backups").join("setup")).unwrap().count();
    let before = copies();
    let home = local(&["--local"], &sandbox.home);
    assert_eq!(home.status.code(), Some(1), "{}", stdout_of(&home));
    assert!(stderr_of(&home).contains("is the home directory"), "{}", stderr_of(&home));
    let missing = local(&["--path", "nowhere"], &sandbox.home);
    assert_eq!(missing.status.code(), Some(1), "{}", stdout_of(&missing));
    assert!(stderr_of(&missing).contains("is not a folder"), "{}", stderr_of(&missing));
    assert!(!sandbox.home.join(".claude").exists(), "a refusal writes nothing");
    assert_eq!(copies(), before, "nor copies anything");
}

#[tokio::test]
async fn setup_cursor_refuses_a_folder() {
    let sandbox = Sandbox::new();
    for args in [&["--local"][..], &["--path", "."][..]] {
        let out = sandbox.run(&[&["setup", "cursor", "--profile", "dev"], args].concat());
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", stdout_of(&out));
        assert!(stderr_of(&out).contains("`clawg setup cursor` installs Cursor's for the user"), "{}", stderr_of(&out));
    }
    assert!(!sandbox.home.join(".cursor").exists() && !sandbox.home.join(".claude").exists());
}

#[tokio::test]
async fn setup_cursor_refuses_a_protocol() {
    let sandbox = Sandbox::new();
    let out = sandbox.run(&["setup", "cursor", "--profile", "dev", "--protocol", "short"]);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_of(&out));
    assert!(stderr_of(&out).contains("Cursor has no protocol block"), "{}", stderr_of(&out));
    assert!(!sandbox.home.join(".cursor").exists(), "a refusal writes nothing");
}

#[tokio::test]
async fn setup_cursor_refuses_the_telemetry() {
    let sandbox = Sandbox::new();
    let out = sandbox.run(&["setup", "cursor", "--profile", "dev", "--telemetry", "off"]);
    assert_eq!(out.status.code(), Some(1), "{}", stdout_of(&out));
    assert!(stderr_of(&out).contains("Cursor reports no usage"), "{}", stderr_of(&out));
    assert!(!sandbox.home.join(".cursor").exists(), "a refusal writes nothing");
}

#[tokio::test]
async fn setup_protocol_short_writes_the_short_block() {
    let sandbox = Sandbox::new();
    let empty = sandbox.home.join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    let md_path = sandbox.home.join("claude-config").join("CLAUDE.md");

    // No `claude` on the PATH: the server is left to the person, and the files are written.
    let out = setup(&sandbox, &["--protocol", "short"], &empty);
    assert_eq!(out.status.code(), Some(1), "{}{}", stdout_of(&out), stderr_of(&out));
    assert!(stdout_of(&out).contains("added (protocol=short)"), "{}", stdout_of(&out));
    let md = std::fs::read_to_string(&md_path).unwrap();
    let opening = format!("<!-- BEGIN CLAWG MEMORY PROTOCOL -->\n<!-- clawg {} protocol=short -->\n# Claw Garden memory protocol\n", env!("CARGO_PKG_VERSION"));
    assert!(md.starts_with(&opening), "{md}");
    assert!(md.contains("## Session summary") && md.contains("## After a compaction"), "{md}");
    assert!(!md.contains("## How to write a save"), "{md}");

    let again = setup(&sandbox, &[], &empty);
    assert!(stdout_of(&again).contains("up to date (protocol=short)"), "a run without the option keeps the choice: {}", stdout_of(&again));
    assert_eq!(std::fs::read_to_string(&md_path).unwrap(), md);

    let local = setup(&sandbox, &["--local", "--protocol", "off"], &empty);
    assert_eq!(local.status.code(), Some(2), "a usage error: {}", stderr_of(&local));
    assert_eq!(std::fs::read_to_string(&md_path).unwrap(), md, "and it writes nothing");
}

/// The line `setup cursor` installs, run through `sh -c` in `~/.cursor` with
/// what Cursor hands it: the quoting and `--client cursor` reach the hook.
#[cfg(unix)]
#[tokio::test]
async fn the_installed_cursor_hook_runs_through_a_shell() {
    let sandbox = Sandbox::new();
    let installed = sandbox.run(&["setup", "cursor", "--profile", "dev"]);
    assert_eq!(installed.status.code(), Some(0), "{}", stderr_of(&installed));
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let cursor = sandbox.home.join(".cursor");
    let hooks: Value = serde_json::from_str(&std::fs::read_to_string(cursor.join("hooks.json")).unwrap()).unwrap();
    let line = hooks["hooks"]["sessionStart"][0]["command"].as_str().expect("the hook").to_string();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).unwrap();

    let mut child = sandbox
        .command_of(Path::new("/bin/sh"), &["-c", &line])
        .current_dir(&cursor)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("sh");
    child.stdin.take().expect("stdin").write_all(cursor_session_start(&[&root]).as_bytes()).unwrap();
    let out = child.wait_with_output().expect("the hook");

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let reply: Value = serde_json::from_str(&stdout_of(&out)).expect("one JSON object");
    let context = reply["additional_context"].as_str().expect("Cursor's output");
    assert!(context.starts_with("clawg: el idioma de la persona es el español."), "{reply}");
}

#[tokio::test]
async fn setup_antigravity_installs_and_remove_undoes_it() {
    let sandbox = Sandbox::new();
    let config = sandbox.home.join(".gemini").join("config");
    let setup = |args: &[&str]| sandbox.run(&[&["setup", "antigravity", "--profile", "dev"], args].concat());

    let dry = setup(&["--dry-run"]);
    assert_eq!(dry.status.code(), Some(0), "{}", stderr_of(&dry));
    assert!(stdout_of(&dry).contains("mcp server clawg-dev in"), "{}", stdout_of(&dry));
    assert!(!config.exists() && !sandbox.data_dir().exists(), "a dry run writes nothing");

    std::fs::create_dir_all(&config).unwrap();
    let mine = serde_json::to_string_pretty(&json!({ "mcpServers": { "docs": { "serverUrl": "http://localhost:3000/mcp" } } })).unwrap() + "\n";
    let md_before = "# Mine\n";
    std::fs::write(config.join("mcp_config.json"), &mine).unwrap();
    std::fs::write(config.join("GEMINI.md"), md_before).unwrap();

    let out = setup(&[]);
    assert_eq!(out.status.code(), Some(0), "{}{}", stdout_of(&out), stderr_of(&out));
    let servers: Value = serde_json::from_str(&std::fs::read_to_string(config.join("mcp_config.json")).unwrap()).unwrap();
    let server = &servers["mcpServers"]["clawg-dev"];
    let command = Path::new(server["command"].as_str().expect("command"));
    assert!(command.is_absolute() && command.file_stem() == Some("clawg".as_ref()), "{servers}");
    assert_eq!(server["args"], json!(["mcp", "--profile", "dev", "--agent", "antigravity"]), "{servers}");
    assert_eq!(servers["mcpServers"]["docs"], json!({ "serverUrl": "http://localhost:3000/mcp" }));

    let hooks: Value = serde_json::from_str(&std::fs::read_to_string(config.join("hooks.json")).unwrap()).unwrap();
    for (event, arg) in [("SessionStart", "session-start"), ("PreInvocation", "user-prompt-submit"), ("Stop", "stop")] {
        let entry = &hooks["clawg-dev"][event][0];
        assert_eq!(entry["type"], "command", "{hooks}");
        assert_eq!(entry["timeout"], 5, "{hooks}");
        let line = entry["command"].as_str().expect("command");
        assert!(line.ends_with(&format!(" hook {arg} --agent antigravity --client antigravity --profile dev")), "{hooks}");
    }
    let md = std::fs::read_to_string(config.join("GEMINI.md")).unwrap();
    assert!(md.starts_with(md_before) && md.contains("<!-- BEGIN CLAWG MEMORY PROTOCOL -->"), "{md}");
    let copies: Vec<String> = std::fs::read_dir(sandbox.data_dir().join("backups").join("setup"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(copies.iter().any(|n| n.starts_with("mcp_config.json-")), "{copies:?}");
    assert!(copies.iter().any(|n| n.starts_with("GEMINI.md-")), "{copies:?}");

    let removed = setup(&["--remove"]);
    assert_eq!(removed.status.code(), Some(0), "{}", stdout_of(&removed));
    assert_eq!(std::fs::read_to_string(config.join("mcp_config.json")).unwrap(), mine);
    assert_eq!(std::fs::read_to_string(config.join("hooks.json")).unwrap(), "{}\n");
    assert_eq!(std::fs::read_to_string(config.join("GEMINI.md")).unwrap(), md_before);
}

#[tokio::test]
async fn setup_antigravity_refuses_folder_and_telemetry() {
    let sandbox = Sandbox::new();
    for args in [&["--local"][..], &["--path", "."][..], &["--telemetry", "off"][..], &["--telemetry", "on"][..]] {
        let out = sandbox.run(&[&["setup", "antigravity", "--profile", "dev"], args].concat());
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", stdout_of(&out));
        assert!(stderr_of(&out).contains("clawg setup antigravity"), "{args:?}: {}", stderr_of(&out));
    }
    assert!(!sandbox.home.join(".gemini").exists() && !sandbox.home.join(".claude").exists());
}

#[tokio::test]
async fn an_antigravity_session_start_reads_its_root_and_not_its_directory() {
    let sandbox = Sandbox::new();
    let root = sandbox.home.join("repo");
    let config = sandbox.home.join(".gemini").join("config");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&config).unwrap();
    let project = clawg_core::memory::ProjectIdentity::resolve(&root).id;
    let daemon = sandbox.serve().await;
    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "antigravity builds with cargo nextest", "agent_id": "antigravity", "project_id": project }),
        )
        .await;
    assert!(status == 201 || status == 202, "{body}");
    daemon.wait_until_ingested().await;

    let input = json!({
        "conversationId": "ag-conv-1",
        "workspacePaths": [root],
        "cwd": root,
    })
    .to_string();
    let args = ["session-start", "--agent", "antigravity", "--client", "antigravity", "--profile", "dev"];
    let out = hook_in(&sandbox, &config, &args, &input);

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let reply: Value = serde_json::from_str(&stdout_of(&out)).expect("one JSON object");
    let msg = reply["injectSteps"][0]["systemMessage"]["systemMessage"].as_str().expect("protojson systemMessage");
    assert!(msg.contains("cargo nextest"), "{reply}");
    let roots = project_roots(&daemon).await;
    assert!(roots.iter().all(|r| r.file_name() != Some("config".as_ref())), "{roots:?}");
    let (runs, _) = hook_runs(&sandbox);
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0]["client"], "antigravity");
    assert_eq!(runs[0]["outcome"], "injected");
    assert_eq!(runs[0]["roots"], 1);
}

/// The line `setup antigravity` installs, run through the OS shell (`cmd /c`
/// on Windows, `sh -c` on Unix) in `~/.gemini/config` with Antigravity's JSON.
#[tokio::test]
async fn the_installed_antigravity_hook_runs_through_a_shell() {
    let sandbox = Sandbox::new();
    let installed = sandbox.run(&["setup", "antigravity", "--profile", "dev"]);
    assert_eq!(installed.status.code(), Some(0), "{}", stderr_of(&installed));
    let set = sandbox.run(&["preferences", "set", "language", "es", "--profile", "dev"]);
    assert_eq!(set.status.code(), Some(0), "{}", stderr_of(&set));
    let config = sandbox.home.join(".gemini").join("config");
    let hooks: Value = serde_json::from_str(&std::fs::read_to_string(config.join("hooks.json")).unwrap()).unwrap();
    let line = hooks["clawg-dev"]["SessionStart"][0]["command"].as_str().expect("the hook").to_string();
    let root = sandbox.home.join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let input = json!({ "conversationId": "ag-shell-1", "workspacePaths": [root], "cwd": root }).to_string();

    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = sandbox.command_of(Path::new("cmd.exe"), &[]);
        c.raw_arg("/c ").raw_arg(&line);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = sandbox.command_of(Path::new("/bin/sh"), &["-c", &line]);

    let mut child = cmd
        .current_dir(&config)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("shell");
    child.stdin.take().expect("stdin").write_all(input.as_bytes()).unwrap();
    let out = child.wait_with_output().expect("the hook");

    assert_eq!(out.status.code(), Some(0), "line={line}\nstderr={}", stderr_of(&out));
    let reply: Value = serde_json::from_str(&stdout_of(&out)).expect("one JSON object");
    let context = reply["injectSteps"][0]["systemMessage"]["systemMessage"].as_str().expect("Antigravity protojson output");
    assert!(context.starts_with("clawg: el idioma de la persona es el español."), "{reply}");

    // On Windows, also verify a binary path with spaces, non-ASCII, parentheses
    // and `&` works through both direct `cmd /c <line>` and quoted `cmd /d /s /c "<line>"`.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let tricky_dir = sandbox.home.join("Ana María (x86) & bin");
        std::fs::create_dir_all(&tricky_dir).unwrap();
        let tricky_bin = tricky_dir.join("clawg.exe");
        std::fs::copy(BIN, &tricky_bin).unwrap();
        let tricky_line = clawg_cli::setup::antigravity::hook_line(
            tricky_bin.to_str().unwrap(),
            "session-start",
            clawg_core::paths::Profile::Dev,
            clawg_cli::setup::antigravity::Shell::Cmd,
        )
        .unwrap();
        for (mode, args) in [
            ("direct", format!("/c {tricky_line}")),
            ("quoted", format!("/d /s /c \"{tricky_line}\"")),
        ] {
            let mut cmd = sandbox.command_of(Path::new("cmd.exe"), &[]);
            cmd.raw_arg(&args);
            let mut child = cmd
                .current_dir(&config)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("cmd.exe");
            child.stdin.take().expect("stdin").write_all(input.as_bytes()).unwrap();
            let out = child.wait_with_output().expect("tricky hook");
            assert_eq!(out.status.code(), Some(0), "{mode} line={tricky_line}\nstderr={}", stderr_of(&out));
            let reply: Value = serde_json::from_str(&stdout_of(&out)).expect("one JSON object");
            let ctx = reply["injectSteps"][0]["systemMessage"]["systemMessage"].as_str().expect("protojson");
            assert!(ctx.starts_with("clawg: el idioma de la persona es el español."), "{mode}: {reply}");
        }
    }
}

#[tokio::test]
async fn doctor_checks_antigravity_hook_and_protocol_block() {
    let sandbox = Sandbox::new();
    let (_, before) = doctor(&sandbox);
    assert_eq!(findings(&before, "hooks.runs"), []);
    assert_eq!(findings(&before, "antigravity.protocol_block"), []);

    let setup = sandbox.run(&["setup", "antigravity", "--profile", "dev"]);
    assert_eq!(setup.status.code(), Some(0), "{}", stderr_of(&setup));
    let (out, after) = doctor(&sandbox);
    assert_eq!(out.status.code(), Some(0), "{after}");
    assert_eq!(findings(&after, "hooks.runs"), [("info", "not_run")]);
    let runs_finding = after["checks"].as_array().unwrap().iter().find(|f| f["check_id"] == "hooks.runs").unwrap();
    assert!(runs_finding["message"].as_str().unwrap().contains("Antigravity"), "{runs_finding}");
    assert_eq!(findings(&after, "antigravity.protocol_block"), [("ok", "healthy")]);

    let md_path = sandbox.home.join(".gemini").join("config").join("GEMINI.md");
    std::fs::write(&md_path, "<!-- BEGIN CLAWG MEMORY PROTOCOL -->\nold rules\n<!-- END CLAWG MEMORY PROTOCOL -->\n").unwrap();
    let (out, stale) = doctor(&sandbox);
    assert_eq!(out.status.code(), Some(0), "{stale}");
    assert_eq!(findings(&stale, "antigravity.protocol_block"), [("warn", "stale")]);
    let block_finding = stale["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["check_id"] == "antigravity.protocol_block")
        .unwrap();
    assert_eq!(block_finding["safe_next_step"], "clawg setup antigravity --profile dev");
}

// ── compacting the store ───────────────────────────────────────────────────

#[tokio::test]
async fn compact_refuses_while_the_daemon_runs() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let db = sandbox.data_dir().join("memory.db");
    let before = std::fs::metadata(&db).expect("the store").modified().expect("a time");

    let out = sandbox.run(&["compact", "--profile", "dev"]);

    assert_eq!(out.status.code(), Some(1), "{}", stdout_of(&out));
    assert!(stderr_of(&out).contains("clawg stop"), "{}", stderr_of(&out));
    assert_eq!(std::fs::metadata(&db).expect("the store").modified().expect("a time"), before, "memory.db was not written");
}

#[tokio::test]
async fn compact_on_a_compact_store_moves_nothing() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    assert_eq!(sandbox.run(&["stop", "--profile", "dev"]).status.code(), Some(0));
    daemon.wait_for_exit(Duration::from_secs(5)).await;

    let out = sandbox.run(&["compact", "--profile", "dev"]);

    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    let said = stdout_of(&out);
    assert!(said.starts_with("no vector rows were moved; memory.db went from "), "{said}");
    let wal = std::fs::metadata(sandbox.data_dir().join("memory.db-wal")).map(|m| m.len()).unwrap_or(0);
    assert_eq!(wal, 0, "nothing left in the WAL");
}

// ── purging a project delete ───────────────────────────────────────────────

#[tokio::test]
async fn a_deleted_project_is_purged_once_the_daemon_stops() {
    let sandbox = Sandbox::new();
    let daemon = sandbox.serve().await;
    daemon.wait_until_ready().await;
    let root = sandbox.home.join("work").join("app");
    std::fs::create_dir_all(root.join(".git")).expect("repo");
    let (status, registered) =
        daemon.post("/v1/projects", json!({ "root_path": root.to_string_lossy(), "assigned": true })).await;
    assert_eq!(status, 200, "{registered}");
    let project = registered["project_id"].as_str().expect("a project").to_string();
    let (status, body) = daemon
        .post(
            "/v1/memories",
            json!({ "content": "the vault passphrase is zebra-quokka-7741", "agent_id": "smoke", "project_id": project }),
        )
        .await;
    assert!(status == 201 || status == 202, "{body}");
    daemon.wait_until_ingested().await;
    let run = |args: &[&str]| {
        let mut argv = args.to_vec();
        argv.extend_from_slice(&["--profile", "dev"]);
        sandbox.run(&argv)
    };

    let report = run(&["projects", "delete", &project, "--with-memories"]);
    assert_eq!(report.status.code(), Some(0), "{}", stderr_of(&report));
    let text = stdout_of(&report);
    let code = text.lines().last().and_then(|l| l.split("--confirm ").nth(1)).expect("the exact command").trim_end_matches('`');
    let deleted = run(&["projects", "delete", &project, "--with-memories", "--confirm", code]);
    assert_eq!(deleted.status.code(), Some(0), "{}", stderr_of(&deleted));
    assert!(stdout_of(&deleted).contains("as delete 1") && stdout_of(&deleted).contains("pre-delete"), "{}", stdout_of(&deleted));

    let without_yes = run(&["purge", "--project-delete", "1"]);
    assert_eq!(without_yes.status.code(), Some(1));
    assert!(stderr_of(&without_yes).contains("--yes"), "{}", stderr_of(&without_yes));
    let running = run(&["purge", "--project-delete", "1", "--yes"]);
    assert_eq!(running.status.code(), Some(1), "the daemon holds the store");
    assert!(stderr_of(&running).contains("clawg stop"), "{}", stderr_of(&running));

    assert_eq!(run(&["stop"]).status.code(), Some(0));
    daemon.wait_for_exit(Duration::from_secs(5)).await;
    let purged = run(&["purge", "--project-delete", "1", "--yes"]);
    assert_eq!(purged.status.code(), Some(0), "{}", stderr_of(&purged));
    let said = stdout_of(&purged);
    assert!(said.starts_with(&format!("purged delete 1 of project {project}: 1 memory removed for good")), "{said}");
    assert!(said.contains("pre-delete"), "the snapshot that still holds it: {said}");
    for name in ["memory.db", "memory.db-wal"] {
        let bytes = std::fs::read(sandbox.data_dir().join(name)).unwrap_or_default();
        assert!(!bytes.windows(6).any(|w| w == b"quokka"), "{name} still holds the text");
    }
    let again = run(&["purge", "--project-delete", "1", "--yes"]);
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr_of(&again).contains("already purged"), "{}", stderr_of(&again));
}
