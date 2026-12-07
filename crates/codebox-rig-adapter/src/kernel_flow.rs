//! The project's flow as a plugin on Rig's kernel. A project that names a flow for this harness has its trees
//! decide the turn at the kernel's own stages: a message the user sends waits at Gate while the turn tree
//! decides the turn, and goes to the model carrying the tree's directive; each tool call waits at Gate while
//! the flow is asked about it, and a denial is the call's answer; a result waits in Review while the flow notes
//! it, and the notes are added to it; a turn's proposed ending waits in Review while the flow judges the reply,
//! and feedback goes back to the agent as the turn's next step. The flow's lanes are async and may call a
//! decision model, so each question runs on tokio behind a hold on the effect it is about.
#![allow(clippy::type_complexity)]

use std::sync::Arc;

use codebox_runtime::flow::{FlowHarness, ToolEvent, ToolGate, ToolNote, TurnEnd, TurnStart};
use rig_ecs::prelude::*;
use rig_harness::services::TokioRuntime;
use serde_json::Value;

use crate::flow_gate::{flow_tool_event, last_reply};
use crate::kernel_hold::{
    add_to_result, ask, ask_again, ask_ending, reply_text, said, take, take_ending, Answer, Applied, Asked, Ending, HoldPlugin, JudgesEnding,
    Returned, TakeEndings,
};
use crate::TraceToolCall;

/// Who the flow's decisions and messages are recorded as coming from.
pub const FLOW_AUTHOR: &str = "codebox-flow";

const HOLD_NAME: &str = "the project's flow";

/// Runs a project's flow at the kernel's stages. The app provides a [`TokioRuntime`].
pub struct FlowPlugin {
    harness: Arc<FlowHarness>,
}

impl FlowPlugin {
    pub fn new(harness: FlowHarness) -> Self {
        Self { harness: Arc::new(harness) }
    }
}

impl Plugin for FlowPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<HoldPlugin>() {
            app.add_plugins(HoldPlugin);
        }
        app.insert_resource(ProjectFlow(self.harness.clone()))
            .add_observer(ask_again::<TurnEnd>)
            .add_systems(
                Update,
                ((take::<TurnStart>, take::<ToolGate>, take::<ToolNote>).after(PollTasks).before(AgentLoop), take_ending::<TurnEnd>.in_set(TakeEndings)),
            )
            .add_systems(AgentPass, (ask_turn_start, apply_turn_start, ask_tool_gate, apply_tool_gate).in_set(Stage::Gate))
            .add_systems(AgentPass, (ask_tool_note, apply_tool_note).in_set(ReviewSystems::Edit))
            .add_systems(AgentPass, ask_turn_end.in_set(ReviewSystems::Act));
    }
}

#[derive(Resource)]
struct ProjectFlow(Arc<FlowHarness>);

/// On an agent: what the flow's turn tree decided for the turn its last message started.
#[derive(Component, Clone, Debug)]
pub struct TurnDecision(pub TurnStart);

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
    messages: Query<(Entity, &Incoming, &ForAgent), (ReadyToStart, IncomingMessages, Without<Asked<TurnStart>>)>,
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
        let previous = conversations.get(agent).ok().and_then(|conversation| last_reply(conversation.messages().iter().map(|message| &**message)));
        ask::<TurnStart, _, _>(&mut commands, message, &tokio, &wake, HOLD_NAME, async move { harness.turn_start(&prompt, previous.as_deref()).await });
    }
}

/// Gate: the turn tree's decision is put on the agent and its directive on the message, or the message is
/// refused when the flow did not start the turn.
fn apply_turn_start(
    mut messages: Query<
        (Entity, &mut Incoming, &Answer<TurnStart>, &ForAgent, &mut Decision),
        (ReadyToStart, IncomingMessages, Without<Applied<TurnStart>>),
    >,
    mut commands: Commands,
) {
    for (message, mut incoming, answer, &ForAgent(agent), mut decision) in &mut messages {
        commands.entity(message).insert(Applied::<TurnStart>::new());
        let start = match &answer.0 {
            Ok(start) => start,
            Err(failure) => {
                decision.decide(Decider::plugin(FLOW_AUTHOR), Outcome::refused(format!("the project's flow failed: {failure}")));
                continue;
            }
        };
        if let Some(reason) = start.stop.as_ref().or(start.refusal.as_ref()) {
            decision.decide(Decider::plugin(FLOW_AUTHOR), Outcome::refused(format!("The project's flow did not start this turn: {reason}")));
            continue;
        }
        incoming.parts.extend(start.context.iter().cloned().map(MessagePart::Text));
        commands.entity(agent).insert(TurnDecision(start.clone()));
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
        let harness = flow.0.clone();
        let (name, input) = flow_event(&flow.0.project_dir, request);
        ask::<ToolGate, _, _>(&mut commands, call, &tokio, &wake, HOLD_NAME, async move {
            harness.before_tool(&ToolEvent { name: &name, input: &input }).await
        });
    }
}

/// Gate: a denial is the call's answer, so the model reads the reason and adjusts.
fn apply_tool_gate(mut calls: Query<(&Answer<ToolGate>, &mut Decision), (ReadyToStart, ToolCalls)>) {
    for (answer, mut decision) in &mut calls {
        match &answer.0 {
            Ok(ToolGate::Proceed { .. }) => {}
            Ok(ToolGate::Deny { reason }) => {
                decision.decide(Decider::plugin(FLOW_AUTHOR), Outcome::refused(format!("[FLOW_DENIED] {reason}")));
            }
            Ok(ToolGate::Stop { reason }) | Err(reason) => {
                decision.decide(Decider::plugin(FLOW_AUTHOR), Outcome::refused(stopped(reason)));
            }
        }
    }
}

/// Review: the result of a call the flow let run waits while the flow notes it.
fn ask_tool_note(
    calls: Query<(Entity, &ToolRequest, &Outcome, &Answer<ToolGate>), (ReadyToSettle, ToolCalls, Without<Asked<ToolNote>>)>,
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
            harness.after_tool(&ToolEvent { name: &name, input: &input }, &output, is_error).await
        });
    }
}

/// Review: the flow's notes on a call, from before and after it ran, are added to its result.
fn apply_tool_note(
    mut calls: Query<(Entity, &Answer<ToolNote>, &Answer<ToolGate>, &mut Outcome), (ReadyToSettle, ToolCalls, Without<Applied<ToolNote>>)>,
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
        let added: Vec<&str> = before.iter().chain(&note.context).chain(&note.feedback).map(String::as_str).collect();
        add_to_result(&mut outcome, &added);
    }
}

/// Review: an answered turn's ending waits while the flow judges the reply.
fn ask_turn_end(
    turns: Query<(Entity, &TurnOutcome, Option<&Returned<TurnEnd>>), (With<TurnOf>, Without<Settled>, Without<Asked<TurnEnd>>)>,
    flow: Res<ProjectFlow>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (turn, outcome, returned) in &turns {
        let TurnOutcome::Answered(message) = outcome else { continue };
        let harness = flow.0.clone();
        let reply = reply_text(message);
        let held_before = returned.is_some_and(|returned| returned.0 > 0);
        ask_ending::<TurnEnd, _, _>(&mut commands, turn, &tokio, &wake, HOLD_NAME, async move { harness.turn_end(&reply, held_before).await });
    }
}
