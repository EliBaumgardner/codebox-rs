//! Live multi-turn `rig-core 0.47` agent loop, harness-owned foundation tools,
//! role-scoped effectful tools, guardrail interception, and verified read-only
//! subagent handoff (`verify_claims_on_disk` + `BlindPositionLedger`).

use crate::cassette::CassetteEffectLogger;
use crate::config::{HarnessConfig, ModelProviderConfig};
use crate::{
    detect_cxx_workspace, RunTraceEvent, RunTraceWriter, TraceObservation, TraceToolCall,
    TraceUsage, TurnPolicyBridge,
};
use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use codebox_cxx::{
    codebox_refactor_tool_catalog, LanguageBackend, NativeCxxBackend, SubprocessCodeBoxBackend,
};
use codebox_guardrails::{
    GuardVerdict, OrphanedCallerCheck, RemovedDefinition, TestsDelegationGuard, TurnDiffTracker,
};
use codebox_runtime::{verify_claims_on_disk, BlindPositionLedger, PositionSpec, TurnMode};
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
use std::path::{Path, PathBuf};
use std::sync::Arc;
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelTurnResponse {
    pub text: String,
    pub tool_calls: Vec<TraceToolCall>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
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
    ]
}

/// Builds the active tool catalog for a turn:
/// 1. Always mounts `foundation_tool_definitions()` (never gated by keywords or mode).
/// 2. Mounts C++ domain tools (`run_gates`, `refactor_tool`) only when `policy.cxx_backend_enabled`.
/// 3. Mounts effectful tools (`edit_file`, `run_shell`) only when `policy.allow_writes`
///    (`PermissionMode::WorkspaceWrite`), preventing read-only hammer-effect retries and
///    prompt-injection write surface.
pub fn build_tool_definitions(policy: &TurnPolicyBridge) -> Vec<ToolDefinition> {
    let mut defs = foundation_tool_definitions();

    if policy.cxx_backend_enabled {
        defs.push(ToolDefinition::new(
            ToolName::new("run_gates").unwrap(),
            "Run CodeBox C++ design-rules and readability gates on touched lines.",
            json!({
                "type": "object",
                "properties": {
                    "backend": { "type": "string", "enum": ["native-cxx", "subprocess"] }
                }
            }),
        ));
        defs.push(ToolDefinition::new(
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
        ));
    }

    if policy.allow_writes {
        defs.push(ToolDefinition::new(
            ToolName::new("edit_file").unwrap(),
            "Replace an exact target block in a workspace file (guarded by MovedBlockCheck, OrphanedCallerCheck, and TestsDelegationGuard). Always prefer edit_file over run_shell for editing files.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "old_text": { "type": "string" },
                    "new_text": { "type": "string" }
                },
                "required": ["path", "old_text", "new_text"]
            }),
        ));
        defs.push(ToolDefinition::new(
            ToolName::new("run_shell").unwrap(),
            "Run a bounded build/test/git command inside the project workspace (e.g. cmake, ctest, git status, cargo test). Do NOT use run_shell to edit source files (use edit_file).",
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

fn extract_cxx_member_names(content: &str) -> HashSet<String> {
    content
        .lines()
        .filter_map(|line| {
            let t = line.trim();
            if t.contains("::") && t.contains('(') && !t.ends_with(';') {
                Some(
                    t.split('(')
                        .next()
                        .unwrap_or(t)
                        .split_whitespace()
                        .last()
                        .unwrap_or(t)
                        .to_string(),
                )
            } else {
                None
            }
        })
        .collect()
}

fn count_symbol_references(project_dir: &Path, bare_name: &str) -> usize {
    let mut total = 0usize;
    let mut stack = vec![project_dir.to_path_buf()];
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
            } else if matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("cpp" | "cc" | "cxx" | "h" | "hpp")
            ) && let Ok(text) = fs::read_to_string(&p)
            {
                let needle = format!("{bare_name}(");
                total += text.matches(&needle).count();
            }
        }
    }
    total
}

pub struct WorkspaceToolExecutor {
    pub config: HarnessConfig,
    pub policy: TurnPolicyBridge,
    pub delegation_guard: TestsDelegationGuard,
    pub diff_tracker: TurnDiffTracker,
}

