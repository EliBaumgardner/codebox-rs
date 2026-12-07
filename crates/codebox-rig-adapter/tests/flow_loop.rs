//! The project's flow inside the agent loop, end to end with a scripted model: the turn tree decides whether
//! the turn may write and its directive reaches the model, the gate tree denies a tool call, a post-tool step's
//! note is added to the tool result, a tree handed to the agent runs as the loop's own tool, and the flow sends
//! a finished turn back once. Every tree decides by a local match, so no decision model is called.

use async_trait::async_trait;
use codebox_rig_adapter::{
    run_multi_turn_agent_with_history, HarnessConfig, ModelTurnDriver, ModelTurnResponse, TraceToolCall, TurnPolicyBridge,
};
use codebox_runtime::{PermissionMode, TurnProfile};
use rig_core::completion::message::{Message, ToolResultContent, UserContent};
use rig_core::completion::ToolDefinition;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

static PROJECTS: AtomicUsize = AtomicUsize::new(0);

/// A model that replays scripted turns and records the tool names it was offered on each call.
struct RecordingDriver {
    turns: Mutex<VecDeque<ModelTurnResponse>>,
    offered: Mutex<Vec<Vec<String>>>,
}

impl RecordingDriver {
    fn new(turns: Vec<ModelTurnResponse>) -> Self {
        Self { turns: Mutex::new(turns.into()), offered: Mutex::new(Vec::new()) }
    }

    fn calls(&self) -> usize {
        self.offered.lock().unwrap().len()
    }
}

#[async_trait]
impl ModelTurnDriver for RecordingDriver {
    async fn next_turn(&self, _system_prompt: &str, _messages: &[Message], tools: &[ToolDefinition]) -> anyhow::Result<ModelTurnResponse> {
        self.offered.lock().unwrap().push(tools.iter().map(|tool| tool.name.to_string()).collect());
        self.turns.lock().unwrap().pop_front().ok_or_else(|| anyhow::anyhow!("the script has no turn left"))
    }
}

fn text(reply: &str) -> ModelTurnResponse {
    ModelTurnResponse { text: reply.into(), tool_calls: vec![], prompt_tokens: 10, completion_tokens: 5, ..Default::default() }
}

fn call(id: &str, name: &str, arguments: Value) -> ModelTurnResponse {
    let tool_calls = vec![TraceToolCall { id: id.into(), name: name.into(), arguments }];
    ModelTurnResponse { text: String::new(), tool_calls, prompt_tokens: 10, completion_tokens: 5, ..Default::default() }
}

