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
pub use codebox_rig_adapter::kernel_run::{add_harness, KernelRun};
pub use codebox_rig_adapter::kernel_tools::HarnessToolsPlugin;
pub use codebox_rig_adapter::{HarnessConfig, TurnPolicyBridge};
pub use codebox_runtime::flow::FlowHarness;
pub use codebox_runtime::{PermissionMode, TurnProfile, GUARD_ORPHANED_CALLER};
pub use rig_core::catalog::{Catalog, Connector, ModelSpec, Transport};
pub use rig_core::providers::registry::{ConnectError, ProviderId};
pub use rig_core::operation::Completion;
pub use rig_core::serve::adapters::ModelAdapter;
pub use rig_core::serve::ErasedHandler;
pub use rig_core::test_utils::{MockCompletionModel, MockStreamEvent};
pub use rig_ecs::effects::Handler;
pub use rig_ecs::prelude::*;
pub use rig_ecs::session_log::SessionStore;
pub use rig_harness::per_call::{AppPerCallExt, PerCallShell};
pub use rig_harness::services::{ProjectRoot, TokioRuntime};
pub use rig_memory::MemoryStore;
pub use rig_tools::{Edit, Read, Shell, Write};
pub use serde_json::{json, Value};

static PROJECTS: AtomicUsize = AtomicUsize::new(0);

pub const ENGINE: &str = "int Engine::pick(int a) {\n    return a;\n}\n";
pub const NODE: &str = "void Node::rebalance() {\n    step();\n}\n\nvoid Node::tick() {\n    rebalance();\n}\n";

pub fn cxx_project(source: &str) -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("codebox-kernel-guardrails-{}-{number}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::create_dir_all(dir.join("Source")).unwrap();
    fs::write(dir.join("CMakeLists.txt"), "project(x)\n").unwrap();
    fs::write(dir.join("Source/Engine.cpp"), source).unwrap();
    dir.canonicalize().unwrap()
}

pub fn plain_project() -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("codebox-kernel-plain-{}-{number}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".git")).unwrap();
    fs::write(dir.join("notes.txt"), "one\n").unwrap();
    dir.canonicalize().unwrap()
}

pub fn write_policy(dir: &Path) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile_for_project(TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx"), dir)
}

pub fn read_policy(dir: &Path) -> TurnPolicyBridge {
    TurnPolicyBridge::from_profile_for_project(TurnProfile::for_mode(PermissionMode::ReadOnly, "general"), dir)
}

pub fn without(dir: &Path, guards: &[&str]) -> TurnPolicyBridge {
    let mut profile = TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx");
    profile.active_guardrails.retain(|guard| !guards.contains(&guard.as_str()));
    TurnPolicyBridge::from_profile_for_project(profile, dir)
}

pub fn call(id: &str, name: &str, arguments: Value) -> Vec<MockStreamEvent> {
    vec![MockStreamEvent::tool_call(id, name, arguments), MockStreamEvent::final_response_with_default_usage()]
}

pub fn say(text: &str) -> Vec<MockStreamEvent> {
    vec![MockStreamEvent::text(text), MockStreamEvent::final_response_with_default_usage()]
}

pub fn edit(id: &str, path: &str, old: &str, new: &str) -> Vec<MockStreamEvent> {
    call(id, "edit", json!({"path": path, "edits": [{"old_text": old, "new_text": new}]}))
}

/// The turn endings the kernel settled, in order.
#[derive(Resource, Default)]
pub struct Ended(pub Vec<TurnOutcome>);

pub fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap()
}

/// The choice of the model `scripted` serves.
pub const SCRIPTED: &str = "scripted/model";

/// A scripted model and the connector that reaches it as `SCRIPTED`.
pub fn scripted(turns: Vec<Vec<MockStreamEvent>>) -> (MockCompletionModel, Models) {
    let model = MockCompletionModel::from_stream_turns(turns);
    let vendor = ProviderId::declare("scripted").unwrap();
    let served = model.clone();
    let mut connector = Connector::default();
    connector.catalog_mut().insert(ModelSpec::new(vendor, "model").with_tools(true));
    connector.provide(vendor, move |spec: &ModelSpec, _: &Catalog, _: &Transport| -> Result<ErasedHandler, ConnectError> {
        Ok(ErasedHandler::new(ModelAdapter::<Completion>::new(spec.reference(), served.clone())))
    });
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
    pub fn new(dir: &Path, policy: TurnPolicyBridge, flow: Option<FlowHarness>, turns: Vec<Vec<MockStreamEvent>>) -> Self {
        let (model, models) = scripted(turns);
        let mut kernel = Self::on(dir, policy, flow, runtime(), models, SCRIPTED);
        kernel.model = model;
        kernel
    }

    /// A kernel whose agent talks to a scripted model and whose replies `response` checks.
    pub fn answering(dir: &Path, policy: TurnPolicyBridge, response: ResponseCheck, turns: Vec<Vec<MockStreamEvent>>) -> Self {
        let (model, models) = scripted(turns);
        let mut kernel = Self::built(dir, policy, None, Some(response), runtime(), models, SCRIPTED);
        kernel.model = model;
        kernel
    }

    /// A kernel whose agent chooses `choice` among `models`. `runtime` is the one the models were built on.
    pub fn on(dir: &Path, policy: TurnPolicyBridge, flow: Option<FlowHarness>, runtime: tokio::runtime::Runtime, models: Models, choice: &str) -> Self {
        Self::built(dir, policy, flow, None, runtime, models, choice)
    }

    fn built(dir: &Path, policy: TurnPolicyBridge, flow: Option<FlowHarness>, response: Option<ResponseCheck>, runtime: tokio::runtime::Runtime, models: Models, choice: &str) -> Self {
        let model = MockCompletionModel::from_stream_turns(Vec::<Vec<MockStreamEvent>>::new());

        let mut app = App::new();
        app.add_plugins(TaskPoolPlugin::default()).init_resource::<Ended>();
        let run = KernelRun { config: HarnessConfig::for_project(dir), policy, flow, response, models, choice: choice.to_string() };
        add_harness(&mut app, run, runtime.handle().clone());
        app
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
    pub fn turn(&mut self, prompt: &str) {
        let before = self.app.world().resource::<Ended>().0.len();
        self.app.world_mut().trigger(Deliver::new(self.agent, prompt, DeliveryMode::Steer));
        let started = std::time::Instant::now();
        while self.app.world().resource::<Ended>().0.len() == before {
            assert!(started.elapsed() < std::time::Duration::from_secs(20), "the turn ended: {}", self.said());
            self.app.update();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    pub fn said(&self) -> String {
        serde_json::to_string(&self.app.world().get::<Conversation>(self.agent).unwrap().messages().to_vec()).unwrap()
    }

    pub fn last_reply(&self) -> String {
        match self.app.world().resource::<Ended>().0.last() {
            Some(TurnOutcome::Answered(message)) => serde_json::to_string(message).unwrap(),
            other => panic!("the turn ended answered: {other:?}"),
        }
    }

    pub fn guardrails(&self) -> Vec<String> {
        self.app.world().get::<TurnPolicy>(self.agent).unwrap().0.profile.active_guardrails.clone()
    }
}
