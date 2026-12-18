//! Modular subscription-backed CLI `ModelTurnDriver` framework.
//!
//! Runs any local, unmodified subscription CLI (`claude`, `agy`, `gemini`, `codex`) as a
//! single-turn, disarmed completion backend behind `ModelTurnDriver` so `codebox-rig` stays
//! the sole agent harness (owning tools, `codebox-guardrails`, `TurnPolicyBridge`,
//! `TurnDiffTracker`, and `RunTraceWriter`) with zero API keys.
//!
//! Adding a new CLI provider requires implementing only `CliBackend`:
//! - `continuity`: how the conversation reaches the model from one step to the next. There is no default,
//!   so every backend states it, and the session shows the user which one each step used.
//! - `build_invocation` and `build_invocation_with_resume`: CLI binary, isolation flags, stripped API-key
//!   env vars, prompt delivery, and the CLI's own resume flag for a backend that resumes
//! - `parse_output`: unwrap the CLI's envelope and hand text/JSON to `extract_structured_turn`; a backend
//!   that resumes also returns its session ID from `parse_output_detailed`
//!
//! One contract for every backend (`AGENT_PROCEDURES.md`, *One contract for every model transport*): a
//! backend whose continuity is `Resumes` is sent the whole conversation once, then only the messages added
//! since; one whose continuity is `ResendsHistory` is sent the whole conversation at every step. Both are
//! counted in `CliSessionState` (`resumed_steps`, `full_history_steps`) and shown in the status line.

use crate::TraceToolCall;
use crate::config::ModelProviderConfig;
use crate::model_driver::{ModelTurnDriver, ModelTurnResponse};
use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::{AssistantContent, Message, ToolResultContent, UserContent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const DEFAULT_TIMEOUT_SECS: u64 = 180;

/// Persistent CLI session tracking for `--resume` delta prompting and cache telemetry.
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CliSessionState {
    pub resume_session_id: Option<String>,
    pub synced_message_count: usize,
    /// Length and content hash of the exact `messages` slice sent on the last synced turn.
    /// Prevents corrupt `--resume` deltas if history is compacted, rolled back, or edited.
    pub synced_input_len: usize,
    pub synced_input_hash: u64,
    pub system_prompt_hash: u64,
    pub provider: String,
    pub model: String,
    pub last_cache_read_tokens: u64,
    pub last_cache_creation_tokens: u64,
    pub total_cache_read_tokens: u64,
    pub repair_fallbacks_triggered: usize,
    /// Model steps sent as only the messages added since the backend's saved session.
    pub resumed_steps: u64,
    /// Model steps sent as the whole conversation: the first step of a session, a step after the saved
    /// session no longer matched (another system prompt, model or history), a failed resume, and every step
    /// of a backend whose continuity is `ResendsHistory`.
    pub full_history_steps: u64,
    /// The last reply wrote tool results of its own after its call block, so the next prompt says they were
    /// not results.
    pub invented_results: bool,
}

/// What the model is told after a reply that wrote its own tool results.
pub const INVENTED_RESULTS_NOTE: &str = "[HARNESS] Your last reply went on after its </tool_calls> block and wrote what read as the tools' results. No tool had run yet, so those were not results: that text was discarded and the person never saw it, so do not mention it. The tools' results are only the [TOOL_RESULT] blocks the harness sends; base your next step on those alone.";

/// Whether a reply goes on after its first call block with text written as a tool's result. A model that
/// does this (claude-cli sonnet, 2026-12-18) then reports the invented results as what it found.
fn invents_results(reply: &str) -> bool {
    const RESULT_MARKERS: &[&str] = &[
        "<tool_call_result",
        "<tool_result",
        "<tool_response",
        "<function_results",
        "[TOOL_RESULT",
    ];
    reply.find("</tool_calls>").is_some_and(|close| {
        let after = &reply[close..];
        RESULT_MARKERS.iter().any(|marker| after.contains(marker))
    })
}

/// How a backend carries the conversation from one model step to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Continuity {
    /// The CLI keeps the conversation under a session ID it returns: the driver sends the whole conversation
    /// once, then only the messages added since, with that ID.
    Resumes,
    /// The CLI keeps nothing between calls: the driver sends the whole conversation at every step.
    ResendsHistory,
}

impl CliSessionState {
    pub fn reset(&mut self) {
        self.resume_session_id = None;
        self.synced_message_count = 0;
        self.synced_input_len = 0;
        self.synced_input_hash = 0;
        self.system_prompt_hash = 0;
        self.provider.clear();
        self.model.clear();
    }
}

/// Parsed output returned by a `CliBackend`, including optional session/cache metadata.
#[derive(Debug, Clone)]
pub struct ParsedCliOutput {
    pub response: ModelTurnResponse,
    pub session_id: Option<String>,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    /// Set when the model attempted a tool-call payload that failed JSON parsing,
    /// signaling `SubprocessCliDriver` to run an on-demand `--json-schema` repair turn.
    pub parse_repair_needed: Option<(String, String)>,
}

/// Concrete subprocess launch plan built by a `CliBackend`.
#[derive(Debug, Clone)]
pub struct CliInvocation {
    pub binary: String,
    pub args: Vec<String>,
    pub stdin_payload: Option<String>,
    pub env_remove: Vec<String>,
    pub env_set: Vec<(String, String)>,
    pub output_file: Option<PathBuf>,
    pub temp_files: Vec<PathBuf>,
}

/// Pluggable adapter trait for any local subscription CLI (Claude Code, Antigravity `agy`,
/// Gemini CLI, Codex CLI, or custom local wrappers).
pub trait CliBackend: Send + Sync {
    /// Short identifier used in `execution_mode` (e.g. `"claude_cli"`, `"agy_cli"`).
    fn name(&self) -> &'static str;

    /// Whether this CLI accepts a dedicated `--system-prompt` flag.
    /// If `false`, the shared driver embeds `system_prompt` at the top of the rendered prompt.
    fn supports_system_prompt_flag(&self) -> bool {
        false
    }

    /// Whether this CLI supports strict JSON-schema enforcement (used for on-demand repair).
    fn supports_json_schema(&self) -> bool {
        false
    }

    /// How this CLI carries the conversation between steps. Required: a backend states it, it is never
    /// assumed.
    fn continuity(&self) -> Continuity;

