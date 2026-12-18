//! Checking a flow against what the lane runner relies on, as TreeJev's `src/models/flow-invariants.ts`
//! does: errors make a flow unusable, warnings point at something that runs but is probably not meant.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde_json::Value;

use crate::profile::GUARD_NAMES;
use crate::trees::{ActionConfig, DecisionConfig, TreeGraph};

use super::conditions::js_regex;
use super::model::{FLOW_EVENTS, FLOW_STEP_KINDS, FlowCondition, FlowDocument, FlowWhen};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FlowValidationReport {
    pub valid: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

pub trait FlowLookup {
    fn load_tree(&self, tree_id: &str) -> Result<TreeGraph, String>;
    fn resolve_plugin(&self, name: &str) -> Option<PathBuf>;
}

pub fn collect_actions(graph: &TreeGraph) -> Vec<(String, ActionConfig)> {
    let mut actions = Vec::new();
    for node in graph.nodes.values() {
        match &node.config {
            DecisionConfig::Action(config) => actions.push((node.label.clone(), config.clone())),
            DecisionConfig::Encapsulator(config) => {
                if let Some(subgraph) = &config.subgraph {
                    actions.extend(collect_actions(subgraph));
                }
            }
            _ => {}
        }
    }
    actions
}

pub fn step_id_of_path(condition_path: &str) -> Option<String> {
    let rest = condition_path.strip_prefix("turn.steps.")?;
    let id = rest.split('.').next().unwrap_or("");
    if id.is_empty() {
        return None;
    }
    Some(id.to_string())
}

const TOOL_EVENTS: [&str; 2] = ["PreToolUse", "PostToolUse"];

fn conditions_of(when: Option<&FlowWhen>) -> Vec<&FlowCondition> {
    let Some(when) = when else { return Vec::new() };
    when.all
        .iter()
        .flatten()
        .chain(when.any.iter().flatten())
        .collect()
}

fn is_valid_regex(pattern: &str) -> bool {
    js_regex(pattern).is_ok()
}

fn filled(text: Option<&String>) -> bool {
    text.is_some_and(|t| !t.is_empty())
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

fn effect<'a>(action: &'a ActionConfig, key: &str) -> Option<&'a Value> {
    action.effects.as_ref().and_then(|effects| effects.get(key))
}