impl WorkspaceToolExecutor {
    pub fn new(config: HarnessConfig, policy: TurnPolicyBridge) -> Self {
        let delegation_guard = TestsDelegationGuard::new(config.delegate_owned_paths.clone());
        Self {
            config,
            policy,
            delegation_guard,
            diff_tracker: TurnDiffTracker::new(),
        }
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

    pub async fn execute(&mut self, call: &TraceToolCall) -> ToolExecutionResult {
        match call.name.as_str() {
            "list_dir" => self.exec_list_dir(&call.arguments),
            "find_files" => self.exec_find_files(&call.arguments).await,
            "read_file" => self.exec_read_file(&call.arguments),
            "search_files" => self.exec_search_files(&call.arguments),
            "change_directory" => self.exec_change_directory(&call.arguments),
            "edit_file" => self.exec_edit_file(&call.arguments),
            "run_shell" => self.exec_run_shell(&call.arguments).await,
            "run_gates" => self.exec_run_gates(&call.arguments).await,
            "refactor_tool" => self.exec_refactor_tool(&call.arguments).await,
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
        let mut hits = Vec::new();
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
                if filename_matches_pattern(&name, pattern) {
                    let rel = p
                        .strip_prefix(&self.config.project_dir)
                        .unwrap_or(&p)
                        .display()
                        .to_string();
                    hits.push(if is_dir { format!("{rel}/") } else { rel });
                    if hits.len() >= max_results {
                        break;
                    }
                }
                if is_dir {
                    stack.push(p);
                }
            }
            if hits.len() >= max_results {
                break;
            }
        }
        hits.sort();
        ToolExecutionResult {
            output: if hits.is_empty() {
                format!(
                    "No files matching `{pattern}` under `{}`.",
                    root.display()
                )
            } else {
                hits.join("\n")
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
                ToolExecutionResult {
                    output: slice.join("\n"),
                    is_error: false,
                    guardrail_verdict: None,
                full_output: None,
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

    fn exec_search_files(&self, args: &serde_json::Value) -> ToolExecutionResult {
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
            .clamp(1, 80) as usize;
        let root = args
            .get("path")
            .and_then(|v| v.as_str())
            .and_then(|p| self.resolve_safe_path(p).ok())
            .unwrap_or_else(|| self.config.project_dir.clone());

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
                    for (idx, line) in text.lines().enumerate() {
                        if line.contains(pattern) {
                            hits.push(format!("{rel}:{}: {}", idx + 1, line.trim()));
                            if hits.len() >= max_results {
                                break;
                            }
                        }
                    }
                }
                if hits.len() >= max_results {
                    break;
                }
            }
        }
        ToolExecutionResult {
            output: if hits.is_empty() {
                format!("No matches found for `{pattern}`.")
            } else {
                hits.join("\n")
            },
            is_error: false,
            guardrail_verdict: None,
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

        let Ok(full_path) = self.resolve_safe_path(rel) else {
            return ToolExecutionResult {
                output: format!("Invalid path `{rel}`"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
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

        if !old_text.is_empty() && !pre.contains(old_text) {
            return ToolExecutionResult {
                output: format!("Target `old_text` not found in `{rel}`"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }

        let post = if old_text.is_empty() {
            new_text.to_string()
        } else {
            pre.replacen(old_text, new_text, 1)
        };

        // Guardrail 1: PermissionMode + TestsDelegationGuard + MovedBlockCheck
        let verdict = self.policy.pre_tool_guard(
            self.config.agent_role,
            Path::new(rel),
            Some(&pre),
            Some(&post),
            &self.delegation_guard,
        );
        if !verdict.is_allow() {
            let msg = match &verdict {
                GuardVerdict::Block { rule, reason } => format!("BLOCKED [{rule}]: {reason}"),
                GuardVerdict::RetryWithFeedback {
                    rule,
                    message,
                    suggested_tool,
                } => format!(
                    "RETRY_WITH_FEEDBACK [{rule}]: {message} (suggested_tool={})",
                    suggested_tool.as_deref().unwrap_or("none")
                ),
                GuardVerdict::Allow => unreachable!(),
            };
            return ToolExecutionResult {
                output: msg,
                is_error: true,
                guardrail_verdict: Some(verdict),
                full_output: None,
            };
        }

        // Guardrail 2: OrphanedCallerCheck on removed C++ member definitions
        let pre_members = extract_cxx_member_names(&pre);
        let post_members = extract_cxx_member_names(&post);
        let removed_defs: Vec<RemovedDefinition> = pre_members
            .difference(&post_members)
            .filter_map(|sym| {
                let bare = sym.rsplit("::").next().unwrap_or(sym);
                let refs = count_symbol_references(&self.config.project_dir, bare);
                if refs > 1 {
                    Some(RemovedDefinition {
                        symbol: sym.clone(),
                        is_virtual: false,
                        caller_count: refs.saturating_sub(1),
                        declaring_scopes: vec![rel.to_string()],
                    })
                } else {
                    None
                }
            })
            .collect();

        let orphan_verdict = OrphanedCallerCheck::new().check(&removed_defs);
        if !orphan_verdict.is_allow() {
            let msg = match &orphan_verdict {
                GuardVerdict::RetryWithFeedback {
                    rule,
                    message,
                    suggested_tool,
                } => format!(
                    "RETRY_WITH_FEEDBACK [{rule}]: {message} (suggested_tool={})",
                    suggested_tool.as_deref().unwrap_or("none")
                ),
                GuardVerdict::Block { rule, reason } => format!("BLOCKED [{rule}]: {reason}"),
                GuardVerdict::Allow => unreachable!(),
            };
            return ToolExecutionResult {
                output: msg,
                is_error: true,
                guardrail_verdict: Some(orphan_verdict),
                full_output: None,
            };
        }

        if let Err(e) = fs::write(&full_path, &post) {
            return ToolExecutionResult {
                output: format!("Failed to write `{rel}`: {e}"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        }
        self.diff_tracker.record_edit(Path::new(rel), &pre, &post);

        ToolExecutionResult {
            output: format!("Successfully updated `{rel}`."),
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
        let touched = self.diff_tracker.touched_lines();
        let report_res = if backend_choice == "subprocess" {
            SubprocessCodeBoxBackend::new(&self.config.codebox_dir, &self.config.project_dir)
                .verify_build_and_gates(&self.config.project_dir, &touched)
                .await
        } else {
            NativeCxxBackend::new(&self.config.project_dir)
                .verify_build_and_gates(&self.config.project_dir, &touched)
                .await
        };

        match report_res {
            Ok(report) => ToolExecutionResult {
                output: serde_json::to_string_pretty(&report).unwrap_or_default(),
                is_error: !report.passed,
                guardrail_verdict: None,
                full_output: None,
            },
            Err(e) => ToolExecutionResult {
                output: format!("run_gates failed: {e}"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            },
        }
    }

    async fn exec_refactor_tool(&self, args: &serde_json::Value) -> ToolExecutionResult {
        let Some(tool_name) = args.get("tool").and_then(|v| v.as_str()) else {
            return ToolExecutionResult {
                output: "Missing `tool` name".into(),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };
        let catalog = codebox_refactor_tool_catalog();
        let Some(spec) = catalog
            .iter()
            .find(|t| t.cli_binary == tool_name || t.name == tool_name)
        else {
            return ToolExecutionResult {
                output: format!("Unknown refactor tool `{tool_name}`"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            };
        };

        if !spec.read_only && !self.policy.allow_writes {
            let verdict = GuardVerdict::Block {
                rule: "read_only_permission_mode".into(),
                reason: format!(
                    "Mutating refactor tool `{}` blocked in ReadOnly mode",
                    spec.cli_binary
                ),
            };
            return ToolExecutionResult {
                output: format!(
                    "BLOCKED [read_only_permission_mode]: mutating tool `{}` not permitted",
                    spec.cli_binary
                ),
                is_error: true,
                guardrail_verdict: Some(verdict),
                full_output: None,
            };
        }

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
            .current_dir(&self.config.project_dir)
            .env("CODEBOX_PROJECT_DIR", &self.config.project_dir)
            .output()
            .await
        {
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                ToolExecutionResult {
                    output: format!("{stdout}{stderr}").trim().to_string(),
                    is_error: !out.status.success(),
                    guardrail_verdict: Some(GuardVerdict::Allow),
                    full_output: None,
                }
            }
            Err(e) => ToolExecutionResult {
                output: format!("Failed to invoke `{}`: {e}", spec.cli_binary),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            },
        }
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

        if self.config.agent_role == codebox_guardrails::AgentRole::Delegate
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
                output: format!("Shell command timed out after {timeout_secs}s"),
                is_error: true,
                guardrail_verdict: None,
                full_output: None,
            },
        }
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
    pub last_prompt_tokens: u64,
    #[serde(default)]
    pub last_completion_tokens: u64,
    pub guardrail_interventions: usize,
    pub touched_files: Vec<String>,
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

fn build_system_prompt(config: &HarnessConfig, policy: &TurnPolicyBridge) -> String {
    let base = match policy.profile.mode {
        TurnMode::Inquiry | TurnMode::Chat => config.inquiry_prompt.clone().unwrap_or_else(|| {
            "You are codebox-rig, a concise engineering assistant. Use the foundation navigation and read tools (`list_dir`, `find_files`, `read_file`, `search_files`, `change_directory`) to answer accurately with minimal unnecessary turns.".into()
        }),
        TurnMode::Analysis | TurnMode::Deep => config.analyst_prompt.clone().unwrap_or_else(|| {
            "You are codebox-rig, a disciplined software engineering agent. Inspect before acting, use `edit_file` (never `run_shell` sed/redirects) for file edits, and respect CodeBox guardrails.".into()
        }),
        TurnMode::Code => {
            "You are codebox-rig, a disciplined software engineering agent. Always use `edit_file` (never shell sed/redirects) for file modifications so guardrails apply, and keep tool calls minimal and accurate.".into()
        }
    };

    let backend_note = if policy.cxx_backend_enabled {
        "C++ backend detected (`run_gates` and `refactor_tool` available)."
    } else {
        "General workspace (C++ domain tools omitted to save tokens)."
    };

    format!(
        "{base}\n\nSession context:\n- Active directory: {}\n- Permission mode: {}\n- {backend_note}",
        config.project_dir.display(),
        policy.permission_mode.as_str()
    )
}

pub async fn run_multi_turn_agent_with_history(
    driver: &dyn ModelTurnDriver,
    session_id: &str,
    prompt: &str,
    config: HarnessConfig,
    policy: TurnPolicyBridge,
    trace_out: Option<&Path>,
    messages: &mut Vec<Message>,
) -> Result<MultiTurnRunResult> {
    let max_turns = config.turn_profile_override.max_turns.max(1);
    let system_prompt = build_system_prompt(&config, &policy);

    let writer = match trace_out {
        Some(p) => Some(RunTraceWriter::new(p)?),
        None => None,
    };
    let cassette = match &config.cassette_out {
        Some(p) => Some(CassetteEffectLogger::new(p)?),
        None => None,
    };

    let tool_defs = build_tool_definitions(&policy);
    let tool_names: Vec<String> = tool_defs.iter().map(|t| t.name.to_string()).collect();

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
            })),
        })?;
    }
    let mut executor = WorkspaceToolExecutor::new(config, policy.clone());
    messages.push(Message::user(prompt));

    let mut total_prompt = 0u64;
    let mut total_completion = 0u64;
    let mut last_prompt = 0u64;
    let mut last_completion = 0u64;
    let mut guardrail_interventions = 0usize;
    let mut final_response = String::new();
    let mut turns_executed = 0usize;

    for turn_idx in 0..max_turns {
        turns_executed = turn_idx + 1;
        let t0 = Instant::now();
        let turn = driver
            .next_turn(&system_prompt, messages, &tool_defs)
            .await
            .with_context(|| format!("model turn {} failed", turn_idx + 1))?;
        let latency_ms = t0.elapsed().as_millis() as u64;

        total_prompt += turn.prompt_tokens;
        total_completion += turn.completion_tokens;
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
                    extra: None,
                })?;
            }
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
            let t_tool = Instant::now();
            let res = executor.execute(tc).await;
            let tool_ms = t_tool.elapsed().as_millis() as u64;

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
                extra: if verdicts_json.is_empty() {
                    None
                } else {
                    Some(json!({ "guardrail_verdicts": verdicts_json }))
                },
            })?;
        }

        final_response = turn.text;
    }

