//! The harness's own checks and tools, which the kernel's plugins call: what a reply that is about to end a turn
//! is held for (failing gates on the lines the turn changed, the facts the project's unit checks flag on them,
//! citations of files that are not on disk), what an
//! edit is refused or flagged for, and the results of the harness's three tools (`verify_claims`, `run_gates`,
//! `refactor_tool`).

use crate::config::HarnessConfig;
use crate::{TurnPolicyBridge, expand_user_path, is_cxx_source_path};
use codebox_cxx::{
    GateReport, HeaderCheck, HeaderProbe, HeaderResult, LanguageBackend, NativeCxxBackend,
    SubprocessCodeBoxBackend, check_header_in_isolation, codebox_refactor_tool_catalog,
    declared_functions, defined_function_names, project_tests_of, referable_functions,
};
use codebox_guardrails::{GuardVerdict, OrphanedCallerCheck, RemovedDefinition, TouchedLinesMap};
use codebox_runtime::flow::{FlowHarness, FlowUnitCheck};
use codebox_runtime::trees::UnitVerdict;
use codebox_runtime::{
    ClaimRef, GUARD_FULL_GATES, GUARD_HEADER_LINK, GUARD_REPLY_PATHS, GUARD_STOP_GATES,
    verify_claims_on_disk,
};
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::ToolName;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tokio::process::Command;

/// Truncates `text` to at most `max_bytes` using a 40% head + 60% tail split so
/// build/linker/test errors at the end of long logs survive in the model view.
/// Returns `(model_view, was_truncated)`.
pub fn head_tail_truncate(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_string(), false);
    }
    let head_budget = (max_bytes * 2) / 5;
    let tail_budget = max_bytes.saturating_sub(head_budget);

    let mut head_end = head_budget.min(text.len());
    while head_end > 0 && !text.is_char_boundary(head_end) {
        head_end -= 1;
    }
    let mut tail_start = text.len().saturating_sub(tail_budget);
    while tail_start < text.len() && !text.is_char_boundary(tail_start) {
        tail_start += 1;
    }
    if tail_start <= head_end {
        return (text.to_string(), false);
    }
    let omitted = tail_start.saturating_sub(head_end);
    let out = format!(
        "{}\n\n...[truncated {omitted} bytes for model context; full output preserved in session trace]...\n\n{}",
        &text[..head_end],
        &text[tail_start..]
    );
    (out, true)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolExecutionResult {
    /// Token-budgeted output sent to the model.
    pub output: String,
    /// Full untruncated output preserved for session review & offline training (`None` if not truncated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_output: Option<String>,
    pub is_error: bool,
    pub guardrail_verdict: Option<GuardVerdict>,
}

/// The definitions of the harness's own tools: the check of a reply's `file:line` quotes, and the two a C++
/// project adds, the gates on the lines a turn changed and the `refactor.*` commands.
pub fn harness_tool_definitions() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition::new(
            ToolName::new("verify_claims").unwrap(),
            "Verify exact file:line quote citations on disk before reporting analysis claims.",
            json!({
                "type": "object",
                "properties": {
                    "claims": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "file": { "type": "string" },
                                "line": { "type": "integer", "minimum": 1 },
                                "quote": { "type": "string" }
                            },
                            "required": ["file", "line", "quote"]
                        }
                    }
                },
                "required": ["claims"]
            }),
        ),
        ToolDefinition::new(
            ToolName::new("run_gates").unwrap(),
            "Run CodeBox C++ design-rules and readability gates on touched lines.",
            json!({
                "type": "object",
                "properties": {
                    "backend": { "type": "string", "enum": ["native-cxx", "subprocess"] }
                }
            }),
        ),
        ToolDefinition::new(
            ToolName::new("refactor_tool").unwrap(),
            "Invoke a CodeBox refactor.* CLI wrapper (read-only tools always allowed; mutating tools require workspace_write mode).",
            json!({
                "type": "object",
                "properties": {
                    "tool": { "type": "string" },
                    "args": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["tool"]
            }),
        ),
    ]
}

/// Most replies the Stop gate sends back in one run before it releases one with its findings.
pub const MAX_STOP_HOLDS: usize = 2;

