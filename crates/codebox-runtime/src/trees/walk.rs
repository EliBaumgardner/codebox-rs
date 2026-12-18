//! Walking a tree from its root to an action, as TreeJev's `src/traversal/walker.ts` and
//! `src/mcp/runner.ts` do.

use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;

use anyhow::{Result, anyhow};
use indexmap::IndexMap;
use serde_json::{Value, json};

use super::evaluate::{ActionResult, Evaluator, StepResult, evaluate_node};
use super::js::{number_to_string, to_fixed};
use super::model::{DecisionConfig, EncapsulatorConfig, State, TreeGraph, TreeNode, UnitOutcome};

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub node_id: String,
    pub node_label: String,
    pub result: StepResult,
    pub next_child_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Completed,
    MaxStepsExceeded,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TerminalAction {
    pub node_id: String,
    pub label: String,
    pub description: String,
    pub directive: String,
    pub outcome: UnitOutcome,
    pub context: String,
    pub checks: Vec<String>,
    pub effects: Option<IndexMap<String, Value>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunResult {
    pub tree_id: String,
    pub status: RunStatus,
    pub terminal_action: Option<TerminalAction>,
    pub decision_path: Vec<String>,
    pub history: Vec<Step>,
    pub lowest_confidence: Option<f64>,
    pub error: Option<String>,
}

pub const DEFAULT_MAX_STEPS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WalkStatus {
    Running,
    Completed,
}

#[derive(Debug, Clone)]
struct ActiveSub {
    encapsulator_node_id: String,
    subgraph: TreeGraph,
    sub_state: WalkState,
    exit_node_id: Option<String>,
}

#[derive(Debug, Clone)]
struct WalkState {
    status: WalkStatus,
    current_node_id: String,
    history: Vec<Step>,
    active: Option<Box<ActiveSub>>,
}

fn merge_state(base: &State, overlay: &State) -> State {
    let mut merged = base.clone();
    for (k, v) in overlay {
        merged.insert(k.clone(), v.clone());
    }
    merged
}

fn patch_name_or_default(enc: &EncapsulatorConfig) -> String {
    enc.patch_name
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("Subpatch")
        .to_string()
}

fn find_deepest_node(graph: &TreeGraph) -> Option<String> {
    if !graph.nodes.contains_key(&graph.root_id) {
        return None;
    }

    let mut visited: HashSet<&str> = HashSet::new();
    let mut visit_order: Vec<(&str, usize)> = Vec::new();
    let mut queue: VecDeque<(&str, usize)> = VecDeque::new();

    let root = graph.root_id.as_str();
    visited.insert(root);
    visit_order.push((root, 0));
    queue.push_back((root, 0));

    while let Some((x, depth)) = queue.pop_front() {
        for edge in graph.edges.values() {
            if edge.source_id == x {
                let target = edge.target_id.as_str();
                if graph.nodes.contains_key(target) && visited.insert(target) {
                    visit_order.push((target, depth + 1));
                    queue.push_back((target, depth + 1));
                }
            }
        }
        for (id, node) in &graph.nodes {
            if node.parent_id.as_deref() == Some(x) {
                let child = id.as_str();
                if visited.insert(child) {
                    visit_order.push((child, depth + 1));
                    queue.push_back((child, depth + 1));
                }
            }
        }
    }

    let sources: HashSet<&str> = graph.edges.values().map(|e| e.source_id.as_str()).collect();
    let parents: HashSet<&str> = graph
        .nodes
        .values()
        .filter_map(|n| n.parent_id.as_deref())
        .collect();

    let mut deepest = root;
    let mut max_depth = 0usize;
    let mut is_leaf = false;

    for (id, depth) in visit_order {
        let node_is_leaf = !sources.contains(id) && !parents.contains(id);
        if depth > max_depth || (depth == max_depth && node_is_leaf && !is_leaf) {
            deepest = id;
            max_depth = depth;
            is_leaf = node_is_leaf;
        }
    }

    Some(deepest.to_string())
}

fn exit_child(graph: &TreeGraph, encapsulator_id: &str, last_sub_step: &Step) -> Option<String> {
    let key = match &last_sub_step.result {
        StepResult::Noul {
            selected_branch_key,
            ..
        }
        | StepResult::Choice {
            selected_branch_key,
            ..
        } => selected_branch_key.as_str(),
        _ => "out",
    };

    graph
        .edges
        .values()
        .find(|e| e.source_id == encapsulator_id && e.branch_key == key)
        .or_else(|| {
            graph
                .edges
                .values()
                .find(|e| e.source_id == encapsulator_id)
        })
        .map(|e| e.target_id.clone())
}

fn step<'a>(
    graph: &'a TreeGraph,
    state: &'a mut WalkState,
    evaluator: &'a Evaluator,
) -> Pin<Box<dyn Future<Output = Result<Step>> + Send + 'a>> {
    Box::pin(async move {
        if state.active.is_some() {
            return step_active_subtraversal(graph, state, evaluator).await;
        }

        let current = graph
            .nodes
            .get(&state.current_node_id)
            .ok_or_else(|| anyhow!("Node \"{}\" does not exist in tree", state.current_node_id))?;

        if let DecisionConfig::Encapsulator(enc) = &current.config {
            return start_encapsulator_traversal(graph, state, current, enc, evaluator).await;
        }

        let merged;
        let eval_state = match &current.state_context {
            Some(ctx) => {
                merged = merge_state(&graph.global_state, ctx);
                &merged
            }
            None => &graph.global_state,
        };

        let result = evaluate_node(current, eval_state, evaluator).await?;
        let next_child_id = match &result {
            StepResult::Noul {
                selected_child_id, ..
            }
            | StepResult::Choice {
                selected_child_id, ..
            } => selected_child_id.clone(),
            _ => None,
        };

        let recorded = Step {
            node_id: current.id.clone(),
            node_label: current.label.clone(),
            result,
            next_child_id: next_child_id.clone(),
        };

        if let Some(next) = next_child_id {
            state.current_node_id = next;
            state.status = WalkStatus::Running;
        } else {
            state.status = WalkStatus::Completed;
        }
        state.history.push(recorded.clone());
        Ok(recorded)
    })
}

