//! Typed turn classification (TypeSafe Jev) with per-field confidence floors.
//!
//! The keyword heuristic in `profile.rs` routes an open-ended request such as "identify an
//! architectural concern" to `Chat`, the weakest mode. This module asks Jev two typed questions
//! about the prompt (what kind of work it asks for, and whether it asks for files to change),
//! accepts the answers only when each clears the confidence floor through
//! `BatchTriageEvaluator`, and otherwise escalates: the heuristic profile is kept, except that an
//! uncertain turn is never left in `Chat`. Uncertainty never grants write permission.

use crate::profile::{
    BatchFieldScore, BatchTriageDecision, BatchTriageEvaluator, PermissionMode, SubagentRoute,
    TurnMode, TurnProfile,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One floor for every field's confidence, on a 0..1 scale: TreeJev's `< 0.5` escalation.
pub const CLASSIFIER_CONFIDENCE_FLOOR: f64 = 0.5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnClassification {
    pub mode: TurnMode,
    /// Probability Jev gave the chosen mode.
    pub mode_probability: f64,
    /// Probability that the request asks for files to change now.
    pub writes_probability: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum ClassifierOutcome {
    #[default]
    Heuristic,
    Accepted {
        mode_probability: f64,
        writes_probability: f64,
    },
    Escalated {
        failed_fields: Vec<String>,
    },
    Unavailable {
        reason: String,
    },
}

fn route_for(mode: TurnMode) -> SubagentRoute {
    match mode {
        TurnMode::Chat | TurnMode::Code => SubagentRoute::Direct,
        TurnMode::Inquiry => SubagentRoute::InquiryFanOut,
        TurnMode::Analysis | TurnMode::Deep => SubagentRoute::IndependentAnalyst,
    }
}

/// Turns Jev's answers into a profile, or escalates to the hardened heuristic profile when a
/// field misses the floor. The writes answer is a yes/no probability; its confidence is how far
/// it sits from 0.5, rescaled to 0..1, so both fields are held to the same floor.
pub fn profile_from_classification(
    classification: &TurnClassification,
    heuristic: TurnProfile,
) -> (TurnProfile, ClassifierOutcome) {
    let writes_confidence = (classification.writes_probability - 0.5).abs() * 2.0;
    let mut fields = BTreeMap::new();
    fields.insert(
        "mode".to_string(),
        BatchFieldScore {
            score: classification.mode_probability,
            floor: CLASSIFIER_CONFIDENCE_FLOOR,
        },
    );
    fields.insert(
        "writes".to_string(),
        BatchFieldScore {
            score: writes_confidence,
            floor: CLASSIFIER_CONFIDENCE_FLOOR,
        },
    );

    match BatchTriageEvaluator::new(0.0).evaluate(&fields) {
        BatchTriageDecision::Accept { .. } => {
            let writes = classification.writes_probability >= 0.5;
            let mut mode = classification.mode;
            if writes && !matches!(mode, TurnMode::Code | TurnMode::Deep) {
                mode = TurnMode::Code;
            }
            let permission_mode = if writes {
                PermissionMode::WorkspaceWrite
            } else {
                PermissionMode::ReadOnly
            };
            let profile = TurnProfile {
                mode,
                active_backend: heuristic.active_backend,
                permission_mode,
                subagent_route: route_for(mode),
                active_guardrails: TurnProfile::default_guardrails(permission_mode),
            };
            (
                profile,
                ClassifierOutcome::Accepted {
                    mode_probability: classification.mode_probability,
                    writes_probability: classification.writes_probability,
                },
            )
        }
        BatchTriageDecision::Escalate { failed_fields } => (
            harden_uncertain(heuristic),
            ClassifierOutcome::Escalated { failed_fields },
        ),
    }
}

/// The profile for a turn the classifier could not decide: the heuristic's permission (never
/// widened) and route, but never the weakest mode.
pub fn harden_uncertain(mut heuristic: TurnProfile) -> TurnProfile {
    if heuristic.mode == TurnMode::Chat {
        heuristic.mode = TurnMode::Analysis;
        heuristic.subagent_route = route_for(TurnMode::Analysis);
    }
    heuristic
}

#[cfg(feature = "typesafeai")]
pub use jev::{JevCredential, JevTurnClassifier};

#[cfg(feature = "typesafeai")]
mod jev {
    use super::TurnClassification;
    use crate::profile::TurnMode;
    use anyhow::{Result, anyhow};
    use rig_typesafeai::{Choice, ChoiceAnswer, Evaluate, Jev, JevConfig, Noul, NoulAnswer, Query};
    use serde::{Deserialize, Serialize};
    use std::path::PathBuf;
    use std::time::Duration;

    const DEFAULT_ENDPOINT_BASE: &str = "https://api.typesafe.ai/v1";
    const DEFAULT_MODEL: &str = "jev-latest";
    const OPENROUTER_ENDPOINT: &str = "https://openrouter.ai/api/v1/systemone";
    const OPENROUTER_MODEL: &str = "~typesafe/jev-latest";
    const CLASSIFY_TIMEOUT: Duration = Duration::from_secs(12);

    #[derive(Serialize, Deserialize)]
    struct TurnQuestions<M, W> {
        mode: M,
        writes: W,
    }

    impl<M: Query, W: Query> Query for TurnQuestions<M, W> {
        type Response = TurnQuestions<M::Response, W::Response>;
        type Output = TurnQuestions<M::Output, W::Output>;

        fn decode(
            &self,
            response: Self::Response,
        ) -> std::result::Result<Self::Output, rig_core::error::ProviderError> {
            Ok(TurnQuestions {
                mode: self.mode.decode(response.mode)?,
                writes: self.writes.decode(response.writes)?,
            })
        }
    }

    /// Where the Jev credential came from, for the trace (never the token itself).
    #[derive(Debug, Clone)]
    pub struct JevCredential {
        pub token: String,
        pub endpoint: String,
        pub model: String,
        pub source: String,
    }

    impl JevCredential {
        /// `JEV_TOKEN`, then TreeJev's `TYPESAFE_API_KEY` / `TREEJEV_API_KEY`, then the `apiKey`
        /// in TreeJev's global config (`$TREEJEV_GLOBAL_DIR` or `~/.treejev/config.json`), so
        /// the Rust harness classifies with the same Jev account TreeJev uses.
        pub fn discover() -> Option<Self> {
            let model = std::env::var("CODEBOX_JEV_MODEL").ok();
            let env_endpoint = std::env::var("TYPESAFE_API_ENDPOINT")
                .or_else(|_| std::env::var("TREEJEV_API_ENDPOINT"))
                .ok();
            for var in ["JEV_TOKEN", "TYPESAFE_API_KEY", "TREEJEV_API_KEY"] {
                if let Ok(token) = std::env::var(var)
                    && !token.trim().is_empty()
                {
                    let token = token.trim().to_string();
                    let (endpoint, model) = route(&token, env_endpoint.as_deref(), model);
                    return Some(Self {
                        token,
                        endpoint,
                        model,
                        source: format!("env:{var}"),
                    });
                }
            }
            let dir = std::env::var_os("TREEJEV_GLOBAL_DIR")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".treejev")))?;
            let path = dir.join("config.json");
            let raw = std::fs::read_to_string(&path).ok()?;
            let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
            let token = parsed.get("apiKey")?.as_str()?.trim().to_string();
            if token.is_empty() {
                return None;
            }
            let base = env_endpoint.or_else(|| {
                parsed
                    .get("apiEndpoint")
                    .and_then(|v| v.as_str())
                    .map(String::from)
            });
            let (endpoint, model) = route(&token, base.as_deref(), model);
            Some(Self {
                token,
                endpoint,
                model,
                source: format!("treejev:{}", path.display()),
            })
        }
    }

    /// The endpoint and model a key is sent with, as TreeJev routes it: an OpenRouter key
    /// (`sk-or-`, or an `openrouter.ai` endpoint) goes to OpenRouter's `/systemone` with
    /// `~typesafe/jev-latest`; any other key to the configured Typesafe endpoint.
    fn route(token: &str, base: Option<&str>, model: Option<String>) -> (String, String) {
        let openrouter =
            token.starts_with("sk-or-") || base.is_some_and(|b| b.contains("openrouter.ai"));
        if openrouter {
            let endpoint = match base {
                Some(b) if b.contains("openrouter.ai") => systemone_endpoint(Some(b)),
                _ => OPENROUTER_ENDPOINT.to_string(),
            };
            (endpoint, model.unwrap_or_else(|| OPENROUTER_MODEL.into()))
        } else {
            (
                systemone_endpoint(base),
                model.unwrap_or_else(|| DEFAULT_MODEL.into()),
            )
        }
    }

    fn systemone_endpoint(base: Option<&str>) -> String {
        let base = base.unwrap_or(DEFAULT_ENDPOINT_BASE).trim_end_matches('/');
        if base.ends_with("/systemone") {
            base.to_string()
        } else {
            format!("{base}/systemone")
        }
    }

    pub struct JevTurnClassifier {
        jev: Jev,
        pub credential_source: String,
    }

    impl JevTurnClassifier {
        pub fn new(credential: JevCredential) -> Self {
            let jev = JevConfig::new(credential.token)
                .with_endpoint(credential.endpoint)
                .model(credential.model)
                .client();
            Self {
                jev,
                credential_source: credential.source,
            }
        }

        pub fn discover() -> Option<Self> {
            JevCredential::discover().map(Self::new)
        }

        pub async fn classify(&self, prompt: &str, backend: &str) -> Result<TurnClassification> {
            let mode = Choice::new(
                "What kind of work does this request to a coding agent ask for?",
                [
                    (
                        TurnMode::Chat,
                        "Conversation, or a question answered from general knowledge without reading the project's files.",
                    ),
                    (
                        TurnMode::Inquiry,
                        "Collect information from the project: locate, list or count files, symbols or places that meet stated criteria, without drawing a conclusion.",
                    ),
                    (
                        TurnMode::Analysis,
                        "A conclusion about the project's code without changing it: explain how something works, find a cause, review, audit, judge a design, recommend or plan.",
                    ),
                    (
                        TurnMode::Code,
                        "Change the project's files: fix, implement, edit, add, remove or rename code or documents.",
                    ),
                    (
                        TurnMode::Deep,
                        "A large or risky change: a restructuring across several files or subsystems, or work the request explicitly marks as deep.",
                    ),
                ],
            )
            .map_err(|e| anyhow!("jev mode question: {e}"))?;
            let writes = Noul::new(
                "Does the request ask the agent to change, create or delete files in the project now, rather than only describe, review or plan a change?",
            )
            .map_err(|e| anyhow!("jev writes question: {e}"))?;
            let state =
                serde_json::json!({ "request": prompt, "project_language_backend": backend });
            let model = self.jev.evaluation();
            let call = model.evaluate(
                &state,
                TurnQuestions {
                    mode: &mode,
                    writes: &writes,
                },
            );
            let result = tokio::time::timeout(CLASSIFY_TIMEOUT, call)
                .await
                .map_err(|_| anyhow!("jev classification timed out after {CLASSIFY_TIMEOUT:?}"))?
                .map_err(|e| anyhow!("jev classification failed: {e}"))?;
            let mode_answer: ChoiceAnswer<TurnMode> = result.answers.mode;
            let writes_answer: NoulAnswer = result.answers.writes;
            let mode_probability = mode_answer
                .probabilities
                .get(&mode_answer.choice)
                .copied()
                .unwrap_or(mode_answer.confidence);
            Ok(TurnClassification {
                mode: mode_answer.choice,
                mode_probability,
                writes_probability: writes_answer.noul,
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn openrouter_keys_go_to_openrouter_with_its_model_name() {
            assert_eq!(
                route("sk-or-v1-x", Some("https://api.typesafe.ai/v1"), None),
                (
                    OPENROUTER_ENDPOINT.to_string(),
                    OPENROUTER_MODEL.to_string()
                )
            );
            assert_eq!(
                route("tj_x", Some("https://api.typesafe.ai/v1"), None),
                (
                    "https://api.typesafe.ai/v1/systemone".to_string(),
                    DEFAULT_MODEL.to_string()
                )
            );
            assert_eq!(route("sk-or-v1-x", None, Some("m".into())).1, "m");
        }

        #[test]
        fn endpoint_gets_systemone_suffix_once() {
            assert_eq!(
                systemone_endpoint(Some("https://api.typesafe.ai/v1")),
                "https://api.typesafe.ai/v1/systemone"
            );
            assert_eq!(
                systemone_endpoint(Some("https://x.test/v1/systemone/")),
                "https://x.test/v1/systemone"
            );
            assert_eq!(
                systemone_endpoint(None),
                "https://api.typesafe.ai/v1/systemone"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heuristic(prompt: &str) -> TurnProfile {
        TurnProfile::classify_heuristic(prompt, "cxx")
    }

    #[test]
    fn confident_answers_set_mode_permission_route_and_guardrails() {
        let prompt = "identify an architectural concern in the traversal code";
        assert_eq!(heuristic(prompt).mode, TurnMode::Chat);
        let (profile, outcome) = profile_from_classification(
            &TurnClassification {
                mode: TurnMode::Analysis,
                mode_probability: 0.91,
                writes_probability: 0.04,
            },
            heuristic(prompt),
        );
        assert_eq!(profile.mode, TurnMode::Analysis);
        assert_eq!(profile.permission_mode, PermissionMode::ReadOnly);
        assert_eq!(profile.subagent_route, SubagentRoute::IndependentAnalyst);
        assert!(matches!(outcome, ClassifierOutcome::Accepted { .. }));

        let (write_profile, _) = profile_from_classification(
            &TurnClassification {
                mode: TurnMode::Analysis,
                mode_probability: 0.7,
                writes_probability: 0.95,
            },
            heuristic("make the play button larger"),
        );
        assert_eq!(write_profile.mode, TurnMode::Code);
        assert_eq!(
            write_profile.permission_mode,
            PermissionMode::WorkspaceWrite
        );
        assert!(write_profile.guard_active(crate::profile::GUARD_STOP_GATES));
    }

    #[test]
    fn a_field_below_the_floor_escalates_without_widening_permission() {
        let prompt = "identify an architectural concern";
        let (profile, outcome) = profile_from_classification(
            &TurnClassification {
                mode: TurnMode::Code,
                mode_probability: 0.42,
                writes_probability: 0.62,
            },
            heuristic(prompt),
        );
        match outcome {
            ClassifierOutcome::Escalated { failed_fields } => {
                assert_eq!(failed_fields.len(), 2, "{failed_fields:?}");
            }
            other => panic!("expected escalation, got {other:?}"),
        }
        assert_eq!(profile.mode, TurnMode::Analysis);
        assert_eq!(profile.permission_mode, PermissionMode::ReadOnly);
    }
}