const MAX_STOP_REPORT_BYTES: usize = 6 * 1024;

/// The failing checks of a gate report, as the agent reads them.
fn failing_checks_text(report: &GateReport) -> String {
    let body: Vec<String> = report
        .checks
        .iter()
        .filter(|c| !c.passed)
        .map(|c| {
            let detail = if c.stdout.trim().is_empty() {
                c.stderr.trim()
            } else {
                c.stdout.trim()
            };
            format!("{}:\n{detail}", c.name)
        })
        .collect();
    head_tail_truncate(&body.join("\n"), MAX_STOP_REPORT_BYTES).0
}

const CITED_EXTENSIONS: &str = "rs|cpp|cc|cxx|c|h|hpp|hh|mm|m|py|ts|tsx|js|jsx|mjs|json|toml|ya?ml|md|txt|html|css|sh|cmake|go|java|kt|swift|rb|lua|sql|proto";

fn citation_pattern() -> &'static regex::Regex {
    static PATTERN: OnceLock<regex::Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        regex::Regex::new(&format!(
            r#"(?:^|[\s(\[`'"])((?:~|/)?(?:[A-Za-z0-9_.@+-]+/)*[A-Za-z0-9_@+-][A-Za-z0-9_.@+-]*\.(?:{CITED_EXTENSIONS})):(\d+)(?:[-–](\d+))?"#
        ))
        .unwrap()
    })
}

/// Every file under `root` whose path ends with `cited`, skipping build output and VCS folders.
fn files_ending_with(root: &Path, cited: &str) -> Vec<PathBuf> {
    const MAX_VISITED: usize = 50_000;
    let suffix = format!("/{}", cited.trim_start_matches("./"));
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            visited += 1;
            if visited > MAX_VISITED {
                return found;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                let skipped = name.starts_with('.')
                    || matches!(name.as_str(), "target" | "node_modules" | "build" | "dist")
                    || name.starts_with("cmake-build");
                if !skipped {
                    stack.push(path);
                }
            } else if path.to_string_lossy().ends_with(&suffix) {
                found.push(path);
            }
        }
    }
    found
}

/// The `file:line` citations in a reply that are not on disk, or whose line is past the end of
/// the file. A citation resolves as written (absolute, `~`, or relative to the project, its
/// repository or a repository beside it), else as the end of a real path in the repository.
pub fn reply_path_problems(project_dir: &Path, reply: &str) -> Vec<String> {
    let repo_root = crate::directives::repository_root(project_dir);
    let mut problems = Vec::new();
    let mut seen = HashSet::new();
    for caps in citation_pattern().captures_iter(reply) {
        let cited = caps[1].to_string();
        let Ok(line) = caps[2].parse::<usize>() else {
            continue;
        };
        let last = caps
            .get(3)
            .and_then(|m| m.as_str().parse::<usize>().ok())
            .unwrap_or(line)
            .max(line);
        if !seen.insert(format!("{cited}:{line}")) {
            continue;
        }
        let expanded = expand_user_path(&cited);
        let mut candidates: Vec<PathBuf> = if expanded.is_absolute() {
            vec![expanded]
        } else {
            let mut direct = vec![project_dir.join(&expanded), repo_root.join(&expanded)];
            if let Some(beside) = repo_root.parent() {
                direct.push(beside.join(&expanded));
            }
            direct
        };
        candidates.retain(|p| p.is_file());
        if candidates.is_empty() && !Path::new(&cited).is_absolute() && !cited.starts_with('~') {
            candidates = files_ending_with(&repo_root, &cited);
        }
        if candidates.is_empty() {
            problems.push(format!("`{cited}:{line}` names a file that is not on disk"));
            continue;
        }
        let longest = candidates
            .iter()
            .filter_map(|p| fs::read_to_string(p).ok())
            .map(|text| text.lines().count())
            .max()
            .unwrap_or(0);
        if last > longest || line == 0 {
            let span = if last > line {
                format!("{line}-{last}")
            } else {
                line.to_string()
            };
            problems.push(format!(
                "`{cited}:{span}` is past the end of the file ({longest} lines)"
            ));
        }
    }
    problems
}

