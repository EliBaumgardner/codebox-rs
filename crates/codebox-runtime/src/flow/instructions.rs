//! The agent protocol and Cursor rule written from a flow, as TreeJev's `src/flow/instructions.ts` writes
//! them, so the instructions an agent reads always say what the flow does.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::trees::js::{number_to_string, string_of};
use crate::trees::{DecisionConfig, TreeGraph};

use super::model::{FLOW_EVENTS, FlowCondition, FlowDocument, FlowStep, FlowWhen};
use super::project::{project_treejev_dir, sanitize_tree_id};
use super::validate::collect_actions;

#[derive(Debug, Clone, PartialEq)]
pub struct AgentTreeMention {
    pub tree_id: String,
    pub instruction: String,
    pub source: String,
}

const AGENT_PROTOCOL_NAME: &str = "TreeJevAgentProtocol.md";

pub fn agent_protocol_file_for(project_dir: &Path) -> String {
    let protocol = project_treejev_dir(project_dir).join(AGENT_PROTOCOL_NAME);
    let relative = protocol.strip_prefix(project_dir).unwrap_or(&protocol);
    relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn lane_heading(event: &str) -> &'static str {
    match event {
        "SessionStart" => "When a session starts (SessionStart)",
        "UserPromptSubmit" => "On every prompt (UserPromptSubmit)",
        "PreToolUse" => "Before a tool runs (PreToolUse)",
        "PostToolUse" => "After a tool runs (PostToolUse)",
        _ => "When you stop (Stop)",
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn or_undefined(text: Option<&String>) -> &str {
    text.map(String::as_str).unwrap_or("undefined")
}

fn filled(text: Option<&String>) -> bool {
    text.is_some_and(|t| !t.is_empty())
}

fn describe_condition(condition: &FlowCondition) -> String {
    let path = &condition.path;
    if let Some(equals) = &condition.equals {
        return format!("{path} is {}", string_of(Some(equals)));
    }
    if let Some(values) = &condition.in_ {
        let joined: Vec<String> = values.iter().map(|value| string_of(Some(value))).collect();
        return format!("{path} is one of {}", joined.join(", "));
    }
    if let Some(pattern) = &condition.matches {
        return format!("{path} matches /{pattern}/");
    }
    if condition.exists == Some(false) {
        return format!("{path} is not set");
    }
    format!("{path} is set")
}

fn describe_when(when: Option<&FlowWhen>) -> String {
    let Some(when) = when else {
        return String::new();
    };
    let mut parts: Vec<String> = Vec::new();
    if let Some(all) = when.all.as_ref().filter(|all| !all.is_empty()) {
        parts.push(
            all.iter()
                .map(describe_condition)
                .collect::<Vec<_>>()
                .join(" and "),
        );
    }
    if let Some(any) = when.any.as_ref().filter(|any| !any.is_empty()) {
        parts.push(format!(
            "({})",
            any.iter()
                .map(describe_condition)
                .collect::<Vec<_>>()
                .join(" or ")
        ));
    }
    format!(" Only when {}.", parts.join(" and "))
}

fn strip_when(text: &str) -> String {
    let text = text.strip_prefix(" Only when ").unwrap_or(text);
    text.strip_suffix('.').unwrap_or(text).to_string()
}

fn describe_step(flow: &FlowDocument, event: &str, step: &FlowStep) -> String {
    let matcher = match step.matcher.as_ref().filter(|m| !m.is_empty()) {
        Some(matcher) => format!(" For tools matching `{matcher}`."),
        None => String::new(),
    };
    let when = describe_when(step.when.as_ref());
    let label = &step.label;
    let tree_id = or_undefined(step.tree_id.as_ref());

    match step.kind.as_str() {
        "tree" => {
            let mut notes: Vec<String> = Vec::new();
            for override_ in step.overrides.iter().flatten() {
                let reason = match override_.reason.as_ref().filter(|r| !r.is_empty()) {
                    Some(reason) => reason.clone(),
                    None => strip_when(&describe_when(Some(&override_.when))),
                };
                notes.push(format!("it becomes `{}` when {reason}", override_.action));
            }
            if let Some(floor) = &step.confidence_floor {
                notes.push(format!(
                    "`{}` below confidence {} becomes `{}`",
                    floor.applies_to.join("`, `"),
                    number_to_string(floor.floor),
                    floor.action
                ));
            }
            let note_text = if notes.is_empty() {
                String::new()
            } else {
                format!(" Then {}.", notes.join("; "))
            };
            let reads = match &step.input {
                Some(input) if input.from == "command" => {
                    format!("the output of `{}`", or_undefined(input.command.as_ref()))
                }
                _ => "the hook payload".to_string(),
            };
            let owed_text = if step.owed == Some(true) {
                " Only when a tree action earlier in the turn owed this tree."
            } else {
                ""
            };
            format!(
                "- **{label}**: tree `{tree_id}` reads {reads}. Its action's directive reaches you as `[TreeJev: {tree_id} | Final Action: <action>]` and is the decision: follow it, and do not run the tree again yourself.{note_text}{owed_text}{matcher}{when}"
            )
        }
        "agentTree" => format!(
            "- **{label}**: you are asked to run tree `{tree_id}` yourself (`mcp__treejev__treejev_run_{}`) {}.{matcher}{when}",
            sanitize_tree_id(step.tree_id.as_deref().unwrap_or(""), now_ms()),
            or_undefined(step.instruction.as_ref())
        ),
        "command" => format!(
            "- **{label}**: runs `{}`; what it prints reaches you as context, a denial or a block.{matcher}{when}",
            or_undefined(step.command.as_ref())
        ),
        "owedChecks" => {
            let checks: Vec<String> = flow
                .checks
                .iter()
                .flatten()
                .filter(|(_, check)| check.event == event)
                .map(|(name, _)| format!("`{name}`"))
                .collect();
            let check_text = if checks.is_empty() {
                String::new()
            } else {
                format!(" Checks: {}.", checks.join(", "))
            };
            format!(
                "- **{label}**: runs the checks the turn's tree actions marked as owed.{check_text}{matcher}{when}"
            )
        }
        _ => format!(
            "- **{label}**: shows the user every tree this turn ran and the action each reached.{when}"
        ),
    }
}

fn visit_graph(graph: &TreeGraph, tree_id: &str, mentions: &mut Vec<AgentTreeMention>) {
    for (label, action) in collect_actions(graph) {
        let delegated = action
            .effects
            .as_ref()
            .and_then(|effects| effects.get("delegate"))
            .and_then(|d| d.as_array());
        for item in delegated.into_iter().flatten() {
            mentions.push(AgentTreeMention {
                tree_id: string_of(item.get("treeId")),
                instruction: string_of(item.get("instruction")),
                source: format!("tree {tree_id}, action {label}"),
            });
        }
    }
    for node in graph.nodes.values() {
        if let DecisionConfig::Encapsulator(config) = &node.config
            && config.run_by.as_deref() == Some("agent")
            && let Some(tree_ref) = config.tree_ref.as_ref().filter(|t| !t.is_empty())
        {
            let instruction = match config.instruction.as_ref().filter(|i| !i.is_empty()) {
                Some(instruction) => instruction.clone(),
                None => format!("when tree {tree_id} reaches {}", node.label),
            };
            mentions.push(AgentTreeMention {
                tree_id: tree_ref.clone(),
                instruction,
                source: format!("tree {tree_id}, {}", node.label),
            });
        }
    }
}

pub fn agent_trees_of(
    flow: &FlowDocument,
    load_graph: &dyn Fn(&str) -> Option<TreeGraph>,
) -> Vec<AgentTreeMention> {
    let mut mentions = Vec::new();
    for event in FLOW_EVENTS {
        for step in flow.steps(event) {
            let Some(tree_id) = step.tree_id.as_ref().filter(|t| !t.is_empty()) else {
                continue;
            };
            if step.kind == "agentTree" {
                mentions.push(AgentTreeMention {
                    tree_id: tree_id.clone(),
                    instruction: step.instruction.clone().unwrap_or_default(),
                    source: format!("{event} step {}", step.id),
                });
            }
            if step.kind == "tree"
                && let Some(graph) = load_graph(tree_id)
            {
                visit_graph(&graph, tree_id, &mut mentions);
            }
        }
    }
    for tree_id in flow.agent_trees.iter().flatten() {
        mentions.push(AgentTreeMention {
            tree_id: tree_id.clone(),
            instruction: "when a directive tells you to run it".to_string(),
            source: "the flow's agentTrees".to_string(),
        });
    }
    mentions
}

fn tree_steps<'a>(flow: &'a FlowDocument, event: &str) -> Vec<&'a FlowStep> {
    flow.steps(event)
        .iter()
        .filter(|step| step.kind == "tree" && filled(step.tree_id.as_ref()))
        .collect()
}