fn exit_and_advance(
    graph: &TreeGraph,
    state: &mut WalkState,
    enc_id: &str,
    sub_step: &Step,
) -> Option<String> {
    let exit = exit_child(graph, enc_id, sub_step);
    if let Some(ref next_id) = exit {
        state.current_node_id = next_id.clone();
        state.status = WalkStatus::Running;
    } else {
        state.status = WalkStatus::Completed;
    }
    exit
}

fn push_sub_step(
    state: &mut WalkState,
    enc_id: String,
    patch_name: &str,
    sub_step: Step,
    next_child_id: Option<String>,
) -> Step {
    let recorded = Step {
        node_id: enc_id,
        node_label: format!("[{patch_name}] {}", sub_step.node_label),
        result: sub_step.result,
        next_child_id,
    };
    state.history.push(recorded.clone());
    recorded
}

async fn start_encapsulator_traversal(
    graph: &TreeGraph,
    state: &mut WalkState,
    node: &TreeNode,
    enc: &EncapsulatorConfig,
    evaluator: &Evaluator,
) -> Result<Step> {
    if enc.run_by.as_deref() == Some("agent") {
        let tree = enc.tree_ref.as_deref().unwrap_or("");
        let instruction = enc
            .instruction
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("as the walk reached \"{}\"", node.label));
        let directive = format!("Run tree {tree} yourself {instruction}.");
        let mut effects = IndexMap::new();
        effects.insert(
            "delegate".to_string(),
            json!([{"treeId": tree, "instruction": instruction}]),
        );
        let action = ActionResult {
            label: node.label.clone(),
            description: format!("Hand tree {tree} to the agent"),
            directive: Some(directive.clone()),
            resolved_directive: directive,
            outcome: UnitOutcome::Pass,
            context: String::new(),
            checks: Vec::new(),
            effects: Some(effects),
        };
        let recorded = Step {
            node_id: node.id.clone(),
            node_label: node.label.clone(),
            result: StepResult::Action(action),
            next_child_id: None,
        };
        state.status = WalkStatus::Completed;
        state.history.push(recorded.clone());
        return Ok(recorded);
    }

    let patch_name = patch_name_or_default(enc);
    let Some(subgraph) = enc
        .subgraph
        .as_deref()
        .filter(|s| s.nodes.contains_key(&s.root_id))
    else {
        let recorded = Step {
            node_id: node.id.clone(),
            node_label: node.label.clone(),
            result: StepResult::Encapsulator {
                patch_name,
                explanation: format!("Encapsulator \"{}\" has no subpatch loaded", node.label),
            },
            next_child_id: None,
        };
        state.status = WalkStatus::Completed;
        state.history.push(recorded.clone());
        return Ok(recorded);
    };

    let exit_node_id = enc
        .exit_node_id
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| find_deepest_node(subgraph));

    let mut effective_subgraph = subgraph.clone();
    effective_subgraph.global_state = merge_state(&graph.global_state, &subgraph.global_state);

    let mut sub_state = WalkState {
        status: WalkStatus::Running,
        current_node_id: subgraph.root_id.clone(),
        history: Vec::new(),
        active: None,
    };

    let sub_step = step(&effective_subgraph, &mut sub_state, evaluator).await?;
    let finished = sub_state.status == WalkStatus::Completed
        || exit_node_id.as_deref() == Some(sub_step.node_id.as_str());

    let next = if finished {
        exit_and_advance(graph, state, &node.id, &sub_step)
    } else {
        state.active = Some(Box::new(ActiveSub {
            encapsulator_node_id: node.id.clone(),
            subgraph: subgraph.clone(),
            sub_state,
            exit_node_id,
        }));
        None
    };

    Ok(push_sub_step(
        state,
        node.id.clone(),
        &patch_name,
        sub_step,
        next,
    ))
}