    fn build_invocation(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation>;

    /// The invocation for a step. `resume_session_id` is given only to a backend whose continuity is
    /// `Resumes`, and that backend must pass it to its CLI.
    fn build_invocation_with_resume(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
        resume_session_id: Option<&str>,
    ) -> Result<CliInvocation>;

    fn parse_output(
        &self,
        stdout: &str,
        stderr: &str,
        output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ModelTurnResponse>;

    fn parse_output_detailed(
        &self,
        stdout: &str,
        stderr: &str,
        output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ParsedCliOutput> {
        let response = self.parse_output(stdout, stderr, output_file_content, expect_structured)?;
        Ok(ParsedCliOutput {
            response,
            session_id: None,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            parse_repair_needed: None,
        })
    }
}

/// Generic `ModelTurnDriver` that executes any `CliBackend` in a neutral working directory
/// with stripped API-key env vars, bounded timeout, and RAII temp-file cleanup.
pub struct SubprocessCliDriver {
    backend: Box<dyn CliBackend>,
    model: Option<String>,
    timeout_secs: u64,
    session_state: Arc<Mutex<CliSessionState>>,
    /// Native tool calls for the `claude` CLI (`claude_native`); `None` keeps the `<tool_calls>` text protocol.
    native: Option<crate::claude_native::NativeClaude>,
}

impl SubprocessCliDriver {
    pub fn new(backend: Box<dyn CliBackend>, model: Option<String>, timeout_secs: u64) -> Self {
        Self::with_session_state(
            backend,
            model,
            timeout_secs,
            Arc::new(Mutex::new(CliSessionState::default())),
        )
    }

    pub fn with_session_state(
        backend: Box<dyn CliBackend>,
        model: Option<String>,
        timeout_secs: u64,
        session_state: Arc<Mutex<CliSessionState>>,
    ) -> Self {
        Self {
            backend,
            model,
            timeout_secs: timeout_secs.max(1),
            session_state,
            native: None,
        }
    }

    /// Gives the model the workspace tools as native tools of the `claude` CLI (`claude_native`).
    pub fn with_native_claude_tools(mut self, binary: impl Into<String>) -> Self {
        self.native = Some(crate::claude_native::NativeClaude::new(binary.into()));
        self
    }

    pub fn backend_name(&self) -> &'static str {
        self.backend.name()
    }

    pub fn session_state(&self) -> CliSessionState {
        self.session_state
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    async fn run_invocation(
        &self,
        inv: CliInvocation,
        expect_structured: bool,
    ) -> Result<ParsedCliOutput> {
        struct TempGuard(Vec<PathBuf>);
        impl Drop for TempGuard {
            fn drop(&mut self) {
                for p in &self.0 {
                    let _ = fs::remove_file(p);
                }
            }
        }
        let _cleanup = TempGuard(inv.temp_files.clone());

        let mut cmd = Command::new(&inv.binary);
        cmd.args(&inv.args)
            // Neutral working directory prevents repo CLAUDE.md, GEMINI.md, .mcp.json,
            // or project hooks from contaminating `codebox-rig` turns.
            .current_dir(std::env::temp_dir())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        if inv.stdin_payload.is_some() {
            cmd.stdin(Stdio::piped());
        } else {
            cmd.stdin(Stdio::null());
        }

        for k in &inv.env_remove {
            cmd.env_remove(k);
        }
        for (k, v) in &inv.env_set {
            cmd.env(k, v);
        }

        let mut child = cmd.spawn().with_context(|| {
            format!(
                "failed to spawn `{}` for `{}` driver (ensure CLI is installed and on PATH)",
                inv.binary,
                self.backend.name()
            )
        })?;

        if let Some(payload) = &inv.stdin_payload
            && let Some(mut stdin) = child.stdin.take()
        {
            stdin
                .write_all(payload.as_bytes())
                .await
                .with_context(|| format!("failed to write prompt to `{}` stdin", inv.binary))?;
            stdin
                .shutdown()
                .await
                .with_context(|| format!("failed to close `{}` stdin", inv.binary))?;
        }

        let output = tokio::time::timeout(
            Duration::from_secs(self.timeout_secs),
            child.wait_with_output(),
        )
        .await
        .map_err(|_| {
            anyhow!(
                "{} CLI turn timed out after {}s",
                self.backend.name(),
                self.timeout_secs
            )
        })??;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        let output_file_content = inv
            .output_file
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok());
        if (invents_results(&stdout) || output_file_content.as_deref().is_some_and(invents_results))
            && let Ok(mut st) = self.session_state.lock()
        {
            st.invented_results = true;
        }

        if !output.status.success() {
            if let Err(parsed_err) = self.backend.parse_output_detailed(
                &stdout,
                &stderr,
                output_file_content.as_deref(),
                expect_structured,
            ) && stdout.trim_start().starts_with('{')
            {
                return Err(parsed_err);
            }
            let err_detail = match (stderr.trim(), stdout.trim()) {
                ("", out) => out.to_string(),
                (err, "") => err.to_string(),
                (err, out) if err == out => err.to_string(),
                (err, out) => format!("{err} | stdout: {out}"),
            };
            return Err(anyhow!(
                "{} CLI exited with {}: {}",
                self.backend.name(),
                output.status,
                err_detail
            ));
        }

        self.backend.parse_output_detailed(
            &stdout,
            &stderr,
            output_file_content.as_deref(),
            expect_structured,
        )
    }
}

pub(crate) fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

pub(crate) fn hash_messages_prefix(messages: &[Message]) -> u64 {
    let mut buf = String::new();
    for (idx, msg) in messages.iter().enumerate() {
        append_rendered_message(&mut buf, idx, msg, false);
    }
    hash_str(&buf)
}

fn read_timeout_env(primary: &str) -> u64 {
    std::env::var(primary)
        .or_else(|_| std::env::var("CODEBOX_CLI_TIMEOUT_SECS"))
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(DEFAULT_TIMEOUT_SECS)
}

fn read_bin_env(env_var: &str, default_bin: &str) -> String {
    std::env::var(env_var)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_bin.to_string())
}

/// Factory resolving `ModelProviderConfig` into the matching `SubprocessCliDriver`.
pub fn build_cli_driver(cfg: &ModelProviderConfig) -> Result<SubprocessCliDriver> {
    build_cli_driver_with_state(cfg, Arc::new(Mutex::new(CliSessionState::default())))
}

/// Factory resolving `ModelProviderConfig` with shared `CliSessionState` for persistent
/// `--resume` sessions across interactive turns.
pub fn build_cli_driver_with_state(
    cfg: &ModelProviderConfig,
    session_state: Arc<Mutex<CliSessionState>>,
) -> Result<SubprocessCliDriver> {
    let model = if cfg.model.trim().is_empty() {
        None
    } else {
        Some(cfg.model.clone())
    };
    match cfg.provider.to_lowercase().as_str() {
        "claude-cli" | "claude_cli" | "claude-code" => {
            let backend = ClaudeCliBackend::from_env();
            let binary = backend.binary.clone();
            let driver = SubprocessCliDriver::with_session_state(
                Box::new(backend),
                model,
                read_timeout_env("CODEBOX_CLAUDE_TIMEOUT_SECS"),
                session_state,
            );
            // `CODEBOX_CLAUDE_TOOLS=text` keeps the `<tool_calls>` text protocol.
            let text = std::env::var("CODEBOX_CLAUDE_TOOLS").is_ok_and(|v| v.trim() == "text");
            Ok(if text {
                driver
            } else {
                driver.with_native_claude_tools(binary)
            })
        }
        "agy-cli" | "agy" | "antigravity" | "gemini-pro" => {
            Ok(SubprocessCliDriver::with_session_state(
                Box::new(AgyCliBackend::from_env()),
                model,
                read_timeout_env("CODEBOX_AGY_TIMEOUT_SECS"),
                session_state,
            ))
        }
        "gemini-cli" | "gemini_cli" => Ok(SubprocessCliDriver::with_session_state(
            Box::new(GeminiCliBackend::from_env()),
            model,
            read_timeout_env("CODEBOX_GEMINI_TIMEOUT_SECS"),
            session_state,
        )),
        "codex-cli" | "codex" | "codex_cli" => Ok(SubprocessCliDriver::with_session_state(
            Box::new(CodexCliBackend::from_env()),
            model,
            read_timeout_env("CODEBOX_CODEX_TIMEOUT_SECS"),
            session_state,
        )),
        other => Err(anyhow!("unsupported CLI driver provider `{other}`")),
    }
}

/// Where a saved CLI session can be resumed for `messages`: its ID and the index of the first message it has
/// not seen. Requires the same provider, model and system prompt (`sys_hash`), and the exact messages the
/// session was last given as a prefix of `messages`, so compaction or a rollback never sends a corrupt delta.
pub(crate) fn resume_point(
    st: &CliSessionState,
    provider: &str,
    model: &str,
    sys_hash: u64,
    messages: &[Message],
) -> Option<(String, usize)> {
    let sid = st.resume_session_id.as_ref()?;
    let provider_ok = st.provider.is_empty() || st.provider == provider;
    let model_ok = st.model == model;
    let prefix_ok = st.synced_input_len > 0
        && st.synced_input_len <= messages.len()
        && hash_messages_prefix(&messages[..st.synced_input_len]) == st.synced_input_hash;
    (provider_ok
        && model_ok
        && prefix_ok
        && st.system_prompt_hash == sys_hash
        && st.synced_message_count > 0
        && st.synced_message_count < messages.len())
    .then(|| (sid.clone(), st.synced_message_count))
}

#[async_trait]
impl ModelTurnDriver for SubprocessCliDriver {
    async fn next_turn(
        &self,
        system_prompt: &str,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<ModelTurnResponse> {
        let expect_structured = !tools.is_empty();
        if expect_structured && let Some(native) = &self.native {
            let step = crate::claude_native::Step {
                model: self.model.as_deref(),
                timeout: Duration::from_secs(self.timeout_secs),
                state: &self.session_state,
                system_prompt,
                messages,
                tools,
            };
            match native.turn(step).await {
                // The CLI could not reach the harness's tool server: this step goes by the text protocol.
                Err(err) if crate::claude_native::is_unavailable(&err) => {
                    tracing::warn!(
                        "claude CLI native tools unavailable, using text tool calls: {err:#}"
                    );
                }
                other => return other,
            }
        }

        // Move static compact tool definitions into `effective_system_prompt` when the backend
        // supports `--system-prompt`, keeping the prompt prefix byte-identical for caching.
        let compact_tools = render_compact_tool_catalog(tools);
        let effective_system_prompt = if compact_tools.is_empty() {
            system_prompt.to_string()
        } else {
            format!("{}\n\n{compact_tools}", system_prompt.trim())
        };
        let sys_hash = hash_str(&effective_system_prompt);
        let active_provider = self.backend.name();
        let active_model = self.model.as_deref().unwrap_or("");

        // Determine whether we can `--resume` an existing CLI session with only delta messages.
        // Requires exact system_prompt_hash, provider/model match, AND exact prefix hash over
        // `messages[..synced_input_len]` so compaction or rollbacks never send corrupt deltas.
        let resumes = self.backend.continuity() == Continuity::Resumes;
        let active_resume: Option<(String, usize)> = if resumes {
            self.session_state
                .lock()
                .ok()
                .and_then(|st| resume_point(&st, active_provider, active_model, sys_hash, messages))
        } else {
            None
        };

        let (rendered_prompt, resume_id) = if let Some((sid, start_idx)) = active_resume {
            (render_delta_messages(&messages[start_idx..]), Some(sid))
        } else {
            let embedded_sys = if self.backend.supports_system_prompt_flag() {
                None
            } else {
                Some(effective_system_prompt.as_str())
            };
            (render_turn_prompt_with_system(embedded_sys, messages), None)
        };

        // After a reply that wrote its own tool results, the next prompt says first that they were not results.
        let invented = self
            .session_state
            .lock()
            .ok()
            .is_some_and(|mut st| std::mem::take(&mut st.invented_results));
        let note = if invented {
            format!("{INVENTED_RESULTS_NOTE}\n\n")
        } else {
            String::new()
        };
        let rendered_prompt = format!("{note}{rendered_prompt}");

        // Pass 1: Optimistic 1-turn execution (NO `--json-schema` on the happy path).
        let inv = self.backend.build_invocation_with_resume(
            &effective_system_prompt,
            &rendered_prompt,
            None,
            self.model.as_deref(),
            resume_id.as_deref(),
        )?;

        let mut resumed_ok = resume_id.is_some();
        let mut parsed = match self.run_invocation(inv, expect_structured).await {
            Ok(p) => p,
            Err(_err) if resume_id.is_some() => {
                resumed_ok = false;
                // If `--resume` failed (e.g., expired session), transparently reset and retry
                // once with the full conversation history.
                if let Ok(mut st) = self.session_state.lock() {
                    st.reset();
                }
                let embedded_sys = if self.backend.supports_system_prompt_flag() {
                    None
                } else {
                    Some(effective_system_prompt.as_str())
                };
                let full_prompt = format!(
                    "{note}{}",
                    render_turn_prompt_with_system(embedded_sys, messages)
                );
                let retry_inv = self.backend.build_invocation_with_resume(
                    &effective_system_prompt,
                    &full_prompt,
                    None,
                    self.model.as_deref(),
                    None,
                )?;
                self.run_invocation(retry_inv, expect_structured).await?
            }
            Err(err) => return Err(err),
        };

        // Pass 2 (On-Demand Strict Schema Repair): ONLY triggered if the model emitted a
        // malformed tool-call payload that failed JSON parsing.
        if let Some((raw_broken, parse_err)) = parsed.parse_repair_needed.take()
            && self.backend.supports_json_schema()
        {
            let schema_str = serde_json::to_string(&turn_output_json_schema())?;
            let repair_prompt = format!(
                "Your previous tool-call response had invalid JSON ({parse_err}). \
                 Re-emit ONLY the valid structured object for this response:\n\n{raw_broken}"
            );
            let repair_inv = self.backend.build_invocation_with_resume(
                &effective_system_prompt,
                &repair_prompt,
                Some(&schema_str),
                self.model.as_deref(),
                parsed.session_id.as_deref().or(resume_id.as_deref()),
            )?;
            if let Ok(repaired) = self.run_invocation(repair_inv, true).await {
                let combined_prompt =
                    parsed.response.prompt_tokens + repaired.response.prompt_tokens;
                let combined_completion =
                    parsed.response.completion_tokens + repaired.response.completion_tokens;
                let combined_cache_read =
                    parsed.response.cache_read_tokens + repaired.response.cache_read_tokens;
                let combined_cache_creation =
                    parsed.response.cache_creation_tokens + repaired.response.cache_creation_tokens;
                parsed.response = ModelTurnResponse {
                    text: repaired.response.text,
                    tool_calls: repaired.response.tool_calls,
                    prompt_tokens: combined_prompt,
                    completion_tokens: combined_completion,
                    cache_read_tokens: combined_cache_read,
                    cache_creation_tokens: combined_cache_creation,
                };
                if repaired.session_id.is_some() {
                    parsed.session_id = repaired.session_id;
                }
                parsed.cache_read_tokens += repaired.cache_read_tokens;
                parsed.cache_creation_tokens += repaired.cache_creation_tokens;
                if let Ok(mut st) = self.session_state.lock() {
                    st.repair_fallbacks_triggered += 1;
                }
            }
        }

        // Update persistent session state & cache telemetry.
        let current_input_hash = hash_messages_prefix(messages);
        if let Ok(mut st) = self.session_state.lock() {
            st.last_cache_read_tokens = parsed.cache_read_tokens;
            st.last_cache_creation_tokens = parsed.cache_creation_tokens;
            st.total_cache_read_tokens += parsed.cache_read_tokens;
            // A step counts as resumed only when its resume call itself succeeded.
            if resumed_ok {
                st.resumed_steps += 1;
            } else {
                st.full_history_steps += 1;
            }
            // After a failed resume the old ID is dead: only the new call's own ID is kept.
            let kept_id = if resumed_ok { resume_id } else { None };
            if resumes && let Some(sid) = parsed.session_id.or(kept_id) {
                st.resume_session_id = Some(sid);
                st.system_prompt_hash = sys_hash;
                st.synced_input_len = messages.len();
                st.synced_input_hash = current_input_hash;
                st.provider = active_provider.to_string();
                st.model = active_model.to_string();
                let assistant_pushed = usize::from(
                    !parsed.response.text.is_empty() || !parsed.response.tool_calls.is_empty(),
                );
                st.synced_message_count = messages.len() + assistant_pushed;
            }
        }

        Ok(parsed.response)
    }
}

/// Canonical JSON Schema enforced for every structured tool-calling turn.
pub fn turn_output_json_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "text": {
                "type": "string",
                "description": "Assistant reasoning or final user-facing answer. Keep concise when emitting tool calls."
            },
            "tool_calls": {
                "type": "array",
                "description": "Zero or more workspace tool calls to execute next. Leave empty when giving the final answer.",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {
                            "type": "string",
                            "description": "Short unique call identifier (e.g. call_1)."
                        },
                        "name": {
                            "type": "string",
                            "description": "Exact tool name from the available tools catalog."
                        },
                        "arguments": {
                            "type": "object",
                            "description": "JSON object matching the tool's parameter schema."
                        }
                    },
                    "required": ["name", "arguments"],
                    "additionalProperties": false
                }
            }
        },
        "required": ["text", "tool_calls"],
        "additionalProperties": false
    })
}

fn compact_param_type(prop: &Value) -> String {
    if let Some(arr) = prop.get("enum").and_then(|v| v.as_array()) {
        let vals: Vec<String> = arr
            .iter()
            .filter_map(|x| x.as_str().map(|s| format!("\"{s}\"")))
            .collect();
        if !vals.is_empty() {
            return vals.join("|");
        }
    }
    match prop.get("type").and_then(|v| v.as_str()) {
        Some("string") => "str".to_string(),
        Some("integer") => {
            match (
                prop.get("minimum").and_then(|v| v.as_i64()),
                prop.get("maximum").and_then(|v| v.as_i64()),
            ) {
                (Some(lo), Some(hi)) => format!("{lo}..{hi}"),
                _ => "int".to_string(),
            }
        }
        Some("boolean") => "bool".to_string(),
        Some("array") => match prop.get("items") {
            Some(items) => format!("{}[]", compact_param_type(items)),
            None => "any[]".to_string(),
        },
        Some("object") => match prop.get("properties").and_then(|v| v.as_object()) {
            Some(_) => format!("{{{}}}", compact_params(prop).join(", ")),
            None => "object".to_string(),
        },
        Some(other) => other.to_string(),
        None => "any".to_string(),
    }
}

/// One schema object's properties, sorted, as `name`, `name?` or `name: type`: the same form
/// for a tool's parameters and for the objects nested inside them, so the model sees the shape
/// of every argument it has to build.
fn compact_params(schema: &Value) -> Vec<String> {
    let required: Vec<&str> = schema
        .get("required")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    let mut params = Vec::new();
    if let Some(props) = schema.get("properties").and_then(|v| v.as_object()) {
        let mut keys: Vec<&String> = props.keys().collect();
        keys.sort();
        for k in keys {
            let opt = if required.iter().any(|r| r == k) {
                ""
            } else {
                "?"
            };
            let ty = compact_param_type(&props[k]);
            if ty == "str" {
                params.push(format!("{k}{opt}"));
            } else {
                params.push(format!("{k}{opt}: {ty}"));
            }
        }
    }
    params
}

/// A tool's description as the model is shown it: its first sentence, without a parenthesised aside.
pub(crate) fn short_tool_description(description: &str) -> &str {
    description
        .split('.')
        .next()
        .unwrap_or(description)
        .split(" (")
        .next()
        .unwrap_or(description)
        .trim()
}

