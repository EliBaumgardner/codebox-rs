//! The instructions a repository writes for agents working in it.
//!
//! The command-line drivers start the model with the repository's own instruction loader switched off
//! (`--setting-sources ""`, hooks disabled), so without this the agent enters a repository with none of its
//! rules. `ProjectDirectives` reads the files a repository writes for agents (`CLAUDE.md`, `.claude/CLAUDE.md`,
//! `AGENTS.md`, and the `rules_file` / `procedure_file` its `refactor.toml` names) within a size budget; the
//! directives plugin puts them in the agent's system prompt as one section. The tags are how compaction tells
//! context the harness added to a user turn in an older conversation from what the user wrote.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

pub const DIRECTIVES_TAG: &str = "[PROJECT_DIRECTIVES";
pub const SESSION_STATE_TAG: &str = "[SESSION_STATE";
/// The opening of the route's instruction to the model (`[ROUTE independent_analyst] ...`).
pub const ROUTE_TAG: &str = "[ROUTE ";

/// Whether a user-turn text item is context the harness added (directives, session state, the
/// route's instruction) rather than something the user wrote, so compaction does not keep it as
/// the user's goal or constraint.
pub fn is_harness_context(text: &str) -> bool {
    [DIRECTIVES_TAG, SESSION_STATE_TAG, ROUTE_TAG]
        .iter()
        .any(|tag| text.starts_with(tag))
}
pub const DIRECTIVES_BUDGET_BYTES: usize = 64 * 1024;

