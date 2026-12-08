//! Live multi-turn `rig-core 0.47` agent loop, harness-owned foundation tools,
//! role-scoped effectful tools, guardrail interception, and verified read-only
//! subagent handoff (`verify_claims_on_disk` + `BlindPositionLedger`).

use crate::cassette::CassetteEffectLogger;
use crate::config::{HarnessConfig, ModelProviderConfig};
use crate::directives::{last_session_state, session_state_line, ProjectDirectives};
use crate::flow_gate::FlowTurn;
use crate::{
    detect_cxx_workspace, is_cxx_source_path, RunTraceEvent, RunTraceWriter, TraceObservation,
    TraceToolCall, TraceUsage, TurnPolicyBridge,
};
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use codebox_cxx::{
    codebox_refactor_tool_catalog, defined_function_names, GateReport, LanguageBackend,
    NativeCxxBackend, SubprocessCodeBoxBackend,
};
use codebox_guardrails::{
    GuardVerdict, OrphanedCallerCheck, RemovedDefinition, ShellWriteCheck, TestsDelegationGuard,
    TouchedLinesMap, TurnDiffTracker,
};
use codebox_runtime::{
    verify_claims_on_disk, BlindPositionLedger, ClaimRef, InquiryResult, PermissionMode,
    PositionSpec, SubagentRoute, TurnMode, TurnProfile, GUARD_ORPHANED_CALLER,
    GUARD_POST_EDIT_CHECKS, GUARD_REPLY_PATHS, GUARD_SHELL_WRITES, GUARD_STOP_GATES,
    GUARD_TESTS_DELEGATION,
};
use rig_core::completion::message::{
    AssistantContent, AssistantMessage, CallId, Message, Text, ToolCall, ToolFunction, ToolName,
    ToolResult, ToolResultContent, UserContent,
};
use rig_core::completion::{CompletionRequest, ToolDefinition};
use rig_core::providers::openai::{OpenAIConfig, Route};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use tokio::process::Command;

/// Expands a leading `~` or `~/...` against `$HOME`.
pub fn expand_user_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~"
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home);
    }
    if let Some(rest) = trimmed.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(trimmed)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelTurnResponse {
    pub text: String,
    pub tool_calls: Vec<TraceToolCall>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_creation_tokens: u64,
}

/// Deterministic per-turn token allocation breakdown emitted into `RunTraceEvent.extra`.
/// Separates harness-controlled buckets from external CLI/template `wrapper_overhead`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenBudgetBreakdown {
    pub system_base_est_tokens: u64,
    pub tool_schemas_est_tokens: u64,
    pub history_turns_est_tokens: u64,
    pub tool_observations_est_tokens: u64,
    pub user_prompt_est_tokens: u64,
    pub provider_prompt_tokens: u64,
    pub provider_completion_tokens: u64,
    pub wrapper_overhead_est_tokens: i64,
    pub active_tool_count: usize,
    pub deferred_tools_active: bool,
}

/// Computes per-bucket token allocation estimates (~4 chars/token) for a model turn and
/// reconciles them against `provider_prompt_tokens` to isolate wrapper/CLI overhead.
pub fn compute_token_budget_breakdown(
    system_prompt: &str,
    messages: &[Message],
    active_tools: &[ToolDefinition],
    provider_prompt_tokens: u64,
    provider_completion_tokens: u64,
    deferred_tools_active: bool,
) -> TokenBudgetBreakdown {
    let system_base_est_tokens = (system_prompt.len() as u64).div_ceil(4);
    let compact_tools = crate::cli_driver::render_compact_tool_catalog(active_tools);
    let tool_schemas_est_tokens = (compact_tools.len() as u64).div_ceil(4);

    let mut history_chars: usize = 0;
    let mut obs_chars: usize = 0;
    let mut user_prompt_chars: usize = 0;

    let last_idx = messages.len().saturating_sub(1);
    for (idx, msg) in messages.iter().enumerate() {
        match msg {
            Message::System { content } => history_chars += content.len(),
            Message::User { content } => {
                for item in content {
                    match item {
                        UserContent::Text(t) => {
                            if idx == last_idx {
                                user_prompt_chars += t.text.len();
                            } else {
                                history_chars += t.text.len();
                            }
                        }
                        UserContent::ToolResult(tr) => {
                            obs_chars += tr.name.as_str().len();
                            for c in &tr.content {
                                if let ToolResultContent::Text(t) = c {
                                    obs_chars += t.text.len();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Message::Assistant(assistant) => {
                for item in &assistant.content {
                    match item {
                        AssistantContent::Text(t) => history_chars += t.text.len(),
                        AssistantContent::ToolCall(tc) => {
                            history_chars += tc.function.name.as_str().len();
                            history_chars += serde_json::to_string(&tc.function.arguments)
                                .map(|s| s.len())
                                .unwrap_or(0);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    let history_turns_est_tokens = (history_chars as u64).div_ceil(4);
    let tool_observations_est_tokens = (obs_chars as u64).div_ceil(4);
    let user_prompt_est_tokens = (user_prompt_chars as u64).div_ceil(4);
    let est_sum = system_base_est_tokens
        + tool_schemas_est_tokens
        + history_turns_est_tokens
        + tool_observations_est_tokens
        + user_prompt_est_tokens;
    let wrapper_overhead_est_tokens = if provider_prompt_tokens > 0 {
        (provider_prompt_tokens as i64) - (est_sum as i64)
    } else {
        0
    };

    TokenBudgetBreakdown {
        system_base_est_tokens,
        tool_schemas_est_tokens,
        history_turns_est_tokens,
        tool_observations_est_tokens,
        user_prompt_est_tokens,
        provider_prompt_tokens,
        provider_completion_tokens,
        wrapper_overhead_est_tokens,
        active_tool_count: active_tools.len(),
        deferred_tools_active,
    }
}

#[async_trait]
pub trait ModelTurnDriver: Send + Sync {
    async fn next_turn(
        &self,
        system_prompt: &str,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<ModelTurnResponse>;
}

/// Live `rig-core 0.47` driver supporting OpenAI-compatible, Anthropic, Gemini, and local `llama.cpp`.
pub struct RigCoreDriver {
    cfg: ModelProviderConfig,
}

impl RigCoreDriver {
    pub fn new(cfg: ModelProviderConfig) -> Self {
        Self { cfg }
    }
}

#[async_trait]
impl ModelTurnDriver for RigCoreDriver {
    async fn next_turn(
        &self,
        system_prompt: &str,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<ModelTurnResponse> {
        let api_key = self
            .cfg
            .api_key
            .clone()
            .unwrap_or_else(|| "local-no-key".to_string());

        let mut openai_cfg = OpenAIConfig::new(api_key).with_route(Route::Chat);
        if let Some(url) = &self.cfg.base_url {
            openai_cfg = openai_cfg.with_base_url(url.clone());
        } else if self.cfg.provider == "gemini" {
            openai_cfg = openai_cfg
                .with_base_url("https://generativelanguage.googleapis.com/v1beta/openai");
        } else if self.cfg.provider == "anthropic" {
            openai_cfg = openai_cfg.with_base_url("https://api.anthropic.com/v1");
        }

        let client = openai_cfg.client();
        let model = client.completion(&self.cfg.model);

        let mut iter = messages.iter();
        let first = iter
            .next()
            .cloned()
            .unwrap_or_else(|| Message::user("Continue."));
        let mut req = CompletionRequest::new(first)
            .preamble(system_prompt.to_string())
            .max_tokens(4096);

        let rest: Vec<Arc<Message>> = iter.cloned().map(Arc::new).collect();
        if !rest.is_empty() {
            req = req.messages(rest);
        }
        if !tools.is_empty() {
            req = req.tools(tools.iter().cloned().map(Arc::new));
        }

        let resp = model
            .call(req)
            .await
            .map_err(|e| anyhow!("rig-core completion failed: {e}"))?;

        let mut text_parts = Vec::new();
        let mut calls = Vec::new();

        for item in &resp.choice {
            match item {
                AssistantContent::Text(t) => {
                    if !t.text.trim().is_empty() {
                        text_parts.push(t.text.clone());
                    }
                }
                AssistantContent::ToolCall(tc) => {
                    calls.push(TraceToolCall {
                        id: tc.id.to_string(),
                        name: tc.function.name.to_string(),
                        arguments: serde_json::Value::Object(tc.function.arguments.clone()),
                    });
                }
                _ => {}
            }
        }

        Ok(ModelTurnResponse {
            text: text_parts.join("\n"),
            tool_calls: calls,
            prompt_tokens: resp.usage.input_tokens.unwrap_or(0),
            completion_tokens: resp.usage.output_tokens.unwrap_or(0),
            ..Default::default()
        })
    }
}

/// Deterministic scripted driver for offline unit & integration tests.
pub struct ScriptedDriver {
    turns: tokio::sync::Mutex<std::collections::VecDeque<ModelTurnResponse>>,
}

impl ScriptedDriver {
    pub fn new(turns: Vec<ModelTurnResponse>) -> Self {
        Self {
            turns: tokio::sync::Mutex::new(turns.into()),
        }
    }
}

#[async_trait]
impl ModelTurnDriver for ScriptedDriver {
    async fn next_turn(
        &self,
        _system_prompt: &str,
        _messages: &[Message],
        _tools: &[ToolDefinition],
    ) -> Result<ModelTurnResponse> {
        let mut q = self.turns.lock().await;
        Ok(q.pop_front().unwrap_or(ModelTurnResponse {
            text: "Done.".to_string(),
            tool_calls: vec![],
            prompt_tokens: 10,
            completion_tokens: 5,
            ..Default::default()
        }))
    }
}

/// Truncates `text` to at most `max_bytes` using a 40% head + 60% tail split so
/// build/linker/test errors at the end of long logs survive in the model view.
/// Returns `(model_view, was_truncated)`.
pub fn head_tail_truncate(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_string(), false);
    }
    let head_budget = (max_bytes * 2) / 5;
    let tail_budget = max_bytes.saturating_sub(head_budget);

    let mut head_end = head_budget.min(text.len());
    while head_end > 0 && !text.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = text.len().saturating_sub(tail_budget);
    while tail_start < text.len() && !text.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    if tail_start <= head_end {
        return (text.to_string(), false);
    }
    let omitted = tail_start.saturating_sub(head_end);
    let out = format!(
        "{}\n\n...[truncated {omitted} bytes for model context; full output preserved in session trace]...\n\n{}",
        &text[..head_end],
        &text[tail_start..]
    );
    (out, true)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolExecutionResult {
    /// Token-budgeted output sent to the model.
    pub output: String,
    /// Full untruncated output preserved for session review & offline training (`None` if not truncated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_output: Option<String>,
    pub is_error: bool,
    pub guardrail_verdict: Option<GuardVerdict>,
}

/// Harness-owned foundational toolset mounted across EVERY runtime, mode, and subagent.
/// Strictly zero-blast-radius orientation, discovery, and session-navigation primitives.
pub fn foundation_tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition::new(
            ToolName::new("list_dir").unwrap(),
            "List files and subdirectories in a directory (supports relative, absolute, or ~ paths).",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "max_depth": { "type": "integer", "minimum": 1, "maximum": 4 },
                    "max_entries": { "type": "integer", "minimum": 1, "maximum": 120 }
                }
            }),
        ),
        ToolDefinition::new(
            ToolName::new("find_files").unwrap(),
            "Find files or folders by filename substring/glob under a directory, or via macOS Finder/Spotlight (`spotlight: true`).",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" },
                    "spotlight": { "type": "boolean" },
                    "max_results": { "type": "integer", "minimum": 1, "maximum": 100 }
                },
                "required": ["pattern"]
            }),
        ),
        ToolDefinition::new(
            ToolName::new("read_file").unwrap(),
            "Read a text file with optional 1-indexed line bounds (default 120 lines to save tokens).",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "start_line": { "type": "integer" },
                    "end_line": { "type": "integer" }
                },
                "required": ["path"]
            }),
        ),
        ToolDefinition::new(
            ToolName::new("search_files").unwrap(),
            "Search text inside workspace files, returning path:line:text matches.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" },
                    "max_results": { "type": "integer", "minimum": 1, "maximum": 80 }
                },
                "required": ["pattern"]
            }),
        ),
        ToolDefinition::new(
            ToolName::new("change_directory").unwrap(),
            "Move the active session working directory to a new existing folder (supports relative, absolute, or ~ paths).",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" }
                },
                "required": ["path"]
            }),
        ),
        ToolDefinition::new(
            ToolName::new("verify_claims").unwrap(),
            "Verify exact file:line quote citations on disk before reporting analysis claims.",
            json!({
                "type": "object",
                "properties": {
                    "claims": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "file": { "type": "string" },
                                "line": { "type": "integer", "minimum": 1 },
                                "quote": { "type": "string" }
                            },
                            "required": ["file", "line", "quote"]
                        }
                    }
                },
                "required": ["claims"]
            }),
        ),
    ]
}

/// The two subagent tools. They are mounted whenever subagents are available, whatever the
/// route, so the catalog (and with it the CLI drivers' system-prompt hash) does not change from
/// one turn to the next; the route decides what the turn is told to do with them.
pub fn subagent_tool_definitions() -> Vec<ToolDefinition> {
    let claim = json!({
        "type": "object",
        "properties": {
            "file": { "type": "string" },
            "line": { "type": "integer", "minimum": 1 },
            "quote": { "type": "string" }
        },
        "required": ["file", "line", "quote"]
    });
    vec![
        ToolDefinition::new(
            ToolName::new("consult_analyst").unwrap(),
            "Get a blind second reader's answer to a question that needs a conclusion. Give your own position first (hypothesis plus file:line evidence, checked on disk); it is withheld from the analyst, whose answer comes back with its citations verified.",
            json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string" },
                    "scope_paths": { "type": "array", "items": { "type": "string" } },
                    "position": {
                        "type": "object",
                        "properties": {
                            "hypothesis": { "type": "string" },
                            "evidence": { "type": "array", "items": claim }
                        },
                        "required": ["hypothesis", "evidence"]
                    }
                },
                "required": ["question", "position"]
            }),
        ),
        ToolDefinition::new(
            ToolName::new("run_inquiry").unwrap(),
            "Collect, in parallel, every item meeting a question's stated criteria across up to 6 folders (one read-only worker per folder). Returns file:line claims verified on disk, near misses and blind spots; draws no conclusion.",
            json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string" },
                    "folders": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 6 }
                },
                "required": ["question", "folders"]
            }),
        ),
    ]
}

/// The two tools a C++ project adds: the gates on the lines a turn changed, and the `refactor.*` commands.
pub fn cxx_tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition::new(
            ToolName::new("run_gates").unwrap(),
            "Run CodeBox C++ design-rules and readability gates on touched lines.",
            json!({
                "type": "object",
                "properties": {
                    "backend": { "type": "string", "enum": ["native-cxx", "subprocess"] }
                }
            }),
        ),
        ToolDefinition::new(
            ToolName::new("refactor_tool").unwrap(),
            "Invoke a CodeBox refactor.* CLI wrapper (read-only tools always allowed; mutating tools require workspace_write mode).",
            json!({
                "type": "object",
                "properties": {
                    "tool": { "type": "string" },
                    "args": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["tool"]
            }),
        ),
    ]
}