async fn step_active_subtraversal(
    graph: &TreeGraph,
    state: &mut WalkState,
    evaluator: &Evaluator,
) -> Result<Step> {
    let mut active = state.active.take().expect("checked active is Some");
    let mut effective_subgraph = active.subgraph.clone();
    effective_subgraph.global_state =
        merge_state(&graph.global_state, &active.subgraph.global_state);

    let sub_step = match step(&effective_subgraph, &mut active.sub_state, evaluator).await {
        Ok(s) => s,
        Err(e) => {
            state.active = Some(active);
            return Err(e);
        }
    };

    let finished = active.sub_state.status == WalkStatus::Completed
        || active.exit_node_id.as_deref() == Some(sub_step.node_id.as_str());

    let enc_id = active.encapsulator_node_id.clone();
    let patch_name = graph
        .nodes
        .get(&enc_id)
        .and_then(|n| match &n.config {
            DecisionConfig::Encapsulator(enc) => Some(patch_name_or_default(enc)),
            _ => None,
        })
        .unwrap_or_else(|| "Subpatch".to_string());

    let next = if finished {
        exit_and_advance(graph, state, &enc_id, &sub_step)
    } else {
        state.active = Some(active);
        None
    };

    Ok(push_sub_step(state, enc_id, &patch_name, sub_step, next))
}

fn decision_path_entry(step: &Step) -> String {
    let label = &step.node_label;
    match &step.result {
        StepResult::Noul {
            probability,
            threshold,
            verdict,
            ..
        } => {
            let outcome = if *verdict { "TRUE" } else { "FALSE" };
            format!(
                "[Noul] \"{label}\" -> {outcome} (p={}, threshold={})",
                to_fixed(*probability, 2),
                number_to_string(*threshold)
            )
        }
        StepResult::Choice {
            selected_option_label,
            confidence,
            ..
        } => {
            format!(
                "[Choice] \"{label}\" -> Selected \"{selected_option_label}\" (confidence={}%)",
                to_fixed(*confidence * 100.0, 0)
            )
        }
        StepResult::Action(_) => format!("[Action] Reached leaf: \"{label}\""),
        StepResult::Encapsulator {
            patch_name,
            explanation,
        } => format!("[Encapsulator: {patch_name}] \"{label}\" -> {explanation}"),
    }
}

