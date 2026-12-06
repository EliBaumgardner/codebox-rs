//! Layer 2 Rust Agent Runtime for `codebox-rs`.
//!
//! Owns policy (not execution mechanism):
//! - `TurnProfile` + explicit `PermissionMode` (`ReadOnly` | `WorkspaceWrite`)
//! - `BatchTriageEvaluator` with per-field confidence floors and minimum headroom
//! - Typed read-only `InquiryResult` / `AnalysisResult` + `BlindPositionLedger` with disk quote verification
//! - Coarse 5-stage outer workflow on `graph-flow` (`default-features = false`) with local JSON checkpointing

pub mod profile;
pub mod storage;
pub mod subagents;
pub mod workflow;

pub use profile::{
    BatchFieldScore, BatchTriageDecision, BatchTriageEvaluator, PermissionMode, SubagentRoute,
    TurnMode, TurnProfile,
};
pub use storage::JsonFileSessionStorage;
pub use subagents::{
    verify_claims_on_disk, AnalysisResult, BlindPositionLedger, ClaimRef, InquiryResult,
    PositionSpec, QuoteVerificationError,
};
pub use workflow::{
    build_outer_workflow, OuterWorkflowState, WorkflowController, WorkflowStage,
    WorkflowStatusReport,
};
