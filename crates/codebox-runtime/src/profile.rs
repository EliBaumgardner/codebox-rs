use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnMode {
    Chat,
    Inquiry,
    Analysis,
    Code,
    Deep,
}

/// Explicit capability boundary replacing keyword-guessed tool tiers and ratchets.
///
/// The harness ALWAYS mounts zero-blast-radius orientation/navigation tools
/// (`list_dir`, `find_files`, `read_file`, `search_files`, `change_directory`).
/// `PermissionMode` governs whether effectful tools (`edit_file`, `run_shell`,
/// mutating `refactor_tool`) are mounted and permitted at execution time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    ReadOnly,
    WorkspaceWrite,
}

impl PermissionMode {
    pub fn allows_writes(self) -> bool {
        matches!(self, Self::WorkspaceWrite)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::WorkspaceWrite => "workspace_write",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentRoute {
    Direct,
    InquiryFanOut,
    IndependentAnalyst,
    SecondOpinionFresh,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnProfile {
    pub mode: TurnMode,
    pub active_backend: String,
    pub permission_mode: PermissionMode,
    pub subagent_route: SubagentRoute,
    pub active_guardrails: Vec<String>,
}

impl TurnProfile {
    /// Constructs a profile with an explicit `PermissionMode` (no keyword guessing).
    pub fn for_mode(permission_mode: PermissionMode, active_backend: impl Into<String>) -> Self {
        let backend = active_backend.into();
        match permission_mode {
            PermissionMode::ReadOnly => Self {
                mode: TurnMode::Inquiry,
                active_backend: backend,
                permission_mode,
                subagent_route: SubagentRoute::Direct,
                active_guardrails: vec![],
            },
            PermissionMode::WorkspaceWrite => Self {
                mode: TurnMode::Code,
                active_backend: backend,
                permission_mode,
                subagent_route: SubagentRoute::Direct,
                active_guardrails: vec![
                    "moved_block".into(),
                    "orphaned_caller".into(),
                    "tests_delegation".into(),
                ],
            },
        }
    }

    /// Heuristic workflow router used only when no explicit `PermissionMode` is configured.
    /// Never hides the harness's foundational orientation/navigation tools.
    pub fn classify_heuristic(prompt: &str, active_backend: impl Into<String>) -> Self {
        let lower = prompt.to_lowercase();
        let backend = active_backend.into();

        if lower.contains("-deep") || lower.contains("audit") || lower.contains("refactor") {
            return Self {
                mode: TurnMode::Deep,
                active_backend: backend,
                permission_mode: PermissionMode::WorkspaceWrite,
                subagent_route: SubagentRoute::IndependentAnalyst,
                active_guardrails: vec![
                    "moved_block".into(),
                    "orphaned_caller".into(),
                    "tests_delegation".into(),
                ],
            };
        }

        if lower.contains("implement") || lower.contains("fix") || lower.contains("edit") {
            return Self {
                mode: TurnMode::Code,
                active_backend: backend,
                permission_mode: PermissionMode::WorkspaceWrite,
                subagent_route: SubagentRoute::Direct,
                active_guardrails: vec![
                    "moved_block".into(),
                    "orphaned_caller".into(),
                    "tests_delegation".into(),
                ],
            };
        }

        if lower.contains("find") || lower.contains("where") || lower.contains("search") {
            return Self {
                mode: TurnMode::Inquiry,
                active_backend: backend,
                permission_mode: PermissionMode::ReadOnly,
                subagent_route: SubagentRoute::InquiryFanOut,
                active_guardrails: vec![],
            };
        }

        Self {
            mode: TurnMode::Chat,
            active_backend: backend,
            permission_mode: PermissionMode::ReadOnly,
            subagent_route: SubagentRoute::Direct,
            active_guardrails: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchFieldScore {
    pub score: f64,
    pub floor: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BatchTriageDecision {
    Accept { min_headroom: f64 },
    Escalate { failed_fields: Vec<String> },
}

#[derive(Debug, Clone)]
pub struct BatchTriageEvaluator {
    pub min_headroom: f64,
}

impl BatchTriageEvaluator {
    pub fn new(min_headroom: f64) -> Self {
        Self { min_headroom }
    }

    pub fn evaluate(&self, fields: &BTreeMap<String, BatchFieldScore>) -> BatchTriageDecision {
        let mut failed = Vec::new();
        let mut smallest_headroom = f64::INFINITY;

        for (name, fs) in fields {
            let headroom = fs.score - fs.floor;
            if headroom < self.min_headroom {
                failed.push(format!(
                    "{name} (score={:.3}, floor={:.3}, headroom={:.3} < {:.3})",
                    fs.score, fs.floor, headroom, self.min_headroom
                ));
            }
            if headroom < smallest_headroom {
                smallest_headroom = headroom;
            }
        }

        if failed.is_empty() {
            BatchTriageDecision::Accept {
                min_headroom: if smallest_headroom.is_finite() {
                    smallest_headroom
                } else {
                    0.0
                },
            }
        } else {
            BatchTriageDecision::Escalate {
                failed_fields: failed,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_permission_mode_profiles_enforce_write_boundary() {
        let ro = TurnProfile::for_mode(PermissionMode::ReadOnly, "general");
        assert_eq!(ro.permission_mode, PermissionMode::ReadOnly);
        assert!(!ro.permission_mode.allows_writes());

        let rw = TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx");
        assert_eq!(rw.permission_mode, PermissionMode::WorkspaceWrite);
        assert!(rw.permission_mode.allows_writes());
        assert!(!rw.active_guardrails.is_empty());
    }

    #[test]
    fn batch_triage_enforces_headroom() {
        let eval = BatchTriageEvaluator::new(0.05);
        let mut scores = BTreeMap::new();
        scores.insert(
            "mode".into(),
            BatchFieldScore {
                score: 0.90,
                floor: 0.80,
            },
        );
        scores.insert(
            "route".into(),
            BatchFieldScore {
                score: 0.72,
                floor: 0.70,
            },
        );
        match eval.evaluate(&scores) {
            BatchTriageDecision::Escalate { failed_fields } => {
                assert_eq!(failed_fields.len(), 1);
                assert!(failed_fields[0].starts_with("route"));
            }
            other => panic!("expected Escalate, got {other:?}"),
        }
    }
}
