//! Wiring tests for the harness lifecycle: repository directives and session state in the user
//! turn, profile-driven guardrails, post-edit checks, the Stop gate, the mid-turn tool refresh on
//! `change_directory`, the AST orphaned-caller check, and the two subagent tools.

use async_trait::async_trait;
use codebox_rig_adapter::{
    reply_path_problems, run_multi_turn_agent, run_multi_turn_agent_with_history, HarnessConfig,
    ModelTurnDriver, ModelTurnResponse, ScriptedDriver, SubagentFactory, TraceToolCall,
    TurnPolicyBridge, TurnProfileOverride, MAX_STOP_HOLDS,
};
use codebox_runtime::{PermissionMode, TurnProfile, GUARD_STOP_GATES};
use rig_core::completion::message::{Message, ToolResultContent, UserContent};
use rig_core::completion::ToolDefinition;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn scratch(tag: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("codebox_wiring_{tag}_{stamp}"));
    fs::create_dir_all(&dir).unwrap();
    fs::canonicalize(&dir).unwrap()
}

fn text(t: &str) -> ModelTurnResponse {
    ModelTurnResponse {
        text: t.into(),
        tool_calls: vec![],
        prompt_tokens: 10,
        completion_tokens: 5,
        ..Default::default()
    }
}

fn call(id: &str, name: &str, arguments: serde_json::Value) -> ModelTurnResponse {
    ModelTurnResponse {
        text: String::new(),
        tool_calls: vec![TraceToolCall {
            id: id.into(),
            name: name.into(),
            arguments,
        }],
        prompt_tokens: 10,
        completion_tokens: 5,
        ..Default::default()
    }
}

