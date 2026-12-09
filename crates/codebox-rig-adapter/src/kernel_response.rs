//! The response stage on Rig's kernel. Every turn the model answers ends here before it reaches the user: its
//! proposed ending waits in Review while the reply is read beside the user's request and what the turn did, the
//! tool calls it made, the calls that failed and the files it changed. An empty reply is never the turn's answer
//! and goes back at once. Any other reply is judged by the response tree, when one is set: it first asks whether
//! the request asks for work. A message that asks for none needs only a reply to it; work needs every part
//! answered, an overview of what was done and how it solves the problem, a match with what the turn did, and a
//! clear outcome (done, partly done, needs the user, or bigger than the request). The tree is measured on the
//! labelled cases in `trees/probes/` before it ships. A reply the tree flags goes back with the tree's directive,
//! as often as any check on an ending may send one back; a reply it passes ends the turn, and its outcome is kept
//! on the agent.
#![allow(clippy::type_complexity)]

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::{anyhow, Result};
use codebox_runtime::flow::turn_record::global_dir;
use codebox_runtime::trees::walk::DEFAULT_MAX_STEPS;
use codebox_runtime::trees::{run_tree, validate_tree, Evaluator, LiveJev, RunStatus, State, TreeGraph, UnitOutcome};
use rig_core::completion::message::{AssistantContent, Message, ToolResult, ToolResultContent, UserContent};
use rig_ecs::prelude::*;
use rig_harness::services::TokioRuntime;
use serde_json::Value;

use crate::kernel_guardrails::TurnChanges;
use crate::kernel_hold::{ask_again, ask_ending, reply_text, take_ending, Asked, Ending, HoldPlugin, Judged, JudgesEnding, TakeEndings};
use crate::kernel_run::PLUGIN_MESSAGE;

/// Who the response check's feedback is recorded as coming from.
pub const RESPONSE_AUTHOR: &str = "codebox-response";

/// What the agent is told when its reply had no text.
pub const EMPTY_REPLY: &str = "[RESPONSE] Your reply was empty: it had no text and no tool call. Answer the user's request now: what you did, how it solves the problem, and anything left or anything they must do.";

const HOLD_NAME: &str = "the response check";

const BUNDLED_TREE: &str = include_str!("../trees/response_check.json");

/// How much of a tool's result the response tree reads.
const RESULT_CHARS: usize = 300;

/// The response tree and what judges its questions.
#[derive(Clone)]
pub struct ResponseCheck {
    graph: Arc<TreeGraph>,
    evaluator: Evaluator,
}

impl ResponseCheck {
    pub fn new(graph: TreeGraph, evaluator: Evaluator) -> Self {
        Self { graph: Arc::new(graph), evaluator }
    }

    /// The harness's own response tree, judged by the Jev account TreeJev's configuration names for
    /// `project_dir`, or none when no account is configured.
    pub fn bundled(project_dir: &Path) -> Result<Option<Self>> {
        let graph: TreeGraph = serde_json::from_str(BUNDLED_TREE).map_err(|error| anyhow!("the response tree does not parse: {error}"))?;
        let problems = validate_tree(&graph);
        if !problems.is_empty() {
            return Err(anyhow!("the response tree fails the structural check: {}", problems.join("; ")));
        }
        Ok(LiveJev::from_config(project_dir, &global_dir()).map(|jev| Self::new(graph, Evaluator::Live(jev))))
    }

    /// Walks the response tree over `state`. A tree that fails or reaches no action lets the reply stand and
    /// says why it was not judged.
    async fn judge(self, state: State) -> Verdict {
        let tree_id = self.graph.id.clone().unwrap_or_else(|| "response_check".to_string());
        let run = run_tree(&self.graph, &tree_id, &state, &self.evaluator, DEFAULT_MAX_STEPS).await;
        let action = match (run.status, run.terminal_action) {
            (RunStatus::Completed, Some(action)) => action,
            _ => {
                let why = run.error.unwrap_or_else(|| "the response tree reached no action".to_string());
                return Verdict { judged: Judgement::Release, outcome: None, unjudged: Some(why) };
            }
        };
        if action.outcome == UnitOutcome::Flag {
            return Verdict { judged: Judgement::SendBack(action.directive), outcome: None, unjudged: None };
        }
        let outcome = action.effects.as_ref().and_then(|effects| effects.get("outcome")).and_then(Value::as_str).map(str::to_string);
        Verdict { judged: Judgement::Release, outcome, unjudged: None }
    }
}

#[derive(Clone, Debug)]
enum Judgement {
    Release,
    SendBack(String),
}

/// What the response check decided about one proposed ending.
#[derive(Clone, Debug)]
pub struct Verdict {
    judged: Judgement,
    outcome: Option<String>,
    unjudged: Option<String>,
}

impl JudgesEnding for Verdict {
    const AUTHOR: &'static str = RESPONSE_AUTHOR;

    fn ending(&self) -> Ending {
        match &self.judged {
            Judgement::Release => Ending::Release,
            Judgement::SendBack(feedback) => Ending::SendBack(feedback.clone()),
        }
    }
}

/// On an agent: what the response check found about the last reply it judged.
#[derive(Component, Clone, Debug, Default)]
pub struct LastResponse {
    /// The outcome the reply states, when the response tree passed it.
    pub outcome: Option<String>,
    /// Why the reply could not be judged, when the response tree failed.
    pub unjudged: Option<String>,
}

/// Holds every answered turn's ending for the response check. With no response tree, only an empty reply is
/// sent back.
pub struct ResponsePlugin {
    check: Option<ResponseCheck>,
}

