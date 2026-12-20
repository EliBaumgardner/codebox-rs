//! A kernel app for the harness's tests: a scripted model, Rig's own `read`, `edit`, `write` and `shell` tools,
//! the harness's guardrails and tools, and optionally the project's flow, on a scratch project.
#![allow(dead_code, unused_imports)]

pub use std::fs;
pub use std::path::{Path, PathBuf};
pub use std::sync::atomic::{AtomicUsize, Ordering};

pub use bevy_app::TaskPoolPlugin;
pub use codebox_rig_adapter::kernel_flow::FlowPlugin;
pub use codebox_rig_adapter::kernel_guardrails::{GuardrailsPlugin, TurnPolicy};
pub use codebox_rig_adapter::kernel_models::ModelsPlugin;
pub use codebox_rig_adapter::kernel_response::ResponseCheck;
pub use codebox_rig_adapter::kernel_run::{KernelRun, add_harness};
pub use codebox_rig_adapter::kernel_tools::HarnessToolsPlugin;
pub use codebox_rig_adapter::{HarnessConfig, TurnPolicyBridge};
pub use codebox_runtime::flow::FlowHarness;
pub use codebox_runtime::{
    GUARD_CUT_OFF_RECOVERY, GUARD_HEADER_LINK, GUARD_ORPHANED_CALLER, GUARD_POST_EDIT_CHECKS,
    GUARD_STOP_GATES, PermissionMode, TurnProfile,
};
pub use rig_core::catalog::{Catalog, Connector, ModelSpec, Transport};
pub use rig_core::completion::{FinishReason, Reasoning, Usage};
pub use rig_core::operation::Completion;
pub use rig_core::operation::Finish;
pub use rig_core::providers::registry::{ConnectError, ProviderId};
pub use rig_core::serve::ErasedHandler;
pub use rig_core::serve::adapters::ModelAdapter;
pub use rig_core::test_utils::{MockCompletionModel, MockStreamEvent};
pub use rig_ecs::effects::Handler;
pub use rig_ecs::prelude::*;
pub use rig_ecs::session_log::SessionStore;
pub use rig_harness::per_call::{AppPerCallExt, PerCallShell};
pub use rig_harness::services::{ProjectRoot, TokioRuntime};
pub use rig_memory::MemoryStore;
pub use rig_tools::{Edit, Read, Shell, Write};
pub use serde_json::{Value, json};

static PROJECTS: AtomicUsize = AtomicUsize::new(0);

pub const ENGINE: &str = "int Engine::pick(int a) {\n    return a;\n}\n";
/// A header whose one function rounds a half up, where the tests' requests ask for it to round down.
pub const HALF: &str = "#ifndef HALF_H\n#define HALF_H\n\ninline int half(int value) {\n    return (value + 1) / 2;\n}\n\n#endif\n";
pub const HALF_PATH: &str = "Source/half.h";
pub const HALF_BODY: &str = "    return (value + 1) / 2;";
pub const NODE: &str =
    "void Node::rebalance() {\n    step();\n}\n\nvoid Node::tick() {\n    rebalance();\n}\n";

pub fn cxx_project(source: &str) -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "codebox-kernel-guardrails-{}-{number}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join("Source")).unwrap();
    fs::write(dir.join("CMakeLists.txt"), "project(x)\n").unwrap();
    fs::write(dir.join("Source/Engine.cpp"), source).unwrap();
    dir.canonicalize().unwrap()
}

pub fn plain_project() -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "codebox-kernel-plain-{}-{number}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::write(dir.join("notes.txt"), "one\n").unwrap();
    dir.canonicalize().unwrap()
}

pub fn write_policy(dir: &Path) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile_for_project(
        TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx"),
        dir,
    )
}

pub fn read_policy(dir: &Path) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile_for_project(
        TurnProfile::for_mode(PermissionMode::ReadOnly, "general"),
        dir,
    )
}

pub fn without(dir: &Path, guards: &[&str]) -> TurnPolicyBridge {
    let mut profile = TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx");
    profile
        .active_guardrails
        .retain(|guard| !guards.contains(&guard.as_str()));
    TurnPolicyBridge::from_profile_for_project(profile, dir)
}

/// The write policy with `guards` switched on besides its own.
pub fn with(dir: &Path, guards: &[&str]) -> TurnPolicyBridge {
    switched(dir, guards, &[])
}

/// The write policy with the checks of `on` switched on and those of `off` switched off.
pub fn switched(dir: &Path, on: &[&str], off: &[&str]) -> TurnPolicyBridge {
    let mut profile = TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx");
    profile
        .active_guardrails
        .retain(|guard| !off.contains(&guard.as_str()));
    profile
        .active_guardrails
        .extend(on.iter().map(|guard| guard.to_string()));
    TurnPolicyBridge::from_profile_for_project(profile, dir)
}

