//! Native port of CodeBox's `bin/edit-tools-check.py`.
//!
//! A shell command that writes into a project's guarded folders by hand (an interpreter script
//! that opens a file there for writing, `sed -i`, a `>`/`>>` redirect, `tee`, or a `cp`/`mv`/
//! `install`/`rsync`/`ln` into them) skips every edit guardrail and the post-edit and Stop
//! checks. This check refuses such a command so the edit goes through `edit_file`/`write_file`
//! or a `refactor.*` command instead. Commands that only read those folders pass.

use crate::GuardVerdict;
use regex::Regex;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

pub const SHELL_WRITE_RULE: &str = "shell_write_into_guarded_folder";

const REPOSITORY_MARKERS: &[&str] = &[".git", ".claude/refactor.toml", ".refactor.toml"];
const CONFIG_NAMES: &[&str] = &[".claude/refactor.toml", ".refactor.toml"];

struct Patterns {
    literal: Regex,
    interpreter: Regex,
    write_targets: Vec<Regex>,
    copy: Regex,
    sed: Regex,
    redirect: Regex,
    tee: Regex,
    cd: Regex,
    heredoc: Regex,
    for_loop: Regex,
    def: Regex,
    lead_cd: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Patterns> = OnceLock::new();
    PATTERNS.get_or_init(|| Patterns {
        literal: Regex::new(r#"(?:[rbfRBF]{0,2})("[^"\n]*"|'[^'\n]*')"#).unwrap(),
        interpreter: Regex::new(r"\b(python3?|perl|ruby|node)\b").unwrap(),
        write_targets: vec![
            Regex::new(r#"\bopen\(\s*([^,()]+(?:\([^()]*\))?[^,()]*?)\s*,\s*[rbfRBF]?['"](?:w|a|x|r\+|w\+|a\+)b?['"]"#).unwrap(),
            Regex::new(r"((?:[\w.]+\([^()]*\)|[\w.]+))\.write_(?:text|bytes)\(").unwrap(),
            Regex::new(r"\b(?:os\.replace|os\.rename|shutil\.copy\w*|shutil\.move)\([^,]+,\s*([^)]+)\)").unwrap(),
            Regex::new(r"\bwriteFileSync\(\s*([^,]+),").unwrap(),
        ],
        copy: Regex::new(r"\b(cp|mv|install|rsync|ln)\s+([^|;&\n]+)").unwrap(),
        sed: Regex::new(r"\b(sed|gsed|perl)\s+((?:[^|;&\n]*\s)?(?:-i|-pi|--in-place)\b[^|;&\n]*)").unwrap(),
        redirect: Regex::new(r">>?\|?\s*([^\s;&|<>()]+)").unwrap(),
        tee: Regex::new(r"\btee\s+(?:-a\s+)?([^\s;&|<>()]+)").unwrap(),
        cd: Regex::new(r#"(?:^|[;&|]\s*|\n)\s*cd\s+("[^"]+"|'[^']+'|[^\s;&|]+)"#).unwrap(),
        heredoc: Regex::new(r#"<<-?\s*['"]?(\w+)['"]?[^\n]*\n"#).unwrap(),
        for_loop: Regex::new(r"\bfor\s+([^:\n]*?)\s+in\s+").unwrap(),
        def: Regex::new(r"\bdef\s+(\w+)\(([^)]*)\)").unwrap(),
        lead_cd: Regex::new(r"^\s*(?:cd\s+\S+\s*&&\s*)*").unwrap(),
    })
}

/// The folders a repository guards: `edit_roots` from its `refactor.toml`, else its `sources`
/// and `Tests`, else the first of `Source`, `src` and a folder named after it that exists, and
/// `Tests` - the same order `refactor/workspace.py` resolves them in.
pub fn read_edit_roots(repository: &Path) -> Vec<String> {
    for name in CONFIG_NAMES {
        let Ok(raw) = fs::read_to_string(repository.join(name)) else {
            continue;
        };
        let mut sources: Option<String> = None;
        for line in raw.lines() {
            let trimmed = line.split('#').next().unwrap_or("").trim();
            if trimmed.starts_with('[') {
                break;
            }
            let Some((key, value)) = trimmed.split_once('=') else {
                continue;
            };
            match key.trim() {
                "edit_roots" => {
                    return value
                        .trim()
                        .trim_start_matches('[')
                        .trim_end_matches(']')
                        .split(',')
                        .map(|item| item.trim().trim_matches('"').trim_matches('\'').to_string())
                        .filter(|item| !item.is_empty())
                        .collect();
                }
                "sources" => {
                    sources = Some(
                        value
                            .trim()
                            .trim_matches('"')
                            .trim_matches('\'')
                            .to_string(),
                    );
                }
                _ => {}
            }
        }
        if let Some(src) = sources {
            return vec![src, "Tests".into()];
        }
    }
    let basename = repository
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    for candidate in ["Source", "src", basename.as_str()] {
        if !candidate.is_empty() && repository.join(candidate).is_dir() {
            return vec![candidate.to_string(), "Tests".into()];
        }
    }
    vec!["Tests".into()]
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn expand_home(word: &str) -> PathBuf {
    if let Some(rest) = word.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(word)
}

fn preceded_by_word_char(text: &str, at: usize) -> bool {
    text[..at]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '-')
}

/// The command as the shell splits it, byte offsets kept: heredoc bodies blanked, and inside
/// quotes either the separators and redirects neutralised (`keep_quoted`) or every byte blanked.
/// Every replacement is one ASCII byte for one byte (a multi-byte character is blanked whole),
/// so an offset found in one view indexes the same place in the other.
fn shell_view(text: &str, keep_quoted: bool) -> String {
    let mut view: Vec<u8> = text.as_bytes().to_vec();
    for caps in patterns().heredoc.captures_iter(text) {
        let whole = caps.get(0).unwrap();
        let tag = regex::escape(&caps[1]);
        let close = Regex::new(&format!(r"(?m)^\s*{tag}\s*$")).unwrap();
        let body_start = whole.end();
        let stop = close
            .find(&text[body_start..])
            .map(|m| body_start + m.start())
            .unwrap_or(text.len());
        for slot in &mut view[body_start..stop] {
            if *slot != b'\n' {
                *slot = b' ';
            }
        }
    }
    let mut quote: Option<u8> = None;
    for slot in view.iter_mut() {
        let c = *slot;
        match quote {
            None if c == b'\'' || c == b'"' => quote = Some(c),
            Some(q) if c == q => quote = None,
            Some(_) if !keep_quoted => *slot = b' ',
            Some(_) if b"|;&<>\n".contains(&c) => *slot = b'_',
            _ => {}
        }
    }
    String::from_utf8(view).unwrap_or_default()
}

struct ParsedCommand<'a> {
    text: &'a str,
    view: String,
    bare: String,
    root: PathBuf,
    start: PathBuf,
    cds: Vec<(usize, Option<PathBuf>)>,
}

impl<'a> ParsedCommand<'a> {
    fn new(text: &'a str, root: &Path, start: &Path) -> Self {
        let view = shell_view(text, true);
        let bare = shell_view(text, false);
        let mut cds = Vec::new();
        let mut here = Some(lexical_normalize(start));
        for caps in patterns().cd.captures_iter(&view) {
            let target = caps[1].trim_matches('"').trim_matches('\'').to_string();
            here = match here {
                Some(dir) if !target.contains('$') => {
                    let expanded = expand_home(&target);
                    Some(lexical_normalize(&dir.join(expanded)))
                }
                _ => None,
            };
            cds.push((caps.get(0).unwrap().start(), here.clone()));
        }
        Self {
            text,
            view,
            bare,
            root: lexical_normalize(root),
            start: lexical_normalize(start),
            cds,
        }
    }

    fn guarded(&self, word: &str, at: usize, guarded_roots: &[String]) -> Option<PathBuf> {
        let cleaned = word.trim_matches('"').trim_matches('\'');
        if cleaned.is_empty() || cleaned.contains('$') {
            return None;
        }
        let mut here = Some(self.start.clone());
        for (offset, dir) in &self.cds {
            if *offset < at {
                here = dir.clone();
            }
        }
        let expanded = expand_home(cleaned);
        let path = if expanded.is_absolute() {
            expanded
        } else {
            here?.join(expanded)
        };
        let path = lexical_normalize(&path);
        let mut repository = path.parent()?.to_path_buf();
        loop {
            if REPOSITORY_MARKERS
                .iter()
                .any(|m| repository.join(m).exists())
            {
                break;
            }
            repository = repository.parent()?.to_path_buf();
        }
        let roots = if repository == self.root {
            guarded_roots.to_vec()
        } else {
            read_edit_roots(&repository)
        };
        let relative = path.strip_prefix(&repository).ok()?;
        let first = relative.components().next()?;
        let first = first.as_os_str().to_string_lossy();
        roots
            .iter()
            .any(|r| r == first.as_ref())
            .then(|| repository.join(first.as_ref()))
    }

    fn guarded_text(&self, text: &str, at: usize, roots: &[String]) -> Option<PathBuf> {
        let p = patterns();
        let literals = p
            .literal
            .captures_iter(text)
            .map(|c| c[1][1..c[1].len() - 1].to_string());
        let words = Regex::new(r"[\w./~-]+")
            .unwrap()
            .find_iter(text)
            .map(|m| m.as_str().to_string())
            .filter(|w| w.contains('/'))
            .collect::<Vec<_>>();
        literals
            .chain(words)
            .filter(|w| !w.is_empty())
            .find_map(|w| self.guarded(&w, at, roots))
    }
}

/// Whether `name` is one of the words (`\w+` runs) of `text`.
fn has_word(text: &str, name: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|w| w == name)
}

fn binding_text(script: &str, start: usize) -> &str {
    let mut depth: i32 = 0;
    for (offset, c) in script[start..].char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '\n' if depth <= 0 => return &script[start..start + offset],
            _ => {}
        }
    }
    &script[start..]
}

