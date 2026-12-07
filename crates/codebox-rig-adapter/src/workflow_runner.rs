//! Model-backed stages for the runtime's outer workflow.
//!
//! `codebox-runtime` owns the stage order, the pause for approval and the JSON checkpoints; this
//! runner does each stage's work. Every model stage is a full tool-loop run on a fresh driver
//! (no shared `--resume` state), so Second Opinion is a reader that has not seen the review.
//! Analysis stages are read-only; Implement runs with writes and every write guardrail, and its
//! own Stop gate; Verify is deterministic and gates exactly the lines Implement changed.

use crate::agent_loop::{build_subagent_driver, run_multi_turn_agent, ModelTurnDriver, MultiTurnRunResult};
use crate::config::HarnessConfig;
use crate::{detect_cxx_workspace, is_cxx_source_path, TurnPolicyBridge};
use anyhow::{anyhow, Result};
use std::path::PathBuf;
use async_trait::async_trait;
use codebox_cxx::{LanguageBackend, NativeCxxBackend};
use codebox_guardrails::TouchedLinesMap;
use codebox_runtime::{
    OuterWorkflowState, PermissionMode, StageOutcome, StageRunner, TurnMode, TurnProfile,
    WorkflowStage,
};

pub struct ModelStageRunner {
    config: HarnessConfig,
    trace_dir: Option<PathBuf>,
}

impl ModelStageRunner {
    pub fn new(config: HarnessConfig) -> Self {
        Self {
            config,
            trace_dir: None,
        }
    }

    /// Write each model stage's run trace to `<dir>/<stage>.jsonl`, so a stage's tool calls can be
    /// read after the workflow pauses or ends.
    pub fn with_trace_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.trace_dir = Some(dir.into());
        self
    }

    fn driver(&self) -> Result<Box<dyn ModelTurnDriver>> {
        let built = match &self.config.subagent_factory {
            Some(factory) => (factory.0)(),
            None => build_subagent_driver(&self.config.provider),
        };
        built.ok_or_else(|| {
            anyhow!(
                "workflow stages need a model provider that can start a fresh conversation (claude-cli, agy-cli, gemini-cli, codex-cli or an API provider); `{}` cannot",
                self.config.provider.provider
            )
        })
    }

    async fn model_stage(
        &self,
        stage: WorkflowStage,
        permission_mode: PermissionMode,
        mode: TurnMode,
        prompt: String,
    ) -> Result<MultiTurnRunResult> {
        let driver = self.driver()?;
        let mut config = self.config.clone();
        config.turn_profile_override.mode = Some(mode);
        config.turn_profile_override.permission_mode = Some(permission_mode);
        let backend = if detect_cxx_workspace(&config.project_dir) {
            "cxx"
        } else {
            "general"
        };
        let profile = config
            .turn_profile_override
            .apply_to(TurnProfile::for_mode(permission_mode, backend));
        let policy = TurnPolicyBridge::from_profile_for_project(profile, &config.project_dir);
        let session_id = format!("workflow-{}", stage.task_id());
        let trace = match &self.trace_dir {
            Some(dir) => {
                std::fs::create_dir_all(dir)?;
                Some(dir.join(format!("{}.jsonl", stage.task_id())))
            }
            None => None,
        };
        run_multi_turn_agent(
            driver.as_ref(),
            &session_id,
            &prompt,
            config,
            policy,
            trace.as_deref(),
        )
        .await
    }

    async fn read_only(&self, stage: WorkflowStage, prompt: String) -> Result<StageOutcome> {
        let run = self
            .model_stage(stage, PermissionMode::ReadOnly, TurnMode::Analysis, prompt)
            .await?;
        Ok(StageOutcome {
            text: run.response,
            passed: run.unresolved_stop_findings.is_empty(),
            touched_lines: TouchedLinesMap::new(),
        })
    }

    async fn verify(&self, state: &OuterWorkflowState) -> Result<StageOutcome> {
        let project_dir = &self.config.project_dir;
        let cxx_lines: TouchedLinesMap = state
            .implemented_lines
            .iter()
            .filter(|(path, _)| is_cxx_source_path(path))
            .map(|(path, lines)| (path.clone(), lines.clone()))
            .collect();
        if cxx_lines.is_empty() || !detect_cxx_workspace(project_dir) {
            let changed = state.implemented_lines.len();
            let text = if changed == 0 {
                "Implement left no changed lines, so there is nothing to gate.".to_string()
            } else {
                format!("Implement changed {changed} file(s) and none is C++ source, so there are no C++ gates to run.")
            };
            return Ok(StageOutcome {
                text,
                passed: true,
                touched_lines: TouchedLinesMap::new(),
            });
        }
        let report = NativeCxxBackend::new(project_dir)
            .verify_build_and_gates(project_dir, &cxx_lines)
            .await?;
        Ok(StageOutcome {
            text: serde_json::to_string_pretty(&report)?,
            passed: report.passed,
            touched_lines: TouchedLinesMap::new(),
        })
    }
}

