//! Phase 3 Native Rust C++ backend (`tree-sitter-cpp` + `rayon` + async `clangd` LSP).
//!
//! Replaces hot-path syntactic/structural scanners with native parallel `tree-sitter-cpp`
//! AST analysis:
//! - Parallel C++ parse-error verification (`native-parse-syntax`)
//! - Core syntactic design-rules (`native-design-rules`: ternaries, non-header comments, non-constexpr `inline`)
//! - Structural readability checks (`native-readability`: >80-line functions, reopened access specifiers)
//! - AST-backed enclosing symbol and declaring-scope resolution
//! - The isolated check of one header (`check_header_in_isolation`): whether it compiles, whether a program
//!   of two source files that include it links, and whether a boundary check holds, each reported apart
//! - Boundary cases of one header (`run_boundary_cases`): each a call and the value it must return, compiled
//!   against the header and run one by one, with what a failing call returned; and the header reduced to
//!   its declarations (`declarations_only`), which is what the writer of such cases is shown
//!
//! Note: Semantic Clang AST passes (`refactor.smell`, `refactor.encap`, `refactor.decap`)
//! and full `cmake`/`ctest` build verification are provided by `SubprocessCodeBoxBackend`.

use crate::{
    BackendError, GateCheckResult, GateReport, LanguageBackend, Result, ScopeRef, SymbolInfo,
    SymbolKind, ToolSpec, codebox_refactor_tool_catalog,
};
use async_trait::async_trait;
use codebox_guardrails::TouchedLinesMap;
use rayon::prelude::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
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
                        let tree = parser.parse(&src, None)?;
                        if syntax_ok(tree.root_node()) {
                            return Some(true);
                        }
                        // The check reads one file without its includes, so an attribute macro it cannot expand
                        // (`static LUAU_NORETURN void raise(...) LUAU_PRINTF_ATTR(2, 3);`) is a parse error.
                        // Such macros are blanked where an attribute goes, and the file passes only when the
                        // whole of it then parses.
                        let blanked = blank_attribute_macros(&src, tree.root_node())?;
                        parser
                            .parse(&blanked, None)
                            .map(|tree| syntax_ok(tree.root_node()))
                    })
                    .unwrap_or(false);
                (path.clone(), ok)
            })
            .collect()
    }
}

fn syntax_ok(root: Node<'_>) -> bool {
    if !root.has_error() {
        return true;
    }
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if node.is_error() {
            return false;
        }
        if node.is_missing() {
            if !is_empty_argument_default(node) {
                return false;
            }
            continue;
        }
        let mut cursor = node.walk();
        pending.extend(node.children(&mut cursor).filter(Node::has_error));
    }
    true
}

/// The source with each all-caps macro use that stands where an attribute goes replaced by spaces, or `None` when
/// there is none. A use is a name of three or more capitals, digits and underscores, with its argument list if it
/// has one, that either opens a declaration (at the start of a line or after a specifier such as `static`, and
/// followed by a word) or follows a parameter list (after `)` or `) const`, and followed by `;`, `{`, `=`, `,`,
/// `->`, a qualifier or another such macro). Newlines are kept, so line numbers do not move.
fn blank_attribute_macros(src: &str, root: Node<'_>) -> Option<String> {
    let mut leaves: Vec<Node<'_>> = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if node.child_count() == 0 {
            if node.kind() != "comment" && node.end_byte() > node.start_byte() {
                leaves.push(node);
            }
            continue;
        }
        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        pending.extend(children.into_iter().rev());
    }
    leaves.sort_by_key(Node::start_byte);
    let text = |index: usize| leaves.get(index).map(|leaf| node_text(*leaf, src));
    let is_macro = |index: usize| {
        let Some(name) = text(index) else {
            return false;
        };
        name.len() >= 3
            && name.starts_with(|c: char| c.is_ascii_uppercase())
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && !leaves[index]
                .parent()
                .is_some_and(|parent| parent.kind().starts_with("preproc"))
    };
    // The index after a macro's argument list, or after the name when it has none.
    let after_use = |index: usize| {
        if text(index + 1) != Some("(") {
            return Some(index + 1);
        }
        let mut depth = 0usize;
        for next in index + 1..leaves.len() {
            match text(next) {
                Some("(") => depth += 1,
                Some(")") => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(next + 1);
                    }
                }
                _ => {}
            }
        }
        None
    };
    let is_word = |index: usize| {
        text(index).is_some_and(|word| {
            word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    const OPENS_AFTER: &[&str] = &[
        "static",
        "inline",
        "extern",
        "virtual",
        "constexpr",
        "consteval",
        "explicit",
        "friend",
        "class",
        "struct",
        "union",
        "enum",
        ";",
        "{",
        "}",
    ];
    const ENDS_DECLARATOR: &[&str] = &[
        ";", "{", "=", ",", "->", "const", "override", "final", "noexcept",
    ];
    let mut blanked = src.as_bytes().to_vec();
    let mut changed = false;
    let mut index = 0;
    while index < leaves.len() {
        let Some(end) = is_macro(index).then(|| after_use(index)).flatten() else {
            index += 1;
            continue;
        };
        let line_start =
            index == 0 || leaves[index - 1].end_position().row < leaves[index].start_position().row;
        let opens = (line_start
            || text(index.wrapping_sub(1)).is_some_and(|prev| OPENS_AFTER.contains(&prev)))
            && is_word(end);
        let after_parameters = match text(index.wrapping_sub(1)) {
            Some(")") => true,
            Some("const" | "volatile") => text(index.wrapping_sub(2)) == Some(")"),
            _ => false,
        };
        let trails = after_parameters
            && (text(end).is_some_and(|next| ENDS_DECLARATOR.contains(&next)) || is_macro(end));
        if opens || trails {
            let from = leaves[index].start_byte();
            let to = leaves[end - 1].end_byte();
            for byte in &mut blanked[from..to] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
            changed = true;
        }
        index = end;
    }
    changed.then(|| String::from_utf8(blanked).ok()).flatten()
}

// tree-sitter-cpp 0.23.4 parses a parameter's "= {}" as a compound literal
// with a missing type. Check the exact role and both braces, including punctuation.
fn is_empty_argument_default(missing: Node<'_>) -> bool {
    let Some(literal) = missing.parent() else {
        return false;
    };
    let (Some(parameter), Some(value)) = (literal.parent(), literal.child_by_field_name("value"))
    else {
        return false;
    };
    let mut cursor = value.walk();
    missing.kind() == "type_identifier"
        && literal.kind() == "compound_literal_expression"
        && literal.child_by_field_name("type") == Some(missing)
        && parameter.kind() == "optional_parameter_declaration"
        && parameter.child_by_field_name("default_value") == Some(literal)
        && value.kind() == "initializer_list"
        && !value.has_error()
        && value
            .children(&mut cursor)
            .map(|part| part.kind())
            .filter(|kind| *kind != "comment")
            .eq(["{", "}"])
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
            "pointer_expression" if node_text(node, source).trim_start().starts_with('&') => node
                .child_by_field_name("argument")
                .filter(|arg| arg.kind() == "qualified_identifier"),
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

/// How one part of the isolated check of a header ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderResult {
    Passed,
    /// What the compiler, the linker or the run said.
    Failed(String),
    /// Why the part did not run.
    NotRun(String),
}

impl HeaderResult {
    pub fn passed(&self) -> bool {
        matches!(self, Self::Passed)
    }

    pub fn failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }

    /// The result in one line, for a report: `passed`, `failed: <why>` or `not run: <why>`.
    pub fn line(&self) -> String {
        match self {
            Self::Passed => "passed".to_string(),
            Self::Failed(why) => format!("failed: {}", why.trim()),
            Self::NotRun(why) => format!("not run: {}", why.trim()),
        }
    }
}

/// What the isolated check of a header found. The three parts are reported apart, because one says nothing
/// about the next: a header that compiles may not link, and one that links may still compute the wrong value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderCheck {
    /// Whether a source file that includes the header compiles.
    pub syntax: HeaderResult,
    /// Whether a program of two source files that both include the header links.
    pub linkage: HeaderResult,
    /// Whether the linkage fails only because two source files include the header: one source file that
    /// includes it links on its own. That is a definition every including file repeats.
    pub repeats_a_definition: bool,
    /// Whether the boundary check holds when it is compiled against the header and run.
    pub behavior: HeaderResult,
    /// Each project test that includes the header, by its path in the project, and whether it passes when
    /// it is built against the header in the scratch folder and run.
    pub tests: Vec<(String, HeaderResult)>,
}

