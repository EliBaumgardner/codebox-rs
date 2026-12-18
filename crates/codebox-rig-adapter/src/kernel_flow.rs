//! The project's flow as a plugin on Rig's kernel. A project that names a flow for this harness has its trees
//! decide the turn at the kernel's own stages: a message the user sends waits at Gate while the turn tree
//! decides the turn, and goes to the model carrying the tree's directive; each tool call waits at Gate while
//! the flow is asked about it, and a denial is the call's answer; a result waits in Review while the flow notes
//! it, and the notes are added to it; a turn's proposed ending waits in Review while the flow judges the reply,
//! and feedback goes back to the agent as the turn's next step. The flow's lanes are async and may call a
//! decision model, so each question runs on tokio behind a hold on the effect it is about. A flow that hands
//! trees to the agent gives it the `run_tree` tool, which every request offers whatever the turn's policy. What
//! the flow reports for the person running the turn (at its start, from a tree the agent ran, with its
//! judgement of an ending) is a notice, which a view shows and the model never reads, and is kept on the agent
//! for a run nobody sits at to put after its answer.
#![allow(clippy::type_complexity)]

use std::sync::{Arc, Mutex};

use bevy_tasks::AsyncComputeTaskPool;
use codebox_runtime::flow::harness::TREE_TOOL;
use codebox_runtime::flow::{FlowHarness, ToolEvent, ToolGate, ToolNote, TurnEnd, TurnStart};
use codebox_runtime::trees::State;
use rig_core::schemars::JsonSchema;
use rig_core::tool::{ToolErrorKind, ToolExecutionError, ToolOutput, ToolResult};
use rig_ecs::prelude::*;
use rig_harness::services::TokioRuntime;
use serde::Deserialize;
use serde_json::Value;

use crate::TraceToolCall;
use crate::flow_gate::{flow_tool_event, last_reply};
use crate::kernel_hold::Judged;
use crate::kernel_hold::{
    Answer, Applied, Asked, Ending, HoldPlugin, JudgesEnding, Returned, TakeEndings, add_to_result,
    ask, ask_again, ask_ending, reply_text, said, take, take_ending,
};
use crate::kernel_session::AlwaysOffered;

/// Who the flow's decisions and messages are recorded as coming from.
pub const FLOW_AUTHOR: &str = "codebox-flow";

const HOLD_NAME: &str = "the project's flow";

/// Runs a project's flow at the kernel's stages. The app provides a [`TokioRuntime`].
pub struct FlowPlugin {
    harness: Arc<FlowHarness>,
}

impl FlowPlugin {
    pub fn new(harness: FlowHarness) -> Self {
        Self {
            harness: Arc::new(harness),
        }
    }
}

impl Plugin for FlowPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<HoldPlugin>() {
            app.add_plugins(HoldPlugin);
        }
        let mut trees: Vec<String> = Vec::new();
        for tree in self.harness.agent_trees() {
            if !trees.contains(&tree.tree_id) {
                trees.push(tree.tree_id);
            }
        }
        if !trees.is_empty() {
            let description = format!(
                "Run one of the project's decision trees, the tool the project's instructions call mcp__treejev__treejev_evaluate, \
                 with the same tree_id, state and units, and follow the directive it returns; where they ask for a field's text as \
                 {{\"file\": path}}, a turn that may not write files gives the text itself. Trees: {}.",
                trees.join(", ")
            );
            app.add_open_tool(TREE_TOOL, &description, ToolOptions::default(), on_run_tree);
            app.world_mut()
                .get_resource_or_init::<AlwaysOffered>()
                .0
                .push(TREE_TOOL);
        }
        app.insert_resource(ProjectFlow(self.harness.clone()))
            .init_resource::<TreeReports>()
            .add_observer(ask_again::<TurnEnd>)
            .add_observer(|added: On<Add<Agent>>, mut commands: Commands| {
                commands
                    .entity(added.entity)
                    .try_insert((FlowReports::default(), HeldReplies::default()));
            })
            .add_systems(
                Update,
                (
                    (take::<TurnStart>, take::<ToolGate>, take::<ToolNote>)
                        .after(PollTasks)
                        .before(AgentLoop),
                    (keep_tree_reports, keep_ending_reports)
                        .after(PollTasks)
                        .before(TakeEndings),
                    take_ending::<TurnEnd>.in_set(TakeEndings),
                ),
            )
            .add_systems(
                AgentPass,
                (
                    ask_turn_start,
                    apply_turn_start,
                    ask_tool_gate,
                    apply_tool_gate,
                )
                    .in_set(Stage::Gate),
            )
            .add_systems(
                AgentPass,
                (ask_tool_note, apply_tool_note).in_set(ReviewSystems::Edit),
            )
            .add_systems(AgentPass, ask_turn_end.in_set(ReviewSystems::Act));
    }
}

