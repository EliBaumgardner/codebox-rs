//! Repository directives and session state, delivered in user turns.
//!
//! The CLI drivers start the model with the repository's own instruction loader switched off
//! (`--setting-sources ""`, hooks disabled), so without this the agent enters a repository with
//! none of its rules. `ProjectDirectives` reads the files a repository writes for agents
//! (`CLAUDE.md`, `.claude/CLAUDE.md`, `AGENTS.md`, and the `rules_file` / `procedure_file` its
//! `refactor.toml` names) and renders them as one tagged text item. The item goes into a user
//! message, never the system prompt, so the system prompt stays byte-identical for KV prefix
//! caching; it is sent once per distinct set of files and sent again when compaction drops it or
//! the session moves to a repository with different files.

use rig_core::completion::message::{Message, Text, UserContent};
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

    fn marker(&self) -> String {
        format!("{DIRECTIVES_TAG} fingerprint={}", self.fingerprint)
    }

    pub fn render(&self) -> String {
        let mut out = format!(
            "{} root={}]\nThese are this repository's own instructions for agents working in it. \
             Follow them in every change and recommendation you make here. Where one names a tool \
             or hook this harness does not have, follow its intent with the tools you have; the \
             harness's guardrail verdicts still decide what a tool call may do.\n",
            self.marker(),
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
                .map(|p| p.display().to_string())
                .collect();
            out.push_str(&format!(
                "\nNot included (over the {} KB budget); read them with read_file when the work reaches them: {}\n",
                DIRECTIVES_BUDGET_BYTES / 1024,
                names.join(", ")
            ));
        }
        out.push_str("[/PROJECT_DIRECTIVES]");
        out
    }

    /// Whether this exact set of directives is already somewhere in the conversation.
    pub fn present_in(&self, messages: &[Message]) -> bool {
        let marker = self.marker();
        messages.iter().any(|m| match m {
            Message::User { content } => content.iter().any(|item| match item {
                UserContent::Text(t) => t.text.starts_with(&marker),
                UserContent::ToolResult(tr) => tr.content.iter().any(|c| match c {
                    rig_core::completion::message::ToolResultContent::Text(t) => {
                        t.text.contains(&marker)
                    }
                    _ => false,
                }),
                _ => false,
            }),
            _ => false,
        })
    }

    /// Puts the directives back at the head of a compacted conversation when compaction dropped
    /// them: into the first user message after the checkpoint, or as a new one if there is none.
    pub fn restore_after_compaction(&self, messages: &mut Vec<Message>) -> bool {
        if self.is_empty() || self.present_in(messages) {
            return false;
        }
        let item = UserContent::Text(Text::from(self.render()));
        let first_after_system = messages
            .iter()
            .position(|m| !matches!(m, Message::System { .. }))
            .unwrap_or(messages.len());
        match messages.get_mut(first_after_system) {
            Some(Message::User { content }) => {
                content.insert(0, item);
            }
            _ => messages.insert(first_after_system, Message::User { content: vec![item] }),
        }
        true
    }
}

/// The `[SESSION_STATE ...]` line the system prompt tells the model to honour.
pub fn session_state_line(project_dir: &Path, permission_mode: &str, backend: &str) -> String {
    format!(
        "{SESSION_STATE_TAG} cwd={} permission_mode={permission_mode} backend={backend}]",
        project_dir.display()
    )
}

/// The last session-state line the conversation carries, if any.
pub fn last_session_state(messages: &[Message]) -> Option<String> {
    messages.iter().rev().find_map(|m| match m {
        Message::User { content } => content.iter().rev().find_map(|item| match item {
            UserContent::Text(t) if t.text.starts_with(SESSION_STATE_TAG) => {
                Some(t.text.lines().next().unwrap_or("").to_string())
            }
            _ => None,
        }),
        _ => None,
    })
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
        fs::write(dir.join(".claude/design-rules.md"), "Never use ternary operators.\n").unwrap();
        fs::write(
            dir.join(".claude/refactor.toml"),
            "edit_roots = [\"Source\"]\n[gates]\nrules_file = \".claude/design-rules.md\"\nprocedure_file = \".claude/missing.md\"\n",
        )
        .unwrap();
        fs::write(dir.join("Source/Core/AGENTS.md"), "Core: plain structs only.\n").unwrap();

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
        let rendered = directives.render();
        assert!(rendered.starts_with(DIRECTIVES_TAG));
        assert!(rendered.contains("Never use ternary operators."));

        let messages = vec![Message::user("hello")];
        assert!(!directives.present_in(&messages));
        let with = vec![Message::User {
            content: vec![UserContent::Text(Text::from(rendered))],
        }];
        assert!(directives.present_in(&with));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restores_directives_dropped_by_compaction() {
        let dir = scratch();
        fs::write(dir.join("CLAUDE.md"), "Rule A.\n").unwrap();
        let directives = ProjectDirectives::discover(&dir);
        let mut messages = vec![
            Message::System {
                content: "[COMPACTION_CHECKPOINT] summary".into(),
            },
            Message::user("continue the work"),
        ];
        assert!(directives.restore_after_compaction(&mut messages));
        assert!(directives.present_in(&messages));
        assert_eq!(messages.len(), 2);
        assert!(!directives.restore_after_compaction(&mut messages));
        let _ = fs::remove_dir_all(&dir);
    }
}