impl HeaderCheck {
    fn not_run(why: &str) -> Self {
        let skipped = || HeaderResult::NotRun(why.to_string());
        Self {
            syntax: skipped(),
            linkage: skipped(),
            repeats_a_definition: false,
            behavior: skipped(),
            tests: Vec::new(),
        }
    }

    /// The results as a report carries them, one per line: syntax, linkage, the boundary check's behavior,
    /// and one line of behavior for each project test.
    pub fn report(&self) -> String {
        let tests: String = self
            .tests
            .iter()
            .map(|(name, result)| format!("\nbehavior (project test `{name}`): {}", result.line()))
            .collect();
        format!(
            "syntax: {}\nlinkage: {}\nbehavior: {}{tests}",
            self.syntax.line(),
            self.linkage.line(),
            self.behavior.line()
        )
    }

    /// Whether an executable check ran and failed: the boundary check or a project test.
    pub fn behavior_failed(&self) -> bool {
        self.behavior.failed() || self.tests.iter().any(|(_, result)| result.failed())
    }
}

/// A test source file of the project that includes the header under check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectTest {
    /// The test's path from the project's folder.
    pub rel: PathBuf,
    /// The test's text.
    pub source: String,
}

/// One header to check on its own.
#[derive(Debug, Clone, Copy)]
pub struct HeaderProbe<'a> {
    /// The header's file name, which the source files include it by.
    pub name: &'a str,
    /// The header's text.
    pub source: &'a str,
    /// Where the header's own includes are looked for: its folder and the project's.
    pub include_dirs: &'a [PathBuf],
    /// The functions both source files take the address of (`referable_functions`), so each is emitted
    /// and has to be defined.
    pub references: &'a [String],
    /// A C++ expression that is true when the header behaves, run with the undefined-behaviour checks on.
    pub boundary: Option<&'a str>,
    /// The header's path from the project's folder, which a project test's own includes are resolved against.
    pub rel: &'a Path,
    /// The project's tests that include the header (`project_tests_of`), each built on its own against the
    /// header in the scratch folder and run.
    pub tests: &'a [ProjectTest],
}

/// How long the boundary check may run.
const BOUNDARY_RUN_LIMIT: Duration = Duration::from_secs(5);

/// How long one project test may run.
const PROJECT_TEST_RUN_LIMIT: Duration = Duration::from_secs(20);

/// The most project tests one check runs, and the most files and folder levels the search for them reads.
const PROJECT_TESTS: usize = 3;
const PROJECT_TEST_FILES: usize = 2000;
const PROJECT_TEST_DEPTH: usize = 5;

/// How much of a compiler's, a linker's or a run's output a result keeps.
const HEADER_OUTPUT_BYTES: usize = 1500;

static HEADER_CHECKS: AtomicUsize = AtomicUsize::new(0);

/// The C++ compiler the isolated check runs: `CXX` when it is set, else `c++`.
fn cxx_compiler() -> String {
    std::env::var("CXX")
        .ok()
        .filter(|named| !named.trim().is_empty())
        .unwrap_or_else(|| "c++".to_string())
}

/// The start of `text`, cut at a character.
fn output_start(text: &str) -> String {
    let mut end = text.len().min(HEADER_OUTPUT_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].trim().to_string()
}

