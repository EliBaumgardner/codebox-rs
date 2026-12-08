//! Fenced Layer 1 Rig Adapter.
//!
//! Enforced by `cargo xtask check-boundaries`: this is the ONLY crate in the workspace
//! permitted to import `rig-harness`, `rig-ecs`, `rig-tui`, `rig-tools`, `rig-basics`,
//! `rig-cassette`, or `rig-rmcp`.

pub mod agent_loop;
pub mod bridge_driver;
pub mod cassette;
pub mod claude_cli;
pub mod cli_driver;
pub mod compaction;
pub mod config;
pub mod directives;
pub mod flow_gate;
#[cfg(feature = "tui")]
pub mod kernel_flow;
#[cfg(feature = "tui")]
pub mod kernel_guardrails;
#[cfg(feature = "tui")]
mod kernel_hold;
#[cfg(feature = "tui")]
pub mod kernel_models;
#[cfg(feature = "tui")]
pub mod kernel_run;
#[cfg(feature = "tui")]
pub mod kernel_session;
#[cfg(feature = "tui")]
pub mod kernel_tools;
pub mod ledger;
pub mod session_store;
pub mod workflow_runner;

pub use agent_loop::{
    build_deferred_tool_stub, build_tool_definitions, canonicalize_tool_call,
    compute_token_budget_breakdown, estimate_message_tokens, expand_user_path,
    foundation_tool_definitions, head_tail_truncate, run_multi_turn_agent,
    run_multi_turn_agent_with_history, run_verified_subagent_handoff, build_subagent_driver,
    reply_path_problems, subagent_tool_definitions, MAX_STOP_HOLDS, ModelTurnDriver,
    ModelTurnResponse, MultiTurnRunResult, RigCoreDriver, ScriptedDriver, TokenBudgetBreakdown,
    ToolExecutionResult, WorkspaceToolExecutor,
};
pub use bridge_driver::{
    run_nudge_command, BridgeConfig, BridgeDriver, BridgeSettings, BridgeTurnRequest,
    DEFAULT_MACOS_NOTIFY_CMD,
};
pub use cassette::{scrub_json, scrub_secrets, CassetteEffectLogger, CassetteEffectRecord};
pub use claude_cli::{ClaudeCliConfig, ClaudeCliDriver};
pub use cli_driver::{
    build_cli_driver, build_cli_driver_with_state, AgyCliBackend, ClaudeCliBackend, CliBackend,
    CliInvocation, CliSessionState, CodexCliBackend, GeminiCliBackend, SubprocessCliDriver,
};
pub use compaction::{
    compact_messages_if_needed, extract_side_constraints, mask_stale_observations,
    CompactionConfig, CompactionReport, ObservationMaskReport, COMPACTION_SAFETY_RESERVE_TOKENS,
    DEFAULT_COMPACTION_TARGET_TOKENS,
};
pub use config::{
    HarnessConfig, ModelProviderConfig, SubagentFactory, TurnClassifierChoice, TurnProfileOverride,
};
pub use directives::{ProjectDirectives, DIRECTIVES_TAG, SESSION_STATE_TAG};
pub use flow_gate::{flow_tool_event, FlowTurn};
pub use workflow_runner::ModelStageRunner;
pub use ledger::{assign_split, FailureCapsule, FailureLedger};
pub use session_store::{
    detect_dropbox_root, read_trace_events_from_path, truncate_preview, FinalizeReport,
    SessionMetadata, SessionStore, SessionStoreConfig, SyncReport,
};