/// The project's flow, which the guardrails read the unit checks from.
#[derive(Resource)]
pub(crate) struct ProjectFlow(pub(crate) Arc<FlowHarness>);

/// On an agent: what the flow's turn tree decided for the turn its last message started.
#[derive(Component, Clone, Debug)]
pub struct TurnDecision(pub TurnStart);

/// What starts a line the flow reports for the person running the turn.
pub const REPORT_MARK: &str = "[codebox] ";

/// On an agent: what the flow reported for the person running the turn, since the turn's start.
#[derive(Component, Clone, Debug, Default)]
pub struct FlowReports(pub Vec<String>);

/// On an agent: the replies the flow held at a turn's end and sent back, since the turn's start. The last one is
/// the answer when the model ends with nothing after the hold, as a hold that asks only for corrections allows;
/// a reply the model sends after it is the answer instead (`answer_with_held` in `kernel_run.rs`).
#[derive(Component, Clone, Debug, Default)]
pub struct HeldReplies(pub Vec<String>);

/// The reports of trees agents ran, each with its agent, until they are put on the agent.
#[derive(Resource, Clone, Default)]
struct TreeReports(Arc<Mutex<Vec<(Entity, Vec<String>)>>>);

/// What `run_tree` is called with.
#[derive(Deserialize, JsonSchema)]
#[schemars(crate = "rig_core::schemars")]
struct RunTreeArgs {
    /// The tree to run.
    tree_id: String,
    /// The facts of this case, one field per input the tree names. A field may be {"file": path} to pass a file's text.
    state: serde_json::Map<String, Value>,
    /// For a tree that judges many items: one object per item, each with an "id".
    #[serde(default)]
    units: Option<Vec<Value>>,
}

/// Answers `run_tree`: the tree runs on tokio, its text is the call's result and its reports are kept.
fn on_run_tree(
    called: On<ToolCalled<RunTreeArgs>>,
    flow: Res<ProjectFlow>,
    reports: Res<TreeReports>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    let (harness, kept, agent) = (flow.0.clone(), reports.0.clone(), called.agent);
    let state: State = called.args.state.clone().into_iter().collect();
    let (tree_id, units) = (called.args.tree_id.clone(), called.args.units.clone());
    let run = tokio
        .0
        .spawn(async move { harness.run_tree(&tree_id, &state, units.as_deref()).await });
    let failed = |why: String| {
        Outcome::from(
            ToolResult::failed(ToolExecutionError::new(ToolErrorKind::Other, why.clone()))
                .with_output(ToolOutput::text(why)),
        )
    };
    let work = async move {
        match run.await {
            Ok(Ok(run)) => {
                kept.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push((agent, run.reports));
                match run.is_error {
                    true => failed(run.text),
                    false => Outcome::from(ToolResult::success(ToolOutput::text(run.text))),
                }
            }
            Ok(Err(failure)) => failed(format!("the project's flow failed: {failure}")),
            Err(join) => failed(join.to_string()),
        }
    };
    commands.entity(called.call).insert(Running::answering(
        AsyncComputeTaskPool::get(),
        &wake,
        work,
    ));
}

/// Tells the person at `agent` what the flow reported, as one notice.
fn tell(agent: Entity, reports: &[String], notices: &mut MessageWriter<Notice>) {
    if !reports.is_empty() {
        notices.write(Notice::info(
            agent,
            format!("{REPORT_MARK}{}", reports.join("\n")),
        ));
    }
}

/// Before the endings are taken: the reports of trees agents ran are told and put on their agents.
fn keep_tree_reports(
    pending: Res<TreeReports>,
    mut agents: Query<&mut FlowReports>,
    mut notices: MessageWriter<Notice>,
) {
    let ran = std::mem::take(
        &mut *pending
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    );
    for (agent, reports) in ran {
        tell(agent, &reports, &mut notices);
        if let Ok(mut kept) = agents.get_mut(agent) {
            kept.0.extend(reports);
        }
    }
}