/// Runs `command` until it ends or `limit` passes, and returns whether it succeeded and the start of what
/// it wrote. Its output is read as it comes, so a long one never stalls it.
fn run_limited(command: &mut Command, limit: Duration) -> std::io::Result<(bool, String)> {
    fn read(pipe: Option<impl std::io::Read + Send + 'static>) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    }

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if started.elapsed() >= limit {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    match status {
        Some(status) => Ok((
            status.success(),
            output_start(&format!(
                "{}{}",
                String::from_utf8_lossy(&out),
                String::from_utf8_lossy(&err)
            )),
        )),
        None => Ok((
            false,
            format!(
                "it was still running after {} seconds and was stopped",
                limit.as_secs()
            ),
        )),
    }
}

/// The qualified names of the free functions `source` defines that a source file can take the address of
/// by name alone: not a template, not a member, not an operator, and with no overload in `source`.
pub fn referable_functions(source: &str) -> Result<Vec<String>> {
    let names = free_functions(source, false)?;
    let defined_once =
        |name: &String| names.iter().filter(|other| *other == name).count() == 1 && name != "main";
    Ok(names
        .iter()
        .filter(|name| defined_once(name))
        .cloned()
        .collect())
}

/// The qualified names of the free functions `source` declares or defines, each once: the functions a
/// source file that includes it may still call.
pub fn declared_functions(source: &str) -> Result<Vec<String>> {
    let mut names = free_functions(source, true)?;
    names.sort();
    names.dedup();
    Ok(names)
}

/// The qualified name of each free function `source` defines, and with `declarations` of each it only
/// declares, in the order they stand: not a template, not a member, not an operator.
fn free_functions(source: &str, declarations: bool) -> Result<Vec<String>> {
    /// The name a declaration declares as a function, under any pointer or reference declarators.
    fn declared_name(node: Node<'_>, src: &str) -> Option<String> {
        let mut declarator = node.child_by_field_name("declarator")?;
        while declarator.kind() != "function_declarator" {
            declarator = declarator.child_by_field_name("declarator")?;
        }
        declarator
            .child_by_field_name("declarator")
            .map(|name| node_text(name, src).trim().to_string())
    }

    fn collect(
        node: Node<'_>,
        src: &str,
        scope: &[String],
        declarations: bool,
        names: &mut Vec<String>,
    ) {
        let plain = |name: &String| {
            !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            match child.kind() {
                "function_definition" => {
                    if let Some(name) = extract_function_name(child, src).filter(plain) {
                        names.push(
                            scope
                                .iter()
                                .cloned()
                                .chain([name])
                                .collect::<Vec<_>>()
                                .join("::"),
                        );
                    }
                }
                "declaration" if declarations => {
                    if let Some(name) = declared_name(child, src).filter(plain) {
                        names.push(
                            scope
                                .iter()
                                .cloned()
                                .chain([name])
                                .collect::<Vec<_>>()
                                .join("::"),
                        );
                    }
                }
                "namespace_definition" => {
                    let mut inner = scope.to_vec();
                    inner.extend(
                        child
                            .child_by_field_name("name")
                            .map(|name| node_text(name, src).trim().to_string()),
                    );
                    if let Some(body) = child.child_by_field_name("body") {
                        collect(body, src, &inner, declarations, names);
                    }
                }
                "linkage_specification" | "declaration_list" => {
                    collect(child, src, scope, declarations, names)
                }
                kind if kind.starts_with("preproc_") => {
                    collect(child, src, scope, declarations, names)
                }
                _ => {}
            }
        }
    }

    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp returned None".into()))?;
    let mut names = Vec::new();
    collect(tree.root_node(), source, &[], declarations, &mut names);
    Ok(names)
}

/// The project's tests that include `header` (its path from `project`): C++ source files whose name or
/// folder says test or check and that include a file of the header's name, the first few by path. A build
/// folder, a hidden folder and a dependency folder are not read.
pub fn project_tests_of(project: &Path, header: &Path) -> Vec<ProjectTest> {
    fn walk(dir: &Path, depth: usize, seen: &mut usize, found: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        entries.sort();
        for path in entries {
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if path.is_dir() {
                let skipped = name.starts_with('.')
                    || name.starts_with("build")
                    || name.starts_with("cmake-build")
                    || matches!(
                        name.as_str(),
                        "target"
                            | "node_modules"
                            | "dependencies"
                            | "third_party"
                            | "external"
                            | "vendor"
                    );
                if depth < PROJECT_TEST_DEPTH && !skipped {
                    walk(&path, depth + 1, seen, found);
                }
            } else if *seen < PROJECT_TEST_FILES {
                *seen += 1;
                if matches!(
                    path.extension().and_then(|suffix| suffix.to_str()),
                    Some("cpp" | "cc" | "cxx")
                ) {
                    found.push(path);
                }
            }
        }
    }

    let Some(name) = header
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
    else {
        return Vec::new();
    };
    let says_test = |part: &str| {
        ["test", "check", "spec"]
            .iter()
            .any(|word| part.to_lowercase().contains(word))
    };
    let includes = |text: &str| {
        text.lines()
            .map(str::trim_start)
            .any(|line| line.starts_with("#include") && line.contains(&name))
    };
    let (mut seen, mut sources) = (0, Vec::new());
    walk(project, 0, &mut seen, &mut sources);
    let mut tests = Vec::new();
    for path in sources {
        let Ok(rel) = path.strip_prefix(project) else {
            continue;
        };
        if !rel
            .components()
            .any(|part| says_test(&part.as_os_str().to_string_lossy()))
        {
            continue;
        }
        if let Ok(source) = fs::read_to_string(&path)
            && includes(&source)
        {
            tests.push(ProjectTest {
                rel: rel.to_path_buf(),
                source,
            });
            if tests.len() == PROJECT_TESTS {
                break;
            }
        }
    }
    tests
}

/// Checks one header on its own, in a scratch folder: two source files include it and take the address of
/// each of `probe.references`, each is compiled, the two are linked into one program, the boundary check,
/// when one is given, is compiled against the header and run, and each of `probe.tests` is built on its own
/// against the header and run. A part that cannot run says why; with no C++ compiler nothing runs.
pub fn check_header_in_isolation(probe: &HeaderProbe<'_>) -> HeaderCheck {
    let number = HEADER_CHECKS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "codebox-header-check-{}-{number}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    let checked = fs::create_dir_all(&dir)
        .map_err(|error| error.to_string())
        .and_then(|()| check_header_in(&dir, probe));
    let _ = fs::remove_dir_all(&dir);
    checked.unwrap_or_else(|why| HeaderCheck::not_run(&why))
}

/// `check_header_in_isolation` in the scratch folder `dir`. An error is why nothing could run.
fn check_header_in(
    dir: &Path,
    probe: &HeaderProbe<'_>,
) -> std::result::Result<HeaderCheck, String> {
    let written =
        |error: std::io::Error| format!("the scratch folder could not be written: {error}");
    // `used` keeps each reference in the object file: clang drops an unused internal constant even unoptimised,
    // and the link would then pass without the referenced function being defined anywhere.
    let references: String = probe.references.iter().enumerate().map(|(index, name)| format!("[[maybe_unused]] [[gnu::used]] static const auto codebox_reference_{index} = &{name};\n")).collect();
    let including = format!("#include \"{}\"\n{references}", probe.name);
    fs::write(dir.join(probe.name), probe.source).map_err(written)?;
    fs::write(dir.join("codebox_first.cpp"), &including).map_err(written)?;
    fs::write(
        dir.join("codebox_second.cpp"),
        format!("{including}int main() {{\n    return 0;\n}}\n"),
    )
    .map_err(written)?;

    let compiler = cxx_compiler();
    let run = |arguments: &[&str], limit: Duration| {
        let mut command = Command::new(&compiler);
        command.current_dir(dir).args(arguments);
        for include in probe.include_dirs {
            command.arg("-I").arg(include);
        }
        run_limited(&mut command, limit)
            .map_err(|error| format!("the C++ compiler `{compiler}` could not be run: {error}"))
    };
    let build_limit = Duration::from_secs(120);

    let mut check = HeaderCheck::not_run("the header did not compile");
    for (source, object) in [
        ("codebox_first.cpp", "codebox_first.o"),
        ("codebox_second.cpp", "codebox_second.o"),
    ] {
        let (compiled, said) = run(&["-c", source, "-o", object], build_limit)?;
        if !compiled {
            check.syntax = HeaderResult::Failed(said);
            return Ok(check);
        }
    }
    check.syntax = HeaderResult::Passed;

    let (linked, said) = run(
        &["codebox_first.o", "codebox_second.o", "-o", "codebox_both"],
        build_limit,
    )?;
    check.linkage = if linked {
        HeaderResult::Passed
    } else {
        HeaderResult::Failed(said)
    };
    if !linked {
        check.repeats_a_definition =
            run(&["codebox_second.o", "-o", "codebox_one"], build_limit)?.0;
    }

    check.behavior = match probe
        .boundary
        .map(str::trim)
        .filter(|expression| !expression.is_empty())
    {
        None => HeaderResult::NotRun("no boundary check was given".to_string()),
        Some(expression) => {
            let standard = "#include <climits>\n#include <cmath>\n#include <cstddef>\n#include <cstdint>\n#include <limits>\n#include <string>\n#include <vector>\n";
            let source = format!(
                "{standard}#include \"{}\"\nint main() {{\n    return ({expression}) ? 0 : 1;\n}}\n",
                probe.name
            );
            fs::write(dir.join("codebox_boundary.cpp"), source).map_err(written)?;
            let checked = run(
                &[
                    "-fsanitize=undefined",
                    "-fno-sanitize-recover=all",
                    "codebox_boundary.cpp",
                    "-o",
                    "codebox_boundary",
                ],
                build_limit,
            )?;
            // A compiler without the undefined-behaviour runtime still builds the check without it.
            let (built, said) = if checked.0 {
                checked
            } else {
                run(
                    &["codebox_boundary.cpp", "-o", "codebox_boundary"],
                    build_limit,
                )?
            };
            if !built {
                HeaderResult::NotRun(format!(
                    "the boundary check `{expression}` did not compile: {said}"
                ))
            } else {
                let ran = run_limited(
                    Command::new(dir.join("codebox_boundary")).current_dir(dir),
                    BOUNDARY_RUN_LIMIT,
                )
                .map_err(|error| format!("the boundary check could not be run: {error}"))?;
                match ran {
                    (true, _) => HeaderResult::Passed,
                    (false, said) if said.is_empty() => {
                        HeaderResult::Failed(format!("`{expression}` is false"))
                    }
                    (false, said) => {
                        HeaderResult::Failed(format!("`{expression}` did not hold: {said}"))
                    }
                }
            }
        }
    };

    // Each project test is built from a copy of itself beside a copy of the header, at their own paths
    // under one scratch folder, so the test's include finds the header under check before the project's.
    let tree = dir.join("codebox_project");
    for (index, test) in probe.tests.iter().enumerate() {
        let shown = test.rel.display().to_string();
        let (header, source) = (tree.join(probe.rel), tree.join(&test.rel));
        for (path, text) in [(&header, probe.source), (&source, test.source.as_str())] {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder).map_err(written)?;
            }
            fs::write(path, text).map_err(written)?;
        }
        let folders: Vec<String> = [Some(tree.as_path()), header.parent(), source.parent()]
            .into_iter()
            .flatten()
            .map(|folder| folder.display().to_string())
            .collect();
        let binary = format!("codebox_test_{index}");
        let mut arguments: Vec<&str> = Vec::new();
        for folder in &folders {
            arguments.extend(["-I", folder.as_str()]);
        }
        let named = source.display().to_string();
        arguments.extend([named.as_str(), "-o", binary.as_str()]);
        let (built, said) = run(&arguments, build_limit)?;
        let result = if !built {
            HeaderResult::NotRun(format!(
                "it did not build on its own against the header: {said}"
            ))
        } else {
            match run_limited(
                Command::new(dir.join(&binary)).current_dir(dir),
                PROJECT_TEST_RUN_LIMIT,
            )
            .map_err(|error| format!("the project test could not be run: {error}"))?
            {
                (true, _) => HeaderResult::Passed,
                (false, said) if said.is_empty() => {
                    HeaderResult::Failed("it exited with a failure and wrote nothing".to_string())
                }
                (false, said) => HeaderResult::Failed(said),
            }
        };
        check.tests.push((shown, result));
    }
    Ok(check)
}

