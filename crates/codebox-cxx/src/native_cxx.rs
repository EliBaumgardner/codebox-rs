//! Phase 3 Native Rust C++ backend (`tree-sitter-cpp` + `rayon` + async `clangd` LSP).
//!
//! Replaces hot-path syntactic/structural scanners with native parallel `tree-sitter-cpp`
//! AST analysis:
//! - Parallel C++ parse-error verification (`native-parse-syntax`)
//! - Core syntactic design-rules (`native-design-rules`: ternaries, non-header comments, non-constexpr `inline`)
//! - Structural readability checks (`native-readability`: >80-line functions, reopened access specifiers)
//! - AST-backed enclosing symbol and declaring-scope resolution
//!
//! Note: Semantic Clang AST passes (`refactor.smell`, `refactor.encap`, `refactor.decap`)
//! and full `cmake`/`ctest` build verification are provided by `SubprocessCodeBoxBackend`.

use crate::{
    codebox_refactor_tool_catalog, BackendError, GateCheckResult, GateReport, LanguageBackend,
    Result, ScopeRef, SymbolInfo, SymbolKind, ToolSpec,
};
use async_trait::async_trait;
use codebox_guardrails::TouchedLinesMap;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use tree_sitter::{Node, Parser};

#[derive(Debug, Clone)]
pub struct NativeCxxConfig {
    pub max_function_lines: usize,
    pub gated_roots: Vec<String>,
}

impl Default for NativeCxxConfig {
    fn default() -> Self {
        Self {
            max_function_lines: 80,
            gated_roots: vec!["Source".into(), "Tests".into()],
        }
    }
}

#[derive(Debug, Clone)]
pub struct NativeCxxBackend {
    pub project_dir: PathBuf,
    pub config: NativeCxxConfig,
}

impl NativeCxxBackend {
    pub fn new(project_dir: impl Into<PathBuf>) -> Self {
        Self {
            project_dir: project_dir.into(),
            config: NativeCxxConfig::default(),
        }
    }

    fn collect_cxx_files(&self, root: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut stack = Vec::new();
        for sub in &self.config.gated_roots {
            let p = root.join(sub);
            if p.exists() {
                stack.push(p);
            }
        }
        if stack.is_empty() && root.exists() {
            stack.push(root.to_path_buf());
        }
        while let Some(dir) = stack.pop() {
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if matches!(
                        path.extension().and_then(|e| e.to_str()),
                        Some("cpp" | "cc" | "cxx" | "h" | "hpp")
                    ) {
                        out.push(path);
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// Every call site of `bare_name` across the project's C++ files, read in parallel. When
    /// `pending` names a file and the text an edit is about to give it, that file is read from the
    /// text instead of disk, so a guard sees the project as the edit would leave it.
    pub fn call_sites(&self, bare_name: &str, pending: Option<(&Path, &str)>) -> Vec<ScopeRef> {
        let root = self.project_dir.clone();
        let pending_full = pending.map(|(path, text)| {
            let full = if path.is_absolute() {
                path.to_path_buf()
            } else {
                root.join(path)
            };
            (full, text)
        });
        let mut files = self.collect_cxx_files(&root);
        if let Some((full, _)) = &pending_full
            && !files.contains(full)
        {
            files.push(full.clone());
        }
        files
            .par_iter()
            .flat_map(|path| {
                let text = match &pending_full {
                    Some((full, text)) if full == path => text.to_string(),
                    _ => fs::read_to_string(path).unwrap_or_default(),
                };
                let rel = path.strip_prefix(&root).unwrap_or(path);
                find_call_sites_in_source(&text, rel, bare_name).unwrap_or_default()
            })
            .collect()
    }

    /// Every declaration or definition of `symbol` across the project's C++ files.
    pub fn declarations_of(&self, symbol: &str) -> Vec<ScopeRef> {
        let root = self.project_dir.clone();
        self.collect_cxx_files(&root)
            .par_iter()
            .flat_map(|path| {
                let Ok(src) = fs::read_to_string(path) else {
                    return Vec::new();
                };
                let rel = path.strip_prefix(&root).unwrap_or(path);
                find_scopes_declaring_in_source(&src, rel, symbol).unwrap_or_default()
            })
            .collect()
    }

    /// Parallel `tree-sitter-cpp` parse check across all project C++ files using `rayon`.
    pub fn parse_files_parallel(&self, files: &[PathBuf]) -> Vec<(PathBuf, bool)> {
        files
            .par_iter()
            .map(|path| {
                let ok = fs::read_to_string(path)
                    .ok()
                    .and_then(|src| {
                        let mut parser = Parser::new();
                        parser
                            .set_language(&tree_sitter_cpp::LANGUAGE.into())
                            .ok()?;
                        parser
                            .parse(&src, None)
                            .map(|tree| !tree.root_node().has_error())
                    })
                    .unwrap_or(false);
                (path.clone(), ok)
            })
            .collect()
    }
}

pub(crate) fn new_cpp_parser() -> Result<Parser> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_cpp::LANGUAGE.into())
        .map_err(|e| BackendError::Parse(format!("failed to load tree-sitter-cpp: {e}")))?;
    Ok(parser)
}

fn node_text<'a>(node: Node<'_>, src: &'a str) -> &'a str {
    node.utf8_text(src.as_bytes()).unwrap_or("")
}

fn extract_function_name(node: Node<'_>, src: &str) -> Option<String> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "function_declarator"
            || child.kind() == "pointer_declarator"
            || child.kind() == "reference_declarator"
        {
            if let Some(decl) = child.child_by_field_name("declarator") {
                let txt = node_text(decl, src).trim();
                if !txt.is_empty() {
                    return Some(txt.to_string());
                }
            }
            if let Some(nested) = extract_function_name(child, src) {
                return Some(nested);
            }
        }
    }
    None
}

