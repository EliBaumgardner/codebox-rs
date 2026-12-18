//! The harness's own tools on Rig's kernel, beside the file and shell tools Rig provides. `verify_claims` and
//! `refactor_tool` are built for each call in the directory the call works in. `run_gates` reads the lines the
//! calling agent's turn changed, which the guardrails plugin keeps on the turn, so it is an open tool that a
//! system answers. Each tool has the name, the description and the answer it has in the hand-written loop, and
//! the two C++ tools are registered only for a C++ project.

use std::path::PathBuf;
use std::sync::Arc;

use bevy_tasks::AsyncComputeTaskPool;
use rig_core::schemars::JsonSchema;
use rig_core::tool::{Scope, ToolErrorKind, ToolOutput, ToolResult, Touches};
use rig_ecs::prelude::*;
use rig_harness::per_call::{AppPerCallExt, CallPlace, PerCallTool};
use serde::Deserialize;
use serde_json::Value;
use tokio::runtime::Handle;

use crate::checks::{
    ToolExecutionResult, harness_tool_definitions, mutating_refactor_tool, refactor_tool_result,
    run_gates_result, verify_claims_result,
};
use crate::config::HarnessConfig;
use crate::detect_cxx_workspace;
use crate::kernel_guardrails::TurnChanges;

/// Registers the harness's own tools. `tokio` runs the ones that start a process or read the project.
pub struct HarnessToolsPlugin {
    config: Arc<HarnessConfig>,
    tokio: Handle,
}

impl HarnessToolsPlugin {
    pub fn new(config: HarnessConfig, tokio: Handle) -> Self {
        Self {
            config: Arc::new(config),
            tokio,
        }
    }
}

impl Plugin for HarnessToolsPlugin {
    fn build(&self, app: &mut App) {
        let project_dir = self.config.project_dir.clone();
        app.insert_resource(HarnessTools {
            config: self.config.clone(),
            tokio: self.tokio.clone(),
        })
        .add_tool_per_call(
            VerifyClaims {
                project_dir: project_dir.clone(),
            },
            ToolOptions::default(),
        );
        if detect_cxx_workspace(&project_dir) {
            let reads = ToolOptions {
                footprint: Some(Touches::Reads(Scope::Anything)),
            };
            app.add_tool_per_call(
                RefactorTool {
                    project_dir,
                    tokio: self.tokio.clone(),
                },
                ToolOptions::default(),
            )
            .add_open_tool(RUN_GATES, &defined(RUN_GATES).0, reads, on_run_gates);
        }
    }
}

#[derive(Resource)]
struct HarnessTools {
    config: Arc<HarnessConfig>,
    tokio: Handle,
}

const RUN_GATES: &str = "run_gates";

/// The description and parameters of the harness's tool `name`.
fn defined(name: &str) -> (String, Value) {
    let found = harness_tool_definitions()
        .into_iter()
        .find(|definition| definition.name.as_str() == name);
    found
        .map(|definition| (definition.description, definition.parameters))
        .unwrap_or_default()
}

fn failure(text: String) -> ToolExecutionError {
    ToolExecutionError::new(ToolErrorKind::Other, text)
}

fn answered(result: ToolExecutionResult) -> Result<String, ToolExecutionError> {
    if result.is_error {
        Err(failure(result.output))
    } else {
        Ok(result.output)
    }
}

/// Checks the `file:line` quotes a reply is about to make against the files on disk.
#[derive(Clone)]
pub struct VerifyClaims {
    project_dir: PathBuf,
}

impl Tool for VerifyClaims {
    const NAME: &'static str = "verify_claims";
    type Args = Value;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        defined(Self::NAME).0
    }

    fn parameters(&self) -> Value {
        defined(Self::NAME).1
    }

    fn footprint(&self, _: &Value) -> Touches {
        Touches::Reads(Scope::Anything)
    }

    async fn call(&self, _: &mut ToolContext, args: Value) -> Result<String, ToolExecutionError> {
        answered(verify_claims_result(&self.project_dir, &args))
    }
}

impl PerCallTool for VerifyClaims {
    fn at(&self, place: CallPlace) -> Self {
        Self {
            project_dir: place.base,
        }
    }
}

/// Runs one of the `refactor.*` commands in the project.
#[derive(Clone)]
pub struct RefactorTool {
    project_dir: PathBuf,
    tokio: Handle,
}

impl Tool for RefactorTool {
    const NAME: &'static str = "refactor_tool";
    type Args = Value;
    type Output = String;
    type Error = ToolExecutionError;

    fn description(&self) -> String {
        defined(Self::NAME).0
    }

    fn parameters(&self) -> Value {
        defined(Self::NAME).1
    }

    fn footprint(&self, args: &Value) -> Touches {
        if mutating_refactor_tool(args).is_some() {
            Touches::Writes(Scope::Anything)
        } else {
            Touches::Reads(Scope::Anything)
        }
    }

    async fn call(&self, _: &mut ToolContext, args: Value) -> Result<String, ToolExecutionError> {
        let project_dir = self.project_dir.clone();
        let ran = self
            .tokio
            .spawn(async move { refactor_tool_result(&project_dir, &args).await });
        answered(ran.await.map_err(|join| failure(join.to_string()))?)
    }
}

impl PerCallTool for RefactorTool {
    fn at(&self, place: CallPlace) -> Self {
        Self {
            project_dir: place.base,
            tokio: self.tokio.clone(),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "rig_core::schemars")]
struct RunGatesArgs {
    /// `native-cxx` (the default) or `subprocess`.
    #[serde(default)]
    backend: Option<String>,
}

/// Answers a `run_gates` call with the C++ gates on the lines the calling agent's turn changed.
fn on_run_gates(
    called: On<ToolCalled<RunGatesArgs>>,
    agents: Query<&ActiveTurn>,
    turns: Query<&TurnChanges>,
    tools: Res<HarnessTools>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    let changes = agents
        .get(called.agent)
        .ok()
        .and_then(|active| turns.get(active.turn()).ok());
    let touched = changes.map(TurnChanges::touched_lines).unwrap_or_default();
    let (config, backend) = (
        tools.config.clone(),
        called
            .args
            .backend
            .clone()
            .unwrap_or_else(|| "native-cxx".to_string()),
    );
    let ran = tools
        .tokio
        .spawn(async move { run_gates_result(&config, &backend, &touched).await });
    let work = async move {
        match ran.await {
            Ok(result) if result.is_error => Outcome::from(
                ToolResult::failed(failure(result.output.clone()))
                    .with_output(ToolOutput::text(result.output)),
            ),
            Ok(result) => Outcome::from(ToolResult::success(ToolOutput::text(result.output))),
            Err(join) => Outcome::from(ToolResult::failed(failure(join.to_string()))),
        }
    };
    commands.entity(called.call).insert(Running::answering(
        AsyncComputeTaskPool::get(),
        &wake,
        work,
    ));
}
