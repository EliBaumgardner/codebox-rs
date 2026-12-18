//! What a lane's steps produced and the hook JSON it becomes, as TreeJev's `src/flow/hook-output.ts`
//! writes it for Claude Code and for Antigravity.

use indexmap::IndexMap;
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaneOutcome {
    pub context: Vec<String>,
    pub blocks: Vec<String>,
    pub reports: Vec<String>,
    pub values: IndexMap<String, Value>,
    pub stop_reason: Option<String>,
    pub suppressed_reports: usize,
}

fn joined(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|part| !part.trim().is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn non_empty_str(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|s| !s.is_empty())
}

fn split_reports_and_blocks<'a>(
    event: &str,
    outcome: &'a LaneOutcome,
    stop_hook_active: bool,
) -> (Vec<String>, &'a [String]) {
    let mut reports = outcome.reports.clone();
    let mut blocks = outcome.blocks.as_slice();
    if event == "Stop" && stop_hook_active && !blocks.is_empty() {
        reports.extend(blocks.iter().cloned());
        blocks = &[];
    }
    (reports, blocks)
}

pub fn merge_command_output(outcome: &mut LaneOutcome, stdout: &str) {
    let text = stdout.trim();
    if text.is_empty() {
        return;
    }

    let parsed = if text.starts_with('{') {
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => Some(map),
            _ => None,
        }
    } else {
        None
    };

    let Some(parsed) = parsed else {
        outcome.context.push(text.to_string());
        return;
    };

    let empty = Map::new();
    let specific = parsed
        .get("hookSpecificOutput")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    if let Some(Value::String(s)) = specific.get("additionalContext") {
        outcome.context.push(s.clone());
    }
    if specific.get("permissionDecision").and_then(Value::as_str) == Some("deny") {
        let reason = non_empty_str(specific.get("permissionDecisionReason")).unwrap_or("denied");
        outcome.blocks.push(reason.to_string());
    }
    if parsed.get("decision").and_then(Value::as_str) == Some("block") {
        let reason = non_empty_str(parsed.get("reason")).unwrap_or("blocked");
        outcome.blocks.push(reason.to_string());
    }
    if let Some(Value::String(s)) = parsed.get("systemMessage") {
        outcome.reports.push(s.clone());
        if parsed.get("suppressOutput").and_then(Value::as_bool) == Some(true) {
            outcome.suppressed_reports += 1;
        }
    }
    if parsed.get("continue").and_then(Value::as_bool) == Some(false) {
        let reason =
            non_empty_str(parsed.get("stopReason")).unwrap_or("A flow command stopped the session");
        outcome.stop_reason = Some(reason.to_string());
    }
    if let Some(Value::String(s)) = parsed.get("context") {
        outcome.context.push(s.clone());
    }
    if let Some(Value::String(s)) = parsed.get("block") {
        outcome.blocks.push(s.clone());
    }
    if let Some(Value::String(s)) = parsed.get("report") {
        outcome.reports.push(s.clone());
    }
    if let Some(Value::Object(set_map)) = parsed.get("set") {
        for (k, v) in set_map {
            outcome.values.insert(k.clone(), v.clone());
        }
    }
}