fn effect_trees(action: &ActionConfig) -> Vec<String> {
    effect(action, "trees")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn effect_delegates(action: &ActionConfig) -> Vec<String> {
    effect(action, "delegate")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("treeId").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn validate_flow(flow: &FlowDocument, lookup: &dyn FlowLookup) -> FlowValidationReport {
    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    if flow.id.is_empty() || flow.name.is_empty() {
        errors.push("Flow needs an id and a name".to_string());
    }
    if flow.lanes.is_empty() {
        errors.push("Flow has no lanes".to_string());
        return FlowValidationReport {
            valid: false,
            errors,
            warnings,
        };
    }

    for lane_name in flow.lanes.keys() {
        if !FLOW_EVENTS.contains(&lane_name.as_str()) {
            errors.push(format!(
                "Lane \"{lane_name}\" is not a hook event ({})",
                FLOW_EVENTS.join(", ")
            ));
        }
    }

    for plugin in flow.plugins.iter().flatten() {
        if lookup.resolve_plugin(plugin).is_none() {
            errors.push(format!(
                "Plugin \"{plugin}\" is not installed for this project"
            ));
        }
    }

    let empty = indexmap::IndexMap::new();
    let checks = flow.checks.as_ref().unwrap_or(&empty);
    for (name, check) in checks {
        if !FLOW_EVENTS.contains(&check.event.as_str()) {
            errors.push(format!(
                "Check \"{name}\" has unknown event \"{}\"",
                check.event
            ));
        }
        if check.command.is_empty() {
            errors.push(format!("Check \"{name}\" has no command"));
        }
        if let Some(matcher) = &check.matcher {
            if !TOOL_EVENTS.contains(&check.event.as_str()) {
                errors.push(format!("Check \"{name}\" has a matcher, which only PreToolUse and PostToolUse checks can use"));
            }
            if !is_valid_regex(matcher) {
                errors.push(format!(
                    "Check \"{name}\" has an invalid matcher regex \"{matcher}\""
                ));
            }
        }
    }

    let mut seen_ids: HashMap<String, usize> = HashMap::new();
    let mut owed_check_events: HashSet<&str> = HashSet::new();
    let mut owned_checks: Vec<(String, String)> = Vec::new();
    let mut owed_trees: Vec<(String, String)> = Vec::new();
    let mut owed_tree_steps: Vec<(String, String)> = Vec::new();
    let trees_showing_context: HashSet<&str> = FLOW_EVENTS
        .iter()
        .filter(|event| **event != "Stop")
        .flat_map(|event| {
            flow.steps(event)
                .iter()
                .filter_map(|step| step.tree_id.as_deref())
        })
        .collect();
    let mut order = 0usize;

    for event in FLOW_EVENTS {
        for step in flow.steps(event) {
            order += 1;
            let where_ = format!("{event} step \"{}\"", step.id);

            if step.id.is_empty() {
                errors.push(format!("{event} has a step without an id"));
                continue;
            }
            if seen_ids.contains_key(&step.id) {
                errors.push(format!("Step id \"{}\" is used more than once", step.id));
            }
            if !FLOW_STEP_KINDS.contains(&step.kind.as_str()) {
                errors.push(format!("{where_} has unknown kind \"{}\"", step.kind));
            }
            if let Some(matcher) = &step.matcher {
                if !TOOL_EVENTS.contains(&event) {
                    errors.push(format!("{where_} has a matcher, which only PreToolUse and PostToolUse steps can use"));
                }
                if !is_valid_regex(matcher) {
                    errors.push(format!(
                        "{where_} has an invalid matcher regex \"{matcher}\""
                    ));
                }
            }

            for condition in conditions_of(step.when.as_ref()) {
                let path = &condition.path;
                if !(path.starts_with("turn.steps.")
                    || path.starts_with("turn.values.")
                    || path.starts_with("payload."))
                {
                    errors.push(format!("{where_} reads \"{path}\", which is neither turn.steps.*, turn.values.* nor payload.*"));
                }
                if let Some(pattern) = &condition.matches
                    && !is_valid_regex(pattern)
                {
                    errors.push(format!("{where_} has an invalid regex \"{pattern}\""));
                }
                if let Some(reads) = step_id_of_path(path)
                    && !seen_ids.contains_key(&reads)
                {
                    warnings.push(format!(
                        "{where_} reads step \"{reads}\", which does not run before it"
                    ));
                }
            }

            if step.kind == "treeReport" && event != "Stop" {
                errors.push(format!(
                    "{where_} is a treeReport, which only the Stop lane can hold"
                ));
            }
            if step.kind == "owedChecks" {
                owed_check_events.insert(event);
            }
            if step.kind == "command" && !filled(step.command.as_ref()) {
                errors.push(format!("{where_} has no command"));
            }
            if step.kind == "agentTree" && !filled(step.instruction.as_ref()) {
                errors.push(format!("{where_} has no instruction for the agent"));
            }
            if step.kind == "tree"
                && let Some(input) = &step.input
                && input.from == "command"
                && !filled(input.command.as_ref())
            {
                errors.push(format!(
                    "{where_} reads its input from a command but names none"
                ));
            }
            for (action, names) in step.guardrails.iter().flatten() {
                let declared = |name: &str| {
                    flow.unit_checks
                        .as_ref()
                        .is_some_and(|checks| checks.contains_key(name))
                };
                for name in names
                    .iter()
                    .filter(|name| !GUARD_NAMES.contains(&name.as_str()) && !declared(name))
                {
                    errors.push(format!(
                        "{where_} gives action \"{action}\" the guardrail \"{name}\", which is not one of {} and not a unit check the flow declares",
                        GUARD_NAMES.join(", ")
                    ));
                }
            }
            if step.guardrails.is_some() && step.writes.is_none() {
                errors.push(format!(
                    "{where_} chooses guardrails but names no writing actions"
                ));
            }
            let owed = step.owed == Some(true);
            if owed && step.kind != "tree" {
                errors.push(format!(
                    "{where_} is marked owed, which only a tree step can be"
                ));
            }
            if owed
                && step.kind == "tree"
                && let Some(tree_id) = step.owed_tree()
            {
                owed_tree_steps.push((tree_id.to_string(), where_.clone()));
            }
            if step.stands_for.is_some() && !owed {
                errors.push(format!(
                    "{where_} stands for an owed tree but is not marked owed"
                ));
            }

            if step.kind == "tree" || step.kind == "agentTree" {
                match step.tree_id.as_ref().filter(|t| !t.is_empty()) {
                    None => errors.push(format!("{where_} names no tree")),
                    Some(tree_id) => {
                        match lookup.load_tree(tree_id) {
                            Err(error) => {
                                let error = if error.is_empty() {
                                    "not found".to_string()
                                } else {
                                    error
                                };
                                errors.push(format!("{where_} names tree \"{tree_id}\", which does not load: {error}"));
                            }
                            Ok(graph) => {
                                let actions = collect_actions(&graph);
                                let labels: HashSet<&str> =
                                    actions.iter().map(|(label, _)| label.as_str()).collect();
                                for override_ in step.overrides.iter().flatten() {
                                    if !labels.contains(override_.action.as_str()) {
                                        errors.push(format!(
                                        "{where_} overrides to \"{}\", which is not an action of tree \"{tree_id}\"",
                                        override_.action
                                    ));
                                    }
                                }
                                if let Some(floor) = &step.confidence_floor
                                    && !labels.contains(floor.action.as_str())
                                {
                                    errors.push(format!(
                                    "{where_} has a confidence floor action \"{}\", which is not an action of tree \"{tree_id}\"",
                                    floor.action
                                ));
                                }
                                for (label, action) in &actions {
                                    let source = format!("tree \"{tree_id}\" action \"{label}\"");
                                    for check_name in action.checks.iter().flatten() {
                                        owned_checks.push((check_name.clone(), source.clone()));
                                    }
                                    for owed_tree in effect_trees(action) {
                                        owed_trees.push((owed_tree, source.clone()));
                                    }
                                    for delegated in effect_delegates(action) {
                                        if lookup.load_tree(&delegated).is_err() {
                                            errors.push(format!(
                                            "{where_} can reach action \"{label}\", which hands the agent tree \"{delegated}\", which does not load"
                                        ));
                                        }
                                    }
                                    let blocks = truthy(effect(action, "block"));
                                    if event == "SessionStart" && blocks {
                                        errors.push(format!("{where_} can reach action \"{label}\", which blocks, and SessionStart cannot block"));
                                    }
                                    let unshown = filled(action.directive.as_ref())
                                        && !blocks
                                        && !truthy(effect(action, "report"));
                                    if event == "Stop"
                                        && unshown
                                        && !trees_showing_context.contains(tree_id.as_str())
                                    {
                                        warnings.push(format!(
                                        "{where_} can reach action \"{label}\", whose directive a Stop hook never shows; give it a block or a report"
                                    ));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            seen_ids.insert(step.id.clone(), order);
        }
    }

    let registry_declared = !checks.is_empty();
    let deferred_checks = flow.deferred_checks.clone().unwrap_or_default();
    for check_name in &deferred_checks {
        if checks.contains_key(check_name) {
            errors.push(format!(
                "Check \"{check_name}\" is listed as deferred, but the flow's checks declare it"
            ));
        }
        if !owned_checks.iter().any(|(owed, _)| owed == check_name) {
            errors.push(format!(
                "Check \"{check_name}\" is listed as deferred, and no action in the flow owes it"
            ));
        }
    }
    for (check_name, source) in &owned_checks {
        match checks.get(check_name) {
            None if deferred_checks.contains(check_name) => {}
            None => {
                let message =
                    format!("Check \"{check_name}\" (from {source}) is not in the flow's checks");
                if registry_declared {
                    errors.push(message);
                } else {
                    warnings.push(message);
                }
            }
            Some(check) => {
                if !owed_check_events.contains(check.event.as_str()) {
                    errors.push(format!(
                        "Check \"{check_name}\" runs on {}, but that lane has no owedChecks step",
                        check.event
                    ));
                }
            }
        }
    }

    for tree_id in flow.agent_trees.iter().flatten() {
        if let Err(error) = lookup.load_tree(tree_id) {
            errors.push(format!(
                "The flow offers the agent tree \"{tree_id}\", which does not load: {error}"
            ));
        }
    }

    for (name, check) in flow.unit_checks.iter().flatten() {
        if GUARD_NAMES.contains(&name.as_str()) {
            errors.push(format!(
                "Unit check \"{name}\" has the name of one of the harness's own checks"
            ));
        }
        if check.measure.is_empty() {
            errors.push(format!(
                "Unit check \"{name}\" names no command that measures its facts"
            ));
        }
        match lookup.load_tree(&check.tree) {
            Err(error) => errors.push(format!(
                "Unit check \"{name}\" is judged by tree \"{}\", which does not load: {error}",
                check.tree
            )),
            Ok(graph) if graph.unit_spec.is_none() => {
                errors.push(format!(
                    "Unit check \"{name}\" is judged by tree \"{}\", which declares no unit spec",
                    check.tree
                ));
            }
            Ok(_) => {}
        }
    }

    let deferred = flow.deferred_trees.clone().unwrap_or_default();
    for tree_id in &deferred {
        if owed_tree_steps.iter().any(|(id, _)| id == tree_id) {
            errors.push(format!(
                "Tree \"{tree_id}\" is listed as deferred, but a tree step marked owed runs it"
            ));
        }
        if !owed_trees.iter().any(|(id, _)| id == tree_id) {
            errors.push(format!(
                "Tree \"{tree_id}\" is listed as deferred, and no action in the flow owes it"
            ));
        }
    }
    for (tree_id, source) in &owed_trees {
        if deferred.contains(tree_id) {
            continue;
        }
        if !owed_tree_steps.iter().any(|(id, _)| id == tree_id) {
            errors.push(format!(
                "Tree \"{tree_id}\" is owed by {source}, but no tree step marked owed runs it"
            ));
        }
    }
    for (tree_id, where_) in &owed_tree_steps {
        if !owed_trees.iter().any(|(id, _)| id == tree_id) {
            errors.push(format!("{where_} runs only when tree \"{tree_id}\" is owed, and no action in the flow owes it"));
        }
    }

    FlowValidationReport {
        valid: errors.is_empty(),
        errors,
        warnings,
    }
}
