//! Persistent daemon server and Unix-socket protocol for `codebox-rig`.
//!
//! Splits the harness (`InteractiveSession`, provider drivers, tool loop,
//! session archiving) into a background daemon process so the `ratatui` TUI
//! frontend can hot-reload, recompile, or even crash and reattach without
//! losing the live session, conversation history, or in-flight agent turns.

use anyhow::{Context, Result};
use codebox_cxx::{LanguageBackend, NativeCxxBackend};
use codebox_guardrails::TouchedLinesMap;
use codebox_rig_adapter::{
    DEFAULT_MACOS_NOTIFY_CMD, HeadlessRunOutput, InteractiveSession, ProviderUsageQuery,
    ProviderUsageSnapshot, SessionMetadata, SessionSnapshot, SessionStore,
    compute_sync_provider_usage, fetch_provider_usage, run_nudge_command,
};
use codebox_runtime::PermissionMode;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Mutex, broadcast, mpsc};
use tokio::task::JoinHandle;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EntryKind {
    User,
    Assistant { meta: String },
    System,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatEntry {
    pub kind: EntryKind,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionStatusSnapshot {
    pub project_dir: PathBuf,
    pub provider: String,
    pub model: String,
    pub bridge_nudge_enabled: bool,
    pub last_mode: String,
    pub permission_mode: String,
    pub prompts_completed: usize,
    pub guardrail_interventions: usize,
    pub touched_files: usize,
    pub session_prompt_tokens: u64,
    pub session_completion_tokens: u64,
    pub session_cache_read_tokens: u64,
    pub context_tokens: u64,
    pub context_window: u64,
    pub tokens_estimated: bool,
    #[serde(default)]
    pub provider_usage: Option<ProviderUsageSnapshot>,
    pub busy_label: Option<String>,
    pub busy_elapsed_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonSnapshot {
    pub session_id: String,
    pub status: SessionStatusSnapshot,
    pub entries: Vec<ChatEntry>,
    pub input_history: Vec<String>,
    #[serde(default)]
    pub daemon_fingerprint: u64,
}

/// Fingerprint of the daemon source this binary was built from. A TUI compares it with the
/// running daemon's to tell when the daemon must be restarted rather than the TUI hot-swapped.
pub const DAEMON_FINGERPRINT: u64 = source_fingerprint(include_str!("daemon.rs"));

const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(10);

/// FNV-1a over the source text: stable across builds and toolchains, unlike `DefaultHasher`.
pub const fn source_fingerprint(source: &str) -> u64 {
    let bytes = source.as_bytes();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
        i += 1;
    }
    hash
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ClientCommand {
    SubmitPrompt { prompt: String },
    CancelTurn,
    RunGates,
    ClearTranscriptOnly,
    Shutdown,
    PrepareFullRestart,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DaemonEvent {
    Snapshot(DaemonSnapshot),
    EntryAdded(ChatEntry),
    EntriesReplaced(Vec<ChatEntry>),
    StatusUpdated(SessionStatusSnapshot),
    RestartStateReady { state_path: PathBuf },
    ErrorNotice(String),
    ShuttingDown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiDraftState {
    pub input: String,
    pub cursor_byte: usize,
    pub scroll_offset: u16,
    pub auto_scroll: bool,
    pub hot_reload_enabled: bool,
    #[serde(default)]
    pub reload_notice: Option<String>,
    /// Newest source time the swapped-in binary was built from. The next TUI starts its watcher
    /// here, so an edit saved while that build ran still triggers a rebuild.
    #[serde(default)]
    pub built_from_source_time: Option<SystemTime>,
    /// Active theme name, so a hot-swap keeps the look the user picked.
    #[serde(default)]
    pub theme: Option<String>,
    /// Whether the big working-stage animation was on.
    #[serde(default)]
    pub stage_animation: bool,
}

impl UiDraftState {
    pub fn save(&self, session_id: &str) -> Result<PathBuf> {
        let dir = runtime_dir();
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("ui-draft-{session_id}.json"));
        fs::write(&path, serde_json::to_string(self)?)?;
        Ok(path)
    }

    pub fn load_and_remove(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)?;
        let draft = serde_json::from_str(&raw)?;
        let _ = fs::remove_file(path);
        Ok(draft)
    }
}

#[derive(Serialize, Deserialize)]
pub struct Transcript {
    pub entries: Vec<ChatEntry>,
    pub input_history: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub struct RestartState {
    pub session: SessionSnapshot,
    pub transcript: Transcript,
}

impl RestartState {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)?;
        let state = serde_json::from_str(&raw)?;
        let _ = fs::remove_file(path);
        Ok(state)
    }

    pub fn save(&self) -> Result<PathBuf> {
        let dir = runtime_dir();
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("restart-{}.json", self.session.session_id));
        fs::write(&path, serde_json::to_string(self)?)?;
        Ok(path)
    }
}

pub fn runtime_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("CODEBOX_RUNTIME_DIR")
        && !dir.trim().is_empty()
    {
        return PathBuf::from(dir);
    }
    std::env::temp_dir().join("codebox-rig")
}

pub fn default_socket_path(session_id: &str) -> PathBuf {
    let short: String = session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .rev()
        .take(24)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    runtime_dir().join(format!("d-{short}.sock"))
}

pub fn daemon_log_path(session_id: &str) -> PathBuf {
    runtime_dir().join(format!("daemon-{session_id}.log"))
}

/// Finds the most recently modified live daemon socket in `$TMPDIR/codebox-rig/`.
pub async fn find_latest_live_socket() -> Option<PathBuf> {
    let dir = runtime_dir();
    let mut candidates: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in fs::read_dir(&dir).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("sock") {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            candidates.push((mtime, path));
        }
    }
    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.0));
    for (_, path) in candidates {
        if UnixStream::connect(&path).await.is_ok() {
            return Some(path);
        }
        // Clean up stale socket left behind by an ungraceful termination.
        let _ = fs::remove_file(&path);
    }
    None
}

fn busy_status_text(status: &SessionStatusSnapshot) -> String {
    let busy = status.busy_label.as_deref().unwrap_or("a turn");
    let elapsed_secs = status.busy_elapsed_ms.unwrap_or(0) / 1_000;
    format!(
        "Running {busy} for {elapsed_secs}s; status as of the last turn: dir={} perm={} provider={} model={} prompts={} tokens={} (cache_read={}) context={}/{}",
        status.project_dir.display(),
        status.permission_mode,
        status.provider,
        status.model,
        status.prompts_completed,
        format_compact_tokens(status.session_prompt_tokens + status.session_completion_tokens),
        format_compact_tokens(status.session_cache_read_tokens),
        format_compact_tokens(status.context_tokens),
        format_compact_tokens(status.context_window),
    )
}

pub fn format_compact_tokens(n: u64) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    if n < 100_000 {
        let k = n as f64 / 1_000.0;
        let s = format!("{k:.1}");
        return format!("{}k", s.trim_end_matches(".0"));
    }
    if n < 1_000_000 {
        return format!("{}k", n / 1_000);
    }
    let m = n as f64 / 1_000_000.0;
    let s = format!("{m:.1}");
    format!("{}M", s.trim_end_matches(".0"))
}

/// What the daemon can tell a client without the session lock, which a running turn holds for
/// its whole length: `session_status` is refreshed every time the status is read from the session.
struct DaemonSharedState {
    entries: Vec<ChatEntry>,
    input_history: Vec<String>,
    last_mode: String,
    busy_label: Option<String>,
    busy_since: Option<Instant>,
    shutting_down: bool,
    session_id: String,
    has_custom_base_url: bool,
    provider_usage: Option<ProviderUsageSnapshot>,
    session_status: SessionStatusSnapshot,
}

