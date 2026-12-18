//! The session's part of a turn on Rig's kernel: which tools the turn's policy leaves the agent, and the
//! directory the agent works in. The tools are kept on the agent as `Offered`, set each time the agent is
//! given a policy, and every request of the agent's turn is cut to them before it is sent. A tool left out is
//! not offered, and a call of one all the same still reaches the guardrails, which refuse it in their own
//! words. A turn that only talks starts with one tool, `load_tools`, which gives the rest when the model asks. The directory is the agent's
//! `WorkDir`, which Rig's file tools and commands work in; `change_directory` moves it, and the calls of the
//! same reply that come after the move wait for it and then work in the new directory, as they do in the
//! hand-written loop, which runs a reply's calls in order. The model reads the directory, the permission mode
//! and the backend from a section of the system prompt.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy_tasks::AsyncComputeTaskPool;
use rig_core::completion::Message;
use rig_core::schemars::JsonSchema;
use rig_core::tool::{Scope, ToolErrorKind, ToolOutput, ToolResult, Touches};
use rig_ecs::prelude::*;
use rig_harness::per_call::{CallPlace, PerCallTools};
use rig_harness::services::{ProjectRoot, WorkDir};
use serde::Deserialize;

use crate::TurnPolicyBridge;
use crate::config::HarnessConfig;
use crate::kernel_guardrails::TurnPolicy;
use crate::prompt::preserves_kv_prefix_cache;
use codebox_runtime::TurnMode;

pub const LOAD_TOOLS: &str = "load_tools";
pub const CHANGE_DIRECTORY: &str = "change_directory";

/// The tag of the system prompt's section that says where and how the session works.
pub const SESSION_STATE: &str = "session_state";

/// What every turn that works in the project may use.
const INSPECTING: [&str; 5] = ["read", "list", "search", CHANGE_DIRECTORY, "verify_claims"];
/// What a turn in a C++ project may use besides.
const CXX: [&str; 2] = ["run_gates", "refactor_tool"];
/// What only a turn that may write may use.
const WRITING: [&str; 3] = ["edit", "write", "shell"];

/// Keeps each agent's tools and directory as its turn's policy and its own moves leave them.
pub struct SessionPlugin {
    config: Arc<HarnessConfig>,
}

impl SessionPlugin {
    pub fn new(config: HarnessConfig) -> Self {
        Self {
            config: Arc::new(config),
        }
    }
}

impl Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        let reads = || ToolOptions {
            footprint: Some(Touches::Reads(Scope::Anything)),
        };
        app.insert_resource(Session(self.config.clone()))
            .add_open_tool(LOAD_TOOLS, "Load the workspace tools (reading, listing and searching files, and what else this turn allows).", reads(), on_load_tools)
            .add_open_tool(
                CHANGE_DIRECTORY,
                "Move the active session working directory to a new existing folder (supports relative, absolute, or ~ paths).",
                // A move changes where every later call works, so the reply's later calls wait for it.
                ToolOptions { footprint: Some(Touches::Writes(Scope::Anything)) },
                on_change_directory,
            )
            .add_observer(on_policy)
            .add_observer(on_moved)
            .add_systems(AgentPass, offer.in_set(PrepareSystems::Edit));
    }
}

#[derive(Resource)]
struct Session(Arc<HarnessConfig>);

/// On an agent: the tools its requests offer the model.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Offered(pub Vec<&'static str>);

/// The tools every request keeps whatever its turn's policy: a tool a plugin registers for its own decisions,
/// such as the flow's tree tool, which no policy lists.
#[derive(Resource, Default)]
pub struct AlwaysOffered(pub Vec<&'static str>);

/// The requests of a turn that were admitted since the last pass, each with its agent.
type NewRequests<'w, 's> = Query<
    'w,
    's,
    (&'static mut ModelRequest, &'static ForAgent),
    (Added<Admitted>, With<TurnCall>),
>;

/// Before a request is sent: its tools are cut to those its agent is offered.
fn offer(mut requests: NewRequests, agents: Query<&Offered>, always: Option<Res<AlwaysOffered>>) {
    for (mut call, &ForAgent(agent)) in &mut requests {
        let Ok(Offered(names)) = agents.get(agent) else {
            continue;
        };
        let kept = |name: &str| {
            names.contains(&name)
                || always
                    .as_ref()
                    .is_some_and(|always| always.0.contains(&name))
        };
        if call
            .request
            .tools
            .iter()
            .any(|tool| !kept(tool.name.as_str()))
        {
            call.request_mut()
                .tools
                .retain(|tool| kept(tool.name.as_str()));
        }
    }
}

/// The tools `policy` leaves a turn, by the names the kernel's tools have.
pub fn policy_tools(policy: &TurnPolicyBridge) -> Vec<&'static str> {
    let mut tools = INSPECTING.to_vec();
    if policy.cxx_backend_enabled {
        tools.extend(CXX);
    }
    if policy.allow_writes {
        tools.extend(WRITING);
    }
    tools
}

/// What the session-state section says: the directory paths are taken from, the permission mode, the backend.
fn session_state(dir: &Path, policy: &TurnPolicyBridge) -> String {
    format!(
        "cwd={} permission_mode={} backend={}\nA relative path a tool is given is taken from cwd.",
        dir.display(),
        policy.permission_mode.as_str(),
        policy.profile.active_backend
    )
}

/// Whether the agent has had a reply yet: a turn that only talks keeps its one tool only before the first.
fn has_replied(conversation: &Conversation) -> bool {
    conversation
        .messages()
        .iter()
        .any(|message| matches!(message.as_ref(), Message::Assistant(_)))
}

