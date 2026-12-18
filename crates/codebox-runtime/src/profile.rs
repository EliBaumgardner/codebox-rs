use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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

/// Names of the checks a profile's `active_guardrails` switches on. The harness runs a check only
/// when its name is in the list, so a `--turn-profile` TOML can vary them per trial.
pub const GUARD_MOVED_BLOCK: &str = "moved_block";
pub const GUARD_ORPHANED_CALLER: &str = "orphaned_caller";
pub const GUARD_TESTS_DELEGATION: &str = "tests_delegation";
pub const GUARD_SHELL_WRITES: &str = "shell_writes";
pub const GUARD_POST_EDIT_CHECKS: &str = "post_edit_checks";
pub const GUARD_STOP_GATES: &str = "stop_gates";
pub const GUARD_REPLY_PATHS: &str = "reply_paths";
/// After an edit to a C++ file, opens the blank lines between the declaration groups the bundled
/// model is sure of, in the runs the turn wrote. No profile has it by default: a `--turn-profile`
/// file or a project's flow switches it on.
pub const GUARD_DECLARATION_GROUPS: &str = "declaration_groups";
/// At a turn's end, runs the project's full design-rule and readability gates (CodeBox's scripts) on the
/// lines the turn changed, where `stop_gates` runs the harness's own quick scan of five rules. No profile
/// has it by default: a `--turn-profile` file or a project's flow switches it on.
pub const GUARD_FULL_GATES: &str = "full_gates";
/// Before an edit of a C++ header reaches the disk, compiles two source files that include the header as
/// the edit would leave it and links them, and refuses an edit that makes a header that linked stop
/// linking. After each edit of a header it adds the isolated check's results to the edit's result (syntax,
/// linkage, and behavior from the project's tests that include the header), and the harness's own scan
/// does not warn against `inline` in a header. No profile has it by default: a `--turn-profile` file or a
/// project's flow switches it on.
pub const GUARD_HEADER_LINK: &str = "header_link";
/// When a model's reply is cut off at the output limit with no text and no tool call, on a turn that may
/// write, read one file and changed none, asks the model once for one `edit` call on that file in place of
/// failing the turn. No profile has it by default: a `--turn-profile` file or a project's flow switches
/// it on.
pub const GUARD_CUT_OFF_RECOVERY: &str = "cut_off_recovery";
/// After the first edit of a C++ header in a turn that may write, asks the model once, in a call of its
/// own that is shown the user's request and the header's declarations and no function body, for boundary
/// cases: calls of the header's functions with the values the request requires them to return. The harness
/// compiles the cases against the header as the edit left it and runs each, and adds the ones that do not
/// hold to the edit's result, with what the call returned. Every later edit of that header in the turn runs
/// the same cases again, and the model call that follows cases that do not hold asks for no reasoning, twice
/// a turn at most. No profile has it by default: a `--turn-profile` file or a project's flow switches it on.
pub const GUARD_BOUNDARY_CASES: &str = "boundary_cases";