impl DaemonSharedState {
    fn new(
        session: &InteractiveSession,
        entries: Vec<ChatEntry>,
        input_history: Vec<String>,
    ) -> Self {
        let last_mode = "ready".to_string();
        let has_custom_base_url = session.config().provider.base_url.is_some();
        let provider_usage = compute_sync_provider_usage(&Self::usage_query_from_session(session));
        let session_status =
            Self::read_session_status(session, &last_mode, None, None, provider_usage.clone());
        Self {
            entries,
            input_history,
            last_mode,
            busy_label: None,
            busy_since: None,
            shutting_down: false,
            session_id: session.session_id().to_string(),
            has_custom_base_url,
            provider_usage,
            session_status,
        }
    }

    fn usage_query_from_session(session: &InteractiveSession) -> ProviderUsageQuery {
        ProviderUsageQuery {
            provider: session.config().provider.provider.clone(),
            model: session.config().provider.model.clone(),
            has_custom_base_url: session.config().provider.base_url.is_some(),
            prompts_completed: session.prompts_completed,
            session_prompt_tokens: session.total_prompt_tokens,
            session_completion_tokens: session.total_completion_tokens,
            session_cache_read_tokens: session.total_cache_read_tokens,
        }
    }

    fn usage_query(&self) -> ProviderUsageQuery {
        ProviderUsageQuery {
            provider: self.session_status.provider.clone(),
            model: self.session_status.model.clone(),
            has_custom_base_url: self.has_custom_base_url,
            prompts_completed: self.session_status.prompts_completed,
            session_prompt_tokens: self.session_status.session_prompt_tokens,
            session_completion_tokens: self.session_status.session_completion_tokens,
            session_cache_read_tokens: self.session_status.session_cache_read_tokens,
        }
    }

    fn set_provider_usage(
        &mut self,
        provider: &str,
        usage: Option<ProviderUsageSnapshot>,
    ) -> Option<SessionStatusSnapshot> {
        if self.session_status.provider != provider {
            return None;
        }
        let changed = match (&self.provider_usage, &usage) {
            (Some(a), Some(b)) => {
                a.label != b.label
                    || a.summary != b.summary
                    || a.used_pct != b.used_pct
                    || a.source != b.source
            }
            (None, None) => false,
            _ => true,
        };
        self.provider_usage = usage;
        self.session_status.provider_usage = self.provider_usage.clone();
        if changed {
            Some(self.cached_status())
        } else {
            None
        }
    }

    fn status_from_session(&mut self, session: &InteractiveSession) -> SessionStatusSnapshot {
        if session.config().provider.provider != self.session_status.provider {
            self.provider_usage = None;
        }
        self.has_custom_base_url = session.config().provider.base_url.is_some();
        if let Some(sync_usage) =
            compute_sync_provider_usage(&Self::usage_query_from_session(session))
        {
            self.provider_usage = Some(sync_usage);
        }
        self.session_status = Self::read_session_status(
            session,
            &self.last_mode,
            self.busy_label.clone(),
            self.busy_since,
            self.provider_usage.clone(),
        );
        self.session_status.clone()
    }

    fn cached_status(&self) -> SessionStatusSnapshot {
        SessionStatusSnapshot {
            last_mode: self.last_mode.clone(),
            provider_usage: self.provider_usage.clone(),
            busy_label: self.busy_label.clone(),
            busy_elapsed_ms: self.busy_since.map(|t| t.elapsed().as_millis() as u64),
            ..self.session_status.clone()
        }
    }

    fn snapshot(&self) -> DaemonSnapshot {
        DaemonSnapshot {
            session_id: self.session_id.clone(),
            status: self.cached_status(),
            entries: self.entries.clone(),
            input_history: self.input_history.clone(),
            daemon_fingerprint: DAEMON_FINGERPRINT,
        }
    }

    fn read_session_status(
        session: &InteractiveSession,
        last_mode: &str,
        busy_label: Option<String>,
        busy_since: Option<Instant>,
        provider_usage: Option<ProviderUsageSnapshot>,
    ) -> SessionStatusSnapshot {
        SessionStatusSnapshot {
            project_dir: session.project_dir().to_path_buf(),
            provider: session.config().provider.provider.clone(),
            model: session.config().provider.model.clone(),
            bridge_nudge_enabled: session.bridge_settings().nudge_enabled,
            last_mode: last_mode.to_string(),
            permission_mode: session.permission_mode().as_str().to_string(),
            prompts_completed: session.prompts_completed,
            guardrail_interventions: session.total_guardrail_interventions,
            touched_files: session.touched_files.len(),
            session_prompt_tokens: session.total_prompt_tokens,
            session_completion_tokens: session.total_completion_tokens,
            session_cache_read_tokens: session.total_cache_read_tokens,
            context_tokens: session.context_tokens,
            context_window: session.context_window_tokens(),
            tokens_estimated: session.tokens_estimated,
            provider_usage,
            busy_label,
            busy_elapsed_ms: busy_since.map(|t| t.elapsed().as_millis() as u64),
        }
    }
}

enum DaemonWorkerEvent {
    TurnComplete(Result<Box<HeadlessRunOutput>, String>),
    GatesComplete(Result<String, String>),
}