use anyhow::{anyhow, Result};
use codebox_guardrails::{AgentRole, GuardVerdict, MovedBlockCheck, TestsDelegationGuard};
use codebox_runtime::{
    profile_from_classification, ClassifierOutcome, JevTurnClassifier, PermissionMode, TurnProfile,
    GUARD_MOVED_BLOCK, GUARD_TESTS_DELEGATION,
};
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceToolCall {
    pub id: String,
    pub name: String,
    pub arguments: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceObservation {
    pub call_id: String,
    /// Token-budgeted observation sent to the model.
    pub content: String,
    /// Full untruncated observation preserved for human review and offline training.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_content: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TraceUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunTraceEvent {
    pub session_id: String,
    pub source: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<TraceToolCall>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observations: Vec<TraceObservation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<TraceUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<serde_json::Value>,
}

pub struct RunTraceWriter {
    path: PathBuf,
}

impl RunTraceWriter {
    pub fn new(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(Self { path })
    }

    pub fn append(&self, event: &RunTraceEvent) -> Result<()> {
        let scrubbed = RunTraceEvent {
            session_id: event.session_id.clone(),
            source: event.source.clone(),
            message: scrub_secrets(&event.message),
            tool_calls: event
                .tool_calls
                .iter()
                .map(|tc| TraceToolCall {
                    id: tc.id.clone(),
                    name: tc.name.clone(),
                    arguments: scrub_json(&tc.arguments),
                })
                .collect(),
            observations: event
                .observations
                .iter()
                .map(|ob| TraceObservation {
                    call_id: ob.call_id.clone(),
                    content: scrub_secrets(&ob.content),
                    full_content: ob.full_content.as_deref().map(scrub_secrets),
                })
                .collect(),
            usage: event.usage.clone(),
            extra: event.extra.as_ref().map(scrub_json),
        };
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        let line = serde_json::to_string(&scrubbed)?;
        writeln!(file, "{line}")?;
        Ok(())
    }
}

/// Detects whether `project_dir` looks like a C/C++ project so C++-specific
/// domain tools (`run_gates`, `refactor_tool`) are only mounted when relevant.
pub fn detect_cxx_workspace(project_dir: &Path) -> bool {
    if project_dir.join("CMakeLists.txt").is_file()
        || project_dir.join("compile_commands.json").is_file()
    {
        return true;
    }
    for sub in [
        project_dir.to_path_buf(),
        project_dir.join("Source"),
        project_dir.join("src"),
        project_dir.join("include"),
    ] {
        let Ok(entries) = fs::read_dir(&sub) else {
            continue;
        };
        for entry in entries.flatten().take(64) {
            let p = entry.path();
            if matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("cpp" | "cc" | "cxx" | "hpp" | "h")
            ) {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnPolicyBridge {
    pub profile: TurnProfile,
    pub permission_mode: PermissionMode,
    pub allow_writes: bool,
    pub cxx_backend_enabled: bool,
    /// Whether `consult_analyst` and `run_inquiry` are mounted: a subagent driver can be built
    /// and this run is not itself a subagent.
    #[serde(default)]
    pub subagents_enabled: bool,
    /// Which classifier decided the profile, with its confidences or why it fell back.
    #[serde(default)]
    pub classifier: ClassifierOutcome,
}

impl TurnPolicyBridge {
    pub fn from_profile(profile: TurnProfile) -> Self {
        let permission_mode = profile.permission_mode;
        let cxx_backend_enabled = profile.active_backend == "cxx";
        Self {
            profile,
            permission_mode,
            allow_writes: permission_mode.allows_writes(),
            cxx_backend_enabled,
            subagents_enabled: false,
            classifier: ClassifierOutcome::Heuristic,
        }
    }

    pub fn from_profile_for_project(mut profile: TurnProfile, project_dir: &Path) -> Self {
        let cxx_backend_enabled = detect_cxx_workspace(project_dir);
        if !cxx_backend_enabled && profile.active_backend == "cxx" {
            profile.active_backend = "general".to_string();
        }
        let permission_mode = profile.permission_mode;
        Self {
            profile,
            permission_mode,
            allow_writes: permission_mode.allows_writes(),
            cxx_backend_enabled,
            subagents_enabled: false,
            classifier: ClassifierOutcome::Heuristic,
        }
    }

    pub fn pre_tool_guard(
        &self,
        role: AgentRole,
        target_path: &Path,
        pre_content: Option<&str>,
        post_content: Option<&str>,
        delegation_guard: &TestsDelegationGuard,
    ) -> GuardVerdict {
        if !self.allow_writes {
            return GuardVerdict::Block {
                rule: "read_only_permission_mode".into(),
                reason: format!(
                    "Write blocked in {:?} permission mode",
                    self.permission_mode
                ),
            };
        }

        if self.profile.guard_active(GUARD_TESTS_DELEGATION) {
            let deleg = delegation_guard.check(role, target_path);
            if !deleg.is_allow() {
                return deleg;
            }
        }

        if self.profile.guard_active(GUARD_MOVED_BLOCK)
            && is_cxx_source_path(target_path)
            && let (Some(pre), Some(post)) = (pre_content, post_content)
        {
            let moved = MovedBlockCheck::default().check(pre, post);
            if !moved.is_allow() {
                return moved;
            }
        }

        GuardVerdict::Allow
    }
}

pub(crate) fn is_cxx_source_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|s| s.to_ascii_lowercase()).as_deref(),
        Some("cpp" | "cc" | "cxx" | "h" | "hpp" | "c")
    )
}

/// Returns the nominal context window (in tokens) for a provider/model pair.
/// Honors `CODEBOX_CONTEXT_WINDOW` if explicitly set.
pub fn context_window_for_model(provider: &str, model: &str) -> u64 {
    if let Ok(raw) = std::env::var("CODEBOX_CONTEXT_WINDOW")
        && let Ok(parsed) = raw.trim().parse::<u64>()
        && parsed > 0
    {
        return parsed;
    }
    let p = provider.trim().to_lowercase();
    let m = model.trim().to_lowercase();
    if m.contains("gemini") {
        return 1_000_000;
    }
    if m.contains("haiku") {
        return 200_000;
    }
    if m.contains("claude") || matches!(m.as_str(), "sonnet" | "opus") {
        return 1_000_000;
    }
    if m.contains("gpt-5") || m.contains("codex") {
        return 272_000;
    }
    match p.as_str() {
        "gemini" | "gemini-cli" | "gemini_cli" | "agy-cli" | "agy" | "antigravity"
        | "gemini-pro" | "bridge" | "desktop-bridge" | "http-bridge" | "claude-cli"
        | "claude_cli" | "claude-code" | "anthropic" => 1_000_000,
        "codex-cli" | "codex" | "codex_cli" | "openai" => 272_000,
        _ => 200_000,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeadlessRunOutput {
    pub session_id: String,
    pub engine: String,
    pub execution_mode: String,
    pub policy: TurnPolicyBridge,
    pub response: String,
    pub project_dir: PathBuf,
    #[serde(default)]
    pub turns_executed: usize,
    #[serde(default)]
    pub guardrail_interventions: usize,
    #[serde(default)]
    pub touched_files: Vec<String>,
    #[serde(default)]
    pub prompt_tokens: u64,
    #[serde(default)]
    pub completion_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_creation_tokens: u64,
    #[serde(default)]
    pub context_tokens: u64,
    #[serde(default)]
    pub tokens_estimated: bool,
    /// Stop-gate findings still failing when the run ended.
    #[serde(default)]
    pub stop_findings: Vec<String>,
}

fn run_output_from_multi_turn(
    run: MultiTurnRunResult,
    execution_mode: String,
    prompt: &str,
    history: Option<&[rig_core::completion::message::Message]>,
) -> HeadlessRunOutput {
    let estimated = run.total_prompt_tokens == 0 && run.total_completion_tokens == 0;
    let (prompt_tokens, completion_tokens, context_tokens) = if estimated {
        let est_completion = (run.response.len() as u64).div_ceil(4);
        match history {
            Some(msgs) => {
                let est_ctx = estimate_message_tokens(msgs);
                let est_prompt = est_ctx.saturating_sub(est_completion);
                (est_prompt, est_completion, est_ctx)
            }
            None => {
                let est_prompt = (prompt.len() as u64).div_ceil(4);
                (est_prompt, est_completion, est_prompt + est_completion)
            }
        }
    } else {
        (
            run.total_prompt_tokens,
            run.total_completion_tokens,
            run.last_prompt_tokens + run.last_completion_tokens,
        )
    };
    HeadlessRunOutput {
        session_id: run.session_id,
        engine: run.engine,
        execution_mode,
        policy: run.policy,
        response: run.response,
        project_dir: run.project_dir,
        turns_executed: run.turns_executed,
        guardrail_interventions: run.guardrail_interventions,
        touched_files: run.touched_files,
        prompt_tokens,
        completion_tokens,
        cache_read_tokens: run.total_cache_read_tokens,
        cache_creation_tokens: run.total_cache_creation_tokens,
        context_tokens,
        tokens_estimated: estimated,
        stop_findings: run.unresolved_stop_findings,
    }
}

pub struct HarnessRunner {
    /// The Jev classifier, looked up on first use: `None` before, `Some(None)` when no
    /// credential was found.
    jev: Option<Option<Arc<JevTurnClassifier>>>,
}

impl HarnessRunner {
    pub fn new() -> Self {
        Self { jev: None }
    }

    fn jev_classifier(&mut self) -> Option<Arc<JevTurnClassifier>> {
        self.jev
            .get_or_insert_with(|| JevTurnClassifier::discover().map(Arc::new))
            .clone()
    }

    /// Decides the turn's policy: the classifier `config.turn_classifier` names (Jev with its
    /// confidence floors, or the heuristic), then the explicit overrides. A Jev failure falls
    /// back to the heuristic and is recorded on the bridge, never hidden.
    pub async fn classify_turn(&mut self, prompt: &str, config: &HarnessConfig) -> TurnPolicyBridge {
        let backend = if detect_cxx_workspace(&config.project_dir) {
            "cxx"
        } else {
            "general"
        };
        let heuristic = TurnProfile::classify_heuristic(prompt, backend);
        // A project that names a flow for this harness has its turn tree decide the turn when the loop
        // starts, so no classifier question is asked for it here.
        let classifier = if codebox_runtime::flow::FlowHarness::named_in(&config.project_dir) {
            TurnClassifierChoice::Heuristic
        } else {
            config.turn_classifier
        };
        let (profile, outcome) = match classifier {
            TurnClassifierChoice::Heuristic => (heuristic, ClassifierOutcome::Heuristic),
            TurnClassifierChoice::Jev => match self.jev_classifier() {
                None => (
                    heuristic,
                    ClassifierOutcome::Unavailable {
                        reason: "no Jev credential (JEV_TOKEN, TYPESAFE_API_KEY, TREEJEV_API_KEY or ~/.treejev/config.json)".into(),
                    },
                ),
                Some(jev) => match jev.classify(prompt, backend).await {
                    Ok(classification) => profile_from_classification(&classification, heuristic),
                    Err(e) => (
                        heuristic,
                        ClassifierOutcome::Unavailable {
                            reason: format!("{e:#}"),
                        },
                    ),
                },
            },
        };
        let profile = config.turn_profile_override.apply_to(profile);
        let mut policy = TurnPolicyBridge::from_profile_for_project(profile, &config.project_dir);
        policy.classifier = outcome;
        policy
    }

    pub fn classify_with_overrides(
        &mut self,
        prompt: &str,
        backend_name: &str,
        override_cfg: &TurnProfileOverride,
    ) -> TurnPolicyBridge {
        let raw_profile = TurnProfile::classify_heuristic(prompt, backend_name);
        let profile = override_cfg.apply_to(raw_profile);
        TurnPolicyBridge::from_profile(profile)
    }

    pub fn execute_headless(
        &mut self,
        session_id: &str,
        prompt: &str,
        backend_name: &str,
        trace_out: Option<&Path>,
    ) -> Result<HeadlessRunOutput> {
        let policy =
            self.classify_with_overrides(prompt, backend_name, &TurnProfileOverride::default());

        let response = format!(
            "codebox-rig classified turn as {:?} (permission_mode={:?}, cxx_backend={})",
            policy.profile.mode, policy.permission_mode, policy.cxx_backend_enabled
        );

        if let Some(path) = trace_out {
            let writer = RunTraceWriter::new(path)?;
            writer.append(&RunTraceEvent {
                session_id: session_id.to_string(),
                source: "user".to_string(),
                message: prompt.to_string(),
                tool_calls: vec![],
                observations: vec![],
                usage: None,
                extra: None,
            })?;
            writer.append(&RunTraceEvent {
                session_id: session_id.to_string(),
                source: "agent".to_string(),
                message: response.clone(),
                tool_calls: vec![],
                observations: vec![],
                usage: Some(TraceUsage::default()),
                extra: Some(serde_json::to_value(&policy)?),
            })?;
        }

        let est_prompt = (prompt.len() as u64).div_ceil(4);
        let est_completion = (response.len() as u64).div_ceil(4);
        Ok(HeadlessRunOutput {
            session_id: session_id.to_string(),
            engine: "rust".to_string(),
            execution_mode: "heuristic_no_api_key".to_string(),
            policy,
            response,
            project_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            turns_executed: 1,
            guardrail_interventions: 0,
            touched_files: vec![],
            prompt_tokens: est_prompt,
            completion_tokens: est_completion,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            context_tokens: est_prompt + est_completion,
            tokens_estimated: true,
            stop_findings: Vec::new(),
        })
    }

    /// Executes the live multi-turn `rig-core` agent loop when provider credentials or a local
    /// `CODEBOX_BASE_URL` are configured; otherwise falls back cleanly to heuristic mode.
    pub async fn execute_headless_configured(
        &mut self,
        session_id: &str,
        prompt: &str,
        _backend_name: &str,
        config: HarnessConfig,
        trace_out: Option<&Path>,
    ) -> Result<HeadlessRunOutput> {
        let policy = self.classify_turn(prompt, &config).await;

        if config.provider.is_cli_driver() {
            let driver = build_cli_driver(&config.provider)?;
            let mode_name = format!("live_{}", driver.backend_name());
            let run = run_multi_turn_agent(
                &driver,
                session_id,
                prompt,
                config,
                policy,
                trace_out,
            )
            .await?;
            return Ok(run_output_from_multi_turn(run, mode_name, prompt, None));
        }

        if config.provider.is_bridge() {
            let launched_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let chat_key = format!("{session_id}-{launched_ms}");
            let bridge_cfg =
                BridgeConfig::from_env(&config.project_dir, &config.provider.model, chat_key);
            let driver = BridgeDriver::start(bridge_cfg).await?;
            let run = run_multi_turn_agent(
                &driver,
                session_id,
                prompt,
                config,
                policy,
                trace_out,
            )
            .await?;
            return Ok(run_output_from_multi_turn(
                run,
                "live_desktop_bridge".to_string(),
                prompt,
                None,
            ));
        }

        if config.provider.is_live_configured() {
            let driver = RigCoreDriver::new(config.provider.clone());
            let run = run_multi_turn_agent(
                &driver,
                session_id,
                prompt,
                config,
                policy,
                trace_out,
            )
            .await?;
            return Ok(run_output_from_multi_turn(
                run,
                "live_rig_core".to_string(),
                prompt,
                None,
            ));
        }

        self.execute_headless(session_id, prompt, "general", trace_out)
    }
}

impl Default for HarnessRunner {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SessionSnapshot {
    pub session_id: String,
    pub started_at: u64,
    pub chat_generation: u64,
    pub trace_out: Option<PathBuf>,
    pub history: Vec<rig_core::completion::message::Message>,
    pub first_prompt_preview: String,
    pub last_prompt: Option<String>,
    pub prompts_completed: usize,
    pub total_guardrail_interventions: usize,
    pub touched_files: Vec<String>,
    #[serde(default)]
    pub total_prompt_tokens: u64,
    #[serde(default)]
    pub total_completion_tokens: u64,
    #[serde(default)]
    pub total_cache_read_tokens: u64,
    #[serde(default)]
    pub total_cache_creation_tokens: u64,
    #[serde(default)]
    pub context_tokens: u64,
    #[serde(default)]
    pub tokens_estimated: bool,
    #[serde(default)]
    pub compaction_count: usize,
    #[serde(default)]
    pub cli_session_state: CliSessionState,
    pub project_dir: PathBuf,
    pub provider: String,
    pub model: String,
    pub permission_mode: Option<PermissionMode>,
    pub bridge_settings: BridgeSettings,
}

/// Stateful multi-turn interactive session for the `codebox-rig` REPL and TUI.
/// Keeps `rig-core` message history fenced inside `codebox-rig-adapter`.
pub struct InteractiveSession {
    runner: HarnessRunner,
    config: HarnessConfig,
    bridge_settings: BridgeSettings,
    compaction_config: CompactionConfig,
    session_id: String,
    started_at: u64,
    chat_generation: u64,
    trace_out: Option<PathBuf>,
    history: Vec<rig_core::completion::message::Message>,
    first_prompt_preview: String,
    last_prompt: Option<String>,
    pub prompts_completed: usize,
    pub total_guardrail_interventions: usize,
    pub touched_files: Vec<String>,
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,
    pub total_cache_read_tokens: u64,
    pub total_cache_creation_tokens: u64,
    pub context_tokens: u64,
    pub tokens_estimated: bool,
    pub compaction_count: usize,
    cli_session_state: std::sync::Arc<std::sync::Mutex<CliSessionState>>,
}

impl InteractiveSession {
    pub fn new(session_id: impl Into<String>, config: HarnessConfig, trace_out: Option<PathBuf>) -> Self {
        let started_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let compaction_config =
            CompactionConfig::for_provider(&config.provider.provider, &config.provider.model);
        Self {
            runner: HarnessRunner::new(),
            config,
            bridge_settings: BridgeSettings::from_env(),
            compaction_config,
            session_id: session_id.into(),
            started_at,
            chat_generation: 1,
            trace_out,
            history: Vec::new(),
            first_prompt_preview: String::new(),
            last_prompt: None,
            prompts_completed: 0,
            total_guardrail_interventions: 0,
            touched_files: Vec::new(),
            total_prompt_tokens: 0,
            total_completion_tokens: 0,
            total_cache_read_tokens: 0,
            total_cache_creation_tokens: 0,
            context_tokens: 0,
            tokens_estimated: false,
            compaction_count: 0,
            cli_session_state: std::sync::Arc::new(std::sync::Mutex::new(
                CliSessionState::default(),
            )),
        }
    }

    pub fn from_snapshot(snapshot: SessionSnapshot, mut config: HarnessConfig) -> Self {
        config.project_dir = snapshot.project_dir;
        config.provider.provider = snapshot.provider;
        config.provider.model = snapshot.model;
        config.turn_profile_override.permission_mode = snapshot.permission_mode;
        let compaction_config =
            CompactionConfig::for_provider(&config.provider.provider, &config.provider.model);
        Self {
            runner: HarnessRunner::new(),
            config,
            bridge_settings: snapshot.bridge_settings,
            compaction_config,
            session_id: snapshot.session_id,
            started_at: snapshot.started_at,
            chat_generation: snapshot.chat_generation,
            trace_out: snapshot.trace_out,
            history: snapshot.history,
            first_prompt_preview: snapshot.first_prompt_preview,
            last_prompt: snapshot.last_prompt,
            prompts_completed: snapshot.prompts_completed,
            total_guardrail_interventions: snapshot.total_guardrail_interventions,
            touched_files: snapshot.touched_files,
            total_prompt_tokens: snapshot.total_prompt_tokens,
            total_completion_tokens: snapshot.total_completion_tokens,
            total_cache_read_tokens: snapshot.total_cache_read_tokens,
            total_cache_creation_tokens: snapshot.total_cache_creation_tokens,
            context_tokens: snapshot.context_tokens,
            tokens_estimated: snapshot.tokens_estimated,
            compaction_count: snapshot.compaction_count,
            cli_session_state: std::sync::Arc::new(std::sync::Mutex::new(
                snapshot.cli_session_state,
            )),
        }
    }

    pub fn snapshot(&self) -> SessionSnapshot {
        SessionSnapshot {
            session_id: self.session_id.clone(),
            started_at: self.started_at,
            chat_generation: self.chat_generation,
            trace_out: self.trace_out.clone(),
            history: self.history.clone(),
            first_prompt_preview: self.first_prompt_preview.clone(),
            last_prompt: self.last_prompt.clone(),
            prompts_completed: self.prompts_completed,
            total_guardrail_interventions: self.total_guardrail_interventions,
            touched_files: self.touched_files.clone(),
            total_prompt_tokens: self.total_prompt_tokens,
            total_completion_tokens: self.total_completion_tokens,
            total_cache_read_tokens: self.total_cache_read_tokens,
            total_cache_creation_tokens: self.total_cache_creation_tokens,
            context_tokens: self.context_tokens,
            tokens_estimated: self.tokens_estimated,
            compaction_count: self.compaction_count,
            cli_session_state: self.cli_session_state_snapshot(),
            project_dir: self.config.project_dir.clone(),
            provider: self.config.provider.provider.clone(),
            model: self.config.provider.model.clone(),
            permission_mode: self.config.turn_profile_override.permission_mode,
            bridge_settings: self.bridge_settings.clone(),
        }
    }

    pub fn total_session_tokens(&self) -> u64 {
        self.total_prompt_tokens + self.total_completion_tokens
    }

    /// Fresh (non-cached-read) tokens consumed across the session.
    pub fn new_session_tokens(&self) -> u64 {
        self.total_prompt_tokens.saturating_sub(self.total_cache_read_tokens)
            + self.total_completion_tokens
    }

    pub fn context_window_tokens(&self) -> u64 {
        context_window_for_model(&self.config.provider.provider, &self.config.provider.model)
    }

    pub fn compaction_threshold_tokens(&self) -> u64 {
        self.compaction_config
            .effective_threshold(self.context_window_tokens())
    }

    /// Compacts conversation history into a structured checkpoint + recent atomic tail.
    /// Always resets `CliSessionState` when compaction occurs so `--resume` starts cleanly
    /// from the compacted checkpoint instead of replaying stale disk transcripts.
    pub fn compact_history(&mut self, force: bool) -> CompactionReport {
        let ctx_window = self.context_window_tokens();
        let report = compact_messages_if_needed(
            &mut self.history,
            self.context_tokens,
            ctx_window,
            &self.touched_files,
            self.compaction_config,
            force,
        );
        if report.compacted {
            self.context_tokens = report.post_tokens;
            self.compaction_count += 1;
            if let Ok(mut st) = self.cli_session_state.lock() {
                st.reset();
            }
            if let Some(path) = self.trace_out.as_deref()
                && let Ok(writer) = RunTraceWriter::new(path)
            {
                let _ = writer.append(&RunTraceEvent {
                    session_id: self.session_id.clone(),
                    source: "system".to_string(),
                    message: format!(
                        "Compacted {} messages (~{} -> ~{} tokens, threshold {}).",
                        report.dropped_messages,
                        report.pre_tokens,
                        report.post_tokens,
                        report.effective_threshold
                    ),
                    tool_calls: vec![],
                    observations: vec![],
                    usage: None,
                    extra: Some(serde_json::json!({ "compaction": &report })),
                });
            }
        }
        report
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn trace_out(&self) -> Option<&Path> {
        self.trace_out.as_deref()
    }

    pub fn last_prompt(&self) -> Option<&str> {
        self.last_prompt.as_deref()
    }

    pub fn build_metadata(&self) -> SessionMetadata {
        let ended_at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(self.started_at);
        SessionMetadata {
            session_id: self.session_id.clone(),
            started_at: self.started_at,
            ended_at,
            project_dir: self.config.project_dir.display().to_string(),
            provider: self.config.provider.provider.clone(),
            model: self.config.provider.model.clone(),
            prompts_completed: self.prompts_completed,
            guardrail_interventions: self.total_guardrail_interventions,
            first_prompt_preview: self.first_prompt_preview.clone(),
            storage_tier: "active".to_string(),
            trace_file: self
                .trace_out
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            size_bytes: self
                .trace_out
                .as_ref()
                .and_then(|p| fs::metadata(p).ok())
                .map(|m| m.len())
                .unwrap_or(0),
        }
    }

    pub fn bridge_settings(&self) -> &BridgeSettings {
        &self.bridge_settings
    }

    pub fn bridge_settings_mut(&mut self) -> &mut BridgeSettings {
        &mut self.bridge_settings
    }

    pub fn bridge_chat_key(&self) -> String {
        format!("{}-{}", self.session_id, self.chat_generation)
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        self.context_tokens = 0;
        self.chat_generation += 1;
        if let Ok(mut st) = self.cli_session_state.lock() {
            st.reset();
        }
    }

    pub fn cli_session_state_snapshot(&self) -> CliSessionState {
        self.cli_session_state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn config(&self) -> &HarnessConfig {
        &self.config
    }

    pub fn project_dir(&self) -> &Path {
        &self.config.project_dir
    }

    pub fn permission_mode(&self) -> PermissionMode {
        self.config
            .turn_profile_override
            .permission_mode
            .unwrap_or(PermissionMode::WorkspaceWrite)
    }

    pub fn set_permission_mode(&mut self, mode: PermissionMode) {
        self.config.turn_profile_override.permission_mode = Some(mode);
    }

    pub fn set_project_dir(&mut self, target: &str) -> Result<PathBuf> {
        let expanded = expand_user_path(target);
        let candidate = if expanded.is_absolute() {
            expanded
        } else {
            self.config.project_dir.join(expanded)
        };
        if !candidate.is_dir() {
            return Err(anyhow!(
                "Directory does not exist: `{}`",
                candidate.display()
            ));
        }
        let canonical = fs::canonicalize(&candidate).unwrap_or(candidate);
        self.config.project_dir = canonical.clone();
        Ok(canonical)
    }

    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    pub fn set_provider(&mut self, provider: &str, model: Option<&str>) {
        let normalized = provider.to_lowercase();
        self.config.provider.model = model
            .map(|m| ModelProviderConfig::normalize_model_for(&normalized, m))
            .unwrap_or_else(|| ModelProviderConfig::default_model_for(&normalized));
        self.config.provider.provider = normalized;
        self.compaction_config = CompactionConfig::for_provider(
            &self.config.provider.provider,
            &self.config.provider.model,
        );
        if let Ok(mut st) = self.cli_session_state.lock() {
            st.reset();
        }
    }

    pub async fn send(&mut self, prompt: &str) -> Result<HeadlessRunOutput> {
        // Auto-compact cleanly between user turns if context crossed the model-safe threshold.
        let _ = self.compact_history(false);
        let policy = self.runner.classify_turn(prompt, &self.config).await;

        let run_res = if self.config.provider.is_cli_driver() {
            let driver = build_cli_driver_with_state(
                &self.config.provider,
                std::sync::Arc::clone(&self.cli_session_state),
            )?;
            let mode_name = format!("live_{}", driver.backend_name());
            let run = run_multi_turn_agent_with_history(
                &driver,
                &self.session_id,
                prompt,
                self.config.clone(),
                policy,
                self.trace_out.as_deref(),
                &mut self.history,
            )
            .await?;
            run_output_from_multi_turn(run, mode_name, prompt, Some(&self.history))
        } else if self.config.provider.is_bridge() {
            let bridge_cfg = self.bridge_settings.to_config(
                &self.config.project_dir,
                &self.config.provider.model,
                self.bridge_chat_key(),
            );
            let driver = BridgeDriver::start(bridge_cfg).await?;
            let run = run_multi_turn_agent_with_history(
                &driver,
                &self.session_id,
                prompt,
                self.config.clone(),
                policy,
                self.trace_out.as_deref(),
                &mut self.history,
            )
            .await?;
            run_output_from_multi_turn(
                run,
                "live_desktop_bridge".to_string(),
                prompt,
                Some(&self.history),
            )
        } else if self.config.provider.is_live_configured() {
            let driver = RigCoreDriver::new(self.config.provider.clone());
            let run = run_multi_turn_agent_with_history(
                &driver,
                &self.session_id,
                prompt,
                self.config.clone(),
                policy,
                self.trace_out.as_deref(),
                &mut self.history,
            )
            .await?;
            run_output_from_multi_turn(
                run,
                "live_rig_core".to_string(),
                prompt,
                Some(&self.history),
            )
        } else {
            self.runner
                .execute_headless(&self.session_id, prompt, "general", self.trace_out.as_deref())?
        };

        // Propagate any `change_directory` move back into the persistent session.
        self.config.project_dir = run_res.project_dir.clone();
        if self.first_prompt_preview.is_empty() {
            self.first_prompt_preview = truncate_preview(prompt, 80);
        }
        self.last_prompt = Some(prompt.to_string());
        self.prompts_completed += 1;
        self.total_guardrail_interventions += run_res.guardrail_interventions;
        self.total_prompt_tokens += run_res.prompt_tokens;
        self.total_completion_tokens += run_res.completion_tokens;
        self.total_cache_read_tokens += run_res.cache_read_tokens;
        self.total_cache_creation_tokens += run_res.cache_creation_tokens;
        self.context_tokens = run_res.context_tokens;
        if run_res.tokens_estimated {
            self.tokens_estimated = true;
        }
        for f in &run_res.touched_files {
            if !self.touched_files.contains(f) {
                self.touched_files.push(f.clone());
            }
        }
        Ok(run_res)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn headless_runner_emits_valid_jsonl_trace_and_enforces_read_only_policy() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let trace_path = std::env::temp_dir().join(format!("codebox_trace_{stamp}.jsonl"));

        let mut runner = HarnessRunner::new();
        let out = runner
            .execute_headless(
                "sess-1",
                "find all callers of processBlock",
                "cxx",
                Some(&trace_path),
            )
            .unwrap();

        assert!(!out.policy.allow_writes);
        let guard = TestsDelegationGuard::new(Vec::<String>::new());
        let verdict = out.policy.pre_tool_guard(
            AgentRole::Primary,
            Path::new("Source/Main.cpp"),
            None,
            None,
            &guard,
        );
        assert!(verdict.is_block());

        let raw = fs::read_to_string(&trace_path).unwrap();
        let lines: Vec<&str> = raw.lines().collect();
        assert_eq!(lines.len(), 2);
        let parsed: RunTraceEvent = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(parsed.source, "agent");

        let _ = fs::remove_file(&trace_path);
    }

    #[test]
    fn turn_profile_toml_override_applies_permission_mode_to_runner() {
        let ov = TurnProfileOverride::from_toml_str(
            "max_turns = 12\npermission_mode = \"workspace_write\"\n",
        )
        .unwrap();
        let mut runner = HarnessRunner::new();
        let policy = runner.classify_with_overrides("hello", "cxx", &ov);
        assert!(policy.allow_writes);
        assert_eq!(policy.permission_mode, PermissionMode::WorkspaceWrite);
        assert_eq!(ov.max_turns, 12);
    }
}