/// Every check name a profile, a `--turn-profile` file or a project's flow may switch on.
pub const GUARD_NAMES: [&str; 12] = [
    GUARD_MOVED_BLOCK,
    GUARD_ORPHANED_CALLER,
    GUARD_TESTS_DELEGATION,
    GUARD_SHELL_WRITES,
    GUARD_POST_EDIT_CHECKS,
    GUARD_STOP_GATES,
    GUARD_REPLY_PATHS,
    GUARD_DECLARATION_GROUPS,
    GUARD_FULL_GATES,
    GUARD_HEADER_LINK,
    GUARD_CUT_OFF_RECOVERY,
    GUARD_BOUNDARY_CASES,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnProfile {
    pub mode: TurnMode,
    pub active_backend: String,
    pub permission_mode: PermissionMode,
    pub subagent_route: SubagentRoute,
    pub active_guardrails: Vec<String>,
}

/// Returns true when `word` appears as a whole alphanumeric token in `lower`
/// (prevents substring false positives like `"fix"` matching `"prefix"` or `"fixture"`).
fn contains_word(lower: &str, word: &str) -> bool {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .any(|tok| tok == word)
}

impl TurnProfile {
    /// The checks a turn runs by default under a permission mode. Every write-capable turn gets
    /// the full write set whatever its `TurnMode`, so a permission override can never leave
    /// writes unguarded; read-only turns still have their cited paths checked at Stop.
    pub fn default_guardrails(permission_mode: PermissionMode) -> Vec<String> {
        match permission_mode {
            PermissionMode::ReadOnly => vec![GUARD_REPLY_PATHS.into()],
            PermissionMode::WorkspaceWrite => [
                GUARD_MOVED_BLOCK,
                GUARD_ORPHANED_CALLER,
                GUARD_TESTS_DELEGATION,
                GUARD_SHELL_WRITES,
                GUARD_POST_EDIT_CHECKS,
                GUARD_STOP_GATES,
                GUARD_REPLY_PATHS,
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        }
    }

    pub fn guard_active(&self, name: &str) -> bool {
        self.active_guardrails.iter().any(|g| g == name)
    }

    /// Constructs a profile with an explicit `PermissionMode` (no keyword guessing).
    pub fn for_mode(permission_mode: PermissionMode, active_backend: impl Into<String>) -> Self {
        let backend = active_backend.into();
        match permission_mode {
            PermissionMode::ReadOnly => Self {
                mode: TurnMode::Inquiry,
                active_backend: backend,
                permission_mode,
                subagent_route: SubagentRoute::Direct,
                active_guardrails: Self::default_guardrails(permission_mode),
            },
            PermissionMode::WorkspaceWrite => Self {
                mode: TurnMode::Code,
                active_backend: backend,
                permission_mode,
                subagent_route: SubagentRoute::Direct,
                active_guardrails: Self::default_guardrails(permission_mode),
            },
        }
    }

    /// Heuristic workflow router used only when no explicit `PermissionMode` is configured.
    /// Never hides the harness's foundational orientation/navigation tools.
    pub fn classify_heuristic(prompt: &str, active_backend: impl Into<String>) -> Self {
        let lower = prompt.to_lowercase();
        let backend = active_backend.into();

        let requests_write = contains_word(&lower, "implement")
            || contains_word(&lower, "fix")
            || contains_word(&lower, "edit")
            || contains_word(&lower, "refactor")
            || contains_word(&lower, "rewrite")
            || contains_word(&lower, "patch");

        let is_deep = contains_word(&lower, "-deep") || contains_word(&lower, "refactor");
        let is_audit = contains_word(&lower, "audit") || contains_word(&lower, "review");

        if is_deep {
            let permission_mode = if requests_write {
                PermissionMode::WorkspaceWrite
            } else {
                PermissionMode::ReadOnly
            };
            return Self {
                mode: TurnMode::Deep,
                active_backend: backend,
                permission_mode,
                subagent_route: SubagentRoute::IndependentAnalyst,
                active_guardrails: Self::default_guardrails(permission_mode),
            };
        }

        if is_audit && !requests_write {
            return Self {
                mode: TurnMode::Analysis,
                active_backend: backend,
                permission_mode: PermissionMode::ReadOnly,
                subagent_route: SubagentRoute::IndependentAnalyst,
                active_guardrails: Self::default_guardrails(PermissionMode::ReadOnly),
            };
        }

        if requests_write {
            return Self {
                mode: TurnMode::Code,
                active_backend: backend,
                permission_mode: PermissionMode::WorkspaceWrite,
                subagent_route: if is_audit {
                    SubagentRoute::IndependentAnalyst
                } else {
                    SubagentRoute::Direct
                },
                active_guardrails: Self::default_guardrails(PermissionMode::WorkspaceWrite),
            };
        }

        if contains_word(&lower, "find")
            || contains_word(&lower, "where")
            || contains_word(&lower, "search")
        {
            return Self {
                mode: TurnMode::Inquiry,
                active_backend: backend,
                permission_mode: PermissionMode::ReadOnly,
                subagent_route: SubagentRoute::InquiryFanOut,
                active_guardrails: Self::default_guardrails(PermissionMode::ReadOnly),
            };
        }

        Self {
            mode: TurnMode::Chat,
            active_backend: backend,
            permission_mode: PermissionMode::ReadOnly,
            subagent_route: SubagentRoute::Direct,
            active_guardrails: Self::default_guardrails(PermissionMode::ReadOnly),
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

    #[test]
    fn audit_routes_readonly_and_substrings_do_not_escalate_to_write() {
        let audit = TurnProfile::classify_heuristic(
            "audit crates/codebox-runtime/src/profile.rs",
            "general",
        );
        assert_eq!(audit.mode, TurnMode::Analysis);
        assert_eq!(audit.permission_mode, PermissionMode::ReadOnly);
        assert_eq!(audit.subagent_route, SubagentRoute::IndependentAnalyst);

        for benign in [
            "explain the prefix cache behavior",
            "check the suffix handling in parser",
            "inspect the test fixture layout",
            "how does credit accounting work?",
        ] {
            let p = TurnProfile::classify_heuristic(benign, "general");
            assert_eq!(
                p.permission_mode,
                PermissionMode::ReadOnly,
                "prompt `{benign}` should remain ReadOnly"
            );
        }

        let audit_and_fix =
            TurnProfile::classify_heuristic("audit and fix the bug in Engine.cpp", "cxx");
        assert_eq!(
            audit_and_fix.permission_mode,
            PermissionMode::WorkspaceWrite
        );
        assert_eq!(
            audit_and_fix.subagent_route,
            SubagentRoute::IndependentAnalyst
        );

        let refactor = TurnProfile::classify_heuristic("refactor TraversalDispatcher", "cxx");
        assert_eq!(refactor.mode, TurnMode::Deep);
        assert_eq!(refactor.permission_mode, PermissionMode::WorkspaceWrite);
    }
}
