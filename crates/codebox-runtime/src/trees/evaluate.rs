//! Deciding one node, as TreeJev's `src/traversal/evaluator.ts` does.

use anyhow::{Result, anyhow, bail};
use indexmap::IndexMap;
use serde_json::Value;

use super::js::{interpolate, split_whitespace, string_of, stringify_state, to_fixed, utf16_len};
use super::live::LiveJev;
use super::model::{ChoiceConfig, DecisionConfig, NoulConfig, State, TreeNode, UnitOutcome};

/// Who decides a node that no field of the state settles. `Local` is nobody: a node that matches a field is
/// decided from it as always, and a walk that reaches a node needing a judgement ends in an error.
#[derive(Debug, Clone)]
pub enum Evaluator {
    Mock,
    Live(LiveJev),
    Local,
}

const NEEDS_JUDGEMENT: &str = "the node needs a judgement, and this walk asks for none";

#[derive(Debug, Clone, PartialEq)]
pub struct ActionResult {
    pub label: String,
    pub description: String,
    pub directive: Option<String>,
    pub resolved_directive: String,
    pub outcome: UnitOutcome,
    pub context: String,
    pub checks: Vec<String>,
    pub effects: Option<IndexMap<String, Value>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StepResult {
    Noul {
        statement: String,
        probability: f64,
        threshold: f64,
        verdict: bool,
        selected_branch_key: String,
        selected_child_id: Option<String>,
        model: Option<String>,
        usage: Option<Value>,
    },
    Choice {
        instructions: String,
        selected_option_id: String,
        selected_option_label: String,
        confidence: f64,
        selected_branch_key: String,
        selected_child_id: Option<String>,
        model: Option<String>,
        usage: Option<Value>,
    },
    Action(ActionResult),
    Encapsulator {
        patch_name: String,
        explanation: String,
    },
}

pub fn mock_probability(statement: &str, state: &State) -> f64 {
    let state_str = stringify_state(state).to_lowercase();
    let words = split_whitespace(&statement.to_lowercase());
    let denom = words.len().min(5);
    let ratio = if denom == 0 {
        0.0
    } else {
        let matches = words
            .iter()
            .filter(|w| utf16_len(w) > 3 && state_str.contains(w.as_str()))
            .count();
        matches as f64 / denom as f64
    };
    let rounded = to_fixed(0.2 + ratio * 0.75, 2)
        .parse::<f64>()
        .unwrap_or(0.2);
    rounded.clamp(0.15, 0.95)
}

pub async fn evaluate_noul(
    config: &NoulConfig,
    state: &State,
    evaluator: &Evaluator,
) -> Result<StepResult> {
    let (probability, model, usage) = if let Some(ref m) = config.match_ {
        let given = state.get(&m.field);
        let text = match given {
            Some(Value::Bool(true)) => "yes".to_string(),
            Some(Value::Bool(false)) => "no".to_string(),
            _ => string_of(given),
        };
        let prob = if text.starts_with(&m.prefix) {
            1.0
        } else {
            0.0
        };
        (prob, None, None)
    } else {
        match evaluator {
            Evaluator::Mock => (mock_probability(&config.statement, state), None, None),
            Evaluator::Local => bail!(NEEDS_JUDGEMENT),
            Evaluator::Live(jev) => {
                let live = jev.noul(&config.statement, state).await?;
                (live.probability, Some(live.model), live.usage)
            }
        }
    };

    let verdict = probability >= config.threshold;
    let (selected_branch_key, selected_child_id) = if verdict {
        ("true".to_string(), config.true_child_id.clone())
    } else {
        ("false".to_string(), config.false_child_id.clone())
    };

    Ok(StepResult::Noul {
        statement: config.statement.clone(),
        probability,
        threshold: config.threshold,
        verdict,
        selected_branch_key,
        selected_child_id,
        model,
        usage,
    })
}

pub async fn evaluate_choice(
    config: &ChoiceConfig,
    state: &State,
    evaluator: &Evaluator,
) -> Result<StepResult> {
    if config.options.is_empty() {
        bail!("Choice node has no options defined");
    }

    let field_match = config.field.as_ref().and_then(|f| {
        let field_value = string_of(state.get(f));
        config.options.iter().find(|o| o.id == field_value)
    });

    let (selected, confidence, model, usage) = if let Some(opt) = field_match {
        (opt, 1.0, None, None)
    } else {
        match evaluator {
            Evaluator::Mock => {
                let state_str = stringify_state(state).to_lowercase();
                let (opt, conf) = match config
                    .options
                    .iter()
                    .find(|o| state_str.contains(&o.label.to_lowercase()))
                {
                    Some(found) => (found, 0.92),
                    None => (&config.options[0], 0.74),
                };
                (opt, conf, None, None)
            }
            Evaluator::Local => bail!(NEEDS_JUDGEMENT),
            Evaluator::Live(jev) => {
                let live = jev
                    .choice(&config.instructions, &config.options, state)
                    .await?;
                let opt = config
                    .options
                    .iter()
                    .find(|o| o.id == live.selected_option_id)
                    .ok_or_else(|| {
                        anyhow!(
                            "Choice option \"{}\" not found in options",
                            live.selected_option_id
                        )
                    })?;
                (opt, live.confidence, Some(live.model), live.usage)
            }
        }
    };

    Ok(StepResult::Choice {
        instructions: config.instructions.clone(),
        selected_option_id: selected.id.clone(),
        selected_option_label: selected.label.clone(),
        confidence,
        selected_branch_key: selected.id.clone(),
        selected_child_id: selected.child_id.clone(),
        model,
        usage,
    })
}

pub async fn evaluate_node(
    node: &TreeNode,
    state: &State,
    evaluator: &Evaluator,
) -> Result<StepResult> {
    match &node.config {
        DecisionConfig::Noul(config) => evaluate_noul(config, state, evaluator).await,
        DecisionConfig::Choice(config) => evaluate_choice(config, state, evaluator).await,
        DecisionConfig::Action(config) => {
            let raw = config
                .directive
                .as_deref()
                .filter(|directive| !directive.is_empty())
                .unwrap_or(&config.description);
            let resolved_directive = interpolate(raw, state);
            let description = if config.description.is_empty() {
                raw.to_string()
            } else {
                config.description.clone()
            };
            let context = interpolate(config.context.as_deref().unwrap_or(""), state);
            let effects = config.effects.as_ref().map(|map| {
                let mut out = IndexMap::with_capacity(map.len());
                for (k, v) in map {
                    let next_val = match v {
                        Value::String(s) if k == "block" || k == "report" => {
                            Value::String(interpolate(s, state))
                        }
                        _ => v.clone(),
                    };
                    out.insert(k.clone(), next_val);
                }
                out
            });
            Ok(StepResult::Action(ActionResult {
                label: node.label.clone(),
                description,
                directive: config.directive.clone(),
                resolved_directive,
                outcome: config.outcome.unwrap_or(UnitOutcome::Pass),
                context,
                checks: config.checks.clone().unwrap_or_default(),
                effects,
            }))
        }
        DecisionConfig::Encapsulator(config) => {
            let patch_name = config
                .patch_name
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("Subpatch")
                .to_string();
            let explanation = format!("Encapsulator \"{patch_name}\" has no patch loaded");
            Ok(StepResult::Encapsulator {
                patch_name,
                explanation,
            })
        }
    }
}