/// The unit checks a turn's policy switched on: the project's flow declares each (the command that measures
/// its facts and the tree that judges them) and its trees do the judging.
#[derive(Clone)]
pub(crate) struct UnitChecks {
    flow: Arc<FlowHarness>,
    on: Vec<(String, FlowUnitCheck)>,
}

impl UnitChecks {
    /// The checks of `flow` that `policy` names, or none when it names none or the turn has no C++ backend.
    pub(crate) fn of(policy: &TurnPolicyBridge, flow: Option<&Arc<FlowHarness>>) -> Option<Self> {
        if !policy.cxx_backend_enabled {
            return None;
        }
        let flow = flow?;
        let on: Vec<(String, FlowUnitCheck)> = flow
            .unit_checks()
            .into_iter()
            .filter(|(name, _)| policy.profile.guard_active(name))
            .collect();
        (!on.is_empty()).then(|| Self {
            flow: flow.clone(),
            on,
        })
    }
}

fn flagged_line(verdict: &UnitVerdict) -> String {
    format!(
        "- {}",
        verdict
            .directive
            .clone()
            .unwrap_or_else(|| format!("{}: flagged ({})", verdict.id, verdict.action))
    )
}

/// What the unit checks say about the lines one edit wrote, as notes for that edit's result: the facts the
/// project's tree flags from what was measured alone, told while the agent is still in the file. A fact the tree
/// would ask a model about waits for the turn's end, when the code around it is final, and so does word of a
/// check that could not run.
pub(crate) async fn edit_unit_findings(
    checks: &UnitChecks,
    config: &HarnessConfig,
    written: &TouchedLinesMap,
) -> Vec<String> {
    let mut notes = Vec::new();
    for (name, check) in &checks.on {
        let Ok(facts) = SubprocessCodeBoxBackend::new(&config.codebox_dir, &config.project_dir)
            .unit_facts(&check.measure, written)
            .await
        else {
            continue;
        };
        if facts.is_empty() {
            continue;
        }
        let Ok(report) = checks.flow.settle_units(&check.tree, &facts).await else {
            continue;
        };
        if report.flagged.is_empty() {
            continue;
        }
        let lines: Vec<String> = report.flagged.iter().map(flagged_line).collect();
        notes.push(format!(
            "[UNIT_CHECK] {name}: the project's tree flags these on the lines this edit wrote (fix them now; one that still stands when the turn ends holds its ending):\n{}",
            lines.join("\n")
        ));
    }
    notes
}

/// What one unit check holds a turn's ending for: the facts its command measures on the lines the turn changed
/// that the project's tree flags or is not sure of. A fact the turn was already told about is left out, so the
/// agent may judge one and say so, and a check that cannot run is reported once.
async fn unit_check_finding(
    name: &str,
    check: &FlowUnitCheck,
    checks: &UnitChecks,
    config: &HarnessConfig,
    changed: &TouchedLinesMap,
    reported: &mut HashSet<String>,
) -> Option<String> {
    let mut first_time = |what: &str| reported.insert(format!("{name}: {what}"));
    let not_run = |why: String| {
        format!(
            "[UNIT_CHECK] {name} did not run on the lines this turn changed: {why}. This is not a fault in the code: say in your reply that the check did not run."
        )
    };
    let facts = match SubprocessCodeBoxBackend::new(&config.codebox_dir, &config.project_dir)
        .unit_facts(&check.measure, changed)
        .await
    {
        Ok(facts) => facts,
        Err(error) => return first_time("not measured").then(|| not_run(error.to_string())),
    };
    if facts.is_empty() {
        return None;
    }
    let report = match checks.flow.judge_units(&check.tree, &facts).await {
        Ok(report) => report,
        Err(failure) => return first_time("not judged").then(|| not_run(failure.reason)),
    };
    let mut lines = Vec::new();
    for verdict in &report.flagged {
        if first_time(&verdict.id) {
            lines.push(flagged_line(verdict));
        }
    }
    for verdict in &report.uncertain {
        if first_time(&verdict.id) {
            lines.push(format!("- {}: the tree leaned to {} at confidence {:.2}; read the code and judge it yourself", verdict.id, verdict.action, verdict.confidence));
        }
    }
    if lines.is_empty() {
        return None;
    }
    let measured = report.flagged.len() + report.passed.len() + report.uncertain.len();
    Some(format!(
        "[UNIT_CHECK] {name}: of {measured} {} on lines this turn changed, the project's tree flags or is not sure of these:\n{}\nDo what each line asks, or say in one line where this turn already did it.",
        report.unit_kind,
        lines.join("\n")
    ))
}

