//! Parity with TreeJev's flow runtime. `fixtures/flow/expected.json` was written by TreeJev's own
//! TypeScript (`tests/fixtures/record_flow.ts`, run with `tsx` against TreeJev's `src/`) on 2026-12-07:
//! function-level cases, and whole hook sessions run through `runLane` in a synthetic project with four
//! test trees and a test flow that uses every step kind. `fixtures/private/flow/` holds the same checks on
//! a real project's flow.

use std::fs;
use std::path::{Path, PathBuf};

use codebox_runtime::flow::commands::tail_lines;
use codebox_runtime::flow::conditions::{ConditionScope, matcher_accepts, read_path, when_holds};
use codebox_runtime::flow::hook_output::{
    LaneOutcome, merge_command_output, to_antigravity_hook_output, to_hook_output,
};
use codebox_runtime::flow::instructions::{
    agent_protocol_file_for, agent_trees_of, render_cursor_rule, render_flow_instructions,
};
use codebox_runtime::flow::lane::{
    hook_run_trees, normalize_antigravity_payload, parse_report_effects, parse_tree_runs,
};
use codebox_runtime::flow::plugins::{plugin_env_name, resolve_plugin_path};
use codebox_runtime::flow::project::{default_flow_for, project_root_for, sanitize_tree_id};
use codebox_runtime::flow::repair::{repair_directive, repair_notice, repair_output};
use codebox_runtime::flow::turn_record::project_key;
use codebox_runtime::flow::validate::{FlowLookup, validate_flow};
use codebox_runtime::flow::{FlowDocument, FlowWhen, LaneOptions, run_lane};
use codebox_runtime::trees::{Evaluator, TreeGraph, load_tree, run_tree};
use serde_json::{Value, json};

mod common;

