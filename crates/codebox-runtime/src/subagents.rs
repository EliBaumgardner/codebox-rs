use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimRef {
    pub file: PathBuf,
    pub line: usize,
    pub quote: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InquiryResult {
    pub claims: Vec<ClaimRef>,
    pub near_misses: Vec<String>,
    pub blind_spots: Vec<String>,
    pub commands_run: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisResult {
    pub claims: Vec<ClaimRef>,
    pub judgement: String,
    pub supporting_claim_indices: Vec<usize>,
    pub alternatives: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionSpec {
    pub hypothesis: String,
    pub evidence: Vec<ClaimRef>,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum QuoteVerificationError {
    #[error("claim[{index}] file not readable `{file}`: {reason}")]
    UnreadableFile {
        index: usize,
        file: String,
        reason: String,
    },
    #[error("claim[{index}] line {line} out of bounds in `{file}` (total lines: {total_lines})")]
    LineOutOfBounds {
        index: usize,
        file: String,
        line: usize,
        total_lines: usize,
    },
    #[error(
        "claim[{index}] quote mismatch at `{file}:{line}`: expected substring `{expected}`, actual line `{actual}`"
    )]
    QuoteMismatch {
        index: usize,
        file: String,
        line: usize,
        expected: String,
        actual: String,
    },
}

pub fn verify_claims_on_disk(
    repo_root: &Path,
    claims: &[ClaimRef],
) -> Result<(), Vec<QuoteVerificationError>> {
    let mut errors = Vec::new();
    let mut cache: HashMap<PathBuf, Vec<String>> = HashMap::new();

    for (index, claim) in claims.iter().enumerate() {
        let full_path = if claim.file.is_absolute() {
            claim.file.clone()
        } else {
            repo_root.join(&claim.file)
        };

        let lines = match cache.entry(full_path.clone()) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(v) => match fs::read_to_string(&full_path) {
                Ok(content) => v.insert(content.lines().map(ToOwned::to_owned).collect()),
                Err(err) => {
                    errors.push(QuoteVerificationError::UnreadableFile {
                        index,
                        file: claim.file.display().to_string(),
                        reason: err.to_string(),
                    });
                    continue;
                }
            },
        };

        if claim.line == 0 || claim.line > lines.len() {
            errors.push(QuoteVerificationError::LineOutOfBounds {
                index,
                file: claim.file.display().to_string(),
                line: claim.line,
                total_lines: lines.len(),
            });
            continue;
        }

        let actual = &lines[claim.line - 1];
        if !actual.contains(claim.quote.trim()) {
            errors.push(QuoteVerificationError::QuoteMismatch {
                index,
                file: claim.file.display().to_string(),
                line: claim.line,
                expected: claim.quote.clone(),
                actual: actual.clone(),
            });
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

#[derive(Debug, Default)]
pub struct BlindPositionLedger {
    positions: Vec<PositionSpec>,
}

impl BlindPositionLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_validated(
        &mut self,
        repo_root: &Path,
        spec: PositionSpec,
    ) -> Result<usize, Vec<QuoteVerificationError>> {
        verify_claims_on_disk(repo_root, &spec.evidence)?;
        self.positions.push(spec);
        Ok(self.positions.len() - 1)
    }

    pub fn build_blind_analyst_prompt(
        &self,
        neutral_question: &str,
        scope_paths: &[String],
    ) -> String {
        format!(
            "Independent Analysis Request (Blind Mode)\n\nQuestion: {neutral_question}\nScope: {}\n\nCite exact file:line quotes verified from disk and include concrete alternatives.",
            scope_paths.join(", ")
        )
    }

    pub fn positions(&self) -> &[PositionSpec] {
        &self.positions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn verify_claims_on_disk_catches_bad_quotes_and_withholds_position() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_claims_{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("sample.cpp"), "int alpha = 1;\nint beta = 2;\n").unwrap();

        let good = vec![ClaimRef {
            file: PathBuf::from("sample.cpp"),
            line: 2,
            quote: "int beta = 2;".into(),
        }];
        assert!(verify_claims_on_disk(&dir, &good).is_ok());

        let bad = vec![ClaimRef {
            file: PathBuf::from("sample.cpp"),
            line: 2,
            quote: "int gamma = 3;".into(),
        }];
        let errs = verify_claims_on_disk(&dir, &bad).unwrap_err();
        assert_eq!(errs.len(), 1);
        assert!(matches!(
            errs[0],
            QuoteVerificationError::QuoteMismatch { .. }
        ));

        let mut ledger = BlindPositionLedger::new();
        ledger
            .record_validated(
                &dir,
                PositionSpec {
                    hypothesis: "beta leaks memory".into(),
                    evidence: good,
                },
            )
            .unwrap();
        let blind = ledger.build_blind_analyst_prompt("Check sample.cpp", &["sample.cpp".into()]);
        assert!(!blind.contains("beta leaks memory"));

        let _ = fs::remove_dir_all(&dir);
    }
}
