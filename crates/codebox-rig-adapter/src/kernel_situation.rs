//! Situation rules: a turn profile may give a message for the model to read when the conversation has just
//! entered a situation, such as "after a failed public check". A rule changes only the requests made in its
//! situation, so a candidate built of rules is reached only by the stored runs that met that situation and
//! the reach evaluation pays for nothing else (generation-cost.md, Phase 6).
//!
//! The situation is read from the tool calls and results in the conversation, with the same definitions the
//! evaluator's `reach.state` uses, so a rule fires exactly where the evaluator says a run was:
//!
//! - `tools_no_edit`: tools ran and no file has been edited yet
//! - `edit_unchecked`: a file was edited and `check.sh` has not run since
//! - `edit_public_fail`: `check.sh` ran after the last edit and failed
//! - `edit_public_pass_finding`: it passed and a post-edit check reported a finding
//! - `edit_public_pass_clean`: it passed with no finding
//!
//! The message is added to the outgoing copy of the request only, as the public-check correction's is, and
//! only on the request right after the tool results that entered the situation.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use rig_core::completion::message::{AssistantContent, Message, ToolResultContent, UserContent};
use rig_core::conversation::{Author, Entry};
use rig_ecs::prelude::*;

/// The situations a rule can name.
pub const SITUATIONS: [&str; 5] = [
    "tools_no_edit",
    "edit_unchecked",
    "edit_public_fail",
    "edit_public_pass_finding",
    "edit_public_pass_clean",
];

/// The author a rule's message is written under.
pub const RULE_AUTHOR: &str = "situation-rule";

/// The rules of the run's turn profile: situation to message.
#[derive(Resource, Clone, Debug, Default)]
pub struct SituationRules(pub BTreeMap<String, String>);

/// Whether a shell result shows the public check passing. `echo "exit=$?"` after a failed check still ends
/// with exit code 0, so a non-zero `exit=` printed by the command counts as a failure.
pub fn check_passed(text: &str) -> bool {
    if !text.contains("[exit code 0]") {
        return false;
    }
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find("exit=") {
        let at = from + i;
        let boundary = at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        if boundary && bytes.get(at + 5).is_some_and(|b| (b'1'..=b'9').contains(b)) {
            return false;
        }
        from = at + 5;
    }
    true
}

