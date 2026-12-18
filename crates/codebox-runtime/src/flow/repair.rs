//! The repair state of a session whose TreeJev broke, as TreeJev's `src/flow/repair.ts` keeps it: plain
//! text files in `<global>/repair/<session>/`, and the hook output that pauses the task for the repair.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::{Value, json};

use super::turn_record::{clean_session, read_turn};

pub const MAX_REPAIR_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RepairState {
    pub dir: PathBuf,
    pub reason: String,
    pub event: String,
    pub step_id: String,
    pub step_ids: Vec<String>,
    pub prompt: String,
    pub project_dir: String,
    pub attempts: u32,
    pub since_ms: u64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RepairDetails {
    pub reason: String,
    pub event: String,
    pub step_id: Option<String>,
    pub step_ids: Vec<String>,
    pub prompt: Option<String>,
    pub project_dir: PathBuf,
}

fn read_text(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn repair_dir(global: &Path, session_id: &str) -> PathBuf {
    global.join("repair").join(clean_session(session_id))
}

pub fn read_repair(global: &Path, session_id: &str, now_ms: u64) -> Option<RepairState> {
    let dir = repair_dir(global, session_id);
    if !dir.exists() {
        return None;
    }

    let mut prompt = read_text(&dir, "prompt");
    if prompt.is_empty()
        && let Ok(payload) = serde_json::from_str::<Value>(&read_text(&dir, "payload.json"))
        && let Some(text) = payload.get("prompt").and_then(Value::as_str)
    {
        prompt = text.to_string();
    }

    let steps = read_text(&dir, "steps");
    let step_ids = if steps.is_empty() {
        Vec::new()
    } else {
        steps.split('\n').map(str::to_string).collect()
    };

    Some(RepairState {
        dir: dir.clone(),
        reason: read_text(&dir, "reason"),
        event: read_text(&dir, "event"),
        step_id: read_text(&dir, "step"),
        step_ids,
        prompt,
        project_dir: read_text(&dir, "cwd"),
        attempts: read_text(&dir, "attempts").parse::<u32>().unwrap_or(0),
        since_ms: read_text(&dir, "since")
            .parse::<u64>()
            .ok()
            .filter(|&ms| ms != 0)
            .unwrap_or(now_ms),
    })
}

pub fn enter_repair(
    global: &Path,
    session_id: &str,
    details: &RepairDetails,
    now_ms: u64,
) -> Result<()> {
    let dir = repair_dir(global, session_id);
    let existing = dir.exists();
    fs::create_dir_all(&dir)?;

    fs::write(dir.join("reason"), &details.reason)?;
    fs::write(dir.join("event"), &details.event)?;
    fs::write(dir.join("step"), details.step_id.as_deref().unwrap_or(""))?;

    if existing {
        return Ok(());
    }

    let prompt = match details.prompt.as_deref() {
        Some(p) if !p.is_empty() => p.to_string(),
        _ => read_turn(global, &details.project_dir, session_id).prompt,
    };

    fs::write(dir.join("prompt"), prompt)?;
    fs::write(
        dir.join("cwd"),
        details.project_dir.as_os_str().as_encoded_bytes(),
    )?;
    fs::write(dir.join("steps"), details.step_ids.join("\n"))?;
    fs::write(dir.join("attempts"), "0")?;
    fs::write(dir.join("since"), now_ms.to_string())?;
    Ok(())
}

pub fn set_repair_attempts(state: &RepairState, attempts: u32) -> Result<()> {
    fs::write(state.dir.join("attempts"), attempts.to_string())?;
    Ok(())
}

pub fn clear_repair(global: &Path, session_id: &str) {
    let _ = fs::remove_dir_all(repair_dir(global, session_id));
}

pub fn repair_notice(reason: &str, agent: &str) -> String {
    let name = if agent == "agy" {
        "Antigravity"
    } else {
        "Claude"
    };
    format!("TreeJev is broken: {reason}. Your request is paused while {name} repairs it.")
}

pub fn repair_directive(reason: &str) -> String {
    format!(
        "TreeJev is broken: {reason}. Stop the task in progress and do not start or continue the request yet. Find the cause and fix it (TreeJev, this project's treejev/ folder, or a plugin the flow names). Do not remove or disable steps, trees or hooks to make it pass. Say what you changed. When you stop, the Stop hook checks TreeJev and hands the request back."
    )
}

pub fn repair_output(event: &str, reason: &str, agent: &str) -> Value {
    let directive = repair_directive(reason);
    let system_message = repair_notice(reason, agent);

    if agent == "agy" {
        if event == "UserPromptSubmit" || event == "SessionStart" {
            return json!({ "injectSteps": [{ "systemMessage": { "systemMessage": directive } }] });
        }
        if event == "PreToolUse" {
            return json!({ "decision": "deny", "reason": directive });
        }
        return json!({ "decision": "continue", "reason": directive });
    }

    if event == "UserPromptSubmit" || event == "SessionStart" {
        return json!({
            "hookSpecificOutput": { "hookEventName": event, "additionalContext": directive },
            "systemMessage": system_message
        });
    }
    if event == "PreToolUse" {
        return json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": directive
            },
            "systemMessage": system_message
        });
    }
    json!({
        "decision": "block",
        "reason": directive,
        "systemMessage": system_message
    })
}
