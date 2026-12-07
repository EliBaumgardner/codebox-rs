//! TreeJev's decision-tree runtime, ported to Rust: the same tree files (`tooling/treejev/trees/*.json`),
//! the same walk, the same evaluation (local match, mock, live Jev) and the same results, so a project's
//! trees and the probes they were tuned on run here unchanged; `eval` measures a tree on labelled rows
//! as CodeBox's `tree-eval` does.

pub mod eval;
pub mod evaluate;
pub mod js;
pub mod live;
pub mod load;
pub mod model;
pub mod py;
pub mod units;
pub mod walk;

pub use evaluate::{ActionResult, Evaluator, StepResult, evaluate_node};
pub use live::{LiveChoice, LiveJev, LiveNoul};
pub use load::{load_tree, trees_dir_for, validate_tree};
pub use model::{
    ActionConfig, ChoiceConfig, ChoiceOption, DEFAULT_CONFIDENCE_FLOOR, DecisionConfig,
    EncapsulatorBranch, EncapsulatorConfig, NodePosition, NoulConfig, NoulMatch, State, TreeEdge,
    TreeGraph, TreeNode, UnitField, UnitOutcome, UnitSpec,
};
pub use units::{
    UnitRejection, UnitRunReport, UnitVerdict, read_file_fields, run_tree_over_units,
    validate_unit,
};
pub use walk::{
    EvaluatorUsage, RunResult, RunStatus, Step, TerminalAction, evaluator_usage, run_tree, step_confidence,
};