pub async fn run_daemon(
    session: InteractiveSession,
    restored: Option<Transcript>,
    auto_archive: bool,
    socket_path: PathBuf,
) -> Result<SessionMetadata> {
    if let Some(parent) = socket_path.parent() {
        fs::create_dir_all(parent)?;
    }
    if socket_path.exists() {
        let _ = fs::remove_file(&socket_path);
    }

    let listener = UnixListener::bind(&socket_path)
        .with_context(|| format!("failed to bind daemon socket {}", socket_path.display()))?;

    let project_name = session
        .project_dir()
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| session.project_dir().display().to_string());
    let provider = session.config().provider.provider.clone();
    let model = session.config().provider.model.clone();
    let log_status = if let Some(p) = session.trace_out() {
        let store = SessionStore::from_env();
        if let Some(dbx) = store.config().dropbox_sessions_dir() {
            format!(
                "Session logging: ON (staging {} -> Dropbox {})",
                p.display(),
                dbx.display()
            )
        } else {
            format!(
                "Session logging: ON (staging {} -> bounded local archive)",
                p.display()
            )
        }
    } else {
        "Session logging: OFF (--no-session-log)".to_string()
    };

    let (initial_entries, initial_history) = match restored {
        Some(mut tr) => {
            tr.entries.push(ChatEntry {
                kind: EntryKind::System,
                text: format!(
                    "Reopened on the rebuilt codebox-rig; conversation kept ({} messages).",
                    session.history_len()
                ),
            });
            (tr.entries, tr.input_history)
        }
        None => {
            let welcome = format!(
                "Ready on {project_name}. Provider: {provider} ({model}).\n\
                 Type a prompt and press Enter, or type `/` (or press Tab) to browse commands, providers, and models."
            );
            (
                vec![
                    ChatEntry {
                        kind: EntryKind::System,
                        text: welcome,
                    },
                    ChatEntry {
                        kind: EntryKind::System,
                        text: log_status,
                    },
                ],
                Vec::new(),
            )
        }
    };

    let state = Arc::new(Mutex::new(DaemonSharedState::new(
        &session,
        initial_entries,
        initial_history,
    )));
    let session = Arc::new(Mutex::new(session));

    let (events_tx, _) = broadcast::channel::<DaemonEvent>(256);
    let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<ClientCommand>();
    let (worker_tx, mut worker_rx) = mpsc::unbounded_channel::<DaemonWorkerEvent>();
    let (shutdown_tx, mut shutdown_rx) = mpsc::unbounded_channel::<()>();
    let (usage_refresh_tx, mut usage_refresh_rx) = mpsc::unbounded_channel::<()>();

    // Accept loop for TUI clients (supports multiple / sequential hot-reloads). It never takes the
    // session lock, so a client attaches at once even while a turn holds it. The snapshot and the
    // subscription are taken under one state lock, and every `EntryAdded` is sent under that lock,
    // so each entry reaches a new client exactly once: in the snapshot or as an event.
    let accept_state = Arc::clone(&state);
    let accept_events_tx = events_tx.clone();
    let accept_cmd_tx = cmd_tx.clone();
    let accept_usage_refresh_tx = usage_refresh_tx.clone();
    let accept_handle = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let conn_state = Arc::clone(&accept_state);
            let conn_events_tx = accept_events_tx.clone();
            let ctx = accept_cmd_tx.clone();
            let conn_usage_refresh_tx = accept_usage_refresh_tx.clone();
            tokio::spawn(async move {
                let (snap, rx) = {
                    let st = conn_state.lock().await;
                    (st.snapshot(), conn_events_tx.subscribe())
                };
                let _ = conn_usage_refresh_tx.send(());
                let _ = handle_client_connection(stream, snap, rx, ctx).await;
            });
        }
    });

    // Non-blocking background poller for dynamic provider usage/quota telemetry. It reads only
    // while a TUI is attached, since the figure is shown nowhere else and the bridge's read brings
    // Gemini's Settings window to the front: when a TUI attaches, on provider switches and turn
    // completions, and every 60s. The bridge answers from its cache until another turn completes.
    const USAGE_POLL_INTERVAL: Duration = Duration::from_secs(60);
    let usage_state = Arc::clone(&state);
    let usage_events_tx = events_tx.clone();
    let usage_handle = tokio::spawn(async move {
        let mut ticker = tokio::time::interval_at(
            tokio::time::Instant::now() + USAGE_POLL_INTERVAL,
            USAGE_POLL_INTERVAL,
        );
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let tui_attached = usage_events_tx.receiver_count() > 0;
            if tui_attached {
                let query = {
                    let st = usage_state.lock().await;
                    st.usage_query()
                };
                let queried_provider = query.provider.clone();
                let fetched = fetch_provider_usage(&query).await;
                let updated_status = {
                    let mut st = usage_state.lock().await;
                    st.set_provider_usage(&queried_provider, fetched)
                };
                if let Some(status) = updated_status {
                    let _ = usage_events_tx.send(DaemonEvent::StatusUpdated(status));
                }
            }

            tokio::select! {
                _ = ticker.tick() => {}
                msg = usage_refresh_rx.recv() => {
                    if msg.is_none() {
                        break;
                    }
                    while usage_refresh_rx.try_recv().is_ok() {}
                }
            }
        }
    });

    let mut active_task: Option<JoinHandle<()>> = None;

    loop {
        tokio::select! {
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    ClientCommand::SubmitPrompt { prompt } => {
                        let trimmed = prompt.trim().to_string();
                        if trimmed.is_empty() {
                            continue;
                        }
                        let prev_provider = {
                            let mut st = state.lock().await;
                            if st.input_history.last().map(String::as_str) != Some(trimmed.as_str()) {
                                st.input_history.push(trimmed.clone());
                            }
                            st.session_status.provider.clone()
                        };
                        handle_daemon_prompt(
                            trimmed,
                            &session,
                            &state,
                            &events_tx,
                            &worker_tx,
                            &mut active_task,
                        ).await;
                        if state.lock().await.session_status.provider != prev_provider {
                            let _ = usage_refresh_tx.send(());
                        }
                    }
                    ClientCommand::CancelTurn => {
                        if let Some(handle) = active_task.take() {
                            handle.abort();
                            let entry = ChatEntry {
                                kind: EntryKind::System,
                                text: "Cancelled active turn.".to_string(),
                            };
                            let status = {
                                let s = session.lock().await;
                                let mut st = state.lock().await;
                                st.busy_label = None;
                                st.busy_since = None;
                                st.entries.push(entry.clone());
                                let _ = events_tx.send(DaemonEvent::EntryAdded(entry));
                                st.status_from_session(&s)
                            };
                            let _ = events_tx.send(DaemonEvent::StatusUpdated(status));
                        }
                    }
                    ClientCommand::RunGates => {
                        if active_task.is_none() {
                            spawn_daemon_gates(&session, &state, &events_tx, &worker_tx, &mut active_task).await;
                        }
                    }
                    ClientCommand::ClearTranscriptOnly => {
                        let replaced = {
                            let mut st = state.lock().await;
                            st.entries.clear();
                            st.entries.push(ChatEntry {
                                kind: EntryKind::System,
                                text: "Transcript cleared (history retained; use /clear to reset history).".to_string(),
                            });
                            st.entries.clone()
                        };
                        let _ = events_tx.send(DaemonEvent::EntriesReplaced(replaced));
                    }
                    ClientCommand::PrepareFullRestart => {
                        if let Some(handle) = active_task.take() {
                            handle.abort();
                        }
                        let state_res = {
                            let s = session.lock().await;
                            let st = state.lock().await;
                            RestartState {
                                session: s.snapshot(),
                                transcript: Transcript {
                                    entries: st.entries.clone(),
                                    input_history: st.input_history.clone(),
                                },
                            }
                            .save()
                        };
                        match state_res {
                            Ok(state_path) => {
                                // Not a quit: `shutting_down` stays false so this daemon does not
                                // archive the session. The resumed daemon keeps the same session id
                                // and trace file and archives the whole session on its own quit.
                                let _ = events_tx.send(DaemonEvent::RestartStateReady { state_path });
                                tokio::time::sleep(Duration::from_millis(80)).await;
                                break;
                            }
                            Err(err) => {
                                let _ = events_tx.send(DaemonEvent::ErrorNotice(format!(
                                    "Could not save restart state: {err:#}"
                                )));
                            }
                        }
                    }
                    ClientCommand::Shutdown => {
                        if let Some(handle) = active_task.take() {
                            handle.abort();
                        }
                        {
                            let mut st = state.lock().await;
                            st.shutting_down = true;
                        }
                        let _ = events_tx.send(DaemonEvent::ShuttingDown);
                        tokio::time::sleep(Duration::from_millis(60)).await;
                        let _ = shutdown_tx.send(());
                        break;
                    }
                }
            }
            Some(ev) = worker_rx.recv() => {
                if active_task.take().is_none() {
                    continue;
                }
                match ev {
                    DaemonWorkerEvent::TurnComplete(Ok(out)) => {
                        let status = {
                            let s = session.lock().await;
                            let mut st = state.lock().await;
                            st.busy_label = None;
                            st.busy_since = None;
                            st.last_mode = format!("{:?}", out.policy.profile.mode);

                            let new_turn_tokens =
                                out.prompt_tokens.saturating_sub(out.cache_read_tokens) + out.completion_tokens;
                            let tok_prefix = if out.tokens_estimated && new_turn_tokens > 0 {
                                "~"
                            } else {
                                ""
                            };
                            let cache_note = if out.cache_read_tokens > 0 {
                                format!(" (+{} cache)", format_compact_tokens(out.cache_read_tokens))
                            } else {
                                String::new()
                            };
                            let ctx_prefix = if s.tokens_estimated && s.context_tokens > 0 {
                                "~"
                            } else {
                                ""
                            };
                            let ctx_window = s.context_window_tokens();
                            let ctx_pct = if ctx_window > 0 {
                                ((s.context_tokens as f64 / ctx_window as f64) * 100.0).round() as u64
                            } else {
                                0
                            };
                            // How this prompt's conversation reached a command-line model: whole, or only
                            // the new messages of a resumed session.
                            let history_note = s.last_turn_history_note().map(|note| format!(" {note}")).unwrap_or_default();
                            let meta = format!(
                                "[tok={tok_prefix}{}{cache_note} ctx={ctx_prefix}{}/{} ({ctx_pct}%){history_note}]",
                                format_compact_tokens(new_turn_tokens),
                                format_compact_tokens(s.context_tokens),
                                format_compact_tokens(ctx_window),
                            );
                            let entry = ChatEntry {
                                kind: EntryKind::Assistant { meta },
                                text: out.response,
                            };
                            st.entries.push(entry.clone());
                            let _ = events_tx.send(DaemonEvent::EntryAdded(entry));
                            st.status_from_session(&s)
                        };
                        let _ = events_tx.send(DaemonEvent::StatusUpdated(status));
                        let _ = usage_refresh_tx.send(());
                    }
                    DaemonWorkerEvent::TurnComplete(Err(err)) => {
                        let entry = ChatEntry {
                            kind: EntryKind::Error,
                            text: err,
                        };
                        let status = {
                            let s = session.lock().await;
                            let mut st = state.lock().await;
                            st.busy_label = None;
                            st.busy_since = None;
                            st.entries.push(entry.clone());
                            let _ = events_tx.send(DaemonEvent::EntryAdded(entry));
                            st.status_from_session(&s)
                        };
                        let _ = events_tx.send(DaemonEvent::StatusUpdated(status));
                    }
                    DaemonWorkerEvent::GatesComplete(Ok(report)) => {
                        let entry = ChatEntry {
                            kind: EntryKind::System,
                            text: report,
                        };
                        let status = {
                            let s = session.lock().await;
                            let mut st = state.lock().await;
                            st.busy_label = None;
                            st.busy_since = None;
                            st.entries.push(entry.clone());
                            let _ = events_tx.send(DaemonEvent::EntryAdded(entry));
                            st.status_from_session(&s)
                        };
                        let _ = events_tx.send(DaemonEvent::StatusUpdated(status));
                    }
                    DaemonWorkerEvent::GatesComplete(Err(err)) => {
                        let entry = ChatEntry {
                            kind: EntryKind::Error,
                            text: err,
                        };
                        let status = {
                            let s = session.lock().await;
                            let mut st = state.lock().await;
                            st.busy_label = None;
                            st.busy_since = None;
                            st.entries.push(entry.clone());
                            let _ = events_tx.send(DaemonEvent::EntryAdded(entry));
                            st.status_from_session(&s)
                        };
                        let _ = events_tx.send(DaemonEvent::StatusUpdated(status));
                    }
                }
            }
            _ = shutdown_rx.recv() => {
                break;
            }
        }
    }

    accept_handle.abort();
    usage_handle.abort();
    let _ = fs::remove_file(&socket_path);

    let meta = session.lock().await.build_metadata();
    let is_normal_quit = state.lock().await.shutting_down;
    if is_normal_quit && auto_archive && meta.prompts_completed > 0 {
        let store = SessionStore::from_env();
        let _ = store.finalize_session(&meta.session_id, meta.clone());
    }
    Ok(meta)
}

