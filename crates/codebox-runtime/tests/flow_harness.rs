//! The flow as a harness calls it in-process: a small project with a turn tree, a tool gate, a post-tool
//! command, a tree handed to the agent and a stop tree, driven through `FlowHarness` the way an agent loop
//! drives it. Every tree here decides by a local match, so the runs need no model.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use codebox_runtime::flow::{FlowHarness, ToolEvent, ToolGate, TurnEnd};
use codebox_runtime::trees::State;
use serde_json::{Value, json};

static ENVIRONMENT: Mutex<()> = Mutex::new(());
static PROJECTS: AtomicUsize = AtomicUsize::new(0);

fn action(id: &str, parent: &str, extra: Value) -> Value {
    let mut config = json!({"kind": "action", "description": id});
    config
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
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

fn project(flow: Option<Value>) -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "codebox-flow-harness-{}-{number}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    let base = dir.join("tooling/treejev");
    fs::create_dir_all(base.join("trees")).unwrap();
    fs::create_dir_all(base.join("flows")).unwrap();
    let trees = [
        tree(
            "turn",
            matched("isFix", "prompt", "fix", "code", "light"),
            vec![
                action(
                    "code",
                    "isFix",
                    json!({"directive": "Fix {{prompt}}.", "effects": {"set": {"mode": "code"}, "delegate": [{"treeId": "helper", "instruction": "before you edit"}]}}),
                ),
                action("light", "isFix", json!({"directive": "Answer {{prompt}}."})),
            ],
        ),
        tree(
            "gate",
            matched("isWrite", "tool_name", "Write", "deny", "allow"),
            vec![
                action(
                    "deny",
                    "isWrite",
                    json!({"effects": {"block": "no writes with {{tool_name}}"}}),
                ),
                action("allow", "isWrite", json!({})),
            ],
        ),
        tree(
            "helper",
            json!({"id": "helped", "label": "helped", "position": {"x": 0, "y": 0}, "config": {"kind": "action", "description": "Helped", "effects": {"report": "helper ran"}}}),
            vec![],
        ),
        tree(
            "finish",
            matched("isDone", "reply", "done", "release", "hold"),
            vec![
                action("release", "isDone", json!({})),
                action(
                    "hold",
                    "isDone",
                    json!({"effects": {"block": "Say done first: {{reply}}"}}),
                ),
            ],
        ),
    ];
    for graph in trees {
        fs::write(
            base.join("trees")
                .join(format!("{}.json", graph["id"].as_str().unwrap())),
            graph.to_string(),
        )
        .unwrap();
    }
    let default_flow = json!({"id": "codebox_flow", "name": "Codebox flow", "lanes": {
        "UserPromptSubmit": {"steps": [{"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code"]}]},
        "PreToolUse": {"steps": [{"id": "gate", "label": "Gate", "kind": "tree", "treeId": "gate", "matcher": "Edit|Write"}]},
        "PostToolUse": {"steps": [{"id": "note", "label": "Note", "kind": "command", "matcher": "Bash", "command": "printf '{\"context\":\"post note for %s\"}' \"$TREEJEV_EVENT\""}]},
        "Stop": {"steps": [{"id": "finish", "label": "Finish", "kind": "tree", "treeId": "finish",
            "when": {"all": [{"path": "payload.stop_hook_active", "equals": false}]}}]},
    }});
    fs::write(
        base.join("flows/codebox_flow.json"),
        flow.unwrap_or(default_flow).to_string(),
    )
    .unwrap();
    fs::write(
        base.join("config.json"),
        json!({"harnessFlows": {"codebox": "codebox_flow"}}).to_string(),
    )
    .unwrap();
    fs::write(
        dir.join(".treejev.json"),
        json!({"evaluationMode": "mock"}).to_string(),
    )
    .unwrap();
    dir.canonicalize().unwrap()
}