/// Before the endings are taken: what the flow reported with its judgement of an ending is told and put on the
/// turn's agent, and a reply the flow sends back is kept on the agent, the answer if nothing follows it.
fn keep_ending_reports(
    holds: Query<(&HoldOf, &Done<Result<TurnEnd, String>>), Without<Judged>>,
    turns: Query<(&TurnOf, &TurnOutcome)>,
    mut agents: Query<(&mut FlowReports, &mut HeldReplies)>,
    mut notices: MessageWriter<Notice>,
) {
    for (held, done) in &holds {
        let Ok(
            end @ (TurnEnd::Release { reports }
            | TurnEnd::Retry { reports, .. }
            | TurnEnd::Stop { reports, .. }),
        ) = &done.0
        else {
            continue;
        };
        let Ok((&TurnOf(agent), outcome)) = turns.get(held.0) else {
            continue;
        };
        tell(agent, reports, &mut notices);
        let Ok((mut kept, mut replies)) = agents.get_mut(agent) else {
            continue;
        };
        kept.0.extend(reports.iter().cloned());
        if let (TurnEnd::Retry { feedback, .. }, TurnOutcome::Answered(message)) = (end, outcome) {
            let reply = reply_text(message);
            if !reply.trim().is_empty() {
                replies.0.push(reply);
                let line = feedback.lines().next().unwrap_or_default();
                let reason = line.split_inclusive(". ").next().unwrap_or(line).trim_end();
                kept.0.push(format!(
                    "The project's flow sent this turn's reply back once, for this reason: {reason}"
                ));
            }
        }
    }
}

fn stopped(reason: &str) -> String {
    format!("the project's flow stopped the run: {reason}")
}

impl JudgesEnding for TurnEnd {
    const AUTHOR: &'static str = FLOW_AUTHOR;

    fn ending(&self) -> Ending {
        match self {
            TurnEnd::Release { .. } => Ending::Release,
            TurnEnd::Retry { feedback, .. } => Ending::SendBack(feedback.clone()),
            TurnEnd::Stop { reason, .. } => Ending::Fail(stopped(reason)),
        }
    }

    fn unanswered(failure: &str) -> String {
        stopped(failure)
    }
}

/// Gate: a message the user sent waits while the flow's turn tree decides the turn.
fn ask_turn_start(
    messages: Query<
        (Entity, &Incoming, &ForAgent),
        (ReadyToStart, IncomingMessages, Without<Asked<TurnStart>>),
    >,
    conversations: Query<&Conversation>,
    flow: Res<ProjectFlow>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (message, incoming, &ForAgent(agent)) in &messages {
        if incoming.author.kind != AuthorKind::User || incoming.command().is_some() {
            continue;
        }
        let harness = flow.0.clone();
        let prompt = incoming.text().to_string();
        let previous = conversations.get(agent).ok().and_then(|conversation| {
            last_reply(conversation.messages().iter().map(|message| &**message))
        });
        ask::<TurnStart, _, _>(
            &mut commands,
            message,
            &tokio,
            &wake,
            HOLD_NAME,
            async move { harness.turn_start(&prompt, previous.as_deref()).await },
        );
    }
}

/// Gate: the turn tree's decision is put on the agent and its directive on the message, or the message is
/// refused when the flow did not start the turn.
fn apply_turn_start(
    mut messages: Query<
        (
            Entity,
            &mut Incoming,
            &Answer<TurnStart>,
            &ForAgent,
            &mut Decision,
        ),
        (ReadyToStart, IncomingMessages, Without<Applied<TurnStart>>),
    >,
    mut notices: MessageWriter<Notice>,
    mut commands: Commands,
) {
    for (message, mut incoming, answer, &ForAgent(agent), mut decision) in &mut messages {
        commands.entity(message).insert(Applied::<TurnStart>::new());
        // A refused message starts no turn, so nothing else says why: the reason goes out as an error notice,
        // which a view shows and a headless run gives as why the request was not answered. Without it an
        // invalid flow ended each turn as "the model gave no text" (2026-12-18).
        let refusal = match &answer.0 {
            Ok(start) => start
                .stop
                .as_ref()
                .or(start.refusal.as_ref())
                .map(|reason| format!("The project's flow did not start this turn: {reason}")),
            Err(failure) => Some(format!("the project's flow failed: {failure}")),
        };
        if let Some(why) = refusal {
            notices.write(Notice::error(agent, why.clone()));
            decision.decide(Decider::plugin(FLOW_AUTHOR), Outcome::refused(why));
            continue;
        }
        let Ok(start) = &answer.0 else { continue };
        incoming
            .parts
            .extend(start.context.iter().cloned().map(MessagePart::Text));
        tell(agent, &start.reports, &mut notices);
        commands.entity(agent).insert((
            TurnDecision(start.clone()),
            FlowReports(start.reports.clone()),
            HeldReplies::default(),
        ));
    }
}

/// A kernel tool call in the words the project's flow is written in.
pub(crate) fn flow_event(project_dir: &std::path::Path, request: &ToolRequest) -> (String, Value) {
    let call = TraceToolCall {
        id: request.call.id.wire().into_owned(),
        name: request.call.function.name.as_str().to_string(),
        arguments: Value::Object(request.call.function.arguments.clone()),
    };
    flow_tool_event(&call, project_dir)
}

