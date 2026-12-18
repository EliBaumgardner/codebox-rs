//! The policy of each turn on a kernel app that lives across prompts. A run of one prompt is given its policy
//! before it starts; an app a person sits at gets a new prompt for every turn, so the policy is decided where
//! the prompt arrives. At Gate, a message the user sent to an agent with no turn running is classified from
//! its text in the directory the agent works in: the heuristic answers at once and is put on the agent as the
//! turn's policy and as the base the project's flow decides from. When the settings name the Jev classifier
//! and the project has no flow, the message waits while Jev is asked, and its answer replaces the heuristic's.
//! A message sent while a turn runs joins that turn and leaves its policy as it is.
#![allow(clippy::type_complexity)]

use std::sync::Arc;

use codebox_runtime::flow::FlowHarness;
use rig_ecs::prelude::*;
use rig_harness::services::{TokioRuntime, WorkDir};
use tokio::sync::Mutex;

use crate::config::{HarnessConfig, TurnClassifierChoice};
use crate::kernel_guardrails::{BasePolicy, TurnPolicy};
use crate::kernel_hold::{Answer, Applied, Asked, ask, take};
use crate::{HarnessRunner, TurnPolicyBridge, heuristic_turn_policy};

const HOLD_NAME: &str = "the turn classifier";

/// Decides the policy of every turn a user's message starts. The app provides a `TokioRuntime`.
pub struct PolicyPlugin {
    config: HarnessConfig,
}

impl PolicyPlugin {
    pub fn new(config: HarnessConfig) -> Self {
        Self { config }
    }
}

#[derive(Resource)]
struct Classifier {
    config: HarnessConfig,
    runner: Arc<Mutex<HarnessRunner>>,
}

/// The policy the classifier gave a message.
#[derive(Clone)]
struct Classified(TurnPolicyBridge);

impl Plugin for PolicyPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(Classifier {
            config: self.config.clone(),
            runner: Arc::new(Mutex::new(HarnessRunner::new())),
        })
        .add_systems(
            Update,
            take::<Classified>.after(PollTasks).before(AgentLoop),
        )
        .add_systems(AgentPass, (classify, apply_classified).in_set(Stage::Gate));
    }
}

/// Whether Jev is asked about a prompt: the settings name it and no flow of the project decides the turn.
fn asks_jev(config: &HarnessConfig) -> bool {
    config.turn_classifier == TurnClassifierChoice::Jev
        && !FlowHarness::named_in(&config.project_dir)
}

/// Gate: a message that starts a turn gives the agent the heuristic's policy at once, and waits for Jev when
/// Jev is asked.
fn classify(
    messages: Query<
        (Entity, &Incoming, &ForAgent),
        (ReadyToStart, IncomingMessages, Without<Asked<Classified>>),
    >,
    agents: Query<(Option<&WorkDir>, Has<ActiveTurn>)>,
    classifier: Res<Classifier>,
    tokio: Res<TokioRuntime>,
    wake: Res<Wake>,
    mut commands: Commands,
) {
    for (message, incoming, &ForAgent(agent)) in &messages {
        let Ok((dir, working)) = agents.get(agent) else {
            continue;
        };
        if incoming.author.kind != AuthorKind::User || incoming.command().is_some() || working {
            commands.entity(message).insert(Asked::<Classified>::new());
            continue;
        }
        let mut config = classifier.config.clone();
        if let Some(WorkDir(dir)) = dir {
            config.project_dir = dir.clone();
        }
        let prompt = incoming.text().to_string();
        let policy = heuristic_turn_policy(&prompt, &config);
        commands
            .entity(agent)
            .insert((BasePolicy(policy.clone()), TurnPolicy(policy)));
        if asks_jev(&config) {
            let runner = classifier.runner.clone();
            ask::<Classified, String, _>(
                &mut commands,
                message,
                &tokio,
                &wake,
                HOLD_NAME,
                async move {
                    Ok(Classified(
                        runner.lock().await.classify_turn(&prompt, &config).await,
                    ))
                },
            );
        } else {
            commands.entity(message).insert(Asked::<Classified>::new());
        }
    }
}

/// Gate: Jev's policy replaces the heuristic's. With no answer the heuristic's stands.
fn apply_classified(
    messages: Query<
        (Entity, &Answer<Classified>, &ForAgent),
        (ReadyToStart, IncomingMessages, Without<Applied<Classified>>),
    >,
    mut commands: Commands,
) {
    for (message, answer, &ForAgent(agent)) in &messages {
        commands
            .entity(message)
            .insert(Applied::<Classified>::new());
        if let Ok(Classified(policy)) = &answer.0 {
            commands
                .entity(agent)
                .insert((BasePolicy(policy.clone()), TurnPolicy(policy.clone())));
        }
    }
}