/// An agent given a policy is offered the policy's tools, and its session-state section says the policy's mode.
fn on_policy(
    given: On<Insert<TurnPolicy>>,
    agents: Query<(&TurnPolicy, Option<&Conversation>, Option<&WorkDir>)>,
    mut sections: Query<(&mut PromptSection, &SectionOf)>,
    session: Res<Session>,
    root: Res<ProjectRoot>,
    mut commands: Commands,
) {
    let agent = given.entity;
    let Ok((TurnPolicy(policy), conversation, dir)) = agents.get(agent) else {
        return;
    };
    let talking = policy.profile.mode == TurnMode::Chat
        && !conversation.is_some_and(has_replied)
        && !preserves_kv_prefix_cache(&session.0);
    let offered = if talking {
        vec![LOAD_TOOLS]
    } else {
        policy_tools(policy)
    };
    commands.entity(agent).try_insert(Offered(offered));
    let text = session_state(dir.map_or(root.0.as_path(), |dir| dir.0.as_path()), policy);
    write_state(agent, text, &mut sections, &mut commands);
}

/// The tool calls that have not started, each with its agent, where it works and its handler.
type CallsToStart<'w, 's> = Query<
    'w,
    's,
    (
        &'static ToolRequest,
        &'static ForAgent,
        &'static mut CallPlace,
        &'static mut CallHandler,
    ),
    (ToolCalls, Without<Started>),
>;

/// An agent that moved has its session-state section say where to, and its calls that have not started, which
/// were placed in the directory it left, are built again for the one it moved to.
fn on_moved(
    moved: On<Insert<WorkDir>>,
    agents: Query<(&TurnPolicy, &WorkDir)>,
    mut sections: Query<(&mut PromptSection, &SectionOf)>,
    mut calls: CallsToStart,
    tools: PerCallTools,
    mut commands: Commands,
) {
    let Ok((TurnPolicy(policy), dir)) = agents.get(moved.entity) else {
        return;
    };
    write_state(
        moved.entity,
        session_state(&dir.0, policy),
        &mut sections,
        &mut commands,
    );
    for (request, &ForAgent(agent), mut place, mut handler) in &mut calls {
        if agent != moved.entity {
            continue;
        }
        (place.base, place.confine) = (dir.0.clone(), true);
        if let Some(built) = tools.build(request.call.function.name.as_str(), place.clone()) {
            *handler = built;
        }
    }
}

fn write_state(
    agent: Entity,
    text: String,
    sections: &mut Query<(&mut PromptSection, &SectionOf)>,
    commands: &mut Commands,
) {
    let own = sections
        .iter_mut()
        .find(|(section, of)| of.0 == agent && section.tag == SESSION_STATE);
    match own {
        Some((mut section, _)) => {
            if section.text != text {
                section.text = text;
            }
        }
        None => {
            commands.spawn((
                PromptSection::new(PromptSection::ORDER_ENVIRONMENT, SESSION_STATE, text),
                SectionOf(agent),
            ));
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "rig_core::schemars")]
struct LoadToolsArgs {}

/// Answers `load_tools`: the calling agent is offered its policy's tools from its next request on.
fn on_load_tools(
    called: On<ToolCalled<LoadToolsArgs>>,
    agents: Query<&TurnPolicy>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    let tools = agents
        .get(called.agent)
        .map(|TurnPolicy(policy)| policy_tools(policy))
        .unwrap_or_default();
    commands
        .entity(called.agent)
        .try_insert(Offered(tools.clone()));
    let said = format!("Loaded the workspace tools: {}.", tools.join(", "));
    answer(called.call, Ok(said), &wake, &mut commands);
}

#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "rig_core::schemars")]
struct ChangeDirectoryArgs {
    /// The folder to move to: absolute, relative to the session's directory, or starting with `~`.
    path: String,
}

/// Answers `change_directory`: the calling agent works in the folder named from then on.
fn on_change_directory(
    called: On<ToolCalled<ChangeDirectoryArgs>>,
    agents: Query<Option<&WorkDir>>,
    root: Res<ProjectRoot>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    let from = agents
        .get(called.agent)
        .ok()
        .flatten()
        .map_or_else(|| root.0.clone(), |dir| dir.0.clone());
    let result = match moved_to(&from, &called.args.path) {
        Ok(dir) => {
            let said = format!("Moved session directory to `{}`.", dir.display());
            commands.entity(called.agent).try_insert(WorkDir(dir));
            Ok(said)
        }
        Err(why) => Err(why),
    };
    answer(called.call, result, &wake, &mut commands);
}

/// The existing folder `path` names from `from`.
fn moved_to(from: &Path, path: &str) -> Result<PathBuf, String> {
    let named = path.trim();
    let home = named
        .strip_prefix('~')
        .and_then(|rest| std::env::home_dir().map(|home| home.join(rest.trim_start_matches('/'))));
    let candidate = home.unwrap_or_else(|| from.join(named));
    if !candidate.is_dir() {
        return Err(format!("Directory not found: `{}`", candidate.display()));
    }
    Ok(std::fs::canonicalize(&candidate).unwrap_or(candidate))
}

fn answer(call: Entity, result: Result<String, String>, wake: &Wake, commands: &mut Commands) {
    let outcome = match result {
        Ok(said) => Outcome::from(ToolResult::success(ToolOutput::text(said))),
        Err(why) => Outcome::from(
            ToolResult::failed(ToolExecutionError::new(ToolErrorKind::Other, why.clone()))
                .with_output(ToolOutput::text(why)),
        ),
    };
    commands.entity(call).insert(Running::answering(
        AsyncComputeTaskPool::get(),
        wake,
        async move { outcome },
    ));
}