/// One boundary case of a header: a call of one of its functions and the value the call must return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundaryCase {
    /// A C++ expression that calls a function of the header.
    pub call: String,
    /// A C++ expression for the value the call must return.
    pub expected: String,
}

/// How one boundary case ended when it was compiled against the header and run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaseResult {
    /// The call returned the expected value.
    Held,
    /// The call returned another value: that value, as C++ would write it.
    Differs(String),
    /// The call did not return: what the run said, such as the undefined behaviour it stopped at.
    Faulted(String),
    /// Why the case did not run, such as a call that does not compile.
    NotRun(String),
}

/// The most address space one boundary case may use, in KiB: a call on the largest value of a type may ask
/// for memory without end, and the case ends at this limit instead of taking the machine's.
const CASE_MEMORY_KIB: u64 = 1024 * 1024;

/// How the run of a case that returned another value starts what it writes.
const CASE_RETURNED: &str = "codebox-returned:";

/// The exit code of a case whose call returned another value than the expected one.
const CASE_DIFFERS: i32 = 3;

/// What every program of boundary cases starts with: the standard headers a case may name, and how the
/// value a call returned is written out.
const CASES_PRELUDE: &str = r#"#include <climits>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <string>
#include <type_traits>
#include <vector>

namespace codebox_cases {
template <class T, class = void>
struct shown {
    static std::string of(const T&) { return "a value this check cannot write out"; }
};
template <class T>
struct shown<T, std::enable_if_t<std::is_arithmetic<T>::value>> {
    static std::string of(const T& value) {
        if constexpr (std::is_same<T, bool>::value) {
            return value ? "true" : "false";
        } else if constexpr (std::is_floating_point<T>::value) {
            char text[64];
            std::snprintf(text, sizeof text, "%.17Lg", static_cast<long double>(value));
            return text;
        } else if constexpr (std::is_same<T, char>::value) {
            return value >= 32 && value < 127 ? std::string("'") + value + "'" : "char(" + std::to_string(static_cast<int>(value)) + ")";
        } else {
            return std::to_string(value);
        }
    }
};
template <>
struct shown<std::string, void> {
    static std::string of(const std::string& value) { return "\"" + value + "\""; }
};
template <>
struct shown<const char*, void> {
    static std::string of(const char* const& value) { return value ? "\"" + std::string(value) + "\"" : "nullptr"; }
};
template <class T>
struct shown<std::vector<T>, void> {
    static std::string of(const std::vector<T>& values) {
        std::string text = "{";
        for (std::size_t index = 0; index < values.size(); ++index) {
            const T value = values[index];
            text += (index ? ", " : "") + shown<T>::of(value);
        }
        return text + "}";
    }
};
template <class T>
bool same(const T& got, const T& want) { return got == want; }
inline bool same(const char* got, const char* want) { return got && want ? std::strcmp(got, want) == 0 : got == want; }
}
"#;