/// What a gate run on the lines a turn changed holds the turn's ending for.
fn gate_finding(ran: codebox_cxx::Result<GateReport>) -> Option<String> {
    match ran {
        Ok(report) if !report.passed => Some(format!(
            "[STOP_GATE] The C++ checks fail on lines this turn changed. Fix them before finishing:\n{}",
            failing_checks_text(&report)
        )),
        Ok(_) => None,
        Err(e) => Some(format!("[STOP_GATE] The C++ checks could not run: {e}")),
    }
}

/// What a reply that is about to end a turn under `policy` is held for: the C++ gates on the lines the turn
/// changed (the harness's own scan, or the project's full gates when the policy names them), the facts the
/// project's unit checks measure on those lines, and the reply's `file:line` citations that are not on disk. What this run already reported (a citation, a fact, a check that did not run) is not
/// reported again, so one report cannot hold twice.
pub(crate) async fn stop_findings(
    policy: &TurnPolicyBridge,
    config: &HarnessConfig,
    touched: TouchedLinesMap,
    unit_checks: Option<&UnitChecks>,
    reply: &str,
    reported: &mut HashSet<String>,
) -> Vec<String> {
    let mut findings = Vec::new();
    let profile = &policy.profile;
    let project_dir = config.project_dir.as_path();
    let changed: TouchedLinesMap = touched
        .into_iter()
        .filter(|(path, _)| is_cxx_source_path(path))
        .collect();

    if policy.cxx_backend_enabled && !changed.is_empty() {
        if profile.guard_active(GUARD_STOP_GATES) {
            let scanned = NativeCxxBackend::new(project_dir)
                .verify_build_and_gates(project_dir, &changed)
                .await;
            let keeps_inline = profile.guard_active(GUARD_HEADER_LINK);
            findings.extend(gate_finding(if keeps_inline {
                scanned.map(keeping_header_inline)
            } else {
                scanned
            }));
        }
        if profile.guard_active(GUARD_FULL_GATES) {
            findings.extend(gate_finding(
                SubprocessCodeBoxBackend::new(&config.codebox_dir, project_dir)
                    .verify_build_and_gates(project_dir, &changed)
                    .await,
            ));
        }
    }

    if let Some(checks) = unit_checks.filter(|_| !changed.is_empty()) {
        for (name, check) in &checks.on {
            findings
                .extend(unit_check_finding(name, check, checks, config, &changed, reported).await);
        }
    }

    if profile.guard_active(GUARD_REPLY_PATHS) {
        let fresh: Vec<String> = reply_path_problems(project_dir, reply)
            .into_iter()
            .filter(|p| reported.insert(p.clone()))
            .collect();
        if !fresh.is_empty() {
            findings.push(format!(
                "[REPLY_PATHS] These citations in your last reply are not on disk. Check each one with your tools. Then write a new reply that is your last reply with each of these citations replaced by the correct one, or removed if there is none, and nothing else changed. The user sees only your new reply:\n- {}",
                fresh.join("\n- ")
            ));
        }
    }
    findings
}

/// The C++ gates on the lines a turn changed, as the `run_gates` tool reports them.
pub(crate) async fn run_gates_result(
    config: &HarnessConfig,
    backend_choice: &str,
    touched: &TouchedLinesMap,
) -> ToolExecutionResult {
    let report_res = if backend_choice == "subprocess" {
        SubprocessCodeBoxBackend::new(&config.codebox_dir, &config.project_dir)
            .verify_build_and_gates(&config.project_dir, touched)
            .await
    } else {
        NativeCxxBackend::new(&config.project_dir)
            .verify_build_and_gates(&config.project_dir, touched)
            .await
    };

    const MAX_GATES_BYTES: usize = 12 * 1024;
    match report_res {
        Ok(report) => {
            let raw = serde_json::to_string_pretty(&report).unwrap_or_default();
            let (model_body, was_truncated) = head_tail_truncate(&raw, MAX_GATES_BYTES);
            ToolExecutionResult {
                output: model_body,
                full_output: if was_truncated { Some(raw) } else { None },
                is_error: !report.passed,
                guardrail_verdict: None,
            }
        }
        Err(e) => ToolExecutionResult {
            output: format!("run_gates failed: {e}"),
            is_error: true,
            guardrail_verdict: None,
            full_output: None,
        },
    }
}

