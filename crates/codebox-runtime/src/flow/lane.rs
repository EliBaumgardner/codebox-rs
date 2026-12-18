//! Running one lane of a project's flow for one hook event, as TreeJev's `src/flow/lane-runner.ts` does:
//! the steps in order, the owed checks, the turn record, and the hook JSON the agent reads back. A failure
//! of the flow itself sends the session into repair.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};

use crate::trees::js::{number_to_string, string_of};
use crate::trees::{
    DecisionConfig, Evaluator, NodePosition, RunResult, RunStatus, State, StepResult,
    TerminalAction, TreeGraph, TreeNode, evaluate_node, evaluator_usage, load_tree,
    read_file_fields, run_tree, run_tree_over_units,
};

use super::commands::{run_flow_command, tail_lines};
use super::conditions::{ConditionScope, matcher_accepts, read_path, when_holds};
use super::hook_output::{
    LaneOutcome, merge_command_output, to_antigravity_hook_output, to_hook_output,
};
use super::instructions::render_flow_instructions;
use super::model::{
    DEFAULT_STEP_TIMEOUT_MS, FLOW_EVENTS, FlowDocument, FlowStep, STOP_STEP_TIMEOUT_MS,
};
use super::plugins::{plugin_env_name, resolve_plugin_path};
use super::project::{
    ProjectPaths, active_flow_id, default_flow_for, load_flow, project_paths, project_root_for,
    read_project_config, sanitize_tree_id,
};
use super::repair::{RepairDetails, clear_repair, enter_repair, repair_output};
use super::turn_record::{
    TurnDelegation, TurnEventRecord, TurnHalt, TurnRecord, read_turn, start_turn, turn_record_path,
    update_turn,
};
use super::validate::{FlowLookup, collect_actions, validate_flow};

#[derive(Debug, Clone)]
pub struct LaneOptions {
    pub agent: String,
    pub explicit_tree_id: Option<String>,
    pub evaluator: Evaluator,
    pub resuming: bool,
    pub global_dir: PathBuf,
    pub temp_dir: PathBuf,
    pub plugins_file: PathBuf,
    pub flow_id: Option<String>,
    pub tree_tool: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FlowFailure {
    pub reason: String,
    pub event: String,
    pub step_id: Option<String>,
}

impl std::fmt::Display for FlowFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.step_id {
            Some(step) => write!(f, "{} (in {} step \"{step}\")", self.reason, self.event),
            None => write!(f, "{} (in {})", self.reason, self.event),
        }
    }
}

impl std::error::Error for FlowFailure {}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AgentTreeRun {
    pub text: String,
    pub is_error: bool,
    pub reports: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaneResult {
    pub output: Value,
    pub failed: bool,
}

#[derive(Debug)]
enum LaneError {
    Failure {
        message: String,
        step_id: Option<String>,
    },
    Other(String),
}

impl LaneError {
    fn failure(message: impl Into<String>, step_id: Option<&str>) -> LaneError {
        LaneError::Failure {
            message: message.into(),
            step_id: step_id.map(str::to_string),
        }
    }
}

impl From<anyhow::Error> for LaneError {
    fn from(error: anyhow::Error) -> LaneError {
        LaneError::Other(error.to_string())
    }
}

type LaneStep<T> = std::result::Result<T, LaneError>;

struct LaneContext<'a> {
    event: &'static str,
    flow: &'a FlowDocument,
    payload: &'a Value,
    project_dir: PathBuf,
    paths: ProjectPaths,
    session_id: String,
    options: &'a LaneOptions,
    outcome: LaneOutcome,
    plugin_env: IndexMap<String, String>,
}

struct ProjectLookup<'a> {
    paths: &'a ProjectPaths,
    plugins_file: &'a Path,
}

impl FlowLookup for ProjectLookup<'_> {
    fn load_tree(&self, tree_id: &str) -> std::result::Result<TreeGraph, String> {
        load_tree(&self.paths.trees_dir, tree_id).map_err(|error| error.to_string())
    }

    fn resolve_plugin(&self, name: &str) -> Option<PathBuf> {
        resolve_plugin_path(name, &self.paths.project_dir, self.plugins_file)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn iso_now() -> String {
    chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

fn elapsed_ms(started: Instant) -> u64 {
    started.elapsed().as_millis() as u64
}

fn clean_session(session_id: &str) -> String {
    session_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_string()
            } else {
                "_".repeat(c.len_utf16())
            }
        })
        .collect()
}

pub fn turn_decision_path(temp_dir: &Path, session_id: &str) -> PathBuf {
    temp_dir
        .join("treejev")
        .join(format!("{}.json", clean_session(session_id)))
}

pub fn parse_tree_runs(text: &str) -> Vec<(String, String)> {
    let pattern =
        fancy_regex::Regex::new(r"\[TreeJev: ([^|\]]+?) \| ([^\]]+)\]").expect("signifier pattern");
    pattern
        .captures_iter(text)
        .filter_map(|found| found.ok())
        .map(|found| (found[1].to_string(), found[2].to_string()))
        .collect()
}

pub fn parse_report_effects(text: &str) -> Vec<(String, Value)> {
    let signifier =
        fancy_regex::Regex::new(r"^\[TreeJev: ([^|\]]+?) \|").expect("signifier pattern");
    let mut found = Vec::new();
    let mut tree_id = String::new();
    for line in text.split('\n') {
        if let Ok(Some(captures)) = signifier.captures(line) {
            tree_id = captures[1].to_string();
        } else if let Some(rest) = line.strip_prefix("Effects: ")
            && !tree_id.is_empty()
            && let Ok(effects) = serde_json::from_str::<Value>(rest)
        {
            found.push((tree_id.clone(), effects));
        }
    }
    found
}

pub fn hook_run_trees(
    flow: &FlowDocument,
    load_graph: &dyn Fn(&str) -> Option<TreeGraph>,
) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    for lane in flow.lanes.values() {
        for step in &lane.steps {
            if step.kind == "tree"
                && let Some(tree_id) = &step.tree_id
            {
                pending.push(tree_id.clone());
            }
        }
    }
    while let Some(tree_id) = pending.pop() {
        if found.contains(&tree_id) {
            continue;
        }
        found.push(tree_id.clone());
        let Some(graph) = load_graph(&tree_id) else {
            continue;
        };
        for node in graph.nodes.values() {
            if let DecisionConfig::Encapsulator(config) = &node.config
                && let Some(tree_ref) = config.tree_ref.as_ref().filter(|t| !t.is_empty())
                && config.run_by.as_deref() != Some("agent")
            {
                pending.push(tree_ref.clone());
            }
        }
    }
    found
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(_) => true,
    }
}