/// The write policy with the cut-off recovery on and without the two checks that warn against `inline` in
/// a header, so a script of the recovery alone ends where the recovery ends.
pub fn recovering(dir: &Path) -> TurnPolicyBridge {
    switched(
        dir,
        &[GUARD_CUT_OFF_RECOVERY],
        &[GUARD_POST_EDIT_CHECKS, GUARD_STOP_GATES],
    )
}

/// A scratch C++ project that also holds `HALF` at `HALF_PATH`.
pub fn header_project() -> PathBuf {
    let dir = cxx_project(ENGINE);
    fs::write(dir.join(HALF_PATH), HALF).unwrap();
    dir
}

/// The end of a reply that read and wrote `tokens` and stopped for `reason`.
pub fn ended(reason: FinishReason, tokens: (u64, u64)) -> MockStreamEvent {
    MockStreamEvent::FinalResponse(Finish {
        usage: Usage::default()
            .input_tokens(tokens.0)
            .output_tokens(tokens.1),
        reason: Some(reason),
        ..Finish::default()
    })
}

/// A reply the output limit cut off while the model was still reasoning: no text and no tool call.
pub fn cut_off(tokens: (u64, u64)) -> Vec<MockStreamEvent> {
    vec![
        MockStreamEvent::reasoning("Rounding down means dropping the added one"),
        ended(FinishReason::Length, tokens),
    ]
}

/// A reply of `events` that read and wrote `tokens`.
pub fn counted(mut events: Vec<MockStreamEvent>, tokens: (u64, u64)) -> Vec<MockStreamEvent> {
    events.push(ended(FinishReason::Stop, tokens));
    events
}

/// What the reply a recovery asks for holds, without its end: the boundary check's line and one `edit` of
/// `HALF_PATH` from `old` to `new`.
pub fn recovered(boundary: &str, old: &str, new: &str) -> Vec<MockStreamEvent> {
    vec![
        MockStreamEvent::text(format!("Boundary check: {boundary}")),
        MockStreamEvent::tool_call(
            "e1",
            "edit",
            json!({"path": HALF_PATH, "edits": [{"old_text": old, "new_text": new}]}),
        ),
    ]
}

pub fn call(id: &str, name: &str, arguments: Value) -> Vec<MockStreamEvent> {
    vec![
        MockStreamEvent::tool_call(id, name, arguments),
        MockStreamEvent::final_response_with_default_usage(),
    ]
}

pub fn say(text: &str) -> Vec<MockStreamEvent> {
    vec![
        MockStreamEvent::text(text),
        MockStreamEvent::final_response_with_default_usage(),
    ]
}

pub fn edit(id: &str, path: &str, old: &str, new: &str) -> Vec<MockStreamEvent> {
    call(
        id,
        "edit",
        json!({"path": path, "edits": [{"old_text": old, "new_text": new}]}),
    )
}

pub fn action(id: &str, parent: &str, extra: Value) -> Value {
    let mut config = json!({"kind": "action", "description": id});
    config
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    json!({"id": id, "label": id, "parentId": parent, "position": {"x": 0, "y": 0}, "config": config})
}

/// A flow whose turn tree takes a prompt that starts with "fix" as `code` and any other as `light`. When it
/// `chooses`, it lets both write and gives `code` the shell-write check and `light` no check. Its stop tree
/// sends a reply back once unless it starts with "done".
pub fn project_flow(dir: &Path, chooses: bool) -> FlowHarness {
    flow_of(dir, chooses, false)
}

/// The same flow, handing the agent the `helper` tree on `code`: the tree reports "helper ran" when the agent
/// runs it, and a `code` turn that ends without running it is sent back.
pub fn handing_flow(dir: &Path) -> FlowHarness {
    flow_of(dir, false, true)
}