/// The `refactor.*` command a `refactor_tool` call names, when it is one that changes files.
pub(crate) fn mutating_refactor_tool(args: &serde_json::Value) -> Option<String> {
    let tool_name = args.get("tool").and_then(|v| v.as_str())?;
    codebox_refactor_tool_catalog()
        .into_iter()
        .find(|t| t.cli_binary == tool_name || t.name == tool_name)
        .filter(|spec| !spec.read_only)
        .map(|spec| spec.cli_binary)
}

/// What the model reads when a turn that may not write calls a `refactor.*` command that changes files.
pub(crate) fn refactor_write_refusal(cli_binary: &str) -> String {
    format!("BLOCKED [read_only_permission_mode]: mutating tool `{cli_binary}` not permitted")
}

/// Runs the `refactor.*` command a `refactor_tool` call names, in the project's directory.
pub(crate) async fn refactor_tool_result(
    project_dir: &Path,
    args: &serde_json::Value,
) -> ToolExecutionResult {
    let failed = |output: String| ToolExecutionResult {
        output,
        is_error: true,
        guardrail_verdict: None,
        full_output: None,
    };
    let Some(tool_name) = args.get("tool").and_then(|v| v.as_str()) else {
        return failed("Missing `tool` name".into());
    };
    let catalog = codebox_refactor_tool_catalog();
    let Some(spec) = catalog
        .iter()
        .find(|t| t.cli_binary == tool_name || t.name == tool_name)
    else {
        return failed(format!("Unknown refactor tool `{tool_name}`"));
    };

    let cli_args: Vec<String> = args
        .get("args")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                .collect()
        })
        .unwrap_or_default();

    match Command::new(&spec.cli_binary)
        .args(&cli_args)
        .current_dir(project_dir)
        .env("CODEBOX_PROJECT_DIR", project_dir)
        .output()
        .await
    {
        Ok(out) => {
            const MAX_REFACTOR_BYTES: usize = 12 * 1024;
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let raw = format!("{stdout}{stderr}").trim().to_string();
            let (model_body, was_truncated) = head_tail_truncate(&raw, MAX_REFACTOR_BYTES);
            ToolExecutionResult {
                output: model_body,
                full_output: if was_truncated { Some(raw) } else { None },
                is_error: !out.status.success(),
                guardrail_verdict: Some(GuardVerdict::Allow),
            }
        }
        Err(e) => failed(format!("Failed to invoke `{}`: {e}", spec.cli_binary)),
    }
}

/// Checks the `file:line` quotes a `verify_claims` call lists against the files on disk.
pub(crate) fn verify_claims_result(
    project_dir: &Path,
    args: &serde_json::Value,
) -> ToolExecutionResult {
    let answered = |output: String, is_error: bool| ToolExecutionResult {
        output,
        is_error,
        guardrail_verdict: None,
        full_output: None,
    };
    let Some(raw_claims) = args.get("claims") else {
        return answered("Missing required argument `claims` array".into(), true);
    };
    let claims: Vec<ClaimRef> = match serde_json::from_value(raw_claims.clone()) {
        Ok(c) => c,
        Err(e) => return answered(format!("Invalid `claims` payload: {e}"), true),
    };
    match verify_claims_on_disk(project_dir, &claims) {
        Ok(()) => answered(
            format!("Verified {} claim(s) on disk.", claims.len()),
            false,
        ),
        Err(errs) => {
            let lines: Vec<String> = errs.iter().map(ToString::to_string).collect();
            answered(
                format!("Claim verification failed:\n{}", lines.join("\n")),
                true,
            )
        }
    }
}