fn first_truthy<'a>(object: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    let mut last = None;
    for key in keys {
        let value = object.get(*key);
        if truthy(value) {
            return value;
        }
        last = value;
    }
    last.filter(|value| !value.is_null())
}

fn prompt_from_transcript(path: &str) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let request = fancy_regex::Regex::new(r"<USER_REQUEST>([\s\S]*?)</USER_REQUEST>").ok()?;
    for line in content.trim().split('\n').rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let entry: Value = serde_json::from_str(line).ok()?;
        if entry.get("type").and_then(Value::as_str) == Some("USER_INPUT")
            && let Some(text) = entry.get("content").and_then(Value::as_str)
        {
            return Some(match request.captures(text).ok().flatten() {
                Some(found) => found[1].trim().to_string(),
                None => text.trim().to_string(),
            });
        }
    }
    None
}

pub fn normalize_antigravity_payload(raw: &Value, explicit_event: Option<&str>) -> Value {
    let empty = Map::new();
    let object = raw.as_object().unwrap_or(&empty);
    let mut event = explicit_event.map(str::to_string);
    if event.is_none() {
        if truthy(object.get("toolCall")) {
            event = Some(
                if object.contains_key("error") {
                    "PostToolUse"
                } else {
                    "PreToolUse"
                }
                .to_string(),
            );
        } else if object.contains_key("invocationNum") {
            event = Some("PreInvocation".to_string());
        } else if object.contains_key("executionNum") || object.contains_key("terminationReason") {
            event = Some("Stop".to_string());
        } else if truthy(object.get("workspacePaths")) && object.len() <= 6 {
            event = Some("SessionStart".to_string());
        }
    }
    let hook_event_name = match event.as_deref() {
        Some("PreInvocation") | None | Some("") => "UserPromptSubmit".to_string(),
        Some(other) => other.to_string(),
    };

    let session_id = object
        .get("conversationId")
        .and_then(Value::as_str)
        .or_else(|| object.get("session_id").and_then(Value::as_str))
        .unwrap_or("unknown")
        .to_string();

    let first_workspace = object
        .get("workspacePaths")
        .and_then(Value::as_array)
        .and_then(|paths| paths.first())
        .and_then(Value::as_str);
    let cwd = first_workspace
        .or_else(|| object.get("cwd").and_then(Value::as_str))
        .map(str::to_string);

    let mut prompt = object
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if prompt.is_empty()
        && let Some(path) = object.get("transcriptPath").and_then(Value::as_str)
        && Path::new(path).exists()
        && let Some(found) = prompt_from_transcript(path)
    {
        prompt = found;
    }

    let mut tool_name: Option<Value> = None;
    let mut tool_input: Option<Value> = None;
    if let Some(call) = object.get("toolCall").and_then(Value::as_object) {
        if let Some(name) = call.get("name").and_then(Value::as_str) {
            tool_name = Some(Value::String(name.to_string()));
        }
        if let Some(args) = call.get("args").and_then(Value::as_object) {
            let mut input = args.clone();
            let command = first_truthy(args, &["CommandLine", "command"]).cloned();
            let file_path =
                first_truthy(args, &["TargetFile", "AbsolutePath", "file_path"]).cloned();
            match command {
                Some(value) => input.insert("command".to_string(), value),
                None => input.remove("command"),
            };
            match file_path {
                Some(value) => input.insert("file_path".to_string(), value),
                None => input.remove("file_path"),
            };
            tool_input = Some(Value::Object(input));
        }
    }

    let mut out = object.clone();
    out.insert("session_id".to_string(), Value::String(session_id));
    out.insert(
        "hook_event_name".to_string(),
        Value::String(hook_event_name),
    );
    out.insert("prompt".to_string(), Value::String(prompt));
    let optional = [
        ("cwd", cwd.map(Value::String)),
        ("tool_name", tool_name),
        ("tool_input", tool_input),
    ];
    for (key, value) in optional {
        match value {
            Some(value) => out.insert(key.to_string(), value),
            None => out.remove(key),
        };
    }
    let active = object.get("stop_hook_active") == Some(&Value::Bool(true));
    out.insert("stop_hook_active".to_string(), Value::Bool(active));
    Value::Object(out)
}

fn read_turn_of(ctx: &LaneContext) -> TurnRecord {
    read_turn(&ctx.options.global_dir, &ctx.project_dir, &ctx.session_id)
}

fn update_turn_of(ctx: &LaneContext, mutate: impl FnOnce(&mut TurnRecord)) -> LaneStep<()> {
    update_turn(
        &ctx.options.global_dir,
        &ctx.project_dir,
        &ctx.session_id,
        mutate,
    )?;
    Ok(())
}

fn scope_of(ctx: &LaneContext) -> ConditionScope {
    let turn = serde_json::to_value(read_turn_of(ctx)).unwrap_or(Value::Null);
    ConditionScope {
        turn,
        payload: ctx.payload.clone(),
    }
}

fn step_timeout(event: &str, timeout_ms: Option<u64>) -> u64 {
    match timeout_ms {
        Some(ms) if ms > 0 => ms,
        _ if event == "Stop" => STOP_STEP_TIMEOUT_MS,
        _ => DEFAULT_STEP_TIMEOUT_MS,
    }
}

fn command_env(ctx: &LaneContext, step_id: &str) -> IndexMap<String, String> {
    let mut env = ctx.plugin_env.clone();
    env.insert("TREEJEV_SESSION".to_string(), ctx.session_id.clone());
    env.insert(
        "TREEJEV_TURN_FILE".to_string(),
        turn_record_path(&ctx.options.global_dir, &ctx.project_dir, &ctx.session_id)
            .to_string_lossy()
            .into_owned(),
    );
    env.insert("TREEJEV_EVENT".to_string(), ctx.event.to_string());
    env.insert("TREEJEV_STEP".to_string(), step_id.to_string());
    env.insert(
        "TREEJEV_PROJECT_DIR".to_string(),
        ctx.project_dir.to_string_lossy().into_owned(),
    );
    env.insert(
        "TREEJEV_BLOCKS".to_string(),
        ctx.outcome.blocks.len().to_string(),
    );
    env
}

fn record_step(ctx: &LaneContext, step_id: &str, fields: Vec<(&str, Value)>) -> LaneStep<()> {
    let mut entry = Map::new();
    entry.insert("event".to_string(), Value::String(ctx.event.to_string()));
    for (key, value) in fields {
        entry.insert(key.to_string(), value);
    }
    let step_id = step_id.to_string();
    update_turn_of(ctx, move |record| {
        record.steps.insert(step_id, Value::Object(entry));
    })
}

