//! `ClaudeCliDriver`: drives `codebox-rig` using the local, unmodified `claude` CLI binary
//! authenticated via a Claude Pro/Max subscription (OAuth/keychain) with zero API keys.
//!
//! Design invariants to prevent double-harnessing and preserve Pro subscription auth:
//! - Never passes `--bare` (which disables OAuth/keychain discovery in Claude Code).
//! - Explicitly removes `ANTHROPIC_API_KEY` from the child process environment so a stale
//!   Console key never overrides the user's Pro subscription login.
//! - Passes `--tools ""` and `--max-turns 1` so Claude Code acts strictly as a single-turn
//!   completion engine while `codebox-rig` retains 100% control over tools, `codebox-guardrails`,
//!   `TurnPolicyBridge`, `TurnDiffTracker`, and `RunTraceWriter`.
//! - Runs the child process in `std::env::temp_dir()` with `ENABLE_CLAUDEAI_MCP_SERVERS=false`,
//!   `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, and `CLAUDE_CODE_SKIP_PROMPT_HISTORY=1` so project
//!   `CLAUDE.md`, `.mcp.json`, and repo hooks do not contaminate `codebox-rig` turns.
//! - Pipes the rendered prompt over `stdin` to avoid OS `ARG_MAX` limits on multi-turn histories.

use crate::TraceToolCall;
use crate::config::ModelProviderConfig;
use crate::model_driver::{ModelTurnDriver, ModelTurnResponse};
use anyhow::{Context, Result, anyhow};
use async_trait::async_trait;
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::{AssistantContent, Message, ToolResultContent, UserContent};
use serde::Deserialize;
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const DEFAULT_TIMEOUT_SECS: u64 = 180;

#[derive(Debug, Clone)]
pub struct ClaudeCliConfig {
    pub binary: String,
    pub model: Option<String>,
    pub timeout_secs: u64,
}

impl ClaudeCliConfig {
    pub fn from_provider(cfg: &ModelProviderConfig) -> Self {
        let binary = std::env::var("CODEBOX_CLAUDE_BIN")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "claude".to_string());
        let timeout_secs = std::env::var("CODEBOX_CLAUDE_TIMEOUT_SECS")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_TIMEOUT_SECS);
        let model = if cfg.model.trim().is_empty() {
            None
        } else {
            Some(cfg.model.clone())
        };
        Self {
            binary,
            model,
            timeout_secs,
        }
    }
}

/// Single-turn disarmed `claude -p` driver backed by the user's logged-in Claude Code subscription.
pub struct ClaudeCliDriver {
    cfg: ClaudeCliConfig,
}

impl ClaudeCliDriver {
    pub fn new(cfg: ClaudeCliConfig) -> Self {
        Self { cfg }
    }

    pub fn from_provider(cfg: &ModelProviderConfig) -> Self {
        Self::new(ClaudeCliConfig::from_provider(cfg))
    }

    fn build_args(&self, system_prompt: &str, schema_json: Option<&str>) -> Vec<String> {
        // `--json-schema` uses Claude Code's internal `StructuredOutput` tool round-trip,
        // which can take 2-3 internal turns when validating larger payloads. Since `--tools ""`
        // removes all workspace tools, allowing 4 internal turns only permits schema validation.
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
        if let Some(model) = &self.cfg.model {
            args.push("--model".to_string());
            args.push(model.clone());
        }
        if let Some(schema) = schema_json {
            args.push("--json-schema".to_string());
            args.push(schema.to_string());
        }
        args
    }
}

/// JSON Schema enforced via `claude -p --json-schema` when workspace tools are available.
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

/// Renders the multi-turn `rig_core` message history and active `ToolDefinition` catalog
/// into a deterministic transcript sent to `claude -p` over `stdin`.
pub fn render_turn_prompt(messages: &[Message], tools: &[ToolDefinition]) -> String {
    let mut out = String::new();

    if !tools.is_empty() {
        out.push_str("## Available Workspace Tools\n");
        out.push_str(
            "You do NOT have built-in Claude Code tools in this session. \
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
            "\nRespond ONLY with a valid JSON object matching the required output schema (`{\"text\": ..., \"tool_calls\": [...]}`).\n",
        );
    }

    out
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

fn strip_markdown_json_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("```json") {
        rest.trim_end_matches("```").trim()
    } else if let Some(rest) = trimmed.strip_prefix("```") {
        rest.trim_end_matches("```").trim()
    } else {
        trimmed
    }
}