fn resolved(
    command: &ParsedCommand<'_>,
    expression: &str,
    at: usize,
    roots: &[String],
    depth: usize,
) -> Option<PathBuf> {
    if let Some(hit) = command.guarded_text(expression, at, roots) {
        return Some(hit);
    }
    if depth > 2 {
        return None;
    }
    let script = command.text;
    let p = patterns();
    let mut bindings: Vec<String> = Vec::new();
    let names: std::collections::BTreeSet<String> = Regex::new(r"\b[A-Za-z_]\w*\b")
        .unwrap()
        .find_iter(expression)
        .map(|m| m.as_str().to_string())
        .collect();
    for name in names {
        let assign = Regex::new(&format!(r"(?m)^\s*{}\s*=\s*", regex::escape(&name))).unwrap();
        for m in assign.find_iter(script) {
            bindings.push(binding_text(script, m.end()).to_string());
        }
        for caps in p.for_loop.captures_iter(script) {
            let targets = &caps[1];
            if has_word(targets, &name) {
                bindings.push(binding_text(script, caps.get(0).unwrap().end()).to_string());
            }
        }
        for caps in p.def.captures_iter(script) {
            let function = caps[1].to_string();
            let params = &caps[2];
            if !has_word(params, &name) {
                continue;
            }
            let call = Regex::new(&format!(r"\b{}\(([^\n]*)", regex::escape(&function))).unwrap();
            for c in call.captures_iter(script) {
                let start = c.get(0).unwrap().start();
                if script[..start].ends_with("def ") {
                    continue;
                }
                bindings.push(c[1].to_string());
            }
        }
    }
    bindings
        .iter()
        .find_map(|bound| resolved(command, bound, at, roots, depth + 1))
}