fn resolve_flow(paths: &ProjectPaths, options: &LaneOptions) -> LaneStep<FlowDocument> {
    let config = read_project_config(paths);
    if let Some(flow_id) = options.flow_id.as_deref().filter(|id| !id.is_empty()) {
        return load_flow(paths, flow_id)
            .map_err(|error| LaneError::failure(error.to_string(), None));
    }
    if let Some(tree_id) = options
        .explicit_tree_id
        .as_deref()
        .filter(|id| !id.is_empty())
    {
        return Ok(default_flow_for(&config, Some(tree_id)));
    }
    let Some(flow_id) = active_flow_id(paths) else {
        return Ok(default_flow_for(&config, None));
    };
    load_flow(paths, &flow_id).map_err(|error| LaneError::failure(error.to_string(), None))
}

fn all_step_ids(flow: &FlowDocument) -> Vec<String> {
    FLOW_EVENTS
        .iter()
        .flat_map(|event| flow.steps(event).iter().map(|step| step.id.clone()))
        .collect()
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn tree_input(ctx: &LaneContext, step: &FlowStep) -> LaneStep<Option<State>> {
    if let Some(input) = &step.input
        && input.from == "command"
        && let Some(command) = input.command.as_ref().filter(|c| !c.is_empty())
    {
        let result = run_flow_command(
            command,
            &ctx.project_dir,
            &command_env(ctx, &step.id),
            &compact(ctx.payload),
            step_timeout(ctx.event, step.timeout_ms),
        );
        if result.timed_out {
            return Err(LaneError::failure(
                format!("step \"{}\" input command timed out", step.id),
                Some(&step.id),
            ));
        }
        if result.code != 0 {
            let shown = if result.stderr.is_empty() {
                &result.stdout
            } else {
                &result.stderr
            };
            return Err(LaneError::failure(
                format!(
                    "step \"{}\" input command failed (exit {}): {}",
                    step.id,
                    result.code,
                    tail_lines(shown, 40)
                ),
                Some(&step.id),
            ));
        }
        let text = result.stdout.trim();
        if text.is_empty() {
            return Ok(None);
        }
        if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(text) {
            return Ok(Some(object.into_iter().collect()));
        }
        return Err(LaneError::failure(
            format!(
                "step \"{}\" input command did not print a JSON object",
                step.id
            ),
            Some(&step.id),
        ));
    }

    let mut input = State::new();
    let prompt = ctx
        .payload
        .get("prompt")
        .filter(|p| truthy(Some(p)))
        .cloned()
        .unwrap_or_else(|| json!(""));
    input.insert("prompt".to_string(), prompt);
    input.insert(
        "sessionId".to_string(),
        Value::String(ctx.session_id.clone()),
    );
    input.insert(
        "cwd".to_string(),
        Value::String(ctx.project_dir.to_string_lossy().into_owned()),
    );
    if let Some(tool_name) = ctx.payload.get("tool_name") {
        input.insert("tool_name".to_string(), tool_name.clone());
    }
    if let Some(tool_input) = ctx.payload.get("tool_input") {
        input.insert("tool_input".to_string(), tool_input.clone());
    }
    if let Some(reply) = ctx.payload.get("reply") {
        input.insert("reply".to_string(), reply.clone());
    }
    let scope = scope_of(ctx);
    for (name, field) in step
        .input
        .iter()
        .flat_map(|input| input.fields.iter().flatten())
    {
        let found = read_path(&field.path, &scope).filter(|value| !value.is_null());
        let found = match &field.equals {
            Some(wanted) => found.map(|value| json!(if value == *wanted { "yes" } else { "no" })),
            None => found,
        };
        if let Some(value) = found.or_else(|| field.default.clone()) {
            input.insert(name.clone(), value);
        }
    }
    Ok(Some(input))
}

async fn action_by_label(
    graph: &TreeGraph,
    label: &str,
    state: &State,
) -> LaneStep<TerminalAction> {
    let Some((_, config)) = collect_actions(graph)
        .into_iter()
        .find(|(found, _)| found == label)
    else {
        return Err(LaneError::failure(
            format!("action \"{label}\" is not in the tree"),
            None,
        ));
    };
    let node = TreeNode {
        id: format!("action:{label}"),
        label: label.to_string(),
        is_root: None,
        parent_id: None,
        position: Some(NodePosition { x: 0.0, y: 0.0 }),
        config: DecisionConfig::Action(config),
        state_context: None,
    };
    let mut merged = graph.global_state.clone();
    for (key, value) in state {
        merged.insert(key.clone(), value.clone());
    }
    let StepResult::Action(evaluated) = evaluate_node(&node, &merged, &Evaluator::Mock).await?
    else {
        return Err(LaneError::Other(format!(
            "action \"{label}\" did not evaluate to an action"
        )));
    };
    let directive = [
        Some(evaluated.resolved_directive.clone()),
        evaluated.directive.clone(),
        Some(evaluated.description.clone()),
    ]
    .into_iter()
    .flatten()
    .find(|text| !text.is_empty())
    .unwrap_or_default();
    Ok(TerminalAction {
        node_id: node.id,
        label: evaluated.label,
        description: evaluated.description,
        directive,
        outcome: evaluated.outcome,
        context: evaluated.context,
        checks: evaluated.checks,
        effects: evaluated.effects,
    })
}

fn delegation_line(options: &LaneOptions, tree_id: &str, instruction: &str) -> String {
    match options.tree_tool.as_deref().filter(|tool| !tool.is_empty()) {
        Some(tool) => format!(
            "Run tree {tree_id} (the {tool} tool, tree_id \"{tree_id}\") {instruction}. Pass the situation in \"state\"."
        ),
        None => format!(
            "Run tree {tree_id} (mcp__treejev__treejev_run_{}) {instruction}. Pass the situation in \"state\".",
            sanitize_tree_id(tree_id, now_ms())
        ),
    }
}

fn strings_in(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| string_of(Some(item))).collect())
        .unwrap_or_default()
}