/// What the model reads when a guardrail turns a call down.
pub(crate) fn guardrail_rejection_text(verdict: &GuardVerdict) -> String {
    match verdict {
        GuardVerdict::Block { rule, reason } => format!("BLOCKED [{rule}]: {reason}"),
        GuardVerdict::RetryWithFeedback {
            rule,
            message,
            suggested_tool,
        } => format!(
            "RETRY_WITH_FEEDBACK [{rule}]: {message} (suggested_tool={})",
            suggested_tool.as_deref().unwrap_or("none")
        ),
        GuardVerdict::Allow => String::new(),
    }
}

/// OrphanedCallerCheck on the C++ definitions an edit of `rel` removes, with their remaining
/// callers found in the syntax tree (the edited file read as the edit leaves it).
pub(crate) fn orphaned_caller_verdict(
    project_dir: &Path,
    rel: &Path,
    pre: &str,
    post: &str,
) -> GuardVerdict {
    if !is_cxx_source_path(rel) {
        return GuardVerdict::Allow;
    }
    let (Ok(before), Ok(after)) = (defined_function_names(pre), defined_function_names(post))
    else {
        return GuardVerdict::Allow;
    };
    let backend = NativeCxxBackend::new(project_dir);
    let removed_defs: Vec<RemovedDefinition> = before
        .difference(&after)
        .filter_map(|symbol| {
            let bare = symbol.rsplit("::").next().unwrap_or(symbol);
            let callers = backend.call_sites(bare, Some((rel, post)));
            if callers.is_empty() {
                return None;
            }
            let is_virtual = backend
                .declarations_of(bare)
                .iter()
                .any(|d| d.scope_name.contains("virtual ") || d.scope_name.contains(" override"));
            let caller_sites: Vec<String> = callers
                .iter()
                .take(8)
                .map(|c| format!("{}:{}", c.file.display(), c.line))
                .collect();
            Some(RemovedDefinition {
                symbol: symbol.clone(),
                is_virtual,
                caller_count: callers.len(),
                declaring_scopes: caller_sites,
            })
        })
        .collect();
    OrphanedCallerCheck::new().check(&removed_defs)
}

/// Whether `path` names a C++ header.
pub(crate) fn is_cxx_header_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("h" | "hh" | "hpp" | "hxx")
    )
}

/// The isolated check of the header `rel` with the text `source`, its own includes looked for in its folder
/// and in the project's. With `tests`, the project's tests that include the header are run against it too.
pub(crate) fn header_check(
    project_dir: &Path,
    rel: &Path,
    source: &str,
    references: &[String],
    boundary: Option<&str>,
    tests: bool,
) -> HeaderCheck {
    let name = rel
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder = project_dir
        .join(rel)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_dir.to_path_buf());
    let include_dirs = [folder, project_dir.to_path_buf()];
    let tests = if tests {
        project_tests_of(project_dir, rel)
    } else {
        Vec::new()
    };
    check_header_in_isolation(&HeaderProbe {
        name: &name,
        source,
        include_dirs: &include_dirs,
        references,
        boundary,
        rel,
        tests: &tests,
    })
}

/// The functions of the header's interface the isolated check of `post` references: the free functions `pre`
/// defines that a source file can name and that `post` still declares or defines. A function `post` no
/// longer names at all, such as one the edit renamed, is not part of what `post` offers.
pub(crate) fn header_references(pre: &str, post: &str) -> Vec<String> {
    let kept = declared_functions(post).unwrap_or_default();
    referable_functions(pre)
        .unwrap_or_default()
        .into_iter()
        .filter(|name| kept.contains(name))
        .collect()
}