fn lowest_confidence(history: &[Step]) -> Option<f64> {
    history.iter().filter_map(step_confidence).reduce(f64::min)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct EvaluatorUsage {
    pub model: Option<String>,
    pub calls: u64,
    pub tokens: IndexMap<String, f64>,
}

pub fn evaluator_usage(history: &[Step]) -> EvaluatorUsage {
    let mut usage = EvaluatorUsage::default();
    for step in history {
        let (StepResult::Noul {
            model: Some(model),
            usage: reported,
            ..
        }
        | StepResult::Choice {
            model: Some(model),
            usage: reported,
            ..
        }) = &step.result
        else {
            continue;
        };
        usage.model = Some(model.clone());
        usage.calls += 1;
        add_usage_fields(&mut usage.tokens, reported.as_ref(), "");
    }
    usage
}

fn add_usage_fields(totals: &mut IndexMap<String, f64>, reported: Option<&Value>, prefix: &str) {
    let Some(Value::Object(fields)) = reported else {
        return;
    };
    for (key, value) in fields {
        if let Some(number) = value.as_f64().filter(|_| value.is_number()) {
            *totals.entry(format!("{prefix}{key}")).or_insert(0.0) += number;
        } else if value.is_object() && prefix.is_empty() {
            add_usage_fields(totals, Some(value), &format!("{key}."));
        }
    }
}

pub fn step_confidence(step: &Step) -> Option<f64> {
    match &step.result {
        StepResult::Noul {
            probability,
            verdict,
            ..
        } => Some(if *verdict {
            *probability
        } else {
            1.0 - *probability
        }),
        StepResult::Choice { confidence, .. } => Some(*confidence),
        _ => None,
    }
}

pub async fn run_tree(
    graph: &TreeGraph,
    tree_id: &str,
    payload: &State,
    evaluator: &Evaluator,
    max_steps: usize,
) -> RunResult {
    let mut effective_graph = graph.clone();
    for (k, v) in payload {
        effective_graph.global_state.insert(k.clone(), v.clone());
    }

    let mut state = WalkState {
        status: WalkStatus::Running,
        current_node_id: effective_graph.root_id.clone(),
        history: Vec::new(),
        active: None,
    };
    let mut decision_path = Vec::new();

    while state.status != WalkStatus::Completed && state.history.len() < max_steps {
        match step(&effective_graph, &mut state, evaluator).await {
            Ok(s) => decision_path.push(decision_path_entry(&s)),
            Err(e) => {
                let lowest = lowest_confidence(&state.history);
                return RunResult {
                    tree_id: tree_id.to_string(),
                    status: RunStatus::Error,
                    terminal_action: None,
                    decision_path,
                    history: state.history,
                    lowest_confidence: lowest,
                    error: Some(format!("{e:#}")),
                };
            }
        }
    }

    let status = if state.status == WalkStatus::Completed {
        RunStatus::Completed
    } else {
        RunStatus::MaxStepsExceeded
    };

    let terminal_action = state.history.last().and_then(|last| match &last.result {
        StepResult::Action(action) => {
            let directive = if !action.resolved_directive.is_empty() {
                action.resolved_directive.clone()
            } else {
                action
                    .directive
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&action.description)
                    .to_string()
            };
            Some(TerminalAction {
                node_id: last.node_id.clone(),
                label: action.label.clone(),
                description: action.description.clone(),
                directive,
                outcome: action.outcome,
                context: action.context.clone(),
                checks: action.checks.clone(),
                effects: action.effects.clone(),
            })
        }
        _ => None,
    });

    let lowest = lowest_confidence(&state.history);
    RunResult {
        tree_id: tree_id.to_string(),
        status,
        terminal_action,
        decision_path,
        history: state.history,
        lowest_confidence: lowest,
        error: None,
    }
}

impl RunResult {
    pub fn to_json(&self) -> Value {
        let status = match self.status {
            RunStatus::Completed => "completed",
            RunStatus::MaxStepsExceeded => "max_steps_exceeded",
            RunStatus::Error => "error",
        };
        let (final_action, node_id, effects, outcome, directive, context, checks) =
            match &self.terminal_action {
                Some(action) => (
                    json!(action.label),
                    json!(action.node_id),
                    json!(action.effects),
                    json!(action.outcome),
                    json!(action.directive),
                    json!(action.context),
                    json!(action.checks),
                ),
                None => (
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    Value::Null,
                    json!([]),
                ),
            };
        json!({
            "treeId": self.tree_id,
            "status": status,
            "finalAction": final_action,
            "nodeId": node_id,
            "effects": effects,
            "outcome": outcome,
            "directive": directive,
            "context": context,
            "checks": checks,
            "confidence": self.lowest_confidence,
            "decisionPath": self.decision_path,
            "error": self.error,
        })
    }

    pub fn report_with_effects(&self) -> String {
        let mut report = self.report();
        if self.status == RunStatus::Error {
            return report;
        }
        if let Some(action) = &self.terminal_action
            && let Some(effects) = &action.effects
        {
            let mut shown = effects.clone();
            shown.insert("checks".to_string(), json!(action.checks));
            report.push_str(&format!(
                "\nEffects: {}",
                super::js::stringify_state(&shown)
            ));
        }
        report
    }

    pub fn report(&self) -> String {
        if self.status == RunStatus::Error {
            let err = self
                .error
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Evaluation failed");
            return format!("[TreeJev: {} | Error: {err}]", self.tree_id);
        }

        let label = self
            .terminal_action
            .as_ref()
            .map(|a| a.label.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("No terminal action reached");
        let mut out = format!("[TreeJev: {} | Final Action: {label}]", self.tree_id);
        if let Some(action) = &self.terminal_action {
            if !action.directive.is_empty() {
                out.push_str(&format!("\nDirective: {}", action.directive));
            }
            if !action.context.is_empty() {
                out.push_str(&format!("\nContext: {}", action.context));
            }
        }
        out
    }
}