fn state_dir() -> PathBuf {
    static SET: std::sync::Once = std::sync::Once::new();
    let dir =
        std::env::temp_dir().join(format!("codebox-flow-harness-state-{}", std::process::id()));
    SET.call_once(|| unsafe { std::env::set_var("CODEBOX_FLOW_STATE_DIR", &dir) });
    dir
}

fn harness(dir: &Path, session: &str) -> FlowHarness {
    let state = state_dir();
    let flow = FlowHarness::discover(dir, session)
        .unwrap()
        .expect("the project names a harness flow");
    assert_eq!(flow.state_dir(), state);
    flow
}

#[test]
fn a_project_without_a_harness_flow_has_no_harness_and_one_without_a_model_is_refused() {
    let _guard = ENVIRONMENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state_dir();
    let dir = project(None);
    fs::write(
        dir.join("tooling/treejev/config.json"),
        json!({"activeFlow": "codebox_flow"}).to_string(),
    )
    .unwrap();
    assert!(
        FlowHarness::discover(&dir, "s").unwrap().is_none(),
        "another agent's active flow is not the harness's"
    );

    let dir = project(None);
    fs::remove_file(dir.join(".treejev.json")).unwrap();
    let empty = dir.join("no-global");
    unsafe {
        std::env::set_var("TREEJEV_GLOBAL_DIR", &empty);
        for name in ["TYPESAFE_API_KEY", "TREEJEV_API_KEY"] {
            std::env::remove_var(name);
        }
    }
    let refused = FlowHarness::discover(&dir, "s").unwrap_err();
    unsafe {
        std::env::remove_var("TREEJEV_GLOBAL_DIR");
    }
    assert!(refused.reason.contains("no Jev credential"), "{refused}");
}

#[tokio::test]
async fn the_turn_tree_decides_what_the_turn_may_do_and_hands_its_directive_to_the_agent() {
    let dir = project(None);
    let flow = harness(&dir, "turn");
    let start = flow.turn_start("fix the bug", None).await.unwrap();
    assert_eq!(start.action.as_deref(), Some("code"));
    assert_eq!(start.writes, Some(true));
    assert_eq!(start.refusal, None);
    let context = start.context.join("\n");
    assert!(
        context.contains("Final Action: code") && context.contains("Directive: Fix fix the bug."),
        "{context}"
    );
    assert!(
        context
            .contains("Run tree helper (the run_tree tool, tree_id \"helper\") before you edit."),
        "{context}"
    );
    assert!(!context.contains("mcp__"), "{context}");

    let start = flow.turn_start("what does this do", None).await.unwrap();
    assert_eq!(
        (start.action.as_deref(), start.writes),
        (Some("light"), Some(false))
    );
    assert!(
        flow.state_dir().join("sessions").is_dir(),
        "turn records are kept with the harness's session data"
    );
    assert!(
        !dir.join(".codebox").exists() && !dir.join(".treejev").exists(),
        "nothing is written into the project"
    );
}

#[tokio::test]
async fn a_tool_is_denied_by_the_gate_tree_and_noted_after_it_runs() {
    let dir = project(None);
    let flow = harness(&dir, "tools");
    flow.turn_start("what does this do", None).await.unwrap();
    let input = json!({"file_path": "a.txt"});
    let denied = flow
        .before_tool(&ToolEvent {
            name: "Write",
            input: &input,
        })
        .await
        .unwrap();
    assert_eq!(
        denied,
        ToolGate::Deny {
            reason: "no writes with Write".to_string()
        }
    );
    let read = flow
        .before_tool(&ToolEvent {
            name: "Read",
            input: &input,
        })
        .await
        .unwrap();
    assert_eq!(read, ToolGate::Proceed { context: vec![] });
    let edit = flow
        .before_tool(&ToolEvent {
            name: "Edit",
            input: &input,
        })
        .await
        .unwrap();
    assert!(
        matches!(edit, ToolGate::Proceed { ref context } if context.join("").contains("Final Action: allow")),
        "{edit:?}"
    );

    let command = json!({"command": "ls"});
    let note = flow
        .after_tool(
            &ToolEvent {
                name: "Bash",
                input: &command,
            },
            "a.txt",
            false,
        )
        .await
        .unwrap();
    assert_eq!(note.context, vec!["post note for PostToolUse".to_string()]);
    let quiet = flow
        .after_tool(
            &ToolEvent {
                name: "Read",
                input: &input,
            },
            "text",
            false,
        )
        .await
        .unwrap();
    assert!(quiet.context.is_empty() && quiet.feedback.is_empty());
}