/// The program that runs the cases `which` of `cases` against the header `name`: each case is one function
/// that compares what its call returns with its expected value, and `main` runs the one its first argument
/// numbers.
fn cases_program(name: &str, cases: &[BoundaryCase], which: &[usize]) -> String {
    let mut program = format!("{CASES_PRELUDE}#include \"{name}\"\n\n");
    for &index in which {
        let case = &cases[index];
        program.push_str(&format!(
            "static int codebox_case_{index}() {{\n    auto got = ({});\n    const decltype(got) want = {};\n    if (codebox_cases::same(got, want)) {{\n        return 0;\n    }}\n    std::printf(\"{CASE_RETURNED}%s\", codebox_cases::shown<decltype(got)>::of(got).c_str());\n    return {CASE_DIFFERS};\n}}\n\n",
            case.call, case.expected
        ));
    }
    program.push_str(
        "int main(int argc, char** argv) {\n    switch (argc > 1 ? std::atoi(argv[1]) : -1) {\n",
    );
    for &index in which {
        program.push_str(&format!(
            "    case {index}:\n        return codebox_case_{index}();\n"
        ));
    }
    program.push_str("    default:\n        return 2;\n    }\n}\n");
    program
}

/// The header `source` with the body of each function it defines replaced by `;`, so it states what its
/// functions take and return, with the comments beside them, and not how any of them works.
pub fn declarations_only(source: &str) -> Result<String> {
    fn bodies(node: Node<'_>, cuts: &mut Vec<(usize, usize)>) {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            let body = child
                .child_by_field_name("body")
                .filter(|body| matches!(body.kind(), "compound_statement" | "try_statement"));
            match (child.kind(), child.child_by_field_name("declarator"), body) {
                ("function_definition", Some(declarator), Some(_)) => {
                    cuts.push((declarator.end_byte(), child.end_byte()))
                }
                _ => bodies(child, cuts),
            }
        }
    }

    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp returned None".into()))?;
    let mut cuts = Vec::new();
    bodies(tree.root_node(), &mut cuts);
    let mut stated = source.to_string();
    for (start, end) in cuts.into_iter().rev() {
        stated.replace_range(start..end, ";");
    }
    Ok(stated)
}

/// Runs each of `cases` against the header `source`, named `name`, in a scratch folder: the cases are
/// compiled into one program beside the header, with the undefined-behaviour checks on where the compiler
/// has them, and the program is run once for each case, so a case that stops the program says nothing of
/// the next. When the program does not compile, each case is compiled on its own and one that does not
/// compile is not run. A case runs for at most five seconds in at most `CASE_MEMORY_KIB` of address space.
/// The results are in the order of `cases`.
pub fn run_boundary_cases(
    name: &str,
    source: &str,
    include_dirs: &[PathBuf],
    cases: &[BoundaryCase],
) -> Vec<CaseResult> {
    let number = HEADER_CHECKS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "codebox-boundary-cases-{}-{number}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    let ran = fs::create_dir_all(&dir)
        .map_err(|error| format!("the scratch folder could not be written: {error}"))
        .and_then(|()| run_boundary_cases_in(&dir, name, source, include_dirs, cases));
    let _ = fs::remove_dir_all(&dir);
    ran.unwrap_or_else(|why| {
        cases
            .iter()
            .map(|_| CaseResult::NotRun(why.clone()))
            .collect()
    })
}

