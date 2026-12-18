//! Localhost HTTP + file-drop `ModelTurnDriver` bridge for external desktop agents
//! (e.g. Gemini 4 Neon running in the Gemini desktop application on Google AI Pro).
//!
//! Zero external HTTP crate dependencies: runs a lightweight `127.0.0.1` HTTP/1.1 server
//! on `tokio::net::TcpListener` (gracefully degrading to file-drop-only mode if localhost
//! binding is blocked by a sandbox) AND mirrors every pending turn to
//! `<project_dir>/.codebox/bridge/request.json` (accepting replies via either
//! `POST /turn/<turn_id>/reply` or writing `<project_dir>/.codebox/bridge/response.json`).
//!
//! Optionally invokes `CODEBOX_BRIDGE_NUDGE_CMD` if a turn sits unclaimed past
//! `CODEBOX_BRIDGE_NUDGE_DELAY_MS`. A turn whose reply cannot be used (`response.json` is not
//! valid JSON, or carries another turn's id) or does not arrive within
//! `CODEBOX_BRIDGE_STALL_SECS` is nudged again with the reason, up to `MAX_RENUDGES` times,
//! instead of waiting out the whole timeout. A nudge that fails before the turn has reached the
//! agent is run again with growing pauses: for as long as the turn lasts when the Mac is locked
//! or its display is off, `MAX_NUDGE_RETRIES` times for another failure of the command, and not
//! at all when the command cannot work as set up. Every turn's events go to `bridge.log` in the
//! bridge directory, and a rejected reply is kept as `response.rejected.json`.
//!
//! A reply that asks for tools is answered with `wait_next_secs`; the client that posted it may
//! then wait on `GET /turn/next?after=<turn_id>&wait=<secs>` and is handed the turn that
//! follows, so a request of several model steps needs one nudge, not one per step. A turn handed
//! over that way and left without a reply is nudged after the stall window like any other.
//!
//! On macOS, while a nudge command drives a desktop app, the display is held awake from the
//! start of a turn until its reply, and on through the tool run when the reply asks for tools:
//! the app's window cannot be reached while the display is asleep, and a display left asleep
//! locks the screen.

use crate::cli_driver::{
    extract_structured_turn, render_turn_prompt, strip_markdown_json_fence, turn_output_json_schema,
};
use crate::model_driver::{ModelTurnDriver, ModelTurnResponse};
use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::Message;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;
use tokio::sync::{Mutex, oneshot};
use tokio::task::JoinHandle;

const DEFAULT_BRIDGE_PORT: u16 = 7878;
const DEFAULT_BRIDGE_TIMEOUT_SECS: u64 = 600;
const DEFAULT_NUDGE_DELAY_MS: u64 = 1500;
const DEFAULT_STALL_SECS: u64 = 240;
/// How long an unusable `response.json` must stay unchanged before it counts as the agent's
/// finished reply rather than a file still being written.
const UNUSABLE_REPLY_SETTLE: Duration = Duration::from_secs(3);
const MAX_RENUDGES: u32 = 2;
/// Pauses, in `retry_pause_unit`s, before a nudge that failed is run again; the last one repeats.
const NUDGE_RETRY_PAUSES: [u32; 5] = [2, 5, 10, 20, 30];
/// How often a nudge that failed for a reason of its own (not a locked or sleeping Mac) is run
/// again before the turn is given up: each run may have opened a chat in the desktop app.
const MAX_NUDGE_RETRIES: u32 = 3;
const DEFAULT_CHAIN_SECS: u64 = 12;
/// How long a turn is kept for the reply tool that was offered it, counted from the later of
/// the offer and the turn's start, before it is nudged instead: the tool asks within
/// milliseconds of the offer or not at all.
const WAITER_HANDOVER: Duration = Duration::from_millis(400);
const WAITER_POLL: Duration = Duration::from_millis(40);
const PUBLISH_TIMEOUT: Duration = Duration::from_secs(8);
/// Added to the turn timeout so the display hold outlasts the wait for a reply.
const DISPLAY_HOLD_MARGIN_SECS: u64 = 30;
/// Longest the display is held awake after a reply that asks for tools, while the tools run and
/// before the next turn renews the hold.
const DISPLAY_HOLD_BETWEEN_TURNS_SECS: u64 = 600;
const DISPLAY_HOLD_CMD: &str = "/usr/bin/caffeinate";
const MAX_HTTP_BODY_BYTES: usize = 4 * 1024 * 1024;
const NUDGE_SCRIPT_RELATIVE_PATH: &str = "scripts/bridge-nudge.sh";

/// Safe built-in macOS notification command (no Accessibility permissions required).
pub const DEFAULT_MACOS_NOTIFY_CMD: &str = r#"osascript -e "display notification \"Pending turn $CODEBOX_BRIDGE_TURN_ID at $CODEBOX_BRIDGE_REQUEST_FILE\" with title \"codebox-rig bridge\"""#;

static TURN_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Mutable runtime settings for `BridgeDriver`, configurable from the TUI (`/bridge ...`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeSettings {
    pub port: u16,
    pub bridge_dir_override: Option<PathBuf>,
    pub timeout_secs: u64,
    pub nudge_enabled: bool,
    pub nudge_cmd: Option<String>,
    pub nudge_delay_ms: u64,
    /// Seconds without any reply after which the turn is nudged again; 0 never nudges again.
    #[serde(default = "default_stall_secs")]
    pub stall_secs: u64,
    /// Seconds a reply tool may wait, after a reply that asks for tools, to be handed the next
    /// turn without a nudge; 0 hands every turn over by nudge.
    #[serde(default = "default_chain_secs")]
    pub chain_secs: u64,
    /// Run before a turn is handed to a waiting reply tool, when the agent reads the request
    /// from another place than this driver writes it to: it carries the request there and
    /// prints the path the agent reads. Unset, the agent reads this driver's own request file.
    #[serde(default)]
    pub publish_cmd: Option<String>,
}

fn default_stall_secs() -> u64 {
    DEFAULT_STALL_SECS
}

fn default_chain_secs() -> u64 {
    DEFAULT_CHAIN_SECS
}

impl BridgeSettings {
    pub fn from_env() -> Self {
        let port = std::env::var("CODEBOX_BRIDGE_PORT")
            .ok()
            .and_then(|s| s.trim().parse::<u16>().ok())
            .unwrap_or(DEFAULT_BRIDGE_PORT);
        let bridge_dir_override = std::env::var("CODEBOX_BRIDGE_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let timeout_secs = std::env::var("CODEBOX_BRIDGE_TIMEOUT_SECS")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_BRIDGE_TIMEOUT_SECS);
        let nudge_cmd = std::env::var("CODEBOX_BRIDGE_NUDGE_CMD")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(discover_nudge_script);
        let nudge_delay_ms = std::env::var("CODEBOX_BRIDGE_NUDGE_DELAY_MS")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_NUDGE_DELAY_MS);
        let nudge_switched_off = std::env::var("CODEBOX_BRIDGE_NUDGE")
            .map(|s| {
                matches!(
                    s.trim().to_ascii_lowercase().as_str(),
                    "0" | "off" | "false" | "no"
                )
            })
            .unwrap_or(false);
        let nudge_enabled = nudge_cmd.is_some() && !nudge_switched_off;
        let stall_secs = std::env::var("CODEBOX_BRIDGE_STALL_SECS")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_STALL_SECS);
        let chain_secs = std::env::var("CODEBOX_BRIDGE_CHAIN_SECS")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(DEFAULT_CHAIN_SECS);
        let publish_cmd = std::env::var("CODEBOX_BRIDGE_PUBLISH_CMD")
            .ok()
            .filter(|s| !s.trim().is_empty());
        Self {
            port,
            bridge_dir_override,
            timeout_secs,
            nudge_enabled,
            nudge_cmd,
            nudge_delay_ms,
            stall_secs,
            chain_secs,
            publish_cmd,
        }
    }

    pub fn resolve_bridge_dir(&self, project_dir: &Path) -> PathBuf {
        self.bridge_dir_override
            .clone()
            .unwrap_or_else(|| project_dir.join(".codebox").join("bridge"))
    }

    pub fn active_nudge_cmd(&self) -> Option<String> {
        if !self.nudge_enabled {
            return None;
        }
        self.nudge_cmd.clone()
    }

    pub fn to_config(
        &self,
        project_dir: &Path,
        model: impl Into<String>,
        chat_key: impl Into<String>,
    ) -> BridgeConfig {
        BridgeConfig {
            port: self.port,
            bridge_dir: self.resolve_bridge_dir(project_dir),
            model: model.into(),
            chat_key: chat_key.into(),
            timeout_secs: self.timeout_secs,
            nudge_cmd: self.active_nudge_cmd(),
            nudge_delay_ms: self.nudge_delay_ms,
            stall_secs: self.stall_secs,
            chain_secs: self.chain_secs,
            publish_cmd: self.publish_cmd.clone(),
        }
    }
}

/// Finds `scripts/bridge-nudge.sh` in the checkout the running binary was built in
/// (`<repo>/target/release/codebox-rig`), so `/provider bridge` nudges the desktop app
/// without `CODEBOX_BRIDGE_NUDGE_CMD`. Returned single-quoted for `sh -c`.
fn discover_nudge_script() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let script = exe
        .ancestors()
        .skip(1)
        .map(|dir| dir.join(NUDGE_SCRIPT_RELATIVE_PATH))
        .find(|candidate| candidate.is_file())?;
    let escaped = script.display().to_string().replace('\'', r"'\''");
    Some(format!("'{escaped}'"))
}