const DIRECTIVE_NAMES: &[&str] = &["CLAUDE.md", ".claude/CLAUDE.md", "AGENTS.md"];
const CONFIG_NAMES: &[&str] = &[".claude/refactor.toml", ".refactor.toml"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectiveFile {
    pub path: PathBuf,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDirectives {
    pub root: PathBuf,
    pub files: Vec<DirectiveFile>,
    pub over_budget: Vec<PathBuf>,
    pub fingerprint: String,
}

/// The nearest ancestor of `dir` (itself included) holding `.git`, else `dir`.
pub fn repository_root(dir: &Path) -> PathBuf {
    let mut probe = Some(dir);
    while let Some(candidate) = probe {
        if candidate.join(".git").exists() {
            return candidate.to_path_buf();
        }
        probe = candidate.parent();
    }
    dir.to_path_buf()
}

/// The `[gates]` `rules_file` and `procedure_file` a repository's `refactor.toml` names.
fn gate_rule_files(root: &Path) -> Vec<PathBuf> {
    for name in CONFIG_NAMES {
        let Ok(raw) = fs::read_to_string(root.join(name)) else {
            continue;
        };
        let mut in_gates = false;
        let mut files = Vec::new();
        for line in raw.lines() {
            let trimmed = line.split('#').next().unwrap_or("").trim();
            if trimmed.starts_with('[') {
                in_gates = trimmed == "[gates]";
                continue;
            }
            if !in_gates {
                continue;
            }
            if let Some((key, value)) = trimmed.split_once('=')
                && matches!(key.trim(), "rules_file" | "procedure_file")
            {
                let rel = value.trim().trim_matches('"').trim_matches('\'');
                if !rel.is_empty() {
                    files.push(root.join(rel));
                }
            }
        }
        return files;
    }
    Vec::new()
}

impl ProjectDirectives {
    /// Reads the directive files from the repository root down to `project_dir`, then the rule
    /// files the repository's `refactor.toml` names, each once, within `DIRECTIVES_BUDGET_BYTES`.
    /// A file that would pass the budget is listed by path instead, for the agent to read.
    pub fn discover(project_dir: &Path) -> Self {
        let root = repository_root(project_dir);
        let mut chain: Vec<PathBuf> = project_dir
            .ancestors()
            .take_while(|dir| dir.starts_with(&root))
            .map(Path::to_path_buf)
            .collect();
        chain.reverse();
        if chain.is_empty() {
            chain.push(project_dir.to_path_buf());
        }

        let mut candidates: Vec<PathBuf> = Vec::new();
        for dir in &chain {
            for name in DIRECTIVE_NAMES {
                candidates.push(dir.join(name));
            }
        }
        candidates.extend(gate_rule_files(&root));

        let mut seen: Vec<PathBuf> = Vec::new();
        let mut files = Vec::new();
        let mut over_budget = Vec::new();
        let mut used = 0usize;
        for path in candidates {
            if !path.is_file() {
                continue;
            }
            let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if seen.contains(&canonical) {
                continue;
            }
            seen.push(canonical);
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let shown = path.strip_prefix(&root).unwrap_or(&path).to_path_buf();
            if used + content.len() > DIRECTIVES_BUDGET_BYTES {
                over_budget.push(shown);
                continue;
            }
            used += content.len();
            files.push(DirectiveFile {
                path: shown,
                content,
            });
        }

        let mut hasher = DefaultHasher::new();
        root.hash(&mut hasher);
        for file in &files {
            file.path.hash(&mut hasher);
            file.content.hash(&mut hasher);
        }
        over_budget.hash(&mut hasher);
        Self {
            root,
            files,
            over_budget,
            fingerprint: format!("{:016x}", hasher.finish()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.over_budget.is_empty()
    }

    /// The directives as the body of a system prompt section: what they are, each file in full, and the files
    /// left out for their size.
    pub fn section(&self) -> String {
        let mut out = format!(
            "These are the instructions the repository at {} writes for agents working in it. \
             Follow them in every change and recommendation you make here. Where one names a tool \
             or hook this harness does not have, follow its intent with the tools you have; the \
             harness's guardrail verdicts still decide what a tool call may do.\n",
            self.root.display()
        );
        for file in &self.files {
            out.push_str(&format!("\n=== {} ===\n", file.path.display()));
            out.push_str(file.content.trim_end());
            out.push('\n');
        }
        if !self.over_budget.is_empty() {
            let names: Vec<String> = self
                .over_budget
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            out.push_str(&format!(
                "\nNot included (over the {} KB budget); read them with `read` when the work reaches them: {}\n",
                DIRECTIVES_BUDGET_BYTES / 1024,
                names.join(", ")
            ));
        }
        out.trim_end().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch() -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_directives_{stamp}"));
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join(".claude")).unwrap();
        fs::create_dir_all(dir.join("Source/Core")).unwrap();
        dir
    }

    #[test]
    fn discovers_claude_md_agents_md_and_gate_rule_files_once() {
        let dir = scratch();
        fs::write(dir.join(".claude/CLAUDE.md"), "Core includes no JUCE.\n").unwrap();
        fs::write(dir.join("AGENTS.md"), "Run the tests before reporting.\n").unwrap();
        fs::write(
            dir.join(".claude/design-rules.md"),
            "Never use ternary operators.\n",
        )
        .unwrap();
        fs::write(
            dir.join(".claude/refactor.toml"),
            "edit_roots = [\"Source\"]\n[gates]\nrules_file = \".claude/design-rules.md\"\nprocedure_file = \".claude/missing.md\"\n",
        )
        .unwrap();
        fs::write(
            dir.join("Source/Core/AGENTS.md"),
            "Core: plain structs only.\n",
        )
        .unwrap();

        let directives = ProjectDirectives::discover(&dir.join("Source/Core"));
        let names: Vec<String> = directives
            .files
            .iter()
            .map(|f| f.path.display().to_string())
            .collect();
        assert_eq!(
            names,
            vec![
                ".claude/CLAUDE.md",
                "AGENTS.md",
                "Source/Core/AGENTS.md",
                ".claude/design-rules.md"
            ]
        );
        let section = directives.section();
        assert!(section.contains("design-rules.md"), "{section}");
        assert!(section.contains("Never use ternary operators."));
        let _ = fs::remove_dir_all(&dir);
    }
}
