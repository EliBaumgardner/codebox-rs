//! Live Jev decisions for a tree's judged nodes, through Rig's typed Jev client (`rig-typesafeai`): one yes/no
//! or one choice question per node, asked over the node's state. The credential and endpoint are found where
//! TreeJev keeps them (`.treejev.json`, `~/.treejev/config.json`, then the environment), so both read one account.

use std::fs;
use std::path::Path;

use anyhow::{Result, anyhow, bail};
use rig_core::error::ProviderError;
use rig_typesafeai::{Choice, Evaluate, Jev, JevConfig, Noul, Query};
use serde_json::{Map, Value};

use super::model::{ChoiceOption, State};

#[derive(Debug, Clone, PartialEq)]
pub struct LiveJev {
    pub api_key: String,
    pub endpoint: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveNoul {
    pub probability: f64,
    pub model: String,
    pub usage: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveChoice {
    pub selected_option_id: String,
    pub confidence: f64,
    pub model: String,
    pub probabilities: Option<Value>,
    pub usage: Option<Value>,
}

pub const DEFAULT_ENDPOINT: &str = "https://api.typesafe.ai/v1";
const OPENROUTER_ENDPOINT: &str = "https://openrouter.ai/api/v1/systemone";
const QUESTION_ID: &str = "node_eval";
const DEFAULT_CHOICE_INSTRUCTIONS: &str = "Select the most appropriate option based on the state.";

fn read_json_object(path: &Path) -> Option<Map<String, Value>> {
    let text = fs::read_to_string(path).ok()?;
    match serde_json::from_str::<Value>(&text).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

fn non_empty_field(map: Option<&Map<String, Value>>, key: &str) -> Option<String> {
    map?.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn env_non_empty(var: &str) -> Option<String> {
    std::env::var(var)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

impl LiveJev {
    pub fn from_config(project_root: &Path, global_dir: &Path) -> Option<LiveJev> {
        let local = read_json_object(&project_root.join(".treejev.json"));
        let global = read_json_object(&global_dir.join("config.json"));
        let env_key =
            env_non_empty("TYPESAFE_API_KEY").or_else(|| env_non_empty("TREEJEV_API_KEY"));
        let env_endpoint = env_non_empty("TYPESAFE_API_ENDPOINT")
            .or_else(|| env_non_empty("TREEJEV_API_ENDPOINT"));

        let api_key = non_empty_field(local.as_ref(), "apiKey")
            .or_else(|| non_empty_field(global.as_ref(), "apiKey"))
            .or(env_key);
        let endpoint = non_empty_field(local.as_ref(), "apiEndpoint")
            .or_else(|| non_empty_field(global.as_ref(), "apiEndpoint"))
            .or(env_endpoint)
            .unwrap_or_else(|| DEFAULT_ENDPOINT.to_string());
        let mode = non_empty_field(local.as_ref(), "evaluationMode").unwrap_or_else(|| {
            if api_key.is_some() {
                "live".to_string()
            } else {
                "mock".to_string()
            }
        });

        if mode == "live" {
            api_key.map(|api_key| LiveJev { api_key, endpoint })
        } else {
            None
        }
    }

    pub fn provider(&self) -> &'static str {
        if self.api_key.starts_with("sk-or-") || self.endpoint.contains("openrouter.ai") {
            "OpenRouter"
        } else {
            "TypeSafe"
        }
    }

    pub fn target(&self) -> (String, String) {
        if self.provider() == "OpenRouter" {
            (
                OPENROUTER_ENDPOINT.to_string(),
                "~typesafe/jev-latest".to_string(),
            )
        } else {
            let base = self.endpoint.trim_end_matches('/');
            (format!("{base}/systemone"), "jev-latest".to_string())
        }
    }

    fn client(&self) -> Jev {
        let (endpoint, model) = self.target();
        JevConfig::new(self.api_key.clone())
            .with_endpoint(endpoint)
            .model(model)
            .client()
    }

    pub async fn noul(&self, statement: &str, state: &State) -> Result<LiveNoul> {
        let provider = self.provider();
        let failed = |error: ProviderError| anyhow!("{provider} Jev API: {error}");
        let noul = Noul::new(statement).map_err(failed)?;
        let question = noul.named(QUESTION_ID).map_err(failed)?;
        let result = self
            .client()
            .evaluation()
            .evaluate(state, question)
            .await
            .map_err(failed)?;
        if !result.answers.noul.is_finite() {
            bail!("{provider} Jev API: answer has no noul probability");
        }
        Ok(LiveNoul {
            probability: result.answers.noul.clamp(0.0, 1.0),
            model: result.model,
            usage: result
                .usage
                .and_then(|usage| serde_json::to_value(usage).ok()),
        })
    }

    pub async fn choice(
        &self,
        instructions: &str,
        options: &[ChoiceOption],
        state: &State,
    ) -> Result<LiveChoice> {
        let provider = self.provider();
        let failed = |error: ProviderError| anyhow!("{provider} Jev API: {error}");
        let instructions = if instructions.is_empty() {
            DEFAULT_CHOICE_INSTRUCTIONS
        } else {
            instructions
        };
        let alternatives = options
            .iter()
            .map(|option| (option.id.clone(), option.label.clone()));
        let choice = Choice::try_from_iter(instructions, alternatives).map_err(failed)?;
        let question = choice.named(QUESTION_ID).map_err(failed)?;
        let result = self
            .client()
            .evaluation()
            .evaluate(state, question)
            .await
            .map_err(failed)?;
        let answer = result.answers;
        if !answer.confidence.is_finite() {
            bail!("{provider} Jev API: answer has no confidence");
        }
        Ok(LiveChoice {
            selected_option_id: answer.choice,
            confidence: answer.confidence.clamp(0.0, 1.0),
            model: result.model,
            probabilities: serde_json::to_value(&answer.probabilities).ok(),
            usage: result
                .usage
                .and_then(|usage| serde_json::to_value(usage).ok()),
        })
    }
}
