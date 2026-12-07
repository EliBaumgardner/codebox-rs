//! The harness's guardrails as a plugin on Rig's kernel, end to end with a scripted model and Rig's own
//! `read`, `edit`, `write` and `shell` tools on a scratch C++ project: a check runs only on a turn whose policy
//! switched it on, a change a check turns down never reaches the disk, a finding on a changed line is added to
//! the call's result and holds the turn's ending, and the project's flow chooses the checks per action of its
//! turn tree. Run with `--features tui`.
#![cfg(feature = "tui")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_app::TaskPoolPlugin;
use codebox_rig_adapter::kernel_flow::FlowPlugin;
use codebox_rig_adapter::kernel_guardrails::{GuardrailsPlugin, TurnPolicy};
use codebox_rig_adapter::{HarnessConfig, TurnPolicyBridge};
use codebox_runtime::flow::FlowHarness;
use codebox_runtime::{PermissionMode, TurnProfile, GUARD_ORPHANED_CALLER};
use rig_core::catalog::Catalog;
use rig_core::operation::Completion;
use rig_core::serve::adapters::ModelAdapter;
use rig_core::serve::ErasedHandler;
use rig_core::test_utils::{MockCompletionModel, MockStreamEvent};
use rig_ecs::effects::Handler;
use rig_ecs::prelude::*;
use rig_ecs::session_log::SessionStore;
use rig_harness::per_call::{AppPerCallExt, PerCallShell};
use rig_harness::services::{ProjectRoot, TokioRuntime};
use rig_memory::MemoryStore;
use rig_tools::{Edit, Read, Shell, Write};
use serde_json::{json, Value};

static PROJECTS: AtomicUsize = AtomicUsize::new(0);

const ENGINE: &str = "int Engine::pick(int a) {\n    return a;\n}\n";
const NODE: &str = "void Node::rebalance() {\n    step();\n}\n\nvoid Node::tick() {\n    rebalance();\n}\n";

fn cxx_project(source: &str) -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("codebox-kernel-guardrails-{}-{number}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join("Source")).unwrap();
    fs::write(dir.join("CMakeLists.txt"), "project(x)\n").unwrap();
    fs::write(dir.join("Source/Engine.cpp"), source).unwrap();
    dir.canonicalize().unwrap()
}

fn write_policy(dir: &Path) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile_for_project(TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx"), dir)
}

fn read_policy(dir: &Path) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile_for_project(TurnProfile::for_mode(PermissionMode::ReadOnly, "general"), dir)
}

fn without(dir: &Path, guards: &[&str]) -> TurnPolicyBridge {
    let mut profile = TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx");
    profile.active_guardrails.retain(|guard| !guards.contains(&guard.as_str()));
    TurnPolicyBridge::from_profile_for_project(profile, dir)
}

fn call(id: &str, name: &str, arguments: Value) -> Vec<MockStreamEvent> {
    vec![MockStreamEvent::tool_call(id, name, arguments), MockStreamEvent::final_response_with_default_usage()]
}

fn say(text: &str) -> Vec<MockStreamEvent> {
    vec![MockStreamEvent::text(text), MockStreamEvent::final_response_with_default_usage()]
}

fn edit(id: &str, path: &str, old: &str, new: &str) -> Vec<MockStreamEvent> {
    call(id, "edit", json!({"path": path, "edits": [{"old_text": old, "new_text": new}]}))
}

/// The turn endings the kernel settled, in order.
#[derive(Resource, Default)]
struct Ended(Vec<TurnOutcome>);

struct Kernel {
    app: App,
    agent: Entity,
    model: MockCompletionModel,
    _runtime: tokio::runtime::Runtime,
}

