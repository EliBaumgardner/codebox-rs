//! What the harness's kernel plugins share. A check that has to leave the main thread, such as a decision
//! tree that calls a model or a C++ check that reads the project, holds the effect it is about, runs on tokio,
//! and has its answer put on the effect for a system in the same stage to apply. A check on a turn's proposed
//! ending either lets it stand or sends the turn back to the agent with feedback as its next step. An ending
//! goes back once every check on it has answered, with the feedback of each that sends it back, and a turn goes
//! back at most `MAX_STOP_HOLDS` times before the findings are left on its reply.
#![allow(clippy::type_complexity)]

use std::collections::BTreeMap;
use std::future::Future;
use std::marker::PhantomData;

use bevy_tasks::AsyncComputeTaskPool;
use rig_core::completion::message::{AssistantContent, Message, Text};
use rig_core::effect::Answered;
use rig_core::tool::ToolOutput;
use rig_ecs::prelude::*;
use rig_harness::services::TokioRuntime;
use serde_json::Value;

use crate::checks::MAX_STOP_HOLDS;
use crate::kernel_run::FinalAnswerOnly;

/// How the findings still failing are set apart from a reply they are left on.
pub(crate) const STOP_NOTE: &str = "\n\n[codebox] Stop checks still failing";
use crate::flow_gate::last_reply;

/// On an effect: the question `T` was asked about it, or it needs no asking.
#[derive(Component)]
pub(crate) struct Asked<T: Send + Sync + 'static>(PhantomData<T>);

/// On an effect: the answer to the question `T`, or why there is none.
#[derive(Component)]
pub(crate) struct Answer<T: Send + Sync + 'static>(pub(crate) Result<T, String>);

/// On an effect: the step `T` was done to it.
#[derive(Component)]
pub(crate) struct Applied<T: Send + Sync + 'static>(PhantomData<T>);

impl<T: Send + Sync + 'static> Asked<T> {
    pub(crate) fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T: Send + Sync + 'static> Applied<T> {
    pub(crate) fn new() -> Self {
        Self(PhantomData)
    }
}

/// Holds `held` and runs `question` on tokio; the answer lands on the hold, which is returned, as a `Done`.
pub(crate) fn ask<T, E, Q>(
    commands: &mut Commands,
    held: Entity,
    tokio: &TokioRuntime,
    wake: &Wake,
    by: &'static str,
    question: Q,
) -> Entity
where
    T: Send + Sync + 'static,
    E: ToString + Send + 'static,
    Q: Future<Output = Result<T, E>> + Send + 'static,
{
    let asked = tokio.0.spawn(question);
    let work = async move {
        match asked.await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(failure)) => Err(failure.to_string()),
            Err(join) => Err(join.to_string()),
        }
    };
    commands.entity(held).insert(Asked::<T>::new());
    commands
        .spawn((
            HoldOf(held),
            Name::new(by),
            Running::spawn(AsyncComputeTaskPool::get(), wake, work),
        ))
        .id()
}

/// Holds the proposed ending of `turn` and runs `question` about it on tokio.
pub(crate) fn ask_ending<T, E, Q>(
    commands: &mut Commands,
    turn: Entity,
    tokio: &TokioRuntime,
    wake: &Wake,
    by: &'static str,
    question: Q,
) where
    T: Send + Sync + 'static,
    E: ToString + Send + 'static,
    Q: Future<Output = Result<T, E>> + Send + 'static,
{
    let hold = ask::<T, E, Q>(commands, turn, tokio, wake, by, question);
    commands.entity(hold).insert(EndingHold);
}

/// Before the loop: a finished answer moves from its hold to the effect, and the hold is released.
pub(crate) fn take<T: Clone + Send + Sync + 'static>(
    holds: Query<(Entity, &HoldOf, &Done<Result<T, String>>)>,
    mut commands: Commands,
) {
    for (hold, held, done) in &holds {
        commands.entity(held.0).try_insert(Answer(done.0.clone()));
        commands.entity(hold).despawn();
    }
}

/// What a call's result says and whether it is an error.
pub(crate) fn said(outcome: &Outcome) -> (String, bool) {
    match &outcome.0 {
        Ok(Answered::ToolResult { result }) => {
            let output = result.output();
            let text = output
                .as_text()
                .map(str::to_string)
                .or_else(|| output.as_json().map(Value::to_string));
            (text.unwrap_or_default(), result.is_error())
        }
        Ok(_) => (String::new(), false),
        Err(report) => (report.message.clone(), true),
    }
}

/// Adds notes to the text of a tool call's result, after what the tool said.
pub(crate) fn add_to_result(outcome: &mut Outcome, added: &[&str]) {
    if added.is_empty() {
        return;
    }
    let Ok(Answered::ToolResult { result }) = &outcome.0 else {
        return;
    };
    let text = format!("{}\n\n{}", said(outcome).0, added.join("\n\n"));
    let replaced = result.clone().with_output(ToolOutput::text(text));
    *outcome = Outcome::from(replaced);
}

/// The text of a reply.
pub(crate) fn reply_text(message: &Message) -> String {
    last_reply(std::iter::once(message)).unwrap_or_default()
}

/// How a check judges a turn's proposed ending.
pub(crate) enum Ending {
    Release,
    SendBack(String),
    Fail(String),
}

