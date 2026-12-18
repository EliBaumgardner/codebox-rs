//! The flow as an agent harness calls it, in-process: one decision at each of the loop's four points (a turn
//! starts, a tool is about to run, a tool has run, the turn is about to end) and the trees the flow hands to
//! the agent. The decisions are shaped like an agent runtime's hook actions (proceed, deny, retry with
//! feedback, stop), so a harness acts on them directly. Nothing here speaks an outside agent's hook protocol,
//! and a failure of the flow itself is an error the harness stops on.
//!
//! A project opts in by naming the harness's flow in its config (`"harnessFlows": {"codebox": "<flow id>"}`).
//! The flow file and the tree files are the project's own, the same ones TreeJev reads.

use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde_json::{Value, json};

use crate::trees::units::DEFAULT_UNIT_CONCURRENCY;
use crate::trees::walk::DEFAULT_MAX_STEPS;
use crate::trees::{Evaluator, LiveJev, State, UnitRunReport, load_tree, run_tree_over_units};

use super::hook_output::LaneOutcome;
use super::instructions::{AgentTreeMention, agent_trees_of};
use super::lane::{AgentTreeRun, FlowFailure, LaneOptions, run_agent_tree, run_lane_in_process};
use super::model::{FlowDocument, FlowUnitCheck};
use super::plugins::installed_plugins_path;
use super::project::{harness_flow_id, load_flow, project_paths, project_root_for};
use super::reply_read::trees_that_read;
use super::turn_record::{TurnRecord, global_dir, read_turn};

pub const HARNESS: &str = "codebox";
pub const TREE_TOOL: &str = "run_tree";
const STATE_DIR_ENV: &str = "CODEBOX_FLOW_STATE_DIR";
const SESSION_DIR_ENV: &str = "CODEBOX_SESSION_DIR";
const PREVIOUS_REPLY_CHARS: usize = 1500;