#[tokio::test]
async fn the_stop_tree_sends_a_turn_back_once_and_then_releases_it() {
    let dir = project(None);
    let flow = harness(&dir, "stop");
    flow.turn_start("what does this do", None).await.unwrap();
    let held = flow.turn_end("not yet", false).await.unwrap();
    assert_eq!(
        held,
        TurnEnd::Retry {
            feedback: "Say done first: not yet".to_string(),
            reports: vec![]
        }
    );
    assert_eq!(
        flow.turn_end("not yet", true).await.unwrap(),
        TurnEnd::Release { reports: vec![] }
    );
    assert_eq!(
        flow.turn_end("done now", false).await.unwrap(),
        TurnEnd::Release { reports: vec![] }
    );
}

#[tokio::test]
async fn a_tree_handed_to_the_agent_is_run_in_process_and_owed_until_it_is() {
    let dir = project(None);
    let flow = harness(&dir, "handed");
    flow.turn_start("fix the bug", None).await.unwrap();
    assert_eq!(
        flow.agent_trees()
            .iter()
            .map(|tree| tree.tree_id.as_str())
            .collect::<Vec<_>>(),
        ["helper"]
    );

    let unrun = flow.turn_end("done", false).await.unwrap();
    assert!(
        matches!(unrun, TurnEnd::Retry { ref feedback, .. } if feedback.contains("Tree helper was handed to you (before you edit)")),
        "{unrun:?}"
    );
    let still = flow.turn_end("done", true).await.unwrap();
    assert!(
        matches!(still, TurnEnd::Stop { ref reason, .. } if reason.contains("helper")),
        "{still:?}"
    );

    let run = flow.run_tree("helper", &State::new(), None).await.unwrap();
    assert!(
        !run.is_error
            && run
                .text
                .contains("[TreeJev: helper | Final Action: helped]"),
        "{}",
        run.text
    );
    assert_eq!(run.reports, vec!["helper ran".to_string()]);
    assert_eq!(
        flow.turn_end("done", false).await.unwrap(),
        TurnEnd::Release { reports: vec![] }
    );

    let missing = flow.run_tree("nope", &State::new(), None).await.unwrap();
    assert!(
        missing.is_error && missing.text.contains("Tree \"nope\" not found"),
        "{}",
        missing.text
    );
}

#[tokio::test]
async fn a_broken_flow_is_an_error_the_harness_stops_on() {
    let broken = json!({"id": "codebox_flow", "name": "Broken", "lanes": {
        "UserPromptSubmit": {"steps": [{"id": "turn", "label": "Turn", "kind": "tree", "treeId": "gone"}]}}});
    let dir = project(Some(broken));
    let flow = harness(&dir, "broken");
    let failure = flow.turn_start("fix it", None).await.unwrap_err();
    assert!(
        failure.reason.contains("is invalid") && failure.reason.contains("gone"),
        "{failure}"
    );
    assert!(
        !flow.state_dir().join("repair").exists(),
        "the harness has no repair mode"
    );
}