fn name_matches_symbol(candidate: &str, symbol: &str) -> bool {
    let c = candidate.trim();
    let s = symbol.trim();
    if c == s {
        return true;
    }
    c.rsplit("::").next().is_some_and(|bare| bare == s)
}

/// AST-backed scope lookup using `tree-sitter-cpp` (ignores comments, string literals,
/// and partial identifier substrings).
pub fn find_scopes_declaring_in_source(
    source: &str,
    rel_file: &Path,
    symbol: &str,
) -> Result<Vec<ScopeRef>> {
    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp returned None".into()))?;

    let mut matches = Vec::new();
    let mut seen_lines = HashSet::new();

    fn walk(
        node: Node<'_>,
        src: &str,
        rel_file: &Path,
        symbol: &str,
        out: &mut Vec<ScopeRef>,
        seen_lines: &mut HashSet<usize>,
    ) {
        let line = node.start_position().row + 1;
        match node.kind() {
            "class_specifier" | "struct_specifier" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = node_text(name_node, src).trim();
                    if name_matches_symbol(name, symbol) && seen_lines.insert(line) {
                        out.push(ScopeRef {
                            scope_name: source_line(src, line - 1).trim().to_string(),
                            file: rel_file.to_path_buf(),
                            line,
                        });
                    }
                }
            }
            "function_definition" | "declaration" | "field_declaration" => {
                if let Some(qname) = extract_function_name(node, src)
                    && name_matches_symbol(&qname, symbol)
                    && seen_lines.insert(line)
                {
                    out.push(ScopeRef {
                        scope_name: source_line(src, line - 1).trim().to_string(),
                        file: rel_file.to_path_buf(),
                        line,
                    });
                }
            }
            _ => {}
        }

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            walk(child, src, rel_file, symbol, out, seen_lines);
        }
    }

    walk(
        tree.root_node(),
        source,
        rel_file,
        symbol,
        &mut matches,
        &mut seen_lines,
    );
    Ok(matches)
}

/// The last name of a callee expression: `f`, `obj.f`, `ptr->f`, `A::f`, `f<T>` and `A::f<T>`
/// all name `f`.
fn callee_last_name<'a>(node: Node<'_>, src: &'a str) -> Option<&'a str> {
    match node.kind() {
        "identifier" | "field_identifier" | "destructor_name" | "operator_name" => {
            Some(node_text(node, src).trim())
        }
        "field_expression" => callee_last_name(node.child_by_field_name("field")?, src),
        "qualified_identifier" | "template_function" | "template_method" => {
            callee_last_name(node.child_by_field_name("name")?, src)
        }
        _ => None,
    }
}

/// Qualified names of every function `source` defines with a body (`Node::rebalance`, `main`).
pub fn defined_function_names(source: &str) -> Result<BTreeSet<String>> {
    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp returned None".into()))?;
    let mut names = BTreeSet::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        if node.kind() == "function_definition"
            && let Some(name) = extract_function_name(node, source)
        {
            names.insert(name);
        }
        let mut cursor = node.walk();
        stack.extend(node.children(&mut cursor));
    }
    Ok(names)
}

