//! Pure-Rust guardrails and turn diff tracking for `codebox-rs`.
//!
//! This crate intentionally has **zero** `rig-harness`, `rig-ecs`, or `rig-tui` dependencies
//! so guardrail logic remains reusable across harnesses, CI checks, and evaluation runners.

mod shell_writes;

pub use shell_writes::{read_edit_roots, ShellWriteCheck, SHELL_WRITE_RULE};

use serde::{Deserialize, Serialize};
use similar::{ChangeTag, TextDiff};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

pub const MOVED_BLOCK_RULE: &str = "moved_block_use_refactor_encap";
pub const ORPHANED_CALLER_RULE: &str = "orphaned_caller_use_refactor_decap";
pub const TESTS_DELEGATION_RULE: &str = "symmetric_tests_delegation_guard";
pub const DEFAULT_MIN_CONSECUTIVE_LINES: usize = 5;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    Primary,
    Delegate,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum GuardVerdict {
    Allow,
    RetryWithFeedback {
        rule: String,
        message: String,
        suggested_tool: Option<String>,
    },
    Block {
        rule: String,
        reason: String,
    },
}

impl GuardVerdict {
    pub fn is_allow(&self) -> bool {
        matches!(self, Self::Allow)
    }

    pub fn is_block(&self) -> bool {
        matches!(self, Self::Block { .. })
    }
}

#[derive(Debug, Error)]
pub enum GuardrailError {
    #[error("failed to write touched-lines temp file: {0}")]
    Io(#[from] std::io::Error),
}

pub type TouchedLinesMap = BTreeMap<PathBuf, Vec<usize>>;

/// RAII handle for an exported `--touched-lines` temporary file.
#[derive(Debug)]
pub struct TouchedLinesFile {
    path: PathBuf,
}

impl TouchedLinesFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TouchedLinesFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn format_touched_lines(map: &TouchedLinesMap) -> String {
    let mut out = String::new();
    for (file, lines) in map {
        let f = file.to_string_lossy();
        for line in lines {
            out.push_str(&format!("{f}:{line}\n"));
        }
    }
    out
}

pub fn write_touched_lines_file(map: &TouchedLinesMap) -> Result<TouchedLinesFile, GuardrailError> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "codebox_touched_lines_{}_{}_{}.txt",
        std::process::id(),
        stamp,
        seq
    ));
    fs::write(&path, format_touched_lines(map))?;
    Ok(TouchedLinesFile { path })
}

#[derive(Debug, Default, Clone)]
pub struct TurnDiffTracker {
    snapshots: BTreeMap<PathBuf, (String, String)>,
}

impl TurnDiffTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records an edit for `path`, preserving the original pre-turn snapshot across multiple edits.
    pub fn record_edit(&mut self, path: impl AsRef<Path>, pre: &str, post: &str) {
        let key = path.as_ref().to_path_buf();
        self.snapshots
            .entry(key)
            .and_modify(|(_, latest)| *latest = post.to_string())
            .or_insert_with(|| (pre.to_string(), post.to_string()));
    }

    pub fn touched_lines(&self) -> TouchedLinesMap {
        let mut map = TouchedLinesMap::new();
        for (path, (pre, post)) in &self.snapshots {
            let diff = TextDiff::from_lines(pre, post);
            let mut added = Vec::new();
            for change in diff.iter_all_changes() {
                if change.tag() == ChangeTag::Insert
                    && let Some(idx) = change.new_index()
                {
                    added.push(idx + 1);
                }
            }
            if !added.is_empty() {
                map.insert(path.clone(), added);
            }
        }
        map
    }

    pub fn export_touched_lines_file(&self) -> Result<TouchedLinesFile, GuardrailError> {
        write_touched_lines_file(&self.touched_lines())
    }
}

#[derive(Debug, Clone)]
pub struct MovedBlockCheck {
    pub min_consecutive_lines: usize,
}

impl Default for MovedBlockCheck {
    fn default() -> Self {
        Self {
            min_consecutive_lines: DEFAULT_MIN_CONSECUTIVE_LINES,
        }
    }
}

