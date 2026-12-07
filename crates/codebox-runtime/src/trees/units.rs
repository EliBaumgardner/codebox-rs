//! Running one tree once per unit, as TreeJev's `src/traversal/unit-runner.ts` does, and reading
//! state fields given as `{"file": path}`, as its `readFileFields` does.

use std::collections::HashSet;
use std::fs;

use anyhow::{Result, bail};
use futures::stream::{self, StreamExt};
use serde_json::{Map, Value, json};

use super::evaluate::Evaluator;
use super::js::to_fixed;
use super::model::{DEFAULT_CONFIDENCE_FLOOR, State, TreeGraph, UnitOutcome, UnitSpec};
use super::walk::{RunStatus, run_tree};

#[derive(Debug, Clone, PartialEq)]
pub struct UnitVerdict {
    pub id: String,
    pub action: String,
    pub outcome: UnitOutcome,
    pub confidence: f64,
    pub path: Vec<String>,
    pub directive: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnitRejection {
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UnitRunReport {
    pub tree_id: String,
    pub unit_kind: String,
    pub flagged: Vec<UnitVerdict>,
    pub passed: Vec<UnitVerdict>,
    pub uncertain: Vec<UnitVerdict>,
    pub rejected: Vec<UnitRejection>,
}

pub const DEFAULT_UNIT_CONCURRENCY: usize = 8;

pub fn validate_unit(spec: &UnitSpec, unit: &Value) -> Option<String> {
    let Some(obj) = unit.as_object() else {
        return Some("Unit must be a JSON object".to_string());
    };

    let id_ok = obj
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty());
    if !id_ok {
        return Some("Unit is missing a string \"id\"".to_string());
    }

    let missing: Vec<&str> = spec
        .fields
        .iter()
        .filter(|field| field.required)
        .filter(|field| match obj.get(&field.name) {
            None | Some(Value::Null) => true,
            Some(Value::String(s)) => s.trim().is_empty(),
            _ => false,
        })
        .map(|field| field.name.as_str())
        .collect();

    if missing.len() == 1 {
        return Some(format!("Missing required field: {}", missing[0]));
    }
    if missing.len() > 1 {
        return Some(format!("Missing required fields: {}", missing.join(", ")));
    }
    None
}

pub async fn run_tree_over_units(
    graph: &TreeGraph,
    tree_id: &str,
    units: &[Value],
    shared: &State,
    evaluator: &Evaluator,
    max_steps: usize,
    concurrency: usize,
) -> Result<UnitRunReport> {
    let Some(spec) = graph.unit_spec.as_ref() else {
        bail!(
            "Tree \"{tree_id}\" declares no unit spec; set its unit kind and fields before running it over units"
        );
    };

    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut rejected: Vec<UnitRejection> = Vec::new();
    let mut runnable: Vec<(String, State)> = Vec::new();

    for (index, unit) in units.iter().enumerate() {
        let display_id = unit
            .as_object()
            .and_then(|obj| obj.get("id"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("#{index}"));

        if let Some(reason) = validate_unit(spec, unit) {
            rejected.push(UnitRejection {
                id: display_id,
                reason,
            });
            continue;
        }

        if !seen_ids.insert(display_id.clone()) {
            rejected.push(UnitRejection {
                id: display_id,
                reason: "Duplicate unit id".to_string(),
            });
            continue;
        }

        let mut state = shared.clone();
        if let Some(obj) = unit.as_object() {
            for (k, v) in obj {
                state.insert(k.clone(), v.clone());
            }
        }
        runnable.push((display_id, state));
    }

    let floor = spec
        .confidence_floor
        .filter(|f| f.is_finite())
        .unwrap_or(DEFAULT_CONFIDENCE_FLOOR);

    let limit = concurrency.max(1);
    let results: Vec<(String, super::walk::RunResult)> =
        stream::iter(runnable.into_iter().map(|(id, state)| async move {
            let run = run_tree(graph, tree_id, &state, evaluator, max_steps).await;
            (id, run)
        }))
        .buffered(limit)
        .collect()
        .await;

    let mut flagged = Vec::new();
    let mut passed = Vec::new();
    let mut uncertain = Vec::new();

    for (id, run) in results {
        match run.status {
            RunStatus::Error => {
                let reason = run
                    .error
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Evaluation failed".to_string());
                rejected.push(UnitRejection { id, reason });
            }
            RunStatus::MaxStepsExceeded => {
                rejected.push(UnitRejection {
                    id,
                    reason: format!("Exceeded {max_steps} steps without reaching an action"),
                });
            }
            RunStatus::Completed => {
                let Some(action) = run.terminal_action else {
                    rejected.push(UnitRejection {
                        id,
                        reason: "Traversal ended without reaching an action".to_string(),
                    });
                    continue;
                };
                let raw_confidence = run.lowest_confidence.unwrap_or(1.0);
                let confidence = to_fixed(raw_confidence, 3)
                    .parse::<f64>()
                    .unwrap_or(raw_confidence);
                let verdict = UnitVerdict {
                    id,
                    action: action.label,
                    outcome: action.outcome,
                    confidence,
                    path: run.decision_path,
                    directive: Some(action.directive),
                };
                if raw_confidence < floor {
                    uncertain.push(verdict);
                } else if action.outcome == UnitOutcome::Flag {
                    flagged.push(verdict);
                } else {
                    passed.push(verdict);
                }
            }
        }
    }

    Ok(UnitRunReport {
        tree_id: tree_id.to_string(),
        unit_kind: spec.kind.clone(),
        flagged,
        passed,
        uncertain,
        rejected,
    })
}

pub fn read_file_fields(state: &State) -> (State, Vec<String>) {
    let mut out = state.clone();
    let mut unreadable = Vec::new();

    for (key, value) in &mut out {
        let Some(path) = value
            .as_object()
            .and_then(|obj| obj.get("file"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        match fs::read_to_string(path) {
            Ok(text) => {
                *value = Value::String(text);
            }
            Err(_) => {
                unreadable.push(format!("- {key}: no readable file at {path}"));
            }
        }
    }

    (out, unreadable)
}

fn verdict_to_json(verdict: &UnitVerdict) -> Value {
    let mut map = Map::new();
    map.insert("id".to_string(), json!(verdict.id));
    map.insert("action".to_string(), json!(verdict.action));
    map.insert("outcome".to_string(), json!(verdict.outcome));
    map.insert("confidence".to_string(), json!(verdict.confidence));
    map.insert("path".to_string(), json!(verdict.path));
    if let Some(ref directive) = verdict.directive {
        map.insert("directive".to_string(), json!(directive));
    }
    Value::Object(map)
}

impl UnitRunReport {
    pub fn to_json(&self) -> Value {
        let rejected: Vec<Value> = self
            .rejected
            .iter()
            .map(|r| {
                json!({
                    "id": r.id,
                    "reason": r.reason,
                })
            })
            .collect();
        json!({
            "treeId": self.tree_id,
            "unitKind": self.unit_kind,
            "flagged": self.flagged.iter().map(verdict_to_json).collect::<Vec<_>>(),
            "passed": self.passed.iter().map(verdict_to_json).collect::<Vec<_>>(),
            "uncertain": self.uncertain.iter().map(verdict_to_json).collect::<Vec<_>>(),
            "rejected": rejected,
        })
    }

    pub fn header(&self) -> String {
        format!(
            "[TreeJev: {} | Units ({}): {} flagged, {} passed, {} uncertain, {} rejected]",
            self.tree_id,
            self.unit_kind,
            self.flagged.len(),
            self.passed.len(),
            self.uncertain.len(),
            self.rejected.len()
        )
    }
}