impl Kernel {
    fn new(dir: &Path, policy: TurnPolicyBridge, flow: Option<FlowHarness>, turns: Vec<Vec<MockStreamEvent>>) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let model = MockCompletionModel::from_stream_turns(turns);
        let spec = Catalog::builtin().resolve("deepseek/deepseek-flash").unwrap().shared();
        let handler = Handler(ErasedHandler::new(ModelAdapter::<Completion>::new(spec.reference(), model.clone())));
        let connection = Connection { spec, handler };

        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AgentPlugin, SessionLogPlugin))
            .insert_resource(SessionStore::new(MemoryStore::default()))
            .insert_resource(TokioRuntime(runtime.handle().clone()))
            .insert_resource(ProjectRoot(dir.to_path_buf()))
            .init_resource::<Ended>()
            .add_plugins(GuardrailsPlugin::new(HarnessConfig::for_project(dir), policy))
            .add_tool_per_call(Read::default(), ToolOptions::default())
            .add_tool_per_call(Edit::default(), ToolOptions::default())
            .add_tool_per_call(Write::default(), ToolOptions::default());
        if let Some(flow) = flow {
            app.add_plugins(FlowPlugin::new(flow));
        }
        let shell = PerCallShell::new(Shell::default(), app.world_mut());
        app.add_tool_per_call(shell, ToolOptions::default())
            .add_observer(move |added: On<Add<Agent>>, mut commands: Commands| {
                commands.entity(added.entity).insert(connection.clone());
            })
            .add_observer(|settled: On<Add<Settled>>, turns: Query<&TurnOutcome>, mut ended: ResMut<Ended>| {
                ended.0.extend(turns.get(settled.entity).cloned());
            });
        app.finish();
        app.update();
        let agent = {
            let mut agents = app.world_mut().query_filtered::<Entity, With<Agent>>();
            agents.iter(app.world()).next().expect("the kernel made an agent")
        };
        Kernel { app, agent, model, _runtime: runtime }
    }

    /// Sends the user's message and runs the kernel until one more turn has ended.
    fn turn(&mut self, prompt: &str) {
        let before = self.app.world().resource::<Ended>().0.len();
        self.app.world_mut().trigger(Deliver::new(self.agent, prompt, DeliveryMode::Steer));
        let started = std::time::Instant::now();
        while self.app.world().resource::<Ended>().0.len() == before {
            assert!(started.elapsed() < std::time::Duration::from_secs(20), "the turn ended: {}", self.said());
            self.app.update();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn said(&self) -> String {
        serde_json::to_string(&self.app.world().get::<Conversation>(self.agent).unwrap().messages().to_vec()).unwrap()
    }

    fn last_reply(&self) -> String {
        match self.app.world().resource::<Ended>().0.last() {
            Some(TurnOutcome::Answered(message)) => serde_json::to_string(message).unwrap(),
            other => panic!("the turn ended answered: {other:?}"),
        }
    }

    fn guardrails(&self) -> Vec<String> {
        self.app.world().get::<TurnPolicy>(self.agent).unwrap().0.profile.active_guardrails.clone()
    }
}

fn append() -> Vec<Vec<MockStreamEvent>> {
    vec![call("s1", "shell", json!({"command": "echo '// x' >> Source/Engine.cpp"})), say("done")]
}

#[test]
fn a_command_that_writes_into_the_source_tree_is_refused_only_while_its_check_is_on() {
    let dir = cxx_project(ENGINE);
    let mut guarded = Kernel::new(&dir, write_policy(&dir), None, append());
    guarded.turn("append");
    assert!(guarded.said().contains("BLOCKED [shell_write_into_guarded_folder]"), "{}", guarded.said());
    assert_eq!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(), ENGINE);

    let mut unguarded = Kernel::new(&dir, without(&dir, &["shell_writes"]), None, append());
    unguarded.turn("append");
    assert!(!unguarded.said().contains("BLOCKED"), "{}", unguarded.said());
    assert!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap().contains("// x"));
}

fn remove_rebalance() -> Vec<Vec<MockStreamEvent>> {
    vec![
        call("r1", "read", json!({"path": "Source/Node.cpp"})),
        edit("e1", "Source/Node.cpp", "void Node::rebalance() {\n    step();\n}\n\n", ""),
        say("done"),
    ]
}

#[test]
fn an_edit_that_removes_a_function_still_called_is_refused_before_it_reaches_the_disk() {
    let dir = cxx_project("int x;\n");
    fs::write(dir.join("Source/Node.cpp"), NODE).unwrap();
    let mut guarded = Kernel::new(&dir, write_policy(&dir), None, remove_rebalance());
    guarded.turn("remove rebalance");
    let said = guarded.said();
    assert!(said.contains("RETRY_WITH_FEEDBACK [orphaned_caller_use_refactor_decap]") && said.contains("Node::rebalance"), "{said}");
    assert_eq!(fs::read_to_string(dir.join("Source/Node.cpp")).unwrap(), NODE, "tick() still calls rebalance()");

    let mut unguarded = Kernel::new(&dir, without(&dir, &[GUARD_ORPHANED_CALLER]), None, remove_rebalance());
    unguarded.turn("remove rebalance");
    assert!(!unguarded.said().contains("RETRY_WITH_FEEDBACK"), "{}", unguarded.said());
    assert!(!fs::read_to_string(dir.join("Source/Node.cpp")).unwrap().contains("void Node::rebalance()"));
}