fn section(title: &str, body: Option<&str>) -> String {
    format!("## {title}\n{}\n", body.unwrap_or("(none)"))
}

#[async_trait]
impl StageRunner for ModelStageRunner {
    async fn run_stage(
        &self,
        stage: WorkflowStage,
        state: &OuterWorkflowState,
    ) -> Result<StageOutcome> {
        let topic = &state.topic;
        match stage {
            WorkflowStage::Analyze => {
                self.read_only(
                    stage,
                    format!(
                        "Analyse this topic in the repository and report what you find.\n\nTopic: {topic}\n\n\
                         Establish how the code works now before judging it. Cite every finding as file:line with the \
                         exact text it rests on, check your citations with verify_claims, separate fact from inference, \
                         and rank findings by consequence."
                    ),
                )
                .await
            }
            WorkflowStage::Review => {
                self.read_only(
                    stage,
                    format!(
                        "Review this analysis against the code as it is now. Re-open every cited file:line and verify it \
                         (use verify_claims). Report what survives, what is wrong with the correction, and what the \
                         analysis missed.\n\n{}{}",
                        section("Topic", Some(topic)),
                        section("Analysis", state.analysis_summary.as_deref())
                    ),
                )
                .await
            }
            WorkflowStage::SecondOpinion => {
                self.read_only(
                    stage,
                    format!(
                        "Give an independent second opinion on this analysis. You have not seen any review of it. Check its \
                         claims against the code yourself and say where you agree, where you do not and why, with file:line \
                         evidence.\n\n{}{}",
                        section("Topic", Some(topic)),
                        section("Analysis", state.analysis_summary.as_deref())
                    ),
                )
                .await
            }
            WorkflowStage::Propose => {
                self.read_only(
                    stage,
                    format!(
                        "Write a numbered, step-by-step implementation plan in Markdown from the findings that survived \
                         review. Each step names the file, the function and the concrete change, and the reason it was \
                         judged on. Build only on findings the review and second opinion did not refute; end with the \
                         decisions the owner must make.\n\n{}{}{}{}",
                        section("Topic", Some(topic)),
                        section("Analysis", state.analysis_summary.as_deref()),
                        section("Review", state.review_notes.as_deref()),
                        section("Second opinion", state.second_opinion_notes.as_deref())
                    ),
                )
                .await
            }
            WorkflowStage::Implement => {
                let run = self
                    .model_stage(
                        stage,
                        PermissionMode::WorkspaceWrite,
                        TurnMode::Code,
                        format!(
                            "The owner approved this plan. Implement it step by step with edit_file/write_file (or \
                             refactor_tool), then report each change by file and function.\n\n{}",
                            section("Approved plan", state.proposal_markdown.as_deref())
                        ),
                    )
                    .await?;
                Ok(StageOutcome {
                    text: run.response,
                    passed: run.unresolved_stop_findings.is_empty(),
                    touched_lines: run.touched_lines,
                })
            }
            WorkflowStage::Verify => self.verify(state).await,
        }
    }
}