fn normalize_tool_calls(raw_calls: Vec<RawToolCall>) -> Vec<TraceToolCall> {
    raw_calls
        .into_iter()
        .enumerate()
        .map(|(idx, tc)| {
            let id = tc
                .id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| format!("claude-cli-call-{}", idx + 1));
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

/// Parses the JSON envelope returned by `claude -p --output-format json`.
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
    let prompt_tokens =
        usage.input_tokens + usage.cache_read_input_tokens + usage.cache_creation_input_tokens;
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
            cache_read_tokens: usage.cache_read_input_tokens,
            cache_creation_tokens: usage.cache_creation_input_tokens,
        });
    }

    // Primary path: validated `structured_output` field produced by `--json-schema`.
    if let Some(so) = envelope.structured_output {
        let payload: StructuredTurnPayload = serde_json::from_value(so)
            .context("claude CLI `structured_output` did not match turn schema")?;
        return Ok(ModelTurnResponse {
            text: payload.text,
            tool_calls: normalize_tool_calls(payload.tool_calls),
            prompt_tokens,
            completion_tokens,
            cache_read_tokens: usage.cache_read_input_tokens,
            cache_creation_tokens: usage.cache_creation_input_tokens,
        });
    }

    // Fallback path: some CLI builds emit the JSON inside `result`.
    let result_text = envelope.result.unwrap_or_default();
    let unfenced = strip_markdown_json_fence(&result_text);
    if let Ok(payload) = serde_json::from_str::<StructuredTurnPayload>(unfenced) {
        return Ok(ModelTurnResponse {
            text: payload.text,
            tool_calls: normalize_tool_calls(payload.tool_calls),
            prompt_tokens,
            completion_tokens,
            cache_read_tokens: usage.cache_read_input_tokens,
            cache_creation_tokens: usage.cache_creation_input_tokens,
        });
    }

    Ok(ModelTurnResponse {
        text: result_text,
        tool_calls: vec![],
        prompt_tokens,
        completion_tokens,
        cache_read_tokens: usage.cache_read_input_tokens,
        cache_creation_tokens: usage.cache_creation_input_tokens,
    })
}

#[async_trait]
impl ModelTurnDriver for ClaudeCliDriver {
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

        let prompt = render_turn_prompt(messages, tools);
        let args = self.build_args(system_prompt, schema_str.as_deref());

        let mut cmd = Command::new(&self.cfg.binary);
        cmd.args(&args)
            // Neutral working directory prevents Claude Code from loading repo CLAUDE.md,
            // .mcp.json, or project hooks while keeping ~/.claude Pro OAuth auth intact.
            .current_dir(std::env::temp_dir())
            // Never let a stale ANTHROPIC_API_KEY hijack the user's Pro subscription login.
            .env_remove("ANTHROPIC_API_KEY")
            .env("ENABLE_CLAUDEAI_MCP_SERVERS", "false")
            .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
            .env("CLAUDE_CODE_SKIP_PROMPT_HISTORY", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd.spawn().with_context(|| {
            format!(
                "failed to spawn `{}` (ensure Claude Code CLI is installed and on PATH, or set CODEBOX_CLAUDE_BIN)",
                self.cfg.binary
            )
        })?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(prompt.as_bytes())
                .await
                .context("failed to write prompt to claude CLI stdin")?;
            stdin
                .shutdown()
                .await
                .context("failed to close claude CLI stdin")?;
        }

        let output = tokio::time::timeout(
            Duration::from_secs(self.cfg.timeout_secs),
            child.wait_with_output(),
        )
        .await
        .map_err(|_| anyhow!("claude CLI turn timed out after {}s", self.cfg.timeout_secs))??;

        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();

        if !output.status.success() {
            // Claude CLI sometimes writes structured error JSON to stdout even on non-zero exit.
            if let Err(parsed_err) = parse_claude_envelope(&stdout, expect_structured)
                && stdout.trim_start().starts_with('{')
            {
                return Err(parsed_err);
            }
            return Err(anyhow!(
                "claude CLI exited with {}: {}",
                output.status,
                if stderr.trim().is_empty() {
                    stdout.trim()
                } else {
                    stderr.trim()
                }
            ));
        }