#[tokio::test]
async fn a_tree_reads_the_inputs_its_step_declares_from_what_the_harness_holds() {
    let flow = json!({"id": "codebox_flow", "name": "Inputs", "lanes": {"UserPromptSubmit": {"steps": [
        {"id": "follow", "label": "Follow", "kind": "tree", "treeId": "follow", "input": {"from": "payload", "fields": {
            "last": {"path": "payload.previous.values.mode", "default": "none"},
            "said": {"path": "payload.previous.reply", "default": ""}}}},
        {"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code"]},
    ]}}});
    let dir = project(Some(flow));
    let follow = tree(
        "follow",
        matched("wasCode", "last", "code", "continues", "fresh"),
        vec![
            action(
                "continues",
                "wasCode",
                json!({"directive": "After {{last}}, you said: {{said}}"}),
            ),
            action(
                "fresh",
                "wasCode",
                json!({"directive": "First turn, last was {{last}}."}),
            ),
        ],
    );
    fs::write(
        dir.join("tooling/treejev/trees/follow.json"),
        follow.to_string(),
    )
    .unwrap();
    let flow = harness(&dir, "inputs");

    let first = flow.turn_start("fix the bug", None).await.unwrap();
    assert!(
        first
            .context
            .join("\n")
            .contains("Directive: First turn, last was none."),
        "{:?}",
        first.context
    );
    assert_eq!(first.values.get("mode"), Some(&json!("code")));

    let long_reply = format!("{}the end of the earlier answer", "x".repeat(2000));
    let second = flow
        .turn_start("fix another", Some(&long_reply))
        .await
        .unwrap();
    let context = second.context.join("\n");
    assert!(
        context.contains("Final Action: continues") && context.contains("After code, you said: x"),
        "{context}"
    );
    assert!(
        context.contains("the end of the earlier answer") && !context.contains(&"x".repeat(1600)),
        "only the reply's last 1500 characters are passed"
    );
}

fn guardrail_flow(for_code: Value) -> Value {
    json!({"id": "codebox_flow", "name": "Guardrails", "lanes": {"UserPromptSubmit": {"steps": [
        {"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code", "light"], "guardrails": {"code": for_code}},
    ]}}})
}

#[tokio::test]
async fn the_flow_chooses_the_guardrails_of_each_action_and_an_unknown_name_is_refused() {
    let dir = project(Some(guardrail_flow(json!(["shell_writes", "reply_paths"]))));
    let flow = harness(&dir, "guardrails");
    let fixing = flow.turn_start("fix the bug", None).await.unwrap();
    assert_eq!(
        (fixing.action.as_deref(), fixing.guardrails),
        (
            Some("code"),
            Some(vec!["shell_writes".to_string(), "reply_paths".to_string()])
        )
    );
    let tidying = flow.turn_start("tidy the notes", None).await.unwrap();
    assert_eq!(
        (
            tidying.action.as_deref(),
            tidying.writes,
            tidying.guardrails
        ),
        (Some("light"), Some(true), None),
        "an action the flow lists nothing for keeps its permission's list"
    );

    let dir = project(Some(guardrail_flow(json!(["shel_writes"]))));
    let refused = harness(&dir, "misspelt")
        .turn_start("fix the bug", None)
        .await
        .unwrap_err();
    assert!(
        refused
            .reason
            .contains("the guardrail \"shel_writes\", which is not one of"),
        "{refused}"
    );
}

fn unit_check_flow(judged_by: &str) -> Value {
    let mut flow = guardrail_flow(json!(["grouping"]));
    flow["unitChecks"] =
        json!({"grouping": {"tree": judged_by, "measure": ["measure-grouping", "--all"]}});
    flow
}