/// Every place `source` calls a function whose last name is `bare_name`, or takes its address
/// (`&Owner::name`), from the syntax tree: a comment, a string literal or a longer identifier
/// that contains the name is not a use.
pub fn find_call_sites_in_source(
    source: &str,
    rel_file: &Path,
    bare_name: &str,
) -> Result<Vec<ScopeRef>> {
    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp returned None".into()))?;
    let mut sites = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(node) = stack.pop() {
        let target = match node.kind() {
            "call_expression" => node.child_by_field_name("function"),
            "pointer_expression" if node_text(node, source).trim_start().starts_with('&') => {
                node.child_by_field_name("argument")
                    .filter(|arg| arg.kind() == "qualified_identifier")
            }
            _ => None,
        };
        if let Some(callee) = target
            && callee_last_name(callee, source) == Some(bare_name)
        {
            let line = node.start_position().row + 1;
            sites.push(ScopeRef {
                scope_name: source_line(source, line - 1).trim().to_string(),
                file: rel_file.to_path_buf(),
                line,
            });
        }
        let mut cursor = node.walk();
        stack.extend(node.children(&mut cursor));
    }
    sites.sort_by_key(|s| s.line);
    Ok(sites)
}

pub fn find_enclosing_cxx_symbol(
    source: &str,
    file: &Path,
    line: usize,
) -> Result<Option<SymbolInfo>> {
    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp returned None".into()))?;

    let target_row = line.saturating_sub(1);
    let mut best: Option<SymbolInfo> = None;

    fn walk(
        node: Node<'_>,
        src: &str,
        file: &Path,
        target_row: usize,
        best: &mut Option<SymbolInfo>,
    ) {
        let start_row = node.start_position().row;
        let end_row = node.end_position().row;
        if target_row < start_row || target_row > end_row {
            return;
        }

        match node.kind() {
            "function_definition" => {
                if let Some(qname) = extract_function_name(node, src) {
                    let short = qname.rsplit("::").next().unwrap_or(&qname).to_string();
                    let kind = if qname.contains("::") {
                        SymbolKind::Method
                    } else {
                        SymbolKind::Function
                    };
                    let header_line = source_line(src, start_row);
                    *best = Some(SymbolInfo {
                        name: short,
                        qualified_name: qname,
                        kind,
                        file: file.to_path_buf(),
                        start_line: start_row + 1,
                        end_line: Some(end_row + 1),
                        is_virtual: header_line.contains("virtual "),
                    });
                }
            }
            "class_specifier" | "struct_specifier" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = node_text(name_node, src).trim().to_string();
                    if !name.is_empty() && best.is_none() {
                        *best = Some(SymbolInfo {
                            name: name.clone(),
                            qualified_name: name,
                            kind: if node.kind() == "class_specifier" {
                                SymbolKind::Class
                            } else {
                                SymbolKind::Struct
                            },
                            file: file.to_path_buf(),
                            start_line: start_row + 1,
                            end_line: Some(end_row + 1),
                            is_virtual: false,
                        });
                    }
                }
            }
            _ => {}
        }

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            walk(child, src, file, target_row, best);
        }
    }

    walk(tree.root_node(), source, file, target_row, &mut best);
    Ok(best)
}

fn source_line(src: &str, row: usize) -> &str {
    src.lines().nth(row).unwrap_or("")
}