async fn handle_client_connection(
    stream: UnixStream,
    initial_snapshot: DaemonSnapshot,
    mut events_rx: broadcast::Receiver<DaemonEvent>,
    cmd_tx: mpsc::UnboundedSender<ClientCommand>,
) -> Result<()> {
    let (read_half, mut write_half) = stream.into_split();

    // Send initial snapshot immediately.
    let snap_line = serde_json::to_string(&DaemonEvent::Snapshot(initial_snapshot))?;
    write_half.write_all(snap_line.as_bytes()).await?;
    write_half.write_all(b"\n").await?;
    write_half.flush().await?;

    let write_task = tokio::spawn(async move {
        loop {
            match events_rx.recv().await {
                Ok(ev) => {
                    let Ok(line) = serde_json::to_string(&ev) else {
                        continue;
                    };
                    if write_half.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                    if write_half.write_all(b"\n").await.is_err() {
                        break;
                    }
                    if write_half.flush().await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    let mut reader = BufReader::new(read_half).lines();
    while let Ok(Some(line)) = reader.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(cmd) = serde_json::from_str::<ClientCommand>(trimmed) {
            let _ = cmd_tx.send(cmd);
        }
    }

    write_task.abort();
    Ok(())
}

async fn push_daemon_entry(
    state: &Arc<Mutex<DaemonSharedState>>,
    events_tx: &broadcast::Sender<DaemonEvent>,
    kind: EntryKind,
    text: impl Into<String>,
) {
    let entry = ChatEntry {
        kind,
        text: text.into(),
    };
    let mut st = state.lock().await;
    st.entries.push(entry.clone());
    let _ = events_tx.send(DaemonEvent::EntryAdded(entry));
}

async fn broadcast_status(
    session: &Arc<Mutex<InteractiveSession>>,
    state: &Arc<Mutex<DaemonSharedState>>,
    events_tx: &broadcast::Sender<DaemonEvent>,
) {
    let status = {
        let s = session.lock().await;
        let mut st = state.lock().await;
        st.status_from_session(&s)
    };
    let _ = events_tx.send(DaemonEvent::StatusUpdated(status));
}

async fn spawn_daemon_gates(
    session: &Arc<Mutex<InteractiveSession>>,
    state: &Arc<Mutex<DaemonSharedState>>,
    events_tx: &broadcast::Sender<DaemonEvent>,
    worker_tx: &mpsc::UnboundedSender<DaemonWorkerEvent>,
    active_task: &mut Option<JoinHandle<()>>,
) {
    let dir = session.lock().await.project_dir().to_path_buf();
    let status = {
        let s = session.lock().await;
        let mut st = state.lock().await;
        st.busy_label = Some("Running native-cxx gates".to_string());
        st.busy_since = Some(Instant::now());
        st.status_from_session(&s)
    };
    let _ = events_tx.send(DaemonEvent::StatusUpdated(status));

    let tx = worker_tx.clone();
    *active_task = Some(tokio::spawn(async move {
        let touched = TouchedLinesMap::new();
        let res = NativeCxxBackend::new(&dir)
            .verify_build_and_gates(&dir, &touched)
            .await
            .map_err(|e| format!("{e:#}"))
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string()));
        let _ = tx.send(DaemonWorkerEvent::GatesComplete(res));
    }));
}

async fn handle_daemon_bridge_command(
    rest: &str,
    session: &Arc<Mutex<InteractiveSession>>,
    state: &Arc<Mutex<DaemonSharedState>>,
    events_tx: &broadcast::Sender<DaemonEvent>,
) {
    let trimmed = rest.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("status") {
        let msg = {
            let s = session.lock().await;
            let bs = s.bridge_settings();
            let dir = bs.resolve_bridge_dir(s.project_dir());
            let req_path = dir.join("request.json");
            let resp_path = dir.join("response.json");
            let pending = if req_path.is_file() { "yes" } else { "no" };
            let cmd_str = bs.nudge_cmd.as_deref().unwrap_or("(none)");
            format!(
                "Bridge status:\n  port: {} (/turn/next)\n  request_file: {} (pending={pending})\n  response_file: {}\n  nudge: {} | delay: {}ms | cmd: {cmd_str}\n  timeout: {}s",
                bs.port,
                req_path.display(),
                resp_path.display(),
                if bs.nudge_enabled { "on" } else { "off" },
                bs.nudge_delay_ms,
                bs.timeout_secs,
            )
        };
        push_daemon_entry(state, events_tx, EntryKind::System, msg).await;
        return;
    }

    if let Some(sub) = trimmed.strip_prefix("nudge") {
        let arg = sub.trim();
        if arg.is_empty() || arg.eq_ignore_ascii_case("status") {
            let msg = {
                let s = session.lock().await;
                let bs = s.bridge_settings();
                format!(
                    "Bridge nudge: {} | delay={}ms | cmd={}",
                    if bs.nudge_enabled { "on" } else { "off" },
                    bs.nudge_delay_ms,
                    bs.nudge_cmd.as_deref().unwrap_or("(none)")
                )
            };
            push_daemon_entry(state, events_tx, EntryKind::System, msg).await;
            return;
        }
        if arg.eq_ignore_ascii_case("off") {
            session.lock().await.bridge_settings_mut().nudge_enabled = false;
            push_daemon_entry(
                state,
                events_tx,
                EntryKind::System,
                "Bridge nudge disabled.",
            )
            .await;
            broadcast_status(session, state, events_tx).await;
            return;
        }
        if arg.eq_ignore_ascii_case("notify") {
            {
                let mut s = session.lock().await;
                let bs = s.bridge_settings_mut();
                bs.nudge_cmd = Some(DEFAULT_MACOS_NOTIFY_CMD.to_string());
                bs.nudge_enabled = true;
            }
            push_daemon_entry(
                state,
                events_tx,
                EntryKind::System,
                "Bridge nudge enabled (macOS desktop notification).",
            )
            .await;
            broadcast_status(session, state, events_tx).await;
            return;
        }
        if arg.eq_ignore_ascii_case("on") {
            let cmd_preview = {
                let mut s = session.lock().await;
                let bs = s.bridge_settings_mut();
                if bs.nudge_cmd.is_none() {
                    bs.nudge_cmd = Some(DEFAULT_MACOS_NOTIFY_CMD.to_string());
                }
                bs.nudge_enabled = true;
                bs.nudge_cmd.clone().unwrap_or_default()
            };
            push_daemon_entry(
                state,
                events_tx,
                EntryKind::System,
                format!("Bridge nudge enabled: {cmd_preview}"),
            )
            .await;
            broadcast_status(session, state, events_tx).await;
            return;
        }
        if arg.eq_ignore_ascii_case("test") {
            let (cmd_opt, port, req_p, resp_p, model, chat_key) = {
                let s = session.lock().await;
                let bs = s.bridge_settings();
                let dir = bs.resolve_bridge_dir(s.project_dir());
                (
                    bs.nudge_cmd.clone(),
                    bs.port,
                    dir.join("request.json"),
                    dir.join("response.json"),
                    s.config().provider.model.clone(),
                    s.bridge_chat_key(),
                )
            };
            let Some(cmd_str) = cmd_opt else {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::Error,
                    "No nudge command configured. Run `/bridge nudge notify` or `/bridge nudge cmd <command>` first.",
                )
                .await;
                return;
            };
            let url = format!("http://localhost:{port}");
            match run_nudge_command(
                &cmd_str,
                "test-nudge",
                &chat_key,
                &url,
                &req_p,
                &resp_p,
                &model,
            )
            .await
            {
                Ok(out) => {
                    push_daemon_entry(
                        state,
                        events_tx,
                        EntryKind::System,
                        format!("Nudge test succeeded: {out}"),
                    )
                    .await;
                }
                Err(err) => {
                    push_daemon_entry(
                        state,
                        events_tx,
                        EntryKind::Error,
                        format!("Nudge test failed: {err:#}"),
                    )
                    .await;
                }
            }
            return;
        }
        if let Some(cmd_rest) = arg.strip_prefix("cmd ") {
            let cmd_clean = cmd_rest.trim();
            if cmd_clean.is_empty() {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::Error,
                    "Usage: /bridge nudge cmd <command>",
                )
                .await;
                return;
            }
            {
                let mut s = session.lock().await;
                let bs = s.bridge_settings_mut();
                bs.nudge_cmd = Some(cmd_clean.to_string());
                bs.nudge_enabled = true;
            }
            push_daemon_entry(
                state,
                events_tx,
                EntryKind::System,
                format!("Bridge nudge command set and enabled: {cmd_clean}"),
            )
            .await;
            broadcast_status(session, state, events_tx).await;
            return;
        }
        push_daemon_entry(
            state,
            events_tx,
            EntryKind::Error,
            "Usage: /bridge nudge <on|off|notify|cmd <command>|test>",
        )
        .await;
        return;
    }

    if let Some(port_str) = trimmed.strip_prefix("port ") {
        match port_str.trim().parse::<u16>() {
            Ok(p) => {
                session.lock().await.bridge_settings_mut().port = p;
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::System,
                    format!("Bridge HTTP port set to {p}."),
                )
                .await;
            }
            Err(_) => {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::Error,
                    "Invalid port (expected 0..65535).",
                )
                .await;
            }
        }
        return;
    }

    if let Some(secs_str) = trimmed.strip_prefix("timeout ") {
        match secs_str.trim().parse::<u64>() {
            Ok(v) if v > 0 => {
                session.lock().await.bridge_settings_mut().timeout_secs = v;
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::System,
                    format!("Bridge per-turn timeout set to {v}s."),
                )
                .await;
            }
            _ => {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::Error,
                    "Invalid timeout (expected positive seconds).",
                )
                .await;
            }
        }
        return;
    }

    if let Some(ms_str) = trimmed.strip_prefix("delay ") {
        match ms_str.trim().parse::<u64>() {
            Ok(v) => {
                session.lock().await.bridge_settings_mut().nudge_delay_ms = v;
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::System,
                    format!("Bridge nudge delay set to {v}ms."),
                )
                .await;
            }
            Err(_) => {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::Error,
                    "Invalid delay (expected milliseconds).",
                )
                .await;
            }
        }
        return;
    }

    push_daemon_entry(
        state,
        events_tx,
        EntryKind::Error,
        "Unknown /bridge subcommand. Use: status | nudge <on|off|notify|cmd <command>|test> | port <n> | timeout <secs> | delay <ms>",
    )
    .await;
}