/// Runs a configured nudge command once with diagnostic output so the TUI can test it live.
pub async fn run_nudge_command(
    cmd_str: &str,
    turn_id: &str,
    chat_key: &str,
    base_url: &str,
    request_file: &Path,
    response_file: &Path,
    model: &str,
) -> Result<String> {
    let target = NudgeTarget {
        cmd: cmd_str.to_string(),
        turn_id: turn_id.to_string(),
        chat_key: chat_key.to_string(),
        base_url: base_url.to_string(),
        request_file: request_file.to_path_buf(),
        response_file: response_file.to_path_buf(),
        model: model.to_string(),
    };
    run_nudge(&target, None)
        .await
        .map_err(|failure| anyhow!(failure.message))
}

/// A nudge command that did not succeed: its exit code, when it ran and exited, and what it said.
#[derive(Debug, Clone)]
struct NudgeFailure {
    code: Option<i32>,
    message: String,
}

/// Whether running a failed nudge again can help.
#[derive(Debug, PartialEq, Eq)]
enum NudgeRetry {
    /// The Mac is locked or its display is off (`bridge-nudge.sh` exits 8 and 9): the run changed
    /// nothing in the app and the cause clears without a new setting, so it is run again for as
    /// long as the turn lasts.
    WhileTurnLasts,
    /// Any other failure of the command itself: run again `MAX_NUDGE_RETRIES` times.
    Limited,
    /// The command cannot work as it is set up: it is missing or misused (64, 126, 127), it
    /// lacks the Accessibility permission (2), or it could not be started at all.
    Never,
}

impl NudgeFailure {
    fn retry(&self) -> NudgeRetry {
        match self.code {
            Some(8 | 9) => NudgeRetry::WhileTurnLasts,
            Some(2 | 64 | 126 | 127) | None => NudgeRetry::Never,
            Some(_) => NudgeRetry::Limited,
        }
    }
}

/// Everything a nudge command is told about the turn it nudges.
#[derive(Clone)]
struct NudgeTarget {
    cmd: String,
    turn_id: String,
    chat_key: String,
    base_url: String,
    request_file: PathBuf,
    response_file: PathBuf,
    model: String,
}

/// Runs the nudge command; `retry_reason`, set when the turn is nudged again, reaches it as
/// `CODEBOX_BRIDGE_RETRY_REASON` so the agent is told why its reply was not taken.
async fn run_nudge(
    target: &NudgeTarget,
    retry_reason: Option<&str>,
) -> Result<String, NudgeFailure> {
    run_bridge_command(&target.cmd, "nudge", target, retry_reason).await
}

/// Carries the turn's request to where the agent reads it and gives that path, or the reason it
/// could not within `PUBLISH_TIMEOUT`.
async fn run_publish(publish_cmd: &str, target: &NudgeTarget) -> Result<PathBuf, String> {
    let run = run_bridge_command(publish_cmd, "publish", target, None);
    match tokio::time::timeout(PUBLISH_TIMEOUT, run).await {
        Ok(Ok(path)) => Ok(PathBuf::from(path)),
        Ok(Err(failure)) => Err(failure.message),
        Err(_) => Err(format!(
            "the publish command did not finish within {PUBLISH_TIMEOUT:?}"
        )),
    }
}

/// Runs one of the bridge's commands for a turn with the turn's environment and gives what it
/// printed.
async fn run_bridge_command(
    cmd_str: &str,
    kind: &str,
    target: &NudgeTarget,
    retry_reason: Option<&str>,
) -> Result<String, NudgeFailure> {
    let NudgeTarget {
        cmd: _,
        turn_id,
        chat_key,
        base_url,
        request_file,
        response_file,
        model,
    } = target;
    let output = Command::new("sh")
        .arg("-c")
        .arg(cmd_str)
        .env("CODEBOX_BRIDGE_RETRY_REASON", retry_reason.unwrap_or(""))
        .env("CODEBOX_BRIDGE_TURN_ID", turn_id)
        .env("CODEBOX_BRIDGE_CHAT_KEY", chat_key)
        .env("CODEBOX_BRIDGE_URL", base_url)
        .env("CODEBOX_BRIDGE_REQUEST_FILE", request_file)
        .env("CODEBOX_BRIDGE_RESPONSE_FILE", response_file)
        .env("CODEBOX_BRIDGE_MODEL", model)
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|err| NudgeFailure {
            code: None,
            message: format!("failed to spawn {kind} command `{cmd_str}`: {err}"),
        })?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        let detail = if stderr.is_empty() { stdout } else { stderr };
        return Err(NudgeFailure {
            code: output.status.code(),
            message: format!(
                "{kind} command exited with {}: {}",
                output.status,
                if detail.is_empty() {
                    "(no output)"
                } else {
                    &detail
                }
            ),
        });
    }
    Ok(if stdout.is_empty() {
        "ok".to_string()
    } else {
        stdout
    })
}

/// Configuration for `BridgeDriver`.
#[derive(Debug, Clone)]
pub struct BridgeConfig {
    pub port: u16,
    pub bridge_dir: PathBuf,
    pub model: String,
    pub chat_key: String,
    pub timeout_secs: u64,
    pub nudge_cmd: Option<String>,
    pub nudge_delay_ms: u64,
    pub stall_secs: u64,
    pub chain_secs: u64,
    pub publish_cmd: Option<String>,
}

impl BridgeConfig {
    pub fn from_env(
        project_dir: &Path,
        model: impl Into<String>,
        chat_key: impl Into<String>,
    ) -> Self {
        BridgeSettings::from_env().to_config(project_dir, model, chat_key)
    }
}

/// JSON payload exposed by `GET /turn/next` and written to `.codebox/bridge/request.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeTurnRequest {
    pub turn_id: String,
    pub model: String,
    pub expect_structured: bool,
    pub system_prompt: String,
    pub prompt: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<Value>,
    pub reply_url: String,
    pub reply_file: String,
}

struct PendingTurn {
    request: BridgeTurnRequest,
    /// When a client took the turn with `GET /turn/next`; cleared when the turn is nudged again
    /// because no reply followed.
    claimed_at: Option<tokio::time::Instant>,
    /// Set once a nudge has been started for the turn; a waiting reply tool is not handed it
    /// after that, so the turn reaches the agent one way only.
    nudging: bool,
    /// Where the agent reads this turn's request, once it is there; a waiting reply tool is
    /// handed the turn only then.
    handover_file: Option<PathBuf>,
    /// Gone once a reply has been taken.
    reply_tx: Option<oneshot::Sender<String>>,
}

struct BridgeState {
    pending: Option<PendingTurn>,
    bridge_dir: PathBuf,
    /// The turn whose reply was taken last, so the same reply posted twice is not an error.
    last_accepted: Option<String>,
    /// Reply tools waiting on `GET /turn/next?wait=` for the turn that follows theirs.
    waiters: Arc<AtomicUsize>,
    /// When the last reply that asks for tools was taken, and its client offered the next turn.
    offered_at: Option<tokio::time::Instant>,
    chain_secs: u64,
}

/// Counts one waiting reply tool for as long as it lives, also when its connection is dropped.
struct Waiting(Arc<AtomicUsize>);

impl Waiting {
    fn start(waiters: &Arc<AtomicUsize>) -> Self {
        waiters.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(waiters))
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Localhost HTTP + file-drop `ModelTurnDriver`.
/// Falls back gracefully to file-drop-only mode if localhost binding is blocked by a sandbox.
pub struct BridgeDriver {
    cfg: BridgeConfig,
    bound_addr: Option<SocketAddr>,
    state: Arc<Mutex<BridgeState>>,
    server_task: Option<JoinHandle<()>>,
    /// The process keeping the Mac's display awake, when one is running.
    display_hold: Mutex<Option<tokio::process::Child>>,
    /// What one step of `NUDGE_RETRY_PAUSES` lasts: a second.
    retry_pause_unit: Duration,
}

impl BridgeDriver {
    pub async fn start(cfg: BridgeConfig) -> Result<Self> {
        fs::create_dir_all(&cfg.bridge_dir).with_context(|| {
            format!(
                "failed to create bridge directory `{}`",
                cfg.bridge_dir.display()
            )
        })?;

        let listener = match TcpListener::bind(("127.0.0.1", cfg.port)).await {
            Ok(l) => Some(l),
            Err(_) if cfg.port != 0 => TcpListener::bind(("127.0.0.1", 0)).await.ok(),
            Err(_) => None,
        };
        let bound_addr = listener.as_ref().and_then(|l| l.local_addr().ok());

        let base_url = bound_addr
            .map(|a| format!("http://{a}"))
            .unwrap_or_default();
        let next_turn_url = if base_url.is_empty() {
            String::new()
        } else {
            format!("{base_url}/turn/next")
        };
        let session_meta = json!({
            "url": base_url,
            "next_turn_url": next_turn_url,
            "request_file": cfg.bridge_dir.join("request.json").display().to_string(),
            "response_file": cfg.bridge_dir.join("response.json").display().to_string(),
            "model": cfg.model,
        });
        let _ = write_atomic(
            &cfg.bridge_dir.join("session.json"),
            &serde_json::to_string_pretty(&session_meta)?,
        );

        let state = Arc::new(Mutex::new(BridgeState {
            pending: None,
            bridge_dir: cfg.bridge_dir.clone(),
            last_accepted: None,
            waiters: Arc::new(AtomicUsize::new(0)),
            offered_at: None,
            chain_secs: cfg.chain_secs,
        }));

        let server_task = listener.map(|l| {
            let state_for_server = Arc::clone(&state);
            tokio::spawn(async move {
                loop {
                    let Ok((stream, _peer)) = l.accept().await else {
                        break;
                    };
                    let st = Arc::clone(&state_for_server);
                    tokio::spawn(async move {
                        let _ = handle_http_connection(stream, st).await;
                    });
                }
            })
        });

        Ok(Self {
            cfg,
            bound_addr,
            state,
            server_task,
            display_hold: Mutex::new(None),
            retry_pause_unit: Duration::from_secs(1),
        })
    }