fn flow_of(dir: &Path, chooses: bool, hands: bool) -> FlowHarness {
    let base = dir.join("tooling/treejev");
    fs::create_dir_all(base.join("trees")).unwrap();
    fs::create_dir_all(base.join("flows")).unwrap();
    let root = json!({"id": "isFix", "label": "isFix", "position": {"x": 0, "y": 0}, "config": {
        "kind": "noul", "statement": "isFix", "threshold": 0.5, "match": {"field": "prompt", "prefix": "fix"}, "trueChildId": "code", "falseChildId": "light"}});
    let tree = json!({"id": "turn", "name": "turn", "rootId": "isFix", "edges": {}, "globalState": {}, "nodes": {
        "isFix": root,
        "code": action("code", "isFix", match hands {
            true => json!({"directive": "Fix {{prompt}}.", "effects": {"delegate": [{"treeId": "helper", "instruction": "before you finish"}]}}),
            false => json!({"directive": "Fix {{prompt}}."}),
        }),
        "light": action("light", "isFix", json!({"directive": "Answer {{prompt}}."})),
    }});
    let finish = json!({"id": "finish", "name": "finish", "rootId": "isDone", "edges": {}, "globalState": {}, "nodes": {
        "isDone": {"id": "isDone", "label": "isDone", "position": {"x": 0, "y": 0}, "config": {
            "kind": "noul", "statement": "isDone", "threshold": 0.5, "match": {"field": "reply", "prefix": "done"}, "trueChildId": "release", "falseChildId": "hold"}},
        "release": action("release", "isDone", json!({})),
        "hold": action("hold", "isDone", json!({"effects": {"block": "Say done first."}})),
    }});
    let turn_step = match chooses {
        true => {
            json!({"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code", "light"], "guardrails": {"code": ["shell_writes"], "light": []}})
        }
        false => json!({"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn"}),
    };
    // The flow gates its own tree tool shut: the flow is not asked about a tree it handed over itself.
    let gate = json!({"id": "closed", "label": "Closed", "kind": "command", "matcher": "run_tree", "command": "echo '{\"block\":\"not through the gate\"}'"});
    let flow = json!({"id": "codebox_flow", "name": "Codebox flow", "lanes": {
        "UserPromptSubmit": {"steps": [turn_step]},
        "PreToolUse": {"steps": if hands { vec![gate] } else { Vec::new() }},
        "Stop": {"steps": [{"id": "finish", "label": "Finish", "kind": "tree", "treeId": "finish",
            "when": {"all": [{"path": "payload.stop_hook_active", "equals": false}]}}]},
    }});
    let helper = json!({"id": "helper", "name": "helper", "rootId": "helped", "edges": {}, "globalState": {}, "nodes": {
        "helped": {"id": "helped", "label": "helped", "position": {"x": 0, "y": 0}, "config": {"kind": "action", "description": "Helped", "effects": {"report": "helper ran"}}},
    }});
    fs::write(base.join("trees/helper.json"), helper.to_string()).unwrap();
    fs::write(base.join("trees/turn.json"), tree.to_string()).unwrap();
    fs::write(base.join("trees/finish.json"), finish.to_string()).unwrap();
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
    let state = std::env::temp_dir().join(format!(
        "codebox-kernel-guardrails-state-{}",
        std::process::id()
    ));
    unsafe { std::env::set_var("CODEBOX_FLOW_STATE_DIR", &state) };
    FlowHarness::discover(dir, "chosen-checks")
        .unwrap()
        .expect("the project names a harness flow")
}

/// The system prompt request `index` carried.
pub fn system(kernel: &Kernel, index: usize) -> String {
    let request = kernel
        .model
        .requests()
        .into_iter()
        .nth(index)
        .unwrap_or_else(|| panic!("the model was asked {} times", index + 1));
    let parts: Vec<String> = request
        .chat_history
        .iter()
        .filter_map(|message| match message.as_ref() {
            rig_core::completion::Message::System { content } => Some(content.clone()),
            _ => None,
        })
        .collect();
    parts.join("\n\n")
}

/// The turn endings the kernel settled, in order.
#[derive(Resource, Default)]
pub struct Ended(pub Vec<TurnOutcome>);

pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// The choice of the model `scripted` serves.
pub const SCRIPTED: &str = "scripted/model";

/// A scripted model and the connector that reaches it as `SCRIPTED`.
pub fn scripted(turns: Vec<Vec<MockStreamEvent>>) -> (MockCompletionModel, Models) {
    let model = MockCompletionModel::from_stream_turns(turns);
    let vendor = ProviderId::declare("scripted").unwrap();
    let served = model.clone();
    let mut connector = Connector::default();
    connector
        .catalog_mut()
        .insert(ModelSpec::new(vendor, "model").with_tools(true));
    connector.provide(
        vendor,
        move |spec: &ModelSpec,
              _: &Catalog,
              _: &Transport|
              -> Result<ErasedHandler, ConnectError> {
            Ok(ErasedHandler::new(ModelAdapter::<Completion>::new(
                spec.reference(),
                served.clone(),
            )))
        },
    );
    (model, Models(connector))
}

pub struct Kernel {
    pub app: App,
    pub agent: Entity,
    pub model: MockCompletionModel,
    _runtime: tokio::runtime::Runtime,
}