pub fn render_flow_instructions(
    flow: &FlowDocument,
    load_graph: &dyn Fn(&str) -> Option<TreeGraph>,
) -> String {
    let mut lines: Vec<String> = vec![
        "# TreeJev Agent Protocol".to_string(),
        String::new(),
        format!(
            "Generated from `treejev/flows/{}.json`. Do not edit this file: change the flow in TreeJev, which regenerates it, or run `treejev flow sync`.",
            flow.id
        ),
        String::new(),
        "TreeJev runs this project's flow on every Claude Code and Antigravity hook event. Its results reach you as context, tool denials and blocks. Follow each one.".to_string(),
    ];

    for event in FLOW_EVENTS {
        let steps = flow.steps(event);
        if steps.is_empty() {
            continue;
        }
        lines.push(String::new());
        lines.push(format!("## {}", lane_heading(event)));
        for step in steps {
            lines.push(describe_step(flow, event, step));
        }
    }

    let agent_trees = agent_trees_of(flow, load_graph);
    if !agent_trees.is_empty() {
        lines.push(String::new());
        lines.push("## Trees you may be asked to run".to_string());
        for mention in &agent_trees {
            lines.push(format!(
                "- `{}` through `mcp__treejev__treejev_run_{}`, {} (from {}).",
                mention.tree_id,
                sanitize_tree_id(&mention.tree_id, now_ms()),
                mention.instruction,
                mention.source
            ));
        }
        lines.push("When you are told to run one of these, run it before you stop. A tree handed to you and not run stops the session.".to_string());
    }

    let prompt_trees = tree_steps(flow, "UserPromptSubmit");
    let stop_trees = tree_steps(flow, "Stop");
    if !prompt_trees.is_empty() || !stop_trees.is_empty() {
        lines.push(String::new());
        lines.push("## Agents without hooks".to_string());
        lines.push("Cursor and other agents without lifecycle hooks run these trees themselves and follow the directive each returns:".to_string());
        for step in prompt_trees {
            lines.push(format!(
                "- Before starting work: `treejev run {}` (or the `treejev_evaluate` tool).",
                or_undefined(step.tree_id.as_ref())
            ));
        }
        for step in stop_trees {
            lines.push(format!(
                "- Before finishing: `treejev run {}`.",
                or_undefined(step.tree_id.as_ref())
            ));
        }
    }

    lines.push(String::new());
    lines.push("## If TreeJev breaks".to_string());
    lines.push("You will be told \"TreeJev is broken: <reason>\". Stop the task in progress and repair the cause, in TreeJev, this project's `treejev/` folder, or a plugin the flow names. Never remove or disable steps, trees or hooks to get past it. When you stop, TreeJev checks itself and hands the original request back. After three failed repairs it stops for the user.".to_string());

    lines.push(String::new());
    lines.push("## Signifier".to_string());
    if flow.report_trees == Some(true) {
        lines.push("The user is shown every tree a turn ran when the turn ends, so you do not need to print the signifier yourself.".to_string());
    } else {
        lines.push("Whenever a TreeJev tree was evaluated for the turn, include `[TreeJev: <tree_id> | Final Action: <action>]` in your reply. Never include emojis in it.".to_string());
    }

    lines.join("\n") + "\n"
}

pub fn render_cursor_rule(flow: &FlowDocument) -> String {
    let mut lines: Vec<String> = [
        "---",
        "description: TreeJev Policy Gate",
        "globs: *",
        "alwaysApply: true",
        "---",
        "# TreeJev Policy Verification",
    ]
    .iter()
    .map(|line| line.to_string())
    .collect();
    for step in flow
        .steps("UserPromptSubmit")
        .iter()
        .filter(|step| step.kind == "tree")
    {
        lines.push(format!(
            "Before proposing or applying changes, run `npx -y treejev run {}` and follow its directive.",
            or_undefined(step.tree_id.as_ref())
        ));
    }
    for step in flow.steps("Stop").iter().filter(|step| step.kind == "tree") {
        lines.push(format!(
            "Before you finish, run `npx -y treejev run {}` and do what its directive asks.",
            or_undefined(step.tree_id.as_ref())
        ));
    }
    lines.join("\n") + "\n"
}