fn apply_action(
    ctx: &mut LaneContext,
    step_id: &str,
    checks: &[String],
    effects: Option<&IndexMap<String, Value>>,
) -> LaneStep<()> {
    let empty = IndexMap::new();
    let effects = effects.unwrap_or(&empty);
    if truthy(effects.get("block")) {
        ctx.outcome.blocks.push(string_of(effects.get("block")));
    }
    if truthy(effects.get("report")) {
        ctx.outcome.reports.push(string_of(effects.get("report")));
    }
    let delegated: Vec<(String, String)> = effects
        .get("delegate")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    (
                        string_of(item.get("treeId")),
                        string_of(item.get("instruction")),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    for (tree_id, instruction) in &delegated {
        ctx.outcome
            .context
            .push(delegation_line(ctx.options, tree_id, instruction));
    }

    let checks = checks.to_vec();
    let owed_trees = strings_in(effects.get("trees"));
    let set = effects
        .get("set")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let step_id = step_id.to_string();
    update_turn_of(ctx, move |record| {
        for check in checks {
            if !record.checks_owed.contains(&check) {
                record.checks_owed.push(check);
            }
        }
        for tree_id in owed_trees {
            if !record.trees_owed.contains(&tree_id) {
                record.trees_owed.push(tree_id);
            }
        }
        for (key, value) in set {
            record.values.insert(key, value);
        }
        for (tree_id, instruction) in delegated {
            record.delegations.push(TurnDelegation {
                tree_id,
                instruction,
                from_step: step_id.clone(),
                satisfied: false,
            });
        }
    })
}

async fn resolve_override_or_floor(
    ctx: &LaneContext<'_>,
    step: &FlowStep,
    raw: &TerminalAction,
    lowest_confidence: Option<f64>,
    graph: &TreeGraph,
    state: &State,
) -> LaneStep<(TerminalAction, &'static str, String)> {
    let scope = scope_of(ctx);
    let chosen = step
        .overrides
        .iter()
        .flatten()
        .find(|candidate| when_holds(Some(&candidate.when), &scope));

    if let Some(override_) = chosen
        && override_.action != raw.label
    {
        let resolved = action_by_label(graph, &override_.action, state).await?;
        let reason = override_
            .reason
            .as_deref()
            .filter(|r| !r.is_empty())
            .unwrap_or("a flow override");
        let note = format!(
            "{}: {} - {reason} overrides the tree's action.",
            step.label, resolved.label
        );
        return Ok((resolved, "override", note));
    }

    if chosen.is_none()
        && let Some(floor) = &step.confidence_floor
        && floor.applies_to.contains(&raw.label)
        && let Some(lowest) = lowest_confidence
        && lowest < floor.floor
        && floor.action != raw.label
    {
        let resolved = action_by_label(graph, &floor.action, state).await?;
        let note = format!(
            "{}: {} - the tree chose {} at {}, below the confidence floor {}.",
            step.label,
            resolved.label,
            raw.label,
            number_to_string(lowest),
            number_to_string(floor.floor)
        );
        return Ok((resolved, "floor", note));
    }

    Ok((raw.clone(), "tree", String::new()))
}

fn status_text(status: RunStatus) -> &'static str {
    match status {
        RunStatus::Completed => "completed",
        RunStatus::MaxStepsExceeded => "max_steps_exceeded",
        RunStatus::Error => "error",
    }
}

fn write_decision_record(
    ctx: &LaneContext,
    step_id: &str,
    tree_id: &str,
    result: &RunResult,
    action: &TerminalAction,
) -> LaneStep<()> {
    let first = ctx
        .flow
        .steps("UserPromptSubmit")
        .iter()
        .find(|candidate| candidate.kind == "tree");
    if ctx.event != "UserPromptSubmit" || first.map(|step| step.id.as_str()) != Some(step_id) {
        return Ok(());
    }
    let path = turn_decision_path(&ctx.options.temp_dir, &ctx.session_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| LaneError::Other(error.to_string()))?;
    }
    let context = if action.context.is_empty() {
        Value::Null
    } else {
        Value::String(action.context.clone())
    };
    let record = json!({
        "treeId": tree_id,
        "sessionId": ctx.session_id,
        "status": status_text(result.status),
        "finalAction": action.label,
        "directive": action.directive,
        "decisionPath": result.decision_path,
        "confidence": result.lowest_confidence,
        "context": context,
        "checks": action.checks,
        "error": Value::Null,
        "decidedAt": iso_now(),
    });
    fs::write(
        &path,
        serde_json::to_string_pretty(&record).unwrap_or_default(),
    )
    .map_err(|error| LaneError::Other(error.to_string()))
}

async fn run_tree_step(ctx: &mut LaneContext<'_>, step: &FlowStep) -> LaneStep<()> {
    let started = Instant::now();
    let tree_id = step.tree_id.clone().unwrap_or_default();
    let Some(state) = tree_input(ctx, step)? else {
        return record_step(
            ctx,
            &step.id,
            vec![
                ("kind", json!("tree")),
                ("status", json!("skipped")),
                ("treeId", json!(tree_id)),
                (
                    "reason",
                    json!("its input command printed nothing or failed"),
                ),
                ("ms", json!(elapsed_ms(started))),
            ],
        );
    };

    let graph = load_tree(&ctx.paths.trees_dir, &tree_id).map_err(|error| {
        LaneError::failure(
            format!("tree \"{tree_id}\" does not load: {error}"),
            Some(&step.id),
        )
    })?;

    let result = run_tree(&graph, &tree_id, &state, &ctx.options.evaluator, 50).await;
    if result.status == RunStatus::Error {
        let reason = result
            .error
            .clone()
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| "evaluation error".to_string());
        return Err(LaneError::failure(
            format!("tree \"{tree_id}\" failed: {reason}"),
            Some(&step.id),
        ));
    }
    let Some(raw) = result.terminal_action.clone() else {
        return Err(LaneError::failure(
            format!("tree \"{tree_id}\" ended without reaching an action"),
            Some(&step.id),
        ));
    };

    let (resolved, resolved_by, note) =
        resolve_override_or_floor(ctx, step, &raw, result.lowest_confidence, &graph, &state)
            .await?;

    let mut shown = result.clone();
    shown.terminal_action = Some(resolved.clone());
    ctx.outcome.context.push(shown.report());
    if !note.is_empty() {
        ctx.outcome.context.push(note);
    }

    apply_action(ctx, &step.id, &resolved.checks, resolved.effects.as_ref())?;

    let usage = evaluator_usage(&result.history);
    let record = json!({
        "event": ctx.event,
        "kind": "tree",
        "status": "completed",
        "treeId": tree_id,
        "action": resolved.label,
        "rawAction": raw.label,
        "resolvedBy": resolved_by,
        "confidence": result.lowest_confidence,
        "outcome": resolved.outcome,
        "evaluatorModel": usage.model,
        "evaluatorCalls": usage.calls,
        "evaluatorTokens": usage.tokens,
        "ms": elapsed_ms(started),
    });
    let mut run = Map::new();
    run.insert("treeId".to_string(), json!(tree_id));
    run.insert(
        "outcome".to_string(),
        json!(format!("Final Action: {}", resolved.label)),
    );
    run.insert("via".to_string(), json!("hook"));
    run.insert("path".to_string(), json!(result.decision_path));
    run.insert("state".to_string(), json!(state));
    if let Some(effects) = &resolved.effects {
        run.insert("effects".to_string(), json!(effects));
    }
    let step_id = step.id.clone();
    update_turn_of(ctx, move |turn| {
        turn.steps.insert(step_id, record);
        turn.tree_runs.push(Value::Object(run));
    })?;

    write_decision_record(ctx, &step.id, &tree_id, &result, &resolved)
}