/// Environment variables removed from every `claude` CLI process.
pub(crate) fn claude_env_remove() -> Vec<String> {
    vec![
        "ANTHROPIC_API_KEY".to_string(),
        // Ensure `CLAUDE_CODE_SIMPLE` (which disables OAuth/keychain auth) is never inherited.
        "CLAUDE_CODE_SIMPLE".to_string(),
        // Ensure prompt history / session transcripts ARE written so `--resume` works on Turn 2+.
        "CLAUDE_CODE_SKIP_PROMPT_HISTORY".to_string(),
    ]
}

/// Environment set for every `claude` CLI process. `safe_mode` adds `CLAUDE_CODE_SAFE_MODE`, the OAuth-safe
/// equivalent of `--bare`, which also removes the MCP servers the native tool path depends on; everything
/// else it strips is switched off here one by one, and `--setting-sources ""`, `--strict-mcp-config` and
/// `--disable-slash-commands` keep user and project settings, servers and commands out.
pub(crate) fn claude_env_set(safe_mode: bool) -> Vec<(String, String)> {
    let mut env = vec![
        (
            "ENABLE_CLAUDEAI_MCP_SERVERS".to_string(),
            "false".to_string(),
        ),
        (
            "CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_string(),
            "1".to_string(),
        ),
        (
            "CLAUDE_CODE_DISABLE_CLAUDE_MDS".to_string(),
            "1".to_string(),
        ),
        (
            "CLAUDE_CODE_ATTRIBUTION_HEADER".to_string(),
            "0".to_string(),
        ),
        (
            "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS".to_string(),
            "1".to_string(),
        ),
        (
            "CLAUDE_CODE_DISABLE_BUNDLED_SKILLS".to_string(),
            "1".to_string(),
        ),
        (
            "CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS".to_string(),
            "1".to_string(),
        ),
        ("CLAUDE_CODE_DISABLE_ARTIFACT".to_string(), "1".to_string()),
        (
            "CLAUDE_CODE_DISABLE_ADVISOR_TOOL".to_string(),
            "1".to_string(),
        ),
        ("CLAUDE_CODE_DISABLE_CRON".to_string(), "1".to_string()),
        ("CLAUDE_CODE_DISABLE_WORKFLOWS".to_string(), "1".to_string()),
        (
            "CLAUDE_CODE_DISABLE_TERMINAL_TITLE".to_string(),
            "1".to_string(),
        ),
        (
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".to_string(),
            "1".to_string(),
        ),
        ("CLAUDE_CODE_ENABLE_CFC".to_string(), "0".to_string()),
        (
            "CLAUDE_CODE_SIMPLE_SYSTEM_PROMPT".to_string(),
            "1".to_string(),
        ),
    ];
    if safe_mode {
        env.push(("CLAUDE_CODE_SAFE_MODE".to_string(), "1".to_string()));
    }
    env
}

/// Renders a compact, deterministic typed-signature tool catalog (~4x smaller than raw JSON Schema).
pub fn render_compact_tool_catalog(tools: &[ToolDefinition]) -> String {
    if tools.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "## Workspace Tools\n\
         Do NOT invoke built-in CLI tools, shell, or filesystem commands directly.\n\
         Reply in plain text when no tool is needed.\n\
         To call tools, include: <tool_calls>[{\"name\":\"<tool>\",\"arguments\":{...}}]</tool_calls>\n\
         End the reply at </tool_calls>: the results come back in the next message as [TOOL_RESULT] blocks. \
         Never write a tool's result yourself.\n",
    );
    for tool in tools {
        let params = compact_params(&tool.parameters);
        let short_desc = short_tool_description(&tool.description);
        out.push_str(&format!(
            "- {}({}) — {short_desc}\n",
            tool.name,
            params.join(", ")
        ));
    }
    out.trim_end().to_string()
}

fn append_rendered_message(out: &mut String, idx: usize, msg: &Message, single_delta: bool) {
    match msg {
        Message::System { content } => {
            if single_delta {
                out.push_str(content);
                out.push('\n');
            } else {
                out.push_str(&format!("\n### Turn {} [SYSTEM]\n{}\n", idx + 1, content));
            }
        }
        Message::User { content } => {
            if !single_delta {
                // A message that carries tool results is the tools' output, not the user's words.
                let answers_calls = content
                    .iter()
                    .any(|item| matches!(item, UserContent::ToolResult(_)));
                let who = if answers_calls {
                    "TOOL_RESULTS"
                } else {
                    "USER"
                };
                out.push_str(&format!("\n### Turn {} [{who}]\n", idx + 1));
            }
            for item in content {
                match item {
                    UserContent::Text(t) => {
                        out.push_str(&t.text);
                        out.push('\n');
                    }
                    UserContent::ToolResult(tr) => {
                        let status = if tr.is_error { "ERROR" } else { "OK" };
                        out.push_str(&format!(
                            "[TOOL_RESULT id={} name={} status={}]\n",
                            tr.call, tr.name, status
                        ));
                        for block in &tr.content {
                            if let ToolResultContent::Text(t) = block {
                                out.push_str(&t.text);
                                out.push('\n');
                            }
                        }
                        out.push_str("[/TOOL_RESULT]\n");
                    }
                    _ => {}
                }
            }
        }
        Message::Assistant(assistant) => {
            if !single_delta {
                out.push_str(&format!("\n### Turn {} [ASSISTANT]\n", idx + 1));
            }
            for item in &assistant.content {
                match item {
                    AssistantContent::Text(t) => {
                        out.push_str(&t.text);
                        out.push('\n');
                    }
                    AssistantContent::ToolCall(tc) => {
                        let args_str = serde_json::to_string(&tc.function.arguments)
                            .unwrap_or_else(|_| "{}".to_string());
                        out.push_str(&format!(
                            "[TOOL_CALL id={} name={}] {}\n",
                            tc.id, tc.function.name, args_str
                        ));
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Renders only the new delta messages for a persistent `--resume` turn.
pub fn render_delta_messages(delta: &[Message]) -> String {
    let mut out = String::new();
    let single = delta.len() == 1;
    for (idx, msg) in delta.iter().enumerate() {
        append_rendered_message(&mut out, idx, msg, single);
    }
    out.trim_end().to_string()
}

pub(crate) fn render_turn_prompt_with_system(
    embedded_system_prompt: Option<&str>,
    messages: &[Message],
) -> String {
    let mut out = String::new();
    if let Some(sys) = embedded_system_prompt {
        out.push_str("## System Instructions\n");
        out.push_str(sys.trim());
        out.push_str("\n\n");
    }
    if messages.len() == 1
        && let Some(Message::User { content }) = messages.first()
    {
        let is_plain_text = content.iter().all(|c| matches!(c, UserContent::Text(_)));
        if is_plain_text {
            append_rendered_message(&mut out, 0, &messages[0], true);
            return out.trim_end().to_string();
        }
    }
    out.push_str("## Conversation\n");
    for (idx, msg) in messages.iter().enumerate() {
        append_rendered_message(&mut out, idx, msg, false);
    }
    // The whole conversation reaches the CLI as one message, so the prompt says which turn is the one to
    // answer. The rule for the user's latest message is the response check's (`kernel_response::is_request`).
    if let Some(at) = messages
        .iter()
        .rposition(crate::kernel_response::is_request)
    {
        let request = crate::kernel_response::request_text(&messages[at]);
        out.push_str(&format!(
            "\n## The message to answer\nThe user's latest message is Turn {}:\n\n{}\n\nEvery turn before Turn {} has already been answered. Work on Turn {} and the turns after it, and answer Turn {}.\n",
            at + 1,
            request.trim(),
            at + 1,
            at + 1,
            at + 1
        ));
    }
    out.trim_end().to_string()
}

/// Renders optional system instructions, the compact `ToolDefinition` catalog, and the
/// multi-turn `rig_core` conversation history into a deterministic single-turn prompt.
pub fn render_turn_prompt(
    embedded_system_prompt: Option<&str>,
    messages: &[Message],
    tools: &[ToolDefinition],
) -> String {
    let compact_tools = render_compact_tool_catalog(tools);
    let combined_sys = match (embedded_system_prompt, compact_tools.is_empty()) {
        (Some(sys), false) => Some(format!("{}\n\n{compact_tools}", sys.trim())),
        (Some(sys), true) => Some(sys.trim().to_string()),
        (None, false) => Some(compact_tools),
        (None, true) => None,
    };
    render_turn_prompt_with_system(combined_sys.as_deref(), messages)
}

/// A model step written as JSON. It must carry an answer or a call: with both fields defaulted, any JSON object
/// in a reply (an edit's arguments inside `<invoke>` markup, a quoted `{"count": 2}`) read as a step with
/// neither, and the turn ended with no reply (captured from claude-cli sonnet on 2026-12-13,
/// `eval-train/results/2026-12-13-panel01.md`, *Separate CLI parser replay*).
#[derive(Debug, Deserialize)]
#[serde(try_from = "TurnFields")]
struct StructuredTurnPayload {
    text: String,
    tool_calls: Vec<RawToolCall>,
}

#[derive(Deserialize)]
struct TurnFields {
    #[serde(default)]
    text: String,
    #[serde(default)]
    tool_calls: Vec<RawToolCall>,
}

impl TryFrom<TurnFields> for StructuredTurnPayload {
    type Error = &'static str;

    fn try_from(fields: TurnFields) -> Result<Self, Self::Error> {
        if fields.text.trim().is_empty() && fields.tool_calls.is_empty() {
            return Err("expected an answer or at least one tool call");
        }
        Ok(Self {
            text: fields.text,
            tool_calls: fields.tool_calls,
        })
    }
}

#[derive(Debug, Deserialize)]
struct RawToolCall {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    arguments: Value,
}

pub(crate) fn strip_markdown_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        rest.trim_end_matches("```").trim()
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        rest.trim_end_matches("```").trim()
    } else {
        trimmed
    }
}

/// Finds the last balanced `{ ... }` JSON object in `raw` that deserializes as
/// `StructuredTurnPayload`. Useful when a CLI (like `agy` or `gemini`) prints banner
/// lines or brief prose around the JSON block.
fn extract_balanced_turn_payload(raw: &str) -> Option<StructuredTurnPayload> {
    let bytes = raw.as_bytes();
    let mut best: Option<StructuredTurnPayload> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let mut depth = 0usize;
            let mut in_str = false;
            let mut escape = false;
            let mut j = i;
            while j < bytes.len() {
                let b = bytes[j];
                if in_str {
                    if escape {
                        escape = false;
                    } else if b == b'\\' {
                        escape = true;
                    } else if b == b'"' {
                        in_str = false;
                    }
                } else {
                    match b {
                        b'"' => in_str = true,
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                let candidate = &raw[i..=j];
                                if let Ok(payload) =
                                    serde_json::from_str::<StructuredTurnPayload>(candidate)
                                {
                                    best = Some(payload);
                                }
                                i = j;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                j += 1;
            }
        }
        i += 1;
    }
    best
}

fn normalize_tool_calls(prefix: &str, raw_calls: Vec<RawToolCall>) -> Vec<TraceToolCall> {
    raw_calls
        .into_iter()
        .enumerate()
        .map(|(idx, tc)| {
            let id = tc
                .id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("{prefix}-call-{}", idx + 1));
            let arguments = match tc.arguments {
                Value::Object(map) => Value::Object(map),
                Value::Null => json!({}),
                other => json!({ "value": other }),
            };
            TraceToolCall {
                id,
                name: tc.name,
                arguments,
            }
        })
        .collect()
}

/// Whether a line of `text` outside a code fence opens with an `<invoke` or `<parameter` tag, or closes one:
/// tool calls written as markup rather than a reply.
fn has_invoke_markup(text: &str) -> bool {
    let mut fenced = false;
    for line in text.lines().map(str::trim_start) {
        if line.starts_with("```") {
            fenced = !fenced;
        } else if !fenced
            && ["<invoke", "</invoke", "<parameter", "</parameter"]
                .iter()
                .any(|tag| line.starts_with(tag))
        {
            return true;
        }
    }
    false
}

/// `json` with every array and object it leaves open closed, or `None` when nothing was open or the text is
/// not a run of JSON containers. A closer that meets a different open container first closes the ones opened
/// after it, so `[{"a":{"b":1}]` becomes `[{"a":{"b":1}}]`. Strings are copied unchanged.
fn close_open_containers(json: &str) -> Option<String> {
    let mut open: Vec<char> = Vec::new();
    let mut out = String::with_capacity(json.len() + 8);
    let (mut in_string, mut escaped, mut closed_any) = (false, false, false);
    for c in json.chars() {
        if in_string {
            out.push(c);
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '{' => open.push('}'),
            '[' => open.push(']'),
            '}' | ']' => {
                if !open.contains(&c) {
                    return None;
                }
                while let Some(expected) = open.pop() {
                    if expected == c {
                        break;
                    }
                    out.push(expected);
                    closed_any = true;
                }
            }
            _ => {}
        }
        out.push(c);
    }
    if in_string {
        return None;
    }
    closed_any |= !open.is_empty();
    out.extend(open.into_iter().rev());
    closed_any.then_some(out)
}

/// Parses an optimistic 1-turn response supporting:
/// 1. `<tool_calls>[...]</tool_calls>` blocks alongside optional prose
/// 2. Legacy `{"text": ..., "tool_calls": [...]}` JSON objects
/// 3. Direct plain-text responses when no tool call is present
///
/// Returns `Err(parse_error)` ONLY when the model clearly attempted a tool-call payload
/// whose JSON was malformed, enabling on-demand `--json-schema` repair.
pub fn parse_optimistic_turn(
    prefix: &str,
    raw_text: &str,
    expect_structured: bool,
    prompt_tokens: u64,
    completion_tokens: u64,
) -> Result<ModelTurnResponse, String> {
    if !expect_structured {
        return Ok(ModelTurnResponse {
            text: raw_text.trim().to_string(),
            tool_calls: vec![],
            prompt_tokens,
            completion_tokens,
            ..Default::default()
        });
    }

    // Primary optimistic path: `<tool_calls>...</tool_calls>` delimited block
    if let Some(open_idx) = raw_text.find("<tool_calls>") {
        let before = raw_text[..open_idx].trim().to_string();
        let after_open = &raw_text[open_idx + "<tool_calls>".len()..];
        let (inner, after_close) = match after_open.find("</tool_calls>") {
            Some(close_idx) => (
                &after_open[..close_idx],
                after_open[close_idx + "</tool_calls>".len()..].trim(),
            ),
            None => (after_open, ""),
        };
        let cleaned = strip_markdown_json_fence(inner);
        // Text after the block was written before any call ran, so it is not kept with the calls: it can only
        // guess at their results (`invents_results`).
        let call_text = before.clone();
        let combined_text = match (before.is_empty(), after_close.is_empty()) {
            (true, true) => String::new(),
            (false, true) => before,
            (true, false) => after_close.to_string(),
            (false, false) => format!("{before}\n{after_close}"),
        };

        if let Ok(calls) = serde_json::from_str::<Vec<RawToolCall>>(cleaned) {
            return Ok(ModelTurnResponse {
                text: call_text,
                tool_calls: normalize_tool_calls(prefix, calls),
                prompt_tokens,
                completion_tokens,
                ..Default::default()
            });
        }
        if let Ok(single) = serde_json::from_str::<RawToolCall>(cleaned) {
            return Ok(ModelTurnResponse {
                text: call_text,
                tool_calls: normalize_tool_calls(prefix, vec![single]),
                prompt_tokens,
                completion_tokens,
                ..Default::default()
            });
        }
        // A block a model left unclosed, such as a call object missing its last `}`, is closed here rather
        // than sent to a repair turn: only some backends have one, and a failed repair left the call text as
        // the reply (SequenceTree, claude-cli sonnet, 2026-12-10: a `run_tree` call to `answer_check`).
        if let Some(calls) = close_open_containers(cleaned)
            .and_then(|closed| serde_json::from_str::<Vec<RawToolCall>>(&closed).ok())
        {
            return Ok(ModelTurnResponse {
                text: call_text,
                tool_calls: normalize_tool_calls(prefix, calls),
                prompt_tokens,
                completion_tokens,
                ..Default::default()
            });
        }
        if let Ok(payload) = serde_json::from_str::<StructuredTurnPayload>(cleaned) {
            let text = if !payload.text.is_empty() {
                payload.text
            } else if payload.tool_calls.is_empty() {
                combined_text
            } else {
                call_text
            };
            return Ok(ModelTurnResponse {
                text,
                tool_calls: normalize_tool_calls(prefix, payload.tool_calls),
                prompt_tokens,
                completion_tokens,
                ..Default::default()
            });
        }
        let err = serde_json::from_str::<Vec<RawToolCall>>(cleaned)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "invalid JSON inside <tool_calls>".to_string());
        return Err(err);
    }

    // Backward-compatible path: raw/fenced `{"text": ..., "tool_calls": [...]}` JSON
    let unfenced = strip_markdown_json_fence(raw_text);
    if let Ok(payload) = serde_json::from_str::<StructuredTurnPayload>(unfenced) {
        return Ok(ModelTurnResponse {
            text: payload.text,
            tool_calls: normalize_tool_calls(prefix, payload.tool_calls),
            prompt_tokens,
            completion_tokens,
            ..Default::default()
        });
    }

    if let Some(payload) = extract_balanced_turn_payload(raw_text) {
        return Ok(ModelTurnResponse {
            text: payload.text,
            tool_calls: normalize_tool_calls(prefix, payload.tool_calls),
            prompt_tokens,
            completion_tokens,
            ..Default::default()
        });
    }

    // Detect malformed JSON tool-call attempts so callers can trigger schema repair
    let trimmed = unfenced.trim();
    if trimmed.starts_with('{') && trimmed.contains("\"tool_calls\"") {
        let err = serde_json::from_str::<StructuredTurnPayload>(trimmed)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "malformed JSON tool_calls object".to_string());
        return Err(err);
    }

    // A model trained on another tool-call format can write its calls as `<invoke name=...>` markup, which
    // carries no `<tool_calls>` block. Taken as text it would end the turn on a reply that is only calls, so it
    // goes to the same repair as a malformed block. The markup varies (`<invoke name=...>`, and from claude-cli
    // haiku on 2026-12-17 an empty `<invoke_placeholder>` pair and a `<parameter_didn't_matter>` pair), so any
    // line that starts with an `<invoke` or `<parameter` tag outside a code fence counts; prose that names the
    // markup inline does not.
    if has_invoke_markup(raw_text) {
        return Err(
            "tool calls written as <invoke> markup instead of a <tool_calls> JSON block"
                .to_string(),
        );
    }

    // Clean plain-text response (zero JSON overhead)
    Ok(ModelTurnResponse {
        text: raw_text.trim().to_string(),
        tool_calls: vec![],
        prompt_tokens,
        completion_tokens,
        ..Default::default()
    })
}

/// Shared structured turn extractor for CLIs that return raw text or embedded JSON.
pub fn extract_structured_turn(
    prefix: &str,
    raw_text: &str,
    expect_structured: bool,
    prompt_tokens: u64,
    completion_tokens: u64,
) -> ModelTurnResponse {
    parse_optimistic_turn(
        prefix,
        raw_text,
        expect_structured,
        prompt_tokens,
        completion_tokens,
    )
    .unwrap_or_else(|_| ModelTurnResponse {
        text: raw_text.trim().to_string(),
        tool_calls: vec![],
        prompt_tokens,
        completion_tokens,
        ..Default::default()
    })
}

// ============================================================================
// 1. Claude Code CLI Backend (`claude-cli` — Claude Pro / Max subscription)
// ============================================================================

#[derive(Debug, Clone)]
pub struct ClaudeCliBackend {
    pub binary: String,
}

impl ClaudeCliBackend {
    pub fn from_env() -> Self {
        Self {
            binary: read_bin_env("CODEBOX_CLAUDE_BIN", "claude"),
        }
    }
}

#[derive(Debug, Deserialize)]
struct ClaudeCliEnvelope {
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    subtype: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    api_error_status: Option<Value>,
    #[serde(default)]
    errors: Vec<String>,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    structured_output: Option<Value>,
    #[serde(default)]
    usage: Option<ClaudeCliUsage>,
}

#[derive(Debug, Deserialize, Default)]
struct ClaudeCliUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: u64,
    #[serde(default)]
    cache_creation_input_tokens: u64,
}