pub fn to_hook_output(event: &str, outcome: &LaneOutcome, stop_hook_active: bool) -> Value {
    let mut output = Map::new();
    let (reports, blocks) = split_reports_and_blocks(event, outcome, stop_hook_active);

    if let Some(ref stop_reason) = outcome.stop_reason
        && !stop_reason.is_empty()
    {
        output.insert("continue".to_string(), Value::Bool(false));
        output.insert("stopReason".to_string(), Value::String(stop_reason.clone()));
    }

    let context = joined(&outcome.context);
    let reason = joined(blocks);

    if event == "PreToolUse" {
        let mut specific = Map::new();
        specific.insert(
            "hookEventName".to_string(),
            Value::String("PreToolUse".to_string()),
        );
        if !reason.is_empty() {
            specific.insert(
                "permissionDecision".to_string(),
                Value::String("deny".to_string()),
            );
            specific.insert(
                "permissionDecisionReason".to_string(),
                Value::String(reason),
            );
        }
        if !context.is_empty() {
            specific.insert("additionalContext".to_string(), Value::String(context));
        }
        if specific.len() > 1 {
            output.insert("hookSpecificOutput".to_string(), Value::Object(specific));
        }
    } else {
        if !reason.is_empty() && event != "SessionStart" {
            output.insert("decision".to_string(), Value::String("block".to_string()));
            output.insert("reason".to_string(), Value::String(reason));
        }
        if !context.is_empty() && event != "Stop" {
            let mut specific = Map::new();
            specific.insert(
                "hookEventName".to_string(),
                Value::String(event.to_string()),
            );
            specific.insert("additionalContext".to_string(), Value::String(context));
            output.insert("hookSpecificOutput".to_string(), Value::Object(specific));
        }
    }

    if !reports.is_empty() {
        output.insert(
            "systemMessage".to_string(),
            Value::String(reports.join("\n")),
        );
    }
    if !reports.is_empty() && outcome.suppressed_reports == reports.len() {
        output.insert("suppressOutput".to_string(), Value::Bool(true));
    }
    Value::Object(output)
}

pub fn to_antigravity_hook_output(
    event: &str,
    outcome: &LaneOutcome,
    stop_hook_active: bool,
) -> Value {
    let (reports, blocks) = split_reports_and_blocks(event, outcome, stop_hook_active);

    let context = joined(&outcome.context);
    let blocks_reason = joined(blocks);
    let reason = if !blocks_reason.is_empty() {
        blocks_reason
    } else {
        outcome
            .stop_reason
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_string()
    };

    if event == "PreToolUse" {
        if !reason.is_empty() {
            return json!({
                "decision": "deny",
                "reason": reason,
            });
        }
        return json!({
            "decision": "allow",
        });
    }

    if event == "PostToolUse" {
        return json!({});
    }

    if event == "Stop" {
        if !reason.is_empty() {
            return json!({
                "decision": "continue",
                "reason": reason,
            });
        }
        return json!({});
    }

    if event == "SessionStart" {
        let text = if !reports.is_empty() {
            reports.join("\n")
        } else {
            context
        };
        if !text.is_empty() {
            return json!({
                "injectSteps": [
                    {
                        "systemMessage": {
                            "systemMessage": text,
                        },
                    },
                ],
            });
        }
        return json!({});
    }

    let mut message_parts = Vec::new();
    if !context.is_empty() {
        message_parts.push(context);
    }
    if !reason.is_empty() {
        message_parts.push(reason);
    }
    if !reports.is_empty() {
        message_parts.extend(reports);
    }

    if !message_parts.is_empty() {
        return json!({
            "injectSteps": [
                {
                    "ephemeralMessage": message_parts.join("\n\n"),
                },
            ],
        });
    }

    json!({})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_order_matches_ts() {
        let mut outcome = LaneOutcome {
            stop_reason: Some("halt".to_string()),
            ..LaneOutcome::default()
        };
        outcome.blocks.push("why".to_string());
        outcome.context.push("ctx".to_string());
        outcome.reports.push("msg".to_string());
        outcome.suppressed_reports = 1;

        let pre = to_hook_output("PreToolUse", &outcome, false);
        assert_eq!(
            serde_json::to_string(&pre).unwrap(),
            r#"{"continue":false,"stopReason":"halt","hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"why","additionalContext":"ctx"},"systemMessage":"msg","suppressOutput":true}"#
        );

        let post = to_hook_output("PostToolUse", &outcome, false);
        assert_eq!(
            serde_json::to_string(&post).unwrap(),
            r#"{"continue":false,"stopReason":"halt","decision":"block","reason":"why","hookSpecificOutput":{"hookEventName":"PostToolUse","additionalContext":"ctx"},"systemMessage":"msg","suppressOutput":true}"#
        );
    }
}