fn run_agent_tree_step(ctx: &mut LaneContext, step: &FlowStep) -> LaneStep<()> {
    let tree_id = step.tree_id.clone().unwrap_or_default();
    let instruction = step.instruction.clone().unwrap_or_default();
    ctx.outcome
        .context
        .push(delegation_line(ctx.options, &tree_id, &instruction));
    let record = json!({"event": ctx.event, "kind": "agentTree", "status": "completed", "treeId": tree_id, "ms": 0});
    let step_id = step.id.clone();
    update_turn_of(ctx, move |turn| {
        turn.delegations.push(TurnDelegation {
            tree_id,
            instruction,
            from_step: step_id.clone(),
            satisfied: false,
        });
        turn.steps.insert(step_id, record);
    })
}

fn run_command_step(ctx: &mut LaneContext, step: &FlowStep) -> LaneStep<()> {
    let started = Instant::now();
    let timeout = step_timeout(ctx.event, step.timeout_ms);
    let result = run_flow_command(
        step.command.as_deref().unwrap_or(""),
        &ctx.project_dir,
        &command_env(ctx, &step.id),
        &compact(ctx.payload),
        timeout,
    );
    let shown = if result.stderr.is_empty() {
        &result.stdout
    } else {
        &result.stderr
    };

    let mut status = "completed";
    let mut reason: Option<String> = None;
    if result.timed_out {
        status = "failed";
        reason = Some(format!("timed out after {timeout} ms"));
    } else if result.code == 2 {
        status = "blocked";
        let text = tail_lines(shown, 40);
        ctx.outcome.blocks.push(text.clone());
        reason = Some(text);
    } else if result.code != 0 {
        status = "failed";
        reason = Some(format!("exit {}: {}", result.code, tail_lines(shown, 40)));
    } else {
        merge_command_output(&mut ctx.outcome, &result.stdout);
    }

    if status == "failed" {
        let message = format!(
            "Flow step {} failed ({})",
            step.id,
            reason.clone().unwrap_or_default()
        );
        if step.required == Some(true) {
            ctx.outcome.blocks.push(message);
        } else {
            ctx.outcome.reports.push(message);
        }
    }

    let mut fields = vec![("kind", json!("command")), ("status", json!(status))];
    if let Some(reason) = reason {
        fields.push(("reason", json!(reason)));
    }
    fields.push(("ms", json!(elapsed_ms(started))));
    record_step(ctx, &step.id, fields)
}