fn parse_claude_envelope_detailed(
    raw_stdout: &str,
    expect_structured_turn: bool,
) -> Result<ParsedCliOutput> {
    let trimmed = raw_stdout.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("claude CLI returned empty stdout"));
    }

    let envelope: ClaudeCliEnvelope = serde_json::from_str(trimmed).with_context(|| {
        let preview: String = trimmed.chars().take(240).collect();
        format!("failed to parse claude CLI JSON envelope: `{preview}`")
    })?;

    if envelope.is_error {
        let detail = envelope
            .result
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| {
                if envelope.errors.is_empty() {
                    None
                } else {
                    Some(envelope.errors.join("; "))
                }
            })
            .unwrap_or_else(|| "unknown error from claude CLI".to_string());
        let status_note = envelope
            .api_error_status
            .map(|v| format!(" (api_error_status={v})"))
            .unwrap_or_default();
        let subtype_note = envelope
            .subtype
            .as_deref()
            .map(|s| format!(" [{s}]"))
            .unwrap_or_default();
        return Err(anyhow!(
            "claude CLI turn failed{subtype_note}{status_note}: {detail}"
        ));
    }

    let usage = envelope.usage.unwrap_or_default();
    let prompt_tokens =
        usage.input_tokens + usage.cache_read_input_tokens + usage.cache_creation_input_tokens;
    let completion_tokens = usage.output_tokens;
    let session_id = envelope.session_id.filter(|s| !s.trim().is_empty());

    if !expect_structured_turn {
        let text = if let Some(so) = envelope.structured_output {
            serde_json::to_string(&so).unwrap_or_default()
        } else {
            envelope.result.unwrap_or_default()
        };
        return Ok(ParsedCliOutput {
            response: ModelTurnResponse {
                text,
                tool_calls: vec![],
                prompt_tokens,
                completion_tokens,
                cache_read_tokens: usage.cache_read_input_tokens,
                cache_creation_tokens: usage.cache_creation_input_tokens,
            },
            session_id,
            cache_read_tokens: usage.cache_read_input_tokens,
            cache_creation_tokens: usage.cache_creation_input_tokens,
            parse_repair_needed: None,
        });
    }

    if let Some(so) = envelope.structured_output {
        let payload: StructuredTurnPayload = serde_json::from_value(so)
            .context("claude CLI `structured_output` did not match turn schema")?;
        return Ok(ParsedCliOutput {
            response: ModelTurnResponse {
                text: payload.text,
                tool_calls: normalize_tool_calls("claude-cli", payload.tool_calls),
                prompt_tokens,
                completion_tokens,
                cache_read_tokens: usage.cache_read_input_tokens,
                cache_creation_tokens: usage.cache_creation_input_tokens,
            },
            session_id,
            cache_read_tokens: usage.cache_read_input_tokens,
            cache_creation_tokens: usage.cache_creation_input_tokens,
            parse_repair_needed: None,
        });
    }

    let result_text = envelope.result.unwrap_or_default();
    match parse_optimistic_turn(
        "claude-cli",
        &result_text,
        true,
        prompt_tokens,
        completion_tokens,
    ) {
        Ok(mut response) => {
            response.cache_read_tokens = usage.cache_read_input_tokens;
            response.cache_creation_tokens = usage.cache_creation_input_tokens;
            Ok(ParsedCliOutput {
                response,
                session_id,
                cache_read_tokens: usage.cache_read_input_tokens,
                cache_creation_tokens: usage.cache_creation_input_tokens,
                parse_repair_needed: None,
            })
        }
        Err(parse_err) => Ok(ParsedCliOutput {
            response: ModelTurnResponse {
                text: result_text.trim().to_string(),
                tool_calls: vec![],
                prompt_tokens,
                completion_tokens,
                cache_read_tokens: usage.cache_read_input_tokens,
                cache_creation_tokens: usage.cache_creation_input_tokens,
            },
            session_id,
            cache_read_tokens: usage.cache_read_input_tokens,
            cache_creation_tokens: usage.cache_creation_input_tokens,
            parse_repair_needed: Some((result_text, parse_err)),
        }),
    }
}

pub fn parse_claude_envelope(
    raw_stdout: &str,
    expect_structured_turn: bool,
) -> Result<ModelTurnResponse> {
    parse_claude_envelope_detailed(raw_stdout, expect_structured_turn).map(|p| p.response)
}