fn result_text(content: &[ToolResultContent]) -> String {
    content
        .iter()
        .map(|item| match item {
            ToolResultContent::Text(text) => text.text.clone(),
            ToolResultContent::Json { value, .. } => value.to_string(),
            _ => String::new(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The situation the conversation is in, or None before any tool has run.
pub fn situation(messages: &[Arc<Message>]) -> Option<&'static str> {
    // (call id, tool name, arguments) in order, and each call's result.
    let mut calls = Vec::new();
    let mut results = HashMap::new();
    for message in messages {
        match message.as_ref() {
            Message::Assistant(reply) => {
                for block in &reply.content {
                    if let AssistantContent::ToolCall(call) = block {
                        calls.push((
                            call.id.to_string(),
                            call.function.name.to_string(),
                            serde_json::Value::Object(call.function.arguments.clone()).to_string(),
                        ));
                    }
                }
            }
            Message::User { content } => {
                for part in content {
                    if let UserContent::ToolResult(result) = part {
                        results.insert(result.call.to_string(), result_text(&result.content));
                    }
                }
            }
            _ => {}
        }
    }
    let answered: Vec<_> = calls.iter().filter(|(id, ..)| results.contains_key(id)).collect();
    if answered.is_empty() {
        return None;
    }
    let Some(edit) = answered
        .iter()
        .rposition(|(_, name, _)| matches!(name.as_str(), "edit" | "write"))
    else {
        return Some("tools_no_edit");
    };
    let mut check = None;
    // The post-edit check reports on the edit's own result.
    let mut finding = results[&answered[edit].0].contains("POST_EDIT_CHECK");
    for (id, name, arguments) in &answered[edit + 1..] {
        let text = &results[id];
        finding |= text.contains("POST_EDIT_CHECK");
        if name == "shell" && arguments.contains("check.sh") {
            check = Some(text);
        }
    }
    Some(match check {
        None => "edit_unchecked",
        Some(text) if !check_passed(text) => "edit_public_fail",
        Some(_) if finding => "edit_public_pass_finding",
        Some(_) => "edit_public_pass_clean",
    })
}

/// The message for the request about to be sent, when its last tool results entered a situation with a rule.
pub fn rule_for<'r>(rules: &'r SituationRules, messages: &[Arc<Message>]) -> Option<&'r str> {
    let last_reply = messages
        .iter()
        .rposition(|m| matches!(m.as_ref(), Message::Assistant(_)))?;
    let now = situation(messages)?;
    if situation(&messages[..last_reply]) == Some(now) {
        return None;
    }
    rules.0.get(now).map(String::as_str)
}

type Outgoing<'w, 's> = Query<'w, 's, &'static mut ModelRequest, (Added<Admitted>, With<TurnCall>)>;

/// Adds a rule's message to each outgoing request that has just entered the rule's situation.
pub fn apply_rules(rules: Res<SituationRules>, mut calls: Outgoing) {
    if rules.0.is_empty() {
        return;
    }
    for mut call in &mut calls {
        let Some(history) = &call.history else { continue };
        let Some(text) = rule_for(&rules, history.messages()).map(str::to_owned) else {
            continue;
        };
        if let Some(history) = &mut call.history {
            let author = Author::plugin(RULE_AUTHOR);
            let header = author.header().unwrap_or_default();
            history.push(Entry::new(Message::user(format!("{header}{text}"))).by(author));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rig_core::completion::message::{CallId, ToolCall, ToolFunction, ToolName};

    fn call(id: &str, name: &str, args: serde_json::Value) -> Arc<Message> {
        let function = ToolFunction::new(ToolName::new(name).unwrap(), args);
        Arc::new(Message::from(vec![AssistantContent::ToolCall(ToolCall::from_wire(id, function))]))
    }

    fn result(id: &str, name: &str, text: &str) -> Arc<Message> {
        Arc::new(Message::tool_result(CallId::from_wire(id), ToolName::new(name).unwrap(), text))
    }

    #[test]
    fn the_situation_follows_the_last_edit_and_the_check_after_it() {
        let shell = |c: &str| serde_json::json!({"command": c});
        let mut m = vec![Arc::new(Message::user("fix it"))];
        assert_eq!(situation(&m), None);
        m.extend([call("a", "read", serde_json::json!({"path": "x.cpp"})), result("a", "read", "int x;")]);
        assert_eq!(situation(&m), Some("tools_no_edit"));
        m.extend([call("b", "edit", serde_json::json!({})), result("b", "edit", "ok")]);
        assert_eq!(situation(&m), Some("edit_unchecked"));
        m.extend([call("c", "shell", shell("sh check.sh; echo \"exit=$?\"")), result("c", "shell", "exit=23\n[exit code 0]")]);
        assert_eq!(situation(&m), Some("edit_public_fail"));
        m.extend([call("d", "edit", serde_json::json!({})), result("d", "edit", "ok [POST_EDIT_CHECK] unused")]);
        assert_eq!(situation(&m), Some("edit_unchecked"));
        m.extend([call("e", "shell", shell("sh check.sh")), result("e", "shell", "ok\n[exit code 0]")]);
        assert_eq!(situation(&m), Some("edit_public_pass_finding"));
        m.extend([call("f", "write", serde_json::json!({})), result("f", "write", "ok")]);
        m.extend([call("g", "shell", shell("sh check.sh")), result("g", "shell", "[exit code 0]")]);
        assert_eq!(situation(&m), Some("edit_public_pass_clean"));
    }

    #[test]
    fn a_rule_fires_once_on_entering_its_situation() {
        let rules = SituationRules(BTreeMap::from([("edit_public_fail".into(), "Read the failure first.".into())]));
        let shell = serde_json::json!({"command": "sh check.sh"});
        let mut m = vec![Arc::new(Message::user("fix it"))];
        m.extend([call("b", "edit", serde_json::json!({})), result("b", "edit", "ok")]);
        assert_eq!(rule_for(&rules, &m), None);
        m.extend([call("c", "shell", shell.clone()), result("c", "shell", "error\n[exit code 1]")]);
        assert_eq!(rule_for(&rules, &m), Some("Read the failure first."));
        m.extend([call("d", "read", serde_json::json!({})), result("d", "read", "int x;")]);
        assert_eq!(rule_for(&rules, &m), None, "still failing: no second message");
    }

    #[test]
    fn a_printed_nonzero_exit_is_a_failure() {
        assert!(check_passed("ok\n[exit code 0]"));
        assert!(!check_passed("exit=2\n[exit code 0]"));
        assert!(check_passed("no_exit=1 is text\n[exit code 0]"));
        assert!(check_passed("exit=0\n[exit code 0]"));
        assert!(!check_passed("[exit code 1]"));
    }
}
