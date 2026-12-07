//! The project's flow inside the agent loop. A project that names a flow for this harness has its trees decide
//! the turn in-process: the turn tree settles whether the turn may write and hands the agent its directive, each
//! tool call is offered to the flow before it runs and noted after, a tree the flow hands to the agent is the
//! loop's own `run_tree` tool, and the flow can send a finished turn back once with feedback. The loop keeps
//! its own guardrails and stop checks; the flow adds the project's decisions to them and may choose, per action
//! of the turn tree, which of those guardrails run on the turn. A failure of the flow
//! ends the run with its reason rather than letting the turn go on undecided.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{anyhow, Result};
use codebox_runtime::flow::harness::TREE_TOOL;
use codebox_runtime::flow::{FlowHarness, ToolEvent, ToolGate, TurnEnd, TurnStart};
use codebox_runtime::trees::State;
use codebox_runtime::{PermissionMode, TurnProfile};
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::{AssistantContent, Message, ToolName};
use serde_json::{json, Value};

use crate::agent_loop::{ToolExecutionResult, WorkspaceToolExecutor};
use crate::config::HarnessConfig;
use crate::{TraceToolCall, TurnPolicyBridge};

pub struct FlowTurn {
    harness: FlowHarness,
    start: TurnStart,
    holds: usize,
    reports: Mutex<Vec<String>>,
}

/// A harness tool call in the words the project's flow is written in: the flow's matchers and conditions name
/// `Bash`, `Edit`, `Write` and `Read` with `command` and `file_path`. The loop's tools and Rig's own are both
/// known by those names. Any other tool keeps its own name.
pub fn flow_tool_event(call: &TraceToolCall, project_dir: &Path) -> (String, Value) {
    let name = match call.name.as_str() {
        "run_shell" | "shell" => "Bash",
        "edit_file" | "edit" => "Edit",
        "write_file" | "write" => "Write",
        "read_file" | "read" => "Read",
        other => other,
    };
    let mut input = call.arguments.clone();
    if let Some(fields) = input.as_object_mut()
        && let Some(path) = fields.get("path").and_then(Value::as_str)
    {
        let given = Path::new(path);
        let absolute = if given.is_absolute() { given.to_path_buf() } else { project_dir.join(given) };
        fields.insert("file_path".to_string(), json!(absolute.to_string_lossy()));
    }
    (name.to_string(), input)
}

/// The agent's most recent reply in the session's history, which a turn tree may read.
pub(crate) fn last_reply<'a>(history: impl DoubleEndedIterator<Item = &'a Message>) -> Option<String> {
    history.rev().find_map(|message| {
        let Message::Assistant(assistant) = message else { return None };
        let parts: Vec<&str> = assistant
            .content
            .iter()
            .filter_map(|part| match part {
                AssistantContent::Text(text) => Some(text.text.as_str()),
                _ => None,
            })
            .collect();
        if parts.is_empty() { None } else { Some(parts.join("\n")) }
    })
}

fn refused(output: String) -> ToolExecutionResult {
    ToolExecutionResult { output, full_output: None, is_error: true, guardrail_verdict: None }
}

fn appended(output: &mut String, parts: &[String]) {
    for part in parts {
        output.push_str("\n\n");
        output.push_str(part);
    }
}

/// `policy` with the turn tree's decisions in `start`: whether the turn may write and, when the flow chooses
/// them for the action, which guardrails run. An explicit profile override still applies last.
pub(crate) fn decided_policy(start: &TurnStart, policy: TurnPolicyBridge, config: &HarnessConfig) -> TurnPolicyBridge {
    let Some(writes) = start.writes else { return policy };
    let mode = if writes { PermissionMode::WorkspaceWrite } else { PermissionMode::ReadOnly };
    let mut chosen = TurnProfile::for_mode(mode, policy.profile.active_backend.clone());
    if let Some(guardrails) = &start.guardrails {
        chosen.active_guardrails = guardrails.clone();
    }
    let profile = config.turn_profile_override.apply_to(chosen);
    let mut decided = TurnPolicyBridge::from_profile_for_project(profile, &config.project_dir);
    decided.subagents_enabled = policy.subagents_enabled;
    decided.classifier = policy.classifier;
    decided
}

impl FlowTurn {
    /// Runs the flow's turn-start lane for a project that names a harness flow; `None` for one that does not.
    pub async fn open(project_dir: &Path, session_id: &str, prompt: &str, history: &[Message]) -> Result<Option<FlowTurn>> {
        let Some(harness) = FlowHarness::discover(project_dir, session_id).map_err(|failure| anyhow!("the project's flow could not start: {failure}"))? else {
            return Ok(None);
        };
        let start = harness.turn_start(prompt, last_reply(history.iter()).as_deref()).await.map_err(|failure| anyhow!("the project's flow failed: {failure}"))?;
        let reports = Mutex::new(start.reports.clone());
        Ok(Some(FlowTurn { harness, start, holds: 0, reports }))
    }

    /// The loop's policy with the turn tree's decisions: whether the turn may write and, when the flow chooses
    /// them for the action, which guardrails run. An explicit profile override still applies last.
    pub fn policy(&self, policy: TurnPolicyBridge, config: &HarnessConfig) -> TurnPolicyBridge {
        decided_policy(&self.start, policy, config)
    }