    pub fn base_url(&self) -> String {
        self.bound_addr
            .map(|a| format!("http://{a}"))
            .unwrap_or_default()
    }

    pub fn request_file(&self) -> PathBuf {
        self.cfg.bridge_dir.join(REQUEST_FILE)
    }

    pub fn response_file(&self) -> PathBuf {
        self.cfg.bridge_dir.join("response.json")
    }
}

impl Drop for BridgeDriver {
    fn drop(&mut self) {
        if let Some(h) = self.server_task.take() {
            h.abort();
        }
        let _ = fs::remove_file(self.cfg.bridge_dir.join("request.json"));
    }
}

fn write_atomic(path: &Path, content: &str) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, content)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn next_turn_id() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let seq = TURN_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("turn-{ms}-{seq}")
}

#[derive(Debug, Deserialize)]
struct BridgeReplyEnvelope {
    #[serde(default)]
    turn_id: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    tool_calls: Option<Value>,
}

fn parse_bridge_reply(
    raw: &str,
    expected_turn_id: &str,
    expect_structured: bool,
) -> Option<ModelTurnResponse> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Ok(env) = serde_json::from_str::<BridgeReplyEnvelope>(trimmed) {
        if let Some(tid) = env.turn_id.as_deref()
            && !tid.trim().is_empty()
            && tid.trim() != expected_turn_id
        {
            return None;
        }
        if env.text.is_some() || env.tool_calls.is_some() {
            if !expect_structured {
                return Some(ModelTurnResponse {
                    text: env.text.unwrap_or_default().trim().to_string(),
                    tool_calls: vec![],
                    prompt_tokens: 0,
                    completion_tokens: 0,
                    ..Default::default()
                });
            }
            let normalized = json!({
                "text": env.text.unwrap_or_default(),
                "tool_calls": env.tool_calls.unwrap_or_else(|| json!([]))
            })
            .to_string();
            return Some(extract_structured_turn(
                "bridge",
                &normalized,
                expect_structured,
                0,
                0,
            ));
        }
    }

    Some(extract_structured_turn(
        "bridge",
        trimmed,
        expect_structured,
        0,
        0,
    ))
}

/// What one poll of `response.json` found. A desktop agent may write the file in pieces
/// or reuse an earlier turn id, so only a complete JSON reply for this turn is consumed.
enum ResponseFile {
    Missing,
    /// Present but not a reply this turn can take: the file's content and why.
    Unusable {
        content: String,
        reason: String,
    },
    Ready(ModelTurnResponse),
}

fn read_response_file(
    path: &Path,
    expected_turn_id: &str,
    expect_structured: bool,
) -> ResponseFile {
    let Ok(content) = fs::read_to_string(path) else {
        return ResponseFile::Missing;
    };
    let unfenced = strip_markdown_json_fence(&content);
    let envelope = match serde_json::from_str::<Value>(unfenced) {
        Ok(envelope) => envelope,
        Err(err) => {
            return ResponseFile::Unusable {
                reason: format!("it is not one valid JSON object ({err})"),
                content,
            };
        }
    };
    if let Some(reply_turn_id) = envelope.get("turn_id").and_then(Value::as_str)
        && !reply_turn_id.trim().is_empty()
        && reply_turn_id.trim() != expected_turn_id
    {
        return ResponseFile::Unusable {
            reason: format!(
                "it carries turn_id `{}`, this turn is `{expected_turn_id}`",
                reply_turn_id.trim()
            ),
            content,
        };
    }
    match parse_bridge_reply(unfenced, expected_turn_id, expect_structured) {
        Some(parsed) => ResponseFile::Ready(parsed),
        None => ResponseFile::Unusable {
            reason: "it is empty".to_string(),
            content,
        },
    }
}

const REQUEST_FILE: &str = "request.json";
const BRIDGE_LOG_FILE: &str = "bridge.log";
const BRIDGE_LOG_MAX_BYTES: u64 = 1024 * 1024;
const REJECTED_REPLY_FILE: &str = "response.rejected.json";

/// Appends one line to `<bridge_dir>/bridge.log`: epoch milliseconds (the clock turn ids use),
/// the turn id and the event. The previous log is kept as `bridge.log.old` once it passes 1 MiB.
fn append_bridge_log(bridge_dir: &Path, turn_id: &str, event: &str) {
    use std::io::Write;
    let path = bridge_dir.join(BRIDGE_LOG_FILE);
    if fs::metadata(&path)
        .map(|m| m.len() > BRIDGE_LOG_MAX_BYTES)
        .unwrap_or(false)
    {
        let _ = fs::rename(&path, bridge_dir.join(format!("{BRIDGE_LOG_FILE}.old")));
    }
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let event = event.replace('\n', " | ");
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{ms} {turn_id} {event}");
    }
}

#[async_trait]
impl ModelTurnDriver for BridgeDriver {
    async fn next_turn(
        &self,
        system_prompt: &str,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<ModelTurnResponse> {
        self.hold_display(self.cfg.timeout_secs + DISPLAY_HOLD_MARGIN_SECS)
            .await;
        let reply = self.await_reply(system_prompt, messages, tools).await;
        match &reply {
            Ok(reply) if !reply.tool_calls.is_empty() => {
                self.hold_display(DISPLAY_HOLD_BETWEEN_TURNS_SECS).await;
            }
            _ => self.release_display().await,
        }
        reply
    }
}

impl BridgeDriver {
    /// Keeps the Mac's display awake for up to `secs`, replacing any earlier hold. Does nothing
    /// off macOS or when no nudge command drives a desktop app.
    async fn hold_display(&self, secs: u64) {
        if !cfg!(target_os = "macos") || self.cfg.nudge_cmd.is_none() {
            return;
        }
        let hold = Command::new(DISPLAY_HOLD_CMD)
            .arg("-d")
            .arg("-t")
            .arg(secs.to_string())
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok();
        *self.display_hold.lock().await = hold;
    }

    async fn release_display(&self) {
        self.display_hold.lock().await.take();
    }

    /// What `NUDGE_RETRY_PAUSES` gives for the pause after the `failed`-th failure in a row.
    fn retry_pause(&self, failed: u32) -> Duration {
        let step = (failed.max(1) as usize - 1).min(NUDGE_RETRY_PAUSES.len() - 1);
        self.retry_pause_unit * NUDGE_RETRY_PAUSES[step]
    }

