//! TreeJev's flow runtime, ported to Rust: a project's flow (`tooling/treejev/flows/<id>.json`) run on each
//! agent hook event, with the same steps, owed checks, overrides and confidence floors, turn record, hook
//! output and repair, so a project's flow runs here unchanged.

pub mod commands;
pub mod conditions;
pub mod harness;
pub mod hook_output;
pub mod instructions;
pub mod lane;
pub mod model;
pub mod plugins;
pub mod project;
pub mod repair;
pub mod reply_read;
pub mod turn_record;
pub mod validate;

pub use harness::{FlowHarness, ToolEvent, ToolGate, ToolNote, TurnEnd, TurnStart};
pub use lane::{AgentTreeRun, FlowFailure, LaneOptions, LaneResult, run_lane};
pub use model::{
    FlowCheck, FlowCondition, FlowDocument, FlowLane, FlowStep, FlowUnitCheck, FlowWhen,
};
