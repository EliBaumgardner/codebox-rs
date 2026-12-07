//! The project's flow as a plugin on Rig's kernel. A project that names a flow for this harness has its trees
//! decide the turn at the kernel's own stages: a message the user sends waits at Gate while the turn tree
//! decides the turn, and goes to the model carrying the tree's directive; each tool call waits at Gate while
//! the flow is asked about it, and a denial is the call's answer; a result waits in Review while the flow notes
//! it, and the notes are added to it; a turn's proposed ending waits in Review while the flow judges the reply,
//! and feedback goes back to the agent as the turn's next step. The flow's lanes are async and may call a
//! decision model, so each question runs on tokio behind a hold on the effect it is about.
#![allow(clippy::type_complexity)]

use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;

use bevy_tasks::AsyncComputeTaskPool;
use codebox_runtime::flow::lane::FlowFailure;
use codebox_runtime::flow::{FlowHarness, ToolEvent, ToolGate, ToolNote, TurnEnd, TurnStart};
use rig_core::effect::Answered;
use rig_core::message::Message;
use rig_core::tool::ToolOutput;
use rig_ecs::prelude::*;
use rig_harness::services::TokioRuntime;
use serde_json::Value;

use crate::flow_gate::{flow_tool_event, last_reply};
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
        app.insert_resource(ProjectFlow(self.harness.clone()))
            .add_systems(
                Update,
                (take::<TurnStart>, take::<ToolGate>, take::<ToolNote>, take_turn_ends).after(PollTasks).before(AgentLoop),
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
pub struct FlowTurn(pub TurnStart);

/// On an effect: the flow was asked this question about it.
#[derive(Component)]
struct Asked<T: Send + Sync + 'static>(PhantomData<T>);

/// On an effect: the flow's answer to the question, or why it could not answer.
#[derive(Component)]
struct FlowAnswer<T: Send + Sync + 'static>(Result<T, String>);

/// On an effect: the flow's answer was applied to it.
#[derive(Component)]
struct Applied<T: Send + Sync + 'static>(PhantomData<T>);

/// On a turn: how many times the flow sent it back.
#[derive(Component)]
struct FlowHolds(usize);

/// On a turn's hold: its feedback was sent, and the hold stays until the kernel takes the ending away.
#[derive(Component)]
struct FeedbackSent;

fn stopped(reason: &str) -> String {
    format!("the project's flow stopped the run: {reason}")
}

/// Holds `held` and asks the flow `question` on tokio; the answer lands on the hold as a `Done`.
fn ask<T, Q>(commands: &mut Commands, held: Entity, tokio: &TokioRuntime, wake: &Wake, question: Q)
where
    T: Send + Sync + 'static,
    Q: Future<Output = Result<T, FlowFailure>> + Send + 'static,
{
    let asked = tokio.0.spawn(question);
    let work = async move {
        match asked.await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(failure)) => Err(failure.to_string()),
            Err(join) => Err(join.to_string()),
        }
    };
    commands.entity(held).insert(Asked::<T>(PhantomData));
    commands.spawn((HoldOf(held), Name::new(HOLD_NAME), Running::spawn(AsyncComputeTaskPool::get(), wake, work)));
}

/// Before the loop: a finished answer moves from its hold to the effect, and the hold is released.
fn take<T: Clone + Send + Sync + 'static>(holds: Query<(Entity, &HoldOf, &Done<Result<T, String>>)>, mut commands: Commands) {
    for (hold, held, done) in &holds {
        commands.entity(held.0).insert(FlowAnswer(done.0.clone()));
        commands.entity(hold).despawn();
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
        ask::<TurnStart, _>(&mut commands, message, &tokio, &wake, async move { harness.turn_start(&prompt, previous.as_deref()).await });
    }
}

/// Gate: the turn tree's decision is put on the agent and its directive on the message, or the message is
/// refused when the flow did not start the turn.
fn apply_turn_start(
    mut messages: Query<
        (Entity, &mut Incoming, &FlowAnswer<TurnStart>, &ForAgent, &mut Decision),
        (ReadyToStart, IncomingMessages, Without<Applied<TurnStart>>),
    >,
    mut commands: Commands,
) {
    for (message, mut incoming, answer, &ForAgent(agent), mut decision) in &mut messages {
        commands.entity(message).insert(Applied::<TurnStart>(PhantomData));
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
        commands.entity(agent).insert(FlowTurn(start.clone()));
    }
}

