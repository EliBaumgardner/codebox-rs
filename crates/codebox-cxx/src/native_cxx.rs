//! Phase 3 Native Rust C++ backend (`tree-sitter-cpp` + `rayon` + async `clangd` LSP).
//!
//! Replaces hot-path Python/bash/awk scanners with native parallel AST analysis while
//! preserving 1-for-1 behavioral parity with `CodeBox`'s design-rules and readability gates.

use crate::{
    codebox_refactor_tool_catalog, BackendError, GateCheckResult, GateReport, LanguageBackend,
    Result, ScopeRef, SymbolInfo, SymbolKind, ToolSpec,
};
use async_trait::async_trait;
use codebox_guardrails::TouchedLinesMap;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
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

fn new_cpp_parser() -> Result<Parser> {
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
        if child.kind() == "function_declarator" || child.kind() == "pointer_declarator" || child.kind() == "reference_declarator" {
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

pub fn find_enclosing_cxx_symbol(source: &str, file: &Path, line: usize) -> Result<Option<SymbolInfo>> {
    let mut parser = new_cpp_parser()?;
    let tree = parser
        .parse(source, None)
        .ok_or_else(|| BackendError::Parse("tree-sitter-cpp returned None".into()))?;

    let target_row = line.saturating_sub(1);
    let mut best: Option<SymbolInfo> = None;

    fn walk(node: Node<'_>, src: &str, file: &Path, target_row: usize, best: &mut Option<SymbolInfo>) {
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

/// Native Rust AST + line scanner implementing core CodeBox design-rules and readability checks.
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

    let is_touched = |line: usize| -> bool {
        touched_filter.is_none_or(|set| set.contains(&line))
    };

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
                        let name = extract_function_name(node, src).unwrap_or_else(|| "<fn>".into());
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
        let files = self.collect_cxx_files(&self.project_dir);
        let sym = symbol.to_string();
        let root = self.project_dir.clone();

        let matches: Vec<ScopeRef> = files
            .par_iter()
            .flat_map(|path| {
                let mut found = Vec::new();
                if let Ok(src) = fs::read_to_string(path) {
                    for (idx, line) in src.lines().enumerate() {
                        if line.contains(&sym)
                            && (line.contains('(') || line.contains("class ") || line.contains("struct "))
                        {
                            let rel = path.strip_prefix(&root).unwrap_or(path).to_path_buf();
                            found.push(ScopeRef {
                                scope_name: line.trim().to_string(),
                                file: rel,
                                line: idx + 1,
                            });
                        }
                    }
                }
                found
            })
            .collect();

        Ok(matches)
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
            passed: design_ok && read_ok,
            checks: vec![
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
}