fn user_texts(messages: &[Message]) -> Vec<String> {
    let mut out = Vec::new();
    for m in messages {
        if let Message::User { content } = m {
            for item in content {
                match item {
                    UserContent::Text(t) => out.push(t.text.clone()),
                    UserContent::ToolResult(tr) => {
                        for c in &tr.content {
                            if let ToolResultContent::Text(t) = c {
                                out.push(t.text.clone());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    out
}

/// What the model was shown on one call: the tool names and every user-side text.
#[derive(Debug, Clone)]
struct Seen {
    tools: Vec<String>,
    user_texts: Vec<String>,
}

struct Recording {
    inner: ScriptedDriver,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Recording {
    fn new(turns: Vec<ModelTurnResponse>) -> (Self, Arc<Mutex<Vec<Seen>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                inner: ScriptedDriver::new(turns),
                seen: seen.clone(),
            },
            seen,
        )
    }
}

#[async_trait]
impl ModelTurnDriver for Recording {
    async fn next_turn(
        &self,
        system_prompt: &str,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> anyhow::Result<ModelTurnResponse> {
        self.seen.lock().unwrap().push(Seen {
            tools: tools.iter().map(|t| t.name.to_string()).collect(),
            user_texts: user_texts(messages),
        });
        self.inner.next_turn(system_prompt, messages, tools).await
    }
}

fn write_policy(dir: &Path) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile_for_project(
        TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx"),
        dir,
    )
}

fn read_policy(dir: &Path) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile_for_project(
        TurnProfile::for_mode(PermissionMode::ReadOnly, "general"),
        dir,
    )
}

fn cxx_project(tag: &str, source: &str) -> PathBuf {
    let dir = scratch(tag);
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join("Source")).unwrap();
    fs::write(dir.join("CMakeLists.txt"), "project(x)\n").unwrap();
    fs::write(dir.join("Source/Engine.cpp"), source).unwrap();
    dir
}

#[tokio::test]
async fn directives_and_session_state_reach_the_model_once_per_conversation() {
    let dir = scratch("directives");
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::write(dir.join("CLAUDE.md"), "House rule: never use ternary operators.\n").unwrap();
    let (driver, seen) = Recording::new(vec![text("first"), text("second")]);
    let mut history = Vec::new();

    for prompt in ["what is this repo?", "and its rules?"] {
        run_multi_turn_agent_with_history(
            &driver,
            "sess-directives",
            prompt,
            HarnessConfig::for_project(&dir),
            read_policy(&dir),
            None,
            &mut history,
        )
        .await
        .unwrap();
    }

    let first = &seen.lock().unwrap()[0];
    assert!(first
        .user_texts
        .iter()
        .any(|t| t.starts_with("[PROJECT_DIRECTIVES") && t.contains("never use ternary operators")));
    let all = user_texts(&history);
    assert_eq!(all.iter().filter(|t| t.starts_with("[PROJECT_DIRECTIVES")).count(), 1);
    assert_eq!(all.iter().filter(|t| t.starts_with("[SESSION_STATE")).count(), 1);
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn post_edit_check_flags_and_stop_gate_holds_until_the_cxx_finding_is_fixed() {
    let dir = cxx_project("stopgate", "int Engine::pick(int a) {\n    return a;\n}\n");
    let (driver, seen) = Recording::new(vec![
        call(
            "e1",
            "edit_file",
            json!({"path": "Source/Engine.cpp", "old_text": "    return a;", "new_text": "    return a > 0 ? a : 0;"}),
        ),
        text("Done."),
        call(
            "e2",
            "edit_file",
            json!({"path": "Source/Engine.cpp", "old_text": "    return a > 0 ? a : 0;", "new_text": "    if (a > 0) {\n        return a;\n    }\n    return 0;"}),
        ),
        text("Fixed."),
    ]);

    let res = run_multi_turn_agent(
        &driver,
        "sess-stop",
        "clamp pick at zero",
        HarnessConfig::for_project(&dir),
        write_policy(&dir),
        None,
    )
    .await
    .unwrap();

    let seen = seen.lock().unwrap();
    assert!(seen[1].user_texts.iter().any(|t| t.contains("[POST_EDIT_CHECK]") && t.contains("ternary")));
    assert!(seen[2].user_texts.iter().any(|t| t.starts_with("[STOP_GATE]")));
    assert_eq!(res.stop_holds, 1);
    assert!(res.unresolved_stop_findings.is_empty());
    assert_eq!(res.response, "Fixed.\n\n[codebox] Stop checks passed after 1 hold(s).");
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn stop_gate_releases_with_its_findings_after_the_hold_limit() {
    let dir = cxx_project("stopgate_limit", "int Engine::pick(int a) {\n    return a;\n}\n");
    let driver = ScriptedDriver::new(vec![
        call(
            "e1",
            "edit_file",
            json!({"path": "Source/Engine.cpp", "old_text": "    return a;", "new_text": "    return a > 0 ? a : 0;"}),
        ),
        text("Done."),
        text("Done."),
        text("Done."),
    ]);
    let res = run_multi_turn_agent(
        &driver,
        "sess-stop-limit",
        "clamp pick at zero",
        HarnessConfig::for_project(&dir),
        write_policy(&dir),
        None,
    )
    .await
    .unwrap();
    assert_eq!(res.stop_holds, MAX_STOP_HOLDS);
    assert_eq!(res.unresolved_stop_findings.len(), 1);
    assert!(res.response.contains("[codebox] Stop checks still failing"));
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn reply_citations_off_disk_hold_the_reply_once() {
    let dir = scratch("replypaths");
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn alpha() {}\npub fn beta() {}\n").unwrap();

    let problems = reply_path_problems(
        &dir,
        "See `src/lib.rs:2`, lib.rs:1, src/missing.rs:4, src/lib.rs:40 and https://example.com:443/x.",
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].contains("src/missing.rs:4") && problems[0].contains("not on disk"));
    assert!(problems[1].contains("src/lib.rs:40") && problems[1].contains("2 lines"));

    let driver = ScriptedDriver::new(vec![text("beta is at src/lib.rs:40"), text("beta is at src/lib.rs:2")]);
    let res = run_multi_turn_agent(
        &driver,
        "sess-paths",
        "where is beta",
        HarnessConfig::for_project(&dir),
        read_policy(&dir),
        None,
    )
    .await
    .unwrap();
    assert_eq!(res.stop_holds, 1);
    assert_eq!(
        res.response,
        "beta is at src/lib.rs:2\n\n[codebox] Stop checks passed after 1 hold(s)."
    );
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn change_directory_mounts_cxx_tools_and_delivers_directives_in_the_same_turn() {
    let dir = scratch("chdir");
    fs::write(dir.join("README.md"), "plain\n").unwrap();
    let engine = dir.join("engine");
    fs::create_dir_all(&engine).unwrap();
    fs::write(engine.join("CMakeLists.txt"), "project(e)\n").unwrap();
    fs::write(engine.join("CLAUDE.md"), "Engine rule: Core has no JUCE.\n").unwrap();

    let (driver, seen) = Recording::new(vec![
        call("d1", "change_directory", json!({"path": "engine"})),
        text("moved"),
    ]);
    let res = run_multi_turn_agent(
        &driver,
        "sess-chdir",
        "go to the engine",
        HarnessConfig::for_project(&dir),
        read_policy(&dir),
        None,
    )
    .await
    .unwrap();

    let seen = seen.lock().unwrap();
    assert!(!seen[0].tools.contains(&"run_gates".to_string()));
    assert!(seen[1].tools.contains(&"run_gates".to_string()));
    assert!(seen[1]
        .user_texts
        .iter()
        .any(|t| t.contains("[PROJECT_DIRECTIVES") && t.contains("Core has no JUCE")));
    assert!(res.policy.cxx_backend_enabled);
    assert_eq!(res.policy.profile.active_backend, "cxx");
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn shell_writes_into_source_are_refused_only_while_the_guard_is_active() {
    let dir = cxx_project("shell", "int Engine::pick(int a) {\n    return a;\n}\n");
    let original = fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap();
    let append = || {
        ScriptedDriver::new(vec![
            call("s1", "run_shell", json!({"command": "echo '// x' >> Source/Engine.cpp"})),
            text("done"),
        ])
    };

    let guarded = run_multi_turn_agent(
        &append(),
        "sess-shell",
        "append",
        HarnessConfig::for_project(&dir),
        write_policy(&dir),
        None,
    )
    .await
    .unwrap();
    assert_eq!(guarded.guardrail_interventions, 1);
    assert_eq!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(), original);

    let mut unguarded_profile = TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx");
    unguarded_profile.active_guardrails.clear();
    let unguarded = run_multi_turn_agent(
        &append(),
        "sess-shell-off",
        "append",
        HarnessConfig::for_project(&dir),
        TurnPolicyBridge::from_profile_for_project(unguarded_profile, &dir),
        None,
    )
    .await
    .unwrap();
    assert_eq!(unguarded.guardrail_interventions, 0);
    assert!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap().contains("// x"));
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn orphaned_caller_check_counts_calls_from_the_syntax_tree() {
    let node = "void Node::rebalance() {\n    step();\n}\n\nvoid Node::tick() {\n    rebalance();\n}\n";
    let removal = json!({
        "path": "Source/Node.cpp",
        "old_text": "void Node::rebalance() {\n    step();\n}\n\n",
        "new_text": ""
    });

    let called = cxx_project("orphan_called", "int x;\n");
    fs::write(called.join("Source/Node.cpp"), node).unwrap();
    let res = run_multi_turn_agent(
        &ScriptedDriver::new(vec![call("r1", "edit_file", removal.clone()), text("done")]),
        "sess-orphan-1",
        "remove rebalance",
        HarnessConfig::for_project(&called),
        write_policy(&called),
        None,
    )
    .await
    .unwrap();
    assert_eq!(res.guardrail_interventions, 1, "tick() still calls rebalance()");
    assert_eq!(fs::read_to_string(called.join("Source/Node.cpp")).unwrap(), node);

    let mentioned = cxx_project(
        "orphan_mentioned",
        "// rebalance() used to run here\nconst char* label = \"rebalance()\";\n",
    );
    fs::write(
        mentioned.join("Source/Node.cpp"),
        "void Node::rebalance() {\n    step();\n}\n\nvoid Node::tick() {\n    step();\n}\n",
    )
    .unwrap();
    let res = run_multi_turn_agent(
        &ScriptedDriver::new(vec![call("r2", "edit_file", removal), text("done")]),
        "sess-orphan-2",
        "remove rebalance",
        HarnessConfig::for_project(&mentioned),
        write_policy(&mentioned),
        None,
    )
    .await
    .unwrap();
    assert_eq!(
        res.guardrail_interventions, 0,
        "a comment and a string literal naming rebalance() are not callers"
    );
    let _ = fs::remove_dir_all(&called);
    let _ = fs::remove_dir_all(&mentioned);
}

/// A subagent driver that answers every request with one fixed reply and records what it saw.
struct ChildDriver {
    reply: String,
    seen: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl ModelTurnDriver for ChildDriver {
    async fn next_turn(
        &self,
        _system_prompt: &str,
        messages: &[Message],
        _tools: &[ToolDefinition],
    ) -> anyhow::Result<ModelTurnResponse> {
        self.seen.lock().unwrap().push(user_texts(messages).join("\n"));
        Ok(text(&self.reply))
    }
}

fn child_factory(reply: serde_json::Value, seen: Arc<Mutex<Vec<String>>>) -> SubagentFactory {
    let reply = reply.to_string();
    SubagentFactory(Arc::new(move || {
        Some(Box::new(ChildDriver {
            reply: reply.clone(),
            seen: seen.clone(),
        }) as Box<dyn ModelTurnDriver>)
    }))
}

#[tokio::test]
async fn consult_analyst_checks_the_position_withholds_it_and_returns_a_verified_answer() {
    let dir = scratch("analyst");
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::write(dir.join("lib.rs"), "pub fn alpha() {}\npub fn beta() {}\n").unwrap();
    let child_seen = Arc::new(Mutex::new(Vec::new()));
    let mut cfg = HarnessConfig::for_project(&dir);
    cfg.subagent_factory = Some(child_factory(
        json!({"hypothesis": "beta is never called", "evidence": [{"file": "lib.rs", "line": 2, "quote": "pub fn beta() {}"}]}),
        child_seen.clone(),
    ));

    let position = |quote: &str| {
        json!({
            "question": "Is beta used?",
            "scope_paths": ["lib.rs"],
            "position": {"hypothesis": "SECRET-POSITION: beta is dead", "evidence": [{"file": "lib.rs", "line": 2, "quote": quote}]}
        })
    };
    let (driver, seen) = Recording::new(vec![
        call("a1", "consult_analyst", position("pub fn gamma() {}")),
        call("a2", "consult_analyst", position("pub fn beta() {}")),
        text("beta is unused."),
    ]);
    let res = run_multi_turn_agent(&driver, "sess-analyst", "Is beta used?", cfg, read_policy(&dir), None)
        .await
        .unwrap();

    let seen = seen.lock().unwrap();
    assert!(seen[0].tools.contains(&"consult_analyst".to_string()));
    assert!(seen[1].user_texts.iter().any(|t| t.contains("do not match the files")));
    assert!(seen[2].user_texts.iter().any(|t| t.contains("analyst_hypothesis") && t.contains("beta is never called")));
    let child_seen = child_seen.lock().unwrap();
    assert_eq!(child_seen.len(), 1, "a position that fails on disk never reaches the analyst");
    assert!(!child_seen[0].contains("SECRET-POSITION"), "the position is withheld");
    assert_eq!(res.response, "beta is unused.");
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn run_inquiry_runs_one_verified_worker_per_folder() {
    let dir = scratch("inquiry");
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join("a")).unwrap();
    fs::create_dir_all(dir.join("b")).unwrap();
    fs::write(dir.join("a/x.rs"), "fn wrapper() { inner() }\n").unwrap();
    let child_seen = Arc::new(Mutex::new(Vec::new()));
    let mut cfg = HarnessConfig::for_project(&dir);
    cfg.subagent_factory = Some(child_factory(
        json!({"claims": [{"file": "a/x.rs", "line": 1, "quote": "fn wrapper()"}], "near_misses": [], "blind_spots": [], "commands_run": ["search_files wrapper"]}),
        child_seen.clone(),
    ));
    let (driver, seen) = Recording::new(vec![
        call("i1", "run_inquiry", json!({"question": "every wrapper function", "folders": ["a", "b", "a"]})),
        text("collected"),
    ]);
    run_multi_turn_agent(&driver, "sess-inquiry", "list every wrapper", cfg, read_policy(&dir), None)
        .await
        .unwrap();
    assert_eq!(child_seen.lock().unwrap().len(), 2, "one worker per distinct folder");
    let seen = seen.lock().unwrap();
    let result = seen[1].user_texts.iter().find(|t| t.contains("\"folder\"")).unwrap();
    assert!(result.contains("\"a\"") && result.contains("\"b\"") && result.contains("fn wrapper()"));
}

#[test]
fn a_turn_profile_key_the_harness_does_not_know_is_refused() {
    let known = TurnProfileOverride::from_toml_str("max_turns = 24\nmode = \"code\"\n").unwrap();
    let unknown = TurnProfileOverride::from_toml_str("max_turns = 24\nratchet_write_after_plan = true\n");

    assert_eq!(known.max_turns, 24);
    assert!(unknown.unwrap_err().to_string().contains("ratchet_write_after_plan"));
}

#[test]
fn a_permission_override_brings_the_write_guardrails_with_it() {
    let chat = TurnProfile::classify_heuristic("make the play button larger", "cxx");
    assert_eq!(chat.permission_mode, PermissionMode::ReadOnly);
    let override_cfg = TurnProfileOverride {
        permission_mode: Some(PermissionMode::WorkspaceWrite),
        ..TurnProfileOverride::default()
    };
    let applied = override_cfg.apply_to(chat);
    assert_eq!(applied.permission_mode, PermissionMode::WorkspaceWrite);
    assert!(applied.guard_active(GUARD_STOP_GATES));
}