impl ResponsePlugin {
    pub fn new(check: Option<ResponseCheck>) -> Self {
        Self { check }
    }
}

#[derive(Resource)]
struct Checking(Option<ResponseCheck>);

impl Plugin for ResponsePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<HoldPlugin>() {
            app.add_plugins(HoldPlugin);
        }
        app.insert_resource(Checking(self.check.clone()))
            .add_observer(ask_again::<Verdict>)
            .add_systems(Update, (keep_verdict.after(PollTasks).before(TakeEndings), take_ending::<Verdict>.in_set(TakeEndings)))
            .add_systems(AgentPass, ask_response.in_set(ReviewSystems::Act));
    }
}

/// Review: an answered turn's ending waits while its reply is checked.
fn ask_response(
    turns: Query<(Entity, &TurnOutcome, &TurnOf, Option<&TurnChanges>), (Without<Settled>, Without<Asked<Verdict>>)>,
    conversations: Query<&Conversation>,
    checking: Res<Checking>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (turn, outcome, &TurnOf(agent), changes) in &turns {
        let TurnOutcome::Answered(message) = outcome else { continue };
        let reply = reply_text(message);
        if reply.trim().is_empty() {
            let empty = Verdict { judged: Judgement::SendBack(EMPTY_REPLY.to_string()), outcome: None, unjudged: None };
            ask_ending::<Verdict, String, _>(&mut commands, turn, &tokio, &wake, HOLD_NAME, async move { Ok(empty) });
            continue;
        }
        let Some(check) = checking.0.clone() else {
            commands.entity(turn).insert(Asked::<Verdict>::new());
            continue;
        };
        let messages = conversations.get(agent).map(|conversation| conversation.messages().to_vec()).unwrap_or_default();
        let state = response_state(&messages, &reply, changes);
        ask_ending::<Verdict, String, _>(&mut commands, turn, &tokio, &wake, HOLD_NAME, async move { Ok(check.judge(state).await) });
    }
}

/// Before the endings are taken: what the check found is kept on the turn's agent.
fn keep_verdict(holds: Query<(&HoldOf, &Done<Result<Verdict, String>>), Without<Judged>>, turns: Query<&TurnOf>, mut commands: Commands) {
    for (held, done) in &holds {
        let Ok(&TurnOf(agent)) = turns.get(held.0) else { continue };
        let last = match &done.0 {
            Ok(verdict) => LastResponse { outcome: verdict.outcome.clone(), unjudged: verdict.unjudged.clone() },
            Err(failure) => LastResponse { outcome: None, unjudged: Some(failure.clone()) },
        };
        commands.entity(agent).try_insert(last);
    }
}

/// Whether the message is one the user wrote, not a tool's result or a plugin's message.
pub(crate) fn is_request(message: &Message) -> bool {
    let Message::User { content } = message else { return false };
    let answers_a_call = content.iter().any(|part| matches!(part, UserContent::ToolResult(_)));
    let written = content.iter().any(|part| matches!(part, UserContent::Text(text) if !text.text.starts_with(PLUGIN_MESSAGE)));
    written && !answers_a_call
}

/// The user's words in a message: its first text that no plugin added.
pub(crate) fn request_text(message: &Message) -> String {
    let Message::User { content } = message else { return String::new() };
    content
        .iter()
        .find_map(|part| match part {
            UserContent::Text(text) if !text.text.starts_with(PLUGIN_MESSAGE) => Some(text.text.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

/// The start of what a tool returned.
fn result_start(result: &ToolResult) -> String {
    let said: Vec<String> = result
        .content
        .iter()
        .map(|item| match item {
            ToolResultContent::Text(text) => text.text.clone(),
            ToolResultContent::Json { value, .. } => value.to_string(),
            _ => "[content that is not text]".to_string(),
        })
        .collect();
    said.join("\n").chars().take(RESULT_CHARS).collect()
}

/// What the response tree reads: the user's request, the reply, and what the turn did since the request.
fn response_state(messages: &[Arc<Message>], reply: &str, changes: Option<&TurnChanges>) -> State {
    let start = messages.iter().rposition(|message| is_request(message)).unwrap_or(0);
    let request = messages.get(start).map(|message| request_text(message)).unwrap_or_default();
    let mut called: HashMap<String, String> = HashMap::new();
    let mut calls = Vec::new();
    let mut failed = Vec::new();
    for message in messages.iter().skip(start) {
        match message.as_ref() {
            Message::Assistant(assistant) => {
                for block in &assistant.content {
                    if let AssistantContent::ToolCall(call) = block {
                        let arguments = Value::Object(call.function.arguments.clone());
                        called.insert(call.id.to_string(), format!("{}({arguments})", call.function.name.as_str()));
                    }
                }
            }
            Message::User { content } => {
                for part in content {
                    let UserContent::ToolResult(result) = part else { continue };
                    let call = called.get(&result.call.to_string()).cloned().unwrap_or_else(|| result.name.as_str().to_string());
                    let line = format!("{call} -> {}", result_start(result));
                    if result.is_error {
                        failed.push(line.clone());
                    }
                    calls.push(line);
                }
            }
            Message::System { .. } => {}
        }
    }
    let changed: Vec<String> = changes.map(|changes| changes.touched_lines().keys().map(|path| path.display().to_string()).collect()).unwrap_or_default();
    State::from_iter([
        ("request".to_string(), Value::String(request)),
        ("reply".to_string(), Value::String(reply.to_string())),
        ("toolCalls".to_string(), Value::String(calls.join("\n"))),
        ("failedCalls".to_string(), Value::String(failed.join("\n"))),
        ("changedFiles".to_string(), Value::String(changed.join("\n"))),
    ])
}