#[test]
fn a_write_that_moves_a_block_into_a_new_function_by_hand_is_refused_before_it_reaches_the_disk() {
    let body = "    int b = a + 1;\n    int c = b * 2;\n    int d = c - 3;\n    int e = d + 4;\n    int f = e * 5;\n    int g = f - 6;\n";
    let before = format!("int Engine::run(int a) {{\n{body}    return g;\n}}\n");
    let after = format!("int Engine::run(int a) {{\n    return helper(a);\n}}\n\nint Engine::helper(int a) {{\n{body}    return g;\n}}\n");
    let dir = cxx_project(&before);
    let mut kernel = Kernel::new(&dir, write_policy(&dir), None, vec![
        call("r1", "read", json!({"path": "Source/Engine.cpp"})),
        call("w1", "write", json!({"path": "Source/Engine.cpp", "content": after})),
        say("done"),
    ]);
    kernel.turn("split run");
    assert!(kernel.said().contains("RETRY_WITH_FEEDBACK [moved_block_use_refactor_encap]"), "{}", kernel.said());
    assert_eq!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(), before);
}

#[test]
fn a_finding_on_a_changed_line_is_added_to_the_result_and_holds_the_turn_until_it_is_fixed() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(&dir, write_policy(&dir), None, vec![
        call("r1", "read", json!({"path": "Source/Engine.cpp"})),
        edit("e1", "Source/Engine.cpp", "    return a;", "    return a > 0 ? a : 0;"),
        say("Done."),
        edit("e2", "Source/Engine.cpp", "    return a > 0 ? a : 0;", "    if (a > 0) {\n        return a;\n    }\n    return 0;"),
        say("Fixed."),
    ]);
    kernel.turn("clamp pick at zero");
    let said = kernel.said();
    assert!(said.contains("[POST_EDIT_CHECK]") && said.contains("ternary"), "the finding is on the edit's result: {said}");
    assert!(said.contains("[STOP_GATE]"), "the turn was sent back with the stop check's finding: {said}");
    assert!(kernel.last_reply().contains("Fixed."), "{}", kernel.last_reply());
    assert_eq!(kernel.app.world().resource::<Ended>().0.len(), 1, "one turn, carried on after the hold");
    assert_eq!(kernel.model.request_count(), 5);
    assert!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap().contains("if (a > 0)"));
}

#[test]
fn a_turn_that_may_not_write_has_its_writes_and_commands_refused() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(&dir, read_policy(&dir), None, vec![
        call("w1", "write", json!({"path": "new.txt", "content": "x\n"})),
        call("s1", "shell", json!({"command": "touch made.txt"})),
        say("done"),
    ]);
    kernel.turn("what is here?");
    let said = kernel.said();
    assert_eq!(said.matches("BLOCKED [read_only_permission_mode]").count(), 2, "{said}");
    assert!(!dir.join("new.txt").exists() && !dir.join("made.txt").exists());
}

#[test]
fn a_reply_that_cites_a_file_not_on_disk_is_sent_back_and_the_corrected_one_ends_the_turn() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(&dir, read_policy(&dir), None, vec![say("The clamp is at Source/Missing.cpp:3."), say("The clamp is at Source/Engine.cpp:2.")]);
    kernel.turn("where is the clamp?");
    let said = kernel.said();
    assert!(said.contains("[REPLY_PATHS]") && said.contains("Source/Missing.cpp:3"), "{said}");
    assert!(kernel.last_reply().contains("Source/Engine.cpp:2"), "{}", kernel.last_reply());
    assert_eq!((kernel.app.world().resource::<Ended>().0.len(), kernel.model.request_count()), (1, 2));
}

#[test]
fn a_turn_is_sent_back_twice_at_most_and_then_ends_with_the_findings_on_its_reply() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(&dir, read_policy(&dir), None, vec![say("See Source/One.cpp:1."), say("See Source/Two.cpp:1."), say("See Source/Three.cpp:1.")]);
    kernel.turn("where is the clamp?");
    let reply = kernel.last_reply();
    assert!(reply.contains("Stop checks still failing after 2 hold(s)") && reply.contains("Source/Three.cpp:1"), "{reply}");
    assert_eq!((kernel.app.world().resource::<Ended>().0.len(), kernel.model.request_count()), (1, 3));
}

#[test]
fn a_citation_a_reply_was_told_about_does_not_hold_the_turn_a_second_time() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(&dir, read_policy(&dir), None, vec![say("See Source/Missing.cpp:3."), say("Still Source/Missing.cpp:3.")]);
    kernel.turn("where is the clamp?");
    assert_eq!(kernel.said().matches("[REPLY_PATHS]").count(), 1, "{}", kernel.said());
    assert!(kernel.last_reply().contains("Still Source/Missing.cpp:3"), "{}", kernel.last_reply());
    assert_eq!((kernel.app.world().resource::<Ended>().0.len(), kernel.model.request_count()), (1, 2));
}