impl CliBackend for ClaudeCliBackend {
    fn name(&self) -> &'static str {
        "claude_cli"
    }

    fn continuity(&self) -> Continuity {
        Continuity::Resumes
    }

    fn supports_system_prompt_flag(&self) -> bool {
        true
    }

    fn supports_json_schema(&self) -> bool {
        true
    }

    fn build_invocation(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation> {
        self.build_invocation_with_resume(system_prompt, rendered_prompt, schema_json, model, None)
    }

    fn build_invocation_with_resume(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
        resume_session_id: Option<&str>,
    ) -> Result<CliInvocation> {
        // Optimistic 1-turn execution on the happy path; only allow 4 internal turns when
        // `--json-schema` is explicitly active for on-demand schema repair.
        let max_internal_turns = if schema_json.is_some() { "4" } else { "1" };
        let mut args = vec![
            "-p".to_string(),
            "--output-format".to_string(),
            "json".to_string(),
            "--tools".to_string(),
            String::new(),
            "--strict-mcp-config".to_string(),
            "--mcp-config".to_string(),
            "{\"mcpServers\":{}}".to_string(),
            "--disable-slash-commands".to_string(),
            "--setting-sources".to_string(),
            String::new(),
            "--settings".to_string(),
            "{\"disableAllHooks\":true}".to_string(),
            "--permission-mode".to_string(),
            "dontAsk".to_string(),
            "--max-turns".to_string(),
            max_internal_turns.to_string(),
            "--system-prompt".to_string(),
            system_prompt.to_string(),
        ];
        if let Some(sid) = resume_session_id {
            args.push("--resume".to_string());
            args.push(sid.to_string());
        }
        if let Some(m) = model {
            args.push("--model".to_string());
            args.push(m.to_string());
        }
        if let Some(schema) = schema_json {
            args.push("--json-schema".to_string());
            args.push(schema.to_string());
        }
        Ok(CliInvocation {
            binary: self.binary.clone(),
            args,
            stdin_payload: Some(rendered_prompt.to_string()),
            env_remove: claude_env_remove(),
            env_set: claude_env_set(true),
            output_file: None,
            temp_files: vec![],
        })
    }

    fn parse_output(
        &self,
        stdout: &str,
        _stderr: &str,
        _output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ModelTurnResponse> {
        parse_claude_envelope(stdout, expect_structured)
    }

    fn parse_output_detailed(
        &self,
        stdout: &str,
        _stderr: &str,
        _output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ParsedCliOutput> {
        parse_claude_envelope_detailed(stdout, expect_structured)
    }
}

// ============================================================================
// 2. Antigravity CLI Backend (`agy-cli` — Google AI Pro subscription / Gemini 4)
// ============================================================================

const AGY_ERROR_MARKERS: &[&str] = &[
    "invalid model selection",
    "not recognized as a known model",
    "RESOURCE_EXHAUSTED",
    "quota reached",
];

fn resolve_agy_binary() -> String {
    if let Ok(explicit) = std::env::var("CODEBOX_AGY_BIN")
        && !explicit.trim().is_empty()
    {
        return explicit;
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("agy");
            if cand.is_file() {
                return "agy".to_string();
            }
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        for rel in [".antigravity/antigravity/bin/agy", ".local/bin/agy"] {
            let cand = PathBuf::from(&home).join(rel);
            if cand.is_file() {
                return cand.display().to_string();
            }
        }
    }
    let app_bin = PathBuf::from("/Applications/Antigravity.app/Contents/Resources/app/bin/agy");
    if app_bin.is_file() {
        return app_bin.display().to_string();
    }
    "agy".to_string()
}

#[derive(Debug, Clone)]
pub struct AgyCliBackend {
    pub binary: String,
}

impl AgyCliBackend {
    pub fn from_env() -> Self {
        Self {
            binary: resolve_agy_binary(),
        }
    }
}

impl CliBackend for AgyCliBackend {
    fn name(&self) -> &'static str {
        "agy_cli"
    }

    /// `agy -p --output-format json` returns a `conversation_id`, and `--conversation <id>` continues that
    /// conversation; an unknown ID fails with `conversation "<id>" not found` and the driver resends the whole
    /// conversation (checked against agy 1.5.25 on 2026-12-08).
    fn continuity(&self) -> Continuity {
        Continuity::Resumes
    }

    fn build_invocation(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation> {
        self.build_invocation_with_resume(system_prompt, rendered_prompt, schema_json, model, None)
    }

    fn build_invocation_with_resume(
        &self,
        _system_prompt: &str,
        rendered_prompt: &str,
        _schema_json: Option<&str>,
        model: Option<&str>,
        resume_session_id: Option<&str>,
    ) -> Result<CliInvocation> {
        let mut args = Vec::new();
        if let Some(m) = model {
            let normalized = ModelProviderConfig::normalize_model_for("agy-cli", m);
            if !normalized.is_empty() {
                args.push("--model".to_string());
                args.push(normalized);
            }
        }
        args.push("--dangerously-skip-permissions".to_string());
        args.push("--disable-slash-commands".to_string());
        args.push("--print-timeout".to_string());
        args.push("0".to_string());
        args.push("--output-format".to_string());
        args.push("json".to_string());
        if let Some(id) = resume_session_id {
            args.push("--conversation".to_string());
            args.push(id.to_string());
        }
        args.push("-p".to_string());
        args.push(rendered_prompt.to_string());

        Ok(CliInvocation {
            binary: self.binary.clone(),
            args,
            stdin_payload: None,
            // Preserve Google AI Pro OAuth auth instead of falling back to an API key.
            env_remove: vec!["GEMINI_API_KEY".to_string(), "GOOGLE_API_KEY".to_string()],
            env_set: vec![],
            output_file: None,
            temp_files: vec![],
        })
    }

    fn parse_output(
        &self,
        stdout: &str,
        stderr: &str,
        output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ModelTurnResponse> {
        self.parse_output_detailed(stdout, stderr, output_file_content, expect_structured)
            .map(|parsed| parsed.response)
    }

    fn parse_output_detailed(
        &self,
        stdout: &str,
        stderr: &str,
        _output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ParsedCliOutput> {
        parse_agy_envelope(stdout, stderr, expect_structured)
    }
}

/// The JSON `agy -p --output-format json` prints.
#[derive(Debug, Deserialize)]
struct AgyEnvelope {
    #[serde(default)]
    conversation_id: Option<String>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    response: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    usage: AgyUsage,
}

#[derive(Debug, Default, Deserialize)]
struct AgyUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    thinking_tokens: u64,
    #[serde(default)]
    cache_read_tokens: u64,
}

/// Reads agy's JSON envelope: the reply, the conversation ID that resumes it, and the tokens the step used.
fn parse_agy_envelope(
    stdout: &str,
    stderr: &str,
    expect_structured: bool,
) -> Result<ParsedCliOutput> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        let detail = stderr.trim();
        if detail.is_empty() {
            return Err(anyhow!("agy CLI returned empty stdout"));
        }
        return Err(anyhow!("agy CLI returned empty stdout: {detail}"));
    }
    let envelope: AgyEnvelope = serde_json::from_str(trimmed).with_context(|| {
        let preview: String = trimmed.chars().take(240).collect();
        format!("agy CLI did not print the JSON `--output-format json` asks for: `{preview}`")
    })?;
    if envelope.status != "SUCCESS" {
        let detail = envelope
            .error
            .filter(|e| !e.trim().is_empty())
            .unwrap_or_else(|| format!("status {}", envelope.status));
        return Err(anyhow!("agy CLI error: {detail}"));
    }
    if let Some(line) = envelope
        .response
        .lines()
        .find(|l| AGY_ERROR_MARKERS.iter().any(|m| l.contains(m)))
        && extract_balanced_turn_payload(&envelope.response).is_none()
    {
        return Err(anyhow!("agy CLI error: {}", line.trim()));
    }
    let usage = envelope.usage;
    let mut response = extract_structured_turn(
        "agy-cli",
        &envelope.response,
        expect_structured,
        usage.input_tokens,
        usage.output_tokens + usage.thinking_tokens,
    );
    response.cache_read_tokens = usage.cache_read_tokens;
    Ok(ParsedCliOutput {
        response,
        session_id: envelope.conversation_id.filter(|id| !id.trim().is_empty()),
        cache_read_tokens: usage.cache_read_tokens,
        cache_creation_tokens: 0,
        parse_repair_needed: None,
    })
}

// ============================================================================
// 3. Gemini CLI Backend (`gemini-cli` — Google Account / Gemini 3.x)
// ============================================================================

#[derive(Debug, Clone)]
pub struct GeminiCliBackend {
    pub binary: String,
}

impl GeminiCliBackend {
    pub fn from_env() -> Self {
        Self {
            binary: read_bin_env("CODEBOX_GEMINI_BIN", "gemini"),
        }
    }
}

#[derive(Debug, Deserialize)]
struct GeminiCliEnvelope {
    #[serde(default)]
    response: Option<String>,
    #[serde(default)]
    error: Option<Value>,
    #[serde(default)]
    stats: Option<GeminiCliStats>,
}

#[derive(Debug, Default, Deserialize)]
struct GeminiCliStats {
    #[serde(default)]
    models: std::collections::HashMap<String, GeminiModelStats>,
}

#[derive(Debug, Default, Deserialize)]
struct GeminiModelStats {
    #[serde(default)]
    tokens: GeminiModelTokens,
}

#[derive(Debug, Default, Deserialize)]
struct GeminiModelTokens {
    #[serde(default, alias = "input")]
    prompt: u64,
    #[serde(default, alias = "output")]
    candidates: u64,
    #[serde(default)]
    thoughts: u64,
    #[serde(default)]
    cached: u64,
}

impl GeminiCliStats {
    fn totals(&self) -> (u64, u64, u64) {
        let mut prompt = 0u64;
        let mut completion = 0u64;
        let mut cached = 0u64;
        for m in self.models.values() {
            prompt = prompt.saturating_add(m.tokens.prompt);
            completion = completion
                .saturating_add(m.tokens.candidates)
                .saturating_add(m.tokens.thoughts);
            cached = cached.saturating_add(m.tokens.cached);
        }
        (prompt, completion, cached)
    }
}

impl CliBackend for GeminiCliBackend {
    fn name(&self) -> &'static str {
        "gemini_cli"
    }

    /// Every step resends the whole conversation, and the status line counts it. Gemini CLI 0.46 has `--resume`,
    /// but on 2026-12-18 Google refused the owner's account for this client ("no longer supported for Gemini
    /// Code Assist for individuals"), so resume could not be checked; `agy-cli` is its replacement and resumes.
    fn continuity(&self) -> Continuity {
        Continuity::ResendsHistory
    }

    fn build_invocation_with_resume(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
        _resume_session_id: Option<&str>,
    ) -> Result<CliInvocation> {
        // The driver gives a resume ID only to a backend that resumes, so there is none here.
        self.build_invocation(system_prompt, rendered_prompt, schema_json, model)
    }

    fn build_invocation(
        &self,
        _system_prompt: &str,
        rendered_prompt: &str,
        _schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation> {
        // The driver runs every CLI in the temporary folder, which Gemini CLI 0.46 will not run in headless
        // unless told to trust it (exit 55, "not running in a trusted directory"; checked 2026-12-18).
        let mut args = vec![
            "--skip-trust".to_string(),
            "--approval-mode".to_string(),
            "plan".to_string(),
            "--output-format".to_string(),
            "json".to_string(),
        ];
        if let Some(m) = model {
            args.push("-m".to_string());
            args.push(m.to_string());
        }
        args.push("-p".to_string());
        args.push(rendered_prompt.to_string());

        Ok(CliInvocation {
            binary: self.binary.clone(),
            args,
            stdin_payload: None,
            env_remove: vec!["GEMINI_API_KEY".to_string(), "GOOGLE_API_KEY".to_string()],
            env_set: vec![],
            output_file: None,
            temp_files: vec![],
        })
    }

    fn parse_output(
        &self,
        stdout: &str,
        _stderr: &str,
        _output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ModelTurnResponse> {
        let trimmed = stdout.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("gemini CLI returned empty stdout"));
        }
        if let Ok(env) = serde_json::from_str::<GeminiCliEnvelope>(trimmed) {
            if let Some(err) = env.error {
                return Err(anyhow!("gemini CLI turn failed: {err}"));
            }
            if let Some(resp_text) = env.response {
                let (prompt_tok, completion_tok, cached_tok) =
                    env.stats.as_ref().map_or((0, 0, 0), GeminiCliStats::totals);
                let mut turn = extract_structured_turn(
                    "gemini-cli",
                    &resp_text,
                    expect_structured,
                    prompt_tok,
                    completion_tok,
                );
                turn.cache_read_tokens = cached_tok;
                return Ok(turn);
            }
        }
        Ok(extract_structured_turn(
            "gemini-cli",
            trimmed,
            expect_structured,
            0,
            0,
        ))
    }
}

// ============================================================================
// 4. Codex CLI Backend (`codex-cli` — ChatGPT Plus/Pro subscription)
// ============================================================================

#[derive(Debug, Clone)]
pub struct CodexCliBackend {
    pub binary: String,
}

impl CodexCliBackend {
    pub fn from_env() -> Self {
        Self {
            binary: read_bin_env("CODEBOX_CODEX_BIN", "codex"),
        }
    }
}