fn relative_to(base: &Path, target: &Path) -> String {
    let base: Vec<Component> = base.components().collect();
    let target: Vec<Component> = target.components().collect();
    let shared = base.iter().zip(&target).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".to_string(); base.len() - shared];
    parts.extend(
        target[shared..]
            .iter()
            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

fn run_owed_checks(ctx: &mut LaneContext, step: &FlowStep) -> LaneStep<()> {
    let started = Instant::now();
    let owed = read_turn_of(ctx).checks_owed;
    let mut ran: Vec<String> = Vec::new();
    let empty = IndexMap::new();
    let checks = ctx.flow.checks.as_ref().unwrap_or(&empty);

    for name in owed {
        let Some(check) = checks.get(&name) else {
            continue;
        };
        if check.event != ctx.event
            || !matcher_accepts(check.matcher.as_deref(), ctx.payload.get("tool_name"))
        {
            continue;
        }
        ran.push(name.clone());

        let target = match ctx
            .payload
            .get("tool_input")
            .and_then(|input| input.get("file_path"))
            .and_then(Value::as_str)
        {
            Some(file_path) => relative_to(&ctx.project_dir, Path::new(file_path)),
            None => String::new(),
        };

        let mut env = command_env(ctx, &step.id);
        env.insert("ROUTE_CHECK_FILE".to_string(), target.clone());
        let timeout = step_timeout(ctx.event, check.timeout_ms);
        let result = run_flow_command(
            &check.command,
            &ctx.project_dir,
            &env,
            &compact(ctx.payload),
            timeout,
        );

        if ctx.event == "Stop" && (result.code != 0 || result.timed_out) {
            ctx.outcome.blocks.push(format!(
                "Route check {name} failed (exit {}):\n{}",
                result.code,
                tail_lines(&format!("{}{}", result.stdout, result.stderr), 40)
            ));
            continue;
        }
        if result.timed_out || (result.code != 0 && result.code != 2) {
            let failure = if result.timed_out {
                format!("timed out after {timeout} ms")
            } else {
                let shown = if result.stderr.is_empty() {
                    &result.stdout
                } else {
                    &result.stderr
                };
                format!("exit {}: {}", result.code, tail_lines(shown, 40))
            };
            ctx.outcome
                .reports
                .push(format!("Route check {name} failed ({failure})"));
            continue;
        }

        let mut probe = LaneOutcome::default();
        merge_command_output(&mut probe, &result.stdout);
        if result.code == 2 {
            let text = tail_lines(&result.stderr, 40);
            probe.blocks.push(if text.is_empty() {
                "blocked".to_string()
            } else {
                text
            });
        }
        for blocked in &probe.blocks {
            ctx.outcome
                .blocks
                .push(format!("Route check {name}: {blocked}"));
        }
        if ctx.event == "PostToolUse" && !probe.context.is_empty() {
            ctx.outcome.context.push(format!(
                "Route check {name} on {target}:\n{}",
                probe.context.join("\n\n")
            ));
        } else {
            ctx.outcome.context.extend(probe.context);
        }
        ctx.outcome.reports.extend(probe.reports);
        ctx.outcome.suppressed_reports += probe.suppressed_reports;
        for (key, value) in probe.values {
            ctx.outcome.values.insert(key, value);
        }
        if probe.stop_reason.is_some() {
            ctx.outcome.stop_reason = probe.stop_reason;
        }
    }

    let reason = if ran.is_empty() {
        "none owed".to_string()
    } else {
        ran.join(", ")
    };
    record_step(
        ctx,
        &step.id,
        vec![
            ("kind", json!("owedChecks")),
            ("status", json!("completed")),
            ("reason", json!(reason)),
            ("ms", json!(elapsed_ms(started))),
        ],
    )
}

fn run_tree_report(ctx: &mut LaneContext, step: &FlowStep) -> LaneStep<()> {
    let record = read_turn_of(ctx);
    let fresh = record
        .tree_runs
        .iter()
        .skip(record.reported_runs.unwrap_or(0));
    let mut signifiers: Vec<String> = Vec::new();
    for run in fresh {
        let signifier = format!(
            "[TreeJev: {} | {}]",
            string_of(run.get("treeId")),
            string_of(run.get("outcome"))
        );
        if !signifiers.contains(&signifier) {
            signifiers.push(signifier);
        }
    }
    if ctx.flow.report_trees == Some(true) && !signifiers.is_empty() {
        ctx.outcome.reports.push(signifiers.join("\n"));
    }
    let entry = json!({"event": ctx.event, "kind": "treeReport", "status": "completed", "ms": 0});
    let step_id = step.id.clone();
    update_turn_of(ctx, move |turn| {
        turn.reported_runs = Some(turn.tree_runs.len());
        turn.steps.insert(step_id, entry);
    })
}

fn texts_of(value: &Value) -> Vec<String> {
    match value {
        Value::String(text) => vec![text.clone()],
        Value::Array(items) => items.iter().flat_map(texts_of).collect(),
        Value::Object(fields) => fields.values().flat_map(texts_of).collect(),
        _ => Vec::new(),
    }
}

fn graph_loader(paths: &ProjectPaths) -> impl Fn(&str) -> Option<TreeGraph> + '_ {
    move |tree_id: &str| load_tree(&paths.trees_dir, tree_id).ok()
}

fn log_tool_tree_runs(ctx: &mut LaneContext) -> LaneStep<()> {
    let Some(tool_name) = ctx.payload.get("tool_name").and_then(Value::as_str) else {
        return Ok(());
    };
    if !tool_name.starts_with("mcp__treejev__") {
        return Ok(());
    }
    let response = ctx
        .payload
        .get("tool_response")
        .cloned()
        .unwrap_or_else(|| json!(""));
    let texts = texts_of(&response);
    let runs: Vec<(String, String)> = texts
        .iter()
        .flat_map(|text| parse_tree_runs(text))
        .collect();
    if runs.is_empty() {
        return Ok(());
    }
    let hook_trees: HashSet<String> = hook_run_trees(ctx.flow, &graph_loader(&ctx.paths))
        .into_iter()
        .collect();
    for (tree_id, effects) in texts.iter().flat_map(|text| parse_report_effects(text)) {
        if hook_trees.contains(&tree_id) {
            continue;
        }
        let mut action_effects: IndexMap<String, Value> = match effects {
            Value::Object(fields) => fields.into_iter().collect(),
            _ => IndexMap::new(),
        };
        let checks = strings_in(action_effects.shift_remove("checks").as_ref());
        apply_action(
            ctx,
            &format!("tool:{tree_id}"),
            &checks,
            Some(&action_effects),
        )?;
    }
    let given = ctx
        .payload
        .get("tool_input")
        .and_then(|input| input.get("state"))
        .filter(|state| state.is_object())
        .cloned();
    let state = if runs.len() == 1 { given } else { None };
    update_turn_of(ctx, move |record| {
        for (tree_id, outcome) in &runs {
            let mut entry = Map::new();
            entry.insert("treeId".to_string(), json!(tree_id));
            entry.insert("outcome".to_string(), json!(outcome));
            entry.insert("via".to_string(), json!("tool"));
            if let Some(state) = &state {
                entry.insert("state".to_string(), state.clone());
            }
            record.tree_runs.push(Value::Object(entry));
        }
        for delegation in &mut record.delegations {
            if runs
                .iter()
                .any(|(tree_id, _)| *tree_id == delegation.tree_id)
            {
                delegation.satisfied = true;
            }
        }
    })
}

fn missed_delegation(ctx: &mut LaneContext) -> LaneStep<bool> {
    let Some(first) = read_turn_of(ctx)
        .delegations
        .into_iter()
        .find(|delegation| !delegation.satisfied)
    else {
        return Ok(false);
    };
    let reason = format!(
        "Tree {} was handed to the agent ({}) and was not run. Work is stopped until the flow is fixed.",
        first.tree_id, first.instruction
    );
    ctx.outcome.stop_reason = Some(reason.clone());
    update_turn_of(ctx, move |record| {
        record.halted = Some(TurnHalt {
            reason,
            event: "Stop".to_string(),
            step_id: Some(first.from_step),
        });
    })?;
    Ok(true)
}

async fn run_step(ctx: &mut LaneContext<'_>, step: &FlowStep) -> LaneStep<()> {
    match step.kind.as_str() {
        "tree" => run_tree_step(ctx, step).await,
        "agentTree" => run_agent_tree_step(ctx, step),
        "command" => run_command_step(ctx, step),
        "owedChecks" => run_owed_checks(ctx, step),
        "treeReport" => run_tree_report(ctx, step),
        _ => Ok(()),
    }
}

async fn run_lane_steps(ctx: &mut LaneContext<'_>) -> LaneStep<()> {
    if ctx.event == "SessionStart" && ctx.flow.inject_instructions == Some(true) {
        let text = render_flow_instructions(ctx.flow, &graph_loader(&ctx.paths));
        ctx.outcome.context.push(text);
    }
    if ctx.event == "PostToolUse" {
        log_tool_tree_runs(ctx)?;
    }
    if ctx.event == "Stop" && missed_delegation(ctx)? {
        return Ok(());
    }

    let flow = ctx.flow;
    for step in flow.steps(ctx.event) {
        if !matcher_accepts(step.matcher.as_deref(), ctx.payload.get("tool_name")) {
            continue;
        }
        if !when_holds(step.when.as_ref(), &scope_of(ctx)) {
            let reason = format!(
                "when {} did not hold",
                serde_json::to_string(&step.when).unwrap_or_default()
            );
            record_step(
                ctx,
                &step.id,
                vec![
                    ("kind", json!(step.kind)),
                    ("status", json!("skipped")),
                    ("reason", json!(reason)),
                    ("ms", json!(0)),
                ],
            )?;
            continue;
        }
        if step.owed == Some(true) {
            let tree_id = step.owed_tree().unwrap_or_default().to_string();
            if !read_turn_of(ctx).trees_owed.contains(&tree_id) {
                let reason = format!(
                    "no action this turn owed tree {}",
                    step.owed_tree().unwrap_or("undefined")
                );
                record_step(
                    ctx,
                    &step.id,
                    vec![
                        ("kind", json!(step.kind)),
                        ("status", json!("skipped")),
                        ("reason", json!(reason)),
                        ("ms", json!(0)),
                    ],
                )?;
                continue;
            }
        }
        match run_step(ctx, step).await {
            Ok(()) => {}
            Err(LaneError::Other(message)) => {
                return Err(LaneError::failure(
                    format!("step \"{}\" threw: {message}", step.id),
                    Some(&step.id),
                ));
            }
            Err(failure) => return Err(failure),
        }
    }

    if !ctx.outcome.values.is_empty() {
        let values = ctx.outcome.values.clone();
        update_turn_of(ctx, move |record| {
            for (key, value) in values {
                record.values.insert(key, value);
            }
        })?;
    }
    Ok(())
}

fn output_keys(output: &Value) -> String {
    let keys: Vec<&str> = output
        .as_object()
        .map(|fields| fields.keys().map(String::as_str).collect())
        .unwrap_or_default();
    if keys.is_empty() {
        "none".to_string()
    } else {
        keys.join(",")
    }
}

async fn run_lane_inner(
    payload: &Value,
    options: &LaneOptions,
    event: &'static str,
    project_dir: &Path,
    session_id: &str,
    flow_slot: &mut Option<FlowDocument>,
) -> LaneStep<(Value, LaneOutcome)> {
    let paths = project_paths(project_dir);
    let flow = resolve_flow(&paths, options)?;
    *flow_slot = Some(flow.clone());
    let lookup = ProjectLookup {
        paths: &paths,
        plugins_file: &options.plugins_file,
    };
    let report = validate_flow(&flow, &lookup);
    if !report.valid {
        return Err(LaneError::failure(
            format!(
                "flow \"{}\" is invalid: {}",
                flow.id,
                report.errors.join("; ")
            ),
            None,
        ));
    }

    let mut plugin_env = IndexMap::new();
    for plugin in flow.plugins.iter().flatten() {
        let resolved = resolve_plugin_path(plugin, project_dir, &options.plugins_file)
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| "null".to_string());
        plugin_env.insert(plugin_env_name(plugin), resolved);
    }

    let prompt = payload.get("prompt").and_then(Value::as_str).unwrap_or("");
    if event == "UserPromptSubmit" {
        start_turn(&options.global_dir, project_dir, session_id, prompt)?;
    }
    if event == "UserPromptSubmit" && options.resuming {
        update_turn(&options.global_dir, project_dir, session_id, |record| {
            record.resumed = Some(true)
        })?;
    }

    let mut lane_payload = payload.clone();
    if event == "Stop" && payload.get("stop_hook_active") == Some(&Value::Bool(true)) {
        let current = read_turn(&options.global_dir, project_dir, session_id);
        if current.resumed == Some(true)
            && !current
                .events
                .iter()
                .any(|recorded| recorded.event == "Stop")
            && let Some(fields) = lane_payload.as_object_mut()
        {
            fields.insert("stop_hook_active".to_string(), Value::Bool(false));
        }
    }

    let started = Instant::now();
    let mut ctx = LaneContext {
        event,
        flow: &flow,
        payload: &lane_payload,
        project_dir: project_dir.to_path_buf(),
        paths: paths.clone(),
        session_id: session_id.to_string(),
        options,
        outcome: LaneOutcome::default(),
        plugin_env,
    };
    run_lane_steps(&mut ctx).await?;

    let active = lane_payload.get("stop_hook_active") == Some(&Value::Bool(true));
    let output = if options.agent == "agy" {
        to_antigravity_hook_output(event, &ctx.outcome, active)
    } else {
        to_hook_output(event, &ctx.outcome, active)
    };
    let entry = TurnEventRecord {
        event: event.to_string(),
        at: iso_now(),
        ms: elapsed_ms(started),
        result: output_keys(&output),
    };
    update_turn(
        &options.global_dir,
        project_dir,
        session_id,
        move |record| record.events.push(entry),
    )?;
    Ok((output, ctx.outcome))
}