/// The check on an edit of the header `rel` before it reaches the disk: the header as it stands and as the
/// edit would leave it are each built on their own, two source files that include the header and reference
/// its functions, linked into one program. An edit that makes a header that linked stop linking is refused,
/// whatever the linker's reason: a definition both files now hold, as a function that lost `inline` is, or a
/// function the header still declares and no longer defines. A header that does not link on its own before
/// the edit is not this check's to judge, and an edit that does not compile is a syntax failure, which the
/// checks after the edit report.
pub(crate) fn header_link_verdict(
    project_dir: &Path,
    rel: &Path,
    pre: &str,
    post: &str,
) -> GuardVerdict {
    if !is_cxx_header_path(rel) || pre == post {
        return GuardVerdict::Allow;
    }
    let links = |references: &[String]| {
        header_check(project_dir, rel, pre, references, None, false)
            .linkage
            .passed()
    };
    let defined = referable_functions(pre).unwrap_or_default();
    // A name that cannot be referenced after all leaves the check to the two source files that only include.
    let interface = if !defined.is_empty() && links(&defined) {
        header_references(pre, post)
    } else if links(&[]) {
        Vec::new()
    } else {
        return GuardVerdict::Allow;
    };
    let after = header_check(project_dir, rel, post, &interface, None, false);
    let HeaderResult::Failed(said) = &after.linkage else {
        return GuardVerdict::Allow;
    };
    let shown = rel.display();
    let cause = if after.repeats_a_definition {
        format!(
            "Both source files now hold the same definition, and one source file alone still links. A function defined in a header needs `inline` (or `constexpr`, or to be a template or a member defined inside its class) so that every source file that includes the header may hold its definition. Make your change again with one `edit` call that keeps the words `inline`, `constexpr`, `static` and `template` and the include guard exactly as `{shown}` has them now."
        )
    } else {
        format!(
            "The linker's message names what the program lacks. A function `{shown}` declares and a source file calls has to be defined in `{shown}`, as it is now. Make your change again with one `edit` call that keeps a definition for every function `{shown}` declares."
        )
    };
    GuardVerdict::Block {
        rule: "header_link".into(),
        reason: format!(
            "The edit was not applied and `{shown}` is unchanged. Before the edit, a program in which two source files include `{shown}` and reference its functions linked. With the edit, each source file still compiles and the program does not link. The linker said:\n{said}\n{cause}"
        ),
    }
}

/// A gate report of the harness's own scan without its findings against `inline` on a function a header
/// defines. On a turn whose policy names `header_link`, the edit that finding asks for is one that check
/// refuses, so the scan does not ask for it.
pub(crate) fn keeping_header_inline(mut report: GateReport) -> GateReport {
    const FINDING: &str = "[VIOLATION] Never use inline functions: ";
    let in_header = |line: &str| {
        line.strip_prefix(FINDING)
            .and_then(|at| at.rsplit_once(':'))
            .is_some_and(|(path, _)| is_cxx_header_path(Path::new(path)))
    };
    for check in report
        .checks
        .iter_mut()
        .filter(|check| check.name == "native-design-rules")
    {
        let kept: Vec<&str> = check
            .stdout
            .lines()
            .filter(|line| !in_header(line))
            .collect();
        if kept.len() != check.stdout.lines().count() {
            check.stdout = kept.join("\n");
            check.passed = check.stdout.trim().is_empty() && check.stderr.trim().is_empty();
            check.exit_code = if check.passed { 0 } else { 1 };
        }
    }
    report.passed = report.checks.iter().all(|check| check.passed);
    report
}

/// The native checks on `lines` of the C++ file `rel`, which this turn changed, as the note a
/// tool result carries; `shown` is the path as the agent wrote it. With `keeps_inline` (the turn's policy
/// names `header_link`), without the scan's findings against `inline` in a header.
pub(crate) async fn post_edit_findings(
    project_dir: &Path,
    rel: &Path,
    lines: Vec<usize>,
    shown: &str,
    keeps_inline: bool,
) -> Option<String> {
    let mut single = TouchedLinesMap::new();
    single.insert(rel.to_path_buf(), lines);
    let report = NativeCxxBackend::new(project_dir)
        .verify_build_and_gates(project_dir, &single)
        .await
        .ok()?;
    let report = if keeps_inline {
        keeping_header_inline(report)
    } else {
        report
    };
    if report.passed {
        return None;
    }
    Some(format!(
        "\n[POST_EDIT_CHECK] Findings on lines this turn changed in `{shown}` (fix them now; the Stop check runs them again):\n{}",
        failing_checks_text(&report)
    ))
}