/// Refuses a shell command that writes by hand into the project's guarded folders, or into the
/// guarded folders of any other repository it reaches into.
#[derive(Debug, Clone)]
pub struct ShellWriteCheck {
    pub project_dir: PathBuf,
    pub guarded_roots: Vec<String>,
}

impl ShellWriteCheck {
    pub fn for_project(project_dir: &Path) -> Self {
        Self {
            project_dir: project_dir.to_path_buf(),
            guarded_roots: read_edit_roots(project_dir),
        }
    }

    /// How the command writes into a guarded folder by hand and the folder it hits, or `None`.
    pub fn finding(&self, text: &str) -> Option<(String, PathBuf)> {
        let p = patterns();
        let lead = p.lead_cd.replace(text, "");
        if lead.starts_with("refactor.") {
            return None;
        }
        let command = ParsedCommand::new(text, &self.project_dir, &self.project_dir);
        let roots = &self.guarded_roots;

        if let Some(interp) = p.interpreter.captures(text) {
            let at = interp.get(0).unwrap().start();
            for pattern in &p.write_targets {
                for caps in pattern.captures_iter(text) {
                    if let Some(hit) = resolved(&command, &caps[1], at, roots, 0) {
                        return Some((format!("a {} script", &interp[1]), hit));
                    }
                }
            }
        }
        for caps in p.sed.captures_iter(&command.view) {
            let whole = caps.get(0).unwrap();
            if preceded_by_word_char(&command.view, whole.start()) {
                continue;
            }
            let args = caps.get(2).unwrap();
            let files = &command.bare[args.start()..args.end()];
            if let Some(hit) = files
                .split_whitespace()
                .find_map(|w| command.guarded(w, whole.start(), roots))
            {
                return Some((format!("{} in place", &caps[1]), hit));
            }
        }
        for caps in p.redirect.captures_iter(&command.view) {
            let whole = caps.get(0).unwrap();
            let before = command.view[..whole.start()].chars().next_back();
            if before.is_some_and(|c| c == '<' || c == '>' || c == '&' || c.is_ascii_digit()) {
                continue;
            }
            if let Some(hit) = command.guarded(&caps[1], whole.start(), roots) {
                return Some(("a shell redirect".into(), hit));
            }
        }
        for caps in p.tee.captures_iter(&command.view) {
            let whole = caps.get(0).unwrap();
            if let Some(hit) = command.guarded(&caps[1], whole.start(), roots) {
                return Some(("tee".into(), hit));
            }
        }
        for caps in p.copy.captures_iter(&command.view) {
            let whole = caps.get(0).unwrap();
            if preceded_by_word_char(&command.view, whole.start())
                || command.view[..whole.start()].ends_with("git ")
            {
                continue;
            }
            let words: Vec<&str> = caps[2]
                .split_whitespace()
                .filter(|w| !w.starts_with('-'))
                .collect();
            if words.len() < 2 {
                continue;
            }
            let Some(hit) = command.guarded(words[words.len() - 1], whole.start(), roots) else {
                continue;
            };
            let all_sources_inside = words[..words.len() - 1]
                .iter()
                .all(|w| command.guarded(w, whole.start(), roots).is_some());
            if !all_sources_inside {
                return Some((caps[1].to_string(), hit));
            }
        }
        None
    }