async fn handle_daemon_prompt(
    prompt: String,
    session: &Arc<Mutex<InteractiveSession>>,
    state: &Arc<Mutex<DaemonSharedState>>,
    events_tx: &broadcast::Sender<DaemonEvent>,
    worker_tx: &mpsc::UnboundedSender<DaemonWorkerEvent>,
    active_task: &mut Option<JoinHandle<()>>,
) {
    // A running turn holds the session lock until it ends. A command here that waited for it
    // would stall this loop, and a CancelTurn queued behind it, for the rest of the turn.
    if active_task.is_some() && prompt.starts_with('/') && prompt != "/sessions" {
        let text = if prompt == "/status" {
            busy_status_text(&state.lock().await.cached_status())
        } else {
            format!(
                "A turn is running, so `{prompt}` was not run. Press Esc to cancel the turn, or send it again when the turn ends."
            )
        };
        push_daemon_entry(state, events_tx, EntryKind::System, text).await;
        return;
    }

    if prompt == "/bridge" || prompt.starts_with("/bridge ") {
        let rest = prompt.strip_prefix("/bridge").unwrap_or("").trim();
        handle_daemon_bridge_command(rest, session, state, events_tx).await;
        return;
    }

    if let Some(rest) = prompt.strip_prefix("/cd ") {
        let target = rest.trim();
        if target.is_empty() {
            push_daemon_entry(state, events_tx, EntryKind::System, "Usage: /cd <path>").await;
            return;
        }
        let res = session.lock().await.set_project_dir(target);
        match res {
            Ok(new_dir) => {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::System,
                    format!("Moved session directory to {}.", new_dir.display()),
                )
                .await;
                broadcast_status(session, state, events_tx).await;
            }
            Err(e) => {
                push_daemon_entry(state, events_tx, EntryKind::Error, format!("{e}")).await;
            }
        }
        return;
    }

    if let Some(rest) = prompt.strip_prefix("/mode ") {
        match rest.trim().to_lowercase().as_str() {
            "readonly" | "read_only" | "ro" => {
                session
                    .lock()
                    .await
                    .set_permission_mode(PermissionMode::ReadOnly);
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::System,
                    "Switched permission mode to read_only.",
                )
                .await;
                broadcast_status(session, state, events_tx).await;
            }
            "write" | "workspace_write" | "rw" => {
                session
                    .lock()
                    .await
                    .set_permission_mode(PermissionMode::WorkspaceWrite);
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::System,
                    "Switched permission mode to workspace_write.",
                )
                .await;
                broadcast_status(session, state, events_tx).await;
            }
            other => {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::Error,
                    format!("Unknown mode `{other}` (use `readonly` or `write`)."),
                )
                .await;
            }
        }
        return;
    }

    if let Some(rest) = prompt.strip_prefix("/provider ") {
        let trimmed = rest.trim();
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        if let Some(prov) = parts.next().filter(|s| !s.is_empty()) {
            let model = parts.next().map(str::trim).filter(|s| !s.is_empty());
            let (prov_name, model_name) = {
                let mut s = session.lock().await;
                s.set_provider(prov, model);
                (
                    s.config().provider.provider.clone(),
                    s.config().provider.model.clone(),
                )
            };
            let model_label = if model_name.is_empty() {
                "default"
            } else {
                model_name.as_str()
            };
            push_daemon_entry(
                state,
                events_tx,
                EntryKind::System,
                format!("Switched provider to {prov_name} ({model_label})."),
            )
            .await;
            broadcast_status(session, state, events_tx).await;
        }
        return;
    }

    if let Some(rest) = prompt.strip_prefix("/capsule ") {
        let mut parts = rest.trim().splitn(2, char::is_whitespace);
        let subject = parts.next().unwrap_or("").trim();
        let cause = parts.next().unwrap_or("").trim();
        if subject.is_empty() || cause.is_empty() {
            push_daemon_entry(
                state,
                events_tx,
                EntryKind::Error,
                "Usage: /capsule <subject> <cause>",
            )
            .await;
        } else {
            let (sid, dir) = {
                let s = session.lock().await;
                (s.session_id().to_string(), s.project_dir().to_path_buf())
            };
            let store = SessionStore::from_env();
            match store.promote_to_capsule(&sid, None, subject, cause, "evolve", false, &dir) {
                Ok(path) => {
                    push_daemon_entry(
                        state,
                        events_tx,
                        EntryKind::System,
                        format!(
                            "Promoted last prompt to failure capsule (evolve): {}",
                            path.display()
                        ),
                    )
                    .await;
                }
                Err(e) => {
                    push_daemon_entry(state, events_tx, EntryKind::Error, format!("{e}")).await;
                }
            }
        }
        return;
    }

    match prompt.as_str() {
        "/sessions" => {
            let store = SessionStore::from_env();
            match store.list_sessions() {
                Ok(list) if list.is_empty() => {
                    push_daemon_entry(
                        state,
                        events_tx,
                        EntryKind::System,
                        "No recorded sessions yet.",
                    )
                    .await;
                }
                Ok(list) => {
                    let mut out = String::from(
                        "Recent recorded sessions (use `codebox-rig sessions show <id> --full` in terminal):\n",
                    );
                    for s in list.iter().take(12) {
                        out.push_str(&format!(
                            "  {} [{}] {}/{} prompts={} — {}\n",
                            s.session_id,
                            s.storage_tier,
                            s.provider,
                            s.model,
                            s.prompts_completed,
                            s.first_prompt_preview
                        ));
                    }
                    push_daemon_entry(state, events_tx, EntryKind::System, out.trim_end()).await;
                }
                Err(e) => {
                    push_daemon_entry(state, events_tx, EntryKind::Error, format!("{e}")).await;
                }
            }
            return;
        }
        "/compact" => {
            let rep = session.lock().await.compact_history(true);
            if rep.compacted {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::System,
                    format!(
                        "Compacted {} messages (~{} -> ~{} tokens; auto threshold {}). CLI resume reset to checkpoint.",
                        rep.dropped_messages,
                        format_compact_tokens(rep.pre_tokens),
                        format_compact_tokens(rep.post_tokens),
                        format_compact_tokens(rep.effective_threshold),
                    ),
                )
                .await;
                broadcast_status(session, state, events_tx).await;
            } else {
                push_daemon_entry(
                    state,
                    events_tx,
                    EntryKind::System,
                    format!(
                        "Nothing to compact ({}; current ~{} tokens, auto threshold {}).",
                        rep.reason,
                        format_compact_tokens(rep.pre_tokens),
                        format_compact_tokens(rep.effective_threshold),
                    ),
                )
                .await;
            }
            return;
        }
        "/clear" => {
            session.lock().await.clear_history();
            let replaced = {
                let mut st = state.lock().await;
                st.entries.clear();
                st.entries.push(ChatEntry {
                    kind: EntryKind::System,
                    text: "Conversation history and transcript cleared (context and session token counters reset to 0).".to_string(),
                });
                st.entries.clone()
            };
            let _ = events_tx.send(DaemonEvent::EntriesReplaced(replaced));
            broadcast_status(session, state, events_tx).await;
            return;
        }
        "/status" => {
            let msg = {
                let s = session.lock().await;
                let new_tokens = s.new_session_tokens();
                let new_prompt = s
                    .total_prompt_tokens
                    .saturating_sub(s.total_cache_read_tokens);
                let prefix = if s.tokens_estimated && (new_tokens > 0 || s.context_tokens > 0) {
                    "~"
                } else {
                    ""
                };
                let ctx_win = s.context_window_tokens();
                let pct = if ctx_win > 0 {
                    ((s.context_tokens as f64 / ctx_win as f64) * 100.0).round() as u64
                } else {
                    0
                };
                let cli_st = s.cli_session_state_snapshot();
                let resume_status = format!(
                    "{} (session steps: {} sent whole, {} resumed)",
                    if cli_st.resume_session_id.is_some() {
                        "on"
                    } else {
                        "off"
                    },
                    cli_st.full_history_steps,
                    cli_st.resumed_steps
                );
                format!(
                    "dir={} perm={} provider={} model={} prompts={} history_msgs={} tokens={prefix}{} (in={}, out={}, cache_read={}) context={prefix}{}/{} ({pct}%, compact_at={}) compactions={} cli_resume={resume_status} schema_repairs={} guardrail_interventions={} read_refs={} bytes_removed={} touched_files={:?}",
                    s.project_dir().display(),
                    s.permission_mode().as_str(),
                    s.config().provider.provider,
                    s.config().provider.model,
                    s.prompts_completed,
                    s.history_len(),
                    new_tokens,
                    new_prompt,
                    s.total_completion_tokens,
                    s.total_cache_read_tokens,
                    s.context_tokens,
                    ctx_win,
                    format_compact_tokens(s.compaction_threshold_tokens()),
                    s.compaction_count,
                    cli_st.repair_fallbacks_triggered,
                    s.total_guardrail_interventions,
                    s.total_read_savings.references,
                    s.total_read_savings.bytes_removed,
                    s.touched_files
                )
            };
            push_daemon_entry(state, events_tx, EntryKind::System, msg).await;
            return;
        }
        "/gates" => {
            if active_task.is_none() {
                spawn_daemon_gates(session, state, events_tx, worker_tx, active_task).await;
            }
            return;
        }
        _ => {}
    }

    if active_task.is_some() {
        return;
    }

    push_daemon_entry(state, events_tx, EntryKind::User, &prompt).await;

    let (provider, model) = {
        let s = session.lock().await;
        (
            s.config().provider.provider.clone(),
            s.config().provider.model.clone(),
        )
    };

    let model_label = if model.is_empty() {
        "default"
    } else {
        model.as_str()
    };
    let status = {
        let s = session.lock().await;
        let mut st = state.lock().await;
        st.busy_label = Some(format!("{provider} ({model_label})"));
        st.busy_since = Some(Instant::now());
        st.status_from_session(&s)
    };
    let _ = events_tx.send(DaemonEvent::StatusUpdated(status));

    let session_arc = Arc::clone(session);
    let tx = worker_tx.clone();
    *active_task = Some(tokio::spawn(async move {
        let mut s = session_arc.lock().await;
        let res = s.send(&prompt).await.map_err(|e| format!("{e:#}"));
        let _ = tx.send(DaemonWorkerEvent::TurnComplete(res.map(Box::new)));
    }));
}