fn normalize_nontrivial(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed == "{" || trimmed == "}" || trimmed == "};" {
        return None;
    }
    Some(trimmed.to_string())
}

impl MovedBlockCheck {
    /// Detects newly added C++ member definitions in `post` (whose signature did not exist in `pre`)
    /// containing `>= min_consecutive_lines` non-trivial lines that already existed in `pre`.
    pub fn check(&self, pre: &str, post: &str) -> GuardVerdict {
        let pre_lines: HashSet<String> = pre.lines().filter_map(normalize_nontrivial).collect();
        let pre_members: HashSet<String> = pre
            .lines()
            .filter_map(|line| {
                let t = line.trim();
                if t.contains("::") && t.contains('(') && !t.ends_with(';') {
                    Some(
                        t.split('(')
                            .next()
                            .unwrap_or(t)
                            .split_whitespace()
                            .last()
                            .unwrap_or(t)
                            .to_string(),
                    )
                } else {
                    None
                }
            })
            .collect();

        let mut current_new_member: Option<String> = None;
        let mut run_len = 0usize;

        for line in post.lines() {
            let trimmed = line.trim();
            if trimmed.contains("::") && trimmed.contains('(') && !trimmed.ends_with(';') {
                let name = trimmed
                    .split('(')
                    .next()
                    .unwrap_or(trimmed)
                    .split_whitespace()
                    .last()
                    .unwrap_or(trimmed)
                    .to_string();
                if pre_members.contains(&name) {
                    current_new_member = None;
                } else {
                    current_new_member = Some(name);
                }
                run_len = 0;
                continue;
            }

            if let Some(norm) = normalize_nontrivial(trimmed) {
                if current_new_member.is_some() && pre_lines.contains(&norm) {
                    run_len += 1;
                    if run_len >= self.min_consecutive_lines {
                        let member = current_new_member.unwrap_or_else(|| "new member".into());
                        return GuardVerdict::RetryWithFeedback {
                            rule: MOVED_BLOCK_RULE.to_string(),
                            message: format!(
                                "Detected {}+ moved lines inside `{member}`. Use `refactor_encap` instead of hand-moving blocks.",
                                self.min_consecutive_lines
                            ),
                            suggested_tool: Some("refactor_encap".to_string()),
                        };
                    }
                } else {
                    run_len = 0;
                }
            }
        }

        GuardVerdict::Allow
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovedDefinition {
    pub symbol: String,
    pub is_virtual: bool,
    pub caller_count: usize,
    pub declaring_scopes: Vec<String>,
}

#[derive(Debug, Default, Clone)]
pub struct OrphanedCallerCheck;

impl OrphanedCallerCheck {
    pub fn new() -> Self {
        Self
    }

    pub fn check(&self, removed: &[RemovedDefinition]) -> GuardVerdict {
        for def in removed {
            if !def.is_virtual && def.caller_count > 0 {
                let scopes = if def.declaring_scopes.is_empty() {
                    "unknown scope".to_string()
                } else {
                    def.declaring_scopes.join(", ")
                };
                return GuardVerdict::RetryWithFeedback {
                    rule: ORPHANED_CALLER_RULE.to_string(),
                    message: format!(
                        "Removing non-virtual `{}` leaves {} remaining caller(s) across [{}]. Use `refactor_decap` to inline safely.",
                        def.symbol, def.caller_count, scopes
                    ),
                    suggested_tool: Some("refactor_decap".to_string()),
                };
            }
        }
        GuardVerdict::Allow
    }
}

fn normalize_rel(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

pub fn is_tests_path(path: &Path) -> bool {
    let norm = normalize_rel(path);
    norm.components().any(|c| {
        matches!(c, Component::Normal(seg) if seg.to_string_lossy().eq_ignore_ascii_case("tests"))
    })
}

#[derive(Debug, Clone, Default)]
pub struct TestsDelegationGuard {
    delegate_owned_paths: Vec<PathBuf>,
}

impl TestsDelegationGuard {
    pub fn new<I, P>(delegate_owned: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: AsRef<Path>,
    {
        Self {
            delegate_owned_paths: delegate_owned
                .into_iter()
                .map(|p| normalize_rel(p.as_ref()))
                .collect(),
        }
    }

    pub fn check(&self, role: AgentRole, target: &Path) -> GuardVerdict {
        let norm = normalize_rel(target);
        match role {
            AgentRole::Delegate => {
                if is_tests_path(&norm) {
                    return GuardVerdict::Block {
                        rule: TESTS_DELEGATION_RULE.to_string(),
                        reason: format!(
                            "Delegate agent is never permitted to modify Tests/ path `{}`",
                            norm.display()
                        ),
                    };
                }
                GuardVerdict::Allow
            }
            AgentRole::Primary => {
                if is_tests_path(&norm) {
                    return GuardVerdict::Allow;
                }
                for owned in &self.delegate_owned_paths {
                    if norm == *owned || norm.starts_with(owned) {
                        return GuardVerdict::Block {
                            rule: TESTS_DELEGATION_RULE.to_string(),
                            reason: format!(
                                "Primary agent cannot edit delegate-owned source path `{}`",
                                norm.display()
                            ),
                        };
                    }
                }
                GuardVerdict::Allow
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turn_diff_tracker_tracks_added_and_exports_file() {
        let mut tracker = TurnDiffTracker::new();
        let file = PathBuf::from("Source/Engine.cpp");
        let pre = "int a = 1;\nint b = 2;\nint c = 3;\n";
        let mid = "int a = 1;\nint b = 20;\nint c = 3;\n";
        let post = "int a = 1;\nint b = 20;\nint c = 3;\nint d = 4;\n";

        tracker.record_edit(&file, pre, mid);
        tracker.record_edit(&file, mid, post);

        assert_eq!(tracker.touched_lines().get(&file), Some(&vec![2, 4]));
        let exported = tracker.export_touched_lines_file().unwrap();
        let path = exported.path().to_path_buf();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "Source/Engine.cpp:2\nSource/Engine.cpp:4\n"
        );
        drop(exported);
        assert!(!path.exists());
    }

    #[test]
    fn moved_block_check_flags_five_moved_lines() {
        let pre = "void P::run() {\n    auto a = f1();\n    auto b = f2(a);\n    auto c = f3(b);\n    auto d = f4(c);\n    commit(d);\n}\n";
        let post = "void P::run() {\n    helper();\n}\nvoid P::helper() {\n    auto a = f1();\n    auto b = f2(a);\n    {\n        auto c = f3(b);\n    }\n    auto d = f4(c);\n    commit(d);\n}\n";
        match MovedBlockCheck::default().check(pre, post) {
            GuardVerdict::RetryWithFeedback {
                suggested_tool, ..
            } => assert_eq!(suggested_tool.as_deref(), Some("refactor_encap")),
            other => panic!("expected RetryWithFeedback, got {other:?}"),
        }
    }

    #[test]
    fn orphaned_caller_check_retries_when_callers_remain() {
        let verdict = OrphanedCallerCheck::new().check(&[RemovedDefinition {
            symbol: "Node::rebalance".into(),
            is_virtual: false,
            caller_count: 2,
            declaring_scopes: vec!["Node.h".into()],
        }]);
        match verdict {
            GuardVerdict::RetryWithFeedback {
                suggested_tool, ..
            } => assert_eq!(suggested_tool.as_deref(), Some("refactor_decap")),
            other => panic!("expected RetryWithFeedback, got {other:?}"),
        }
    }

    #[test]
    fn tests_delegation_guard_is_symmetric() {
        let guard = TestsDelegationGuard::new(["Source/DSP/Filter.cpp", "Tests/Unit/F.cpp"]);
        assert!(guard.check(AgentRole::Primary, Path::new("Source/DSP/Filter.cpp")).is_block());
        assert!(guard.check(AgentRole::Primary, Path::new("Tests/Unit/F.cpp")).is_allow());
        assert!(guard.check(AgentRole::Delegate, Path::new("Tests/Unit/F.cpp")).is_block());
        assert!(guard.check(AgentRole::Delegate, Path::new("/repo/Tests/Unit/F.cpp")).is_block());
        assert!(guard.check(AgentRole::Delegate, Path::new("Source/DSP/Filter.cpp")).is_allow());
    }
}