/// Native Rust AST + line scanner implementing core syntactic CodeBox design-rules
/// and readability checks.
pub fn scan_cxx_design_and_readability(
    file: &Path,
    source: &str,
    touched_filter: Option<&HashSet<usize>>,
    max_function_lines: usize,
) -> Result<(Vec<String>, Vec<String>)> {
    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp parse failed".into()))?;

    let mut design_violations = Vec::new();
    let mut readability_findings = Vec::new();

    let is_touched = |line: usize| -> bool { touched_filter.is_none_or(|set| set.contains(&line)) };

    fn walk_ast(
        node: Node<'_>,
        file: &Path,
        src: &str,
        is_touched: &dyn Fn(usize) -> bool,
        max_fn: usize,
        design: &mut Vec<String>,
        readability: &mut Vec<String>,
    ) {
        let start_line = node.start_position().row + 1;
        let end_line = node.end_position().row + 1;

        match node.kind() {
            "conditional_expression" if is_touched(start_line) => {
                design.push(format!(
                    "[VIOLATION] Never use ternary operators: {}:{start_line}",
                    file.display()
                ));
            }
            "comment" if start_line > 5 && is_touched(start_line) => {
                let txt = node_text(node, src).trim();
                if !txt.starts_with("// Created by") && !txt.starts_with("//===") {
                    design.push(format!(
                        "[VIOLATION] This project uses no code comments: {}:{start_line}",
                        file.display()
                    ));
                }
            }
            "function_definition" => {
                let len = end_line.saturating_sub(start_line) + 1;
                let any_line_touched = (start_line..=end_line).any(is_touched);
                if any_line_touched {
                    let first_line = source_line(src, start_line - 1);
                    if first_line.contains("inline ") && !first_line.contains("constexpr") {
                        design.push(format!(
                            "[VIOLATION] Never use inline functions: {}:{start_line}",
                            file.display()
                        ));
                    }
                    if len > max_fn {
                        let name =
                            extract_function_name(node, src).unwrap_or_else(|| "<fn>".into());
                        readability.push(format!(
                            "[READABILITY] {}:{start_line} `{name}` is {len} lines (limit {max_fn})",
                            file.display()
                        ));
                    }
                }
            }
            "field_declaration_list" => {
                let mut seen: HashMap<&str, usize> = HashMap::new();
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    if child.kind() == "access_specifier" {
                        let spec = node_text(child, src).trim().trim_end_matches(':').trim();
                        let line = child.start_position().row + 1;
                        if seen.contains_key(spec) && is_touched(line) {
                            readability.push(format!(
                                "[READABILITY] {}:{line} reopens `{spec}:` section",
                                file.display()
                            ));
                        } else {
                            seen.insert(spec, line);
                        }
                    }
                }
            }
            _ => {}
        }

        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            walk_ast(child, file, src, is_touched, max_fn, design, readability);
        }
    }

    walk_ast(
        tree.root_node(),
        file,
        source,
        &is_touched,
        max_function_lines,
        &mut design_violations,
        &mut readability_findings,
    );

    Ok((design_violations, readability_findings))
}

#[async_trait]
impl LanguageBackend for NativeCxxBackend {
    async fn enclosing_symbol(&self, file: &Path, line: usize) -> Result<Option<SymbolInfo>> {
        let full = if file.is_absolute() {
            file.to_path_buf()
        } else {
            self.project_dir.join(file)
        };
        let src = tokio::fs::read_to_string(&full).await?;
        find_enclosing_cxx_symbol(&src, file, line)
    }

    async fn scopes_declaring(&self, symbol: &str) -> Result<Vec<ScopeRef>> {
        Ok(self.declarations_of(symbol))
    }

    async fn verify_build_and_gates(
        &self,
        project_dir: &Path,
        touched_lines: &TouchedLinesMap,
    ) -> Result<GateReport> {
        let targets: Vec<(PathBuf, Option<HashSet<usize>>)> = if touched_lines.is_empty() {
            self.collect_cxx_files(project_dir)
                .into_iter()
                .map(|p| (p, None))
                .collect()
        } else {
            touched_lines
                .iter()
                .map(|(rel, lines)| {
                    let full = if rel.is_absolute() {
                        rel.clone()
                    } else {
                        project_dir.join(rel)
                    };
                    (full, Some(lines.iter().copied().collect()))
                })
                .collect()
        };

        let target_paths: Vec<PathBuf> = targets.iter().map(|(p, _)| p.clone()).collect();
        let parse_failures: Vec<String> = self
            .parse_files_parallel(&target_paths)
            .into_iter()
            .filter_map(|(path, ok)| {
                if ok {
                    None
                } else {
                    let rel = path.strip_prefix(project_dir).unwrap_or(&path);
                    Some(format!("[SYNTAX] tree-sitter-cpp parse error in {}", rel.display()))
                }
            })
            .collect();
        let parse_ok = parse_failures.is_empty();

        let max_fn = self.config.max_function_lines;
        let results: Vec<(Vec<String>, Vec<String>)> = targets
            .par_iter()
            .filter_map(|(path, filter)| {
                let src = fs::read_to_string(path).ok()?;
                let display_path = path.strip_prefix(project_dir).unwrap_or(path);
                scan_cxx_design_and_readability(display_path, &src, filter.as_ref(), max_fn).ok()
            })
            .collect();

        let mut design_all = Vec::new();
        let mut read_all = Vec::new();
        for (d, r) in results {
            design_all.extend(d);
            read_all.extend(r);
        }

        let design_ok = design_all.is_empty();
        let read_ok = read_all.is_empty();

        Ok(GateReport {
            passed: parse_ok && design_ok && read_ok,
            checks: vec![
                GateCheckResult {
                    name: "native-parse-syntax".into(),
                    passed: parse_ok,
                    exit_code: if parse_ok { 0 } else { 1 },
                    stdout: parse_failures.join("\n"),
                    stderr: String::new(),
                },
                GateCheckResult {
                    name: "native-design-rules".into(),
                    passed: design_ok,
                    exit_code: if design_ok { 0 } else { 1 },
                    stdout: design_all.join("\n"),
                    stderr: String::new(),
                },
                GateCheckResult {
                    name: "native-readability".into(),
                    passed: read_ok,
                    exit_code: if read_ok { 0 } else { 1 },
                    stdout: read_all.join("\n"),
                    stderr: String::new(),
                },
            ],
        })
    }