/// `run_boundary_cases` in the scratch folder `dir`. An error is why no case could run.
fn run_boundary_cases_in(
    dir: &Path,
    name: &str,
    source: &str,
    include_dirs: &[PathBuf],
    cases: &[BoundaryCase],
) -> std::result::Result<Vec<CaseResult>, String> {
    let written =
        |error: std::io::Error| format!("the scratch folder could not be written: {error}");
    fs::write(dir.join(name), source).map_err(written)?;
    let compiler = cxx_compiler();

    // Builds the program of the cases `which` as `binary`: with the undefined-behaviour checks, else without
    // them for a compiler that lacks their runtime, else as C++20 for a header that needs it.
    let build = |which: &[usize], binary: &str| -> std::result::Result<(bool, String), String> {
        let program = format!("{binary}.cpp");
        fs::write(dir.join(&program), cases_program(name, cases, which)).map_err(written)?;
        let mut last = String::new();
        for flags in [
            &[
                "-std=c++17",
                "-fsanitize=undefined",
                "-fno-sanitize-recover=all",
            ][..],
            &["-std=c++17"][..],
            &["-std=c++20"][..],
        ] {
            let mut command = Command::new(&compiler);
            command
                .current_dir(dir)
                .args(flags)
                .args([program.as_str(), "-o", binary]);
            for include in include_dirs {
                command.arg("-I").arg(include);
            }
            let (built, said) =
                run_limited(&mut command, Duration::from_secs(120)).map_err(|error| {
                    format!("the C++ compiler `{compiler}` could not be run: {error}")
                })?;
            if built {
                return Ok((true, String::new()));
            }
            last = said;
        }
        Ok((false, last))
    };
    let run = |binary: &str, index: usize| -> std::result::Result<CaseResult, String> {
        let bounded = format!("ulimit -v {CASE_MEMORY_KIB} 2>/dev/null; exec \"$0\" \"$1\"");
        let mut command = Command::new("sh");
        command
            .current_dir(dir)
            .args(["-c", bounded.as_str()])
            .arg(dir.join(binary))
            .arg(index.to_string());
        let (held, said) = run_limited(&mut command, BOUNDARY_RUN_LIMIT)
            .map_err(|error| format!("the case could not be run: {error}"))?;
        Ok(match (held, said.strip_prefix(CASE_RETURNED)) {
            (true, _) => CaseResult::Held,
            (false, Some(returned)) => CaseResult::Differs(returned.to_string()),
            (false, None) if said.is_empty() => {
                CaseResult::Faulted("it exited with a failure and wrote nothing".to_string())
            }
            (false, None) => CaseResult::Faulted(said),
        })
    };

    let all: Vec<usize> = (0..cases.len()).collect();
    if all.is_empty() {
        return Ok(Vec::new());
    }
    if build(&all, "codebox_cases")?.0 {
        return all
            .iter()
            .map(|&index| run("codebox_cases", index))
            .collect();
    }
    let mut results = Vec::new();
    for &index in &all {
        let binary = format!("codebox_case_{index}");
        results.push(match build(&[index], &binary)? {
            (true, _) => run(&binary, index)?,
            (false, said) => CaseResult::NotRun(format!("it did not compile: {said}")),
        });
    }
    Ok(results)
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
                    Some(format!(
                        "[SYNTAX] tree-sitter-cpp parse error in {}",
                        rel.display()
                    ))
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

    const CLAMP: &str = "#ifndef CLAMP_H\n#define CLAMP_H\n\ninline int clamp(int value, int low, int high) {\n    if (value < low) {\n        return low;\n    }\n    if (value > high) {\n        return high;\n    }\n    return value;\n}\n\n#endif\n";

    fn checked(source: &str, references: &[String], boundary: Option<&str>) -> HeaderCheck {
        let check = check_header_in_isolation(&HeaderProbe {
            name: "clamp.h",
            source,
            include_dirs: &[],
            references,
            boundary,
            rel: Path::new("clamp.h"),
            tests: &[],
        });
        assert!(
            !matches!(check.syntax, HeaderResult::NotRun(_)),
            "these tests need a C++ compiler (`CXX`, or `c++` on the path): {check:?}"
        );
        check
    }

    #[test]
    fn a_header_whose_function_lost_inline_compiles_and_does_not_link_in_two_source_files() {
        let names = referable_functions(CLAMP).unwrap();
        assert_eq!(names, vec!["clamp".to_string()]);

        let kept = checked(CLAMP, &names, None);
        assert_eq!(
            (
                kept.syntax.clone(),
                kept.linkage.clone(),
                kept.repeats_a_definition
            ),
            (HeaderResult::Passed, HeaderResult::Passed, false),
            "{kept:?}"
        );
        assert_eq!(
            kept.behavior,
            HeaderResult::NotRun("no boundary check was given".to_string())
        );

        let dropped = checked(
            &CLAMP.replace("inline int clamp", "int clamp"),
            &names,
            None,
        );
        assert!(
            dropped.syntax.passed() && dropped.linkage.failed() && dropped.repeats_a_definition,
            "each source file compiles and the two do not link: {dropped:?}"
        );
        assert!(
            dropped
                .report()
                .contains("syntax: passed\nlinkage: failed: "),
            "{}",
            dropped.report()
        );

        let broken = checked(
            &CLAMP.replace("return value;", "return value"),
            &names,
            None,
        );
        assert!(
            broken.syntax.failed() && !broken.repeats_a_definition,
            "{broken:?}"
        );
        assert_eq!(
            broken.linkage,
            HeaderResult::NotRun("the header did not compile".to_string())
        );
    }

    #[test]
    fn a_header_that_only_declares_a_referenced_function_fails_to_link_without_repeating_a_definition()
     {
        let declared = "#ifndef CLAMP_H\n#define CLAMP_H\n\nint clamp(int value, int low, int high);\n\n#endif\n";
        let check = checked(declared, &["clamp".to_string()], None);
        assert!(
            check.syntax.passed() && check.linkage.failed() && !check.repeats_a_definition,
            "one source file does not link either: {check:?}"
        );
    }

    #[test]
    fn a_wrong_implementation_links_and_only_its_boundary_check_fails() {
        let names = vec!["clamp".to_string()];
        let wrong = CLAMP.replace("return high;", "return low;");
        let boundary = Some("clamp(9, 0, 5) == 5");

        let right = checked(CLAMP, &names, boundary);
        assert_eq!(
            (right.syntax, right.linkage, right.behavior),
            (
                HeaderResult::Passed,
                HeaderResult::Passed,
                HeaderResult::Passed
            )
        );
        let linked = checked(&wrong, &names, boundary);
        assert_eq!(
            (linked.syntax.clone(), linked.linkage.clone()),
            (HeaderResult::Passed, HeaderResult::Passed),
            "linking does not see the wrong value: {linked:?}"
        );
        assert_eq!(
            linked.behavior,
            HeaderResult::Failed("`clamp(9, 0, 5) == 5` is false".to_string())
        );

        let unbuilt = checked(CLAMP, &names, Some("clamp(9, 0) == 5"));
        assert!(
            matches!(&unbuilt.behavior, HeaderResult::NotRun(why) if why.contains("did not compile")),
            "a check that does not compile says nothing about the header: {unbuilt:?}"
        );
        assert!(unbuilt.linkage.passed());
    }

    #[test]
    fn a_project_test_that_includes_the_header_is_found_and_run_against_the_header_under_check() {
        let project =
            std::env::temp_dir().join(format!("codebox-project-tests-{}", std::process::id()));
        let _ = fs::remove_dir_all(&project);
        fs::create_dir_all(project.join("Source")).unwrap();
        fs::create_dir_all(project.join("tests")).unwrap();
        fs::create_dir_all(project.join("build/tests")).unwrap();
        fs::write(project.join("Source/clamp.h"), CLAMP).unwrap();
        let test = "#include \"../Source/clamp.h\"\nint main() {\n    return clamp(9, 0, 5) == 5 ? 0 : 1;\n}\n";
        fs::write(project.join("tests/clamp_test.cpp"), test).unwrap();
        fs::write(
            project.join("tests/other_test.cpp"),
            "#include \"other.h\"\nint main() { return 0; }\n",
        )
        .unwrap();
        fs::write(project.join("build/tests/clamp_test.cpp"), test).unwrap();
        fs::write(
            project.join("Source/uses_clamp.cpp"),
            "#include \"clamp.h\"\n",
        )
        .unwrap();

        let rel = Path::new("Source/clamp.h");
        let tests = project_tests_of(&project, rel);
        assert_eq!(
            tests
                .iter()
                .map(|test| test.rel.clone())
                .collect::<Vec<_>>(),
            vec![PathBuf::from("tests/clamp_test.cpp")],
            "a test is a source file named or filed as one that includes the header, outside build folders"
        );

        let run = |source: &str| {
            check_header_in_isolation(&HeaderProbe {
                name: "clamp.h",
                source,
                include_dirs: &[],
                references: &[],
                boundary: None,
                rel,
                tests: &tests,
            })
        };
        let right = run(CLAMP);
        assert_eq!(
            right.tests,
            vec![("tests/clamp_test.cpp".to_string(), HeaderResult::Passed)]
        );
        // The header on disk is right; the one under check is wrong, and the test is built against that one.
        let wrong = run(&CLAMP.replace("return high;", "return low;"));
        assert!(
            wrong.linkage.passed() && wrong.tests[0].1.failed() && wrong.behavior_failed(),
            "{wrong:?}"
        );
        assert!(
            wrong
                .report()
                .contains("behavior (project test `tests/clamp_test.cpp`): failed"),
            "{}",
            wrong.report()
        );
        let _ = fs::remove_dir_all(&project);
    }

    #[test]
    fn a_function_a_header_only_declares_is_still_one_it_declares() {
        let source = "int stated(int);\nnamespace n {\nint *made();\ninline int here() { return 1; }\n}\nint value = 3;\nstruct S { int member(); };\n";
        assert_eq!(
            declared_functions(source).unwrap(),
            vec![
                "n::here".to_string(),
                "n::made".to_string(),
                "stated".to_string()
            ]
        );
        assert_eq!(
            referable_functions(source).unwrap(),
            vec!["n::here".to_string()]
        );
    }

    #[test]
    fn a_boundary_check_that_overflows_a_signed_integer_fails_where_the_compiler_checks_it() {
        let midpoint = "#ifndef MID_H\n#define MID_H\n\ninline int middle(int low, int high) {\n    return (low + high) / 2;\n}\n\n#endif\n";
        let probe = |source: &str| {
            check_header_in_isolation(&HeaderProbe {
                name: "mid.h",
                source,
                include_dirs: &[],
                references: &[],
                boundary: Some("middle(2147483646, 2147483646) == 2147483646"),
                rel: Path::new("mid.h"),
                tests: &[],
            })
        };
        let overflowing = probe(midpoint);
        assert!(
            overflowing.linkage.passed() && overflowing.behavior.failed(),
            "the sum overflows: {overflowing:?}"
        );
        let safe = probe(&midpoint.replace("(low + high) / 2", "low + (high - low) / 2"));
        assert_eq!(safe.behavior, HeaderResult::Passed, "{safe:?}");
    }

    fn case(call: &str, expected: &str) -> BoundaryCase {
        BoundaryCase {
            call: call.to_string(),
            expected: expected.to_string(),
        }
    }

    #[test]
    fn each_boundary_case_is_run_on_its_own_and_says_what_the_call_returned() {
        let midpoint = "#pragma once\n\ninline int middle(int low, int high) {\n    return (low + high) / 2;\n}\n";
        let cases = [
            case("middle(2, 4)", "3"),
            case("middle(-3, 0)", "-2"),
            case("middle(INT_MAX, INT_MAX)", "INT_MAX"),
            case("middle(1, 2, 3)", "2"),
            case("middle(0, 0)", "0"),
        ];
        let results = run_boundary_cases("mid.h", midpoint, &[], &cases);
        assert!(
            !matches!(results[0], CaseResult::NotRun(_)),
            "these tests need a C++ compiler (`CXX`, or `c++` on the path): {results:?}"
        );
        assert_eq!(results[0], CaseResult::Held);
        assert_eq!(
            results[1],
            CaseResult::Differs("-1".to_string()),
            "the wrong value is written out"
        );
        assert!(
            matches!(&results[2], CaseResult::Faulted(said) if said.contains("overflow")),
            "the sum overflows where the compiler checks it: {results:?}"
        );
        assert!(
            matches!(&results[3], CaseResult::NotRun(why) if why.contains("did not compile")),
            "a case that does not compile is not run: {results:?}"
        );
        assert_eq!(
            results[4],
            CaseResult::Held,
            "a case after one that stopped, and after one that does not compile, still runs"
        );

        let fixed = midpoint.replace("return (low + high) / 2;", "const long long sum = static_cast<long long>(low) + high;\n    return static_cast<int>(sum >= 0 ? sum / 2 : -((-sum + 1) / 2));");
        let after = run_boundary_cases("mid.h", &fixed, &[], &cases[..3]);
        assert_eq!(
            after,
            vec![CaseResult::Held, CaseResult::Held, CaseResult::Held],
            "the reference holds for all three"
        );
    }

    #[test]
    fn a_boundary_case_compares_text_lists_and_floating_point_within_a_tolerance() {
        let header = "#pragma once\n#include <string>\n#include <vector>\n\ninline std::string twice(const std::string& text) {\n    return text + text;\n}\n\ninline std::vector<int> upto(int count) {\n    std::vector<int> values;\n    for (int value = 0; value < count; ++value) {\n        values.push_back(value);\n    }\n    return values;\n}\n\ninline double mean(double a, double b) {\n    return (a + b) / 2;\n}\n\ninline const char* name() {\n    return \"mid\";\n}\n";
        let cases = [
            case("twice(\"ab\")", "\"abab\""),
            case("twice(\"\")", "\"x\""),
            case("upto(3)", "{0, 1, 2}"),
            case("upto(2)", "std::vector<int>{0, 2}"),
            case("std::abs(mean(1, 2) - 1.5) < 1e-9", "true"),
            case("name()", "\"mid\""),
        ];
        let results = run_boundary_cases("text.h", header, &[], &cases);
        assert!(
            !matches!(results[0], CaseResult::NotRun(_)),
            "these tests need a C++ compiler (`CXX`, or `c++` on the path): {results:?}"
        );
        assert_eq!(
            results,
            vec![
                CaseResult::Held,
                CaseResult::Differs("\"\"".to_string()),
                CaseResult::Held,
                CaseResult::Differs("{0, 1}".to_string()),
                CaseResult::Held,
                CaseResult::Held
            ]
        );
    }

    #[test]
    fn a_boundary_case_that_asks_for_memory_without_end_or_never_returns_is_stopped() {
        let header = "#pragma once\n#include <string>\n\ninline std::string pad(long long count) {\n    return std::string(static_cast<std::size_t>(count), ' ');\n}\n\ninline int spin(int value) {\n    volatile int stay = value;\n    while (stay != 0) {\n    }\n    return value;\n}\n";
        let results = run_boundary_cases(
            "pad.h",
            header,
            &[],
            &[case("pad(3).size()", "3"), case("spin(1)", "1")],
        );
        assert!(
            !matches!(results[0], CaseResult::NotRun(_)),
            "these tests need a C++ compiler (`CXX`, or `c++` on the path): {results:?}"
        );
        assert_eq!(results[0], CaseResult::Held);
        assert!(
            matches!(&results[1], CaseResult::Faulted(said) if said.contains("still running")),
            "{results:?}"
        );
        if cfg!(target_os = "linux") {
            let huge = run_boundary_cases(
                "pad.h",
                header,
                &[],
                &[case("pad(8LL * 1024 * 1024 * 1024).size()", "0")],
            );
            assert!(
                matches!(&huge[0], CaseResult::Faulted(_)),
                "eight GiB is past the case's address space: {huge:?}"
            );
        }
    }

    #[test]
    fn a_header_reduced_to_its_declarations_keeps_signatures_and_comments_and_no_body() {
        let source = "#pragma once\n\n// Mean of two ints, rounded toward negative infinity.\ninline int midpoint_floor(int a, int b) {\n    return (a + b) / 2;\n}\n\nnamespace audio {\nstruct Meter {\n    Meter() : peak_(0) {}\n    int peak() const noexcept { return peak_; }\n    Meter(const Meter&) = default;\n    int peak_;\n};\ntemplate <typename T> T same(T value) { return value; }\nint declared(int a);\n}\n";
        let stated = declarations_only(source).unwrap();
        assert_eq!(
            stated,
            "#pragma once\n\n// Mean of two ints, rounded toward negative infinity.\ninline int midpoint_floor(int a, int b);\n\nnamespace audio {\nstruct Meter {\n    Meter();\n    int peak() const noexcept;\n    Meter(const Meter&) = default;\n    int peak_;\n};\ntemplate <typename T> T same(T value);\nint declared(int a);\n}\n"
        );
    }

    #[test]
    fn only_free_functions_defined_once_can_be_referenced_by_name() {
        let source = "#ifndef X_H\n#define X_H\nnamespace audio {\ninline int gain(int a) { return a; }\nnamespace detail { inline int half(int a) { return a / 2; } }\n}\ninline int twice(int a) { return a * 2; }\ninline int twice(long a) { return 2; }\ntemplate <typename T> T same(T a) { return a; }\nstruct Meter { int peak() const { return 1; } };\ninline int Meter_read(const Meter& meter) { return meter.peak(); }\nint declared(int a);\n#endif\n";
        assert_eq!(
            referable_functions(source).unwrap(),
            vec![
                "audio::gain".to_string(),
                "audio::detail::half".to_string(),
                "Meter_read".to_string()
            ]
        );
    }

    #[test]
    fn empty_default_arguments_do_not_hide_other_parse_errors() {
        let dir = std::env::temp_dir().join(format!(
            "codebox_empty_default_{}_{}",
            std::process::id(),
            HEADER_CHECKS.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let backend = NativeCxxBackend::new(&dir);
        let header = dir.join("options.hpp");
        for (declaration, valid) in [
            (
                "using Text = int; struct File { bool open(Text, Text path = {}); };",
                true,
            ),
            ("void save(int x = { /* zero */ }, int y = {});", true),
            ("void save(int x = int{});", true),
            ("void save(int x = {}); int y = ;", false),
            ("void save(int x = {}); void broken(", false),
            ("void save(int x = {}, int y = );", false),
            ("void save(int x = {,});", false),
            ("void save(int x = {);", false),
            ("void save(int x = {} + 1);", false),
        ] {
            fs::write(&header, declaration).unwrap();
            let parsed = backend.parse_files_parallel(std::slice::from_ref(&header));
            assert_eq!(parsed[0].1, valid, "{declaration}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// Luau's Compiler.h line 89 (SequenceTree e637b7e) read without the header that defines its macros, and
    /// other libraries' attribute macros; an error near a macro, a malformed declaration and a misplaced constant
    /// still fail.
    #[test]
    fn attribute_macros_the_check_cannot_expand_do_not_fail_valid_syntax() {
        let dir = std::env::temp_dir().join(format!(
            "codebox_attribute_macros_{}_{}",
            std::process::id(),
            HEADER_CHECKS.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let backend = NativeCxxBackend::new(&dir);
        let header = dir.join("compiler.hpp");
        let luau = "class CompileError : public std::exception {\npublic:\n    static LUAU_NORETURN void raise(const Location& location, const char* format, ...) LUAU_PRINTF_ATTR(2, 3);\n};\n";
        for (source, valid) in [
            (luau.to_string(), true),
            (format!("{luau}int invalidSetting = ;\n"), false),
            (format!("{luau}void x(;\n"), false),
            (
                luau.replace("const char* format, ...)", "const char* format, ..."),
                false,
            ),
            (
                luau.replace(
                    "static LUAU_NORETURN void",
                    "static LUAU_NORETURN void void",
                ),
                false,
            ),
            (
                "LUAU_NORETURN void fail();\nFORCEINLINE int fast() { return 1; }\n".to_string(),
                true,
            ),
            (
                "void log(const char* f, ...) JUCE_PRINTF(1, 2);\nint size() const_MISSING;\n"
                    .to_string(),
                false,
            ),
            (
                "void log(const char* f, ...) JUCE_PRINTF(1, 2) JUCE_NODISCARD;\n".to_string(),
                true,
            ),
            (
                "struct Meter { int peak() const NOEXCEPT_MACRO override; };\n".to_string(),
                true,
            ),
            ("int x = 3 STRAY_MACRO;\n".to_string(), false),
            (
                "void f() { call(a) TRAILING_MACRO; }\nvoid g() { int y = ; }\n".to_string(),
                false,
            ),
            (
                "int f() { return MAX_SIZE; }\nint g() { return MAX_SIZE +; }\n".to_string(),
                false,
            ),
            (
                "// LUAU_NORETURN void broken(\nvoid fine();\n".to_string(),
                true,
            ),
        ] {
            fs::write(&header, &source).unwrap();
            let parsed = backend.parse_files_parallel(std::slice::from_ref(&header));
            assert_eq!(parsed[0].1, valid, "{source}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn verify_build_and_gates_reports_syntax_errors_via_parallel_parse() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_cxx_syntax_{stamp}"));
        fs::create_dir_all(dir.join("Source")).unwrap();
        fs::write(
            dir.join("Source/Broken.cpp"),
            "void broken( { int x = ; }\n",
        )
        .unwrap();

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
