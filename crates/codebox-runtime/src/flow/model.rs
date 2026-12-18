//! A flow document as TreeJev stores it (`src/types/flow.ts`): the trees, commands and checks run on each
//! agent hook event, read from `tooling/treejev/flows/<id>.json` unchanged.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const FLOW_EVENTS: [&str; 5] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "Stop",
];

pub const FLOW_STEP_KINDS: [&str; 5] = ["tree", "agentTree", "command", "owedChecks", "treeReport"];

pub const DEFAULT_STEP_TIMEOUT_MS: u64 = 30_000;

pub const STOP_STEP_TIMEOUT_MS: u64 = 600_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowCondition {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<Value>,
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
    pub in_: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matches: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exists: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowWhen {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all: Option<Vec<FlowCondition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub any: Option<Vec<FlowCondition>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowInput {
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<IndexMap<String, FlowField>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowField {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowOverride {
    #[serde(default)]
    pub when: FlowWhen,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowConfidenceFloor {
    pub floor: f64,
    #[serde(default)]
    pub applies_to: Vec<String>,
    pub action: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowStep {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<FlowWhen>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owed: Option<bool>,
    /// On an owed tree step: the owed tree this step runs a form of. A harness whose tools differ from the agent
    /// a tree was written for runs its own form of the tree (`answer_hold_codebox` for `answer_hold`), and the
    /// step stands for the tree the turn tree owes by name, so the turn tree stays shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stands_for: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<FlowInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Vec<FlowOverride>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence_floor: Option<FlowConfidenceFloor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writes: Option<Vec<String>>,
    /// The checks each of the turn tree's actions switches on for its turn, by action label. An action with no
    /// entry keeps the list its write permission gives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guardrails: Option<IndexMap<String, Vec<String>>>,
}

impl FlowStep {
    /// The owed tree this step runs: the tree it stands for, or else its own tree.
    pub fn owed_tree(&self) -> Option<&str> {
        self.stands_for
            .as_deref()
            .or(self.tree_id.as_deref())
            .filter(|tree_id| !tree_id.is_empty())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matcher: Option<String>,
    #[serde(default)]
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// A check the harness runs at a turn's end on the code the turn changed. `measure` is the command that prints
/// one JSON fact per place the code may break a rule; the harness adds the files the turn changed to it and
/// keeps the facts that stand on the turn's lines. `tree` is the project's tree that judges each fact. A turn
/// runs the check when its guardrails name it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowUnitCheck {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub tree: String,
    #[serde(default)]
    pub measure: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlowLane {
    #[serde(default)]
    pub steps: Vec<FlowStep>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowDocument {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugins: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_trees: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inject_instructions: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<IndexMap<String, FlowCheck>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_descriptions: Option<IndexMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deferred_trees: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deferred_checks: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_trees: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_checks: Option<IndexMap<String, FlowUnitCheck>>,
    #[serde(default)]
    pub lanes: IndexMap<String, FlowLane>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

impl FlowDocument {
    pub fn steps(&self, event: &str) -> &[FlowStep] {
        self.lanes
            .get(event)
            .map(|lane| lane.steps.as_slice())
            .unwrap_or(&[])
    }
}