    fn refactor_tools(&self) -> Vec<ToolSpec> {
        codebox_refactor_tool_catalog()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn native_cxx_finds_enclosing_method_and_detects_design_violations() {
        let src = r#"
class AudioEngine {
public:
    void process();
private:
    int gain = 1;
public:
    void reset();
};

inline void AudioEngine::process() {
    int x = gain > 0 ? 1 : 0;
    // forbidden comment
}
"#;
        let sym = find_enclosing_cxx_symbol(src, Path::new("Source/AudioEngine.cpp"), 12)
            .unwrap()
            .unwrap();
        assert_eq!(sym.qualified_name, "AudioEngine::process");
        assert_eq!(sym.kind, SymbolKind::Method);

        let (design, readability) =
            scan_cxx_design_and_readability(Path::new("Source/AudioEngine.cpp"), src, None, 80)
                .unwrap();
        assert!(design.iter().any(|v| v.contains("inline")));
        assert!(design.iter().any(|v| v.contains("ternary")));
        assert!(design.iter().any(|v| v.contains("comments")));
        assert!(readability.iter().any(|r| r.contains("reopens `public:`")));
    }

    #[test]
    fn ast_scopes_declaring_ignores_comments_strings_and_substrings() {
        let src = r#"
// process() mentioned in comment
const char* label = "void process()";
class AudioEngine {
public:
    void process();
    void processHelper();
};
void AudioEngine::process() {}
"#;
        let hits =
            find_scopes_declaring_in_source(src, Path::new("Source/AudioEngine.cpp"), "process")
                .unwrap();
        assert_eq!(hits.len(), 2, "expected only decl + def, got {hits:?}");
        assert!(hits.iter().all(|h| !h.scope_name.contains("comment")));
        assert!(hits.iter().all(|h| !h.scope_name.contains("label")));
        assert!(hits.iter().all(|h| !h.scope_name.contains("processHelper")));
    }

    #[test]
    fn call_sites_come_from_the_syntax_tree_not_text() {
        let src = r#"
void Engine::run() {
    process(1);
    voice.process(2);
    ptr->process(3);
    Mixer::process(4);
    auto cb = &Mixer::process;
    // process(5) in a comment
    const char* s = "process(6)";
    preprocess(7);
    processAll(8);
}
"#;
        let sites = find_call_sites_in_source(src, Path::new("Source/E.cpp"), "process").unwrap();
        let lines: Vec<usize> = sites.iter().map(|s| s.line).collect();
        assert_eq!(lines, vec![3, 4, 5, 6, 7]);

        let defined = defined_function_names(
            "void Engine::run() {}\nint helper(int a) { return a; }\nvoid Engine::stop();\n",
        )
        .unwrap();
        assert_eq!(
            defined.into_iter().collect::<Vec<_>>(),
            vec!["Engine::run".to_string(), "helper".to_string()]
        );
    }

    #[tokio::test]
    async fn verify_build_and_gates_reports_syntax_errors_via_parallel_parse() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_cxx_syntax_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::write(dir.join("Source/Broken.cpp"), "void broken( { int x = ; }\n").unwrap();

        let backend = NativeCxxBackend::new(&dir);
        let report = backend
            .verify_build_and_gates(&dir, &TouchedLinesMap::new())
            .await
            .unwrap();
        assert!(!report.passed);
        let parse_check = report
            .checks
            .iter()
            .find(|c| c.name == "native-parse-syntax")
            .expect("native-parse-syntax check missing");
        assert!(!parse_check.passed);
        assert!(parse_check.stdout.contains("Broken.cpp"));

        let _ = fs::remove_dir_all(&dir);
    }
}