    pub fn check(&self, command: &str) -> GuardVerdict {
        match self.finding(command) {
            None => GuardVerdict::Allow,
            Some((how, folder)) => GuardVerdict::Block {
                rule: SHELL_WRITE_RULE.to_string(),
                reason: format!(
                    "This command writes into `{}/` with {how}, which skips the edit guardrails and \
                     the post-edit and Stop checks. Use `edit_file`/`write_file` for the change, or a \
                     `refactor.*` command through `refactor_tool` (refactor.edit, refactor.encap, \
                     refactor.decap, refactor.replace, refactor.rewrite, refactor.order).",
                    folder.display()
                ),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static REPOS: AtomicUsize = AtomicUsize::new(0);

    /// A folder of the test's own: tests run side by side and each deletes its folder at the end.
    fn scratch_repo() -> PathBuf {
        let number = REPOS.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "codebox_shell_writes_{}_{number}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::create_dir_all(dir.join("Tests")).unwrap();
        dir
    }

    #[test]
    fn blocks_hand_writes_into_guarded_folders_and_allows_reads() {
        let dir = scratch_repo();
        let check = ShellWriteCheck::for_project(&dir);
        assert_eq!(
            check.guarded_roots,
            vec!["Source".to_string(), "Tests".to_string()]
        );

        for blocked in [
            "sed -i 's/a/b/' Source/Engine.cpp",
            "echo 'int x;' > Source/Extra.h",
            "printf x >> Tests/Unit/A.cpp",
            "echo hi | tee Source/Log.cpp",
            "cp /tmp/a.cpp Source/b.cpp",
            "cd Source && sed -i 's/a/b/' Engine.cpp",
            "python3 -c \"open('Source/a.cpp', 'w').write('x')\"",
            "python3 - <<'EOF'\npath = 'Source/a.cpp'\nopen(path, 'w').write('x')\nEOF",
        ] {
            assert!(check.check(blocked).is_block(), "expected block: {blocked}");
        }

        for allowed in [
            "cat Source/Engine.cpp > /tmp/out.txt",
            "grep -n foo Source/Engine.cpp 2>/dev/null",
            "git mv Source/a.cpp Source/b.cpp",
            "cp Source/a.cpp Source/b.cpp",
            "sed -i 's/a/b;>Source/' /tmp/notes.txt",
            "python3 -c \"print(open('Source/a.cpp').read())\"",
            "refactor.edit Source/a.cpp",
            "cat <<EOF > /tmp/x\n> Source/fake\nEOF",
            "cmake --build cmake-build-debug 2>&1 | tail -5",
        ] {
            assert!(check.check(allowed).is_allow(), "expected allow: {allowed}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn edit_roots_come_from_refactor_toml() {
        let dir = scratch_repo();
        fs::create_dir_all(dir.join(".claude")).unwrap();
        fs::write(
            dir.join(".claude/refactor.toml"),
            "edit_roots   = [\"Lib\", \"Tests\"]\n[gates]\nrules_file = \"x\"\n",
        )
        .unwrap();
        let check = ShellWriteCheck::for_project(&dir);
        assert_eq!(
            check.guarded_roots,
            vec!["Lib".to_string(), "Tests".to_string()]
        );
        assert!(check.check("echo x > Source/a.cpp").is_allow());
        assert!(check.check("echo x > Lib/a.cpp").is_block());
        let _ = fs::remove_dir_all(&dir);
    }
}