/// A kernel tool call in the words the project's flow is written in.
fn flow_event(flow: &FlowHarness, request: &ToolRequest) -> (String, Value) {
    let call = TraceToolCall {
        id: request.call.id.wire().into_owned(),
        name: request.call.function.name.as_str().to_string(),
        arguments: Value::Object(request.call.function.arguments.clone()),
    };
    flow_tool_event(&call, &flow.project_dir)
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
        let (name, input) = flow_event(&flow.0, request);
        ask::<ToolGate, _>(&mut commands, call, &tokio, &wake, async move { harness.before_tool(&ToolEvent { name: &name, input: &input }).await });
    }
}

/// Gate: a denial is the call's answer, so the model reads the reason and adjusts.
fn apply_tool_gate(mut calls: Query<(&FlowAnswer<ToolGate>, &mut Decision), (ReadyToStart, ToolCalls)>) {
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

/// What a call's result says and whether it is an error, as the flow's post-tool lane reads it.
fn said(outcome: &Outcome) -> (String, bool) {
    match &outcome.0 {
        Ok(Answered::ToolResult { result }) => {
            let output = result.output();
            let text = output.as_text().map(str::to_string).or_else(|| output.as_json().map(Value::to_string));
            (text.unwrap_or_default(), false)
        }
        Ok(_) => (String::new(), false),
        Err(report) => (report.message.clone(), true),
    }
}

/// Review: the result of a call the flow let run waits while the flow notes it.
fn ask_tool_note(
    calls: Query<(Entity, &ToolRequest, &Outcome, &FlowAnswer<ToolGate>), (ReadyToSettle, ToolCalls, Without<Asked<ToolNote>>)>,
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
        let (name, input) = flow_event(&flow.0, request);
        let (output, is_error) = said(outcome);
        ask::<ToolNote, _>(&mut commands, call, &tokio, &wake, async move {
            harness.after_tool(&ToolEvent { name: &name, input: &input }, &output, is_error).await
        });
    }
}

/// Review: the flow's notes on a call, from before and after it ran, are added to its result.
fn apply_tool_note(
    mut calls: Query<(Entity, &FlowAnswer<ToolNote>, &FlowAnswer<ToolGate>, &mut Outcome), (ReadyToSettle, ToolCalls, Without<Applied<ToolNote>>)>,
    mut commands: Commands,
) {
    for (call, note, gate, mut outcome) in &mut calls {
        commands.entity(call).insert(Applied::<ToolNote>(PhantomData));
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
        let Ok(Answered::ToolResult { result }) = &outcome.0 else { continue };
        if added.is_empty() {
            continue;
        }
        let text = format!("{}\n\n{}", said(&outcome).0, added.join("\n\n"));
        *outcome = Outcome::from(result.clone().with_output(ToolOutput::text(text)));
    }
}

fn reply_text(message: &Message) -> String {
    last_reply(std::iter::once(message)).unwrap_or_default()
}

/// Review: an answered turn's ending waits while the flow judges the reply.
fn ask_turn_end(
    turns: Query<(Entity, &TurnOutcome, Option<&FlowHolds>), (With<TurnOf>, Without<Holds>, Without<Settled>, Without<Asked<TurnEnd>>)>,
    flow: Res<ProjectFlow>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (turn, outcome, holds) in &turns {
        let TurnOutcome::Answered(message) = outcome else { continue };
        let harness = flow.0.clone();
        let reply = reply_text(message);
        let held_before = holds.is_some_and(|holds| holds.0 > 0);
        ask::<TurnEnd, _>(&mut commands, turn, &tokio, &wake, async move { harness.turn_end(&reply, held_before).await });
    }
}

/// Before the loop: a released turn ends; one sent back gets the flow's feedback as its next step, and its
/// hold stays until the kernel takes the proposed ending away; a stopped one fails with the reason.
fn take_turn_ends(
    holds: Query<(Entity, &HoldOf, &Done<Result<TurnEnd, String>>), Without<FeedbackSent>>,
    turns: Query<(&TurnOf, Option<&FlowHolds>)>,
    mut commands: Commands,
) {
    for (hold, held, done) in &holds {
        let turn = held.0;
        match &done.0 {
            Ok(TurnEnd::Release { .. }) => commands.entity(hold).despawn(),
            Ok(TurnEnd::Retry { feedback, .. }) => {
                let Ok((&TurnOf(agent), sent_back)) = turns.get(turn) else { continue };
                let times = sent_back.map_or(0, |holds| holds.0) + 1;
                commands.entity(turn).remove::<Asked<TurnEnd>>().insert(FlowHolds(times));
                commands.entity(hold).insert(FeedbackSent);
                commands.trigger(Deliver::new(agent, feedback.clone(), DeliveryMode::Queue).with_author(Author::plugin(FLOW_AUTHOR)));
            }
            Ok(TurnEnd::Stop { reason, .. }) | Err(reason) => {
                commands.entity(turn).insert(TurnOutcome::Failed(stopped(reason)));
                commands.entity(hold).despawn();
            }
        }
    }
}