impl Kernel {
    /// A kernel whose agent talks to a scripted model, reached through the connector as any model is.
    pub fn new(
        dir: &Path,
        policy: TurnPolicyBridge,
        flow: Option<FlowHarness>,
        turns: Vec<Vec<MockStreamEvent>>,
    ) -> Self {
        let (model, models) = scripted(turns);
        let mut kernel = Self::on(dir, policy, flow, runtime(), models, SCRIPTED);
        kernel.model = model;
        kernel
    }

    /// A kernel whose agent talks to a scripted model and whose replies `response` checks.
    pub fn answering(
        dir: &Path,
        policy: TurnPolicyBridge,
        response: ResponseCheck,
        turns: Vec<Vec<MockStreamEvent>>,
    ) -> Self {
        let (model, models) = scripted(turns);
        let mut kernel = Self::built(
            HarnessConfig::for_project(dir),
            policy,
            None,
            Some(response),
            runtime(),
            models,
            SCRIPTED,
        );
        kernel.model = model;
        kernel
    }

    /// A kernel whose agent talks to a scripted model, under the project's flow, with `response` checking its
    /// replies.
    pub fn flowing_and_answering(
        dir: &Path,
        policy: TurnPolicyBridge,
        flow: FlowHarness,
        response: ResponseCheck,
        turns: Vec<Vec<MockStreamEvent>>,
    ) -> Self {
        let (model, models) = scripted(turns);
        let mut kernel = Self::built(
            HarnessConfig::for_project(dir),
            policy,
            Some(flow),
            Some(response),
            runtime(),
            models,
            SCRIPTED,
        );
        kernel.model = model;
        kernel
    }

    /// A kernel whose agent chooses `choice` among `models`. `runtime` is the one the models were built on.
    pub fn on(
        dir: &Path,
        policy: TurnPolicyBridge,
        flow: Option<FlowHarness>,
        runtime: tokio::runtime::Runtime,
        models: Models,
        choice: &str,
    ) -> Self {
        Self::built(
            HarnessConfig::for_project(dir),
            policy,
            flow,
            None,
            runtime,
            models,
            choice,
        )
    }

    /// A kernel on `config`, whose agent talks to a scripted model: for a test that says where the harness
    /// finds what it runs.
    pub fn configured(
        config: HarnessConfig,
        policy: TurnPolicyBridge,
        turns: Vec<Vec<MockStreamEvent>>,
    ) -> Self {
        let (model, models) = scripted(turns);
        let mut kernel = Self::built(config, policy, None, None, runtime(), models, SCRIPTED);
        kernel.model = model;
        kernel
    }

    fn built(
        config: HarnessConfig,
        policy: TurnPolicyBridge,
        flow: Option<FlowHarness>,
        response: Option<ResponseCheck>,
        runtime: tokio::runtime::Runtime,
        models: Models,
        choice: &str,
    ) -> Self {
        let model = MockCompletionModel::from_stream_turns(Vec::<Vec<MockStreamEvent>>::new());

        let mut app = App::new();
        app.add_plugins(TaskPoolPlugin::default())
            .init_resource::<Ended>();
        let run = KernelRun {
            config,
            policy,
            flow,
            response,
            models,
            choice: choice.to_string(),
            session_id: None,
        };
        add_harness(&mut app, run, runtime.handle().clone());
        app.add_observer(
            |settled: On<Add<Settled>>, turns: Query<&TurnOutcome>, mut ended: ResMut<Ended>| {
                ended.0.extend(turns.get(settled.entity).cloned());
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
            _runtime: runtime,
        }
    }

    /// Sends the user's message and runs the kernel until one more turn has ended.
    pub fn turn(&mut self, prompt: &str) {
        let before = self.app.world().resource::<Ended>().0.len();
        self.app
            .world_mut()
            .trigger(Deliver::new(self.agent, prompt, DeliveryMode::Steer));
        let started = std::time::Instant::now();
        while self.app.world().resource::<Ended>().0.len() == before {
            assert!(
                started.elapsed() < std::time::Duration::from_secs(20),
                "the turn ended: {}",
                self.said()
            );
            self.app.update();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    pub fn said(&self) -> String {
        serde_json::to_string(
            &self
                .app
                .world()
                .get::<Conversation>(self.agent)
                .unwrap()
                .messages()
                .to_vec(),
        )
        .unwrap()
    }

    pub fn last_reply(&self) -> String {
        match self.app.world().resource::<Ended>().0.last() {
            Some(TurnOutcome::Answered(message)) => serde_json::to_string(message).unwrap(),
            other => panic!("the turn ended answered: {other:?}"),
        }
    }

    pub fn guardrails(&self) -> Vec<String> {
        self.app
            .world()
            .get::<TurnPolicy>(self.agent)
            .unwrap()
            .0
            .profile
            .active_guardrails
            .clone()
    }
}