pub struct DaemonClient {
    write_half: tokio::net::unix::OwnedWriteHalf,
    lines: tokio::io::Lines<BufReader<tokio::net::unix::OwnedReadHalf>>,
}

impl DaemonClient {
    pub async fn connect(socket_path: &Path) -> Result<(Self, DaemonSnapshot)> {
        let stream = UnixStream::connect(socket_path).await.with_context(|| {
            format!(
                "failed to connect to daemon socket {}",
                socket_path.display()
            )
        })?;
        let (read_half, write_half) = stream.into_split();
        let mut lines = BufReader::new(read_half).lines();
        let first_line = tokio::time::timeout(SNAPSHOT_TIMEOUT, lines.next_line())
            .await
            .map_err(|_| {
                anyhow::anyhow!(
                    "daemon at {} accepted the connection but sent no session snapshot within {}s; it may be hung",
                    socket_path.display(),
                    SNAPSHOT_TIMEOUT.as_secs()
                )
            })??
            .ok_or_else(|| anyhow::anyhow!("daemon closed connection before sending snapshot"))?;
        let first_value: serde_json::Value = serde_json::from_str(&first_line)
            .context("invalid initial snapshot event from daemon")?;
        let daemon_fingerprint = first_value
            .pointer("/Snapshot/daemon_fingerprint")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        let first_event: DaemonEvent = serde_json::from_value(first_value).with_context(|| {
            if daemon_fingerprint == DAEMON_FINGERPRINT {
                "invalid initial snapshot event from daemon".to_string()
            } else {
                format!(
                    "the daemon at {} runs older daemon code than this binary and its snapshot cannot be read; the session is still running there",
                    socket_path.display()
                )
            }
        })?;
        let snapshot = match first_event {
            DaemonEvent::Snapshot(s) => s,
            other => anyhow::bail!("expected Snapshot from daemon, got {other:?}"),
        };
        Ok((Self { write_half, lines }, snapshot))
    }