impl CliBackend for CodexCliBackend {
    fn name(&self) -> &'static str {
        "codex_cli"
    }

    /// `codex exec --json` prints a `thread.started` event with the thread's ID, and `codex exec resume <id>`
    /// continues that thread with the same sandbox; an unknown ID fails with `no rollout found for thread id`
    /// and the driver resends the whole conversation (checked against codex-cli 0.178.0 on 2026-12-18). The
    /// thread is kept in the Codex CLI's own session folder, so a step is not run `--ephemeral`.
    fn continuity(&self) -> Continuity {
        Continuity::Resumes
    }

    fn build_invocation(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation> {
        self.build_invocation_with_resume(system_prompt, rendered_prompt, schema_json, model, None)
    }

    fn supports_json_schema(&self) -> bool {
        true
    }

    fn build_invocation_with_resume(
        &self,
        _system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
        resume_session_id: Option<&str>,
    ) -> Result<CliInvocation> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let out_file = std::env::temp_dir().join(format!("codebox_codex_out_{pid}_{stamp}.txt"));
        let mut temp_files = vec![out_file.clone()];

        // `exec resume` takes no `--sandbox`: the thread keeps the read-only sandbox its first step set.
        let mut args = match resume_session_id {
            Some(id) => vec![
                "exec".to_string(),
                "resume".to_string(),
                id.to_string(),
                "-".to_string(),
            ],
            None => vec![
                "exec".to_string(),
                "-".to_string(),
                "--sandbox".to_string(),
                "read-only".to_string(),
            ],
        };
        args.extend(
            [
                "--ignore-user-config",
                "--ignore-rules",
                "--skip-git-repo-check",
                "--json",
                "--output-last-message",
            ]
            .map(String::from),
        );
        args.push(out_file.display().to_string());

        if let Some(m) = model {
            args.push("--model".to_string());
            args.push(m.to_string());
        }

        if let Some(schema) = schema_json {
            let schema_file =
                std::env::temp_dir().join(format!("codebox_codex_schema_{pid}_{stamp}.json"));
            fs::write(&schema_file, schema)
                .context("failed to write temporary Codex output schema")?;
            args.push("--output-schema".to_string());
            args.push(schema_file.display().to_string());
            temp_files.push(schema_file);
        }

        Ok(CliInvocation {
            binary: self.binary.clone(),
            args,
            stdin_payload: Some(rendered_prompt.to_string()),
            env_remove: vec!["OPENAI_API_KEY".to_string()],
            env_set: vec![],
            output_file: Some(out_file),
            temp_files,
        })
    }

    fn parse_output(
        &self,
        stdout: &str,
        stderr: &str,
        output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ModelTurnResponse> {
        self.parse_output_detailed(stdout, stderr, output_file_content, expect_structured)
            .map(|parsed| parsed.response)
    }

    fn parse_output_detailed(
        &self,
        stdout: &str,
        _stderr: &str,
        output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ParsedCliOutput> {
        let events = CodexEvents::read(stdout);
        let text = output_file_content
            .filter(|s| !s.trim().is_empty())
            .or(events.last_message.as_deref())
            .unwrap_or("");
        if text.trim().is_empty() {
            return Err(match events.error {
                Some(error) => anyhow!("codex CLI error: {error}"),
                None => anyhow!("codex CLI returned empty output"),
            });
        }
        let usage = events.usage;
        let mut response = extract_structured_turn(
            "codex-cli",
            text,
            expect_structured,
            usage.input_tokens,
            usage.output_tokens + usage.reasoning_output_tokens,
        );
        response.cache_read_tokens = usage.cached_input_tokens;
        Ok(ParsedCliOutput {
            response,
            session_id: events.thread_id,
            cache_read_tokens: usage.cached_input_tokens,
            cache_creation_tokens: usage.cache_write_input_tokens,
            parse_repair_needed: None,
        })
    }
}

/// What a `codex exec --json` step printed: the thread's ID, the last agent message and the step's tokens.
#[derive(Debug, Default)]
struct CodexEvents {
    thread_id: Option<String>,
    last_message: Option<String>,
    usage: CodexUsage,
    error: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, Deserialize)]
struct CodexUsage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    cached_input_tokens: u64,
    #[serde(default)]
    cache_write_input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    reasoning_output_tokens: u64,
}