    /// Publishes one turn, gets it to the desktop agent and waits for its reply.
    ///
    /// The turn reaches the agent in one of two ways. A reply tool that is still waiting after
    /// the previous turn's reply takes it with `GET /turn/next`, and nothing is typed into the
    /// app. Otherwise the nudge command types it in. A nudge that fails before the turn has
    /// reached the agent is run again while that can help (`NudgeFailure::retry`), and only a
    /// failure that running again cannot cure ends the turn. A turn that has reached the agent
    /// and draws no usable reply within the stall window is nudged again, up to `MAX_RENUDGES`
    /// times, whichever way it got there.
    async fn await_reply(
        &self,
        system_prompt: &str,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<ModelTurnResponse> {
        let expect_structured = !tools.is_empty();
        let schema = if expect_structured {
            Some(turn_output_json_schema())
        } else {
            None
        };
        let rendered_prompt = render_turn_prompt(Some(system_prompt), messages, tools);
        let turn_id = next_turn_id();
        let req_path = self.request_file();
        let resp_path = self.response_file();
        let bridge_dir = self.cfg.bridge_dir.clone();
        let log = |event: &str| append_bridge_log(&bridge_dir, &turn_id, event);

        let _ = fs::remove_file(&resp_path);

        let base_url = self.base_url();
        let reply_url = if base_url.is_empty() {
            String::new()
        } else {
            format!("{base_url}/turn/{turn_id}/reply")
        };

        let request = BridgeTurnRequest {
            turn_id: turn_id.clone(),
            model: self.cfg.model.clone(),
            expect_structured,
            system_prompt: system_prompt.to_string(),
            prompt: rendered_prompt,
            schema,
            reply_url,
            reply_file: resp_path.display().to_string(),
        };

        write_atomic(&req_path, &serde_json::to_string_pretty(&request)?)?;
        log(&format!(
            "start: prompt {} bytes, structured={expect_structured}",
            request.prompt.len()
        ));

        let nudge_target = self.cfg.nudge_cmd.clone().map(|cmd| NudgeTarget {
            cmd,
            turn_id: turn_id.clone(),
            chat_key: self.cfg.chat_key.clone(),
            base_url: self.base_url(),
            request_file: req_path.clone(),
            response_file: resp_path.clone(),
            model: self.cfg.model.clone(),
        });

        let offered_at = self.state.lock().await.offered_at.take();
        let offer_live = offered_at.is_some_and(|at| {
            tokio::time::Instant::now().duration_since(at)
                < Duration::from_secs(self.cfg.chain_secs)
        });
        let handover_file = match (self.cfg.publish_cmd.as_deref(), nudge_target.as_ref()) {
            (None, _) => Some(req_path.clone()),
            (Some(publish_cmd), Some(target)) if offer_live => {
                match run_publish(publish_cmd, target).await {
                    Ok(path) => Some(path),
                    Err(err) => {
                        log(&format!("not handed over, publish failed: {err}"));
                        None
                    }
                }
            }
            _ => None,
        };

        let started = tokio::time::Instant::now();
        let (reply_tx, mut reply_rx) = oneshot::channel::<String>();
        let waiters = {
            let mut st = self.state.lock().await;
            st.pending = Some(PendingTurn {
                request: request.clone(),
                claimed_at: None,
                nudging: false,
                handover_file,
                reply_tx: Some(reply_tx),
            });
            Arc::clone(&st.waiters)
        };
        let spawn_nudge = |target: &NudgeTarget, reason: Option<String>| {
            let target = target.clone();
            tokio::spawn(async move { run_nudge(&target, reason.as_deref()).await })
        };

        let deadline = started + Duration::from_secs(self.cfg.timeout_secs);
        let stall = (self.cfg.stall_secs > 0).then(|| Duration::from_secs(self.cfg.stall_secs));
        let handover = if offer_live {
            WAITER_HANDOVER
        } else {
            Duration::ZERO
        };

        // The nudge that is running, and whether it nudges a turn the agent already has.
        let mut running: Option<(JoinHandle<Result<String, NudgeFailure>>, bool)> = None;
        let mut next_nudge_at =
            started + Duration::from_millis(self.cfg.nudge_delay_ms).max(handover);
        // A reply tool that is waiting takes the turn within `WAITER_POLL`; past this point the
        // turn is nudged whether one is counted or not.
        let waiter_given_up_at = next_nudge_at + WAITER_HANDOVER;
        // When the turn last reached the agent, by a nudge or by a client taking it over HTTP.
        let mut delivered_at: Option<tokio::time::Instant> = None;
        let mut delivered = false;
        let mut claim_seen: Option<tokio::time::Instant> = None;
        let mut failed_nudges = 0u32;
        let mut fatal_nudge: Option<String> = None;
        let mut last_nudge_failure: Option<String> = None;
        let mut renudges = 0u32;
        let mut renudge_failures: Vec<String> = Vec::new();
        let mut unusable: Option<(String, tokio::time::Instant)> = None;
        let mut kept_rejected = false;

        let mut poll = tokio::time::interval(Duration::from_millis(80));
        let mut raw_reply: Option<String> = None;
        let mut response_file_note = String::new();

        loop {
            tokio::select! {
                res = &mut reply_rx => {
                    if let Ok(body) = res {
                        raw_reply = Some(body);
                        break;
                    }
                }
                _ = poll.tick() => {
                    let now = tokio::time::Instant::now();
                    if running.as_ref().is_some_and(|(run, _)| run.is_finished())
                        && let Some((run, again)) = running.take()
                    {
                        let label = if again { "renudge" } else { "nudge" };
                        let outcome = run.await.unwrap_or_else(|err| {
                            Err(NudgeFailure { code: None, message: format!("the nudge did not finish: {err}") })
                        });
                        match outcome {
                            Ok(out) => {
                                delivered_at = Some(now);
                                delivered = true;
                                log(&format!("{label} sent: {out}"));
                            }
                            Err(failure) if again || delivered => {
                                log(&format!("{label} failed: {}", failure.message));
                                renudge_failures.push(failure.message);
                            }
                            Err(failure) => {
                                failed_nudges += 1;
                                let run_again = match failure.retry() {
                                    NudgeRetry::WhileTurnLasts => true,
                                    NudgeRetry::Limited => failed_nudges <= MAX_NUDGE_RETRIES,
                                    NudgeRetry::Never => false,
                                };
                                if run_again {
                                    let pause = self.retry_pause(failed_nudges);
                                    next_nudge_at = now + pause;
                                    log(&format!("nudge failed, trying again in {pause:?}: {}", failure.message));
                                } else {
                                    log(&format!("nudge failed: {}", failure.message));
                                    fatal_nudge = Some(failure.message.clone());
                                }
                                last_nudge_failure = Some(failure.message);
                            }
                        }
                    }

                    let mut retry_reason: Option<String> = None;
                    match read_response_file(&resp_path, &turn_id, expect_structured) {
                        ResponseFile::Ready(parsed) => {
                            let _ = fs::remove_file(&resp_path);
                            let _ = fs::remove_file(&req_path);
                            if let Some((run, _)) = running.take() {
                                run.abort();
                            }
                            self.state.lock().await.pending = None;
                            log(&format!("reply taken from response.json after {renudges} renudge(s)"));
                            return Ok(parsed);
                        }
                        ResponseFile::Unusable { content, reason } => {
                            response_file_note = format!(" | response.json was not used: {reason}");
                            match &unusable {
                                Some((seen, since)) if *seen == content => {
                                    if now.duration_since(*since) >= UNUSABLE_REPLY_SETTLE {
                                        retry_reason = Some(format!(
                                            "the reply in {} was not used: {reason}. Write the reply again as one valid JSON object",
                                            resp_path.display()
                                        ));
                                    }
                                }
                                _ => unusable = Some((content, now)),
                            }
                        }
                        ResponseFile::Missing => {
                            unusable = None;
                            if let (Some(stall), Some(delivered_at)) = (stall, delivered_at)
                                && now.duration_since(delivered_at) >= stall
                            {
                                retry_reason = Some(format!(
                                    "no reply has reached {} {}s after this turn was sent. Write the reply file now",
                                    resp_path.display(),
                                    stall.as_secs()
                                ));
                            }
                        }
                    }

                    let mut st = self.state.lock().await;
                    let claimed_at = st.pending.as_ref().and_then(|p| p.claimed_at);
                    if let Some(claimed_at) = claimed_at
                        && claim_seen != Some(claimed_at)
                    {
                        claim_seen = Some(claimed_at);
                        delivered_at = Some(claimed_at);
                        delivered = true;
                        log("handed over through GET /turn/next, no nudge");
                    }

                    if running.is_none()
                        && let Some(target) = nudge_target.as_ref()
                    {
                        if !delivered {
                            let waiter_due = failed_nudges == 0
                                && now < waiter_given_up_at
                                && waiters.load(Ordering::SeqCst) > 0;
                            if fatal_nudge.is_none() && now >= next_nudge_at && !waiter_due {
                                if let Some(pending) = st.pending.as_mut() {
                                    pending.nudging = true;
                                }
                                running = Some((spawn_nudge(target, None), false));
                            }
                        } else if let Some(reason) = retry_reason
                            && renudges < MAX_RENUDGES
                        {
                            if let Some((content, _)) = unusable.take() {
                                let _ = fs::write(bridge_dir.join(REJECTED_REPLY_FILE), content);
                                let _ = fs::remove_file(&resp_path);
                                kept_rejected = true;
                            }
                            renudges += 1;
                            delivered_at = None;
                            if let Some(pending) = st.pending.as_mut() {
                                pending.claimed_at = None;
                                pending.nudging = true;
                            }
                            log(&format!("renudge {renudges}/{MAX_RENUDGES}: {reason}"));
                            running = Some((spawn_nudge(target, Some(reason)), true));
                        }
                    }

                    drop(st);
                    if fatal_nudge.is_some() || now >= deadline {
                        break;
                    }
                }
            }
        }

        // A reply can arrive between two ticks, before the tick that would have logged how the
        // turn reached the agent.
        if let Some((run, again)) = running.take() {
            if !run.is_finished() {
                run.abort();
            } else if let Ok(Ok(out)) = run.await {
                log(&format!(
                    "{} sent: {out}",
                    if again { "renudge" } else { "nudge" }
                ));
            }
        }
        let _ = fs::remove_file(&req_path);
        let claimed_at = self
            .state
            .lock()
            .await
            .pending
            .take()
            .and_then(|p| p.claimed_at);
        if claimed_at.is_some() && claimed_at != claim_seen {
            log("handed over through GET /turn/next, no nudge");
        }

        if raw_reply.is_none()
            && let Some(err) = fatal_nudge
        {
            let attempts = if failed_nudges > 1 {
                format!(" (after {failed_nudges} attempts)")
            } else {
                String::new()
            };
            return Err(anyhow!(
                "desktop bridge could not nudge the desktop agent for `{turn_id}`, so no reply will come{attempts}: {err} | log: {}",
                bridge_dir.join(BRIDGE_LOG_FILE).display()
            ));
        }

        let Some(body) = raw_reply else {
            let nudge_note = if self.cfg.nudge_cmd.is_none() {
                " | nudge is OFF (configure in TUI with `/bridge nudge notify` or `/bridge nudge cmd <command>`)"
            } else {
                ""
            };
            let never_nudged_note = match (&last_nudge_failure, delivered) {
                (Some(err), false) => format!(
                    " | the turn never reached the desktop agent: {failed_nudges} nudge(s) failed, the last with: {err}"
                ),
                _ => String::new(),
            };
            let renudge_note = if renudges == 0 {
                String::new()
            } else {
                format!(" | nudged again {renudges} time(s)")
            };
            let failures_note: String = renudge_failures
                .iter()
                .map(|e| format!(" | a renudge failed: {e}"))
                .collect();
            let rejected_note = if kept_rejected {
                format!(
                    " | the rejected reply is kept in {}",
                    bridge_dir.join(REJECTED_REPLY_FILE).display()
                )
            } else {
                String::new()
            };
            let message = format!(
                "desktop bridge timed out after {}s waiting for reply to `{}` (POST {} or write {}){}{}{}{}{}{} | log: {}",
                self.cfg.timeout_secs,
                turn_id,
                request.reply_url,
                request.reply_file,
                response_file_note,
                never_nudged_note,
                renudge_note,
                failures_note,
                rejected_note,
                nudge_note,
                bridge_dir.join(BRIDGE_LOG_FILE).display()
            );
            log(&format!("timed out: {message}"));
            return Err(anyhow!(message));
        };

        log("reply taken from HTTP POST");
        parse_bridge_reply(&body, &turn_id, expect_structured).ok_or_else(|| {
            anyhow!("desktop bridge received empty or mismatched reply for `{turn_id}`")
        })
    }
}

/// Why a reply posted to the bridge cannot be taken, so the poster is told at once and the turn
/// stays open for a corrected reply; `None` when it can be taken.
fn reply_body_problem(body: &str, turn_id: &str, expect_structured: bool) -> Option<String> {
    let reply = match serde_json::from_str::<Value>(strip_markdown_json_fence(body)) {
        Ok(Value::Object(reply)) => reply,
        Ok(_) => return Some("the reply is not a JSON object".to_string()),
        Err(err) => return Some(format!("the reply is not valid JSON ({err})")),
    };
    if let Some(reply_turn_id) = reply.get("turn_id").and_then(Value::as_str)
        && !reply_turn_id.trim().is_empty()
        && reply_turn_id.trim() != turn_id
    {
        return Some(format!(
            "the reply carries turn_id `{reply_turn_id}`, this turn is `{turn_id}`"
        ));
    }
    if reply.get("text").is_some_and(|t| !t.is_string()) {
        return Some("`text` must be a string".to_string());
    }
    let calls = match reply.get("tool_calls") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(calls)) => calls.as_slice(),
        Some(_) => return Some("`tool_calls` must be an array".to_string()),
    };
    if reply.get("text").is_none() && reply.get("tool_calls").is_none() {
        return Some("the reply has neither `text` nor `tool_calls`".to_string());
    }
    if !expect_structured && !calls.is_empty() {
        return Some(
            "this turn offers no tools: put the answer in `text` and leave `tool_calls` empty"
                .to_string(),
        );
    }
    for (index, call) in calls.iter().enumerate() {
        let name_ok = call
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|n| !n.trim().is_empty());
        if !name_ok {
            return Some(format!("tool_calls[{index}] has no `name`"));
        }
        let arguments_ok = match call.get("arguments") {
            Some(Value::Object(_)) => true,
            Some(Value::String(raw)) => {
                matches!(serde_json::from_str::<Value>(raw), Ok(Value::Object(_)))
            }
            _ => false,
        };
        if !arguments_ok {
            return Some(format!(
                "tool_calls[{index}] (`{}`) needs `arguments` as a JSON object",
                call["name"].as_str().unwrap_or("")
            ));
        }
    }
    None
}