    let touched_files: Vec<String> = executor
        .diff_tracker
        .touched_lines()
        .keys()
        .map(|p| p.display().to_string())
        .collect();

    Ok(MultiTurnRunResult {
        session_id: session_id.to_string(),
        engine: "rust".to_string(),
        turns_executed,
        policy: executor.policy,
        response: final_response,
        project_dir: executor.config.project_dir,
        total_prompt_tokens: total_prompt,
        total_completion_tokens: total_completion,
        last_prompt_tokens: last_prompt,
        last_completion_tokens: last_completion,
        guardrail_interventions,
        touched_files,
    })
}

/// In-turn retry loop strictly for read-only `inquiry`/`analyst` subagent handoffs.
/// Verifies every cited `file:line` quote on disk before recording into `BlindPositionLedger`.
pub async fn run_verified_subagent_handoff(
    driver: &dyn ModelTurnDriver,
    repo_root: &Path,
    neutral_question: &str,
    scope_paths: &[String],
    ledger: &mut BlindPositionLedger,
    max_retries: usize,
) -> Result<PositionSpec> {
    let base_prompt = ledger.build_blind_analyst_prompt(neutral_question, scope_paths);
    let system_prompt =
        "Return ONLY valid JSON matching {\"hypothesis\": \"...\", \"evidence\": [{\"file\": \"...\", \"line\": 1, \"quote\": \"...\"}]}.";
    let mut messages = vec![Message::user(base_prompt)];

    for attempt in 0..=max_retries {
        let resp = driver.next_turn(system_prompt, &messages, &[]).await?;
        let parsed: Result<PositionSpec, _> = serde_json::from_str(resp.text.trim());
        match parsed {
            Ok(spec) => match verify_claims_on_disk(repo_root, &spec.evidence) {
                Ok(()) => {
                    ledger
                        .record_validated(repo_root, spec.clone())
                        .map_err(|e| anyhow!("unexpected ledger validation error: {e:?}"))?;
                    return Ok(spec);
                }
                Err(errs) => {
                    if attempt == max_retries {
                        return Err(anyhow!(
                            "subagent handoff failed disk quote verification after {} retries: {:?}",
                            max_retries,
                            errs
                        ));
                    }
                    let err_lines: Vec<String> = errs.iter().map(ToString::to_string).collect();
                    messages.push(Message::Assistant(AssistantMessage::new(vec![
                        AssistantContent::Text(Text::from(resp.text)),
                    ])));
                    messages.push(Message::user(format!(
                        "Quote verification failed on disk:\n{}\nRe-read and return corrected JSON.",
                        err_lines.join("\n")
                    )));
                }
            },
            Err(parse_err) => {
                if attempt == max_retries {
                    return Err(anyhow!(
                        "subagent handoff failed JSON parsing after {} retries: {parse_err}",
                        max_retries
                    ));
                }
                messages.push(Message::Assistant(AssistantMessage::new(vec![
                    AssistantContent::Text(Text::from(resp.text)),
                ])));
                messages.push(Message::user(format!(
                    "Invalid JSON ({parse_err}). Return ONLY valid JSON with hypothesis and evidence."
                )));
            }
        }
    }

    unreachable!()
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
            },
            ModelTurnResponse {
                text: "Found budget_2026.txt and beacon NEBULA-99.".into(),
                tool_calls: vec![],
                prompt_tokens: 210,
                completion_tokens: 15,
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
            },
            ModelTurnResponse {
                text: "Completed minimal fix cleanly.".into(),
                tool_calls: vec![],
                prompt_tokens: 180,
                completion_tokens: 20,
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
            },
            ModelTurnResponse {
                text: "Blocked from modifying Tests/.".into(),
                tool_calls: vec![],
                prompt_tokens: 60,
                completion_tokens: 15,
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
    async fn verified_subagent_handoff_retries_on_bad_quote_and_records_valid_position() {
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
            },
        ]);

        let mut ledger = BlindPositionLedger::new();
        let spec = run_verified_subagent_handoff(
            &driver,
            &dir,
            "Inspect Node.cpp",
            &["Node.cpp".into()],
            &mut ledger,
            2,
        )
        .await
        .unwrap();

        assert_eq!(spec.hypothesis, "second is initialized to 2");
        assert_eq!(ledger.positions().len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