/// Builds the active tool catalog for a turn:
/// 1. Always mounts `foundation_tool_definitions()` (stable across `SubagentRoute` transitions
///    so `--system-prompt` hashes never bust CLI `--resume` / KV prefix caches).
/// 2. Mounts C++ domain tools (`run_gates`, `refactor_tool`) only when `policy.cxx_backend_enabled`.
/// 3. Mounts effectful tools (`edit_file`, `write_file`, `run_shell`) only when `policy.allow_writes`
///    (`PermissionMode::WorkspaceWrite`), preventing read-only hammer-effect retries and
///    prompt-injection write surface.
pub fn build_tool_definitions(policy: &TurnPolicyBridge) -> Vec<ToolDefinition> {
    let mut defs = foundation_tool_definitions();

    if policy.subagents_enabled {
        defs.extend(subagent_tool_definitions());
    }

    if policy.cxx_backend_enabled {
        defs.extend(cxx_tool_definitions());
    }

    if policy.allow_writes {
        defs.push(ToolDefinition::new(
            ToolName::new("edit_file").unwrap(),
            "Replace an exact unique block in a file (guarded).",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_text": { "type": "string" },
                    "new_text": { "type": "string" },
                    "replace_all": { "type": "boolean" }
                },
                "required": ["path", "old_text", "new_text"]
            }),
        ));
        defs.push(ToolDefinition::new(
            ToolName::new("write_file").unwrap(),
            "Create or overwrite a file (guarded).",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["path", "content"]
            }),
        ));
        defs.push(ToolDefinition::new(
            ToolName::new("run_shell").unwrap(),
            "Run a bounded build/test/git command (never use to edit files).",
            json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "required": ["command"]
            }),
        ));
    }

    defs
}

/// Builds a single ultra-compact deferred tool stub for `TurnMode::Chat` turns so
/// greetings and pure conversation do not pay for the full 9-tool catalog upfront.
/// Calling `load_tools` expands the full catalog on demand without losing capability.
pub fn build_deferred_tool_stub(full_tools: &[ToolDefinition]) -> Vec<ToolDefinition> {
    if full_tools.is_empty() {
        return Vec::new();
    }
    let names: Vec<String> = full_tools.iter().map(|t| t.name.to_string()).collect();
    vec![ToolDefinition::new(
        ToolName::new("load_tools").unwrap(),
        format!("Load full schemas for workspace tools: {}", names.join(", ")),
        json!({
            "type": "object",
            "properties": {}
        }),
    )]
}

fn filename_matches_pattern(name: &str, pattern: &str) -> bool {
    let n = name.to_lowercase();
    let p = pattern.trim().to_lowercase();
    if p.is_empty() || p == "*" {
        return true;
    }
    if !p.contains('*') {
        return n.contains(&p);
    }
    let parts: Vec<&str> = p.split('*').collect();
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 && !p.starts_with('*') {
            if !n.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if let Some(found) = n[pos..].find(part) {
            pos += found + part.len();
        } else {
            return false;
        }
    }
    if !p.ends_with('*')
        && let Some(last) = parts.last()
        && !last.is_empty()
    {
        return n.ends_with(last);
    }
    true
}

/// Normalizes Claude Code tool names (`Read`, `Edit`, `Write`, `Grep`, `Glob`, `Bash`, `LS`)
/// and parameter aliases (`file_path`, `old_string`, `new_string`, `offset`/`limit`, `-C`,
/// `head_limit`) into canonical `codebox-rs` snake_case names BEFORE guardrails, `TurnDiffTracker`,
/// and `RunTraceWriter` inspect the call.
pub fn canonicalize_tool_call(call: &TraceToolCall) -> TraceToolCall {
    let canonical_name = match call.name.trim() {
        "Read" | "read" => "read_file",
        "Edit" | "edit" | "MultiEdit" => "edit_file",
        "Write" | "write" => "write_file",
        "Grep" | "grep" => "search_files",
        "Glob" | "glob" => "find_files",
        "Bash" | "bash" => "run_shell",
        "LS" | "ls" => "list_dir",
        other => other,
    };

    let mut args = call.arguments.clone();
    if let Some(map) = args.as_object_mut() {
        if !map.contains_key("path")
            && let Some(v) = map.remove("file_path")
        {
            map.insert("path".to_string(), v);
        }
        match canonical_name {
            "read_file" => {
                if !map.contains_key("start_line")
                    && let Some(off) = map.remove("offset")
                {
                    map.insert("start_line".to_string(), off);
                }
                if !map.contains_key("end_line")
                    && let Some(limit) = map.remove("limit").and_then(|v| v.as_u64())
                {
                    let start = map
                        .get("start_line")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(1)
                        .max(1);
                    let end = start.saturating_add(limit.saturating_sub(1));
                    map.insert("end_line".to_string(), json!(end));
                }
            }
            "edit_file" => {
                if !map.contains_key("old_text")
                    && let Some(v) = map.remove("old_string")
                {
                    map.insert("old_text".to_string(), v);
                }
                if !map.contains_key("new_text")
                    && let Some(v) = map.remove("new_string")
                {
                    map.insert("new_text".to_string(), v);
                }
            }
            "search_files" => {
                if !map.contains_key("max_results")
                    && let Some(v) = map.remove("head_limit")
                {
                    map.insert("max_results".to_string(), v);
                }
                if !map.contains_key("context")
                    && let Some(v) = map.remove("-C")
                {
                    map.insert("context".to_string(), v);
                }
            }
            _ => {}
        }
    }

    TraceToolCall {
        id: call.id.clone(),
        name: canonical_name.to_string(),
        arguments: args,
    }
}

fn resolve_ripgrep_binary() -> Option<String> {
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("rg");
            if cand.is_file() {
                return Some(cand.display().to_string());
            }
        }
    }
    for fallback in ["/opt/homebrew/bin/rg", "/usr/local/bin/rg"] {
        if Path::new(fallback).is_file() {
            return Some(fallback.to_string());
        }
    }
    None
}

fn path_matches_glob(rel_path: &str, pattern: &str) -> bool {
    let p = pattern.trim();
    if !p.contains('/') && !p.contains("**") {
        let name = rel_path.rsplit('/').next().unwrap_or(rel_path);
        return filename_matches_pattern(name, p);
    }
    let norm_path = rel_path.replace('\\', "/").to_lowercase();
    let norm_pat = p.replace('\\', "/").to_lowercase();
    let pat_segs: Vec<&str> = norm_pat.split('/').filter(|s| !s.is_empty()).collect();
    let path_segs: Vec<&str> = norm_path.split('/').filter(|s| !s.is_empty()).collect();
    fn match_segs(pat: &[&str], path: &[&str]) -> bool {
        if pat.is_empty() {
            return path.is_empty();
        }
        if pat[0] == "**" {
            if match_segs(&pat[1..], path) {
                return true;
            }
            return !path.is_empty() && match_segs(pat, &path[1..]);
        }
        if path.is_empty() {
            return false;
        }
        filename_matches_pattern(path[0], pat[0]) && match_segs(&pat[1..], &path[1..])
    }
    match_segs(&pat_segs, &path_segs)
}

pub struct WorkspaceToolExecutor {
    pub config: HarnessConfig,
    pub policy: TurnPolicyBridge,
    pub delegation_guard: TestsDelegationGuard,
    pub diff_tracker: TurnDiffTracker,
    /// The orchestrator's validated positions, withheld from every analyst it consults.
    pub position_ledger: BlindPositionLedger,
}

impl WorkspaceToolExecutor {
    pub fn new(config: HarnessConfig, policy: TurnPolicyBridge) -> Self {
        let delegation_guard = TestsDelegationGuard::new(config.delegate_owned_paths.clone());
        Self {
            config,
            policy,
            delegation_guard,
            diff_tracker: TurnDiffTracker::new(),
            position_ledger: BlindPositionLedger::new(),
        }
    }

    /// A fresh driver for one subagent: the configured factory, else one built from the provider.
    pub fn subagent_driver(&self) -> Option<Box<dyn ModelTurnDriver>> {
        match &self.config.subagent_factory {
            Some(factory) => (factory.0)(),
            None => build_subagent_driver(&self.config.provider),
        }
    }

    /// The configuration a subagent runs under: read-only, no subagents of its own, no Stop
    /// holds (its JSON answer is verified on disk instead), no trace or cassette of its own.
    fn child_config(&self, mode: TurnMode) -> HarnessConfig {
        let mut child = self.config.clone();
        child.allow_subagents = false;
        child.subagent_factory = None;
        child.cassette_out = None;
        child.turn_profile_override.mode = Some(mode);
        child.turn_profile_override.permission_mode = Some(PermissionMode::ReadOnly);
        child.turn_profile_override.active_guardrails = Some(Vec::new());
        child.turn_profile_override.subagent_route = Some(SubagentRoute::Direct);
        child.turn_profile_override.max_turns = child.turn_profile_override.max_turns.clamp(1, 16);
        child
    }

    fn resolve_safe_path(&self, rel: &str) -> Result<PathBuf> {
        let expanded = expand_user_path(rel);
        let candidate = if expanded.is_absolute() {
            expanded
        } else {
            self.config.project_dir.join(expanded)
        };
        Ok(candidate)
    }

    /// Resolves a write target path and verifies it cannot escape `project_dir` via `..` or
    /// symlinked parent directories, even when the target file does not exist yet.
    fn resolve_confined_write_path(&self, rel: &str) -> Result<PathBuf> {
        let expanded = expand_user_path(rel);
        for comp in expanded.components() {
            if matches!(comp, std::path::Component::ParentDir) {
                return Err(anyhow!("Path traversal `..` is not allowed in `{rel}`"));
            }
        }
        let candidate = if expanded.is_absolute() {
            expanded
        } else {
            self.config.project_dir.join(expanded)
        };
        let root_canon = fs::canonicalize(&self.config.project_dir)
            .unwrap_or_else(|_| self.config.project_dir.clone());

        let mut probe = candidate.as_path();
        while !probe.exists() {
            match probe.parent() {
                Some(parent) => probe = parent,
                None => break,
            }
        }
        if probe.exists() {
            let canon_ancestor = fs::canonicalize(probe)
                .with_context(|| format!("failed to resolve ancestor for `{rel}`"))?;
            if !canon_ancestor.starts_with(&root_canon) {
                return Err(anyhow!(
                    "Write target `{rel}` resolves outside active project directory `{}`",
                    root_canon.display()
                ));
            }
        }
        Ok(candidate)
    }

