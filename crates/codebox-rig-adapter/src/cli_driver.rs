//! Modular subscription-backed CLI `ModelTurnDriver` framework.
//!
//! Runs any local, unmodified subscription CLI (`claude`, `agy`, `gemini`, `codex`) as a
//! single-turn, disarmed completion backend behind `ModelTurnDriver` so `codebox-rig` stays
//! the sole agent harness (owning tools, `codebox-guardrails`, `TurnPolicyBridge`,
//! `TurnDiffTracker`, and `RunTraceWriter`) with zero API keys.
//!
//! Adding a new CLI provider requires implementing only `CliBackend` (~30 lines):
//! - `build_invocation`: CLI binary, isolation flags, stripped API-key env vars, prompt delivery
//! - `parse_output`: unwrap the CLI's envelope and hand text/JSON to `extract_structured_turn`

use crate::agent_loop::{ModelTurnDriver, ModelTurnResponse};
use crate::config::ModelProviderConfig;
use crate::TraceToolCall;
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use rig_core::completion::message::{
    AssistantContent, Message, ToolResultContent, UserContent,
};
use rig_core::completion::ToolDefinition;
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const DEFAULT_TIMEOUT_SECS: u64 = 180;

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

    fn build_invocation(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation>;

    fn parse_output(
        &self,
        stdout: &str,
        stderr: &str,
        output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ModelTurnResponse>;
}

/// Generic `ModelTurnDriver` that executes any `CliBackend` in a neutral working directory
/// with stripped API-key env vars, bounded timeout, and RAII temp-file cleanup.
pub struct SubprocessCliDriver {
    backend: Box<dyn CliBackend>,
    model: Option<String>,
    timeout_secs: u64,
}

impl SubprocessCliDriver {
    pub fn new(backend: Box<dyn CliBackend>, model: Option<String>, timeout_secs: u64) -> Self {
        Self {
            backend,
            model,
            timeout_secs: timeout_secs.max(1),
        }
    }

    pub fn backend_name(&self) -> &'static str {
        self.backend.name()
    }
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
    let model = if cfg.model.trim().is_empty() {
        None
    } else {
        Some(cfg.model.clone())
    };
    match cfg.provider.to_lowercase().as_str() {
        "claude-cli" | "claude_cli" | "claude-code" => Ok(SubprocessCliDriver::new(
            Box::new(ClaudeCliBackend::from_env()),
            model,
            read_timeout_env("CODEBOX_CLAUDE_TIMEOUT_SECS"),
        )),
        "agy-cli" | "agy" | "antigravity" | "gemini-pro" => Ok(SubprocessCliDriver::new(
            Box::new(AgyCliBackend::from_env()),
            model,
            read_timeout_env("CODEBOX_AGY_TIMEOUT_SECS"),
        )),
        "gemini-cli" | "gemini_cli" => Ok(SubprocessCliDriver::new(
            Box::new(GeminiCliBackend::from_env()),
            model,
            read_timeout_env("CODEBOX_GEMINI_TIMEOUT_SECS"),
        )),
        "codex-cli" | "codex" | "codex_cli" => Ok(SubprocessCliDriver::new(
            Box::new(CodexCliBackend::from_env()),
            model,
            read_timeout_env("CODEBOX_CODEX_TIMEOUT_SECS"),
        )),
        other => Err(anyhow!("unsupported CLI driver provider `{other}`")),
    }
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
        let schema_str = if expect_structured {
            Some(serde_json::to_string(&turn_output_json_schema())?)
        } else {
            None
        };

        let embedded_sys = if self.backend.supports_system_prompt_flag() {
            None
        } else {
            Some(system_prompt)
        };
        let rendered_prompt = render_turn_prompt(embedded_sys, messages, tools);
        let inv = self.backend.build_invocation(
            system_prompt,
            &rendered_prompt,
            schema_str.as_deref(),
            self.model.as_deref(),
        )?;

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

        if !output.status.success() {
            if let Err(parsed_err) = self.backend.parse_output(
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

        self.backend.parse_output(
            &stdout,
            &stderr,
            output_file_content.as_deref(),
            expect_structured,
        )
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

/// Renders optional system instructions, the active `ToolDefinition` catalog, and the
/// multi-turn `rig_core` conversation history into a deterministic single-turn prompt.
pub fn render_turn_prompt(
    embedded_system_prompt: Option<&str>,
    messages: &[Message],
    tools: &[ToolDefinition],
) -> String {
    let mut out = String::new();

    if let Some(sys) = embedded_system_prompt {
        out.push_str("## System Instructions\n");
        out.push_str(sys.trim());
        out.push_str("\n\n");
    }

    if !tools.is_empty() {
        out.push_str("## Available Workspace Tools\n");
        out.push_str(
            "You MUST NOT invoke any built-in CLI tools, shell, or filesystem commands directly. \
             To inspect or modify the repository, emit entries in `tool_calls` using ONLY \
             the exact tool names and parameter schemas below. When you have enough information \
             to answer or finish, return an empty `tool_calls` array and put your final response in `text`.\n\n",
        );
        for tool in tools {
            out.push_str(&format!(
                "- `{}`: {}\n  parameters: {}\n",
                tool.name,
                tool.description,
                serde_json::to_string(&tool.parameters).unwrap_or_else(|_| "{}".to_string())
            ));
        }
        out.push('\n');
    }

    out.push_str("## Conversation Transcript\n");
    for (idx, msg) in messages.iter().enumerate() {
        match msg {
            Message::System { content } => {
                out.push_str(&format!("\n### Turn {} [SYSTEM]\n{}\n", idx + 1, content));
            }
            Message::User { content } => {
                out.push_str(&format!("\n### Turn {} [USER]\n", idx + 1));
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
                out.push_str(&format!("\n### Turn {} [ASSISTANT]\n", idx + 1));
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

    if !tools.is_empty() {
        out.push_str(
            "\nRespond ONLY with a single raw JSON object (no surrounding prose) matching:\n\
             {\"text\": \"<concise note or final answer>\", \"tool_calls\": [{\"id\": \"call_1\", \"name\": \"<tool>\", \"arguments\": {...}}]}\n",
        );
    }

    out
}

#[derive(Debug, Deserialize)]
struct StructuredTurnPayload {
    #[serde(default)]
    text: String,
    #[serde(default)]
    tool_calls: Vec<RawToolCall>,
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

/// Shared structured turn extractor for CLIs that return raw text or embedded JSON.
pub fn extract_structured_turn(
    prefix: &str,
    raw_text: &str,
    expect_structured: bool,
    prompt_tokens: u64,
    completion_tokens: u64,
) -> ModelTurnResponse {
    if !expect_structured {
        return ModelTurnResponse {
            text: raw_text.trim().to_string(),
            tool_calls: vec![],
            prompt_tokens,
            completion_tokens,
        };
    }

    let unfenced = strip_markdown_json_fence(raw_text);
    if let Ok(payload) = serde_json::from_str::<StructuredTurnPayload>(unfenced) {
        return ModelTurnResponse {
            text: payload.text,
            tool_calls: normalize_tool_calls(prefix, payload.tool_calls),
            prompt_tokens,
            completion_tokens,
        };
    }

    if let Some(payload) = extract_balanced_turn_payload(raw_text) {
        return ModelTurnResponse {
            text: payload.text,
            tool_calls: normalize_tool_calls(prefix, payload.tool_calls),
            prompt_tokens,
            completion_tokens,
        };
    }

    ModelTurnResponse {
        text: raw_text.trim().to_string(),
        tool_calls: vec![],
        prompt_tokens,
        completion_tokens,
    }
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

pub fn parse_claude_envelope(
    raw_stdout: &str,
    expect_structured_turn: bool,
) -> Result<ModelTurnResponse> {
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
    let prompt_tokens = usage.input_tokens
        + usage.cache_read_input_tokens
        + usage.cache_creation_input_tokens;
    let completion_tokens = usage.output_tokens;

    if !expect_structured_turn {
        let text = if let Some(so) = envelope.structured_output {
            serde_json::to_string(&so).unwrap_or_default()
        } else {
            envelope.result.unwrap_or_default()
        };
        return Ok(ModelTurnResponse {
            text,
            tool_calls: vec![],
            prompt_tokens,
            completion_tokens,
        });
    }

    if let Some(so) = envelope.structured_output {
        let payload: StructuredTurnPayload = serde_json::from_value(so)
            .context("claude CLI `structured_output` did not match turn schema")?;
        return Ok(ModelTurnResponse {
            text: payload.text,
            tool_calls: normalize_tool_calls("claude-cli", payload.tool_calls),
            prompt_tokens,
            completion_tokens,
        });
    }

    let result_text = envelope.result.unwrap_or_default();
    Ok(extract_structured_turn(
        "claude-cli",
        &result_text,
        true,
        prompt_tokens,
        completion_tokens,
    ))
}

impl CliBackend for ClaudeCliBackend {
    fn name(&self) -> &'static str {
        "claude_cli"
    }

    fn supports_system_prompt_flag(&self) -> bool {
        true
    }

    fn build_invocation(
        &self,
        system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation> {
        let max_internal_turns = if schema_json.is_some() { "4" } else { "2" };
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
            "--no-session-persistence".to_string(),
            "--system-prompt".to_string(),
            system_prompt.to_string(),
        ];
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
            env_remove: vec!["ANTHROPIC_API_KEY".to_string()],
            env_set: vec![
                ("ENABLE_CLAUDEAI_MCP_SERVERS".to_string(), "false".to_string()),
                ("CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_string(), "1".to_string()),
                ("CLAUDE_CODE_SKIP_PROMPT_HISTORY".to_string(), "1".to_string()),
            ],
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
        for rel in [
            ".antigravity/antigravity/bin/agy",
            ".local/bin/agy",
        ] {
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

    fn build_invocation(
        &self,
        _system_prompt: &str,
        rendered_prompt: &str,
        _schema_json: Option<&str>,
        model: Option<&str>,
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
        args.push("-p".to_string());
        args.push(rendered_prompt.to_string());

        Ok(CliInvocation {
            binary: self.binary.clone(),
            args,
            stdin_payload: None,
            // Preserve Google AI Pro OAuth auth instead of falling back to an API key.
            env_remove: vec![
                "GEMINI_API_KEY".to_string(),
                "GOOGLE_API_KEY".to_string(),
            ],
            env_set: vec![],
            output_file: None,
            temp_files: vec![],
        })
    }

    fn parse_output(
        &self,
        stdout: &str,
        stderr: &str,
        _output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ModelTurnResponse> {
        let trimmed = stdout.trim();
        if trimmed.is_empty() {
            let detail = stderr.trim();
            if detail.is_empty() {
                return Err(anyhow!("agy CLI returned empty stdout"));
            }
            return Err(anyhow!("agy CLI returned empty stdout: {detail}"));
        }
        if let Some(line) = trimmed.lines().find(|l| {
            AGY_ERROR_MARKERS.iter().any(|m| l.contains(m))
        }) && extract_balanced_turn_payload(trimmed).is_none()
        {
            return Err(anyhow!("agy CLI error: {}", line.trim()));
        }
        Ok(extract_structured_turn(
            "agy-cli",
            stdout,
            expect_structured,
            0,
            0,
        ))
    }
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
}

impl CliBackend for GeminiCliBackend {
    fn name(&self) -> &'static str {
        "gemini_cli"
    }

    fn build_invocation(
        &self,
        _system_prompt: &str,
        rendered_prompt: &str,
        _schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation> {
        let mut args = vec![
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
            env_remove: vec![
                "GEMINI_API_KEY".to_string(),
                "GOOGLE_API_KEY".to_string(),
            ],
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
                return Ok(extract_structured_turn(
                    "gemini-cli",
                    &resp_text,
                    expect_structured,
                    0,
                    0,
                ));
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

    fn build_invocation(
        &self,
        _system_prompt: &str,
        rendered_prompt: &str,
        schema_json: Option<&str>,
        model: Option<&str>,
    ) -> Result<CliInvocation> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id();
        let out_file = std::env::temp_dir().join(format!("codebox_codex_out_{pid}_{stamp}.txt"));
        let mut temp_files = vec![out_file.clone()];

        let mut args = vec![
            "exec".to_string(),
            "-".to_string(),
            "--ephemeral".to_string(),
            "--ignore-user-config".to_string(),
            "--ignore-rules".to_string(),
            "--sandbox".to_string(),
            "read-only".to_string(),
            "--skip-git-repo-check".to_string(),
            "--output-last-message".to_string(),
            out_file.display().to_string(),
        ];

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
        _stderr: &str,
        output_file_content: Option<&str>,
        expect_structured: bool,
    ) -> Result<ModelTurnResponse> {
        let text = output_file_content
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(stdout);
        if text.trim().is_empty() {
            return Err(anyhow!("codex CLI returned empty output"));
        }
        Ok(extract_structured_turn(
            "codex-cli",
            text,
            expect_structured,
            0,
            0,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_loop::run_multi_turn_agent;
    use crate::config::HarnessConfig;
    use crate::TurnPolicyBridge;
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
    fn agy_backend_normalizes_display_names_and_sets_headless_flags() {
        let backend = AgyCliBackend {
            binary: "agy".into(),
        };
        let inv_neon = backend
            .build_invocation("sys", "hello", None, Some("Gemini 4 Neon"))
            .unwrap();
        assert!(inv_neon
            .args
            .windows(2)
            .any(|w| w == ["--model", "gemini-4-neon"]));
        assert!(inv_neon
            .args
            .iter()
            .any(|a| a == "--dangerously-skip-permissions"));
        assert!(inv_neon
            .args
            .iter()
            .any(|a| a == "--disable-slash-commands"));

        let inv_hydro = backend
            .build_invocation("sys", "hello", None, Some("hydrogen"))
            .unwrap();
        assert!(inv_hydro
            .args
            .windows(2)
            .any(|w| w == ["--model", "gemini-4-hydrogen-high"]));

        let err = backend
            .parse_output("Error: invalid model selection 'bad-model'", "", None, true)
            .unwrap_err();
        assert!(err.to_string().contains("invalid model selection"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn agy_cli_backend_runs_multi_turn_loop_and_strips_gemini_api_key() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_agy_cli_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::write(dir.join("Source/Audio.cpp"), "void Audio::processBlock() {}\n").unwrap();

        let state_file = dir.join("turn.txt");
        let fake_agy = dir.join("fake-agy.sh");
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
if [ "$COUNT" -eq 1 ]; then
  echo 'codebox-agy: ran on Gemini 4 Neon'
  echo '{{"text":"Searching workspace.","tool_calls":[{{"name":"search_files","arguments":{{"pattern":"processBlock"}}}}]}}'
else
  echo '{{"text":"Found Audio::processBlock at Source/Audio.cpp:1.","tool_calls":[]}}'
fi
"#,
            state = state_file.display()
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

        let res = run_multi_turn_agent(
            &driver,
            "sess-agy-neon",
            "find all callers of processBlock",
            cfg,
            policy,
            None,
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 2);
        assert!(res.response.contains("Source/Audio.cpp:1"));

        let _ = fs::remove_dir_all(&dir);
    }
}