    /// Why the flow refused or stopped the turn before any model call, when it did.
    pub fn refusal(&self) -> Option<String> {
        self.start.stop.clone().or_else(|| self.start.refusal.clone())
    }

    pub fn context(&self) -> &[String] {
        &self.start.context
    }

    pub fn trace(&self) -> Value {
        json!({
            "flow": self.harness.flow_id,
            "action": self.start.action,
            "writes": self.start.writes,
            "guardrails": self.start.guardrails,
            "values": self.start.values,
            "checks_owed": self.start.checks_owed,
            "trees_deferred": self.start.trees_deferred,
            "live_model": self.harness.is_live(),
            "refused": self.refusal(),
        })
    }

    /// The `run_tree` tool, mounted only when the flow hands trees to the agent.
    pub fn tool_definition(&self) -> Option<ToolDefinition> {
        let trees = self.harness.agent_trees();
        if trees.is_empty() {
            return None;
        }
        let mut ids: Vec<String> = trees.into_iter().map(|tree| tree.tree_id).collect();
        ids.dedup();
        Some(ToolDefinition::new(
            ToolName::new(TREE_TOOL).unwrap(),
            format!("Run one of the project's decision trees and follow the directive it returns. Run a tree when you are told to. Trees: {}.", ids.join(", ")),
            json!({
                "type": "object",
                "properties": {
                    "tree_id": { "type": "string" },
                    "state": { "type": "object", "description": "The facts of this case, one field per input the tree names. A field may be {\"file\": path} to pass a file's text." },
                    "units": { "type": "array", "items": { "type": "object" }, "description": "For a tree that judges many items: one object per item, each with an \"id\"." }
                },
                "required": ["tree_id", "state"]
            }),
        ))
    }

    async fn run_tree(&self, call: &TraceToolCall) -> Result<ToolExecutionResult> {
        let Some(tree_id) = call.arguments.get("tree_id").and_then(Value::as_str) else {
            return Ok(refused(format!("{TREE_TOOL} needs a tree_id")));
        };
        let state: State = call.arguments.get("state").and_then(Value::as_object).map(|fields| fields.clone().into_iter().collect()).unwrap_or_default();
        let units = call.arguments.get("units").and_then(Value::as_array);
        let run = self.harness.run_tree(tree_id, &state, units.map(Vec::as_slice)).await.map_err(|failure| anyhow!("the project's flow failed: {failure}"))?;
        self.reports.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).extend(run.reports);
        Ok(ToolExecutionResult { output: run.text, full_output: None, is_error: run.is_error, guardrail_verdict: None })
    }

    /// One tool call under the flow: offered to it first, run by the loop's executor when it proceeds, and
    /// noted to it afterwards. A denial is the call's result, so the model reads the reason and adjusts.
    pub async fn execute(&self, executor: &mut WorkspaceToolExecutor, call: &TraceToolCall) -> Result<ToolExecutionResult> {
        if call.name == TREE_TOOL {
            return self.run_tree(call).await;
        }
        let (name, input) = flow_tool_event(call, &executor.config.project_dir);
        let event = ToolEvent { name: &name, input: &input };
        let before = self.harness.before_tool(&event).await.map_err(|failure| anyhow!("the project's flow failed: {failure}"))?;
        let context = match before {
            ToolGate::Proceed { context } => context,
            ToolGate::Deny { reason } => return Ok(refused(format!("[FLOW_DENIED] {reason}"))),
            ToolGate::Stop { reason } => return Err(anyhow!("the project's flow stopped the run: {reason}")),
        };
        let mut result = executor.execute(call).await;
        let note = self.harness.after_tool(&event, &result.output, result.is_error).await.map_err(|failure| anyhow!("the project's flow failed: {failure}"))?;
        if let Some(reason) = note.stop {
            return Err(anyhow!("the project's flow stopped the run: {reason}"));
        }
        appended(&mut result.output, &context);
        appended(&mut result.output, &note.context);
        appended(&mut result.output, &note.feedback);
        Ok(result)
    }

    /// What the flow sends a finished turn back with, if anything. It holds a turn at most once.
    pub async fn turn_end(&mut self, reply: &str) -> Result<Vec<String>> {
        let ended = self.harness.turn_end(reply, self.holds > 0).await.map_err(|failure| anyhow!("the project's flow failed: {failure}"))?;
        let mut kept = self.reports.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match ended {
            TurnEnd::Release { reports } => {
                kept.extend(reports);
                Ok(Vec::new())
            }
            TurnEnd::Retry { feedback, reports } => {
                kept.extend(reports);
                self.holds += 1;
                Ok(vec![feedback])
            }
            TurnEnd::Stop { reason, .. } => Err(anyhow!("the project's flow stopped the run: {reason}")),
        }
    }

    /// What the flow reported for the person running the turn, as a suffix of the final reply.
    pub fn report_suffix(&self) -> String {
        let reports = self.reports.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if reports.is_empty() {
            return String::new();
        }
        format!("\n\n[codebox] {}", reports.join("\n"))
    }
}