#[tokio::test]
async fn a_unit_check_the_flow_declares_is_a_guardrail_an_action_can_name_and_its_tree_judges_each_fact()
 {
    let facts = {
        let mut graph = tree(
            "facts",
            matched("isCrowded", "check", "crowded", "separate", "leave"),
            vec![
                action(
                    "separate",
                    "isCrowded",
                    json!({"outcome": "flag", "directive": "{{id}}: put a blank line between them."}),
                ),
                action("leave", "isCrowded", json!({"outcome": "pass"})),
            ],
        );
        graph["unitSpec"] = json!({"kind": "grouping fact", "fields": [{"name": "check", "description": "the fact measured", "required": true}]});
        graph
    };
    let dir = project(Some(unit_check_flow("facts")));
    fs::write(
        dir.join("tooling/treejev/trees/facts.json"),
        facts.to_string(),
    )
    .unwrap();
    let flow = harness(&dir, "unit-checks");

    let fixing = flow.turn_start("fix the bug", None).await.unwrap();
    assert_eq!(
        fixing.guardrails,
        Some(vec!["grouping".to_string()]),
        "the declared check is a name an action can switch on"
    );
    let declared = flow.unit_checks();
    assert_eq!(
        (
            declared["grouping"].tree.as_str(),
            declared["grouping"].measure.clone()
        ),
        (
            "facts",
            vec!["measure-grouping".to_string(), "--all".to_string()]
        )
    );

    let units = [
        json!({"id": "A.cpp:3:crowded", "check": "crowded"}),
        json!({"id": "A.cpp:9:split", "check": "split"}),
        json!({"id": "A.cpp:12:none"}),
    ];
    let report = flow.judge_units("facts", &units).await.unwrap();
    let ids = |verdicts: &[codebox_runtime::trees::UnitVerdict]| {
        verdicts
            .iter()
            .map(|verdict| verdict.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (
            ids(&report.flagged),
            ids(&report.passed),
            report.rejected.len()
        ),
        (
            vec!["A.cpp:3:crowded".to_string()],
            vec!["A.cpp:9:split".to_string()],
            1
        )
    );
    assert_eq!(
        report.flagged[0].directive.as_deref(),
        Some("A.cpp:3:crowded: put a blank line between them.")
    );

    let dir = project(Some(unit_check_flow("helper")));
    let refused = harness(&dir, "no-unit-spec")
        .turn_start("fix the bug", None)
        .await
        .unwrap_err();
    assert!(
        refused.reason.contains(
            "Unit check \"grouping\" is judged by tree \"helper\", which declares no unit spec"
        ),
        "{refused}"
    );
}

#[tokio::test]
async fn settling_units_decides_what_a_measured_field_settles_and_leaves_the_rest_undecided() {
    let asked = json!({"id": "isStray", "label": "isStray", "parentId": "isCrowded", "position": {"x": 0, "y": 0}, "config": {
        "kind": "noul", "statement": "The blank line separates nothing.", "threshold": 0.5, "trueChildId": "stray", "falseChildId": "leave"}});
    let mut facts = tree(
        "facts",
        matched("isCrowded", "check", "crowded", "separate", "isStray"),
        vec![
            asked,
            action("separate", "isCrowded", json!({"outcome": "flag"})),
            action("stray", "isStray", json!({"outcome": "flag"})),
            action("leave", "isStray", json!({"outcome": "pass"})),
        ],
    );
    facts["unitSpec"] = json!({"kind": "grouping fact", "fields": [{"name": "check", "description": "the fact measured", "required": true}]});
    let dir = project(Some(unit_check_flow("facts")));
    fs::write(
        dir.join("tooling/treejev/trees/facts.json"),
        facts.to_string(),
    )
    .unwrap();
    let flow = harness(&dir, "settled-units");
    let units = [
        json!({"id": "A.cpp:3:crowded", "check": "crowded"}),
        json!({"id": "A.cpp:9:split", "check": "split"}),
    ];

    let settled = flow.settle_units("facts", &units).await.unwrap();
    let undecided: Vec<&str> = settled
        .rejected
        .iter()
        .map(|unit| unit.id.as_str())
        .collect();
    assert_eq!(
        (
            settled.flagged.len(),
            settled.flagged[0].id.as_str(),
            undecided
        ),
        (1, "A.cpp:3:crowded", vec!["A.cpp:9:split"])
    );
    assert!(
        settled.passed.is_empty() && settled.uncertain.is_empty(),
        "nothing was decided for the fact that needs a judgement: {settled:?}"
    );

    let judged = flow.judge_units("facts", &units).await.unwrap();
    assert_eq!(
        judged.flagged.len() + judged.passed.len() + judged.uncertain.len(),
        2,
        "at the turn's end every fact is judged: {judged:?}"
    );
}

fn answer_flow(deferred_checks: Value) -> Value {
    json!({"id": "codebox_flow", "name": "Answers", "agentTrees": ["helper"], "deferredChecks": deferred_checks,
        "checks": {"method": {"event": "UserPromptSubmit", "command": "printf '{\"context\":\"the method\"}'"}},
        "lanes": {
            "UserPromptSubmit": {"steps": [
                {"id": "turn", "label": "Turn", "kind": "tree", "treeId": "asked", "writes": []},
                {"id": "owed", "label": "Owed checks", "kind": "owedChecks"}]},
            "Stop": {"steps": [{"id": "checked", "label": "Checked", "kind": "tree", "treeId": "checked", "owed": true,
                "input": {"from": "payload", "fields": {"ran": {"path": "payload.reply_read_by.helper", "equals": "send", "default": "no"}}},
                "when": {"all": [{"path": "payload.stop_hook_active", "equals": false}]}}]}}})
}

fn answer_project(deferred_checks: Value) -> PathBuf {
    let dir = project(Some(answer_flow(deferred_checks)));
    let trees = [
        tree(
            "asked",
            json!({"id": "research", "label": "research", "position": {"x": 0, "y": 0}, "config": {
            "kind": "action", "description": "research", "directive": "Answer it.", "checks": ["method", "later"], "effects": {"trees": ["checked"]}}}),
            vec![],
        ),
        tree(
            "checked",
            matched("ran", "ran", "yes", "free", "hold"),
            vec![
                action("free", "ran", json!({})),
                action(
                    "hold",
                    "ran",
                    json!({"effects": {"block": "Check the reply first."}}),
                ),
            ],
        ),
        tree(
            "helper",
            matched("good", "answer", "Yes", "send", "fixIt"),
            vec![
                action("send", "good", json!({"directive": "Send it."})),
                action(
                    "fixIt",
                    "good",
                    json!({"directive": "Do not send this draft."}),
                ),
            ],
        ),
    ];
    for graph in trees {
        fs::write(
            dir.join(format!(
                "tooling/treejev/trees/{}.json",
                graph["id"].as_str().unwrap()
            )),
            graph.to_string(),
        )
        .unwrap();
    }
    dir
}

#[tokio::test]
async fn a_check_the_harness_has_no_form_for_is_deferred_and_the_owed_ones_reach_the_agent() {
    let dir = answer_project(json!(["later"]));
    let flow = harness(&dir, "owed-checks");
    let start = flow.turn_start("is it silent", None).await.unwrap();
    let context = start.context.join("\n");
    assert!(
        context.contains("Directive: Answer it.") && context.contains("the method"),
        "an owed check's text reaches the agent: {context}"
    );
    assert_eq!(
        start.checks_owed,
        vec!["method".to_string(), "later".to_string()]
    );

    let dir = answer_project(json!([]));
    let refused = harness(&dir, "undeclared")
        .turn_start("is it silent", None)
        .await
        .unwrap_err();
    assert!(
        refused.reason.contains("Check \"later\" (from"),
        "a check neither declared nor deferred is refused: {refused}"
    );

    let dir = answer_project(json!(["later", "never"]));
    let refused = harness(&dir, "unowed")
        .turn_start("is it silent", None)
        .await
        .unwrap_err();
    assert!(
        refused
            .reason
            .contains("Check \"never\" is listed as deferred, and no action in the flow owes it"),
        "{refused}"
    );
}

#[tokio::test]
async fn the_reply_is_held_until_a_tree_the_agent_ran_read_it() {
    let dir = answer_project(json!(["later"]));
    let flow = harness(&dir, "reply-read");
    assert!(
        flow.agent_trees()
            .iter()
            .any(|tree| tree.tree_id == "helper"),
        "the flow offers its agent trees"
    );
    flow.turn_start("is it silent", None).await.unwrap();
    let reply = "Yes: a script note with velocity 0 plays at velocity 63, because the fallback replaces the override.";

    let unchecked = flow.turn_end(reply, false).await.unwrap();
    assert_eq!(
        unchecked,
        TurnEnd::Retry {
            feedback: "Check the reply first.".to_string(),
            reports: vec![]
        }
    );

    let draft = dir.join("draft.md");
    fs::write(&draft, reply).unwrap();
    let mut state = State::new();
    state.insert(
        "answer".to_string(),
        json!({"file": draft.to_string_lossy()}),
    );
    state.insert("request".to_string(), json!("is it silent"));
    flow.run_tree("helper", &state, None).await.unwrap();
    assert_eq!(
        flow.turn_end(reply, false).await.unwrap(),
        TurnEnd::Release { reports: vec![] }
    );
    let other = flow
        .turn_end(
            "No, the note is dropped before it is sent, so nothing sounds at all.",
            false,
        )
        .await
        .unwrap();
    assert!(
        matches!(other, TurnEnd::Retry { .. }),
        "a reply the check did not read is held: {other:?}"
    );

    let sent_back = "No, the note is dropped before it is sent, so nothing sounds at all.";
    fs::write(&draft, sent_back).unwrap();
    flow.run_tree("helper", &state, None).await.unwrap();
    let read_not_passed = flow.turn_end(sent_back, false).await.unwrap();
    assert!(
        matches!(read_not_passed, TurnEnd::Retry { .. }),
        "a reply the check read and sent back is held: {read_not_passed:?}"
    );
}

/// The turn tree owes `checked` by name; the harness runs its own form, `checked_here`, which stands for it.
fn standing_project(owed: bool) -> PathBuf {
    let dir = answer_project(json!(["later"]));
    let mut flow = answer_flow(json!(["later"]));
    let step = &mut flow["lanes"]["Stop"]["steps"][0];
    step["treeId"] = json!("checked_here");
    step["standsFor"] = json!("checked");
    if !owed {
        step.as_object_mut().unwrap().remove("owed");
    }
    fs::write(
        dir.join("tooling/treejev/flows/codebox_flow.json"),
        flow.to_string(),
    )
    .unwrap();
    let here = tree(
        "checked_here",
        matched("ran", "ran", "yes", "free", "hold"),
        vec![
            action("free", "ran", json!({})),
            action(
                "hold",
                "ran",
                json!({"effects": {"block": "Check the reply above with run_tree."}}),
            ),
        ],
    );
    fs::write(
        dir.join("tooling/treejev/trees/checked_here.json"),
        here.to_string(),
    )
    .unwrap();
    dir
}

#[tokio::test]
async fn a_step_that_stands_for_an_owed_tree_runs_its_own_form_of_it() {
    let dir = standing_project(true);
    let flow = harness(&dir, "stands-for");
    flow.turn_start("is it silent", None).await.unwrap();
    let held = flow.turn_end("Yes, it is silent.", false).await.unwrap();
    assert_eq!(
        held,
        TurnEnd::Retry {
            feedback: "Check the reply above with run_tree.".to_string(),
            reports: vec![]
        }
    );

    let dir = standing_project(false);
    let refused = harness(&dir, "stands-for-unowed")
        .turn_start("is it silent", None)
        .await
        .unwrap_err();
    assert!(
        refused
            .reason
            .contains("stands for an owed tree but is not marked owed"),
        "{refused}"
    );
}