impl CodexEvents {
    /// Reads the JSON lines `--json` prints; a line that is not an event is skipped.
    fn read(stdout: &str) -> Self {
        let mut events = Self::default();
        for event in stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        {
            match event.get("type").and_then(Value::as_str) {
                Some("thread.started") => {
                    events.thread_id = event
                        .get("thread_id")
                        .and_then(Value::as_str)
                        .filter(|id| !id.trim().is_empty())
                        .map(str::to_string);
                }
                Some("item.completed")
                    if event.pointer("/item/type").and_then(Value::as_str)
                        == Some("agent_message") =>
                {
                    events.last_message = event
                        .pointer("/item/text")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                Some("turn.completed") => {
                    if let Some(usage) = event
                        .get("usage")
                        .and_then(|u| serde_json::from_value(u.clone()).ok())
                    {
                        events.usage = usage;
                    }
                }
                Some("turn.failed") | Some("error") => {
                    events.error = event
                        .pointer("/error/message")
                        .or_else(|| event.get("message"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                _ => {}
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_tool_call_block_missing_its_last_brace_is_closed_into_the_call() {
        // The reply that reached the person as text on SequenceTree, 2026-12-10, shortened.
        let reply = r#"<tool_calls>[{"name":"run_tree","arguments":{"tree_id":"answer_check","state":{"answer":"Keep the custom language; a {braced} \"quote\" and [list] in a string stay."}}]</tool_calls>"#;
        let turn = super::parse_optimistic_turn("", reply, true, 0, 0)
            .expect("the block is closed, not sent to repair");
        assert_eq!(turn.tool_calls.len(), 1, "{turn:?}");
        assert_eq!(turn.tool_calls[0].name, "run_tree");
        assert_eq!(
            turn.tool_calls[0].arguments["state"]["answer"],
            "Keep the custom language; a {braced} \"quote\" and [list] in a string stay."
        );
        assert!(
            turn.text.is_empty(),
            "no call text is left as the reply: {:?}",
            turn.text
        );

        assert_eq!(
            super::close_open_containers(r#"[{"a":1}"#).as_deref(),
            Some(r#"[{"a":1}]"#)
        );
        assert_eq!(
            super::close_open_containers(r#"[{"a":1}]"#),
            None,
            "a balanced block is left to the ordinary parse"
        );
        assert_eq!(
            super::close_open_containers(r#"[{"a":"open string}]"#),
            None
        );
        assert_eq!(
            super::close_open_containers(r#"{"a":1}}"#),
            None,
            "a closer with nothing open is not guessed at"
        );
    }

    use super::*;
    use crate::TurnPolicyBridge;
    use crate::config::HarnessConfig;
    use crate::kernel_run::run_with_driver;
    use codebox_runtime::TurnProfile;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn extracts_balanced_json_wrapped_in_agy_banner_and_prose() {
        let raw = "codebox-agy: ran on Gemini 4 Neon\nSure, executing search now:\n{\"text\": \"Searching for processBlock.\", \"tool_calls\": [{\"name\": \"search_files\", \"arguments\": {\"pattern\": \"processBlock\"}}]}\n";
        let resp = extract_structured_turn("agy-cli", raw, true, 0, 0);
        assert_eq!(resp.text, "Searching for processBlock.");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].id, "agy-cli-call-1");
        assert_eq!(resp.tool_calls[0].name, "search_files");
    }

    #[test]
    fn parses_gemini_cli_json_envelope_with_tool_call() {
        let raw = json!({
            "response": "```json\n{\"text\":\"Reading header\",\"tool_calls\":[{\"id\":\"g1\",\"name\":\"read_file\",\"arguments\":{\"path\":\"Source/Main.h\"}}]}\n```"
        })
        .to_string();
        let backend = GeminiCliBackend {
            binary: "gemini".into(),
        };
        let resp = backend.parse_output(&raw, "", None, true).unwrap();
        assert_eq!(resp.text, "Reading header");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].id, "g1");
        assert_eq!(resp.tool_calls[0].name, "read_file");
    }

    #[test]
    fn parses_gemini_cli_json_envelope_with_stats_tokens() {
        let raw = json!({
            "response": "{\"text\":\"Done\",\"tool_calls\":[]}",
            "stats": {
                "models": {
                    "gemini-2.5-pro": {
                        "tokens": {
                            "prompt": 1200,
                            "candidates": 300,
                            "thoughts": 150,
                            "cached": 400
                        }
                    }
                }
            }
        })
        .to_string();
        let backend = GeminiCliBackend {
            binary: "gemini".into(),
        };
        let resp = backend.parse_output(&raw, "", None, true).unwrap();
        assert_eq!(resp.text, "Done");
        assert_eq!(resp.prompt_tokens, 1200);
        assert_eq!(resp.completion_tokens, 450);
        assert_eq!(resp.cache_read_tokens, 400);
    }

    #[test]
    fn agy_backend_normalizes_display_names_and_sets_headless_flags() {
        let backend = AgyCliBackend {
            binary: "agy".into(),
        };
        let inv_neon = backend
            .build_invocation("sys", "hello", None, Some("Gemini 4 Neon"))
            .unwrap();
        assert!(
            inv_neon
                .args
                .windows(2)
                .any(|w| w == ["--model", "gemini-4-neon"])
        );
        assert!(
            inv_neon
                .args
                .iter()
                .any(|a| a == "--dangerously-skip-permissions")
        );
        assert!(
            inv_neon
                .args
                .iter()
                .any(|a| a == "--disable-slash-commands")
        );

        let inv_hydro = backend
            .build_invocation("sys", "hello", None, Some("hydrogen"))
            .unwrap();
        assert!(
            inv_hydro
                .args
                .windows(2)
                .any(|w| w == ["--model", "gemini-4-hydrogen-high"])
        );

        assert!(
            inv_hydro
                .args
                .windows(2)
                .any(|w| w == ["--output-format", "json"])
        );
        assert!(!inv_hydro.args.iter().any(|a| a == "--conversation"));
        let resumed = backend
            .build_invocation_with_resume("sys", "next", None, None, Some("conv-1"))
            .unwrap();
        assert!(
            resumed
                .args
                .windows(2)
                .any(|w| w == ["--conversation", "conv-1"])
        );

        let err = backend
            .parse_output(r#"{"conversation_id":"c","status":"SUCCESS","response":"Error: invalid model selection 'bad-model'"}"#, "", None, true)
            .unwrap_err();
        assert!(err.to_string().contains("invalid model selection"));
        let missing = backend
            .parse_output(r#"{"conversation_id":"x","status":"ERROR","response":"","error":"conversation \"x\" not found"}"#, "", None, true)
            .unwrap_err();
        assert!(missing.to_string().contains("not found"));
        let parsed = backend
            .parse_output_detailed(r#"{"conversation_id":"conv-9","status":"SUCCESS","response":"alpha\n","usage":{"input_tokens":27680,"output_tokens":139,"thinking_tokens":135,"cache_read_tokens":23268}}"#, "", None, false)
            .unwrap();
        assert_eq!(parsed.session_id.as_deref(), Some("conv-9"));
        assert_eq!(parsed.response.prompt_tokens, 27680);
        assert_eq!(parsed.response.completion_tokens, 274);
        assert_eq!(parsed.cache_read_tokens, 23268);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn agy_cli_backend_runs_multi_turn_loop_and_strips_gemini_api_key() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_agy_cli_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::write(
            dir.join("Source/Audio.cpp"),
            "void Audio::processBlock() {}\n",
        )
        .unwrap();

        // The fake's own files sit outside the project the model searches, so no result quotes them.
        let logs = std::env::temp_dir().join(format!("codebox_agy_cli_{stamp}_logs"));
        fs::create_dir_all(&logs).unwrap();
        let state_file = logs.join("turn.txt");
        let fake_agy = logs.join("fake-agy.sh");
        let script = format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
if [ -n "${{GEMINI_API_KEY:-}}" ] || [ -n "${{GOOGLE_API_KEY:-}}" ]; then
  echo "API key must be stripped for Google AI Pro auth" >&2
  exit 2
fi
COUNT=0
[ -f "{state}" ] && COUNT=$(cat "{state}")
COUNT=$((COUNT + 1))
echo "$COUNT" > "{state}"
printf '%s\n' "$@" > "{logs}/args_$COUNT.log"
if [ "$COUNT" -eq 1 ]; then
  echo '{{"conversation_id":"conv-agy-1","status":"SUCCESS","response":"{{\"text\":\"Searching workspace.\",\"tool_calls\":[{{\"name\":\"search\",\"arguments\":{{\"pattern\":\"processBlock\"}}}}]}}","usage":{{"input_tokens":100,"output_tokens":10}}}}'
else
  echo '{{"conversation_id":"conv-agy-1","status":"SUCCESS","response":"Found Audio::processBlock at Source/Audio.cpp:1.","usage":{{"input_tokens":120,"output_tokens":12,"cache_read_tokens":90}}}}'
fi
"#,
            state = state_file.display(),
            logs = logs.display()
        );
        fs::write(&fake_agy, script).unwrap();
        let mut perms = fs::metadata(&fake_agy).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_agy, perms).unwrap();

        let driver = SubprocessCliDriver::new(
            Box::new(AgyCliBackend {
                binary: fake_agy.display().to_string(),
            }),
            Some("Gemini 4 Neon".to_string()),
            30,
        );
        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "find all callers of processBlock",
            "cxx",
        ));

        let driver = Arc::new(driver);
        let res = run_with_driver(
            driver.clone(),
            "sess-agy-neon",
            "find all callers of processBlock",
            cfg,
            policy,
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 2);
        assert!(res.response.contains("Source/Audio.cpp:1"));

        // The first step sends the whole conversation; the second resumes agy's conversation and sends only
        // the tool's result.
        let first = fs::read_to_string(logs.join("args_1.log")).unwrap();
        let second = fs::read_to_string(logs.join("args_2.log")).unwrap();
        assert!(!first.contains("--conversation"));
        assert!(first.contains("find all callers of processBlock"));
        assert!(second.contains("--conversation\nconv-agy-1"));
        assert!(!second.contains("find all callers of processBlock"));
        assert!(second.contains("[TOOL_RESULT"));
        let state = driver.session_state();
        assert_eq!((state.full_history_steps, state.resumed_steps), (1, 1));

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&logs);
    }

    /// The events `codex exec --json` printed for a live step (codex-cli 0.178.0, 2026-12-18).
    #[test]
    fn codex_events_give_the_thread_the_reply_and_the_tokens() {
        let stdout = concat!(
            r#"{"type":"thread.started","thread_id":"01a287f2-11c9-74d1-b835-3ce3d7fbd859"}"#,
            "\n",
            r#"{"type":"turn.started"}"#,
            "\n",
            r#"{"type":"item.completed","item":{"id":"item_0","type":"agent_message","text":"OK","phase":"final_answer"}}"#,
            "\n",
            r#"{"type":"turn.completed","usage":{"input_tokens":14078,"cached_input_tokens":9472,"cache_write_input_tokens":0,"output_tokens":5,"reasoning_output_tokens":0}}"#,
            "\n"
        );
        let parsed = CodexCliBackend {
            binary: "codex".into(),
        }
        .parse_output_detailed(stdout, "", None, false)
        .unwrap();
        assert_eq!(
            parsed.session_id.as_deref(),
            Some("01a287f2-11c9-74d1-b835-3ce3d7fbd859")
        );
        assert_eq!(parsed.response.text, "OK");
        assert_eq!(
            (
                parsed.response.prompt_tokens,
                parsed.response.completion_tokens
            ),
            (14078, 5)
        );
        assert_eq!(parsed.cache_read_tokens, 9472);

        let failed = CodexCliBackend {
            binary: "codex".into(),
        }
        .parse_output_detailed(
            r#"{"type":"turn.failed","error":{"message":"usage limit reached"}}"#,
            "",
            None,
            false,
        )
        .unwrap_err();
        assert!(
            failed.to_string().contains("usage limit reached"),
            "{failed}"
        );
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn codex_cli_backend_resumes_its_thread_and_sends_only_the_new_messages() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_codex_cli_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::write(
            dir.join("Source/Audio.cpp"),
            "void Audio::processBlock() {}\n",
        )
        .unwrap();

        let logs = std::env::temp_dir().join(format!("codebox_codex_cli_{stamp}_logs"));
        fs::create_dir_all(&logs).unwrap();
        let state_file = logs.join("turn.txt");
        let fake_codex = logs.join("fake-codex.sh");
        let script = format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
if [ -n "${{OPENAI_API_KEY:-}}" ]; then
  echo "API key must be stripped for subscription auth" >&2
  exit 2
fi
COUNT=0
[ -f "{state}" ] && COUNT=$(cat "{state}")
COUNT=$((COUNT + 1))
echo "$COUNT" > "{state}"
printf '%s\n' "$@" > "{logs}/args_$COUNT.log"
cat > "{logs}/stdin_$COUNT.log"
OUT=""
PREV=""
for ARG in "$@"; do
  [ "$PREV" = "--output-last-message" ] && OUT="$ARG"
  PREV="$ARG"
done
echo '{{"type":"thread.started","thread_id":"thread-codex-1"}}'
if [ "$COUNT" -eq 1 ]; then
  printf '%s' '{{"text":"Searching workspace.","tool_calls":[{{"name":"search","arguments":{{"pattern":"processBlock"}}}}]}}' > "$OUT"
else
  printf '%s' 'Found Audio::processBlock at Source/Audio.cpp:1.' > "$OUT"
fi
echo '{{"type":"turn.completed","usage":{{"input_tokens":100,"cached_input_tokens":80,"output_tokens":10,"reasoning_output_tokens":0}}}}'
"#,
            state = state_file.display(),
            logs = logs.display()
        );
        fs::write(&fake_codex, script).unwrap();
        let mut perms = fs::metadata(&fake_codex).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_codex, perms).unwrap();

        let driver = Arc::new(SubprocessCliDriver::new(
            Box::new(CodexCliBackend {
                binary: fake_codex.display().to_string(),
            }),
            None,
            30,
        ));
        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "find all callers of processBlock",
            "cxx",
        ));
        let res = run_with_driver(
            driver.clone(),
            "sess-codex",
            "find all callers of processBlock",
            cfg,
            policy,
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 2);
        assert!(res.response.contains("Source/Audio.cpp:1"));

        // The first step starts a read-only thread with the whole conversation; the second resumes it and sends
        // only the tool's result.
        let first = fs::read_to_string(logs.join("args_1.log")).unwrap();
        let second = fs::read_to_string(logs.join("args_2.log")).unwrap();
        assert!(
            first.starts_with("exec\n-\n--sandbox\nread-only\n"),
            "{first}"
        );
        assert!(
            second.starts_with("exec\nresume\nthread-codex-1\n-\n"),
            "{second}"
        );
        assert!(!first.contains("--ephemeral") && !second.contains("--sandbox"));
        let first_prompt = fs::read_to_string(logs.join("stdin_1.log")).unwrap();
        let second_prompt = fs::read_to_string(logs.join("stdin_2.log")).unwrap();
        assert!(first_prompt.contains("find all callers of processBlock"));
        assert!(!second_prompt.contains("find all callers of processBlock"));
        assert!(second_prompt.contains("[TOOL_RESULT"));
        let state = driver.session_state();
        assert_eq!((state.full_history_steps, state.resumed_steps), (1, 1));

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&logs);
    }

    /// The failure of 2026-12-07: after a long answered question, the newest message was one more `[USER]`
    /// block at the end of the transcript and the model answered the old question again.
    #[test]
    fn full_history_prompt_names_the_latest_message_and_labels_tool_output() {
        use rig_core::completion::message::{
            AssistantMessage, CallId, Text, ToolCall, ToolFunction, ToolName, ToolResult,
        };
        let call = ToolCall {
            id: CallId::from_wire("c1"),
            function: ToolFunction::new(ToolName::new("read").unwrap(), json!({"path": "a.rs"})),
            native: None,
        };
        let result = UserContent::ToolResult(ToolResult {
            call: CallId::from_wire("c1"),
            name: ToolName::new("read").unwrap(),
            content: vec![ToolResultContent::Text(Text::from("fn a() {}"))],
            is_error: false,
        });
        let messages = vec![
            Message::user("why did it take you so long to respond"),
            Message::Assistant(AssistantMessage::new(vec![AssistantContent::ToolCall(
                call,
            )])),
            Message::User {
                content: vec![result],
            },
            Message::assistant("Because every step starts a new process."),
            Message::user("make the terminal text easier to read"),
        ];
        let prompt = render_turn_prompt(Some("sys"), &messages, &[]);
        assert!(prompt.contains("### Turn 3 [TOOL_RESULTS]"));
        assert!(!prompt.contains("### Turn 3 [USER]"));
        let tail = prompt
            .split("## The message to answer")
            .nth(1)
            .expect("the prompt names the message to answer");
        assert!(tail.contains("Turn 5"));
        assert!(tail.contains("make the terminal text easier to read"));
        assert!(!tail.contains("why did it take you so long"));
    }

    #[test]
    fn compact_tool_catalog_shrinks_payload_substantially() {
        let tools = crate::checks::harness_tool_definitions();
        let compact = render_compact_tool_catalog(&tools);
        let schemas: usize = tools
            .iter()
            .map(|tool| tool.description.len() + tool.parameters.to_string().len())
            .sum();
        assert!(compact.contains("refactor_tool("));
        assert!(compact.contains("<tool_calls>"));
        assert!(
            compact.contains("verify_claims(claims: {file, line: int, quote}[])"),
            "nested array items must show their fields: {compact}"
        );
        eprintln!("COMPACT {} SCHEMAS {}", compact.len(), schemas);
        assert!(
            compact.len() < schemas,
            "compact {} against schemas {}",
            compact.len(),
            schemas
        );
    }

    /// The reply of 2026-12-13: an edit written as `<invoke>` markup, whose argument objects read as an empty step.
    #[test]
    fn embedded_edit_arguments_cannot_end_a_turn() {
        let edit = r##"
<invoke name="edit">
<parameter name="path">parse.h</parameter>
<parameter name="edits">[{"old_text":"// Reads a decimal int: an optional '-' followed by one or more digits and nothing else.\n// Returns false and leaves out alone when text is not one or the value does not fit in int.\n","new_text":""},{"old_text":"    // Accumulate as a negative number: the negative range of int is the larger one.\n","new_text":""}]</parameter>
</invoke>"##;
        let envelope = serde_json::json!({"result": edit, "is_error": false, "subtype": "success"});
        let parsed = parse_claude_envelope_detailed(&envelope.to_string(), true).unwrap();
        assert!(parsed.parse_repair_needed.is_some(), "{parsed:?}");

        let prose = r#"The result was {"count": 2}."#;
        let answer = parse_optimistic_turn("claude-cli", prose, true, 40, 10).unwrap();
        assert_eq!(answer.text, prose);

        let reply = r#"banner {"text":"done"} {"count":2}"#;
        let answer = parse_optimistic_turn("claude-cli", reply, true, 40, 10).unwrap();
        assert_eq!(answer.text, "done");
    }

    #[test]
    fn optimistic_parser_handles_plain_text_xml_tool_calls_and_flags_malformed() {
        // 1. Plain text reply (zero JSON overhead)
        let plain = parse_optimistic_turn("claude-cli", "Hello! Ready to help.", true, 400, 12)
            .expect("plain text should succeed");
        assert_eq!(plain.text, "Hello! Ready to help.");
        assert!(plain.tool_calls.is_empty());

        // 2. `<tool_calls>` delimited block with prose
        let xml = "Checking Audio.cpp.\n<tool_calls>[{\"name\":\"read_file\",\"arguments\":{\"path\":\"Source/Audio.cpp\"}}]</tool_calls>";
        let parsed = parse_optimistic_turn("claude-cli", xml, true, 500, 30)
            .expect("valid <tool_calls> should parse");
        assert_eq!(parsed.text, "Checking Audio.cpp.");
        assert_eq!(parsed.tool_calls.len(), 1);
        assert_eq!(parsed.tool_calls[0].name, "read_file");

        // 3. Malformed `<tool_calls>` returns Err to trigger on-demand `--json-schema` repair
        let broken = "<tool_calls>[{\"name\":\"edit_file\",\"arguments\":{\"old_text\":\"unescaped \"quote\"\"}}]</tool_calls>";
        assert!(parse_optimistic_turn("claude-cli", broken, true, 500, 30).is_err());

        // 4. Calls written as `<invoke>` markup (seen live from claude-cli on 2026-12-10) go to the same repair
        let invoked = "I'll read it.\n\n<invoke name=\"read\">\n<parameter name=\"path\">Source/Audio.cpp</parameter>\n</invoke>";
        assert!(parse_optimistic_turn("claude-cli", invoked, true, 500, 30).is_err());
        let mentioned = "The model wrote `<invoke name=\"read\">` markup instead of a call.";
        assert!(
            parse_optimistic_turn("claude-cli", mentioned, true, 500, 30).is_ok(),
            "prose that names the markup is a reply"
        );
        // The empty placeholder pair claude-cli haiku sent on 2026-12-17 after a hold, which ended up shown as a reply
        let placeholder = "<invoke_placeholder>\n</invoke_placeholder>\n\n\n<invoke_placeholder>";
        assert!(parse_optimistic_turn("claude-cli", placeholder, true, 500, 30).is_err());
        let parameter =
            "<parameter_didn't_matter>\n</parameter_didn't_matter>\n\n\n<parameter_didn't_matter>";
        assert!(parse_optimistic_turn("claude-cli", parameter, true, 500, 30).is_err());
        let fenced = "The markup looks like this:\n\n```\n<invoke name=\"read\">\n</invoke>\n```";
        assert!(
            parse_optimistic_turn("claude-cli", fenced, true, 500, 30).is_ok(),
            "markup quoted in a code fence is a reply"
        );
    }

    /// The last text block of a claude-cli sonnet reply on the PC, 2026-12-18: a call, then a result the model
    /// wrote itself. The earlier block of the same reply had two more calls, each with an invented result.
    #[test]
    fn text_after_a_call_block_is_not_kept_and_invented_results_are_seen() {
        let reply = "The read call returned the search match instead of the file contents, so I still can't see the function body. I'll read it again with an explicit range.\n\n<tool_calls>[{\"name\":\"read\",\"arguments\":{\"path\":\"src/main.rs\",\"offset\":1,\"limit\":40}}]</tool_calls>\n\n\n<tool_call_result>\n{\"matches\":[{\"path\":\"src/main.rs\",\"line\":3,\"text\":\"fn helper() -> u32 {\"}]}\n</tool_call_result>";
        let turn = parse_optimistic_turn("claude-cli", reply, true, 0, 0).unwrap();
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].name, "read");
        assert!(turn.text.ends_with("explicit range."), "{:?}", turn.text);
        assert!(!turn.text.contains("matches"), "{:?}", turn.text);
        assert!(invents_results(reply));

