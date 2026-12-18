//! The project's flow as a plugin on Rig's kernel, end to end with a scripted model: the turn tree's directive
//! goes to the model with the user's message, the gate tree denies a tool call, a post-tool step's note is
//! added to a result, and the stop tree sends the turn back once before it ends. Every tree decides by a local
//! match, so no decision model is called. Run with `--features tui`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bevy_app::TaskPoolPlugin;
use codebox_rig_adapter::kernel_flow::{FlowPlugin, FlowReports, HeldReplies, TurnDecision};
use codebox_runtime::flow::FlowHarness;
use rig_core::catalog::Catalog;
use rig_core::operation::Completion;
use rig_core::serve::ErasedHandler;
use rig_core::serve::adapters::ModelAdapter;
use rig_core::test_utils::{MockCompletionModel, MockStreamEvent};
use rig_ecs::effects::Handler;
use rig_ecs::prelude::*;
use rig_ecs::session_log::SessionStore;
use rig_harness::services::TokioRuntime;
use rig_memory::MemoryStore;
use serde_json::{Value, json};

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

fn default_flow() -> Value {
    json!({"id": "codebox_flow", "name": "Codebox flow", "lanes": {
        "UserPromptSubmit": {"steps": [{"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code"]}]},
        "PreToolUse": {"steps": [{"id": "gate", "label": "Gate", "kind": "tree", "treeId": "gate", "matcher": "Edit|Write"}]},
        "PostToolUse": {"steps": [{"id": "note", "label": "Note", "kind": "command", "matcher": "Bash", "command": "printf '{\"context\":\"post note for %s\"}' \"$TREEJEV_EVENT\""}]},
        "Stop": {"steps": [{"id": "finish", "label": "Finish", "kind": "tree", "treeId": "finish",
            "when": {"all": [{"path": "payload.stop_hook_active", "equals": false}]}}]},
    }})
}

fn project(flow: Value) -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "codebox-kernel-flow-{}-{number}",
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
                action("code", "isFix", json!({"directive": "Fix {{prompt}}."})),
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
    fs::write(base.join("flows/codebox_flow.json"), flow.to_string()).unwrap();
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

fn harness(dir: &Path, session: &str) -> FlowHarness {
    static SET: std::sync::Once = std::sync::Once::new();
    let state =
        std::env::temp_dir().join(format!("codebox-kernel-flow-state-{}", std::process::id()));
    SET.call_once(|| unsafe { std::env::set_var("CODEBOX_FLOW_STATE_DIR", &state) });
    FlowHarness::discover(dir, session)
        .unwrap()
        .expect("the project names a harness flow")
}

struct WriteFile(Arc<AtomicUsize>);
struct RunShell(Arc<AtomicUsize>);

macro_rules! counted_tool {
    ($tool:ident, $name:literal) => {
        impl Tool for $tool {
            const NAME: &'static str = $name;
            type Args = Value;
            type Output = String;
            type Error = ToolExecutionError;

            fn description(&self) -> String {
                format!("{} for the test.", $name)
            }

            fn parameters(&self) -> Value {
                json!({ "type": "object" })
            }

            async fn call(&self, _: &mut ToolContext, _: Value) -> Result<String, ToolExecutionError> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(format!("{} ran", $name))
            }
        }
    };
}
counted_tool!(WriteFile, "write_file");
counted_tool!(RunShell, "run_shell");

/// The turn endings and the refused messages the kernel settled, and the error notices it gave, in order.
#[derive(Resource, Default)]
struct Seen {
    ended: Vec<TurnOutcome>,
    refused: Vec<String>,
    errors: Vec<String>,
}

fn note_errors(mut notices: MessageReader<Notice>, mut seen: ResMut<Seen>) {
    seen.errors.extend(
        notices
            .read()
            .filter(|notice| notice.level == NoticeLevel::Error)
            .map(|notice| notice.text.clone()),
    );
}