/// The value of `name` in a query string such as `after=turn-1-1&wait=12`.
fn query_value<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

/// Whether a reply that passed `reply_body_problem` asks for tools.
fn reply_asks_for_tools(body: &str) -> bool {
    serde_json::from_str::<Value>(strip_markdown_json_fence(body))
        .ok()
        .and_then(|reply| {
            reply
                .get("tool_calls")
                .and_then(Value::as_array)
                .map(|calls| !calls.is_empty())
        })
        .unwrap_or(false)
}

/// Answers `GET /turn/next`: the pending turn that still wants a reply, marked as taken, or 204.
/// With `after` and `wait`, the caller is a reply tool that has just handed over the reply for
/// turn `after`: it stays up to `wait` seconds, never longer than the bridge's `chain_secs`, for
/// the turn that follows, and is handed that turn only while nothing else has it, so a turn that
/// is being nudged or that another client took is not worked on twice. Such a caller is told
/// which turn it is and where its request file is, not the request itself.
async fn take_next_turn(
    state: &Arc<Mutex<BridgeState>>,
    after: Option<&str>,
    wait_secs: u64,
) -> Result<(u16, String)> {
    let mut waiting: Option<(Waiting, tokio::time::Instant)> = None;
    loop {
        {
            let mut st = state.lock().await;
            let now = tokio::time::Instant::now();
            if let Some(pending) = st.pending.as_mut()
                && pending.reply_tx.is_some()
                && Some(pending.request.turn_id.as_str()) != after
            {
                let body = match (after, pending.handover_file.as_ref()) {
                    (None, _) => Some(serde_json::to_string(&pending.request)?),
                    (Some(_), Some(request_file)) if pending.claimed_at.is_none() && !pending.nudging => {
                        Some(json!({"turn_id": pending.request.turn_id, "request_file": request_file}).to_string())
                    }
                    _ => None,
                };
                if let Some(body) = body {
                    pending.claimed_at.get_or_insert(now);
                    return Ok((200, body));
                }
            }
            let wait = if after.is_some() {
                wait_secs.min(st.chain_secs)
            } else {
                0
            };
            match &waiting {
                Some((_, until)) if now < *until => {}
                None if wait > 0 => {
                    waiting = Some((Waiting::start(&st.waiters), now + Duration::from_secs(wait)));
                }
                _ => return Ok((204, String::new())),
            }
        }
        tokio::time::sleep(WAITER_POLL).await;
    }
}

