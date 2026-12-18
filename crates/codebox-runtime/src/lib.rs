//! Layer 2 Rust Agent Runtime for `codebox-rs`.
//!
//! Owns policy (not execution mechanism):
//! - `TurnProfile` + explicit `PermissionMode` (`ReadOnly` | `WorkspaceWrite`)
//! - `BatchTriageEvaluator` with per-field confidence floors and minimum headroom
//! - Typed read-only `InquiryResult` / `AnalysisResult` + `BlindPositionLedger` with disk quote verification
//! - Coarse 5-stage outer workflow on `graph-flow` (`default-features = false`) with local JSON checkpointing

pub mod classifier;
pub mod flow;
pub mod ledger;
pub mod profile;
pub mod storage;
pub mod subagents;
pub mod trees;
pub mod workflow;

pub use classifier::{
    CLASSIFIER_CONFIDENCE_FLOOR, ClassifierOutcome, TurnClassification, harden_uncertain,
    profile_from_classification,
};
#[cfg(feature = "typesafeai")]
pub use classifier::{JevCredential, JevTurnClassifier};
pub use profile::{
    BatchFieldScore, BatchTriageDecision, BatchTriageEvaluator, GUARD_BOUNDARY_CASES,
    GUARD_CUT_OFF_RECOVERY, GUARD_DECLARATION_GROUPS, GUARD_FULL_GATES, GUARD_HEADER_LINK,
    GUARD_MOVED_BLOCK, GUARD_ORPHANED_CALLER, GUARD_POST_EDIT_CHECKS, GUARD_REPLY_PATHS,
    GUARD_SHELL_WRITES, GUARD_STOP_GATES, GUARD_TESTS_DELEGATION, PermissionMode, SubagentRoute,
    TurnMode, TurnProfile,
};
pub use storage::JsonFileSessionStorage;
pub use subagents::{
    AnalysisResult, BlindPositionLedger, ClaimRef, InquiryResult, PositionSpec,
    QuoteVerificationError, verify_claims_on_disk,
};
pub use workflow::{
    OuterWorkflowState, StageOutcome, StageRunner, WorkflowController, WorkflowStage,
    WorkflowStatusReport, build_outer_workflow,
};