#[derive(Debug, Clone, Copy)]
pub struct ToolEvent<'a> {
    pub name: &'a str,
    pub input: &'a Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnStart {
    pub context: Vec<String>,
    pub reports: Vec<String>,
    pub refusal: Option<String>,
    pub stop: Option<String>,
    pub action: Option<String>,
    pub writes: Option<bool>,
    pub guardrails: Option<Vec<String>>,
    pub values: IndexMap<String, Value>,
    pub checks_owed: Vec<String>,
    pub trees_deferred: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolGate {
    Proceed { context: Vec<String> },
    Deny { reason: String },
    Stop { reason: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolNote {
    pub context: Vec<String>,
    pub feedback: Vec<String>,
    pub stop: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TurnEnd {
    Release {
        reports: Vec<String>,
    },
    Retry {
        feedback: String,
        reports: Vec<String>,
    },
    Stop {
        reason: String,
        reports: Vec<String>,
    },
}

#[derive(Debug, Clone)]
pub struct FlowHarness {
    pub project_dir: PathBuf,
    pub session_id: String,
    pub flow_id: String,
    options: LaneOptions,
}

fn joined(parts: &[String]) -> String {
    parts
        .iter()
        .filter(|part| !part.trim().is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn kept(parts: Vec<String>) -> Vec<String> {
    parts
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect()
}

fn tail_chars(text: &str, count: usize) -> String {
    let total = text.chars().count();
    text.chars().skip(total.saturating_sub(count)).collect()
}

fn setup_failure(reason: String) -> FlowFailure {
    FlowFailure {
        reason,
        event: "setup".to_string(),
        step_id: None,
    }
}

/// Where turn records are kept: beside the harness's other session data, keyed by project inside, so
/// nothing is written into a project's own folder.
fn state_dir_for(home: &Path) -> PathBuf {
    let named = |name: &str| {
        std::env::var_os(name)
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = named(STATE_DIR_ENV) {
        return dir;
    }
    let sessions = named(SESSION_DIR_ENV)
        .unwrap_or_else(|| home.join(".local").join("share").join("codebox-rig"));
    sessions.join("flow")
}

fn evaluator_for(project_dir: &Path) -> Result<Evaluator, FlowFailure> {
    let local: Option<Value> = std::fs::read_to_string(project_dir.join(".treejev.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    if local
        .as_ref()
        .and_then(|config| config.get("evaluationMode"))
        .and_then(Value::as_str)
        == Some("mock")
    {
        return Ok(Evaluator::Mock);
    }
    match LiveJev::from_config(project_dir, &global_dir()) {
        Some(jev) => Ok(Evaluator::Live(jev)),
        None => Err(setup_failure(
            "the project names a harness flow but no Jev credential is configured, and the project does not set evaluationMode \"mock\"".to_string(),
        )),
    }
}

impl FlowHarness {
    pub fn discover(
        working_dir: &Path,
        session_id: &str,
    ) -> Result<Option<FlowHarness>, FlowFailure> {
        let project_dir = project_root_for(working_dir);
        let Some(flow_id) = harness_flow_id(&project_paths(&project_dir), HARNESS) else {
            return Ok(None);
        };
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let state_dir = state_dir_for(&home);
        let options = LaneOptions {
            agent: HARNESS.to_string(),
            explicit_tree_id: None,
            evaluator: evaluator_for(&project_dir)?,
            resuming: false,
            global_dir: state_dir.clone(),
            temp_dir: state_dir.join("decisions"),
            plugins_file: installed_plugins_path(&home),
            flow_id: Some(flow_id.clone()),
            tree_tool: Some(TREE_TOOL.to_string()),
        };
        Ok(Some(FlowHarness {
            project_dir,
            session_id: session_id.to_string(),
            flow_id,
            options,
        }))
    }

    /// Whether the project that holds `working_dir` names a flow for this harness.
    pub fn named_in(working_dir: &Path) -> bool {
        harness_flow_id(&project_paths(&project_root_for(working_dir)), HARNESS).is_some()
    }

    pub fn with_evaluator(mut self, evaluator: Evaluator) -> FlowHarness {
        self.options.evaluator = evaluator;
        self
    }

    pub fn state_dir(&self) -> &Path {
        &self.options.global_dir
    }

    pub fn is_live(&self) -> bool {
        matches!(self.options.evaluator, Evaluator::Live(_))
    }

    fn payload(&self, event: &str, fields: Value) -> Value {
        let mut payload = json!({
            "hook_event_name": event,
            "session_id": self.session_id,
            "cwd": self.project_dir.to_string_lossy(),
        });
        if let (Some(target), Value::Object(extra)) = (payload.as_object_mut(), fields) {
            target.extend(extra);
        }
        payload
    }

    async fn lane(&self, event: &'static str, fields: Value) -> Result<LaneOutcome, FlowFailure> {
        let payload = self.payload(event, fields);
        run_lane_in_process(
            event,
            &payload,
            &self.project_dir,
            &self.session_id,
            &self.options,
        )
        .await
    }

    pub fn agent_trees(&self) -> Vec<AgentTreeMention> {
        let paths = project_paths(&self.project_dir);
        let Ok(flow) = load_flow(&paths, &self.flow_id) else {
            return Vec::new();
        };
        let loader = |tree_id: &str| crate::trees::load_tree(&paths.trees_dir, tree_id).ok();
        agent_trees_of(&flow, &loader)
    }

    /// The unit checks the project's flow declares, by the name a turn's guardrails switch each on with.
    pub fn unit_checks(&self) -> IndexMap<String, FlowUnitCheck> {
        load_flow(&project_paths(&self.project_dir), &self.flow_id)
            .ok()
            .and_then(|flow| flow.unit_checks)
            .unwrap_or_default()
    }

    /// Judges `units` with the project's tree `tree_id`, one walk per unit, and says which the tree flags, which
    /// it passes and which it is not sure of.
    pub async fn judge_units(
        &self,
        tree_id: &str,
        units: &[Value],
    ) -> Result<UnitRunReport, FlowFailure> {
        self.units_walked(tree_id, units, &self.options.evaluator, "Stop")
            .await
    }

    /// Judges `units` as far as their measured fields settle them, asking no model: a unit whose walk reaches a
    /// node that needs a judgement is left undecided, among the report's rejected. This is what can be said
    /// about a fact straight after the edit that wrote it, while the code around it is still changing.
    pub async fn settle_units(
        &self,
        tree_id: &str,
        units: &[Value],
    ) -> Result<UnitRunReport, FlowFailure> {
        self.units_walked(tree_id, units, &Evaluator::Local, "PostToolUse")
            .await
    }

    async fn units_walked(
        &self,
        tree_id: &str,
        units: &[Value],
        evaluator: &Evaluator,
        event: &str,
    ) -> Result<UnitRunReport, FlowFailure> {
        let failed = |reason: String| FlowFailure {
            reason,
            event: event.to_string(),
            step_id: None,
        };
        let graph = load_tree(&project_paths(&self.project_dir).trees_dir, tree_id)
            .map_err(|error| failed(format!("tree \"{tree_id}\" does not load: {error}")))?;
        run_tree_over_units(
            &graph,
            tree_id,
            units,
            &State::new(),
            evaluator,
            DEFAULT_MAX_STEPS,
            DEFAULT_UNIT_CONCURRENCY,
        )
        .await
        .map_err(|error| failed(error.to_string()))
    }

    /// The turn step's action, whether it may write, and the checks the flow chose for it, when it chose any.
    fn turn_decision(
        &self,
        flow: &FlowDocument,
        record: &TurnRecord,
    ) -> (Option<String>, Option<bool>, Option<Vec<String>>) {
        for step in flow.steps("UserPromptSubmit") {
            let Some(writing) = &step.writes else {
                continue;
            };
            let Some(action) = record
                .steps
                .get(&step.id)
                .and_then(|entry| entry.get("action"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let guardrails = step
                .guardrails
                .as_ref()
                .and_then(|chosen| chosen.get(action))
                .cloned();
            return (
                Some(action.to_string()),
                Some(writing.iter().any(|label| label == action)),
                guardrails,
            );
        }
        (None, None, None)
    }

    /// The trees this turn's actions owe that the harness's flow names as not run yet.
    fn deferred_owed(flow: &FlowDocument, record: &TurnRecord) -> Vec<String> {
        let deferred = flow.deferred_trees.clone().unwrap_or_default();
        record
            .trees_owed
            .iter()
            .filter(|tree_id| deferred.contains(tree_id))
            .cloned()
            .collect()
    }

    /// Starts a turn. `previous_reply` is the agent's last reply in this session, which a turn tree may read
    /// together with the values the previous turn left (`payload.previous.reply`, `payload.previous.values`).
    pub async fn turn_start(
        &self,
        prompt: &str,
        previous_reply: Option<&str>,
    ) -> Result<TurnStart, FlowFailure> {
        let earlier = read_turn(
            &self.options.global_dir,
            &self.project_dir,
            &self.session_id,
        );
        let reply_tail: String = previous_reply
            .map(|reply| tail_chars(reply, PREVIOUS_REPLY_CHARS))
            .unwrap_or_default();
        let previous = json!({"values": earlier.values, "reply": reply_tail});
        let outcome = self
            .lane(
                "UserPromptSubmit",
                json!({"prompt": prompt, "previous": previous}),
            )
            .await?;
        let record = read_turn(
            &self.options.global_dir,
            &self.project_dir,
            &self.session_id,
        );
        let flow = load_flow(&project_paths(&self.project_dir), &self.flow_id)
            .map_err(|error| setup_failure(error.to_string()))?;
        let (action, writes, guardrails) = self.turn_decision(&flow, &record);
        let trees_deferred = Self::deferred_owed(&flow, &record);
        let refusal = Some(joined(&outcome.blocks)).filter(|text| !text.is_empty());
        Ok(TurnStart {
            context: kept(outcome.context),
            reports: kept(outcome.reports),
            refusal,
            stop: outcome.stop_reason.filter(|reason| !reason.is_empty()),
            action,
            writes,
            guardrails,
            values: record.values,
            checks_owed: record.checks_owed,
            trees_deferred,
        })
    }

    pub async fn before_tool(&self, tool: &ToolEvent<'_>) -> Result<ToolGate, FlowFailure> {
        let outcome = self
            .lane(
                "PreToolUse",
                json!({"tool_name": tool.name, "tool_input": tool.input}),
            )
            .await?;
        if let Some(reason) = outcome.stop_reason.filter(|reason| !reason.is_empty()) {
            return Ok(ToolGate::Stop { reason });
        }
        let reason = joined(&outcome.blocks);
        if !reason.is_empty() {
            return Ok(ToolGate::Deny { reason });
        }
        Ok(ToolGate::Proceed {
            context: kept(outcome.context),
        })
    }

    pub async fn after_tool(
        &self,
        tool: &ToolEvent<'_>,
        output: &str,
        is_error: bool,
    ) -> Result<ToolNote, FlowFailure> {
        let fields = json!({"tool_name": tool.name, "tool_input": tool.input, "tool_response": {"output": output, "is_error": is_error}});
        let outcome = self.lane("PostToolUse", fields).await?;
        Ok(ToolNote {
            context: kept(outcome.context),
            feedback: kept(outcome.blocks),
            stop: outcome.stop_reason.filter(|reason| !reason.is_empty()),
        })
    }

    fn unrun_trees(&self) -> Vec<String> {
        read_turn(&self.options.global_dir, &self.project_dir, &self.session_id)
            .delegations
            .iter()
            .filter(|delegation| !delegation.satisfied)
            .map(|delegation| format!("Tree {} was handed to you ({}) and was not run. Run it with the {TREE_TOOL} tool before you finish.", delegation.tree_id, delegation.instruction))
            .collect()
    }

    pub async fn turn_end(&self, reply: &str, already_held: bool) -> Result<TurnEnd, FlowFailure> {
        let unrun = self.unrun_trees();
        if !unrun.is_empty() && !already_held {
            return Ok(TurnEnd::Retry {
                feedback: unrun.join("\n\n"),
                reports: Vec::new(),
            });
        }
        let tree_runs = read_turn(
            &self.options.global_dir,
            &self.project_dir,
            &self.session_id,
        )
        .tree_runs;
        let reply_read_by = trees_that_read(&tree_runs, reply);
        let outcome = self.lane("Stop", json!({"stop_hook_active": already_held, "reply": reply, "reply_read_by": reply_read_by})).await?;
        let mut reports = kept(outcome.reports);
        if let Some(reason) = outcome.stop_reason.filter(|reason| !reason.is_empty()) {
            return Ok(TurnEnd::Stop { reason, reports });
        }
        let feedback = joined(&outcome.blocks);
        if feedback.is_empty() {
            return Ok(TurnEnd::Release { reports });
        }
        if already_held {
            reports.push(feedback);
            return Ok(TurnEnd::Release { reports });
        }
        Ok(TurnEnd::Retry { feedback, reports })
    }

    pub async fn run_tree(
        &self,
        tree_id: &str,
        state: &State,
        units: Option<&[Value]>,
    ) -> Result<AgentTreeRun, FlowFailure> {
        run_agent_tree(
            tree_id,
            state,
            units,
            &self.project_dir,
            &self.session_id,
            &self.options,
        )
        .await
    }
}