async fn dispatch_http_request(
    method: &str,
    target: &str,
    body: String,
    state: &Arc<Mutex<BridgeState>>,
) -> Result<(u16, String)> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    match (method, path) {
        ("GET", "/health") => {
            let dir = state.lock().await.bridge_dir.display().to_string();
            Ok((200, json!({"status": "ok", "bridge_dir": dir}).to_string()))
        }
        ("GET", "/turn/next") => {
            let wait_secs = query_value(query, "wait")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0);
            take_next_turn(state, query_value(query, "after"), wait_secs).await
        }
        ("POST", p) if p == "/reply" || (p.starts_with("/turn/") && p.ends_with("/reply")) => {
            let url_turn_id = p
                .strip_prefix("/turn/")
                .and_then(|s| s.strip_suffix("/reply"));
            let mut st = state.lock().await;
            let repeated = url_turn_id.is_some() && st.last_accepted.as_deref() == url_turn_id;
            let repeated_answer = || {
                json!({"status": "accepted", "turn_id": url_turn_id, "repeated": true}).to_string()
            };
            let chain_secs = st.chain_secs;
            let Some(pending) = st.pending.as_mut() else {
                if repeated {
                    return Ok((200, repeated_answer()));
                }
                return Ok((409, r#"{"error":"no pending turn"}"#.to_string()));
            };
            if let Some(tid) = url_turn_id
                && tid != pending.request.turn_id
            {
                if repeated {
                    return Ok((200, repeated_answer()));
                }
                let err = json!({
                    "error": "turn_id mismatch",
                    "expected": pending.request.turn_id,
                    "got": tid
                })
                .to_string();
                return Ok((409, err));
            }
            let accepted_id = pending.request.turn_id.clone();
            if let Some(problem) =
                reply_body_problem(&body, &accepted_id, pending.request.expect_structured)
            {
                let bridge_dir = st.bridge_dir.clone();
                append_bridge_log(
                    &bridge_dir,
                    &accepted_id,
                    &format!("POST reply refused: {problem}"),
                );
                return Ok((
                    400,
                    json!({"error": problem, "turn_id": accepted_id}).to_string(),
                ));
            }
            let wait_next_secs = if reply_asks_for_tools(&body) {
                chain_secs
            } else {
                0
            };
            if let Some(tx) = pending.reply_tx.take() {
                let _ = tx.send(body);
            }
            st.last_accepted = Some(accepted_id.clone());
            st.offered_at = (wait_next_secs > 0).then(tokio::time::Instant::now);
            Ok((
                200,
                json!({"status": "accepted", "turn_id": accepted_id, "wait_next_secs": wait_next_secs}).to_string(),
            ))
        }
        _ => Ok((404, r#"{"error":"not found"}"#.to_string())),
    }
}

async fn handle_http_connection(
    mut stream: TcpStream,
    state: Arc<Mutex<BridgeState>>,
) -> Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let header_end;

    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = find_header_end(&buf) {
            header_end = pos;
            break;
        }
        if buf.len() > 64 * 1024 {
            write_http_response(
                &mut stream,
                431,
                "application/json",
                r#"{"error":"headers too large"}"#,
            )
            .await?;
            return Ok(());
        }
    }

    let header_str = String::from_utf8_lossy(&buf[..header_end]).into_owned();
    let mut lines = header_str.lines();
    let request_line = lines.next().unwrap_or("");
    let mut req_parts = request_line.split_whitespace();
    let method = req_parts.next().unwrap_or("");
    let target = req_parts.next().unwrap_or("/");

    let mut content_length: usize = 0;
    for line in lines {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = v.trim().parse().unwrap_or(0);
        }
    }

    if content_length > MAX_HTTP_BODY_BYTES {
        write_http_response(
            &mut stream,
            413,
            "application/json",
            r#"{"error":"body too large"}"#,
        )
        .await?;
        return Ok(());
    }

    let body_start = header_end + 4;
    while buf.len() < body_start + content_length {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body_end = (body_start + content_length).min(buf.len());
    let body = String::from_utf8_lossy(&buf[body_start..body_end]).to_string();

    // A client that hangs up while it waits for the next turn must not be handed one: its
    // request is complete, so anything the socket yields now is the client leaving.
    let waits = target
        .split_once('?')
        .is_some_and(|(_, query)| query_value(query, "wait").is_some());
    let (status, resp_body) = if waits {
        tokio::select! {
            answer = dispatch_http_request(method, target, body, &state) => answer?,
            _ = stream.read(&mut chunk) => return Ok(()),
        }
    } else {
        dispatch_http_request(method, target, body, &state).await?
    };
    write_http_response(&mut stream, status, "application/json", &resp_body).await?;
    Ok(())
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TurnPolicyBridge;
    use crate::config::HarnessConfig;
    use crate::kernel_run::run_with_driver;
    use codebox_runtime::TurnProfile;

    #[tokio::test(flavor = "multi_thread")]
    async fn http_dispatcher_handles_health_poll_mismatch_and_multi_turn_reply() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_http_bridge_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::write(dir.join("Source/Engine.cpp"), "void Engine::render() {}\n").unwrap();

        let driver = BridgeDriver::start(BridgeConfig {
            port: 0,
            bridge_dir: dir.join(".codebox/bridge"),
            model: "gemini-4-neon".into(),
            chat_key: "test-chat".into(),
            timeout_secs: 15,
            nudge_cmd: None,
            nudge_delay_ms: 5000,
            stall_secs: 0,
            chain_secs: 0,
            publish_cmd: None,
        })
        .await
        .unwrap();
        let state = Arc::clone(&driver.state);

        let (health_status, _) = dispatch_http_request("GET", "/health", String::new(), &state)
            .await
            .unwrap();
        assert_eq!(health_status, 200);

        let (idle_status, _) = dispatch_http_request("GET", "/turn/next", String::new(), &state)
            .await
            .unwrap();
        assert_eq!(idle_status, 204);

        let client = tokio::spawn(async move {
            let mut turn_num = 0;
            loop {
                tokio::time::sleep(Duration::from_millis(30)).await;
                let (status, body) =
                    dispatch_http_request("GET", "/turn/next", String::new(), &state)
                        .await
                        .unwrap();
                if status != 200 {
                    continue;
                }
                let req: BridgeTurnRequest = serde_json::from_str(&body).unwrap();
                turn_num += 1;

                // Verify turn_id mismatch returns 409 Conflict.
                let (mismatch_status, _) =
                    dispatch_http_request("POST", "/turn/wrong-id/reply", "{}".to_string(), &state)
                        .await
                        .unwrap();
                assert_eq!(mismatch_status, 409);

                let reply_json = if turn_num == 1 {
                    json!({
                        "turn_id": req.turn_id,
                        "text": "Searching for render.",
                        "tool_calls": [{"name": "search", "arguments": {"pattern": "render"}}]
                    })
                    .to_string()
                } else {
                    json!({
                        "turn_id": req.turn_id,
                        "text": "Found Engine::render at Source/Engine.cpp:1.",
                        "tool_calls": []
                    })
                    .to_string()
                };
                let (post_status, _) = dispatch_http_request(
                    "POST",
                    &format!("/turn/{}/reply", req.turn_id),
                    reply_json,
                    &state,
                )
                .await
                .unwrap();
                assert_eq!(post_status, 200);
                if turn_num == 2 {
                    break;
                }
            }
        });

        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "find Engine::render",
            "cxx",
        ));
        let driver = Arc::new(driver);
        let res = run_with_driver(
            driver.clone(),
            "sess-bridge-http",
            "find Engine::render",
            cfg,
            policy,
        )
        .await
        .unwrap();

        client.await.unwrap();
        assert_eq!(res.turns_executed, 2);
        assert!(res.response.contains("Source/Engine.cpp:1"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn file_drop_bridge_invokes_nudge_hook_and_accepts_response_file() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_file_bridge_{stamp}"));
        let bridge_dir = dir.join(".codebox/bridge");
        fs::create_dir_all(&bridge_dir).unwrap();

        let nudge_log = dir.join("nudged.txt");
        let nudge_cmd = format!(
            r#"printf '%s\n' "$CODEBOX_BRIDGE_TURN_ID" > "{}" && printf '{{"turn_id":"%s","text":"Replied from desktop Neon via file bridge.","tool_calls":[]}}' "$CODEBOX_BRIDGE_TURN_ID" > "$CODEBOX_BRIDGE_RESPONSE_FILE""#,
            nudge_log.display()
        );

        let driver = BridgeDriver::start(BridgeConfig {
            port: 0,
            bridge_dir: bridge_dir.clone(),
            model: "gemini-4-neon".into(),
            chat_key: "test-chat".into(),
            timeout_secs: 15,
            nudge_cmd: Some(nudge_cmd),
            nudge_delay_ms: 80,
            stall_secs: 0,
            chain_secs: 0,
            publish_cmd: None,
        })
        .await
        .unwrap();

        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "summarize architecture",
            "general",
        ));
        let driver = Arc::new(driver);
        let res = run_with_driver(
            driver.clone(),
            "sess-bridge-file",
            "summarize architecture",
            cfg,
            policy,
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 1);
        assert!(
            res.response
                .contains("Replied from desktop Neon via file bridge.")
        );
        assert!(nudge_log.is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    async fn start_file_drop_driver(
        name: &str,
        nudge_cmd: &str,
        timeout_secs: u64,
    ) -> (PathBuf, BridgeDriver) {
        start_file_drop_driver_with_stall(name, nudge_cmd, timeout_secs, 0).await
    }

    async fn start_file_drop_driver_with_stall(
        name: &str,
        nudge_cmd: &str,
        timeout_secs: u64,
        stall_secs: u64,
    ) -> (PathBuf, BridgeDriver) {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_{name}_{stamp}"));
        let mut driver = BridgeDriver::start(BridgeConfig {
            port: 0,
            bridge_dir: dir.join(".codebox/bridge"),
            model: "gemini-4-neon".into(),
            chat_key: "test-chat".into(),
            timeout_secs,
            nudge_cmd: Some(nudge_cmd.to_string()),
            nudge_delay_ms: 50,
            stall_secs,
            chain_secs: 5,
            publish_cmd: None,
        })
        .await
        .unwrap();
        driver.retry_pause_unit = Duration::from_millis(10);
        (dir, driver)
    }

    /// A nudge command that fails with `code` until it has run `failures` times, then replies.
    fn nudge_failing_first(failures: u32, code: i32) -> String {
        format!(
            r#"tries="$(dirname "$CODEBOX_BRIDGE_REQUEST_FILE")/tries"; printf x >> "$tries"; if [ "$(wc -c < "$tries")" -le {failures} ]; then echo 'window not ready' >&2; exit {code}; fi; printf '{{"turn_id":"%s","text":"reply after retries","tool_calls":[]}}' "$CODEBOX_BRIDGE_TURN_ID" > "$CODEBOX_BRIDGE_RESPONSE_FILE""#
        )
    }

    fn search_tool() -> [ToolDefinition; 1] {
        [ToolDefinition::new(
            "search".try_into().unwrap(),
            "Search the workspace",
            json!({"type": "object", "properties": {"pattern": {"type": "string"}}}),
        )]
    }

    /// The id of the turn the driver is waiting on, once it is not `after`.
    async fn pending_turn_id(state: &Arc<Mutex<BridgeState>>, after: Option<&str>) -> String {
        loop {
            tokio::time::sleep(Duration::from_millis(10)).await;
            if let Some(p) = state.lock().await.pending.as_ref()
                && p.reply_tx.is_some()
                && Some(p.request.turn_id.as_str()) != after
            {
                return p.request.turn_id.clone();
            }
        }
    }

    const ASKS_FOR_A_TOOL: &str = r#"{"text":"note","tool_calls":[{"id":"call_1","name":"search","arguments":{"pattern":"render"}}]}"#;
    /// Records each nudge's turn id, and whether it was a renudge, in `nudges.txt`.
    const RECORD_NUDGE: &str = r#"printf '%s %s\n' "$CODEBOX_BRIDGE_TURN_ID" "${CODEBOX_BRIDGE_RETRY_REASON:+again}" >> "$(dirname "$CODEBOX_BRIDGE_REQUEST_FILE")/nudges.txt""#;

    fn nudges(dir: &Path) -> Vec<String> {
        fs::read_to_string(dir.join(".codebox/bridge/nudges.txt"))
            .unwrap_or_default()
            .lines()
            .map(|line| line.trim().to_string())
            .collect()
    }

    #[tokio::test]
    async fn nudge_that_cannot_work_as_set_up_ends_the_turn_at_once() {
        let (dir, driver) = start_file_drop_driver(
            "nudge_fail",
            "echo 'Accessibility permission denied' >&2; exit 2",
            20,
        )
        .await;

        let started = std::time::Instant::now();
        let err = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap_err();

        assert!(format!("{err:#}").contains("Accessibility permission denied"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn failed_nudge_is_run_again_until_the_turn_gets_its_reply() {
        let (dir, driver) = start_file_drop_driver(
            "nudge_retry",
            &nudge_failing_first(MAX_NUDGE_RETRIES, 7),
            20,
        )
        .await;

        let reply = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap();

        assert_eq!(reply.text, "reply after retries");
        let log = fs::read_to_string(dir.join(".codebox/bridge").join(BRIDGE_LOG_FILE)).unwrap();
        assert_eq!(
            log.matches("nudge failed, trying again in").count(),
            MAX_NUDGE_RETRIES as usize,
            "{log}"
        );
        assert!(log.contains("window not ready"), "{log}");
        assert!(log.contains("nudge sent"), "{log}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn nudge_that_keeps_failing_ends_the_turn_after_its_retries() {
        let (dir, driver) =
            start_file_drop_driver("nudge_gives_up", &nudge_failing_first(99, 7), 20).await;

        let err = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap_err();
        let err = format!("{err:#}");

        assert!(err.contains("could not nudge"), "{err}");
        assert!(
            err.contains(&format!("after {} attempts", MAX_NUDGE_RETRIES + 1)),
            "{err}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn nudge_refused_by_a_locked_screen_is_run_again_for_as_long_as_the_turn_lasts() {
        let locked_runs = MAX_NUDGE_RETRIES + 3;
        let (dir, driver) =
            start_file_drop_driver("nudge_locked", &nudge_failing_first(locked_runs, 8), 20).await;

        let reply = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap();

        assert_eq!(reply.text, "reply after retries");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn next_turn_is_handed_to_the_waiting_reply_tool_without_a_nudge() {
        let (dir, driver) = start_file_drop_driver("chain", RECORD_NUDGE, 20).await;
        let state = Arc::clone(&driver.state);
        let driver = Arc::new(driver);
        let ask = |driver: Arc<BridgeDriver>| {
            tokio::spawn(async move {
                driver
                    .next_turn("system", &[Message::user("hello")], &search_tool())
                    .await
            })
        };

        let first = ask(Arc::clone(&driver));
        let first_id = pending_turn_id(&state, None).await;
        while nudges(&dir).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let (status, answer) = dispatch_http_request(
            "POST",
            &format!("/turn/{first_id}/reply"),
            ASKS_FOR_A_TOOL.into(),
            &state,
        )
        .await
        .unwrap();
        assert_eq!(status, 200);
        assert_eq!(
            serde_json::from_str::<Value>(&answer).unwrap()["wait_next_secs"],
            5
        );
        let waiter = {
            let (state, target) = (
                Arc::clone(&state),
                format!("/turn/next?after={first_id}&wait=5"),
            );
            tokio::spawn(async move {
                dispatch_http_request("GET", &target, String::new(), &state)
                    .await
                    .unwrap()
            })
        };
        assert_eq!(first.await.unwrap().unwrap().tool_calls.len(), 1);

        let second = ask(Arc::clone(&driver));
        let (status, handed) = waiter.await.unwrap();
        assert_eq!(status, 200);
        let handed: Value = serde_json::from_str(&handed).unwrap();
        let second_id = handed["turn_id"].as_str().unwrap().to_string();
        assert_ne!(second_id, first_id);
        assert_eq!(
            handed["request_file"],
            driver.request_file().display().to_string()
        );
        tokio::time::sleep(Duration::from_millis(700)).await;
        let (status, answer) = dispatch_http_request(
            "POST",
            &format!("/turn/{second_id}/reply"),
            r#"{"text":"final"}"#.into(),
            &state,
        )
        .await
        .unwrap();
        assert_eq!(status, 200);
        assert_eq!(
            serde_json::from_str::<Value>(&answer).unwrap()["wait_next_secs"],
            0
        );
        assert_eq!(second.await.unwrap().unwrap().text, "final");

        assert_eq!(nudges(&dir), [first_id], "only the first turn is nudged");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn turn_handed_to_a_reply_tool_that_never_answers_is_nudged_after_the_stall_window() {
        let nudge = format!("{RECORD_NUDGE}; {}", nudge_answering_again("true"));
        let (dir, driver) = start_file_drop_driver_with_stall("chain_lost", &nudge, 30, 1).await;
        let state = Arc::clone(&driver.state);
        let driver = Arc::new(driver);

        let first = {
            let driver = Arc::clone(&driver);
            tokio::spawn(async move {
                driver
                    .next_turn("system", &[Message::user("hello")], &search_tool())
                    .await
            })
        };
        let first_id = pending_turn_id(&state, None).await;
        while nudges(&dir).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        dispatch_http_request(
            "POST",
            &format!("/turn/{first_id}/reply"),
            ASKS_FOR_A_TOOL.into(),
            &state,
        )
        .await
        .unwrap();
        let waiter = {
            let (state, target) = (
                Arc::clone(&state),
                format!("/turn/next?after={first_id}&wait=5"),
            );
            tokio::spawn(async move {
                dispatch_http_request("GET", &target, String::new(), &state)
                    .await
                    .unwrap()
            })
        };
        first.await.unwrap().unwrap();

        let reply = driver
            .next_turn("system", &[Message::user("hello")], &search_tool())
            .await
            .unwrap();

        let (_, handed) = waiter.await.unwrap();
        let second_id = serde_json::from_str::<Value>(&handed).unwrap()["turn_id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(reply.text, "fixed reply");
        assert_eq!(nudges(&dir), [first_id, format!("{second_id} again")]);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Answers the first turn through HTTP with a reply that asks for a tool, leaves a reply
    /// tool waiting for the next turn, and starts that turn. Gives the waiter and the turn.
    async fn second_turn_with_a_waiting_reply_tool(
        driver: &Arc<BridgeDriver>,
        dir: &Path,
    ) -> (
        JoinHandle<(u16, String)>,
        JoinHandle<Result<ModelTurnResponse>>,
    ) {
        let state = Arc::clone(&driver.state);
        let ask = |driver: Arc<BridgeDriver>| {
            tokio::spawn(async move {
                driver
                    .next_turn("system", &[Message::user("hello")], &search_tool())
                    .await
            })
        };
        let first = ask(Arc::clone(driver));
        let first_id = pending_turn_id(&state, None).await;
        while nudges(dir).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        dispatch_http_request(
            "POST",
            &format!("/turn/{first_id}/reply"),
            ASKS_FOR_A_TOOL.into(),
            &state,
        )
        .await
        .unwrap();
        let waiter = {
            let target = format!("/turn/next?after={first_id}&wait=2");
            tokio::spawn(async move {
                dispatch_http_request("GET", &target, String::new(), &state)
                    .await
                    .unwrap()
            })
        };
        first.await.unwrap().unwrap();
        (waiter, ask(Arc::clone(driver)))
    }

    #[tokio::test]
    async fn waiting_reply_tool_is_told_the_file_the_publish_command_names() {
        let (dir, mut driver) = start_file_drop_driver("chain_publish", RECORD_NUDGE, 20).await;
        driver.cfg.publish_cmd =
            Some(r#"printf '/mac/bridge/%s.json' "$CODEBOX_BRIDGE_TURN_ID""#.into());
        let driver = Arc::new(driver);

        let (waiter, second) = second_turn_with_a_waiting_reply_tool(&driver, &dir).await;
        let (status, handed) = waiter.await.unwrap();

        assert_eq!(status, 200);
        let handed: Value = serde_json::from_str(&handed).unwrap();
        let second_id = handed["turn_id"].as_str().unwrap();
        assert_eq!(
            handed["request_file"],
            format!("/mac/bridge/{second_id}.json")
        );
        dispatch_http_request(
            "POST",
            &format!("/turn/{second_id}/reply"),
            r#"{"text":"final"}"#.into(),
            &driver.state,
        )
        .await
        .unwrap();
        second.await.unwrap().unwrap();
        assert_eq!(nudges(&dir).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn turn_whose_request_could_not_be_published_is_nudged_not_handed_over() {
        let nudge = format!("{RECORD_NUDGE}; {}", nudge_answering_again("true"));
        let (dir, mut driver) =
            start_file_drop_driver_with_stall("chain_unpublished", &nudge, 20, 1).await;
        driver.cfg.publish_cmd = Some("echo 'the Mac is not connected' >&2; exit 1".into());
        let driver = Arc::new(driver);

        let (waiter, second) = second_turn_with_a_waiting_reply_tool(&driver, &dir).await;
        let (status, _) = waiter.await.unwrap();
        let reply = second.await.unwrap().unwrap();

        assert_eq!(status, 204);
        assert_eq!(reply.text, "fixed reply");
        let nudged = nudges(&dir);
        assert_eq!(
            nudged.len(),
            3,
            "the second turn is nudged, and again once it stalls: {nudged:?}"
        );
        let log = fs::read_to_string(dir.join(".codebox/bridge").join(BRIDGE_LOG_FILE)).unwrap();
        assert!(log.contains("not handed over, publish failed"), "{log}");
        assert!(log.contains("the Mac is not connected"), "{log}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn turn_being_nudged_is_not_handed_to_a_reply_tool() {
        let (dir, driver) =
            start_file_drop_driver("chain_nudging", &format!("{RECORD_NUDGE}; sleep 2"), 20).await;
        let state = Arc::clone(&driver.state);
        let driver = Arc::new(driver);
        let turn = {
            let driver = Arc::clone(&driver);
            tokio::spawn(async move {
                driver
                    .next_turn("system", &[Message::user("hello")], &[])
                    .await
            })
        };
        let turn_id = pending_turn_id(&state, None).await;
        while nudges(&dir).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        let (late_status, _) = dispatch_http_request(
            "GET",
            "/turn/next?after=turn-0-0&wait=1",
            String::new(),
            &state,
        )
        .await
        .unwrap();
        let (plain_status, _) = dispatch_http_request("GET", "/turn/next", String::new(), &state)
            .await
            .unwrap();

        assert_eq!(late_status, 204);
        assert_eq!(plain_status, 200);
        dispatch_http_request(
            "POST",
            &format!("/turn/{turn_id}/reply"),
            r#"{"text":"final"}"#.into(),
            &state,
        )
        .await
        .unwrap();
        turn.await.unwrap().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn reply_tool_that_hangs_up_while_waiting_is_no_longer_counted() {
        let (dir, driver) = start_file_drop_driver("chain_hangup", "true", 20).await;
        let waiters = Arc::clone(&driver.state.lock().await.waiters);
        let addr = driver.base_url().trim_start_matches("http://").to_string();

        let mut client = TcpStream::connect(&addr).await.unwrap();
        client
            .write_all(b"GET /turn/next?after=turn-0-0&wait=5 HTTP/1.1\r\nHost: bridge\r\n\r\n")
            .await
            .unwrap();
        while waiters.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        drop(client);

        let hung_up = std::time::Instant::now();
        while waiters.load(Ordering::SeqCst) > 0 {
            assert!(
                hung_up.elapsed() < Duration::from_secs(2),
                "the waiter outlived its connection"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn reply_posted_again_after_it_was_taken_is_confirmed_not_refused() {
        let (dir, driver) = start_file_drop_driver("reply_twice", "true", 20).await;
        let state = Arc::clone(&driver.state);
        let driver = Arc::new(driver);
        let turn = {
            let driver = Arc::clone(&driver);
            tokio::spawn(async move {
                driver
                    .next_turn("system", &[Message::user("hello")], &[])
                    .await
            })
        };
        let turn_id = pending_turn_id(&state, None).await;
        let path = format!("/turn/{turn_id}/reply");
        dispatch_http_request("POST", &path, r#"{"text":"final"}"#.into(), &state)
            .await
            .unwrap();
        turn.await.unwrap().unwrap();

        let (again_status, again) =
            dispatch_http_request("POST", &path, r#"{"text":"final"}"#.into(), &state)
                .await
                .unwrap();
        let (other_status, _) = dispatch_http_request(
            "POST",
            "/turn/turn-0-0/reply",
            r#"{"text":"final"}"#.into(),
            &state,
        )
        .await
        .unwrap();

        assert_eq!(again_status, 200, "{again}");
        assert_eq!(other_status, 409);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn display_is_held_through_a_tool_run_and_released_on_a_final_answer() {
        let (dir, driver) = start_file_drop_driver(
            "display_hold",
            r#"asked="$(dirname "$CODEBOX_BRIDGE_REQUEST_FILE")/asked"; if [ -e "$asked" ]; then calls='[]'; else : > "$asked"; calls='[{"id":"call_1","name":"search","arguments":{"pattern":"render"}}]'; fi; printf '{"turn_id":"%s","text":"note","tool_calls":%s}' "$CODEBOX_BRIDGE_TURN_ID" "$calls" > "$CODEBOX_BRIDGE_RESPONSE_FILE""#,
            20,
        )
        .await;
        let tools = [ToolDefinition::new(
            "search".try_into().unwrap(),
            "Search the workspace",
            json!({"type": "object", "properties": {"pattern": {"type": "string"}}}),
        )];

        let asks = driver
            .next_turn("system", &[Message::user("hello")], &tools)
            .await
            .unwrap();
        assert_eq!(asks.tool_calls.len(), 1);
        assert!(driver.display_hold.lock().await.is_some());

        let answers = driver
            .next_turn("system", &[Message::user("hello")], &tools)
            .await
            .unwrap();
        assert!(answers.tool_calls.is_empty());
        assert!(driver.display_hold.lock().await.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn half_written_response_file_is_not_consumed() {
        let (dir, driver) = start_file_drop_driver(
            "partial_reply",
            r#"printf '{"turn_id":"%s","te' "$CODEBOX_BRIDGE_TURN_ID" > "$CODEBOX_BRIDGE_RESPONSE_FILE"; sleep 0.5; printf '{"turn_id":"%s","text":"complete reply","tool_calls":[]}' "$CODEBOX_BRIDGE_TURN_ID" > "$CODEBOX_BRIDGE_RESPONSE_FILE""#,
            10,
        )
        .await;

        let reply = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap();

        assert_eq!(reply.text, "complete reply");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn stale_reply_turn_id_is_named_in_the_timeout_error() {
        let (dir, driver) = start_file_drop_driver(
            "stale_reply",
            r#"printf '{"turn_id":"turn-old-1","text":"old answer","tool_calls":[]}' > "$CODEBOX_BRIDGE_RESPONSE_FILE""#,
            1,
        )
        .await;

        let err = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap_err();

        assert!(format!("{err:#}").contains("turn-old-1"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// A nudge command that answers like the desktop agent: its first reply is `first_reply`
    /// (printf format, `%s` is the turn id); once nudged again it records the retry reason in
    /// `reason.txt` beside the bridge directory and writes a valid reply.
    fn nudge_answering_again(first_reply: &str) -> String {
        format!(
            r#"if [ -z "$CODEBOX_BRIDGE_RETRY_REASON" ]; then {first_reply}; else printf '%s' "$CODEBOX_BRIDGE_RETRY_REASON" > "$(dirname "$CODEBOX_BRIDGE_REQUEST_FILE")/../reason.txt"; printf '{{"turn_id":"%s","text":"fixed reply","tool_calls":[]}}' "$CODEBOX_BRIDGE_TURN_ID" > "$CODEBOX_BRIDGE_RESPONSE_FILE"; fi"#
        )
    }

    #[tokio::test]
    async fn invalid_reply_is_sent_back_with_the_reason_instead_of_waiting_for_the_timeout() {
        let (dir, driver) = start_file_drop_driver(
            "invalid_reply",
            &nudge_answering_again(
                r#"printf '{"turn_id":"%s","text":"path C:\q unescaped","tool_calls":[]}' "$CODEBOX_BRIDGE_TURN_ID" > "$CODEBOX_BRIDGE_RESPONSE_FILE""#,
            ),
            60,
        )
        .await;

        let started = std::time::Instant::now();
        let reply = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap();

        assert_eq!(reply.text, "fixed reply");
        assert!(started.elapsed() < Duration::from_secs(15));
        let bridge_dir = dir.join(".codebox/bridge");
        let reason = fs::read_to_string(dir.join(".codebox/reason.txt")).unwrap();
        assert!(reason.contains("not one valid JSON object"), "{reason}");
        let rejected = fs::read_to_string(bridge_dir.join(REJECTED_REPLY_FILE)).unwrap();
        assert!(rejected.contains("unescaped"));
        let log = fs::read_to_string(bridge_dir.join(BRIDGE_LOG_FILE)).unwrap();
        assert!(log.contains("renudge 1/2"), "{log}");
        assert!(
            log.contains("reply taken from response.json after 1 renudge(s)"),
            "{log}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn reply_for_another_turn_is_sent_back_with_both_turn_ids() {
        let (dir, driver) = start_file_drop_driver(
            "stale_renudge",
            &nudge_answering_again(
                r#"printf '{"turn_id":"turn-old-1","text":"old answer","tool_calls":[]}' > "$CODEBOX_BRIDGE_RESPONSE_FILE""#,
            ),
            60,
        )
        .await;

        let reply = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap();

        assert_eq!(reply.text, "fixed reply");
        let reason = fs::read_to_string(dir.join(".codebox/reason.txt")).unwrap();
        assert!(reason.contains("turn-old-1"), "{reason}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn missing_reply_is_nudged_again_after_the_stall_window() {
        let (dir, driver) = start_file_drop_driver_with_stall(
            "stalled_reply",
            &nudge_answering_again("true"),
            60,
            1,
        )
        .await;

        let started = std::time::Instant::now();
        let reply = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap();

        assert_eq!(reply.text, "fixed reply");
        assert!(started.elapsed() < Duration::from_secs(10));
        let reason = fs::read_to_string(dir.join(".codebox/reason.txt")).unwrap();
        assert!(reason.contains("no reply has reached"), "{reason}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn failed_renudge_does_not_end_the_turn_and_is_named_in_the_timeout_error() {
        let (dir, driver) = start_file_drop_driver(
            "renudge_fail",
            r#"if [ -n "$CODEBOX_BRIDGE_RETRY_REASON" ]; then echo 'chat input busy' >&2; exit 5; fi; printf 'not json' > "$CODEBOX_BRIDGE_RESPONSE_FILE""#,
            6,
        )
        .await;

        let started = std::time::Instant::now();
        let err = driver
            .next_turn("system", &[Message::user("hello")], &[])
            .await
            .unwrap_err();
        let err = format!("{err:#}");

        assert!(started.elapsed() >= Duration::from_secs(6), "{err}");
        assert!(err.contains("timed out"), "{err}");
        assert!(err.contains("a renudge failed"), "{err}");
        assert!(err.contains("chat input busy"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn posted_reply_problems_are_named_and_good_replies_pass() {
        let ok = r#"{"turn_id":"turn-1-1","text":"x","tool_calls":[{"name":"search","arguments":{"pattern":"a"}}]}"#;
        assert_eq!(reply_body_problem(ok, "turn-1-1", true), None);
        assert_eq!(
            reply_body_problem(r#"{"text":"final"}"#, "turn-1-1", false),
            None
        );

        let cases = [
            (r#"{"text":"a\q"}"#, true, "not valid JSON"),
            (r#"{"turn_id":"turn-0-0","text":"x"}"#, true, "turn-0-0"),
            (r#"{"text":"x","tool_calls":{}}"#, true, "must be an array"),
            (
                r#"{"text":"x","tool_calls":[{"arguments":{}}]}"#,
                true,
                "has no `name`",
            ),
            (
                r#"{"text":"x","tool_calls":[{"name":"search","arguments":"pattern"}]}"#,
                true,
                "JSON object",
            ),
            (
                r#"{"text":"x","tool_calls":[{"name":"search","arguments":{}}]}"#,
                false,
                "offers no tools",
            ),
            (r#"{}"#, true, "neither"),
        ];
        for (body, structured, expected) in cases {
            let problem = reply_body_problem(body, "turn-1-1", structured).unwrap_or_default();
            assert!(problem.contains(expected), "{body}: {problem}");
        }
    }

    #[tokio::test]
    async fn refused_post_keeps_the_turn_open_for_a_corrected_reply() {
        let (dir, driver) = start_file_drop_driver("post_refused", "true", 20).await;
        let state = Arc::clone(&driver.state);
        let driver = Arc::new(driver);
        let turn = {
            let driver = Arc::clone(&driver);
            tokio::spawn(async move {
                driver
                    .next_turn("system", &[Message::user("hello")], &[])
                    .await
            })
        };
        let turn_id = loop {
            tokio::time::sleep(Duration::from_millis(20)).await;
            if let Some(p) = state.lock().await.pending.as_ref() {
                break p.request.turn_id.clone();
            }
        };
        let path = format!("/turn/{turn_id}/reply");

        let (bad_status, bad_body) = dispatch_http_request(
            "POST",
            &path,
            r#"{"text":"x","tool_calls":[{"name":"search","arguments":{}}]}"#.into(),
            &state,
        )
        .await
        .unwrap();
        assert_eq!(bad_status, 400);
        assert!(bad_body.contains("offers no tools"), "{bad_body}");

        let (good_status, _) =
            dispatch_http_request("POST", &path, r#"{"text":"corrected"}"#.into(), &state)
                .await
                .unwrap();
        assert_eq!(good_status, 200);
        assert_eq!(turn.await.unwrap().unwrap().text, "corrected");
        let log = fs::read_to_string(dir.join(".codebox/bridge").join(BRIDGE_LOG_FILE)).unwrap();
        assert!(log.contains("POST reply refused"), "{log}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn nudge_script_is_found_from_the_build_directory() {
        let found = discover_nudge_script().unwrap();
        assert!(found.contains(NUDGE_SCRIPT_RELATIVE_PATH));
    }
}