    pub async fn send(&mut self, cmd: &ClientCommand) -> Result<()> {
        let line = serde_json::to_string(cmd)?;
        self.write_half.write_all(line.as_bytes()).await?;
        self.write_half.write_all(b"\n").await?;
        self.write_half.flush().await?;
        Ok(())
    }

    pub async fn recv(&mut self) -> Result<Option<DaemonEvent>> {
        match self.lines.next_line().await? {
            Some(line) => {
                let ev = serde_json::from_str::<DaemonEvent>(&line)?;
                Ok(Some(ev))
            }
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebox_rig_adapter::HarnessConfig;

    #[tokio::test]
    async fn daemon_preserves_session_across_tui_disconnect_and_reattach() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sock_path = default_socket_path(&format!("t-{stamp}"));
        if let Some(parent) = sock_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        // Inside restricted sandboxes, AF_UNIX bind() may return EPERM; skip gracefully if so.
        match UnixListener::bind(&sock_path) {
            Ok(probe) => {
                drop(probe);
                let _ = fs::remove_file(&sock_path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                eprintln!("skipping unix socket bind test in restricted sandbox: {e}");
                return;
            }
            Err(e) => panic!("unexpected bind error on {}: {e}", sock_path.display()),
        }

        let config = HarnessConfig::for_project(Path::new("/tmp"));
        let session = InteractiveSession::new(format!("test-daemon-{stamp}"), config, None);

        let daemon_sock = sock_path.clone();
        let daemon_handle =
            tokio::spawn(async move { run_daemon(session, None, false, daemon_sock).await });

        // Wait briefly for socket bind
        let mut connected = None;
        for _ in 0..50 {
            if daemon_handle.is_finished() {
                let res = daemon_handle.await.unwrap();
                panic!("daemon exited early: {res:?}");
            }
            if let Ok(c) = DaemonClient::connect(&sock_path).await {
                connected = Some(c);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let (mut client1, snap1) = connected.expect("first TUI client connects to daemon");
        assert_eq!(snap1.status.permission_mode, "workspace_write");

        // Mutate session state via client 1
        client1
            .send(&ClientCommand::SubmitPrompt {
                prompt: "/mode readonly".to_string(),
            })
            .await
            .unwrap();

        let mut saw_readonly = false;
        for _ in 0..10 {
            match client1.recv().await.unwrap() {
                Some(DaemonEvent::StatusUpdated(st)) if st.permission_mode == "read_only" => {
                    saw_readonly = true;
                    break;
                }
                Some(_) => continue,
                None => break,
            }
        }
        assert!(saw_readonly, "daemon broadcasts updated permission mode");

        // Simulate TUI hot-reload / disconnect by dropping client 1
        drop(client1);

        // Reattach client 2 to the exact same daemon socket
        let (mut client2, snap2) = DaemonClient::connect(&sock_path)
            .await
            .expect("second TUI client reattaches seamlessly");
        assert_eq!(snap2.status.permission_mode, "read_only");
        assert!(
            snap2
                .entries
                .iter()
                .any(|e| e.text.contains("Switched permission mode to read_only.")),
            "reattached TUI receives full transcript history"
        );

        client2.send(&ClientCommand::Shutdown).await.unwrap();
        let meta = daemon_handle.await.unwrap().unwrap();
        assert_eq!(meta.session_id, format!("test-daemon-{stamp}"));
        assert!(!sock_path.exists(), "daemon cleans up socket on shutdown");
    }

    #[tokio::test]
    async fn daemon_answers_reattach_and_cancel_while_a_turn_holds_the_session() {
        let stamp = test_stamp();
        let scratch = std::env::temp_dir().join(format!("codebox-rig-test-busy-{stamp}"));
        let sock_path = default_socket_path(&format!("b-{stamp}"));
        if !unix_sockets_available(&sock_path) {
            return;
        }
        install_fake_claude(&scratch.join("bin"));
        let session = claude_cli_session(&format!("test-busy-{stamp}"), &scratch, None);
        let daemon_sock = sock_path.clone();
        let daemon =
            tokio::spawn(async move { run_daemon(session, None, false, daemon_sock).await });
        let (mut client1, _) = attach(&sock_path, &daemon).await;

        client1
            .send(&ClientCommand::SubmitPrompt {
                prompt: "a long turn".to_string(),
            })
            .await
            .unwrap();
        let started = next_matching(
            &mut client1,
            Duration::from_secs(5),
            |ev| matches!(ev, DaemonEvent::StatusUpdated(st) if st.busy_label.is_some()),
        )
        .await;
        assert!(started.is_some(), "the turn starts");

        let (_client2, snap2) =
            tokio::time::timeout(Duration::from_secs(2), DaemonClient::connect(&sock_path))
                .await
                .expect("a client attaches while the turn holds the session")
                .unwrap();
        assert!(
            snap2.status.busy_label.is_some(),
            "the attached client sees the running turn"
        );
        assert_eq!(snap2.daemon_fingerprint, DAEMON_FINGERPRINT);

        client1
            .send(&ClientCommand::SubmitPrompt {
                prompt: "/status".to_string(),
            })
            .await
            .unwrap();
        client1.send(&ClientCommand::CancelTurn).await.unwrap();
        let cancelled = next_matching(
            &mut client1,
            Duration::from_secs(2),
            |ev| matches!(ev, DaemonEvent::EntryAdded(e) if e.text == "Cancelled active turn."),
        )
        .await;
        assert!(
            cancelled.is_some(),
            "Esc cancels the turn after a mid-turn slash command"
        );

        client1.send(&ClientCommand::Shutdown).await.unwrap();
        daemon.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn full_restart_leaves_the_session_trace_for_the_resumed_daemon() {
        let stamp = test_stamp();
        let scratch = std::env::temp_dir().join(format!("codebox-rig-test-restart-{stamp}"));
        let sock_path = default_socket_path(&format!("r-{stamp}"));
        if !unix_sockets_available(&sock_path) {
            return;
        }
        install_fake_claude(&scratch.join("bin"));
        fs::create_dir_all(scratch.join("dropbox")).unwrap();
        // SAFETY: no other test reads these variables.
        unsafe {
            std::env::set_var("CODEBOX_SESSION_DIR", scratch.join("sessions"));
            std::env::set_var("CODEBOX_DROPBOX_DIR", scratch.join("dropbox"));
        }
        let session_id = format!("test-restart-{stamp}");
        let trace = SessionStore::from_env().active_trace_path(&session_id);
        let session = claude_cli_session(&session_id, &scratch, Some(trace.clone()));
        let daemon_sock = sock_path.clone();
        let daemon =
            tokio::spawn(async move { run_daemon(session, None, true, daemon_sock).await });
        let (mut client, _) = attach(&sock_path, &daemon).await;

        client
            .send(&ClientCommand::SubmitPrompt {
                prompt: "QUICK first prompt".to_string(),
            })
            .await
            .unwrap();
        let answered = next_matching(&mut client, Duration::from_secs(10), |ev| {
            matches!(
                ev,
                DaemonEvent::EntryAdded(ChatEntry {
                    kind: EntryKind::Assistant { .. },
                    ..
                })
            )
        })
        .await;
        assert!(answered.is_some(), "the quick turn completes");

        client
            .send(&ClientCommand::PrepareFullRestart)
            .await
            .unwrap();
        let ready = next_matching(&mut client, Duration::from_secs(5), |ev| {
            matches!(ev, DaemonEvent::RestartStateReady { .. })
        })
        .await;
        let Some(DaemonEvent::RestartStateReady { state_path }) = ready else {
            panic!("the daemon saves the restart state");
        };
        let meta = daemon.await.unwrap().unwrap();
        assert_eq!(meta.prompts_completed, 1);
        assert!(
            trace.is_file(),
            "a restart does not archive the trace: the resumed daemon appends to it"
        );
        let restored = RestartState::load(&state_path).unwrap();
        assert_eq!(restored.session.session_id, session_id);
    }

    #[tokio::test]
    async fn bridge_usage_is_read_only_while_a_tui_is_attached() {
        let stamp = test_stamp();
        let scratch = std::env::temp_dir().join(format!("codebox-rig-test-usage-{stamp}"));
        let sock_path = default_socket_path(&format!("u-{stamp}"));
        if !unix_sockets_available(&sock_path) {
            return;
        }
        fs::create_dir_all(&scratch).unwrap();
        fs::write(
            scratch.join(".treejev.json"),
            r#"{"evaluationMode":"mock"}"#,
        )
        .unwrap();
        let reads = scratch.join("usage-reads.log");
        let nudger = scratch.join("bridge-nudge.sh");
        let script = format!(
            "echo read >> '{}'\necho '{{\"current_pct\":10,\"weekly_pct\":7}}'\n",
            reads.display()
        );
        fs::write(&nudger, script).unwrap();
        // SAFETY: no other test in this binary reads this variable.
        unsafe { std::env::set_var("CODEBOX_BRIDGE_NUDGE_CMD", &nudger) };
        let mut config = HarnessConfig::for_project(&scratch);
        config.provider.provider = "bridge".to_string();
        let session = InteractiveSession::new(format!("test-usage-{stamp}"), config, None);
        let daemon_sock = sock_path.clone();
        let daemon =
            tokio::spawn(async move { run_daemon(session, None, false, daemon_sock).await });

        for _ in 0..100 {
            if sock_path.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(
            !reads.exists(),
            "with no TUI attached the daemon never opens Gemini's Settings to read usage"
        );

        let (mut client, _) = attach(&sock_path, &daemon).await;
        let read = next_matching(&mut client, Duration::from_secs(10), |ev| {
            matches!(ev, DaemonEvent::StatusUpdated(st)
                if st.provider_usage.as_ref().and_then(|u| u.used_pct) == Some(10))
        })
        .await;
        assert!(
            read.is_some(),
            "attaching a TUI reads the bridge usage at once"
        );
        daemon.abort();
    }

    fn test_stamp() -> u128 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    fn unix_sockets_available(sock_path: &Path) -> bool {
        if let Some(parent) = sock_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match UnixListener::bind(sock_path) {
            Ok(probe) => {
                drop(probe);
                let _ = fs::remove_file(sock_path);
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                eprintln!("skipping unix socket test in restricted sandbox: {e}");
                false
            }
            Err(e) => panic!("unexpected bind error on {}: {e}", sock_path.display()),
        }
    }

    /// A stand-in `claude` CLI: it answers at once when the prompt contains QUICK and otherwise
    /// sleeps 30s, holding the session lock the way a long agent turn does.
    fn install_fake_claude(dir: &Path) {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(dir).unwrap();
        let bin = dir.join("claude");
        let script = "#!/bin/bash\ninput=$(cat)\ncase \"$input\" in *QUICK*) ;; *) sleep 30 ;; esac\n\
                      echo '{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"done\",\"session_id\":\"fake\"}'\n";
        fs::write(&bin, script).unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        // SAFETY: every test that sets this variable points it at a script that behaves the same.
        unsafe { std::env::set_var("CODEBOX_CLAUDE_BIN", &bin) };
    }

    /// A session on the stand-in `claude`, in a project whose trees are judged without a live model, so a
    /// machine with a judge's credential runs these tests as one without.
    fn claude_cli_session(id: &str, project: &Path, trace: Option<PathBuf>) -> InteractiveSession {
        fs::create_dir_all(project).unwrap();
        fs::write(
            project.join(".treejev.json"),
            r#"{"evaluationMode":"mock"}"#,
        )
        .unwrap();
        let mut config = HarnessConfig::for_project(project);
        config.provider.provider = "claude-cli".to_string();
        config.provider.model = "sonnet".to_string();
        InteractiveSession::new(id.to_string(), config, trace)
    }

    async fn attach(
        sock_path: &Path,
        daemon: &JoinHandle<Result<SessionMetadata>>,
    ) -> (DaemonClient, DaemonSnapshot) {
        for _ in 0..100 {
            assert!(!daemon.is_finished(), "daemon exited early");
            if let Ok(connected) = DaemonClient::connect(sock_path).await {
                return connected;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("daemon never accepted a client on {}", sock_path.display());
    }

    async fn next_matching(
        client: &mut DaemonClient,
        within: Duration,
        wanted: impl Fn(&DaemonEvent) -> bool,
    ) -> Option<DaemonEvent> {
        let found = tokio::time::timeout(within, async {
            while let Ok(Some(ev)) = client.recv().await {
                if wanted(&ev) {
                    return Some(ev);
                }
            }
            None
        })
        .await;
        found.ok().flatten()
    }
}