struct Kernel {
    app: App,
    agent: Entity,
    model: MockCompletionModel,
    writes: Arc<AtomicUsize>,
    shells: Arc<AtomicUsize>,
    _runtime: tokio::runtime::Runtime,
}

fn kernel(flow: FlowHarness, turns: Vec<Vec<MockStreamEvent>>) -> Kernel {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let model = MockCompletionModel::from_stream_turns(turns);
    let spec = Catalog::builtin()
        .resolve("deepseek/deepseek-flash")
        .unwrap()
        .shared();
    let handler = Handler(ErasedHandler::new(ModelAdapter::<Completion>::new(
        spec.reference(),
        model.clone(),
    )));
    let connection = Connection { spec, handler };
    let writes = Arc::new(AtomicUsize::new(0));
    let shells = Arc::new(AtomicUsize::new(0));

    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), AgentPlugin, SessionLogPlugin))
        .insert_resource(SessionStore::new(MemoryStore::default()))
        .insert_resource(TokioRuntime(runtime.handle().clone()))
        .init_resource::<Seen>()
        .add_systems(Last, note_errors)
        .add_plugins(FlowPlugin::new(flow))
        .add_tool(WriteFile(writes.clone()))
        .add_tool(RunShell(shells.clone()))
        .add_observer(move |added: On<Add<Agent>>, mut commands: Commands| {
            commands.entity(added.entity).insert(connection.clone());
        })
        .add_observer(
            |settled: On<Add<Settled>>,
             turns: Query<&TurnOutcome>,
             messages: Query<&Outcome, With<Incoming>>,
             mut seen: ResMut<Seen>| {
                seen.ended.extend(turns.get(settled.entity).cloned());
                if let Ok(Outcome(Err(report))) = messages.get(settled.entity) {
                    seen.refused.push(report.message.clone());
                }
            },
        );
    app.finish();
    app.update();
    let agent = {
        let mut agents = app.world_mut().query_filtered::<Entity, With<Agent>>();
        agents
            .iter(app.world())
            .next()
            .expect("the kernel made an agent")
    };
    Kernel {
        app,
        agent,
        model,
        writes,
        shells,
        _runtime: runtime,
    }
}

fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let started = std::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(10) {
        app.update();
        if done(app.world()) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    false
}

#[test]
fn a_turn_runs_under_the_flow_at_each_of_its_four_points() {
    let dir = project(default_flow());
    let done = MockStreamEvent::final_response_with_default_usage;
    let mut kernel = kernel(
        harness(&dir, "four-points"),
        vec![
            vec![
                MockStreamEvent::tool_call(
                    "w1",
                    "write_file",
                    json!({"path": "a.txt", "content": "x"}),
                ),
                MockStreamEvent::tool_call("s1", "run_shell", json!({"command": "echo hi"})),
                done(),
            ],
            vec![MockStreamEvent::text("all good"), done()],
            vec![MockStreamEvent::text("done"), done()],
        ],
    );
    kernel.app.world_mut().trigger(Deliver::new(
        kernel.agent,
        "fix the bug",
        DeliveryMode::Steer,
    ));
    assert!(
        run_until(&mut kernel.app, |world| !world
            .resource::<Seen>()
            .ended
            .is_empty()),
        "the turn ended"
    );

    let world = kernel.app.world();
    let said = serde_json::to_string(
        &world
            .get::<Conversation>(kernel.agent)
            .unwrap()
            .messages()
            .to_vec(),
    )
    .unwrap();
    let decided = &world
        .get::<TurnDecision>(kernel.agent)
        .expect("the turn tree's decision is on the agent")
        .0;
    assert_eq!(
        (decided.action.as_deref(), decided.writes),
        (Some("code"), Some(true))
    );
    assert!(
        said.contains("Directive: Fix fix the bug."),
        "turn start: the directive went with the user's message: {said}"
    );

    assert!(
        said.contains("[FLOW_DENIED] no writes with Write"),
        "before a tool: the model read the gate tree's reason: {said}"
    );
    assert_eq!(
        kernel.writes.load(Ordering::SeqCst),
        0,
        "before a tool: the denied write never ran"
    );

    assert_eq!(
        kernel.shells.load(Ordering::SeqCst),
        1,
        "the allowed command ran once"
    );
    assert!(
        said.contains("run_shell ran") && said.contains("post note for PostToolUse"),
        "after a tool: the flow's note is on the result: {said}"
    );

    let ended = &world.resource::<Seen>().ended;
    assert!(
        said.contains("Say done first: all good"),
        "turn end: the stop tree's feedback reached the agent: {said}"
    );
    assert_eq!(
        ended.len(),
        1,
        "turn end: the turn was carried on, not ended and started again: {ended:?}"
    );
    let Some(TurnOutcome::Answered(last)) = ended.first() else {
        panic!("the turn ended answered: {ended:?}")
    };
    assert!(
        serde_json::to_string(last).unwrap().contains("done"),
        "{last:?}"
    );
    assert_eq!(
        world.get::<HeldReplies>(kernel.agent).unwrap().0,
        vec!["all good".to_string()],
        "turn end: the reply the flow held stays part of the answer"
    );
    let reported = &world.get::<FlowReports>(kernel.agent).unwrap().0;
    assert!(
        reported
            .iter()
            .any(|line| line.ends_with("for this reason: Say done first: all good")),
        "turn end: the held reply goes out with the reason it was held: {reported:?}"
    );
    assert_eq!(kernel.model.request_count(), 3);
}

