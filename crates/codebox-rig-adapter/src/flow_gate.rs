//! The project's flow in the harness's words: a tool call as the flow's matchers and conditions name it, the
//! reply a turn starts from, and the turn's policy as the flow's turn tree decides it. The flow plugin on Rig's
//! kernel asks the flow at each point of a turn; these are what it asks with and what it does with the answer.

use std::path::Path;

use codebox_runtime::flow::TurnStart;
use codebox_runtime::{PermissionMode, TurnProfile};
use rig_core::completion::message::{AssistantContent, Message};
use serde_json::{Value, json};

use crate::config::HarnessConfig;
use crate::{TraceToolCall, TurnPolicyBridge};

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
        let absolute = if given.is_absolute() {
            given.to_path_buf()
        } else {
            project_dir.join(given)
        };
        fields.insert("file_path".to_string(), json!(absolute.to_string_lossy()));
    }
    (name.to_string(), input)
}

/// The agent's most recent reply in the session's history, which a turn tree may read.
pub(crate) fn last_reply<'a>(
    history: impl DoubleEndedIterator<Item = &'a Message>,
) -> Option<String> {
    history.rev().find_map(|message| {
        let Message::Assistant(assistant) = message else {
            return None;
        };
        let parts: Vec<&str> = assistant
            .content
            .iter()
            .filter_map(|part| match part {
                AssistantContent::Text(text) => Some(text.text.as_str()),
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join("\n"))
        }
    })
}

/// `policy` with the turn tree's decisions in `start`: whether the turn may write and, when the flow chooses
/// them for the action, which guardrails run. An explicit profile override still applies last.
pub(crate) fn decided_policy(
    start: &TurnStart,
    policy: TurnPolicyBridge,
    config: &HarnessConfig,
) -> TurnPolicyBridge {
    let Some(writes) = start.writes else {
        return policy;
    };
    let mode = if writes {
        PermissionMode::WorkspaceWrite
    } else {
        PermissionMode::ReadOnly
    };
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