/// Gate: each new tool call waits while the flow is asked about it.
fn ask_tool_gate(
    calls: Query<(Entity, &ToolRequest), (ReadyToStart, ToolCalls, Without<Asked<ToolGate>>)>,
    flow: Res<ProjectFlow>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (call, request) in &calls {
        // The flow's own tree tool is the flow deciding, not a call it gates.
        if request.call.function.name.as_str() == TREE_TOOL {
            commands.entity(call).insert(Asked::<ToolGate>::new());
            continue;
        }
        let harness = flow.0.clone();
        let (name, input) = flow_event(&flow.0.project_dir, request);
        ask::<ToolGate, _, _>(&mut commands, call, &tokio, &wake, HOLD_NAME, async move {
            harness
                .before_tool(&ToolEvent {
                    name: &name,
                    input: &input,
                })
                .await
        });
    }
}

/// Gate: a denial is the call's answer, so the model reads the reason and adjusts.
fn apply_tool_gate(
    mut calls: Query<(&Answer<ToolGate>, &mut Decision), (ReadyToStart, ToolCalls)>,
) {
    for (answer, mut decision) in &mut calls {
        match &answer.0 {
            Ok(ToolGate::Proceed { .. }) => {}
            Ok(ToolGate::Deny { reason }) => {
                decision.decide(
                    Decider::plugin(FLOW_AUTHOR),
                    Outcome::refused(format!("[FLOW_DENIED] {reason}")),
                );
            }
            Ok(ToolGate::Stop { reason }) | Err(reason) => {
                decision.decide(
                    Decider::plugin(FLOW_AUTHOR),
                    Outcome::refused(stopped(reason)),
                );
            }
        }
    }
}

/// Review: the result of a call the flow let run waits while the flow notes it.
fn ask_tool_note(
    calls: Query<
        (Entity, &ToolRequest, &Outcome, &Answer<ToolGate>),
        (ReadyToSettle, ToolCalls, Without<Asked<ToolNote>>),
    >,
    flow: Res<ProjectFlow>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (call, request, outcome, gate) in &calls {
        if !matches!(gate.0, Ok(ToolGate::Proceed { .. })) {
            continue;
        }
        let harness = flow.0.clone();
        let (name, input) = flow_event(&flow.0.project_dir, request);
        let (output, is_error) = said(outcome);
        ask::<ToolNote, _, _>(&mut commands, call, &tokio, &wake, HOLD_NAME, async move {
            harness
                .after_tool(
                    &ToolEvent {
                        name: &name,
                        input: &input,
                    },
                    &output,
                    is_error,
                )
                .await
        });
    }
}

/// Review: the flow's notes on a call, from before and after it ran, are added to its result.
fn apply_tool_note(
    mut calls: Query<
        (Entity, &Answer<ToolNote>, &Answer<ToolGate>, &mut Outcome),
        (ReadyToSettle, ToolCalls, Without<Applied<ToolNote>>),
    >,
    mut commands: Commands,
) {
    for (call, note, gate, mut outcome) in &mut calls {
        commands.entity(call).insert(Applied::<ToolNote>::new());
        let note = match &note.0 {
            Ok(note) => note,
            Err(failure) => {
                *outcome = Outcome::refused(stopped(failure));
                continue;
            }
        };
        if let Some(reason) = &note.stop {
            *outcome = Outcome::refused(stopped(reason));
            continue;
        }
        let before: &[String] = match &gate.0 {
            Ok(ToolGate::Proceed { context }) => context,
            _ => &[],
        };
        let added: Vec<&str> = before
            .iter()
            .chain(&note.context)
            .chain(&note.feedback)
            .map(String::as_str)
            .collect();
        add_to_result(&mut outcome, &added);
    }
}

/// Review: an answered turn's ending waits while the flow judges the reply.
fn ask_turn_end(
    turns: Query<
        (Entity, &TurnOutcome, Option<&Returned<TurnEnd>>),
        (With<TurnOf>, Without<Settled>, Without<Asked<TurnEnd>>),
    >,
    flow: Res<ProjectFlow>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (turn, outcome, returned) in &turns {
        let TurnOutcome::Answered(message) = outcome else {
            continue;
        };
        let harness = flow.0.clone();
        let reply = reply_text(message);
        let held_before = returned.is_some_and(|returned| returned.0 > 0);
        ask_ending::<TurnEnd, _, _>(&mut commands, turn, &tokio, &wake, HOLD_NAME, async move {
            harness.turn_end(&reply, held_before).await
        });
    }
}