struct LaneFailure<'a> {
    event: &'a str,
    reason: String,
    step_id: Option<String>,
    where_: String,
}

fn enter_repair_after(
    options: &LaneOptions,
    project_dir: &Path,
    session_id: &str,
    payload: &Value,
    flow: Option<&FlowDocument>,
    failure: &LaneFailure,
) -> Result<()> {
    let details = RepairDetails {
        reason: format!("{} (in {})", failure.reason, failure.where_),
        event: failure.event.to_string(),
        step_id: failure.step_id.clone(),
        step_ids: flow.map(all_step_ids).unwrap_or_default(),
        prompt: payload
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::to_string),
        project_dir: project_dir.to_path_buf(),
    };
    enter_repair(&options.global_dir, session_id, &details, now_ms())?;
    let halt = TurnHalt {
        reason: failure.reason.clone(),
        event: failure.event.to_string(),
        step_id: failure.step_id.clone(),
    };
    update_turn(
        &options.global_dir,
        project_dir,
        session_id,
        move |record| record.halted = Some(halt),
    )?;
    Ok(())
}

pub async fn run_lane(payload: &Value, options: &LaneOptions) -> LaneResult {
    let named = payload
        .get("hook_event_name")
        .and_then(Value::as_str)
        .unwrap_or("");
    let event: &'static str = FLOW_EVENTS
        .iter()
        .find(|candidate| **candidate == named)
        .copied()
        .unwrap_or("UserPromptSubmit");
    let working = match payload
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|cwd| !cwd.is_empty() && Path::new(cwd).exists())
    {
        Some(cwd) => PathBuf::from(cwd),
        None => std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
    };
    let project_dir = project_root_for(&working);
    let session_id = payload
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .unwrap_or("unknown")
        .to_string();

    let prompt = payload.get("prompt").and_then(Value::as_str).unwrap_or("");
    if event == "UserPromptSubmit" && prompt.trim_start().starts_with("<task-notification>") {
        return LaneResult {
            output: json!({}),
            failed: false,
        };
    }
    if event == "UserPromptSubmit" && !options.resuming {
        clear_repair(&options.global_dir, &session_id);
    }

    let mut flow: Option<FlowDocument> = None;
    match run_lane_inner(
        payload,
        options,
        event,
        &project_dir,
        &session_id,
        &mut flow,
    )
    .await
    {
        Ok((output, _)) => LaneResult {
            output,
            failed: false,
        },
        Err(error) => {
            let (reason, step_id) = match error {
                LaneError::Failure { message, step_id } => (message, step_id),
                LaneError::Other(message) => (message, None),
            };
            let where_ = match &step_id {
                Some(id) => format!("{event} step \"{id}\""),
                None => event.to_string(),
            };
            let output = repair_output(event, &format!("{reason} (in {where_})"), &options.agent);
            let failure = LaneFailure {
                event,
                reason,
                step_id,
                where_,
            };
            let _ = enter_repair_after(
                options,
                &project_dir,
                &session_id,
                payload,
                flow.as_ref(),
                &failure,
            );
            LaneResult {
                output,
                failed: true,
            }
        }
    }
}