/// An answer to a question about a turn's proposed ending.
pub(crate) trait JudgesEnding: Clone + Send + Sync + 'static {
    /// Who the feedback is recorded as coming from.
    const AUTHOR: &'static str;

    fn ending(&self) -> Ending;

    /// What the turn fails with when the question could not be answered.
    fn unanswered(failure: &str) -> String {
        failure.to_string()
    }
}

/// On a turn: how many of its endings the checks sent back.
#[derive(Component, Default)]
pub(crate) struct SentBack(pub(crate) usize);

/// On a turn: how many times the check `T` judged that an ending of it goes back.
#[derive(Component)]
pub(crate) struct Returned<T: Send + Sync + 'static>(pub(crate) usize, PhantomData<T>);

/// On a hold: it holds a turn's proposed ending while a check judges it.
#[derive(Component)]
struct EndingHold;

/// On a turn's hold: its check sends the ending back with this feedback, recorded as from this author.
#[derive(Component)]
pub(crate) struct Judged(String, &'static str);

/// On a turn's hold: its feedback was sent, and the kernel releases the hold when it takes the ending away.
#[derive(Component)]
pub(crate) struct FeedbackSent;

/// Where the checks' judgements of a turn's ending are taken, before the feedback of all of them is sent.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TakeEndings;

/// Sends a turn back once every check on its ending has answered, and counts how often it went back.
pub(crate) struct HoldPlugin;

impl Plugin for HoldPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(|started: On<Add<TurnOf>>, mut commands: Commands| {
            commands
                .entity(started.entity)
                .try_insert(SentBack::default());
        })
        .configure_sets(Update, TakeEndings.after(PollTasks).before(AgentLoop))
        .add_systems(Update, send_back.after(TakeEndings).before(AgentLoop));
    }
}

/// When a turn's proposed ending is taken away, the question `T` is open again for the next one.
pub(crate) fn ask_again<T: Send + Sync + 'static>(
    taken: On<Remove<TurnOutcome>>,
    mut commands: Commands,
) {
    commands.entity(taken.entity).try_remove::<Asked<T>>();
}

/// Before the loop: an ending the check lets stand is released; one it sends back stays held with the
/// feedback until the other checks on it have answered; a failed one fails the turn.
pub(crate) fn take_ending<T: JudgesEnding>(
    holds: Query<
        (Entity, &HoldOf, &Done<Result<T, String>>),
        (Without<Judged>, Without<FeedbackSent>),
    >,
    turns: Query<Option<&Returned<T>>>,
    mut commands: Commands,
) {
    for (hold, held, done) in &holds {
        let turn = held.0;
        let ending = match &done.0 {
            Ok(answer) => answer.ending(),
            Err(failure) => Ending::Fail(T::unanswered(failure)),
        };
        match ending {
            Ending::Release => commands.entity(hold).despawn(),
            Ending::SendBack(feedback) => {
                let times = turns
                    .get(turn)
                    .ok()
                    .flatten()
                    .map_or(0, |returned| returned.0)
                    + 1;
                commands
                    .entity(turn)
                    .try_insert(Returned::<T>(times, PhantomData));
                commands.entity(hold).insert(Judged(feedback, T::AUTHOR));
            }
            Ending::Fail(reason) => {
                commands
                    .entity(turn)
                    .try_insert(TurnOutcome::Failed(reason));
                commands.entity(hold).despawn();
            }
        }
    }
}

/// Before the loop: a turn whose checks have all answered goes back with the feedback of each as its next
/// step, their holds staying for the kernel to release with the ending; a turn that already went back
/// `MAX_STOP_HOLDS` times ends instead, with the findings on its reply.
fn send_back(
    holds: Query<(Entity, &HoldOf, Option<&Judged>), (With<EndingHold>, Without<FeedbackSent>)>,
    mut turns: Query<(
        &TurnOf,
        &mut SentBack,
        &mut TurnOutcome,
        Has<FinalAnswerOnly>,
    )>,
    mut commands: Commands,
) {
    let mut held: BTreeMap<Entity, Vec<(Entity, Option<&Judged>)>> = BTreeMap::new();
    for (hold, of, judged) in &holds {
        held.entry(of.0).or_default().push((hold, judged));
    }
    for (turn, holds) in held {
        if holds.iter().any(|(_, judged)| judged.is_none()) {
            continue;
        }
        let Ok((&TurnOf(agent), mut sent, mut outcome, final_answer)) = turns.get_mut(turn) else {
            continue;
        };
        if final_answer || sent.0 >= MAX_STOP_HOLDS {
            if let TurnOutcome::Answered(Message::Assistant(reply)) = &mut *outcome {
                let findings: Vec<&str> = holds
                    .iter()
                    .flat_map(|(_, judged)| *judged)
                    .map(|judged| judged.0.as_str())
                    .collect();
                let reason = if final_answer {
                    "at the episode's final answer".to_string()
                } else {
                    format!("after {} hold(s)", sent.0)
                };
                let note = format!("{STOP_NOTE} {reason}:\n{}", findings.join("\n\n"));
                reply.content.push(AssistantContent::Text(Text::from(note)));
            }
            for (hold, _) in holds {
                commands.entity(hold).despawn();
            }
            continue;
        }
        sent.0 += 1;
        for (hold, judged) in holds {
            let Some(Judged(feedback, author)) = judged else {
                continue;
            };
            commands.entity(hold).insert(FeedbackSent);
            commands.trigger(
                Deliver::new(agent, feedback.clone(), DeliveryMode::Queue)
                    .with_author(Author::plugin(*author)),
            );
        }
    }
}