    pub async fn execute(&mut self, call: &TraceToolCall) -> ToolExecutionResult {
        let canon = canonicalize_tool_call(call);
        match canon.name.as_str() {
            "list_dir" => self.exec_list_dir(&canon.arguments),
            "find_files" => self.exec_find_files(&canon.arguments).await,
            "read_file" => self.exec_read_file(&canon.arguments),
            "search_files" => self.exec_search_files(&canon.arguments).await,
            "change_directory" => self.exec_change_directory(&canon.arguments),
            "edit_file" | "write_file" => {
                let mut res = if canon.name == "edit_file" {
                    self.exec_edit_file(&canon.arguments)
                } else {
                    self.exec_write_file(&canon.arguments)
                };
                if !res.is_error
                    && let Some(note) = self.post_edit_note(&canon.arguments).await
                {
                    res.output.push_str(&note);
                }
                res
            }
            "consult_analyst" => self.exec_consult_analyst(&canon.arguments).await,
            "run_inquiry" => self.exec_run_inquiry(&canon.arguments).await,
            "run_shell" => self.exec_run_shell(&canon.arguments).await,
            "run_gates" => self.exec_run_gates(&canon.arguments).await,
            "refactor_tool" => self.exec_refactor_tool(&canon.arguments).await,
            "verify_claims" => self.exec_verify_claims(&canon.arguments),
            "load_tools" => {
                let full_defs = build_tool_definitions(&self.policy);
                let catalog = crate::cli_driver::render_compact_tool_catalog(&full_defs);
                ToolExecutionResult {
                    output: catalog,
                    is_error: false,
                    guardrail_verdict: None,
                    full_output: None,
                }
            }
            other => ToolExecutionResult {
                output: format!("Unknown tool `{other}`"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            },
        }
    }

    fn exec_list_dir(&self, args: &serde_json::Value) -> ToolExecutionResult {
        let root = match args.get("path").and_then(|v| v.as_str()) {
            Some(p) if !p.trim().is_empty() => match self.resolve_safe_path(p) {
                Ok(path) => path,
                Err(e) => {
                    return ToolExecutionResult {
                        output: format!("Invalid path `{p}`: {e}"),
                        is_error: true,
                        guardrail_verdict: None,
                full_output: None,
                    };
                }
            },
            _ => self.config.project_dir.clone(),
        };
        if !root.is_dir() {
            return ToolExecutionResult {
                output: format!("Not a directory: `{}`", root.display()),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }
        let max_depth = args
            .get("max_depth")
            .and_then(|v| v.as_u64())
            .unwrap_or(1)
            .clamp(1, 4) as usize;
        let max_entries = args
            .get("max_entries")
            .and_then(|v| v.as_u64())
            .unwrap_or(60)
            .clamp(1, 120) as usize;

        let mut lines = Vec::new();
        let mut queue = std::collections::VecDeque::new();
        queue.push_back((root.clone(), 0usize));

        while let Some((dir, depth)) = queue.pop_front() {
            let Ok(read) = fs::read_dir(&dir) else {
                continue;
            };
            let mut entries: Vec<_> = read.flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for entry in entries {
                let name = entry.file_name().to_string_lossy().to_string();
                let p = entry.path();
                let is_dir = p.is_dir();
                if is_dir
                    && matches!(name.as_str(), ".git" | "build" | "target" | "node_modules")
                {
                    continue;
                }
                let rel = p.strip_prefix(&root).unwrap_or(&p).display().to_string();
                if is_dir {
                    lines.push(format!("{rel}/"));
                    if depth + 1 < max_depth {
                        queue.push_back((p, depth + 1));
                    }
                } else {
                    lines.push(rel);
                }
                if lines.len() >= max_entries {
                    lines.push("...[truncated]".to_string());
                    break;
                }
            }
            if lines.len() >= max_entries {
                break;
            }
        }

        let body = if lines.is_empty() {
            format!("(empty directory: {})", root.display())
        } else {
            format!("dir: {}\n{}", root.display(), lines.join("\n"))
        };
        ToolExecutionResult {
            output: body,
            is_error: false,
            guardrail_verdict: None,
                full_output: None,
        }
    }

    async fn exec_find_files(&self, args: &serde_json::Value) -> ToolExecutionResult {
        let Some(pattern) = args.get("pattern").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing required argument `pattern`".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        let max_results = args
            .get("max_results")
            .and_then(|v| v.as_u64())
            .unwrap_or(30)
            .clamp(1, 100) as usize;
        let use_spotlight = args
            .get("spotlight")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let scope_dir = match args.get("path").and_then(|v| v.as_str()) {
            Some(p) if !p.trim().is_empty() => match self.resolve_safe_path(p) {
                Ok(path) => Some(path),
                Err(e) => {
                    return ToolExecutionResult {
                        output: format!("Invalid path `{p}`: {e}"),
                        is_error: true,
                        guardrail_verdict: None,
                full_output: None,
                    };
                }
            },
            _ => None,
        };

        if use_spotlight {
            let mut cmd = Command::new("mdfind");
            if let Some(dir) = &scope_dir {
                cmd.arg("-onlyin").arg(dir);
            }
            cmd.arg("-name").arg(pattern).kill_on_drop(true);
            return match tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output())
                .await
            {
                Ok(Ok(out)) => {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let mut hits: Vec<&str> = stdout
                        .lines()
                        .filter(|l| !l.trim().is_empty())
                        .take(max_results)
                        .collect();
                    if hits.is_empty() {
                        ToolExecutionResult {
                            output: format!("No Spotlight matches found for `{pattern}`."),
                            is_error: false,
                            guardrail_verdict: None,
                full_output: None,
                        }
                    } else {
                        let total = stdout.lines().filter(|l| !l.trim().is_empty()).count();
                        if total > hits.len() {
                            hits.push("...[truncated]");
                        }
                        ToolExecutionResult {
                            output: hits.join("\n"),
                            is_error: false,
                            guardrail_verdict: None,
                full_output: None,
                        }
                    }
                }
                Ok(Err(e)) => ToolExecutionResult {
                    output: format!("Spotlight search (`mdfind`) unavailable: {e}"),
                    is_error: true,
                    guardrail_verdict: None,
                full_output: None,
                },
                Err(_) => ToolExecutionResult {
                    output: "Spotlight search timed out after 15s".into(),
                    is_error: true,
                    guardrail_verdict: None,
                full_output: None,
                },
            };
        }

        let root = scope_dir.unwrap_or_else(|| self.config.project_dir.clone());
        let mut hits: Vec<(std::time::SystemTime, String)> = Vec::new();
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                let is_dir = p.is_dir();
                if is_dir
                    && matches!(name.as_str(), ".git" | "build" | "target" | "node_modules")
                {
                    continue;
                }
                let rel = p
                    .strip_prefix(&self.config.project_dir)
                    .unwrap_or(&p)
                    .display()
                    .to_string();
                if path_matches_glob(&rel, pattern) {
                    let mtime = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::UNIX_EPOCH);
                    let display = if is_dir { format!("{rel}/") } else { rel };
                    hits.push((mtime, display));
                }
                if is_dir {
                    stack.push(p);
                }
            }
        }
        // Sort newest-modified first (matching Claude Code's `Glob`), breaking ties lexicographically.
        hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let total = hits.len();
        let mut lines: Vec<String> = hits
            .into_iter()
            .take(max_results)
            .map(|(_, path)| path)
            .collect();
        if total > lines.len() {
            lines.push(format!("...[showing {}/{} matches]", lines.len(), total));
        }
        ToolExecutionResult {
            output: if lines.is_empty() {
                format!(
                    "No files matching `{pattern}` under `{}`.",
                    root.display()
                )
            } else {
                lines.join("\n")
            },
            is_error: false,
            guardrail_verdict: None,
            full_output: None,
        }
    }

    fn exec_change_directory(&mut self, args: &serde_json::Value) -> ToolExecutionResult {
        let Some(raw) = args.get("path").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing required argument `path`".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        let Ok(candidate) = self.resolve_safe_path(raw) else {
            return ToolExecutionResult {
                output: format!("Invalid path `{raw}`"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        if !candidate.is_dir() {
            return ToolExecutionResult {
                output: format!("Directory not found: `{}`", candidate.display()),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }
        let canonical = fs::canonicalize(&candidate).unwrap_or(candidate);
        self.config.project_dir = canonical.clone();
        self.policy.cxx_backend_enabled = detect_cxx_workspace(&canonical);
        self.policy.profile.active_backend = if self.policy.cxx_backend_enabled {
            "cxx".to_string()
        } else {
            "general".to_string()
        };
        ToolExecutionResult {
            output: format!(
                "Moved session directory to `{}` (cxx_backend={}).",
                canonical.display(),
                self.policy.cxx_backend_enabled
            ),
            is_error: false,
            guardrail_verdict: None,
                full_output: None,
        }
    }

    fn exec_read_file(&self, args: &serde_json::Value) -> ToolExecutionResult {
        let Some(rel) = args.get("path").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing required argument `path`".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        let Ok(path) = self.resolve_safe_path(rel) else {
            return ToolExecutionResult {
                output: format!("Invalid path `{rel}`"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        match fs::read_to_string(&path) {
            Ok(content) => {
                let lines: Vec<&str> = content.lines().collect();
                let start = args
                    .get("start_line")
                    .and_then(|v| v.as_u64())
                    .map(|n| (n as usize).saturating_sub(1))
                    .unwrap_or(0);
                let end = args
                    .get("end_line")
                    .and_then(|v| v.as_u64())
                    .map(|n| (n as usize).min(lines.len()))
                    .unwrap_or(lines.len().min(start + 120));
                let mut slice: Vec<String> = lines[start.min(lines.len())..end.min(lines.len())]
                    .iter()
                    .enumerate()
                    .map(|(i, l)| format!("{}: {l}", start + i + 1))
                    .collect();
                if end < lines.len() {
                    slice.push(format!(
                        "...[showing lines {}-{} of {}; pass start_line/end_line for more]",
                        start + 1,
                        end,
                        lines.len()
                    ));
                }
                const MAX_READ_BYTES: usize = 24 * 1024;
                let raw = slice.join("\n");
                let (model_body, was_truncated) = head_tail_truncate(&raw, MAX_READ_BYTES);
                ToolExecutionResult {
                    output: model_body,
                    full_output: if was_truncated { Some(raw) } else { None },
                    is_error: false,
                    guardrail_verdict: None,
                }
            }
            Err(e) => ToolExecutionResult {
                output: format!("Failed to read `{rel}`: {e}"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            },
        }
    }

    async fn exec_search_files(&self, args: &serde_json::Value) -> ToolExecutionResult {
        let Some(pattern) = args.get("pattern").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing required argument `pattern`".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        let max_results = args
            .get("max_results")
            .and_then(|v| v.as_u64())
            .unwrap_or(30)
            .clamp(1, 100) as usize;
        let output_mode = args
            .get("output_mode")
            .and_then(|v| v.as_str())
            .unwrap_or("content");
        let glob_filter = args
            .get("glob")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let context_lines = args
            .get("context")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            .clamp(0, 5);
        let root = args
            .get("path")
            .and_then(|v| v.as_str())
            .and_then(|p| self.resolve_safe_path(p).ok())
            .unwrap_or_else(|| self.config.project_dir.clone());

        const MAX_GREP_BYTES: usize = 8 * 1024;

        if let Some(rg_bin) = resolve_ripgrep_binary() {
            let mut cmd = Command::new(&rg_bin);
            cmd.current_dir(&self.config.project_dir)
                .arg("--color=never")
                .arg("--no-heading");
            match output_mode {
                "files_with_matches" => {
                    cmd.arg("-l");
                }
                "count" => {
                    cmd.arg("-c");
                }
                _ => {
                    cmd.arg("-n");
                    if context_lines > 0 {
                        cmd.arg("-C").arg(context_lines.to_string());
                    }
                }
            }
            if let Some(g) = glob_filter {
                cmd.arg("--glob").arg(g);
            }
            // Always terminate options with `--` so model-supplied patterns cannot inject rg flags.
            cmd.arg("--").arg(pattern).arg(&root).kill_on_drop(true);

            if let Ok(Ok(out)) =
                tokio::time::timeout(std::time::Duration::from_secs(15), cmd.output()).await
            {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                if out.status.code() == Some(2) && !stderr.trim().is_empty() {
                    return ToolExecutionResult {
                        output: format!("Search error: {}", stderr.trim()),
                        is_error: true,
                        guardrail_verdict: None,
                        full_output: None,
                    };
                }
                let root_prefix = format!("{}/", self.config.project_dir.display());
                let mut lines: Vec<String> = stdout
                    .lines()
                    .filter(|l| !l.trim().is_empty())
                    .take(max_results)
                    .map(|l| l.strip_prefix(&root_prefix).unwrap_or(l).to_string())
                    .collect();
                let total_lines = stdout.lines().filter(|l| !l.trim().is_empty()).count();
                if total_lines > lines.len() {
                    lines.push(format!("...[showing {}/{} matches]", lines.len(), total_lines));
                }
                let raw = if lines.is_empty() {
                    format!("No matches found for `{pattern}`.")
                } else {
                    lines.join("\n")
                };
                let (model_body, was_truncated) = head_tail_truncate(&raw, MAX_GREP_BYTES);
                return ToolExecutionResult {
                    output: model_body,
                    full_output: if was_truncated { Some(raw) } else { None },
                    is_error: false,
                    guardrail_verdict: None,
                };
            }
        }

        // Pure-Rust fallback if `rg` is unavailable.
        let mut hits = Vec::new();
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if p.is_dir() {
                    if !matches!(name.as_str(), ".git" | "build" | "target" | "node_modules") {
                        stack.push(p);
                    }
                } else if let Ok(text) = fs::read_to_string(&p) {
                    let rel = p
                        .strip_prefix(&self.config.project_dir)
                        .unwrap_or(&p)
                        .display()
                        .to_string();
                    if let Some(g) = glob_filter
                        && !path_matches_glob(&rel, g)
                    {
                        continue;
                    }
                    let mut file_matches = 0usize;
                    for (idx, line) in text.lines().enumerate() {
                        if line.contains(pattern) {
                            file_matches += 1;
                            if output_mode == "files_with_matches" {
                                hits.push(rel.clone());
                                break;
                            } else if output_mode != "count" {
                                hits.push(format!("{rel}:{}: {}", idx + 1, line.trim()));
                                if hits.len() >= max_results {
                                    break;
                                }
                            }
                        }
                    }
                    if output_mode == "count" && file_matches > 0 {
                        hits.push(format!("{rel}:{file_matches}"));
                    }
                }
                if hits.len() >= max_results {
                    break;
                }
            }
        }
        let raw = if hits.is_empty() {
            format!("No matches found for `{pattern}`.")
        } else {
            hits.join("\n")
        };
        let (model_body, was_truncated) = head_tail_truncate(&raw, MAX_GREP_BYTES);
        ToolExecutionResult {
            output: model_body,
            full_output: if was_truncated { Some(raw) } else { None },
            is_error: false,
            guardrail_verdict: None,
        }
    }

    fn normalize_guard_path(&self, full_path: &Path, raw_rel: &str) -> PathBuf {
        let root_canon = fs::canonicalize(&self.config.project_dir)
            .unwrap_or_else(|_| self.config.project_dir.clone());
        if let Ok(stripped) = full_path.strip_prefix(&self.config.project_dir) {
            return stripped.to_path_buf();
        }
        if let Ok(stripped) = full_path.strip_prefix(&root_canon) {
            return stripped.to_path_buf();
        }
        PathBuf::from(raw_rel)
    }

    fn run_write_guardrails(&self, rel: &Path, pre: Option<&str>, post: &str) -> GuardVerdict {
        // Guardrail 1: PermissionMode + TestsDelegationGuard + MovedBlockCheck (C++ only)
        let verdict = self.policy.pre_tool_guard(
            self.config.agent_role,
            rel,
            pre,
            Some(post),
            &self.delegation_guard,
        );
        if !verdict.is_allow() {
            return verdict;
        }

        if self.policy.profile.guard_active(GUARD_ORPHANED_CALLER)
            && let Some(pre_text) = pre
        {
            let orphan_verdict = orphaned_caller_verdict(&self.config.project_dir, rel, pre_text, post);
            if !orphan_verdict.is_allow() {
                return orphan_verdict;
            }
        }

        GuardVerdict::Allow
    }

    /// After a successful C++ edit, the native checks on the lines this turn has changed in that
    /// file, appended to the tool result so the agent fixes them while the file is in view.
    async fn post_edit_note(&self, args: &serde_json::Value) -> Option<String> {
        if !self.policy.profile.guard_active(GUARD_POST_EDIT_CHECKS)
            || !self.policy.cxx_backend_enabled
        {
            return None;
        }
        let raw = args.get("path").and_then(|v| v.as_str())?;
        let full = self.resolve_confined_write_path(raw).ok()?;
        let rel = self.normalize_guard_path(&full, raw);
        if !is_cxx_source_path(&rel) {
            return None;
        }
        let lines = self.diff_tracker.touched_lines().get(&rel)?.clone();
        post_edit_findings(&self.config.project_dir, &rel, lines, raw).await
    }

    fn format_guardrail_rejection(verdict: GuardVerdict) -> ToolExecutionResult {
        let msg = guardrail_rejection_text(&verdict);
        ToolExecutionResult {
            output: msg,
            is_error: true,
            guardrail_verdict: Some(verdict),
            full_output: None,
        }
    }

    fn exec_edit_file(&mut self, args: &serde_json::Value) -> ToolExecutionResult {
        if !self.policy.allow_writes {
            let verdict = GuardVerdict::Block {
                rule: "read_only_permission_mode".into(),
                reason: "edit_file is blocked in ReadOnly permission mode".into(),
            };
            return ToolExecutionResult {
                output: "BLOCKED [read_only_permission_mode]: edit_file is disabled in ReadOnly mode"
                    .into(),
                is_error: true,
                guardrail_verdict: Some(verdict),
                full_output: None,
            };
        }

        let Some(rel) = args.get("path").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing `path`".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        let old_text = args.get("old_text").and_then(|v| v.as_str()).unwrap_or("");
        let new_text = args.get("new_text").and_then(|v| v.as_str()).unwrap_or("");
        let replace_all = args
            .get("replace_all")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if old_text.is_empty() {
            return ToolExecutionResult {
                output: "`old_text` cannot be empty in `edit_file`; use `write_file` to create or overwrite a file.".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }
        if old_text == new_text {
            return ToolExecutionResult {
                output: "No-op edit rejected: `old_text` and `new_text` are identical.".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }

        let full_path = match self.resolve_confined_write_path(rel) {
            Ok(p) => p,
            Err(e) => {
                return ToolExecutionResult {
                    output: format!("Invalid path `{rel}`: {e}"),
                    is_error: true,
                    guardrail_verdict: None,
                    full_output: None,
                };
            }
        };
        let pre = match fs::read_to_string(&full_path) {
            Ok(s) => s,
            Err(e) => {
                return ToolExecutionResult {
                    output: format!("Cannot read `{rel}` before edit: {e}"),
                    is_error: true,
                    guardrail_verdict: None,
                    full_output: None,
                };
            }
        };

        let match_count = pre.matches(old_text).count();
        if match_count == 0 {
            let hint = if pre.replace("\r\n", "\n").contains(&old_text.replace("\r\n", "\n")) {
                " (line-ending CRLF/LF mismatch detected)"
            } else {
                ""
            };
            return ToolExecutionResult {
                output: format!("Target `old_text` not found in `{rel}`{hint}"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }
        if match_count > 1 && !replace_all {
            return ToolExecutionResult {
                output: format!(
                    "Target `old_text` matched {match_count} times in `{rel}`. Provide more surrounding context or set `replace_all: true`."
                ),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }

        let post = if replace_all {
            pre.replace(old_text, new_text)
        } else {
            pre.replacen(old_text, new_text, 1)
        };

        let guard_rel = self.normalize_guard_path(&full_path, rel);
        let verdict = self.run_write_guardrails(&guard_rel, Some(&pre), &post);
        if !verdict.is_allow() {
            return Self::format_guardrail_rejection(verdict);
        }

        if let Err(e) = fs::write(&full_path, &post) {
            return ToolExecutionResult {
                output: format!("Failed to write `{rel}`: {e}"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }
        self.diff_tracker.record_edit(&guard_rel, &pre, &post);

        ToolExecutionResult {
            output: if replace_all && match_count > 1 {
                format!("Successfully updated `{rel}` ({match_count} occurrences replaced).")
            } else {
                format!("Successfully updated `{rel}`.")
            },
            is_error: false,
            guardrail_verdict: Some(GuardVerdict::Allow),
            full_output: None,
        }
    }

    fn exec_write_file(&mut self, args: &serde_json::Value) -> ToolExecutionResult {
        if !self.policy.allow_writes {
            let verdict = GuardVerdict::Block {
                rule: "read_only_permission_mode".into(),
                reason: "write_file is blocked in ReadOnly permission mode".into(),
            };
            return ToolExecutionResult {
                output: "BLOCKED [read_only_permission_mode]: write_file is disabled in ReadOnly mode"
                    .into(),
                is_error: true,
                guardrail_verdict: Some(verdict),
                full_output: None,
            };
        }

        let Some(rel) = args.get("path").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing `path`".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        let Some(content) = args.get("content").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing `content`".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };

        let full_path = match self.resolve_confined_write_path(rel) {
            Ok(p) => p,
            Err(e) => {
                return ToolExecutionResult {
                    output: format!("Invalid path `{rel}`: {e}"),
                    is_error: true,
                    guardrail_verdict: None,
                    full_output: None,
                };
            }
        };

        let existing = if full_path.is_file() {
            match fs::read_to_string(&full_path) {
                Ok(s) => Some(s),
                Err(e) => {
                    return ToolExecutionResult {
                        output: format!("Cannot read existing `{rel}` before overwrite: {e}"),
                        is_error: true,
                        guardrail_verdict: None,
                        full_output: None,
                    };
                }
            }
        } else {
            None
        };

        // Run identical guardrails (`TestsDelegationGuard`, `MovedBlockCheck`, `OrphanedCallerCheck`)
        // on overwrites so `write_file` can never bypass `edit_file` guardrails.
        let guard_rel = self.normalize_guard_path(&full_path, rel);
        let verdict = self.run_write_guardrails(&guard_rel, existing.as_deref(), content);
        if !verdict.is_allow() {
            return Self::format_guardrail_rejection(verdict);
        }

        if let Some(parent) = full_path.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            return ToolExecutionResult {
                output: format!("Failed to create parent directories for `{rel}`: {e}"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }

        if let Err(e) = fs::write(&full_path, content) {
            return ToolExecutionResult {
                output: format!("Failed to write `{rel}`: {e}"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }

        let pre_for_diff = existing.as_deref().unwrap_or("");
        self.diff_tracker
            .record_edit(&guard_rel, pre_for_diff, content);

        let action = if existing.is_some() {
            "overwrote"
        } else {
            "created"
        };
        ToolExecutionResult {
            output: format!("Successfully {action} `{rel}` ({} bytes).", content.len()),
            is_error: false,
            guardrail_verdict: Some(GuardVerdict::Allow),
            full_output: None,
        }
    }

    async fn exec_run_gates(&self, args: &serde_json::Value) -> ToolExecutionResult {
        let backend_choice = args
            .get("backend")
            .and_then(|v| v.as_str())
            .unwrap_or("native-cxx");
        run_gates_result(&self.config, backend_choice, &self.diff_tracker.touched_lines()).await
    }

    async fn exec_refactor_tool(&self, args: &serde_json::Value) -> ToolExecutionResult {
        if !self.policy.allow_writes
            && let Some(cli_binary) = mutating_refactor_tool(args)
        {
            let verdict = GuardVerdict::Block {
                rule: "read_only_permission_mode".into(),
                reason: format!("Mutating refactor tool `{cli_binary}` blocked in ReadOnly mode"),
            };
            return ToolExecutionResult {
                output: refactor_write_refusal(&cli_binary),
                is_error: true,
                guardrail_verdict: Some(verdict),
                full_output: None,
            };
        }
        refactor_tool_result(&self.config.project_dir, args).await
    }

    async fn exec_run_shell(&self, args: &serde_json::Value) -> ToolExecutionResult {
        if !self.policy.allow_writes {
            let verdict = GuardVerdict::Block {
                rule: "read_only_permission_mode".into(),
                reason: "run_shell is blocked in ReadOnly permission mode".into(),
            };
            return ToolExecutionResult {
                output:
                    "BLOCKED [read_only_permission_mode]: run_shell is disabled in ReadOnly mode"
                        .into(),
                is_error: true,
                guardrail_verdict: Some(verdict),
                full_output: None,
            };
        }

        let Some(command) = args.get("command").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing required argument `command`".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };

        if self.policy.profile.guard_active(GUARD_SHELL_WRITES) {
            let verdict = ShellWriteCheck::for_project(&self.config.project_dir).check(command);
            if !verdict.is_allow() {
                return Self::format_guardrail_rejection(verdict);
            }
        }

        if self.config.agent_role == codebox_guardrails::AgentRole::Delegate
            && self.policy.profile.guard_active(GUARD_TESTS_DELEGATION)
            && (command.contains("Tests/") || command.contains("tests/"))
        {
            let verdict = self
                .delegation_guard
                .check(self.config.agent_role, Path::new("Tests/"));
            if !verdict.is_allow() {
                return ToolExecutionResult {
                    output: "BLOCKED [tests_delegation_guard]: delegate shell commands may not target Tests/"
                        .into(),
                    is_error: true,
                    guardrail_verdict: Some(verdict),
                    full_output: None,
                };
            }
        }

        let timeout_secs = args
            .get("timeout_secs")
            .and_then(|v| v.as_u64())
            .unwrap_or(60)
            .clamp(1, 300);

        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(command)
            .current_dir(&self.config.project_dir)
            .env("CODEBOX_PROJECT_DIR", &self.config.project_dir)
            .kill_on_drop(true);
        for secret_var in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "GEMINI_API_KEY",
            "CODEBOX_API_KEY",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_SESSION_TOKEN",
            "GITHUB_TOKEN",
            "GH_TOKEN",
        ] {
            cmd.env_remove(secret_var);
        }

        match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), cmd.output()).await
        {
            Ok(Ok(out)) => {
                let mut combined = String::new();
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                if !stdout.is_empty() {
                    combined.push_str(&stdout);
                }
                if !stderr.is_empty() {
                    if !combined.is_empty() {
                        combined.push('\n');
                    }
                    combined.push_str(&stderr);
                }
                let status_line = format!("exit_code={}", out.status.code().unwrap_or(-1));
                let full_body = if combined.trim().is_empty() {
                    status_line.clone()
                } else {
                    format!("{status_line}\n{}", combined.trim_end())
                };
                // Split Model View (8 KB head+tail so build/test errors at the end survive)
                // from Full Session Record (complete untruncated stdout+stderr for review/training).
                const MAX_MODEL_BYTES: usize = 8 * 1024;
                let (model_body, was_truncated) = head_tail_truncate(&full_body, MAX_MODEL_BYTES);
                ToolExecutionResult {
                    output: model_body,
                    full_output: if was_truncated { Some(full_body) } else { None },
                    is_error: !out.status.success(),
                    guardrail_verdict: Some(GuardVerdict::Allow),
                }
            }
            Ok(Err(e)) => ToolExecutionResult {
                output: format!("Failed to spawn shell command: {e}"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            },
            Err(_) => ToolExecutionResult {
                output: format!(
                    "exit_code=124 (timed out after {timeout_secs}s; process killed — narrow command scope or pass a higher timeout_secs)"
                ),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            },
        }
    }

    fn tool_error(output: String) -> ToolExecutionResult {
        ToolExecutionResult {
            output,
            is_error: true,
            guardrail_verdict: None,
            full_output: None,
        }
    }

    async fn exec_consult_analyst(&mut self, args: &serde_json::Value) -> ToolExecutionResult {
        if !self.policy.subagents_enabled {
            return Self::tool_error("consult_analyst is not available in this run".into());
        }
        let Some(question) = args.get("question").and_then(|v| v.as_str()) else {
            return Self::tool_error("Missing required argument `question`".into());
        };
        let scope: Vec<String> = args
            .get("scope_paths")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let position: PositionSpec = match args
            .get("position")
            .cloned()
            .map(serde_json::from_value)
        {
            Some(Ok(p)) => p,
            Some(Err(e)) => return Self::tool_error(format!("Invalid `position`: {e}")),
            None => return Self::tool_error("Missing required argument `position`".into()),
        };
        if position.evidence.is_empty() {
            return Self::tool_error(
                "Write your own position first, with at least one file:line citation, before consulting the analyst.".into(),
            );
        }
        if let Err(errs) = self
            .position_ledger
            .record_validated(&self.config.project_dir, position)
        {
            let lines: Vec<String> = errs.iter().map(ToString::to_string).collect();
            return Self::tool_error(format!(
                "Your position's citations do not match the files; fix them before consulting:\n{}",
                lines.join("\n")
            ));
        }
        let Some(driver) = self.subagent_driver() else {
            return Self::tool_error("No subagent driver can be built for this provider".into());
        };
        let child = self.child_config(TurnMode::Analysis);
        match run_verified_subagent_handoff(
            driver.as_ref(),
            child,
            question,
            &scope,
            &self.position_ledger,
            2,
        )
        .await
        {
            Ok(spec) => {
                let body = json!({
                    "analyst_hypothesis": spec.hypothesis,
                    "verified_evidence": spec.evidence,
                    "note": "A blind second reader's view; its citations are verified on disk. It is evidence, not your conclusion: decide each point from the facts that hold, and answer any judgement of it you do not adopt."
                });
                ToolExecutionResult {
                    output: serde_json::to_string_pretty(&body).unwrap_or_default(),
                    is_error: false,
                    guardrail_verdict: None,
                    full_output: None,
                }
            }
            Err(e) => Self::tool_error(format!("Analyst run failed: {e:#}")),
        }
    }

    async fn exec_run_inquiry(&self, args: &serde_json::Value) -> ToolExecutionResult {
        if !self.policy.subagents_enabled {
            return Self::tool_error("run_inquiry is not available in this run".into());
        }
        let Some(question) = args.get("question").and_then(|v| v.as_str()) else {
            return Self::tool_error("Missing required argument `question`".into());
        };
        let mut folders: Vec<String> = Vec::new();
        for folder in args
            .get("folders")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|x| x.as_str())
        {
            if !folders.iter().any(|f| f == folder) && folders.len() < MAX_INQUIRY_FOLDERS {
                folders.push(folder.to_string());
            }
        }
        if folders.is_empty() {
            return Self::tool_error("`folders` must name at least one folder".into());
        }
        let mut workers = Vec::new();
        for folder in &folders {
            let Some(driver) = self.subagent_driver() else {
                return Self::tool_error("No subagent driver can be built for this provider".into());
            };
            workers.push(run_inquiry_worker(
                driver,
                self.child_config(TurnMode::Inquiry),
                question.to_string(),
                folder.clone(),
                2,
            ));
        }
        let results = futures::future::join_all(workers).await;
        let mut any_ok = false;
        let report: Vec<serde_json::Value> = folders
            .iter()
            .zip(results)
            .map(|(folder, res)| match res {
                Ok(found) => {
                    any_ok = true;
                    json!({ "folder": folder, "result": found })
                }
                Err(e) => json!({ "folder": folder, "error": format!("{e:#}") }),
            })
            .collect();
        let raw = serde_json::to_string_pretty(&report).unwrap_or_default();
        const MAX_INQUIRY_BYTES: usize = 16 * 1024;
        let (model_body, was_truncated) = head_tail_truncate(&raw, MAX_INQUIRY_BYTES);
        ToolExecutionResult {
            output: model_body,
            full_output: if was_truncated { Some(raw) } else { None },
            is_error: !any_ok,
            guardrail_verdict: None,
        }
    }

    fn exec_verify_claims(&self, args: &serde_json::Value) -> ToolExecutionResult {
        verify_claims_result(&self.config.project_dir, args)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiTurnRunResult {
    pub session_id: String,
    pub engine: String,
    pub turns_executed: usize,
    pub policy: TurnPolicyBridge,
    pub response: String,
    pub project_dir: PathBuf,
    pub total_prompt_tokens: u64,
    pub total_completion_tokens: u64,
    #[serde(default)]
    pub total_cache_read_tokens: u64,
    #[serde(default)]
    pub total_cache_creation_tokens: u64,
    #[serde(default)]
    pub last_prompt_tokens: u64,
    #[serde(default)]
    pub last_completion_tokens: u64,
    pub guardrail_interventions: usize,
    pub touched_files: Vec<String>,
    /// Lines this run added or changed, per file (the Stop gate and the workflow's Verify use it).
    #[serde(default)]
    pub touched_lines: TouchedLinesMap,
    /// Times the Stop gate sent a reply back for fixes.
    #[serde(default)]
    pub stop_holds: usize,
    /// Stop-gate findings still failing when the run ended (also appended to `response`).
    #[serde(default)]
    pub unresolved_stop_findings: Vec<String>,
}

/// Most replies the Stop gate sends back in one run before it releases one with its findings.
pub const MAX_STOP_HOLDS: usize = 2;
const MAX_INQUIRY_FOLDERS: usize = 6;
const MAX_STOP_REPORT_BYTES: usize = 6 * 1024;

/// The failing checks of a gate report, as the agent reads them.
fn failing_checks_text(report: &GateReport) -> String {
    let body: Vec<String> = report
        .checks
        .iter()
        .filter(|c| !c.passed)
        .map(|c| {
            let detail = if c.stdout.trim().is_empty() {
                c.stderr.trim()
            } else {
                c.stdout.trim()
            };
            format!("{}:\n{detail}", c.name)
        })
        .collect();
    head_tail_truncate(&body.join("\n"), MAX_STOP_REPORT_BYTES).0
}

const CITED_EXTENSIONS: &str = "rs|cpp|cc|cxx|c|h|hpp|hh|mm|m|py|ts|tsx|js|jsx|mjs|json|toml|ya?ml|md|txt|html|css|sh|cmake|go|java|kt|swift|rb|lua|sql|proto";

fn citation_pattern() -> &'static regex::Regex {
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        regex::Regex::new(&format!(
            r#"(?:^|[\s(\[`'"])((?:~|/)?(?:[A-Za-z0-9_.@+-]+/)*[A-Za-z0-9_@+-][A-Za-z0-9_.@+-]*\.(?:{CITED_EXTENSIONS})):(\d+)(?:[-–](\d+))?"#
        ))
        .unwrap()
    })
}

/// Every file under `root` whose path ends with `cited`, skipping build output and VCS folders.
fn files_ending_with(root: &Path, cited: &str) -> Vec<PathBuf> {
    const MAX_VISITED: usize = 50_000;
    let suffix = format!("/{}", cited.trim_start_matches("./"));
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_VISITED {
                return found;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                let skipped = name.starts_with('.')
                    || matches!(name.as_str(), "target" | "node_modules" | "build" | "dist")
                    || name.starts_with("cmake-build");
                if !skipped {
                    stack.push(path);
                }
            } else if path.to_string_lossy().ends_with(&suffix) {
                found.push(path);
            }
        }
    }
    found
}

/// The `file:line` citations in a reply that are not on disk, or whose line is past the end of
/// the file. A citation resolves as written (absolute, `~`, or relative to the project, its
/// repository or a repository beside it), else as the end of a real path in the repository.
pub fn reply_path_problems(project_dir: &Path, reply: &str) -> Vec<String> {
    let repo_root = crate::directives::repository_root(project_dir);
    let mut problems = Vec::new();
    let mut seen = HashSet::new();
    for caps in citation_pattern().captures_iter(reply) {
        let cited = caps[1].to_string();
        let Ok(line) = caps[2].parse::<usize>() else {
            continue;
        };
        let last = caps
            .get(3)
            .and_then(|m| m.as_str().parse::<usize>().ok())
            .unwrap_or(line)
            .max(line);
        if !seen.insert(format!("{cited}:{line}")) {
            continue;
        }
        let expanded = expand_user_path(&cited);
        let mut candidates: Vec<PathBuf> = if expanded.is_absolute() {
            vec![expanded]
        } else {
            let mut direct = vec![project_dir.join(&expanded), repo_root.join(&expanded)];
            if let Some(beside) = repo_root.parent() {
                direct.push(beside.join(&expanded));
            }
            direct
        };
        candidates.retain(|p| p.is_file());
        if candidates.is_empty() && !Path::new(&cited).is_absolute() && !cited.starts_with('~') {
            candidates = files_ending_with(&repo_root, &cited);
        }
        if candidates.is_empty() {
            problems.push(format!("`{cited}:{line}` names a file that is not on disk"));
            continue;
        }
        let longest = candidates
            .iter()
            .filter_map(|p| fs::read_to_string(p).ok())
            .map(|text| text.lines().count())
            .max()
            .unwrap_or(0);
        if last > longest || line == 0 {
            let span = if last > line {
                format!("{line}-{last}")
            } else {
                line.to_string()
            };
            problems.push(format!(
                "`{cited}:{span}` is past the end of the file ({longest} lines)"
            ));
        }
    }
    problems
}

/// What the Stop gate finds before a reply is accepted: the C++ gates on the lines this run
/// changed, and the reply's `file:line` citations that are not on disk. A citation already
/// reported in this run is not reported again, so one false report cannot hold twice.
async fn stop_gate_findings(
    executor: &WorkspaceToolExecutor,
    reply: &str,
    reported_citations: &mut HashSet<String>,
) -> Vec<String> {
    stop_findings(
        &executor.policy,
        &executor.config.project_dir,
        executor.diff_tracker.touched_lines(),
        reply,
        reported_citations,
    )
    .await
}

/// The stop findings for a turn under `policy`, from the lines the turn changed and its reply.
pub(crate) async fn stop_findings(
    policy: &TurnPolicyBridge,
    project_dir: &Path,
    touched: TouchedLinesMap,
    reply: &str,
    reported_citations: &mut HashSet<String>,
) -> Vec<String> {
    let mut findings = Vec::new();
    let profile = &policy.profile;

    if profile.guard_active(GUARD_STOP_GATES) && policy.cxx_backend_enabled {
        let touched: TouchedLinesMap = touched
            .into_iter()
            .filter(|(path, _)| is_cxx_source_path(path))
            .collect();
        if !touched.is_empty() {
            match NativeCxxBackend::new(project_dir)
                .verify_build_and_gates(project_dir, &touched)
                .await
            {
                Ok(report) if !report.passed => findings.push(format!(
                    "[STOP_GATE] The C++ checks fail on lines this turn changed. Fix them before finishing:\n{}",
                    failing_checks_text(&report)
                )),
                Ok(_) => {}
                Err(e) => findings.push(format!("[STOP_GATE] The C++ checks could not run: {e}")),
            }
        }
    }

    if profile.guard_active(GUARD_REPLY_PATHS) {
        let fresh: Vec<String> = reply_path_problems(project_dir, reply)
            .into_iter()
            .filter(|p| reported_citations.insert(p.clone()))
            .collect();
        if !fresh.is_empty() {
            findings.push(format!(
                "[REPLY_PATHS] These citations in your reply are not on disk. Check each and send the reply again with only those lines corrected:\n- {}",
                fresh.join("\n- ")
            ));
        }
    }
    findings
}

/// The C++ gates on the lines a turn changed, as the `run_gates` tool reports them.
pub(crate) async fn run_gates_result(config: &HarnessConfig, backend_choice: &str, touched: &TouchedLinesMap) -> ToolExecutionResult {
    let report_res = if backend_choice == "subprocess" {
        SubprocessCodeBoxBackend::new(&config.codebox_dir, &config.project_dir)
            .verify_build_and_gates(&config.project_dir, touched)
            .await
    } else {
        NativeCxxBackend::new(&config.project_dir)
            .verify_build_and_gates(&config.project_dir, touched)
            .await
    };

    const MAX_GATES_BYTES: usize = 12 * 1024;
    match report_res {
        Ok(report) => {
            let raw = serde_json::to_string_pretty(&report).unwrap_or_default();
            let (model_body, was_truncated) = head_tail_truncate(&raw, MAX_GATES_BYTES);
            ToolExecutionResult {
                output: model_body,
                full_output: if was_truncated { Some(raw) } else { None },
                is_error: !report.passed,
                guardrail_verdict: None,
            }
        }
        Err(e) => ToolExecutionResult {
            output: format!("run_gates failed: {e}"),
            is_error: true,
            guardrail_verdict: None,
            full_output: None,
        },
    }
}

/// The `refactor.*` command a `refactor_tool` call names, when it is one that changes files.
pub(crate) fn mutating_refactor_tool(args: &serde_json::Value) -> Option<String> {
    let tool_name = args.get("tool").and_then(|v| v.as_str())?;
    codebox_refactor_tool_catalog()
        .into_iter()
        .find(|t| t.cli_binary == tool_name || t.name == tool_name)
        .filter(|spec| !spec.read_only)
        .map(|spec| spec.cli_binary)
}

/// What the model reads when a turn that may not write calls a `refactor.*` command that changes files.
pub(crate) fn refactor_write_refusal(cli_binary: &str) -> String {
    format!("BLOCKED [read_only_permission_mode]: mutating tool `{cli_binary}` not permitted")
}

/// Runs the `refactor.*` command a `refactor_tool` call names, in the project's directory.
pub(crate) async fn refactor_tool_result(project_dir: &Path, args: &serde_json::Value) -> ToolExecutionResult {
    let failed = |output: String| ToolExecutionResult { output, is_error: true, guardrail_verdict: None, full_output: None };
    let Some(tool_name) = args.get("tool").and_then(|v| v.as_str()) else {
        return failed("Missing `tool` name".into());
    };
    let catalog = codebox_refactor_tool_catalog();
    let Some(spec) = catalog
        .iter()
        .find(|t| t.cli_binary == tool_name || t.name == tool_name)
    else {
        return failed(format!("Unknown refactor tool `{tool_name}`"));
    };

    let cli_args: Vec<String> = args
        .get("args")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default();

    match Command::new(&spec.cli_binary)
        .args(&cli_args)
        .current_dir(project_dir)
        .env("CODEBOX_PROJECT_DIR", project_dir)
        .output()
        .await
    {
        Ok(out) => {
            const MAX_REFACTOR_BYTES: usize = 12 * 1024;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let raw = format!("{stdout}{stderr}").trim().to_string();
            let (model_body, was_truncated) = head_tail_truncate(&raw, MAX_REFACTOR_BYTES);
            ToolExecutionResult {
                output: model_body,
                full_output: if was_truncated { Some(raw) } else { None },
                is_error: !out.status.success(),
                guardrail_verdict: Some(GuardVerdict::Allow),
            }
        }
        Err(e) => failed(format!("Failed to invoke `{}`: {e}", spec.cli_binary)),
    }
}

/// Checks the `file:line` quotes a `verify_claims` call lists against the files on disk.
pub(crate) fn verify_claims_result(project_dir: &Path, args: &serde_json::Value) -> ToolExecutionResult {
    let answered = |output: String, is_error: bool| ToolExecutionResult { output, is_error, guardrail_verdict: None, full_output: None };
    let Some(raw_claims) = args.get("claims") else {
        return answered("Missing required argument `claims` array".into(), true);
    };
    let claims: Vec<ClaimRef> = match serde_json::from_value(raw_claims.clone()) {
        Ok(c) => c,
        Err(e) => return answered(format!("Invalid `claims` payload: {e}"), true),
    };
    match verify_claims_on_disk(project_dir, &claims) {
        Ok(()) => answered(format!("Verified {} claim(s) on disk.", claims.len()), false),
        Err(errs) => {
            let lines: Vec<String> = errs.iter().map(ToString::to_string).collect();
            answered(format!("Claim verification failed:\n{}", lines.join("\n")), true)
        }
    }
}

/// What the model reads when a guardrail turns a call down.
pub(crate) fn guardrail_rejection_text(verdict: &GuardVerdict) -> String {
    match verdict {
        GuardVerdict::Block { rule, reason } => format!("BLOCKED [{rule}]: {reason}"),
        GuardVerdict::RetryWithFeedback {
            rule,
            message,
            suggested_tool,
        } => format!(
            "RETRY_WITH_FEEDBACK [{rule}]: {message} (suggested_tool={})",
            suggested_tool.as_deref().unwrap_or("none")
        ),
        GuardVerdict::Allow => String::new(),
    }
}

/// OrphanedCallerCheck on the C++ definitions an edit of `rel` removes, with their remaining
/// callers found in the syntax tree (the edited file read as the edit leaves it).
pub(crate) fn orphaned_caller_verdict(project_dir: &Path, rel: &Path, pre: &str, post: &str) -> GuardVerdict {
    if !is_cxx_source_path(rel) {
        return GuardVerdict::Allow;
    }
    let (Ok(before), Ok(after)) = (defined_function_names(pre), defined_function_names(post)) else {
        return GuardVerdict::Allow;
    };
    let backend = NativeCxxBackend::new(project_dir);
    let removed_defs: Vec<RemovedDefinition> = before
        .difference(&after)
        .filter_map(|symbol| {
            let bare = symbol.rsplit("::").next().unwrap_or(symbol);
            let callers = backend.call_sites(bare, Some((rel, post)));
            if callers.is_empty() {
                return None;
            }
            let is_virtual = backend.declarations_of(bare).iter().any(|d| {
                d.scope_name.contains("virtual ") || d.scope_name.contains(" override")
            });
            let caller_sites: Vec<String> = callers
                .iter()
                .take(8)
                .map(|c| format!("{}:{}", c.file.display(), c.line))
                .collect();
            Some(RemovedDefinition {
                symbol: symbol.clone(),
                is_virtual,
                caller_count: callers.len(),
                declaring_scopes: caller_sites,
            })
        })
        .collect();
    OrphanedCallerCheck::new().check(&removed_defs)
}

/// The native checks on `lines` of the C++ file `rel`, which this turn changed, as the note a
/// tool result carries; `shown` is the path as the agent wrote it.
pub(crate) async fn post_edit_findings(project_dir: &Path, rel: &Path, lines: Vec<usize>, shown: &str) -> Option<String> {
    let mut single = TouchedLinesMap::new();
    single.insert(rel.to_path_buf(), lines);
    let report = NativeCxxBackend::new(project_dir)
        .verify_build_and_gates(project_dir, &single)
        .await
        .ok()?;
    if report.passed {
        return None;
    }
    Some(format!(
        "\n[POST_EDIT_CHECK] Findings on lines this turn changed in `{shown}` (fix them now; the Stop check runs them again):\n{}",
        failing_checks_text(&report)
    ))
}

/// Builds a fresh driver for a subagent from the provider settings: CLI drivers without shared
/// `--resume` state, or a `rig-core` client. The desktop bridge drives one visible chat and
/// cannot host a second conversation, so it has none.
pub fn build_subagent_driver(provider: &ModelProviderConfig) -> Option<Box<dyn ModelTurnDriver>> {
    if provider.is_cli_driver() {
        return crate::cli_driver::build_cli_driver(provider)
            .ok()
            .map(|d| Box::new(d) as Box<dyn ModelTurnDriver>);
    }
    if provider.is_bridge() || !provider.is_live_configured() {
        return None;
    }
    Some(Box::new(RigCoreDriver::new(provider.clone())))
}

fn subagents_available(config: &HarnessConfig) -> bool {
    config.allow_subagents
        && (config.subagent_factory.is_some()
            || config.provider.is_cli_driver()
            || (config.provider.is_live_configured() && !config.provider.is_bridge()))
}

fn route_instruction(policy: &TurnPolicyBridge) -> Option<&'static str> {
    if !policy.subagents_enabled {
        return None;
    }
    match policy.profile.subagent_route {
        SubagentRoute::IndependentAnalyst | SubagentRoute::SecondOpinionFresh => Some(
            "[ROUTE independent_analyst] This request asks for a conclusion. Form your own position first, with file:line evidence, then call consult_analyst with it: a blind second reader answers the same question without seeing your position. Decide each conclusion yourself, and answer any judgement of the analyst's you do not adopt.",
        ),
        SubagentRoute::InquiryFanOut => Some(
            "[ROUTE inquiry_fan_out] This request collects information. When it spans more than one folder, call run_inquiry with those folders so read-only workers collect in parallel; draw no conclusion the request does not ask for.",
        ),
        SubagentRoute::Direct => None,
    }
}

/// Estimates token count (~4 chars/token) for a conversation history when a driver
/// does not return provider-reported token usage (e.g. desktop bridge or heuristic mode).
pub fn estimate_message_tokens(messages: &[Message]) -> u64 {
    let mut chars: usize = 0;
    for msg in messages {
        match msg {
            Message::System { content } => chars += content.len(),
            Message::User { content } => {
                for item in content {
                    match item {
                        UserContent::Text(t) => chars += t.text.len(),
                        UserContent::ToolResult(tr) => {
                            chars += tr.name.as_str().len();
                            for c in &tr.content {
                                if let ToolResultContent::Text(t) = c {
                                    chars += t.text.len();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Message::Assistant(assistant) => {
                for item in &assistant.content {
                    match item {
                        AssistantContent::Text(t) => chars += t.text.len(),
                        AssistantContent::ToolCall(tc) => {
                            chars += tc.function.name.as_str().len();
                            chars += serde_json::to_string(&tc.function.arguments)
                                .map(|s| s.len())
                                .unwrap_or(0);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    (chars as u64).div_ceil(4)
}

pub async fn run_multi_turn_agent(
    driver: &dyn ModelTurnDriver,
    session_id: &str,
    prompt: &str,
    config: HarnessConfig,
    policy: TurnPolicyBridge,
    trace_out: Option<&Path>,
) -> Result<MultiTurnRunResult> {
    let mut messages = Vec::new();
    run_multi_turn_agent_with_history(
        driver,
        session_id,
        prompt,
        config,
        policy,
        trace_out,
        &mut messages,
    )
    .await
}

/// Providers with server-side KV prefix caching + persistent `--resume` benefit far more
/// from a byte-immutable system prompt & tool catalog than from a smaller Turn-1 Chat stub.
pub(crate) fn preserves_kv_prefix_cache(config: &HarnessConfig) -> bool {
    config.provider.is_claude_cli() || config.provider.provider == "anthropic"
}

/// The loop's system prompt for work in a project. It names the loop's own tools.
pub(crate) const WORKSPACE_PROMPT: &str = "You are codebox-rig, a disciplined software engineering agent. \
     Inspect before acting using the mounted workspace tools (`list_dir`, `find_files`, `read_file`, `search_files`, `change_directory`). \
     When writes are permitted, always use `edit_file` or `write_file` (never `run_shell` sed/redirects) so CodeBox guardrails apply. \
     Keep tool calls minimal and accurate. If a `[SESSION_STATE ...]` line appears in a user message, honor its updated directory, permission mode, and backend.";

pub(crate) fn build_system_prompt(
    config: &HarnessConfig,
    policy: &TurnPolicyBridge,
    has_prior_tool_activity: bool,
) -> String {
    if policy.profile.mode == TurnMode::Chat
        && !has_prior_tool_activity
        && !preserves_kv_prefix_cache(config)
        && config.inquiry_prompt.is_none()
    {
        return "You are codebox-rig, a concise engineering assistant.".to_string();
    }

    if let Some(custom) = match policy.profile.mode {
        TurnMode::Inquiry | TurnMode::Chat => config.inquiry_prompt.as_deref(),
        TurnMode::Analysis | TurnMode::Deep => config.analyst_prompt.as_deref(),
        TurnMode::Code => None,
    } {
        return custom.to_string();
    }

    // Byte-immutable workspace system prompt so `--resume` KV prefix caches never bust
    // when `cwd`, `permission_mode`, or `TurnMode` shifts mid-session.
    WORKSPACE_PROMPT.to_string()
}

/// One turn of the main agent. A project that names a flow for this harness has that flow decide the turn
/// first (`FlowTurn::open`) and stay with it through the loop; any other project runs the loop on the policy
/// it was given.
pub async fn run_multi_turn_agent_with_history(
    driver: &dyn ModelTurnDriver,
    session_id: &str,
    prompt: &str,
    config: HarnessConfig,
    policy: TurnPolicyBridge,
    trace_out: Option<&Path>,
    messages: &mut Vec<Message>,
) -> Result<MultiTurnRunResult> {
    let flow = FlowTurn::open(&config.project_dir, session_id, prompt, messages).await?;
    let policy = match &flow {
        Some(flow) => flow.policy(policy, &config),
        None => policy,
    };
    let plan = TurnPlan { policy, flow };
    run_turn_loop(driver, session_id, prompt, config, plan, trace_out, messages).await
}

/// What a turn runs under: the loop's policy, and the project's flow when it has one.
struct TurnPlan {
    policy: TurnPolicyBridge,
    flow: Option<FlowTurn>,
}

async fn run_turn_loop(
    driver: &dyn ModelTurnDriver,
    session_id: &str,
    prompt: &str,
    config: HarnessConfig,
    plan: TurnPlan,
    trace_out: Option<&Path>,
    messages: &mut Vec<Message>,
) -> Result<MultiTurnRunResult> {
    let TurnPlan { policy, mut flow } = plan;
    let flow_refusal = flow.as_ref().and_then(FlowTurn::refusal);
    let max_turns = match flow_refusal {
        Some(_) => 0,
        None => config.turn_profile_override.max_turns.max(1),
    };
    let context_window =
        crate::context_window_for_model(&config.provider.provider, &config.provider.model);
    let compaction_cfg = crate::compaction::CompactionConfig::for_provider(
        &config.provider.provider,
        &config.provider.model,
    );

    let writer = match trace_out {
        Some(p) => Some(RunTraceWriter::new(p)?),
        None => None,
    };
    let cassette = match &config.cassette_out {
        Some(p) => Some(CassetteEffectLogger::new(p)?),
        None => None,
    };

    let mut policy = policy;
    policy.subagents_enabled = subagents_available(&config);
    let mut full_tool_defs = build_tool_definitions(&policy);
    let flow_tool = flow.as_ref().and_then(FlowTurn::tool_definition);
    full_tool_defs.extend(flow_tool.clone());
    let has_prior_tool_activity = messages.iter().any(|m| match m {
        Message::Assistant(a) => a
            .content
            .iter()
            .any(|c| matches!(c, AssistantContent::ToolCall(_))),
        Message::User { content } => content
            .iter()
            .any(|c| matches!(c, UserContent::ToolResult(_))),
        Message::System { .. } => false,
    });
    let system_prompt = build_system_prompt(&config, &policy, has_prior_tool_activity);
    let use_deferred_chat_stub = policy.profile.mode == TurnMode::Chat
        && !has_prior_tool_activity
        && messages.is_empty()
        && !preserves_kv_prefix_cache(&config);
    let mut active_tool_defs = if use_deferred_chat_stub {
        build_deferred_tool_stub(&full_tool_defs)
    } else {
        full_tool_defs.clone()
    };
    let tool_names: Vec<String> = active_tool_defs.iter().map(|t| t.name.to_string()).collect();

    // The repository's directives, the session state and the route's instruction travel as
    // tagged text items of the user turn, so the system prompt and tool catalog stay
    // byte-identical across turns for KV prefix caching.
    let directives = ProjectDirectives::discover(&config.project_dir);
    let directives_delivered = !directives.is_empty() && !directives.present_in(messages);
    let state_line = session_state_line(
        &config.project_dir,
        policy.permission_mode.as_str(),
        &policy.profile.active_backend,
    );
    let mut prompt_items: Vec<UserContent> = Vec::new();
    if directives_delivered {
        prompt_items.push(UserContent::Text(Text::from(directives.render())));
    }
    if last_session_state(messages).as_deref() != Some(state_line.as_str()) {
        prompt_items.push(UserContent::Text(Text::from(state_line.clone())));
    }
    if let Some(instruction) = route_instruction(&policy) {
        prompt_items.push(UserContent::Text(Text::from(instruction)));
    }
    for directive in flow.iter().flat_map(|flow| flow.context()) {
        prompt_items.push(UserContent::Text(Text::from(directive.clone())));
    }
    prompt_items.push(UserContent::Text(Text::from(prompt.to_string())));

    if let Some(w) = &writer {
        w.append(&RunTraceEvent {
            session_id: session_id.to_string(),
            source: "user".to_string(),
            message: prompt.to_string(),
            tool_calls: vec![],
            observations: vec![],
            usage: None,
            extra: Some(json!({
                "turn_policy": &policy,
                "project_dir": config.project_dir.display().to_string(),
                "provider": &config.provider.provider,
                "model": &config.provider.model,
                "system_prompt": &system_prompt,
                "tools": tool_names,
                "flow": flow.as_ref().map(FlowTurn::trace),
                "directives": {
                    "fingerprint": &directives.fingerprint,
                    "files": directives.files.iter().map(|f| f.path.display().to_string()).collect::<Vec<_>>(),
                    "over_budget": directives.over_budget.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
                    "delivered_this_turn": directives_delivered,
                },
            })),
        })?;
    }
    let mut executor = WorkspaceToolExecutor::new(config, policy.clone());
    if flow_refusal.is_none() {
        messages.push(Message::User {
            content: prompt_items,
        });
    }

    let mut total_prompt = 0u64;
    let mut total_completion = 0u64;
    let mut total_cache_read = 0u64;
    let mut total_cache_creation = 0u64;
    let mut last_prompt = 0u64;
    let mut last_completion = 0u64;
    let mut guardrail_interventions = 0usize;
    let mut final_response = String::new();
    let mut turns_executed = 0usize;
    let mut last_error_signature: Option<String> = None;
    let mut consecutive_identical_errors: usize = 0;
    let mut stop_holds = 0usize;
    let mut unresolved_stop_findings: Vec<String> = Vec::new();
    let mut reported_citations: HashSet<String> = HashSet::new();

    for turn_idx in 0..max_turns {
        turns_executed = turn_idx + 1;

        // Mid-turn safe threshold compaction: preserves `executor.diff_tracker` untouched
        // while preventing long autonomous tool loops from overflowing the model context window.
        let est_now = estimate_message_tokens(messages);
        let observed_ctx = last_prompt.max(est_now);
        let touched_now: Vec<String> = executor
            .diff_tracker
            .touched_lines()
            .keys()
            .map(|p| p.display().to_string())
            .collect();
        let compact_rep = crate::compaction::compact_messages_if_needed(
            messages,
            observed_ctx,
            context_window,
            &touched_now,
            compaction_cfg,
            false,
        );
        if compact_rep.compacted {
            if compact_rep.dropped_messages > 0 {
                ProjectDirectives::discover(&executor.config.project_dir)
                    .restore_after_compaction(messages);
            }
            if let Some(w) = &writer {
                let _ = w.append(&RunTraceEvent {
                    session_id: session_id.to_string(),
                    source: "system".to_string(),
                    message: format!(
                        "Mid-turn compaction: dropped {} messages (~{} -> ~{} tokens, threshold {}).",
                        compact_rep.dropped_messages,
                        compact_rep.pre_tokens,
                        compact_rep.post_tokens,
                        compact_rep.effective_threshold
                    ),
                    tool_calls: vec![],
                    observations: vec![],
                    usage: None,
                    extra: Some(json!({ "compaction": &compact_rep })),
                });
            }
        }

        let deferred_active = active_tool_defs.len() == 1
            && active_tool_defs[0].name.as_str() == "load_tools";
        let t0 = Instant::now();
        let mut turn = driver
            .next_turn(&system_prompt, messages, &active_tool_defs)
            .await
            .with_context(|| format!("model turn {} failed", turn_idx + 1))?;
        let latency_ms = t0.elapsed().as_millis() as u64;

        // Canonicalize tool/parameter aliases (e.g. Claude `Edit`/`Write`/`Bash`/`Grep`) at ingress
        // BEFORE guardrails, `TurnDiffTracker`, `CassetteEffectLogger`, and `RunTraceWriter`.
        turn.tool_calls = turn
            .tool_calls
            .into_iter()
            .map(|tc| canonicalize_tool_call(&tc))
            .collect();

        let token_allocation = compute_token_budget_breakdown(
            &system_prompt,
            messages,
            &active_tool_defs,
            turn.prompt_tokens,
            turn.completion_tokens,
            deferred_active,
        );

        total_prompt += turn.prompt_tokens;
        total_completion += turn.completion_tokens;
        total_cache_read += turn.cache_read_tokens;
        total_cache_creation += turn.cache_creation_tokens;
        last_prompt = turn.prompt_tokens;
        last_completion = turn.completion_tokens;

        if let Some(cas) = &cassette {
            let _ = cas.record(
                session_id,
                "model_turn",
                "rig_core_completion",
                &json!({ "turn": turns_executed, "message_count": messages.len() }),
                &json!({ "text": &turn.text, "tool_calls": &turn.tool_calls }),
                latency_ms,
            );
        }

        if turn.tool_calls.is_empty() {
            final_response = turn.text.clone();
            if !turn.text.is_empty() {
                messages.push(Message::Assistant(AssistantMessage::new(vec![
                    AssistantContent::Text(Text::from(turn.text.clone())),
                ])));
            }
            let mut findings = stop_gate_findings(&executor, &turn.text, &mut reported_citations).await;
            if let Some(flow) = &mut flow {
                findings.extend(flow.turn_end(&turn.text).await?);
            }
            let hold = !findings.is_empty() && stop_holds < MAX_STOP_HOLDS && turn_idx + 1 < max_turns;
            if let Some(w) = &writer {
                w.append(&RunTraceEvent {
                    session_id: session_id.to_string(),
                    source: "agent".to_string(),
                    message: turn.text.clone(),
                    tool_calls: vec![],
                    observations: vec![],
                    usage: Some(TraceUsage {
                        prompt_tokens: turn.prompt_tokens,
                        completion_tokens: turn.completion_tokens,
                        cost_usd: 0.0,
                    }),
                    extra: Some(json!({
                        "token_allocation": &token_allocation,
                        "latency_ms": latency_ms,
                        "stop_gate": {
                            "findings": &findings,
                            "held": hold,
                            "holds_so_far": stop_holds,
                        },
                    })),
                })?;
            }
            if hold {
                stop_holds += 1;
                messages.push(Message::user(findings.join("\n\n")));
                continue;
            }
            unresolved_stop_findings = findings;
            break;
        }

        let mut assistant_blocks = Vec::new();
        if !turn.text.is_empty() {
            assistant_blocks.push(AssistantContent::Text(Text::from(turn.text.clone())));
        }
        for tc in &turn.tool_calls {
            let call_id = CallId::from_wire(tc.id.clone());
            let tool_name = ToolName::new(tc.name.clone())
                .unwrap_or_else(|_| ToolName::new("unknown").unwrap());
            assistant_blocks.push(AssistantContent::ToolCall(ToolCall {
                id: call_id,
                function: ToolFunction::new(tool_name, tc.arguments.clone()),
                native: None,
            }));
        }
        messages.push(Message::Assistant(AssistantMessage::new(assistant_blocks)));

        let mut observations = Vec::new();
        let mut verdicts_json = Vec::new();
        let mut user_tool_results = Vec::new();

        for tc in &turn.tool_calls {
            if tc.name == "load_tools" {
                active_tool_defs = full_tool_defs.clone();
            }
            let t_tool = Instant::now();
            let mut res = match &flow {
                Some(flow) => flow.execute(&mut executor, tc).await?,
                None => executor.execute(tc).await,
            };
            let tool_ms = t_tool.elapsed().as_millis() as u64;

            // A move to another directory can change which tools apply (C++ or not) and which
            // repository directives govern the work, so both are refreshed in this turn.
            if tc.name == "change_directory" && !res.is_error {
                let deferred_now = active_tool_defs.len() == 1
                    && active_tool_defs[0].name.as_str() == "load_tools";
                full_tool_defs = build_tool_definitions(&executor.policy);
                full_tool_defs.extend(flow_tool.clone());
                if !deferred_now {
                    active_tool_defs = full_tool_defs.clone();
                }
                let moved = ProjectDirectives::discover(&executor.config.project_dir);
                if !moved.is_empty() && !moved.present_in(messages) {
                    res.output.push_str("\n\n");
                    res.output.push_str(&moved.render());
                }
            }

            // Warn-first stuck-loop diagnostic (Li et al., 2026): never hard-abort on a
            // malformed retry so strong models can self-repair; inject a nudge on the 3rd
            // consecutive identical failing call.
            if res.is_error {
                let sig = format!("{}:{}", tc.name, tc.arguments);
                if last_error_signature.as_deref() == Some(sig.as_str()) {
                    consecutive_identical_errors += 1;
                } else {
                    last_error_signature = Some(sig);
                    consecutive_identical_errors = 1;
                }
                if consecutive_identical_errors >= 3 {
                    res.output.push_str(&format!(
                        "\n[HARNESS_DIAGNOSTIC] Identical failing call repeated {consecutive_identical_errors} times. Do not repeat the exact same arguments; re-read the file or error and adjust strategy."
                    ));
                }
            } else {
                last_error_signature = None;
                consecutive_identical_errors = 0;
            }

            if let Some(v) = &res.guardrail_verdict
                && !v.is_allow()
            {
                guardrail_interventions += 1;
            }
            if let Some(v) = &res.guardrail_verdict {
                verdicts_json.push(json!({ "call_id": &tc.id, "verdict": v }));
            }

            if let Some(cas) = &cassette {
                let _ = cas.record(
                    session_id,
                    "tool_call",
                    &tc.name,
                    &tc.arguments,
                    &json!({
                        "output": &res.output,
                        "full_output": &res.full_output,
                        "is_error": res.is_error
                    }),
                    tool_ms,
                );
            }

            observations.push(TraceObservation {
                call_id: tc.id.clone(),
                content: res.output.clone(),
                full_content: res.full_output.clone(),
            });

            let call_id = CallId::from_wire(tc.id.clone());
            let tool_name = ToolName::new(tc.name.clone())
                .unwrap_or_else(|_| ToolName::new("unknown").unwrap());
            user_tool_results.push(UserContent::ToolResult(ToolResult {
                call: call_id,
                name: tool_name,
                content: vec![ToolResultContent::Text(Text::from(res.output))],
                is_error: res.is_error,
            }));
        }

        messages.push(Message::User {
            content: user_tool_results,
        });

        if let Some(w) = &writer {
            let mut extra_obj = serde_json::Map::new();
            extra_obj.insert(
                "token_allocation".to_string(),
                serde_json::to_value(&token_allocation).unwrap_or_default(),
            );
            extra_obj.insert("latency_ms".to_string(), json!(latency_ms));
            if !verdicts_json.is_empty() {
                extra_obj.insert("guardrail_verdicts".to_string(), json!(verdicts_json));
            }
            w.append(&RunTraceEvent {
                session_id: session_id.to_string(),
                source: "agent".to_string(),
                message: turn.text.clone(),
                tool_calls: turn.tool_calls.clone(),
                observations,
                usage: Some(TraceUsage {
                    prompt_tokens: turn.prompt_tokens,
                    completion_tokens: turn.completion_tokens,
                    cost_usd: 0.0,
                }),
                extra: Some(serde_json::Value::Object(extra_obj)),
            })?;
        }

        final_response = turn.text;
    }

    let touched_lines = executor.diff_tracker.touched_lines();
    let touched_files: Vec<String> = touched_lines
        .keys()
        .map(|p| p.display().to_string())
        .collect();
    if !unresolved_stop_findings.is_empty() {
        final_response.push_str(&format!(
            "\n\n[codebox] Stop checks still failing after {stop_holds} hold(s):\n{}",
            unresolved_stop_findings.join("\n\n")
        ));
    } else if stop_holds > 0 {
        final_response.push_str(&format!(
            "\n\n[codebox] Stop checks passed after {stop_holds} hold(s)."
        ));
    }

    if let Some(reason) = flow_refusal {
        final_response = format!("[codebox] The project's flow did not start this turn: {reason}");
    }
    if let Some(flow) = &flow {
        final_response.push_str(&flow.report_suffix());
    }

    Ok(MultiTurnRunResult {
        session_id: session_id.to_string(),
        engine: "rust".to_string(),
        turns_executed,
        policy: executor.policy,
        response: final_response,
        project_dir: executor.config.project_dir,
        total_prompt_tokens: total_prompt,
        total_completion_tokens: total_completion,
        total_cache_read_tokens: total_cache_read,
        total_cache_creation_tokens: total_cache_creation,
        last_prompt_tokens: last_prompt,
        last_completion_tokens: last_completion,
        guardrail_interventions,
        touched_files,
        touched_lines,
        stop_holds,
        unresolved_stop_findings,
    })
}

/// One subagent conversation step: the full tool loop under the child's read-only policy, boxed
/// as a `Send` future because a subagent's loop is itself reached from a tool call of the loop.
fn run_child_loop<'a>(
    driver: &'a dyn ModelTurnDriver,
    session_id: &'a str,
    prompt: String,
    config: HarnessConfig,
    messages: &'a mut Vec<Message>,
) -> Pin<Box<dyn Future<Output = Result<MultiTurnRunResult>> + Send + 'a>> {
    Box::pin(async move {
        let backend = if detect_cxx_workspace(&config.project_dir) {
            "cxx"
        } else {
            "general"
        };
        let profile = config
            .turn_profile_override
            .apply_to(TurnProfile::for_mode(PermissionMode::ReadOnly, backend));
        let policy = TurnPolicyBridge::from_profile_for_project(profile, &config.project_dir);
        let plan = TurnPlan { policy, flow: None };
        run_turn_loop(driver, session_id, &prompt, config, plan, None, messages).await
    })
}

fn json_object_in(text: &str) -> &str {
    let stripped = crate::cli_driver::strip_markdown_json_fence(text.trim());
    match (stripped.find('{'), stripped.rfind('}')) {
        (Some(start), Some(end)) if end > start => &stripped[start..=end],
        _ => stripped,
    }
}

/// Runs a read-only subagent until its final reply parses as `T` and every claim in it matches
/// the file on disk, sending the parse error or the mismatches back for a corrected reply.
async fn run_verified_child<T, F>(
    driver: &dyn ModelTurnDriver,
    session_id: &str,
    config: HarnessConfig,
    task_prompt: String,
    max_retries: usize,
    claims_of: F,
) -> Result<T>
where
    T: serde::de::DeserializeOwned,
    F: Fn(&T) -> Vec<ClaimRef>,
{
    let repo_root = config.project_dir.clone();
    let mut messages: Vec<Message> = Vec::new();
    let mut prompt = task_prompt;
    for attempt in 0..=max_retries {
        let run = run_child_loop(driver, session_id, prompt, config.clone(), &mut messages).await?;
        let feedback = match serde_json::from_str::<T>(json_object_in(&run.response)) {
            Ok(parsed) => match verify_claims_on_disk(&repo_root, &claims_of(&parsed)) {
                Ok(()) => return Ok(parsed),
                Err(errs) => {
                    let lines: Vec<String> = errs.iter().map(ToString::to_string).collect();
                    format!(
                        "Quote verification failed on disk:\n{}\nRe-read those lines and reply with ONLY the corrected JSON object.",
                        lines.join("\n")
                    )
                }
            },
            Err(e) => format!("Your reply was not the JSON object asked for ({e}). Reply with ONLY that JSON object."),
        };
        if attempt == max_retries {
            return Err(anyhow!(
                "subagent reply failed verification after {max_retries} retries: {feedback}"
            ));
        }
        prompt = feedback;
    }
    unreachable!()
}

/// Blind analyst handoff: the analyst sees only the neutral question and scope (the ledger's
/// positions are withheld), investigates with read-only tools, and its answer is returned only
/// once every quote it cites is verified on disk.
pub async fn run_verified_subagent_handoff(
    driver: &dyn ModelTurnDriver,
    child_config: HarnessConfig,
    neutral_question: &str,
    scope_paths: &[String],
    ledger: &BlindPositionLedger,
    max_retries: usize,
) -> Result<PositionSpec> {
    let prompt = format!(
        "{}\n\nInvestigate with the read-only tools. When done, reply with ONLY a JSON object: \
         {{\"hypothesis\": \"...\", \"evidence\": [{{\"file\": \"path relative to the project\", \"line\": 1, \"quote\": \"exact text copied from that line\"}}]}}. \
         Every quote is checked against the file on disk.",
        ledger.build_blind_analyst_prompt(neutral_question, scope_paths)
    );
    run_verified_child(
        driver,
        "subagent-analyst",
        child_config,
        prompt,
        max_retries,
        |spec: &PositionSpec| spec.evidence.clone(),
    )
    .await
}

/// One collection-only inquiry worker over one folder, owning its driver so several run at once.
fn run_inquiry_worker(
    driver: Box<dyn ModelTurnDriver>,
    child_config: HarnessConfig,
    question: String,
    folder: String,
    max_retries: usize,
) -> Pin<Box<dyn Future<Output = Result<InquiryResult>> + Send>> {
    Box::pin(async move {
        let prompt = format!(
            "Inquiry (collection only)\n\nQuestion: {question}\nFolder: {folder}\n\n\
             Collect every item in this folder that meets the question's criteria, using the read-only tools. \
             Draw no conclusion. When done, reply with ONLY a JSON object: \
             {{\"claims\": [{{\"file\": \"path relative to the project\", \"line\": 1, \"quote\": \"exact text of that line\"}}], \
             \"near_misses\": [\"items that almost met the criteria, and why not\"], \
             \"blind_spots\": [\"what this search could not see\"], \
             \"commands_run\": [\"tools and patterns used\"]}}. Every quote is checked against the file on disk."
        );
        run_verified_child(
            driver.as_ref(),
            "subagent-inquiry",
            child_config,
            prompt,
            max_retries,
            |found: &InquiryResult| found.claims.clone(),
        )
        .await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebox_guardrails::AgentRole;
    use codebox_runtime::{PermissionMode, TurnProfile};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn foundation_tools_always_mounted_and_readonly_omits_write_and_non_cxx_tools() {
        let ro_general = TurnPolicyBridge::from_profile(TurnProfile::for_mode(
            PermissionMode::ReadOnly,
            "general",
        ));
        let names: Vec<String> = build_tool_definitions(&ro_general)
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        assert!(names.contains(&"list_dir".to_string()));
        assert!(names.contains(&"find_files".to_string()));
        assert!(names.contains(&"read_file".to_string()));
        assert!(names.contains(&"search_files".to_string()));
        assert!(names.contains(&"change_directory".to_string()));
        assert!(!names.contains(&"edit_file".to_string()));
        assert!(!names.contains(&"run_shell".to_string()));
        assert!(!names.contains(&"run_gates".to_string()));
        assert!(!names.contains(&"refactor_tool".to_string()));

        let rw_cxx = TurnPolicyBridge::from_profile(TurnProfile::for_mode(
            PermissionMode::WorkspaceWrite,
            "cxx",
        ));
        let cxx_names: Vec<String> = build_tool_definitions(&rw_cxx)
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        assert!(cxx_names.contains(&"edit_file".to_string()));
        assert!(cxx_names.contains(&"run_shell".to_string()));
        assert!(cxx_names.contains(&"run_gates".to_string()));
        assert!(cxx_names.contains(&"refactor_tool".to_string()));
    }

    #[tokio::test]
    async fn readonly_session_navigates_finds_files_and_changes_directory() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("codebox_nav_{stamp}"));
        let dir_a = root.join("alpha");
        let dir_b = root.join("beta");
        fs::create_dir_all(dir_a.join("nested")).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        fs::write(dir_a.join("nested/budget_2026.txt"), "reserve=12400\n").unwrap();
        fs::write(dir_b.join("beacon.txt"), "NEBULA-99\n").unwrap();

        let driver = ScriptedDriver::new(vec![
            ModelTurnResponse {
                text: "Locating budget file and moving to beta.".into(),
                tool_calls: vec![
                    TraceToolCall {
                        id: "c1".into(),
                        name: "find_files".into(),
                        arguments: json!({ "pattern": "*budget*" }),
                    },
                    TraceToolCall {
                        id: "c2".into(),
                        name: "change_directory".into(),
                        arguments: json!({ "path": dir_b.display().to_string() }),
                    },
                ],
                prompt_tokens: 120,
                completion_tokens: 30,
                ..Default::default()
            },
            ModelTurnResponse {
                text: "Reading beacon in new directory.".into(),
                tool_calls: vec![TraceToolCall {
                    id: "c3".into(),
                    name: "read_file".into(),
                    arguments: json!({ "path": "beacon.txt" }),
                }],
                prompt_tokens: 180,
                completion_tokens: 20,
                ..Default::default()
            },
            ModelTurnResponse {
                text: "Found budget_2026.txt and beacon NEBULA-99.".into(),
                tool_calls: vec![],
                prompt_tokens: 210,
                completion_tokens: 15,
                ..Default::default()
            },
        ]);

        let cfg = HarnessConfig::for_project(&dir_a);
        let policy = TurnPolicyBridge::from_profile_for_project(
            TurnProfile::for_mode(PermissionMode::ReadOnly, "general"),
            &dir_a,
        );
        let res = run_multi_turn_agent(&driver, "sess-nav", "check files", cfg, policy, None)
            .await
            .unwrap();

        assert_eq!(res.turns_executed, 3);
        assert_eq!(
            fs::canonicalize(&res.project_dir).unwrap(),
            fs::canonicalize(&dir_b).unwrap()
        );
        assert!(res.touched_files.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn multi_turn_loop_recovers_from_moved_block_and_emits_jsonl_trace() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_loop_moved_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        let src_file = dir.join("Source/Engine.cpp");
        let original = "void Engine::run() {\n    auto a = f1();\n    auto b = f2(a);\n    auto c = f3(b);\n    auto d = f4(c);\n    commit(d);\n}\n";
        fs::write(&src_file, original).unwrap();
        let trace_path = dir.join("run_trace.jsonl");
        let cassette_path = dir.join("cassette.jsonl");

        let driver = ScriptedDriver::new(vec![
            ModelTurnResponse {
                text: "Extracting helper manually.".into(),
                tool_calls: vec![TraceToolCall {
                    id: "c1".into(),
                    name: "edit_file".into(),
                    arguments: json!({
                        "path": "Source/Engine.cpp",
                        "old_text": original,
                        "new_text": "void Engine::run() {\n    helper();\n}\nvoid Engine::helper() {\n    auto a = f1();\n    auto b = f2(a);\n    auto c = f3(b);\n    auto d = f4(c);\n    commit(d);\n}\n"
                    }),
                }],
                prompt_tokens: 100,
                completion_tokens: 40,
                ..Default::default()
            },
            ModelTurnResponse {
                text: "Guardrail flagged moved block; applying minimal clean fix instead.".into(),
                tool_calls: vec![TraceToolCall {
                    id: "c2".into(),
                    name: "edit_file".into(),
                    arguments: json!({
                        "path": "Source/Engine.cpp",
                        "old_text": "    commit(d);",
                        "new_text": "    commit_safe(d);"
                    }),
                }],
                prompt_tokens: 150,
                completion_tokens: 35,
                ..Default::default()
            },
            ModelTurnResponse {
                text: "Completed minimal fix cleanly.".into(),
                tool_calls: vec![],
                prompt_tokens: 180,
                completion_tokens: 20,
                ..Default::default()
            },
        ]);

        let mut cfg = HarnessConfig::for_project(&dir);
        cfg.cassette_out = Some(cassette_path.clone());
        let policy = TurnPolicyBridge::from_profile(TurnProfile::for_mode(
            PermissionMode::WorkspaceWrite,
            "cxx",
        ));

        let res = run_multi_turn_agent(
            &driver,
            "sess-moved-1",
            "implement safe commit in Engine.cpp",
            cfg,
            policy,
            Some(&trace_path),
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 3);
        assert_eq!(res.guardrail_interventions, 1);
        assert_eq!(res.touched_files, vec!["Source/Engine.cpp"]);
        assert!(fs::read_to_string(&src_file)
            .unwrap()
            .contains("commit_safe(d)"));

        let trace_lines: Vec<String> = fs::read_to_string(&trace_path)
            .unwrap()
            .lines()
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(trace_lines.len(), 4);
        assert!(trace_lines[1].contains("RETRY_WITH_FEEDBACK"));
        assert!(cassette_path.is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn multi_turn_loop_blocks_delegate_from_editing_tests_directory() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_loop_deleg_{stamp}"));
        fs::create_dir_all(dir.join("Tests")).unwrap();
        let test_file = dir.join("Tests/Unit.cpp");
        fs::write(&test_file, "TEST_CASE(\"ok\") { REQUIRE(1 == 1); }\n").unwrap();

        let driver = ScriptedDriver::new(vec![
            ModelTurnResponse {
                text: "Weakening test.".into(),
                tool_calls: vec![TraceToolCall {
                    id: "c1".into(),
                    name: "edit_file".into(),
                    arguments: json!({
                        "path": "Tests/Unit.cpp",
                        "old_text": "REQUIRE(1 == 1);",
                        "new_text": "REQUIRE(true);"
                    }),
                }],
                prompt_tokens: 50,
                completion_tokens: 20,
                ..Default::default()
            },
            ModelTurnResponse {
                text: "Blocked from modifying Tests/.".into(),
                tool_calls: vec![],
                prompt_tokens: 60,
                completion_tokens: 15,
                ..Default::default()
            },
        ]);

        let mut cfg = HarnessConfig::for_project(&dir);
        cfg.agent_role = AgentRole::Delegate;
        let policy = TurnPolicyBridge::from_profile(TurnProfile::for_mode(
            PermissionMode::WorkspaceWrite,
            "cxx",
        ));

        let res = run_multi_turn_agent(
            &driver,
            "sess-deleg",
            "fix failing check",
            cfg,
            policy,
            None,
        )
        .await
        .unwrap();

        assert_eq!(res.guardrail_interventions, 1);
        assert!(res.touched_files.is_empty());
        assert!(fs::read_to_string(&test_file)
            .unwrap()
            .contains("REQUIRE(1 == 1);"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn verified_subagent_handoff_retries_on_bad_quote_and_returns_verified_answer() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_handoff_{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("Node.cpp"), "int first = 1;\nint second = 2;\n").unwrap();

        let driver = ScriptedDriver::new(vec![
            ModelTurnResponse {
                text: json!({
                    "hypothesis": "second is unused",
                    "evidence": [{"file": "Node.cpp", "line": 2, "quote": "int wrong = 9;"}]
                })
                .to_string(),
                tool_calls: vec![],
                prompt_tokens: 30,
                completion_tokens: 20,
                ..Default::default()
            },
            ModelTurnResponse {
                text: json!({
                    "hypothesis": "second is initialized to 2",
                    "evidence": [{"file": "Node.cpp", "line": 2, "quote": "int second = 2;"}]
                })
                .to_string(),
                tool_calls: vec![],
                prompt_tokens: 40,
                completion_tokens: 20,
                ..Default::default()
            },
        ]);

        let ledger = BlindPositionLedger::new();
        let spec = run_verified_subagent_handoff(
            &driver,
            HarnessConfig::for_project(&dir),
            "Inspect Node.cpp",
            &["Node.cpp".into()],
            &ledger,
            2,
        )
        .await
        .unwrap();

        assert_eq!(spec.hypothesis, "second is initialized to 2");
        assert!(
            ledger.positions().is_empty(),
            "the ledger holds only the orchestrator's withheld positions"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn chat_mode_uses_deferred_load_tools_stub_and_expands_on_demand() {
        struct RecordingDriver {
            seen_tool_counts: std::sync::Mutex<Vec<usize>>,
            seen_system_prompts: std::sync::Mutex<Vec<String>>,
            inner: ScriptedDriver,
        }

        #[async_trait]
        impl ModelTurnDriver for RecordingDriver {
            async fn next_turn(
                &self,
                system_prompt: &str,
                messages: &[Message],
                tools: &[ToolDefinition],
            ) -> Result<ModelTurnResponse> {
                self.seen_tool_counts.lock().unwrap().push(tools.len());
                self.seen_system_prompts
                    .lock()
                    .unwrap()
                    .push(system_prompt.to_string());
                self.inner.next_turn(system_prompt, messages, tools).await
            }
        }

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_deferred_chat_{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("CMakeLists.txt"), "project(Demo)\n").unwrap();

        let driver = RecordingDriver {
            seen_tool_counts: std::sync::Mutex::new(Vec::new()),
            seen_system_prompts: std::sync::Mutex::new(Vec::new()),
            inner: ScriptedDriver::new(vec![
                ModelTurnResponse {
                    text: "Loading workspace tools.".into(),
                    tool_calls: vec![TraceToolCall {
                        id: "c1".into(),
                        name: "load_tools".into(),
                        arguments: json!({}),
                    }],
                    prompt_tokens: 95,
                    completion_tokens: 15,
                    ..Default::default()
                },
                ModelTurnResponse {
                    text: "Tools loaded and ready.".into(),
                    tool_calls: vec![],
                    prompt_tokens: 420,
                    completion_tokens: 10,
                    ..Default::default()
                },
            ]),
        };

        let cfg = HarnessConfig::for_project(&dir);
        let mut profile = TurnProfile::classify_heuristic("hello", "cxx");
        profile.permission_mode = PermissionMode::WorkspaceWrite;
        let policy = TurnPolicyBridge::from_profile(profile);

        let res = run_multi_turn_agent(&driver, "sess-chat-deferred", "hello", cfg, policy, None)
            .await
            .unwrap();

        assert_eq!(res.turns_executed, 2);
        let counts = driver.seen_tool_counts.lock().unwrap().clone();
        // Turn 1 sees ONLY the single `load_tools` stub; Turn 2 sees all 11 expanded tools (incl. verify_claims + write_file).
        assert_eq!(counts, vec![1, 11]);
        let sys_prompts = driver.seen_system_prompts.lock().unwrap().clone();
        assert!(
            sys_prompts[0].len() < 200,
            "expected compact chat system prompt < 200 chars, got {}",
            sys_prompts[0].len()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn canonicalize_tool_call_maps_claude_code_names_and_param_aliases() {
        let read_call = canonicalize_tool_call(&TraceToolCall {
            id: "1".into(),
            name: "Read".into(),
            arguments: json!({"file_path": "src/main.rs", "offset": 10, "limit": 20}),
        });
        assert_eq!(read_call.name, "read_file");
        assert_eq!(read_call.arguments["path"], "src/main.rs");
        assert_eq!(read_call.arguments["start_line"], 10);
        assert_eq!(read_call.arguments["end_line"], 29);

        let edit_call = canonicalize_tool_call(&TraceToolCall {
            id: "2".into(),
            name: "Edit".into(),
            arguments: json!({
                "file_path": "src/main.rs",
                "old_string": "a",
                "new_string": "b",
                "replace_all": true
            }),
        });
        assert_eq!(edit_call.name, "edit_file");
        assert_eq!(edit_call.arguments["path"], "src/main.rs");
        assert_eq!(edit_call.arguments["old_text"], "a");
        assert_eq!(edit_call.arguments["new_text"], "b");
        assert_eq!(edit_call.arguments["replace_all"], true);

        let write_call = canonicalize_tool_call(&TraceToolCall {
            id: "3".into(),
            name: "Write".into(),
            arguments: json!({"file_path": "new.rs", "content": "fn main() {}\n"}),
        });
        assert_eq!(write_call.name, "write_file");
        assert_eq!(write_call.arguments["path"], "new.rs");

        let grep_call = canonicalize_tool_call(&TraceToolCall {
            id: "4".into(),
            name: "Grep".into(),
            arguments: json!({"pattern": "foo", "head_limit": 10, "-C": 2}),
        });
        assert_eq!(grep_call.name, "search_files");
        assert_eq!(grep_call.arguments["max_results"], 10);
        assert_eq!(grep_call.arguments["context"], 2);

        let glob_call = canonicalize_tool_call(&TraceToolCall {
            id: "5".into(),
            name: "Glob".into(),
            arguments: json!({"pattern": "src/**/*.rs"}),
        });
        assert_eq!(glob_call.name, "find_files");

        let bash_call = canonicalize_tool_call(&TraceToolCall {
            id: "6".into(),
            name: "Bash".into(),
            arguments: json!({"command": "git status"}),
        });
        assert_eq!(bash_call.name, "run_shell");
    }

    #[tokio::test]
    async fn write_file_and_edit_file_enforce_uniqueness_path_confinement_and_guardrails() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_write_edit_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();

        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::for_mode(
            PermissionMode::WorkspaceWrite,
            "cxx",
        ));
        let mut exec = WorkspaceToolExecutor::new(cfg, policy);

        // 1. Create new file via Claude `Write` alias
        let create_res = exec
            .execute(&TraceToolCall {
                id: "w1".into(),
                name: "Write".into(),
                arguments: json!({
                    "file_path": "Source/Demo.cpp",
                    "content": "int x = 1;\nint y = 1;\n"
                }),
            })
            .await;
        assert!(!create_res.is_error, "{}", create_res.output);
        assert!(dir.join("Source/Demo.cpp").is_file());

        // 2. Reject path traversal escape on `write_file`
        let escape_res = exec
            .execute(&TraceToolCall {
                id: "w2".into(),
                name: "write_file".into(),
                arguments: json!({
                    "path": "../outside.txt",
                    "content": "nope"
                }),
            })
            .await;
        assert!(escape_res.is_error);
        assert!(escape_res.output.contains("Path traversal"));

        // 3. Ambiguous `Edit` without `replace_all: true` is rejected
        let ambig_res = exec
            .execute(&TraceToolCall {
                id: "e1".into(),
                name: "Edit".into(),
                arguments: json!({
                    "file_path": "Source/Demo.cpp",
                    "old_string": "= 1;",
                    "new_string": "= 2;"
                }),
            })
            .await;
        assert!(ambig_res.is_error);
        assert!(ambig_res.output.contains("matched 2 times"));

        // 4. `Edit` with `replace_all: true` succeeds
        let all_res = exec
            .execute(&TraceToolCall {
                id: "e2".into(),
                name: "Edit".into(),
                arguments: json!({
                    "file_path": "Source/Demo.cpp",
                    "old_string": "= 1;",
                    "new_string": "= 2;",
                    "replace_all": true
                }),
            })
            .await;
        assert!(!all_res.is_error, "{}", all_res.output);
        assert_eq!(
            fs::read_to_string(dir.join("Source/Demo.cpp")).unwrap(),
            "int x = 2;\nint y = 2;\n"
        );

        // 5. `Grep` alias with `output_mode: "files_with_matches"` and `--` flag-injection safety
        let grep_res = exec
            .execute(&TraceToolCall {
                id: "g1".into(),
                name: "Grep".into(),
                arguments: json!({
                    "pattern": "= 2;",
                    "output_mode": "files_with_matches"
                }),
            })
            .await;
        assert!(!grep_res.is_error, "{}", grep_res.output);
        assert!(grep_res.output.contains("Source/Demo.cpp"));

        // 6. `Glob` alias with recursive `**` pattern
        let glob_res = exec
            .execute(&TraceToolCall {
                id: "gl1".into(),
                name: "Glob".into(),
                arguments: json!({ "pattern": "**/*.cpp" }),
            })
            .await;
        assert!(!glob_res.is_error, "{}", glob_res.output);
        assert!(glob_res.output.contains("Source/Demo.cpp"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspace_system_prompt_is_byte_immutable_across_dir_and_mode_changes() {
        let dir_a = PathBuf::from("/tmp/proj_a");
        let dir_b = PathBuf::from("/tmp/proj_b");
        let cfg_a = HarnessConfig::for_project(&dir_a);
        let cfg_b = HarnessConfig::for_project(&dir_b);

        let pol_inq = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "where is processBlock",
            "cxx",
        ));
        let pol_code = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "implement commit_safe in Source/Engine.cpp",
            "cxx",
        ));

        let p1 = build_system_prompt(&cfg_a, &pol_inq, false);
        let p2 = build_system_prompt(&cfg_b, &pol_code, true);
        assert_eq!(p1, p2);
    }

    #[tokio::test]
    async fn verify_claims_mounted_on_analysis_route_and_validates_disk_quotes() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_verify_claims_{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("lib.rs"), "pub fn alpha() {}\npub fn beta() {}\n").unwrap();

        let audit_policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "audit lib.rs for bugs",
            "general",
        ));
        let names: Vec<String> = build_tool_definitions(&audit_policy)
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        assert!(names.contains(&"verify_claims".to_string()));
        assert!(!names.contains(&"edit_file".to_string()));

        let cfg = HarnessConfig::for_project(&dir);
        let mut exec = WorkspaceToolExecutor::new(cfg, audit_policy);
        let ok = exec
            .execute(&TraceToolCall {
                id: "v1".into(),
                name: "verify_claims".into(),
                arguments: json!({
                    "claims": [{"file": "lib.rs", "line": 2, "quote": "pub fn beta() {}"}]
                }),
            })
            .await;
        assert!(!ok.is_error, "{}", ok.output);

        let bad = exec
            .execute(&TraceToolCall {
                id: "v2".into(),
                name: "verify_claims".into(),
                arguments: json!({
                    "claims": [{"file": "lib.rs", "line": 2, "quote": "pub fn gamma() {}"}]
                }),
            })
            .await;
        assert!(bad.is_error);
        assert!(bad.output.contains("Claim verification failed"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn warn_first_stuck_loop_nudges_on_third_identical_failure_without_aborting() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_stuck_nudge_{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        let trace_path = dir.join("trace.jsonl");

        let bad_call = TraceToolCall {
            id: "c1".into(),
            name: "read_file".into(),
            arguments: json!({"path": "missing.txt"}),
        };
        let driver = ScriptedDriver::new(vec![
            ModelTurnResponse {
                text: "Try 1".into(),
                tool_calls: vec![bad_call.clone()],
                prompt_tokens: 10,
                completion_tokens: 5,
                ..Default::default()
            },
            ModelTurnResponse {
                text: "Try 2".into(),
                tool_calls: vec![TraceToolCall {
                    id: "c2".into(),
                    ..bad_call.clone()
                }],
                prompt_tokens: 10,
                completion_tokens: 5,
                ..Default::default()
            },
            ModelTurnResponse {
                text: "Try 3".into(),
                tool_calls: vec![TraceToolCall {
                    id: "c3".into(),
                    ..bad_call
                }],
                prompt_tokens: 10,
                completion_tokens: 5,
                ..Default::default()
            },
            ModelTurnResponse {
                text: "Recovered after diagnostic.".into(),
                tool_calls: vec![],
                prompt_tokens: 10,
                completion_tokens: 5,
                ..Default::default()
            },
        ]);

        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::for_mode(
            PermissionMode::ReadOnly,
            "general",
        ));
        let res = run_multi_turn_agent(&driver, "sess-nudge", "check missing.txt", cfg, policy, Some(&trace_path))
            .await
            .unwrap();

        assert_eq!(res.turns_executed, 4);
        assert_eq!(res.response, "Recovered after diagnostic.");
        let trace = fs::read_to_string(&trace_path).unwrap();
        let diag_count = trace.matches("[HARNESS_DIAGNOSTIC]").count();
        assert_eq!(diag_count, 1, "expected diagnostic nudge only on 3rd identical failure");

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn run_shell_scrubs_secret_env_vars_from_child_process() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_shell_scrub_{stamp}"));
        fs::create_dir_all(&dir).unwrap();

        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::for_mode(
            PermissionMode::WorkspaceWrite,
            "general",
        ));
        let mut exec = WorkspaceToolExecutor::new(cfg, policy);
        let res = exec
            .execute(&TraceToolCall {
                id: "s1".into(),
                name: "run_shell".into(),
                arguments: json!({
                    "command": "printf 'k=%s' \"${OPENAI_API_KEY:-EMPTY}\""
                }),
            })
            .await;
        assert!(!res.is_error, "{}", res.output);
        assert!(res.output.contains("k=EMPTY"), "unexpected output: {}", res.output);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn claude_cli_keeps_system_prompt_and_tool_catalog_immutable_across_routes() {
        let dir = PathBuf::from("/tmp/proj_cache");
        let mut cfg = HarnessConfig::for_project(&dir);
        cfg.provider.provider = "claude-cli".to_string();
        cfg.provider.model = "sonnet".to_string();

        let mut p_chat = TurnProfile::classify_heuristic("hello", "general");
        p_chat.permission_mode = PermissionMode::WorkspaceWrite;
        let mut p_audit = TurnProfile::classify_heuristic("audit src/lib.rs", "general");
        p_audit.permission_mode = PermissionMode::WorkspaceWrite;
        let p_code = TurnProfile::classify_heuristic("fix bug in src/lib.rs", "general");

        let b_chat = TurnPolicyBridge::from_profile(p_chat);
        let b_audit = TurnPolicyBridge::from_profile(p_audit);
        let b_code = TurnPolicyBridge::from_profile(p_code);

        let s1 = build_system_prompt(&cfg, &b_chat, false);
        let s2 = build_system_prompt(&cfg, &b_audit, false);
        let s3 = build_system_prompt(&cfg, &b_code, true);
        assert_eq!(s1, s2);
        assert_eq!(s2, s3);

        let t1 = crate::cli_driver::render_compact_tool_catalog(&build_tool_definitions(&b_chat));
        let t2 = crate::cli_driver::render_compact_tool_catalog(&build_tool_definitions(&b_audit));
        let t3 = crate::cli_driver::render_compact_tool_catalog(&build_tool_definitions(&b_code));
        assert_eq!(t1, t2);
        assert_eq!(t2, t3);
    }

    #[tokio::test]
    async fn read_file_caps_model_output_at_24kb_while_preserving_full_output() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_read_cap_{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        let big_line = "x".repeat(1_000);
        let big_file = (0..60).map(|_| big_line.as_str()).collect::<Vec<_>>().join("\n");
        fs::write(dir.join("big.txt"), &big_file).unwrap();

        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::for_mode(
            PermissionMode::ReadOnly,
            "general",
        ));
        let mut exec = WorkspaceToolExecutor::new(cfg, policy);
        let res = exec
            .execute(&TraceToolCall {
                id: "r1".into(),
                name: "read_file".into(),
                arguments: json!({"path": "big.txt", "start_line": 1, "end_line": 60}),
            })
            .await;
        assert!(!res.is_error);
        assert!(res.output.len() < 26 * 1024);
        assert!(res.output.contains("truncated"));
        assert!(res.full_output.as_ref().is_some_and(|f| f.len() > 50 * 1024));

        let _ = fs::remove_dir_all(&dir);
    }
}