fn user_texts(messages: &[Message]) -> Vec<String> {
    let mut out = Vec::new();
    for message in messages {
        let Message::User { content } = message else { continue };
        for item in content {
            match item {
                UserContent::Text(part) => out.push(part.text.clone()),
                UserContent::ToolResult(result) => {
                    for part in &result.content {
                        if let ToolResultContent::Text(part) = part {
                            out.push(part.text.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn action(id: &str, parent: &str, extra: Value) -> Value {
    let mut config = json!({"kind": "action", "description": id});
    config.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    json!({"id": id, "label": id, "parentId": parent, "position": {"x": 0, "y": 0}, "config": config})
}

fn matched(id: &str, field: &str, prefix: &str, yes: &str, no: &str) -> Value {
    json!({"id": id, "label": id, "position": {"x": 0, "y": 0}, "config": {
        "kind": "noul", "statement": id, "threshold": 0.5, "match": {"field": field, "prefix": prefix}, "trueChildId": yes, "falseChildId": no}})
}

fn tree(id: &str, root: Value, leaves: Vec<Value>) -> Value {
    let mut nodes = serde_json::Map::new();
    let root_id = root["id"].as_str().unwrap().to_string();
    for node in std::iter::once(root).chain(leaves) {
        nodes.insert(node["id"].as_str().unwrap().to_string(), node);
    }
    json!({"id": id, "name": id, "rootId": root_id, "edges": {}, "globalState": {}, "nodes": nodes})
}

fn default_flow() -> Value {
    json!({"id": "codebox_flow", "name": "Codebox flow", "lanes": {
        "UserPromptSubmit": {"steps": [{"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code"]}]},
        "PreToolUse": {"steps": [{"id": "gate", "label": "Gate", "kind": "tree", "treeId": "gate", "matcher": "Edit|Write"}]},
        "PostToolUse": {"steps": [{"id": "note", "label": "Note", "kind": "command", "matcher": "Bash", "command": "printf '{\"context\":\"post note for %s\"}' \"$TREEJEV_EVENT\""}]},
        "Stop": {"steps": [{"id": "finish", "label": "Finish", "kind": "tree", "treeId": "finish",
            "when": {"all": [{"path": "payload.stop_hook_active", "equals": false}]}}]},
    }})
}

fn project(flow: Option<Value>) -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("codebox-flow-loop-{}-{number}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let base = dir.join("tooling/treejev");
    fs::create_dir_all(base.join("trees")).unwrap();
    fs::create_dir_all(base.join("flows")).unwrap();
    let trees = [
        tree("turn", matched("isFix", "prompt", "fix", "code", "light"), vec![
            action("code", "isFix", json!({"directive": "Fix {{prompt}}.", "effects": {"delegate": [{"treeId": "helper", "instruction": "before you finish"}]}})),
            action("light", "isFix", json!({"directive": "Answer {{prompt}}."})),
        ]),
        tree("gate", matched("isWrite", "tool_name", "Write", "deny", "allow"), vec![
            action("deny", "isWrite", json!({"effects": {"block": "no writes with {{tool_name}}"}})),
            action("allow", "isWrite", json!({})),
        ]),
        tree("helper", json!({"id": "helped", "label": "helped", "position": {"x": 0, "y": 0}, "config": {"kind": "action", "description": "Helped", "effects": {"report": "helper ran"}}}), vec![]),
        tree("finish", matched("isDone", "reply", "done", "release", "hold"), vec![
            action("release", "isDone", json!({})),
            action("hold", "isDone", json!({"effects": {"block": "Say done first: {{reply}}"}})),
        ]),
    ];
    for graph in trees {
        fs::write(base.join("trees").join(format!("{}.json", graph["id"].as_str().unwrap())), graph.to_string()).unwrap();
    }
    fs::write(base.join("flows/codebox_flow.json"), flow.unwrap_or_else(default_flow).to_string()).unwrap();
    fs::write(base.join("config.json"), json!({"harnessFlows": {"codebox": "codebox_flow"}}).to_string()).unwrap();
    fs::write(dir.join(".treejev.json"), json!({"evaluationMode": "mock"}).to_string()).unwrap();
    dir.canonicalize().unwrap()
}

fn policy(mode: PermissionMode) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile(TurnProfile::for_mode(mode, "general"))
}

fn config(dir: &Path) -> HarnessConfig {
    static SET: std::sync::Once = std::sync::Once::new();
    let state = std::env::temp_dir().join(format!("codebox-flow-loop-state-{}", std::process::id()));
    SET.call_once(|| unsafe { std::env::set_var("CODEBOX_FLOW_STATE_DIR", &state) });
    let mut config = HarnessConfig::for_project(dir);
    config.allow_subagents = false;
    config
}

#[tokio::test]
async fn a_writing_turn_runs_under_the_flow_from_its_first_prompt_to_its_release() {
    let dir = project(None);
    let driver = RecordingDriver::new(vec![
        call("c1", "write_file", json!({"path": "a.txt", "content": "x"})),
        call("c2", "run_shell", json!({"command": "echo hi"})),
        text("all good"),
        call("c3", "run_tree", json!({"tree_id": "helper", "state": {}})),
        text("done"),
    ]);
    let mut messages = Vec::new();
    let run = run_multi_turn_agent_with_history(&driver, "writing", "fix the bug", config(&dir), policy(PermissionMode::ReadOnly), None, &mut messages)
        .await
        .unwrap();

    assert_eq!(run.policy.permission_mode, PermissionMode::WorkspaceWrite, "the turn tree's action is a writing one");
    let seen = user_texts(&messages);
    let opening = seen.iter().take_while(|part| !part.contains("FLOW_DENIED")).cloned().collect::<Vec<_>>().join("\n");
    assert!(opening.contains("Directive: Fix fix the bug."), "{opening}");
    assert!(opening.contains("Run tree helper (the run_tree tool, tree_id \"helper\") before you finish."), "{opening}");
    assert!(!seen.join("\n").contains("mcp__"), "nothing names an outside agent's tools");

    assert!(seen.iter().any(|part| part.contains("[FLOW_DENIED] no writes with Write")), "{seen:?}");
    assert!(!dir.join("a.txt").exists(), "the denied write did not happen");
    assert!(seen.iter().any(|part| part.contains("hi") && part.contains("post note for PostToolUse")), "{seen:?}");
    assert!(seen.iter().any(|part| part.contains("Tree helper was handed to you (before you finish) and was not run")), "{seen:?}");
    assert!(seen.iter().any(|part| part.contains("[TreeJev: helper | Final Action: helped]")), "{seen:?}");

    assert_eq!(run.stop_holds, 1);
    assert!(run.unresolved_stop_findings.is_empty());
    assert!(run.response.starts_with("done") && run.response.contains("[codebox] helper ran"), "{}", run.response);
    assert_eq!(driver.calls(), 5);
    assert!(driver.offered.lock().unwrap().iter().all(|tools| tools.iter().any(|name| name == "run_tree")), "the tree tool is in the catalog on every call");
}

#[tokio::test]
async fn a_reading_turn_cannot_write_and_is_sent_back_once_by_the_stop_tree() {
    let dir = project(None);
    let driver = RecordingDriver::new(vec![
        call("c1", "write_file", json!({"path": "a.txt", "content": "x"})),
        text("not yet"),
        text("done now"),
    ]);
    let mut messages = Vec::new();
    let run = run_multi_turn_agent_with_history(&driver, "reading", "what does this do", config(&dir), policy(PermissionMode::WorkspaceWrite), None, &mut messages)
        .await
        .unwrap();

    assert_eq!(run.policy.permission_mode, PermissionMode::ReadOnly, "the turn tree's action is not a writing one");
    assert!(!dir.join("a.txt").exists());
    let seen = user_texts(&messages);
    assert!(seen.iter().any(|part| part.contains("Directive: Answer what does this do.")), "{seen:?}");
    assert!(seen.iter().any(|part| part == "Say done first: not yet"), "{seen:?}");
    assert_eq!((run.stop_holds, run.response.starts_with("done now")), (1, true), "{}", run.response);
    let offered = driver.offered.lock().unwrap().clone();
    assert!(offered.iter().all(|tools| !tools.iter().any(|name| name == "write_file" || name == "edit_file" || name == "run_shell")), "{offered:?}");
    assert!(offered.iter().all(|tools| tools.iter().any(|name| name == "run_tree")), "the tree tool stays mounted so the catalog does not change between turns");
}

#[tokio::test]
async fn a_turn_the_flow_refuses_never_reaches_the_model() {
    let mut flow = default_flow();
    flow["lanes"]["UserPromptSubmit"]["steps"] = json!([{"id": "closed", "label": "Closed", "kind": "command", "command": "echo '{\"block\":\"no prompts today\"}'"}]);
    let dir = project(Some(flow));
    let driver = RecordingDriver::new(vec![]);
    let mut messages = Vec::new();
    let run = run_multi_turn_agent_with_history(&driver, "refused", "fix the bug", config(&dir), policy(PermissionMode::WorkspaceWrite), None, &mut messages)
        .await
        .unwrap();
    assert_eq!(run.response, "[codebox] The project's flow did not start this turn: no prompts today");
    assert_eq!((driver.calls(), run.turns_executed, messages.len()), (0, 0, 0));
}

#[tokio::test]
async fn a_broken_flow_ends_the_run_with_its_reason_and_a_project_without_one_runs_as_before() {
    let broken = json!({"id": "codebox_flow", "name": "Broken", "lanes": {
        "UserPromptSubmit": {"steps": [{"id": "turn", "label": "Turn", "kind": "tree", "treeId": "gone"}]}}});
    let dir = project(Some(broken));
    let driver = RecordingDriver::new(vec![text("hello")]);
    let mut messages = Vec::new();
    let failed = run_multi_turn_agent_with_history(&driver, "broken", "fix it", config(&dir), policy(PermissionMode::ReadOnly), None, &mut messages).await;
    let Err(error) = failed else { panic!("a broken flow is an error") };
    let reason = format!("{error:#}");
    assert!(reason.contains("the project's flow failed") && reason.contains("gone"), "{reason}");
    assert_eq!(driver.calls(), 0);

    let plain = project(None);
    fs::write(plain.join("tooling/treejev/config.json"), json!({"activeFlow": "codebox_flow"}).to_string()).unwrap();
    let driver = RecordingDriver::new(vec![text("hello")]);
    let run = run_multi_turn_agent_with_history(&driver, "plain", "fix it", config(&plain), policy(PermissionMode::ReadOnly), None, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!((run.response.as_str(), run.policy.permission_mode), ("hello", PermissionMode::ReadOnly));
    assert!(!plain.join(".codebox").exists(), "the loop writes nothing into a project for its flow");
}

#[tokio::test]
async fn two_writing_turns_run_the_checks_the_flow_chose_for_their_actions() {
    let chosen = json!({"id": "codebox_flow", "name": "Guardrails", "lanes": {"UserPromptSubmit": {"steps": [
        {"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code", "light"], "guardrails": {"code": ["shell_writes"], "light": []}},
    ]}}});
    let dir = project(Some(chosen));
    let engine = dir.join("Source/Engine.cpp");
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join("Source")).unwrap();
    fs::write(dir.join("CMakeLists.txt"), "project(x)\n").unwrap();
    fs::write(&engine, "int one = 1;\n").unwrap();
    let appending = || {
        RecordingDriver::new(vec![
            call("s1", "run_shell", json!({"command": "echo '// x' >> Source/Engine.cpp"})),
            text("done"),
            call("s2", "run_tree", json!({"tree_id": "helper", "state": {}})),
            text("done"),
        ])
    };
    let lines = || fs::read_to_string(&engine).unwrap().lines().count();

    let fixing = run_multi_turn_agent_with_history(&appending(), "guarded", "fix the engine", config(&dir), policy(PermissionMode::ReadOnly), None, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!(fixing.policy.profile.active_guardrails, vec!["shell_writes".to_string()]);
    assert_eq!((fixing.guardrail_interventions, lines()), (1, 1), "the code action's turn refuses the shell write");

    let tidying = run_multi_turn_agent_with_history(&appending(), "unguarded", "tidy the engine", config(&dir), policy(PermissionMode::ReadOnly), None, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!(tidying.policy.permission_mode, PermissionMode::WorkspaceWrite);
    assert!(tidying.policy.profile.active_guardrails.is_empty());
    assert_eq!((tidying.guardrail_interventions, lines()), (0, 2), "the light action's turn runs no check, so the same command writes");

    let again = run_multi_turn_agent_with_history(&appending(), "guarded-again", "fix the engine again", config(&dir), policy(PermissionMode::ReadOnly), None, &mut Vec::new())
        .await
        .unwrap();
    assert_eq!((again.guardrail_interventions, lines()), (1, 2), "the same action runs the same checks");
}