fn expected() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/flow/expected.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn work(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codebox-flow-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn scrub(value: &Value, work: &Path) -> Value {
    let text = serde_json::to_string(value)
        .unwrap()
        .replace(work.to_str().unwrap(), "<work>");
    serde_json::from_str(&text).unwrap()
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-9
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn assert_same(got: &Value, want: &Value, what: &str) {
    assert!(same(got, want), "{what}\n  got  {got}\n  want {want}");
}

fn scope() -> ConditionScope {
    ConditionScope {
        turn: json!({"steps": {"turn": {"action": "code", "confidence": 0.4}}, "values": {"x": 1, "flag": true, "name": "a b"}}),
        payload: json!({"prompt": "fix -deep it", "tool_name": "Edit", "tool_input": {"file_path": "/p/Source/a.cpp", "n": null}}),
    }
}

fn optional(value: &Value) -> Option<&Value> {
    if value.get("undefined").is_some() {
        None
    } else {
        Some(value)
    }
}

#[test]
fn conditions_read_and_hold_as_treejevs() {
    let fx = expected();
    let scope = scope();
    for case in fx["readPath"].as_array().unwrap() {
        let got = read_path(case["path"].as_str().unwrap(), &scope);
        assert_eq!(
            got.as_ref(),
            optional(&case["value"]),
            "readPath {}",
            case["path"]
        );
    }
    for case in fx["whenHolds"].as_array().unwrap() {
        let when: Option<FlowWhen> = serde_json::from_value(case["when"].clone()).unwrap();
        assert_eq!(
            when_holds(when.as_ref(), &scope),
            case["holds"].as_bool().unwrap(),
            "when {}",
            case["when"]
        );
    }
    for case in fx["matcherAccepts"].as_array().unwrap() {
        let got = matcher_accepts(case["matcher"].as_str(), optional(&case["tool"]));
        assert_eq!(
            got,
            case["accepts"].as_bool().unwrap(),
            "matcher {} tool {}",
            case["matcher"],
            case["tool"]
        );
    }
}

fn outcome_from(value: &Value) -> LaneOutcome {
    let strings = |key: &str| -> Vec<String> {
        serde_json::from_value(value[key].clone()).unwrap_or_default()
    };
    LaneOutcome {
        context: strings("context"),
        blocks: strings("blocks"),
        reports: strings("reports"),
        values: serde_json::from_value(value["values"].clone()).unwrap_or_default(),
        stop_reason: value["stopReason"].as_str().map(str::to_string),
        suppressed_reports: value["suppressedReports"].as_u64().unwrap_or(0) as usize,
    }
}

#[test]
fn command_output_merges_and_hook_output_is_written_as_treejevs() {
    let fx = expected();
    for case in fx["mergeCommandOutput"].as_array().unwrap() {
        let mut outcome = LaneOutcome::default();
        merge_command_output(&mut outcome, case["stdout"].as_str().unwrap());
        assert_eq!(
            outcome,
            outcome_from(&case["outcome"]),
            "stdout {}",
            case["stdout"]
        );
    }
    let outcomes: Vec<LaneOutcome> = fx["outcomes"]
        .as_array()
        .unwrap()
        .iter()
        .map(outcome_from)
        .collect();
    for case in fx["toHookOutput"].as_array().unwrap() {
        let event = case["event"].as_str().unwrap();
        let outcome = &outcomes[case["outcome"].as_u64().unwrap() as usize];
        let active = case["active"].as_bool().unwrap();
        assert_eq!(
            to_antigravity_hook_output(event, outcome, active),
            case["agy"],
            "agy {event} {}",
            case["outcome"]
        );
        if !case["claude"].is_null() {
            assert_eq!(
                to_hook_output(event, outcome, active),
                case["claude"],
                "claude {event} {} {active}",
                case["outcome"]
            );
        }
    }
    for case in fx["tailLines"].as_array().unwrap() {
        let got = tail_lines(
            case["text"].as_str().unwrap(),
            case["count"].as_u64().unwrap() as usize,
        );
        assert_eq!(got, case["tail"].as_str().unwrap(), "{case}");
    }
}

#[test]
fn repair_output_reads_as_treejevs() {
    let fx = expected();
    for case in fx["repair"].as_array().unwrap() {
        let got = repair_output(
            case["event"].as_str().unwrap(),
            "tree \"x\" does not load (in Stop)",
            case["agent"].as_str().unwrap(),
        );
        assert_eq!(got, case["output"], "{} {}", case["event"], case["agent"]);
    }
    assert_eq!(
        repair_notice("r", "claude"),
        fx["repairNotice"]["claude"].as_str().unwrap()
    );
    assert_eq!(
        repair_notice("r", "agy"),
        fx["repairNotice"]["agy"].as_str().unwrap()
    );
    assert_eq!(
        repair_directive("r"),
        fx["repairNotice"]["directive"].as_str().unwrap()
    );
}

fn plugin_registry(work: &Path) -> PathBuf {
    let install = |relative: &str| {
        let dir = work.join(relative);
        fs::create_dir_all(&dir).unwrap();
        dir
    };
    let registry = work.join("installed_plugins.json");
    let content = json!({"version": 2, "plugins": {
        "codebox@codebox": [
            {"scope": "user", "installPath": install("cache/codebox/user")},
            {"scope": "project", "projectPath": work.join("proj"), "installPath": install("cache/codebox/project")}
        ],
        "gone@x": [{"scope": "user", "installPath": work.join("missing")}],
        "only@x": [{"scope": "project", "projectPath": "/elsewhere", "installPath": install("cache/only")}]
    }});
    fs::write(&registry, content.to_string()).unwrap();
    registry
}

#[test]
fn plugins_ids_keys_and_project_folders_match_treejevs() {
    let fx = expected();
    for pair in fx["pluginEnvName"].as_array().unwrap() {
        assert_eq!(
            plugin_env_name(pair[0].as_str().unwrap()),
            pair[1].as_str().unwrap()
        );
    }
    let work = work("plugins");
    let registry = plugin_registry(&work);
    for case in fx["resolvePlugin"].as_array().unwrap() {
        let project = work.join(case["project"].as_str().unwrap());
        let got = resolve_plugin_path(case["name"].as_str().unwrap(), &project, &registry)
            .map(|p| p.strip_prefix(&work).unwrap().to_str().unwrap().to_string());
        assert_eq!(got.as_deref(), case["path"].as_str(), "{case}");
    }
    for pair in fx["sanitizeTreeId"].as_array().unwrap() {
        assert_eq!(
            sanitize_tree_id(pair[0].as_str().unwrap(), 0),
            pair[1].as_str().unwrap(),
            "{pair}"
        );
    }
    assert_eq!(sanitize_tree_id("__", 1234), "tree_1234");
    for pair in fx["projectKey"].as_array().unwrap() {
        assert_eq!(
            project_key(Path::new(pair[0].as_str().unwrap())),
            pair[1].as_str().unwrap(),
            "{pair}"
        );
    }
    for case in fx["defaultFlow"].as_array().unwrap() {
        let config = case["config"].as_object().unwrap().clone();
        let flow = default_flow_for(&config, case["explicit"].as_str());
        assert_same(
            &serde_json::to_value(&flow).unwrap(),
            &case["flow"],
            "default flow",
        );
    }
}

#[test]
fn the_project_root_is_found_as_treejev_finds_it() {
    let fx = expected();
    let work = work("layouts");
    let layouts: [(&str, &[&str]); 6] = [
        (
            "tooling",
            &[
                "tooling/treejev/config.json",
                "tooling/treejev/trees/a.json",
                "src/deep/x.txt",
            ],
        ),
        (
            "plain",
            &["treejev/config.json", "treejev/trees/a.json", "src/x.txt"],
        ),
        ("hidden", &[".treejev/config.json", "sub/y.txt"]),
        ("treesOnly", &["treejev/trees/a.json", "sub/inner/z.txt"]),
        (
            "nested",
            &[
                "tooling/treejev/config.json",
                "bed/treejev/trees/a.json",
                "bed/q.txt",
            ],
        ),
        ("none", &["a/b/c.txt"]),
    ];
    for (name, files) in layouts {
        for file in files {
            let path = work.join(name).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "{}").unwrap();
        }
    }
    for case in fx["projectRootFor"].as_array().unwrap() {
        let base = work.join(case["layout"].as_str().unwrap());
        let start = base.join(case["start"].as_str().unwrap());
        let root = project_root_for(&start);
        let relative = root
            .strip_prefix(&base)
            .map(|p| p.to_str().unwrap().to_string())
            .unwrap_or_else(|_| root.display().to_string());
        assert_eq!(relative, case["root"].as_str().unwrap(), "{case}");
    }
}

#[test]
fn reports_and_antigravity_payloads_are_read_as_treejev_reads_them() {
    let fx = expected();
    for case in fx["parseTreeRuns"].as_array().unwrap() {
        let got: Vec<Value> = parse_tree_runs(case["text"].as_str().unwrap())
            .into_iter()
            .map(|(tree_id, outcome)| json!({"treeId": tree_id, "outcome": outcome}))
            .collect();
        assert_eq!(Value::Array(got), case["runs"], "{}", case["text"]);
    }
    for case in fx["parseReportEffects"].as_array().unwrap() {
        let got: Vec<Value> = parse_report_effects(case["text"].as_str().unwrap())
            .into_iter()
            .map(|(tree_id, effects)| json!({"treeId": tree_id, "effects": effects}))
            .collect();
        assert_eq!(Value::Array(got), case["effects"], "{}", case["text"]);
    }
    for case in fx["normalizeAntigravity"].as_array().unwrap() {
        let got = normalize_antigravity_payload(&case["raw"], case["event"].as_str());
        assert_same(
            &got,
            &strip_undefined(&case["payload"]),
            &format!("agy {}", case["raw"]),
        );
    }
}

fn strip_undefined(value: &Value) -> Value {
    value.clone()
}

struct Lookup {
    trees: PathBuf,
    project: PathBuf,
    registry: PathBuf,
}

impl FlowLookup for Lookup {
    fn load_tree(&self, tree_id: &str) -> Result<TreeGraph, String> {
        load_tree(&self.trees, tree_id).map_err(|e| format!("{e:#}"))
    }

    fn resolve_plugin(&self, name: &str) -> Option<PathBuf> {
        resolve_plugin_path(name, &self.project, &self.registry)
    }
}

fn write_project(dir: &Path, fx: &Value, flow: &Value, config: &Value) {
    let _ = fs::remove_dir_all(dir);
    let base = dir.join("tooling/treejev");
    fs::create_dir_all(base.join("trees")).unwrap();
    fs::create_dir_all(base.join("flows")).unwrap();
    for (id, tree) in fx["trees"].as_object().unwrap() {
        fs::write(
            base.join(format!("trees/{id}.json")),
            serde_json::to_string_pretty(tree).unwrap(),
        )
        .unwrap();
    }
    fs::write(
        base.join("flows/test_flow.json"),
        serde_json::to_string_pretty(flow).unwrap(),
    )
    .unwrap();
    fs::write(base.join("config.json"), config.to_string()).unwrap();
    fs::write(dir.join(".treejev.json"), r#"{"evaluationMode": "mock"}"#).unwrap();
}

fn graph_loader(trees: PathBuf) -> impl Fn(&str) -> Option<TreeGraph> {
    move |id: &str| load_tree(&trees, id).ok()
}

#[test]
fn flows_validate_and_render_as_treejevs() {
    let fx = expected();
    let work = work("validate");
    let registry = plugin_registry(&work);
    let project = work.join("project");
    write_project(
        &project,
        &fx,
        &fx["flow"],
        &json!({"activeFlow": "test_flow"}),
    );
    let trees = project.join("tooling/treejev/trees");
    let lookup = Lookup {
        trees: trees.clone(),
        project: project.clone(),
        registry,
    };
    for case in fx["validate"].as_array().unwrap() {
        let flow: FlowDocument = serde_json::from_value(case["flow"].clone()).unwrap();
        let report = validate_flow(&flow, &lookup);
        let got = scrub(
            &json!({"valid": report.valid, "errors": report.errors, "warnings": report.warnings}),
            &work,
        );
        assert_eq!(got, case["report"], "validate {}", case["name"]);
    }
    let flow: FlowDocument = serde_json::from_value(fx["flow"].clone()).unwrap();
    let load = graph_loader(trees);
    assert_eq!(
        render_flow_instructions(&flow, &load),
        fx["instructions"]["protocol"].as_str().unwrap()
    );
    assert_eq!(
        render_cursor_rule(&flow),
        fx["instructions"]["cursor"].as_str().unwrap()
    );
    let mentions: Vec<Value> = agent_trees_of(&flow, &load)
        .into_iter()
        .map(|m| json!({"treeId": m.tree_id, "instruction": m.instruction, "source": m.source}))
        .collect();
    assert_eq!(Value::Array(mentions), fx["instructions"]["agentTrees"]);
    assert_eq!(
        agent_protocol_file_for(&project),
        fx["instructions"]["protocolFile"].as_str().unwrap()
    );
    let mut hook_trees = hook_run_trees(&flow, &load);
    hook_trees.sort();
    assert_eq!(json!(hook_trees), fx["hookRunTrees"]);
}

#[tokio::test]
async fn tree_reports_carry_their_effects_as_treejevs_tool_results_do() {
    let fx = expected();
    let work = work("reports");
    let project = work.join("project");
    write_project(
        &project,
        &fx,
        &fx["flow"],
        &json!({"activeFlow": "test_flow"}),
    );
    let trees = project.join("tooling/treejev/trees");
    for case in fx["reportWithEffects"].as_array().unwrap() {
        let tree_id = case["treeId"].as_str().unwrap();
        let graph = load_tree(&trees, tree_id).unwrap();
        let state = serde_json::from_value(case["state"].clone()).unwrap();
        let result = run_tree(&graph, tree_id, &state, &Evaluator::Mock, 50).await;
        assert_eq!(
            result.report(),
            case["plain"].as_str().unwrap(),
            "{tree_id}"
        );
        assert_eq!(
            result.report_with_effects(),
            case["withEffects"].as_str().unwrap(),
            "{tree_id}"
        );
    }
}

fn normalized_turn(turn: &Value) -> Value {
    let mut turn = turn.clone();
    if let Some(object) = turn.as_object_mut() {
        object.remove("startedAt");
        if let Some(steps) = object.get_mut("steps").and_then(Value::as_object_mut) {
            for step in steps.values_mut() {
                step.as_object_mut().unwrap().remove("ms");
            }
        }
        if let Some(events) = object.get_mut("events").and_then(Value::as_array_mut) {
            for event in events {
                let event = event.as_object_mut().unwrap();
                event.remove("at");
                event.remove("ms");
            }
        }
    }
    turn
}

fn without(value: &Value, key: &str) -> Value {
    let mut value = value.clone();
    if let Some(object) = value.as_object_mut() {
        object.remove(key);
    }
    value
}

fn read_folder(folder: &Path) -> Value {
    if !folder.exists() {
        return Value::Null;
    }
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut files = serde_json::Map::new();
    for name in names {
        files.insert(
            name.clone(),
            Value::String(fs::read_to_string(folder.join(&name)).unwrap()),
        );
    }
    Value::Object(files)
}

#[tokio::test]
async fn hook_sessions_run_as_treejevs() {
    let fx = expected();
    let work = work("sessions");
    let registry = plugin_registry(&work);
    let global = work.join("global");
    let temp = work.join("tmp");
    fs::create_dir_all(&temp).unwrap();
    for session in fx["sessions"].as_array().unwrap() {
        let name = session["name"].as_str().unwrap();
        let dir = work.join("projects").join(name);
        let mut flow = fx["flow"].clone();
        let config = match name {
            "default" => json!({"activeTree": "gate_test", "reportTreesOnStop": true}),
            "defaultOwing" => json!({"activeTree": "turn_test"}),
            _ => json!({"activeFlow": "test_flow"}),
        };
        if name == "repair" {
            flow["lanes"]["UserPromptSubmit"] = json!({"steps": [{"id": "turn", "label": "Turn", "kind": "tree", "treeId": "no_such_tree"}]});
        }
        write_project(&dir, &fx, &flow, &config);
        let agent = session["agent"].as_str().unwrap();
        for (index, event) in session["events"].as_array().unwrap().iter().enumerate() {
            let raw = event["payload"]
                .to_string()
                .replace("<project>", dir.to_str().unwrap());
            let mut payload: Value = serde_json::from_str(&raw).unwrap();
            if agent == "agy" {
                payload = normalize_antigravity_payload(&payload, None);
            }
            let options = LaneOptions {
                agent: agent.to_string(),
                explicit_tree_id: None,
                evaluator: Evaluator::Mock,
                resuming: event["payload"]["__resuming"].as_bool() == Some(true),
                global_dir: global.clone(),
                temp_dir: temp.clone(),
                plugins_file: registry.clone(),
                flow_id: None,
                tree_tool: None,
            };
            let result = run_lane(&payload, &options).await;
            let what = format!("session {name} event {index}");
            assert_same(
                &scrub(&result.output, &work),
                &event["output"],
                &format!("{what} output"),
            );
            assert_eq!(
                result.failed,
                event["failed"].as_bool().unwrap(),
                "{what} failed"
            );
            let session_id = payload["session_id"]
                .as_str()
                .unwrap_or("unknown")
                .to_string();
            let turn_file =
                codebox_runtime::flow::turn_record::turn_record_path(&global, &dir, &session_id);
            let turn = fs::read_to_string(&turn_file)
                .ok()
                .map(|t| serde_json::from_str::<Value>(&t).unwrap())
                .unwrap_or(Value::Null);
            let want_turn = if event["turn"].is_null() {
                Value::Null
            } else {
                normalized_turn(&event["turn"])
            };
            let got_turn = if turn.is_null() {
                Value::Null
            } else {
                normalized_turn(&scrub(&turn, &work))
            };
            assert_same(&got_turn, &want_turn, &format!("{what} turn"));
            let history: Vec<u64> =
                codebox_runtime::flow::turn_record::read_turn_history(&global, &dir, &session_id)
                    .iter()
                    .map(|t| t.turn)
                    .collect();
            assert_eq!(json!(history), event["history"], "{what} history");
            let decision_file = codebox_runtime::flow::lane::turn_decision_path(&temp, &session_id);
            let decision = fs::read_to_string(decision_file)
                .ok()
                .map(|t| {
                    without(
                        &scrub(&serde_json::from_str(&t).unwrap(), &work),
                        "decidedAt",
                    )
                })
                .unwrap_or(Value::Null);
            assert_same(
                &decision,
                &without(&event["decision"], "decidedAt"),
                &format!("{what} decision"),
            );
            let repair = without(
                &scrub(
                    &read_folder(&codebox_runtime::flow::repair::repair_dir(
                        &global,
                        &session_id,
                    )),
                    &work,
                ),
                "since",
            );
            assert_same(
                &repair,
                &without(&event["repair"], "since"),
                &format!("{what} repair"),
            );
        }
    }
}

#[test]
fn a_real_projects_flow_validates_and_renders_as_treejevs() {
    let Some(private) = common::private_fixtures("flow") else {
        return;
    };
    let Some(trees) = common::private_fixtures("tree_parity/trees") else {
        return;
    };
    let fx: Value =
        serde_json::from_str(&fs::read_to_string(private.join("expected.json")).unwrap()).unwrap();
    let flow: FlowDocument =
        serde_json::from_str(&fs::read_to_string(private.join("flow.json")).unwrap()).unwrap();
    let load = graph_loader(trees.clone());
    assert_eq!(
        render_flow_instructions(&flow, &load),
        fx["protocol"].as_str().unwrap()
    );
    let mut hook_trees = hook_run_trees(&flow, &load);
    hook_trees.sort();
    assert_eq!(json!(hook_trees), fx["hookRunTrees"]);
    let mentions: Vec<Value> = agent_trees_of(&flow, &load)
        .into_iter()
        .map(|m| json!({"treeId": m.tree_id, "instruction": m.instruction, "source": m.source}))
        .collect();
    assert_eq!(Value::Array(mentions), fx["agentTrees"]);
    // The recording used a user-scoped CodeBox plugin. Recreate that registry on either host.
    let registry = plugin_registry(&work("private-flow"));
    let lookup = Lookup {
        trees,
        project: PathBuf::from(fx["project"].as_str().unwrap()),
        registry,
    };
    let report = validate_flow(&flow, &lookup);
    assert_eq!(
        json!({"valid": report.valid, "errors": report.errors, "warnings": report.warnings}),
        fx["validate"]
    );
}
