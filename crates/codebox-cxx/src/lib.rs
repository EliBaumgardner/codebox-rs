//! Layer 3 pluggable `LanguageBackend` implementations for `codebox-rs`.

use async_trait::async_trait;
use codebox_guardrails::{TouchedLinesMap, write_touched_lines_file};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;
use tokio::process::Command;

pub const CODEBOX_PROJECT_DIR_ENV: &str = "CODEBOX_PROJECT_DIR";

#[derive(Debug, Error)]
pub enum BackendError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("guardrail temp file error: {0}")]
    Guardrail(#[from] codebox_guardrails::GuardrailError),
    #[error("command `{command}` failed (status {status:?}): {stderr}")]
    CommandFailed {
        command: String,
        status: Option<i32>,
        stderr: String,
    },
    #[error("parse error: {0}")]
    Parse(String),
}

pub type Result<T> = std::result::Result<T, BackendError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymbolKind {
    Function,
    Method,
    Class,
    Struct,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolInfo {
    pub name: String,
    pub qualified_name: String,
    pub kind: SymbolKind,
    pub file: PathBuf,
    pub start_line: usize,
    pub end_line: Option<usize>,
    pub is_virtual: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeRef {
    pub scope_name: String,
    pub file: PathBuf,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateCheckResult {
    pub name: String,
    pub passed: bool,
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateReport {
    pub passed: bool,
    pub checks: Vec<GateCheckResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub cli_binary: String,
    pub description: String,
    pub read_only: bool,
}

#[async_trait]
pub trait LanguageBackend: Send + Sync {
    async fn enclosing_symbol(&self, file: &Path, line: usize) -> Result<Option<SymbolInfo>>;
    async fn scopes_declaring(&self, symbol: &str) -> Result<Vec<ScopeRef>>;
    async fn verify_build_and_gates(
        &self,
        project_dir: &Path,
        touched_lines: &TouchedLinesMap,
    ) -> Result<GateReport>;
    fn refactor_tools(&self) -> Vec<ToolSpec>;
}

/// Exact 21 `refactor.*` CLIs registered in `CodeBox/pyproject.toml`.
pub fn codebox_refactor_tool_catalog() -> Vec<ToolSpec> {
    let entries: &[(&str, &str, bool)] = &[
        (
            "refactor.init",
            "Initialize .claude/refactor.toml from CMake build trees",
            false,
        ),
        (
            "refactor.encap",
            "Extract a statement block into a new helper method",
            false,
        ),
        (
            "refactor.decap",
            "Inline a single-caller helper back into its caller",
            false,
        ),
        (
            "refactor.replace",
            "AST-verified symbol or expression replacement",
            false,
        ),
        ("refactor.rewrite", "Structural C++ AST rewrite", false),
        ("refactor.edit", "Apply verified batch source edits", false),
        (
            "refactor.undo",
            "Undo the most recent refactor.* edit",
            false,
        ),
        (
            "refactor.smell",
            "Detect wrappers, accessors, and raw pointers via Clang AST",
            true,
        ),
        (
            "refactor.tidy",
            "Run clang-tidy design checks with porcelain output",
            true,
        ),
        (
            "refactor.find",
            "Locate declarations and definitions across the index",
            true,
        ),
        ("refactor.refs", "List semantic references via clangd", true),
        (
            "refactor.callers",
            "List all callers of a symbol via clangd",
            true,
        ),
        (
            "refactor.reach",
            "Trace call-graph reachability from a symbol",
            true,
        ),
        (
            "refactor.show",
            "Display symbol definition with line context",
            true,
        ),
        (
            "refactor.turn",
            "Summarize files and symbols touched in the current turn",
            true,
        ),
        (
            "refactor.help",
            "Display refactor.* command reference",
            true,
        ),
        (
            "refactor.const_exper",
            "Analyze constexpr eligibility",
            true,
        ),
        (
            "refactor.constexpr",
            "Promote eligible functions/values to constexpr",
            false,
        ),
        (
            "refactor.order",
            "Reorder .cpp definitions to match header declaration order",
            false,
        ),
        (
            "refactor.units",
            "Audit translation-unit cohesion and class ownership",
            true,
        ),
        (
            "refactor.grouping",
            "Audit and fix statement grouping inside functions",
            false,
        ),
    ];

    entries
        .iter()
        .map(|(bin, desc, ro)| ToolSpec {
            name: bin.replace('.', "_"),
            cli_binary: (*bin).to_string(),
            description: (*desc).to_string(),
            read_only: *ro,
        })
        .collect()
}

/// Phase 1 backend wrapping the live `CodeBox/refactor/` CLIs and `design-rules.sh` / `readability.sh`.
#[derive(Debug, Clone)]
pub struct SubprocessCodeBoxBackend {
    pub codebox_root: PathBuf,
    pub project_dir: PathBuf,
}

impl SubprocessCodeBoxBackend {
    pub fn new(codebox_root: impl Into<PathBuf>, project_dir: impl Into<PathBuf>) -> Self {
        Self {
            codebox_root: codebox_root.into(),
            project_dir: project_dir.into(),
        }
    }

    async fn run_gate_script(
        &self,
        script_name: &str,
        project_dir: &Path,
        touched_arg: Option<&Path>,
    ) -> Result<GateCheckResult> {
        let script = self.codebox_root.join("bin").join(script_name);
        let mut cmd = Command::new("bash");
        cmd.arg(&script)
            .current_dir(project_dir)
            .env(CODEBOX_PROJECT_DIR_ENV, project_dir);
        if let Some(tf) = touched_arg {
            cmd.arg("--touched-lines").arg(tf);
        }
        let out = cmd.output().await?;
        let code = out.status.code().unwrap_or(-1);
        Ok(GateCheckResult {
            name: script_name.to_string(),
            passed: out.status.success(),
            exit_code: code,
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}

impl SubprocessCodeBoxBackend {
    /// Runs `measure`, a command that prints a JSON list of facts about source files, over the files in
    /// `touched`, and returns the facts that stand on the lines `touched` names: what a turn's own changes
    /// are measured by. The files are added to the command as its last arguments.
    pub async fn unit_facts(
        &self,
        measure: &[String],
        touched: &TouchedLinesMap,
    ) -> Result<Vec<serde_json::Value>> {
        let Some((program, arguments)) = measure.split_first() else {
            return Err(BackendError::Parse(
                "the unit check names no measuring command".into(),
            ));
        };
        if touched.is_empty() {
            return Ok(Vec::new());
        }
        let out = Command::new(program)
            .args(arguments)
            .args(touched.keys())
            .current_dir(&self.project_dir)
            .env(CODEBOX_PROJECT_DIR_ENV, &self.project_dir)
            .output()
            .await?;
        if !out.status.success() {
            return Err(BackendError::CommandFailed {
                command: measure.join(" "),
                status: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            });
        }
        let facts: Vec<serde_json::Value> =
            serde_json::from_slice(&out.stdout).map_err(|error| {
                BackendError::Parse(format!(
                    "`{}` did not print a JSON list of facts: {error}",
                    measure.join(" ")
                ))
            })?;
        Ok(facts
            .into_iter()
            .filter(|fact| fact_on_lines(fact, touched))
            .collect())
    }
}

/// Whether `fact` stands on a line `touched` names in the fact's `file`. A fact that numbers its statements
/// (`statements`, one `<line>  <text>` row each) stands on every one of those lines; any other stands on its
/// `line`.
pub fn fact_on_lines(fact: &serde_json::Value, touched: &TouchedLinesMap) -> bool {
    let Some(lines) = fact
        .get("file")
        .and_then(serde_json::Value::as_str)
        .and_then(|file| touched.get(Path::new(file)))
    else {
        return false;
    };
    let numbered: Vec<usize> = fact
        .get("statements")
        .and_then(serde_json::Value::as_str)
        .map(|rows| {
            rows.lines()
                .filter_map(|row| {
                    row.split("  ")
                        .next()
                        .and_then(|number| number.parse().ok())
                })
                .collect()
        })
        .unwrap_or_default();
    if numbered.is_empty() {
        return fact
            .get("line")
            .and_then(serde_json::Value::as_u64)
            .is_some_and(|line| lines.contains(&(line as usize)));
    }
    numbered.iter().any(|number| lines.contains(number))
}

#[async_trait]
impl LanguageBackend for SubprocessCodeBoxBackend {
    async fn enclosing_symbol(&self, file: &Path, line: usize) -> Result<Option<SymbolInfo>> {
        let out = Command::new("refactor.show")
            .arg(format!("{}:{line}", file.display()))
            .current_dir(&self.project_dir)
            .env(CODEBOX_PROJECT_DIR_ENV, &self.project_dir)
            .output()
            .await?;

        if !out.status.success() {
            return Ok(None);
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let first = stdout.lines().next().unwrap_or("").trim();
        if first.is_empty() {
            return Ok(None);
        }
        Ok(Some(SymbolInfo {
            name: first.rsplit("::").next().unwrap_or(first).to_string(),
            qualified_name: first.to_string(),
            kind: SymbolKind::Method,
            file: file.to_path_buf(),
            start_line: line,
            end_line: None,
            is_virtual: false,
        }))
    }

    async fn scopes_declaring(&self, symbol: &str) -> Result<Vec<ScopeRef>> {
        let out = Command::new("refactor.find")
            .arg(symbol)
            .current_dir(&self.project_dir)
            .env(CODEBOX_PROJECT_DIR_ENV, &self.project_dir)
            .output()
            .await?;
        if !out.status.success() {
            return Ok(vec![]);
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut refs = Vec::new();
        for line in stdout.lines() {
            let parts: Vec<&str> = line.splitn(3, ':').collect();
            if parts.len() >= 2
                && let Ok(ln) = parts[1].trim().parse::<usize>()
            {
                refs.push(ScopeRef {
                    scope_name: parts.get(2).copied().unwrap_or(symbol).trim().to_string(),
                    file: PathBuf::from(parts[0].trim()),
                    line: ln,
                });
            }
        }
        Ok(refs)
    }

    async fn verify_build_and_gates(
        &self,
        project_dir: &Path,
        touched_lines: &TouchedLinesMap,
    ) -> Result<GateReport> {
        let temp_file = if touched_lines.is_empty() {
            None
        } else {
            Some(write_touched_lines_file(touched_lines)?)
        };
        let touched_path = temp_file.as_ref().map(|t| t.path());

        let design = self
            .run_gate_script("design-rules.sh", project_dir, touched_path)
            .await?;
        let readability = self
            .run_gate_script("readability.sh", project_dir, touched_path)
            .await?;

        let passed = design.passed && readability.passed;
        Ok(GateReport {
            passed,
            checks: vec![design, readability],
        })
    }

    fn refactor_tools(&self) -> Vec<ToolSpec> {
        codebox_refactor_tool_catalog()
    }
}

/// Lightweight Python backend proving `LanguageBackend` language-agnosticism.
#[derive(Debug, Default, Clone)]
pub struct PythonAstBackend;

pub fn find_enclosing_python_symbol(source: &str, file: &Path, line: usize) -> Option<SymbolInfo> {
    let mut current_class: Option<String> = None;
    let mut best: Option<SymbolInfo> = None;

    for (idx, raw) in source.lines().enumerate() {
        let lineno = idx + 1;
        if lineno > line {
            break;
        }
        let trimmed = raw.trim_start();
        let indent = raw.len() - trimmed.len();
        if indent == 0 && !trimmed.is_empty() && !trimmed.starts_with('#') {
            current_class = None;
        }
        if let Some(rest) = trimmed.strip_prefix("class ") {
            let name = rest.split(['(', ':']).next().unwrap_or("").trim();
            if !name.is_empty() {
                current_class = Some(name.to_string());
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("def ")
            .or_else(|| trimmed.strip_prefix("async def "))
        {
            let name = rest.split('(').next().unwrap_or("").trim();
            if !name.is_empty() {
                let (qualified, kind) = if indent > 0 {
                    if let Some(cls) = &current_class {
                        (format!("{cls}.{name}"), SymbolKind::Method)
                    } else {
                        (name.to_string(), SymbolKind::Function)
                    }
                } else {
                    (name.to_string(), SymbolKind::Function)
                };
                best = Some(SymbolInfo {
                    name: name.to_string(),
                    qualified_name: qualified,
                    kind,
                    file: file.to_path_buf(),
                    start_line: lineno,
                    end_line: None,
                    is_virtual: false,
                });
            }
        }
    }
    best
}

#[async_trait]
impl LanguageBackend for PythonAstBackend {
    async fn enclosing_symbol(&self, file: &Path, line: usize) -> Result<Option<SymbolInfo>> {
        let src = tokio::fs::read_to_string(file).await?;
        Ok(find_enclosing_python_symbol(&src, file, line))
    }

    async fn scopes_declaring(&self, _symbol: &str) -> Result<Vec<ScopeRef>> {
        Ok(vec![])
    }

    async fn verify_build_and_gates(
        &self,
        project_dir: &Path,
        _touched_lines: &TouchedLinesMap,
    ) -> Result<GateReport> {
        let out = Command::new("pytest")
            .current_dir(project_dir)
            .output()
            .await?;
        let passed = out.status.success();
        Ok(GateReport {
            passed,
            checks: vec![GateCheckResult {
                name: "pytest".into(),
                passed,
                exit_code: out.status.code().unwrap_or(-1),
                stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            }],
        })
    }

    fn refactor_tools(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec {
                name: "ruff_check".into(),
                cli_binary: "ruff".into(),
                description: "Lint Python sources with ruff".into(),
                read_only: true,
            },
            ToolSpec {
                name: "pytest_run".into(),
                cli_binary: "pytest".into(),
                description: "Run pytest verification suite".into(),
                read_only: true,
            },
        ]
    }
}

pub mod clangd_lsp;
#[cfg(feature = "native-cxx")]
pub mod layout;
#[cfg(feature = "native-cxx")]
pub mod native_cxx;

#[cfg(feature = "native-cxx")]
pub use native_cxx::{
    BoundaryCase, CaseResult, HeaderCheck, HeaderProbe, HeaderResult, NativeCxxBackend,
    NativeCxxConfig, ProjectTest, check_header_in_isolation, declarations_only, declared_functions,
    defined_function_names, find_call_sites_in_source, find_enclosing_cxx_symbol, project_tests_of,
    referable_functions, run_boundary_cases, scan_cxx_design_and_readability,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_matches_21_codebox_refactor_clis() {
        let tools = codebox_refactor_tool_catalog();
        assert_eq!(tools.len(), 21);
        assert!(tools.iter().any(|t| t.cli_binary == "refactor.encap"));
        assert!(tools.iter().any(|t| t.cli_binary == "refactor.smell"));
        assert!(tools.iter().any(|t| t.cli_binary == "refactor.grouping"));
    }

    #[test]
    fn a_fact_stands_on_the_lines_its_statements_number_and_otherwise_on_its_own_line() {
        let touched: TouchedLinesMap = [(PathBuf::from("Source/A.cpp"), vec![7])]
            .into_iter()
            .collect();
        let fact = |file: &str, line: usize, statements: Option<&str>| {
            let mut fact = serde_json::json!({"file": file, "line": line});
            if let Some(rows) = statements {
                fact["statements"] = rows.into();
            }
            fact
        };
        assert!(
            fact_on_lines(
                &fact("Source/A.cpp", 5, Some("5  int a = 1;\n7  step();")),
                &touched
            ),
            "reported on line 5, about line 7"
        );
        assert!(
            !fact_on_lines(
                &fact("Source/A.cpp", 7, Some("5  int a = 1;\n6  int b = 2;")),
                &touched
            ),
            "its statements are lines 5 and 6"
        );
        assert!(fact_on_lines(&fact("Source/A.cpp", 7, None), &touched));
        assert!(!fact_on_lines(&fact("Source/A.cpp", 8, None), &touched));
        assert!(
            !fact_on_lines(&fact("Source/B.cpp", 7, None), &touched),
            "another file"
        );
    }

    #[test]
    fn python_backend_finds_enclosing_method() {
        let src = "class Graph:\n    def connect(self, a, b):\n        return (a, b)\n";
        let sym = find_enclosing_python_symbol(src, Path::new("g.py"), 3).unwrap();
        assert_eq!(sym.qualified_name, "Graph.connect");
        assert_eq!(sym.kind, SymbolKind::Method);
    }
}