fn action(id: &str, parent: &str, extra: Value) -> Value {
    let mut config = json!({"kind": "action", "description": id});
    config.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    json!({"id": id, "label": id, "parentId": parent, "position": {"x": 0, "y": 0}, "config": config})
}

/// A flow whose turn tree takes a prompt that starts with "fix" as `code` and any other as `light`. When it
/// `chooses`, it lets both write and gives `code` the shell-write check and `light` no check. Its stop tree
/// sends a reply back once unless it starts with "done".
fn project_flow(dir: &Path, chooses: bool) -> FlowHarness {
    let base = dir.join("tooling/treejev");
    fs::create_dir_all(base.join("trees")).unwrap();
    fs::create_dir_all(base.join("flows")).unwrap();
    let root = json!({"id": "isFix", "label": "isFix", "position": {"x": 0, "y": 0}, "config": {
        "kind": "noul", "statement": "isFix", "threshold": 0.5, "match": {"field": "prompt", "prefix": "fix"}, "trueChildId": "code", "falseChildId": "light"}});
    let tree = json!({"id": "turn", "name": "turn", "rootId": "isFix", "edges": {}, "globalState": {}, "nodes": {
        "isFix": root,
        "code": action("code", "isFix", json!({"directive": "Fix {{prompt}}."})),
        "light": action("light", "isFix", json!({"directive": "Answer {{prompt}}."})),
    }});
    let finish = json!({"id": "finish", "name": "finish", "rootId": "isDone", "edges": {}, "globalState": {}, "nodes": {
        "isDone": {"id": "isDone", "label": "isDone", "position": {"x": 0, "y": 0}, "config": {
            "kind": "noul", "statement": "isDone", "threshold": 0.5, "match": {"field": "reply", "prefix": "done"}, "trueChildId": "release", "falseChildId": "hold"}},
        "release": action("release", "isDone", json!({})),
        "hold": action("hold", "isDone", json!({"effects": {"block": "Say done first."}})),
    }});
    let turn_step = match chooses {
        true => json!({"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code", "light"], "guardrails": {"code": ["shell_writes"], "light": []}}),
        false => json!({"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn"}),
    };
    let flow = json!({"id": "codebox_flow", "name": "Codebox flow", "lanes": {
        "UserPromptSubmit": {"steps": [turn_step]},
        "Stop": {"steps": [{"id": "finish", "label": "Finish", "kind": "tree", "treeId": "finish",
            "when": {"all": [{"path": "payload.stop_hook_active", "equals": false}]}}]},
    }});
    fs::write(base.join("trees/turn.json"), tree.to_string()).unwrap();
    fs::write(base.join("trees/finish.json"), finish.to_string()).unwrap();
    fs::write(base.join("flows/codebox_flow.json"), flow.to_string()).unwrap();
    fs::write(base.join("config.json"), json!({"harnessFlows": {"codebox": "codebox_flow"}}).to_string()).unwrap();
    fs::write(dir.join(".treejev.json"), json!({"evaluationMode": "mock"}).to_string()).unwrap();
    let state = std::env::temp_dir().join(format!("codebox-kernel-guardrails-state-{}", std::process::id()));
    unsafe { std::env::set_var("CODEBOX_FLOW_STATE_DIR", &state) };
    FlowHarness::discover(dir, "chosen-checks").unwrap().expect("the project names a harness flow")
}

#[test]
fn the_flow_chooses_the_checks_of_each_turn_by_the_action_of_its_turn_tree() {
    let dir = cxx_project(ENGINE);
    let flow = project_flow(&dir, true);
    let mut script = append();
    script.extend(append());
    let mut kernel = Kernel::new(&dir, read_policy(&dir), Some(flow), script);

    kernel.turn("fix the bug");
    assert_eq!(kernel.guardrails(), vec!["shell_writes".to_string()]);
    assert!(kernel.said().contains("BLOCKED [shell_write_into_guarded_folder]"), "{}", kernel.said());
    assert_eq!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(), ENGINE);

    kernel.turn("tidy the file");
    assert!(kernel.guardrails().is_empty());
    assert!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap().contains("// x"));
}

#[test]
fn an_ending_two_checks_send_back_goes_back_once_with_both_findings() {
    let dir = cxx_project(ENGINE);
    let flow = project_flow(&dir, false);
    let mut kernel = Kernel::new(&dir, read_policy(&dir), Some(flow), vec![say("See Source/Missing.cpp:3."), say("done"), say("unused")]);
    kernel.turn("where is the clamp?");
    let said = kernel.said();
    assert!(said.contains("[REPLY_PATHS]") && said.contains("Say done first."), "{said}");
    assert_eq!((kernel.app.world().resource::<Ended>().0.len(), kernel.model.request_count()), (1, 2), "{said}");
}