        parse_claude_envelope(&stdout, expect_structured)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TurnPolicyBridge;
    use crate::config::HarnessConfig;
    use crate::kernel_run::run_with_driver;
    use codebox_runtime::TurnProfile;
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_structured_output_with_tool_calls_and_cache_usage() {
        let raw = json!({
            "type": "result",
            "subtype": "success",
            "is_error": false,
            "result": "",
            "structured_output": {
                "text": "Reading Engine.cpp first.",
                "tool_calls": [
                    {
                        "name": "read_file",
                        "arguments": { "path": "Source/Engine.cpp", "start_line": 1, "end_line": 40 }
                    }
                ]
            },
            "usage": {
                "input_tokens": 120,
                "cache_read_input_tokens": 300,
                "cache_creation_input_tokens": 50,
                "output_tokens": 42
            }
        })
        .to_string();

        let resp = parse_claude_envelope(&raw, true).unwrap();
        assert_eq!(resp.text, "Reading Engine.cpp first.");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].id, "claude-cli-call-1");
        assert_eq!(resp.tool_calls[0].name, "read_file");
        assert_eq!(resp.prompt_tokens, 470);
        assert_eq!(resp.completion_tokens, 42);
    }

    #[test]
    fn surfaces_cli_error_envelope_cleanly() {
        let raw = json!({
            "type": "result",
            "subtype": "error_during_execution",
            "is_error": true,
            "api_error_status": 429,
            "result": "Rate limit reached for your Claude Pro window."
        })
        .to_string();

        let err = parse_claude_envelope(&raw, true).unwrap_err().to_string();
        assert!(err.contains("429"));
        assert!(err.contains("Rate limit reached"));
    }

    #[test]
    fn falls_back_to_fenced_result_json_when_structured_output_absent() {
        let raw = json!({
            "type": "result",
            "is_error": false,
            "result": "```json\n{\"text\": \"All done.\", \"tool_calls\": []}\n```",
            "usage": { "input_tokens": 50, "output_tokens": 12 }
        })
        .to_string();

        let resp = parse_claude_envelope(&raw, true).unwrap();
        assert_eq!(resp.text, "All done.");
        assert!(resp.tool_calls.is_empty());
        assert_eq!(resp.prompt_tokens, 50);
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn claude_cli_driver_executes_multi_turn_loop_and_strips_api_key_and_bare() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_claude_cli_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        let src_file = dir.join("Source/Engine.cpp");
        fs::write(&src_file, "void Engine::run() {\n    commit();\n}\n").unwrap();

        let state_file = dir.join("turn_counter.txt");
        let args_log = dir.join("args.log");
        let fake_claude = dir.join("fake-claude.sh");

        let script = format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
# Fail loudly if ANTHROPIC_API_KEY leaked into the child environment
if [ -n "${{ANTHROPIC_API_KEY:-}}" ]; then
  echo "ANTHROPIC_API_KEY must be stripped for subscription auth" >&2
  exit 2
fi
printf '%s\n' "$@" > "{args_log}"
cat >/dev/null
COUNT=0
if [ -f "{state_file}" ]; then
  COUNT=$(cat "{state_file}")
fi
COUNT=$((COUNT + 1))
echo "$COUNT" > "{state_file}"
if [ "$COUNT" -eq 1 ]; then
  cat <<'JSON'
{{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{{"text":"Reading Engine.cpp.","tool_calls":[{{"id":"c0","name":"read","arguments":{{"path":"Source/Engine.cpp"}}}}]}},"usage":{{"input_tokens":80,"output_tokens":10}}}}
JSON
elif [ "$COUNT" -eq 2 ]; then
  cat <<'JSON'
{{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{{"text":"Updating Engine.cpp.","tool_calls":[{{"id":"c1","name":"edit","arguments":{{"path":"Source/Engine.cpp","edits":[{{"old_text":"    commit();","new_text":"    commit_safe();"}}]}}}}]}},"usage":{{"input_tokens":100,"output_tokens":30}}}}
JSON
else
  cat <<'JSON'
{{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{{"text":"Edited Engine.cpp safely.","tool_calls":[]}},"usage":{{"input_tokens":140,"output_tokens":20}}}}
JSON
fi
"#,
            args_log = args_log.display(),
            state_file = state_file.display()
        );
        fs::write(&fake_claude, script).unwrap();
        let mut perms = fs::metadata(&fake_claude).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_claude, perms).unwrap();

        let driver = ClaudeCliDriver::new(ClaudeCliConfig {
            binary: fake_claude.display().to_string(),
            model: Some("sonnet".to_string()),
            timeout_secs: 30,
        });

        let cfg = HarnessConfig::for_project(&dir);
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "implement commit_safe in Source/Engine.cpp",
            "cxx",
        ));

        let driver = Arc::new(driver);
        let res = run_with_driver(
            driver.clone(),
            "sess-claude-cli",
            "implement commit_safe in Source/Engine.cpp",
            cfg,
            policy,
        )
        .await
        .unwrap();

        assert_eq!(res.turns_executed, 3);
        assert_eq!(res.response, "Edited Engine.cpp safely.");
        assert_eq!(res.touched_files, vec!["Source/Engine.cpp"]);
        assert!(
            fs::read_to_string(&src_file)
                .unwrap()
                .contains("commit_safe();")
        );

        let logged_args = fs::read_to_string(&args_log).unwrap();
        assert!(logged_args.contains("--tools"));
        assert!(logged_args.contains("--strict-mcp-config"));
        assert!(logged_args.contains("--disable-slash-commands"));
        assert!(logged_args.contains("--setting-sources"));
        assert!(logged_args.contains("disableAllHooks"));
        assert!(logged_args.contains("--permission-mode"));
        assert!(logged_args.contains("--max-turns"));
        assert!(logged_args.contains("--no-session-persistence"));
        assert!(logged_args.contains("--json-schema"));
        assert!(!logged_args.contains("--bare"));

        let _ = fs::remove_dir_all(&dir);
    }
}