#[test]
fn a_message_the_flow_refuses_never_reaches_the_model() {
    let mut flow = default_flow();
    flow["lanes"]["UserPromptSubmit"]["steps"] = json!([{"id": "closed", "label": "Closed", "kind": "command", "command": "echo '{\"block\":\"no prompts today\"}'"}]);
    let dir = project(flow);
    let mut kernel = kernel(
        harness(&dir, "refused"),
        vec![vec![
            MockStreamEvent::text("hello"),
            MockStreamEvent::final_response_with_default_usage(),
        ]],
    );
    kernel.app.world_mut().trigger(Deliver::new(
        kernel.agent,
        "fix the bug",
        DeliveryMode::Steer,
    ));
    assert!(
        run_until(&mut kernel.app, |world| !world
            .resource::<Seen>()
            .refused
            .is_empty()),
        "the message was settled as refused"
    );

    let refused = kernel.app.world().resource::<Seen>().refused.clone();
    assert!(
        refused[0].contains("The project's flow did not start this turn: no prompts today"),
        "{refused:?}"
    );
    for _ in 0..20 {
        kernel.app.update();
    }
    assert_eq!(kernel.model.request_count(), 0);
    let seen = kernel.app.world().resource::<Seen>();
    assert!(seen.ended.is_empty(), "no turn ran");
    assert_eq!(
        seen.errors,
        vec![refused[0].clone()],
        "the person is told why the turn did not start"
    );
}

#[test]
fn a_flow_that_fails_validation_says_why_it_started_no_turn() {
    let mut flow = default_flow();
    flow["name"] = json!("");
    let dir = project(flow);
    let mut kernel = kernel(
        harness(&dir, "invalid"),
        vec![vec![
            MockStreamEvent::text("hello"),
            MockStreamEvent::final_response_with_default_usage(),
        ]],
    );
    kernel.app.world_mut().trigger(Deliver::new(
        kernel.agent,
        "fix the bug",
        DeliveryMode::Steer,
    ));
    assert!(
        run_until(&mut kernel.app, |world| !world
            .resource::<Seen>()
            .refused
            .is_empty()),
        "the message was settled as refused"
    );
    for _ in 0..5 {
        kernel.app.update();
    }

    let seen = kernel.app.world().resource::<Seen>();
    assert_eq!(kernel.model.request_count(), 0);
    assert!(
        seen.errors.len() == 1
            && seen.errors[0].contains("the project's flow failed")
            && seen.errors[0].contains("Flow needs an id and a name"),
        "{:?}",
        seen.errors
    );
}