fn failure_of(error: LaneError, event: &str) -> FlowFailure {
    let (reason, step_id) = match error {
        LaneError::Failure { message, step_id } => (message, step_id),
        LaneError::Other(message) => (message, None),
    };
    FlowFailure {
        reason,
        event: event.to_string(),
        step_id,
    }
}

pub async fn run_lane_in_process(
    event: &'static str,
    payload: &Value,
    project_dir: &Path,
    session_id: &str,
    options: &LaneOptions,
) -> std::result::Result<LaneOutcome, FlowFailure> {
    let mut flow: Option<FlowDocument> = None;
    match run_lane_inner(payload, options, event, project_dir, session_id, &mut flow).await {
        Ok((_, outcome)) => Ok(outcome),
        Err(error) => {
            let failure = failure_of(error, event);
            let halt = TurnHalt {
                reason: failure.reason.clone(),
                event: event.to_string(),
                step_id: failure.step_id.clone(),
            };
            let _ = update_turn(
                &options.global_dir,
                project_dir,
                session_id,
                move |record| record.halted = Some(halt),
            );
            Err(failure)
        }
    }
}

fn unfilled_text(tree_id: &str, graph: &TreeGraph, given: &State) -> Option<String> {
    let missing: Vec<&String> = graph
        .global_state
        .keys()
        .filter(|key| given.get(*key).is_none_or(Value::is_null))
        .collect();
    if missing.is_empty() {
        return None;
    }
    let mut lines = vec![
        format!("[TreeJev: {tree_id} | Not run: state incomplete]"),
        "Directive: The tree was not run. Give every field below, filled from this case as its description says, and run the tree again; a field left out would be decided on its description instead of a fact.".to_string(),
    ];
    for key in missing {
        let meaning = match graph.global_state.get(key) {
            Some(Value::String(text)) => text.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        };
        lines.push(format!("- {key}: {meaning}"));
    }
    Some(lines.join("\n"))
}

fn record_agent_tree_run(
    ctx: &mut LaneContext,
    tree_id: &str,
    action: &TerminalAction,
    state: &State,
) -> LaneStep<()> {
    let hook_trees = hook_run_trees(ctx.flow, &graph_loader(&ctx.paths));
    if !hook_trees.iter().any(|known| known == tree_id) {
        apply_action(
            ctx,
            &format!("tool:{tree_id}"),
            &action.checks,
            action.effects.as_ref(),
        )?;
    }
    let mut entry = Map::new();
    entry.insert("treeId".to_string(), json!(tree_id));
    entry.insert(
        "outcome".to_string(),
        json!(format!("Final Action: {}", action.label)),
    );
    entry.insert("via".to_string(), json!("tool"));
    entry.insert("state".to_string(), json!(state));
    let tree_id = tree_id.to_string();
    update_turn_of(ctx, move |record| {
        record.tree_runs.push(Value::Object(entry));
        for delegation in &mut record.delegations {
            if delegation.tree_id == tree_id {
                delegation.satisfied = true;
            }
        }
    })
}

async fn agent_tree_text(
    ctx: &mut LaneContext<'_>,
    tree_id: &str,
    state: &State,
    units: Option<&[Value]>,
) -> LaneStep<AgentTreeRun> {
    let refused = |text: String| AgentTreeRun {
        text,
        is_error: true,
        reports: Vec::new(),
    };
    let graph = match load_tree(&ctx.paths.trees_dir, tree_id) {
        Ok(graph) => graph,
        Err(error) => {
            return Ok(refused(format!(
                "Error evaluating tree \"{tree_id}\": {error}"
            )));
        }
    };
    let (given, unreadable) = read_file_fields(state);
    if !unreadable.is_empty() {
        let mut lines = vec![
            format!("[TreeJev: {tree_id} | Not run: file unreadable]"),
            "Directive: The tree was not run. Each field below names a file that could not be read. Write the file, or give the right path, and run the tree again.".to_string(),
        ];
        lines.extend(unreadable);
        return Ok(refused(lines.join("\n")));
    }
    if let Some(units) = units {
        let report = run_tree_over_units(
            &graph,
            tree_id,
            units,
            &given,
            &ctx.options.evaluator,
            50,
            8,
        )
        .await?;
        let listed = serde_json::to_string_pretty(&report.to_json()).unwrap_or_default();
        return Ok(AgentTreeRun {
            text: format!("{}\n{listed}", report.header()),
            is_error: false,
            reports: Vec::new(),
        });
    }
    if let Some(text) = unfilled_text(tree_id, &graph, &given) {
        return Ok(refused(text));
    }
    let result = run_tree(&graph, tree_id, &given, &ctx.options.evaluator, 50).await;
    if result.status == RunStatus::Error {
        return Ok(refused(format!(
            "Traversal execution error: {}",
            result.error.clone().unwrap_or_default()
        )));
    }
    if let Some(action) = &result.terminal_action {
        record_agent_tree_run(ctx, tree_id, action, &given)?;
    }
    let mut parts = vec![result.report()];
    parts.extend(ctx.outcome.context.iter().cloned());
    parts.extend(
        ctx.outcome
            .blocks
            .iter()
            .map(|block| format!("Blocked: {block}")),
    );
    Ok(AgentTreeRun {
        text: parts.join("\n"),
        is_error: false,
        reports: ctx.outcome.reports.clone(),
    })
}

pub async fn run_agent_tree(
    tree_id: &str,
    state: &State,
    units: Option<&[Value]>,
    project_dir: &Path,
    session_id: &str,
    options: &LaneOptions,
) -> std::result::Result<AgentTreeRun, FlowFailure> {
    let event = "PostToolUse";
    let paths = project_paths(project_dir);
    let flow = resolve_flow(&paths, options).map_err(|error| failure_of(error, event))?;
    let payload = json!({"tool_name": options.tree_tool.clone().unwrap_or_default(), "tool_input": {"tree_id": tree_id, "state": state}});
    let mut ctx = LaneContext {
        event,
        flow: &flow,
        payload: &payload,
        project_dir: project_dir.to_path_buf(),
        paths: paths.clone(),
        session_id: session_id.to_string(),
        options,
        outcome: LaneOutcome::default(),
        plugin_env: IndexMap::new(),
    };
    agent_tree_text(&mut ctx, tree_id, state, units)
        .await
        .map_err(|error| failure_of(error, event))
}