        let two = "I'll locate main.rs first.\n\n<tool_calls>[{\"name\":\"search\",\"arguments\":{\"pattern\":\"fn helper\"}}]</tool_calls>\n<tool_call_result>\n{\"matches\":[]}\n</tool_call_result>\n<tool_calls>[{\"name\":\"read\",\"arguments\":{\"path\":\"src/main.rs\"}}]</tool_calls>";
        let turn = parse_optimistic_turn("claude-cli", two, true, 0, 0).unwrap();
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].name, "search");
        assert_eq!(turn.text, "I'll locate main.rs first.");

        // A reply that only calls, and prose that names the markers without a call block, are not flagged.
        assert!(!invents_results(
            "Reading.\n<tool_calls>[{\"name\":\"read\",\"arguments\":{\"path\":\"a.rs\"}}]</tool_calls>"
        ));
        assert!(!invents_results(
            "Results arrive as [TOOL_RESULT] blocks, not <tool_call_result>."
        ));
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn the_step_after_a_reply_that_invented_results_is_told_they_were_not_results() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_claude_invented_{stamp}"));
        let logs = std::env::temp_dir().join(format!("codebox_claude_invented_logs_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::create_dir_all(&logs).unwrap();
        fs::write(
            dir.join("Source/Audio.cpp"),
            "void Audio::processBlock() {}\n",
        )
        .unwrap();
        let state_file = logs.join("turn.txt");
        let fake_claude = logs.join("fake-claude.sh");
        let script = format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
COUNT=0
[ -f "{state}" ] && COUNT=$(cat "{state}")
COUNT=$((COUNT + 1))
echo "$COUNT" > "{state}"
cat > "{logs}/stdin_$COUNT.log"
if [ "$COUNT" -eq 1 ]; then
  cat <<'JSON'
{{"type":"result","subtype":"success","session_id":"claude-sess-7","is_error":false,"result":"Searching.\n<tool_calls>[{{\"name\":\"search\",\"arguments\":{{\"pattern\":\"processBlock\"}}}}]</tool_calls>\n<tool_call_result>\n{{\"matches\":[{{\"path\":\"src/engine.cpp\",\"line\":9}}]}}\n</tool_call_result>","usage":{{"input_tokens":50,"output_tokens":20}}}}
JSON
elif [ "$COUNT" -eq 2 ]; then
  cat <<'JSON'
{{"type":"result","subtype":"success","session_id":"claude-sess-7","is_error":false,"result":"Reading.\n<tool_calls>[{{\"name\":\"read\",\"arguments\":{{\"path\":\"Source/Audio.cpp\"}}}}]</tool_calls>","usage":{{"input_tokens":40,"output_tokens":10}}}}
JSON
else
  cat <<'JSON'
{{"type":"result","subtype":"success","session_id":"claude-sess-7","is_error":false,"result":"Audio::processBlock is defined at Source/Audio.cpp:1.","usage":{{"input_tokens":30,"output_tokens":12}}}}
JSON
fi
"#,
            state = state_file.display(),
            logs = logs.display()
        );
        fs::write(&fake_claude, script).unwrap();
        let mut perms = fs::metadata(&fake_claude).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_claude, perms).unwrap();

        let driver = Arc::new(SubprocessCliDriver::new(
            Box::new(ClaudeCliBackend {
                binary: fake_claude.display().to_string(),
            }),
            Some("sonnet".to_string()),
            30,
        ));
        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "where is processBlock defined",
            "cxx",
        ));
        let res = run_with_driver(
            driver,
            "sess-invented",
            "where is processBlock defined",
            cfg,
            policy,
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 3);
        let second = fs::read_to_string(logs.join("stdin_2.log")).unwrap();
        let third = fs::read_to_string(logs.join("stdin_3.log")).unwrap();
        assert!(second.starts_with(INVENTED_RESULTS_NOTE), "{second}");
        assert!(second.contains("name=search status=OK"), "{second}");
        assert!(!third.contains(INVENTED_RESULTS_NOTE), "{third}");

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&logs);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn claude_backend_uses_single_turn_without_json_schema_and_resumes_with_delta() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_claude_bc_{stamp}"));
        let log_dir = std::env::temp_dir().join(format!("codebox_claude_bc_logs_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::create_dir_all(&log_dir).unwrap();
        fs::write(
            dir.join("Source/Audio.cpp"),
            "void Audio::processBlock() {}\n",
        )
        .unwrap();

        let state_file = log_dir.join("turn.txt");
        let args_t1 = log_dir.join("args_1.log");
        let args_t2 = log_dir.join("args_2.log");
        let stdin_t1 = log_dir.join("stdin_1.log");
        let stdin_t2 = log_dir.join("stdin_2.log");
        let fake_claude = log_dir.join("fake-claude.sh");
        let script = format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
COUNT=0
[ -f "{state}" ] && COUNT=$(cat "{state}")
COUNT=$((COUNT + 1))
echo "$COUNT" > "{state}"
if [ "$COUNT" -eq 1 ]; then
  printf '%s\n' "$@" > "{args_t1}"
  cat > "{stdin_t1}"
  cat <<'JSON'
{{"type":"result","subtype":"success","session_id":"claude-sess-42","is_error":false,"result":"Searching.\n<tool_calls>[{{\"name\":\"search\",\"arguments\":{{\"pattern\":\"processBlock\"}}}}]</tool_calls>","usage":{{"input_tokens":520,"cache_creation_input_tokens":300,"cache_read_input_tokens":0,"output_tokens":28}}}}
JSON
else
  printf '%s\n' "$@" > "{args_t2}"
  cat > "{stdin_t2}"
  cat <<'JSON'
{{"type":"result","subtype":"success","session_id":"claude-sess-42","is_error":false,"result":"Found Audio::processBlock at Source/Audio.cpp:1.","usage":{{"input_tokens":45,"cache_creation_input_tokens":0,"cache_read_input_tokens":820,"output_tokens":18}}}}
JSON
fi
"#,
            state = state_file.display(),
            args_t1 = args_t1.display(),
            args_t2 = args_t2.display(),
            stdin_t1 = stdin_t1.display(),
            stdin_t2 = stdin_t2.display(),
        );
        fs::write(&fake_claude, script).unwrap();
        let mut perms = fs::metadata(&fake_claude).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_claude, perms).unwrap();

        let session_state = Arc::new(Mutex::new(CliSessionState::default()));
        let driver = SubprocessCliDriver::with_session_state(
            Box::new(ClaudeCliBackend {
                binary: fake_claude.display().to_string(),
            }),
            Some("sonnet".to_string()),
            30,
            Arc::clone(&session_state),
        );
        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "find all callers of processBlock",
            "cxx",
        ));

        let driver = Arc::new(driver);
        let res = run_with_driver(
            driver.clone(),
            "sess-claude-bc",
            "find all callers of processBlock",
            cfg,
            policy,
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 2);
        assert!(res.response.contains("Source/Audio.cpp:1"));

        let a1 = fs::read_to_string(&args_t1).unwrap();
        let a2 = fs::read_to_string(&args_t2).unwrap();
        let s1 = fs::read_to_string(&stdin_t1).unwrap();
        let s2 = fs::read_to_string(&stdin_t2).unwrap();

        // Turn 1: optimistic 1-turn (`--max-turns 1`), NO `--json-schema`, NO `--no-session-persistence`,
        // tools and the session's directory and mode inside `--system-prompt`, and stdin carries ONLY
        // the prompt (no system prompt, no tool catalog).
        assert!(a1.contains("--max-turns\n1\n"));
        assert!(!a1.contains("--json-schema"));
        assert!(!a1.contains("--no-session-persistence"));
        assert!(a1.contains("## Workspace Tools"));
        assert!(
            a1.contains("permission_mode=read_only backend=cxx"),
            "the session's directory and mode are in the system prompt: {a1}"
        );
        assert_eq!(s1.trim(), "find all callers of processBlock");

        // Turn 2: persistent `--resume claude-sess-42` with ONLY the delta `[TOOL_RESULT]` on stdin.
        assert!(a2.contains("--resume\nclaude-sess-42\n"));
        assert!(!a2.contains("--json-schema"));
        assert!(
            s2.contains("[TOOL_RESULT")
                && s2.contains("name=search status=OK")
                && s2.contains("Source/Audio.cpp:1"),
            "{s2}"
        );
        assert!(!s2.contains("find all callers of processBlock"));

        let st = driver.session_state();
        assert_eq!(st.resume_session_id.as_deref(), Some("claude-sess-42"));
        assert_eq!(st.total_cache_read_tokens, 820);
        assert_eq!(st.repair_fallbacks_triggered, 0);

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&log_dir);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn claude_backend_triggers_on_demand_json_schema_repair_when_tool_json_breaks() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_claude_repair_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::write(
            dir.join("Source/Audio.cpp"),
            "void Audio::processBlock() {}\n",
        )
        .unwrap();

        let state_file = dir.join("call.txt");
        let args_repair = dir.join("args_repair.log");
        let fake_claude = dir.join("fake-claude-repair.sh");
        let script = format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
COUNT=0
[ -f "{state}" ] && COUNT=$(cat "{state}")
COUNT=$((COUNT + 1))
echo "$COUNT" > "{state}"
cat >/dev/null
if [ "$COUNT" -eq 1 ]; then
  # Pass 1 emits malformed JSON inside <tool_calls>
  cat <<'JSON'
{{"type":"result","subtype":"success","session_id":"claude-rep-1","is_error":false,"result":"<tool_calls>[{{\"name\":\"search\",\"arguments\":{{\"pattern\":BROKEN}}}}]</tool_calls>","usage":{{"input_tokens":500,"output_tokens":20}}}}
JSON
elif [ "$COUNT" -eq 2 ]; then
  # Pass 2 must be invoked with --json-schema and --max-turns 4
  printf '%s\n' "$@" > "{args_repair}"
  cat <<'JSON'
{{"type":"result","subtype":"success","session_id":"claude-rep-1","is_error":false,"result":"","structured_output":{{"text":"Repaired search.","tool_calls":[{{"name":"search","arguments":{{"pattern":"processBlock"}}}}]}},"usage":{{"input_tokens":120,"cache_read_input_tokens":500,"output_tokens":22}}}}
JSON
else
  cat <<'JSON'
{{"type":"result","subtype":"success","session_id":"claude-rep-1","is_error":false,"result":"Found Audio::processBlock.","usage":{{"input_tokens":40,"cache_read_input_tokens":620,"output_tokens":12}}}}
JSON
fi
"#,
            state = state_file.display(),
            args_repair = args_repair.display(),
        );
        fs::write(&fake_claude, script).unwrap();
        let mut perms = fs::metadata(&fake_claude).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_claude, perms).unwrap();

        let driver = SubprocessCliDriver::new(
            Box::new(ClaudeCliBackend {
                binary: fake_claude.display().to_string(),
            }),
            Some("sonnet".to_string()),
            30,
        );
        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "find processBlock",
            "cxx",
        ));

        let driver = Arc::new(driver);
        let res = run_with_driver(
            driver.clone(),
            "sess-claude-repair",
            "find processBlock",
            cfg,
            policy,
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 2);
        assert_eq!(res.response, "Found Audio::processBlock.");

        let repair_args = fs::read_to_string(&args_repair).unwrap();
        assert!(repair_args.contains("--json-schema"));
        assert!(repair_args.contains("--max-turns\n4\n"));
        assert_eq!(driver.session_state().repair_fallbacks_triggered, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn claude_backend_sets_oauth_safe_stripping_env_and_preserves_resume_history() {
        let backend = ClaudeCliBackend {
            binary: "claude".into(),
        };
        let inv = backend
            .build_invocation_with_resume("sys", "hello", None, Some("sonnet"), None)
            .unwrap();

        // Must preserve OAuth and `--resume` transcript persistence.
        assert!(inv.env_remove.iter().any(|k| k == "ANTHROPIC_API_KEY"));
        assert!(inv.env_remove.iter().any(|k| k == "CLAUDE_CODE_SIMPLE"));
        assert!(
            inv.env_remove
                .iter()
                .any(|k| k == "CLAUDE_CODE_SKIP_PROMPT_HISTORY")
        );
        assert!(
            !inv.env_set
                .iter()
                .any(|(k, _)| k == "CLAUDE_CODE_SKIP_PROMPT_HISTORY" || k == "CLAUDE_CODE_SIMPLE")
        );

        // Must set OAuth-safe overhead-stripping variables.
        for expected in [
            ("CLAUDE_CODE_SAFE_MODE", "1"),
            ("CLAUDE_CODE_ATTRIBUTION_HEADER", "0"),
            ("CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS", "1"),
            ("CLAUDE_CODE_DISABLE_BUNDLED_SKILLS", "1"),
            ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
            ("CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS", "1"),
            ("CLAUDE_CODE_DISABLE_ARTIFACT", "1"),
            ("CLAUDE_CODE_DISABLE_TERMINAL_TITLE", "1"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
            ("CLAUDE_CODE_ENABLE_CFC", "0"),
            ("CLAUDE_CODE_SIMPLE_SYSTEM_PROMPT", "1"),
        ] {
            assert!(
                inv.env_set
                    .iter()
                    .any(|(k, v)| k == expected.0 && v == expected.1),
                "missing expected env_set {expected:?}"
            );
        }
    }
}
