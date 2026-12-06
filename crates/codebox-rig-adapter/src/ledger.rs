//! Git-backed Failure-Capsule Ledger (`.codebox/eval-ledger/capsules/<id>.json`).
//!
//! Strictly append-only during live sessions: never modifies harness prompts,
//! decision trees, or Rust code.

use crate::cassette::scrub_secrets;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailureCapsule {
    pub id: String,
    pub timestamp: u64,
    pub repo: String,
    pub commit: String,
    pub diff_path: Option<String>,
    pub prompt: String,
    pub turn_profile: String,
    pub trace_path: Option<String>,
    pub subject: String,
    pub cause: String,
    pub split: String,
}

/// Deterministic 50% `evolve` / 25% `val` / 25% `heldout` split tagger via FNV-1a.
pub fn assign_split(seed: &str) -> &'static str {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in seed.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    match hash % 4 {
        0 | 1 => "evolve",
        2 => "val",
        _ => "heldout",
    }
}

#[derive(Debug, Clone)]
pub struct FailureLedger {
    capsules_dir: PathBuf,
}

impl FailureLedger {
    pub fn for_project(project_root: &Path) -> Self {
        Self {
            capsules_dir: project_root
                .join(".codebox")
                .join("eval-ledger")
                .join("capsules"),
        }
    }

    pub fn capsules_dir(&self) -> &Path {
        &self.capsules_dir
    }

    pub fn record(&self, mut capsule: FailureCapsule) -> Result<PathBuf> {
        fs::create_dir_all(&self.capsules_dir)?;

        if capsule.timestamp == 0 {
            capsule.timestamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
        }
        if capsule.id.trim().is_empty() {
            capsule.id = format!("cap-{}", capsule.timestamp);
        }
        if !matches!(capsule.split.as_str(), "evolve" | "val" | "heldout") {
            capsule.split = assign_split(&format!(
                "{}:{}:{}:{}",
                capsule.id, capsule.repo, capsule.subject, capsule.cause
            ))
            .to_string();
        }

        // Scrub secrets from all free-text fields before writing to git-tracked JSON
        capsule.prompt = scrub_secrets(&capsule.prompt);
        capsule.subject = scrub_secrets(&capsule.subject);
        capsule.cause = scrub_secrets(&capsule.cause);

        let safe_id: String = capsule
            .id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let path = self.capsules_dir.join(format!("{safe_id}.json"));
        let json = serde_json::to_string_pretty(&capsule)?;
        fs::write(&path, format!("{json}\n"))
            .with_context(|| format!("failed to write failure capsule `{}`", path.display()))?;
        Ok(path)
    }

    pub fn list(&self) -> Result<Vec<FailureCapsule>> {
        if !self.capsules_dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut capsules = Vec::new();
        for entry in fs::read_dir(&self.capsules_dir)? {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) == Some("json") {
                let raw = fs::read_to_string(&path)?;
                if let Ok(cap) = serde_json::from_str::<FailureCapsule>(&raw) {
                    capsules.push(cap);
                }
            }
        }
        capsules.sort_by(|a, b| a.timestamp.cmp(&b.timestamp).then_with(|| a.id.cmp(&b.id)));
        Ok(capsules)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_ledger_scrubs_secrets_and_assigns_valid_splits() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_ledger_{stamp}"));
        let ledger = FailureLedger::for_project(&dir);

        let path = ledger
            .record(FailureCapsule {
                id: "cap-auth-01".into(),
                timestamp: 1733420000,
                repo: "SequenceTree".into(),
                commit: "d33bace".into(),
                diff_path: None,
                prompt: "Fix bug using key sk-proj-secret1234567890".into(),
                turn_profile: "code".into(),
                trace_path: Some("/logs/agent/run_trace.jsonl".into()),
                subject: "guardrails".into(),
                cause: "moved_block_false_positive".into(),
                split: "auto".into(),
            })
            .unwrap();

        assert!(path.is_file());
        let listed = ledger.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert!(!listed[0].prompt.contains("sk-proj-secret1234567890"));
        assert!(matches!(
            listed[0].split.as_str(),
            "evolve" | "val" | "heldout"
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
