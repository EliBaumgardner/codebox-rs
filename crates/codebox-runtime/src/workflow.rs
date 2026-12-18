use async_trait::async_trait;
use codebox_guardrails::TouchedLinesMap;
use graph_flow::{Context, Graph, GraphBuilder, GraphError, NextAction, Task, TaskResult};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowStage {
    Analyze,
    Review,
    SecondOpinion,
    Propose,
    Implement,
    Verify,
}

impl WorkflowStage {
    pub fn task_id(self) -> &'static str {
        match self {
            Self::Analyze => "analyze",
            Self::Review => "review",
            Self::SecondOpinion => "second_opinion",
            Self::Propose => "propose",
            Self::Implement => "implement",
            Self::Verify => "verify",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OuterWorkflowState {
    pub topic: String,
    pub analysis_summary: Option<String>,
    pub review_notes: Option<String>,
    pub second_opinion_notes: Option<String>,
    pub proposal_markdown: Option<String>,
    pub human_approved: bool,
    pub implementation_notes: Option<String>,
    /// Lines the Implement stage added or changed, per file; Verify gates exactly these.
    #[serde(default)]
    pub implemented_lines: TouchedLinesMap,
    pub verification_passed: bool,
    #[serde(default)]
    pub verification_notes: Option<String>,
}

/// What one stage produced: its text, whether its checks passed (only `Verify` sets this to
/// decide the run), and the lines it changed (only `Implement` changes files).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StageOutcome {
    pub text: String,
    pub passed: bool,
    pub touched_lines: TouchedLinesMap,
}

/// Runs the work of one stage. The runtime owns the order, the pause for approval and the
/// checkpointing; the harness that implements this owns the model turns and the checks, so the
/// policy layer stays free of any model or tool dependency.
#[async_trait]
pub trait StageRunner: Send + Sync {
    async fn run_stage(
        &self,
        stage: WorkflowStage,
        state: &OuterWorkflowState,
    ) -> anyhow::Result<StageOutcome>;
}

struct StageTask {
    stage: WorkflowStage,
    next: Option<WorkflowStage>,
    pause_for_approval: bool,
    runner: Arc<dyn StageRunner>,
}

impl StageTask {
    async fn run_stage(&self, state: &OuterWorkflowState) -> graph_flow::Result<StageOutcome> {
        self.runner.run_stage(self.stage, state).await.map_err(|e| {
            GraphError::TaskExecutionFailed(format!("{}: {e:#}", self.stage.task_id()))
        })
    }
}

#[async_trait]
impl Task for StageTask {
    fn id(&self) -> &str {
        self.stage.task_id()
    }

    async fn run(&self, context: Context) -> graph_flow::Result<TaskResult> {
        let mut state: OuterWorkflowState = context
            .get::<OuterWorkflowState>("workflow_state")
            .unwrap_or_default();

        match self.stage {
            WorkflowStage::Analyze => {
                state.analysis_summary = Some(self.run_stage(&state).await?.text);
            }
            WorkflowStage::Review => {
                state.review_notes = Some(self.run_stage(&state).await?.text);
            }
            WorkflowStage::SecondOpinion => {
                state.second_opinion_notes = Some(self.run_stage(&state).await?.text);
            }
            WorkflowStage::Propose => {
                if state.proposal_markdown.is_none() {
                    state.proposal_markdown = Some(self.run_stage(&state).await?.text);
                }
                context.set("workflow_state", &state)?;
                if self.pause_for_approval && !state.human_approved {
                    return Ok(TaskResult::new(
                        Some("Proposal ready — awaiting human approval before Implement".into()),
                        NextAction::WaitForInput,
                    ));
                }
            }
            WorkflowStage::Implement => {
                let outcome = self.run_stage(&state).await?;
                state.implementation_notes = Some(outcome.text);
                state.implemented_lines = outcome.touched_lines;
            }
            WorkflowStage::Verify => {
                let outcome = self.run_stage(&state).await?;
                state.verification_passed = outcome.passed;
                state.verification_notes = Some(outcome.text);
            }
        }

        context.set("workflow_state", &state)?;
        let action = match self.next {
            Some(next) => NextAction::GoTo(next.task_id().to_string()),
            None => NextAction::End,
        };
        Ok(TaskResult::new(
            Some(format!("completed {}", self.stage.task_id())),
            action,
        ))
    }
}

/// The runner of a controller built without one: every stage fails with what is missing,
/// instead of recording work that never ran.
struct NoStageRunner;

#[async_trait]
impl StageRunner for NoStageRunner {
    async fn run_stage(
        &self,
        stage: WorkflowStage,
        _state: &OuterWorkflowState,
    ) -> anyhow::Result<StageOutcome> {
        anyhow::bail!(
            "no stage runner configured for `{}`: build the controller with `WorkflowController::with_runner`",
            stage.task_id()
        )
    }
}

pub fn build_outer_workflow(runner: Arc<dyn StageRunner>) -> graph_flow::Result<Graph> {
    let order = [
        WorkflowStage::Analyze,
        WorkflowStage::Review,
        WorkflowStage::SecondOpinion,
        WorkflowStage::Propose,
        WorkflowStage::Implement,
        WorkflowStage::Verify,
    ];
    let mut builder = GraphBuilder::new("codebox_outer_workflow");
    for (idx, stage) in order.iter().enumerate() {
        builder = builder.add_task(Arc::new(StageTask {
            stage: *stage,
            next: order.get(idx + 1).copied(),
            pause_for_approval: *stage == WorkflowStage::Propose,
            runner: runner.clone(),
        }));
    }
    for pair in order.windows(2) {
        builder = builder.add_edge(pair[0].task_id(), pair[1].task_id());
    }
    builder.build()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkflowStatusReport {
    pub run_id: String,
    pub status: String,
    pub current_task: String,
    pub state: OuterWorkflowState,
}

fn status_label(st: &graph_flow::ExecutionStatus) -> String {
    match st {
        graph_flow::ExecutionStatus::Completed => "completed".into(),
        graph_flow::ExecutionStatus::WaitingForInput => "waiting_for_input".into(),
        graph_flow::ExecutionStatus::Paused { next_task_id, .. } => {
            format!("paused:{next_task_id}")
        }
    }
}

/// High-level controller wrapping `build_outer_workflow()` + `JsonFileSessionStorage`
/// for `codebox-rig workflow start|resume|status`.
pub struct WorkflowController {
    storage: Arc<crate::storage::JsonFileSessionStorage>,
    graph: Arc<Graph>,
}

impl WorkflowController {
    /// A controller whose stages fail until a runner is given: enough for `status`, which
    /// reads the checkpoint and runs nothing. `start` and `resume` need `with_runner`.
    pub fn for_project(project_root: &std::path::Path) -> graph_flow::Result<Self> {
        Self::with_runner(project_root, Arc::new(NoStageRunner))
    }

    pub fn with_runner(
        project_root: &std::path::Path,
        runner: Arc<dyn StageRunner>,
    ) -> graph_flow::Result<Self> {
        Ok(Self {
            storage: Arc::new(crate::storage::JsonFileSessionStorage::for_project(
                project_root,
            )),
            graph: Arc::new(build_outer_workflow(runner)?),
        })
    }

    pub async fn start(
        &self,
        run_id: &str,
        topic: &str,
    ) -> graph_flow::Result<WorkflowStatusReport> {
        use graph_flow::{ExecutionStatus, FlowRunner, Session, SessionStorage};

        let session = Session::new_from_task(run_id.to_string(), "analyze");
        let init_state = OuterWorkflowState {
            topic: topic.to_string(),
            ..Default::default()
        };
        session.context.set("workflow_state", &init_state)?;
        self.storage.save(session).await?;

        let runner = FlowRunner::new(self.graph.clone(), self.storage.clone());
        let mut last_status = "started".to_string();
        for _ in 0..8 {
            let res = runner.run(run_id).await?;
            last_status = status_label(&res.status);
            if matches!(
                res.status,
                ExecutionStatus::WaitingForInput | ExecutionStatus::Completed
            ) {
                break;
            }
        }
        self.status_with_label(run_id, Some(last_status)).await
    }

    pub async fn resume(
        &self,
        run_id: &str,
        approve: bool,
    ) -> graph_flow::Result<WorkflowStatusReport> {
        use graph_flow::{ExecutionStatus, FlowRunner, SessionStorage};

        let session = self
            .storage
            .get(run_id)
            .await?
            .ok_or_else(|| graph_flow::GraphError::SessionNotFound(run_id.to_string()))?;
        if approve {
            let mut st: OuterWorkflowState =
                session.context.get("workflow_state").unwrap_or_default();
            st.human_approved = true;
            session.context.set("workflow_state", &st)?;
            self.storage.save(session).await?;
        }

        let runner = FlowRunner::new(self.graph.clone(), self.storage.clone());
        let mut last_status = "resumed".to_string();
        for _ in 0..8 {
            let res = runner.run(run_id).await?;
            last_status = status_label(&res.status);
            if matches!(
                res.status,
                ExecutionStatus::WaitingForInput | ExecutionStatus::Completed
            ) {
                break;
            }
        }
        self.status_with_label(run_id, Some(last_status)).await
    }

    pub async fn status(&self, run_id: &str) -> graph_flow::Result<WorkflowStatusReport> {
        self.status_with_label(run_id, None).await
    }

    async fn status_with_label(
        &self,
        run_id: &str,
        override_status: Option<String>,
    ) -> graph_flow::Result<WorkflowStatusReport> {
        use graph_flow::SessionStorage;

        let session = self
            .storage
            .get(run_id)
            .await?
            .ok_or_else(|| graph_flow::GraphError::SessionNotFound(run_id.to_string()))?;
        let state: OuterWorkflowState = session.context.get("workflow_state").unwrap_or_default();
        let inferred = if state.verification_passed {
            "completed".to_string()
        } else if session.current_task_id == "propose" && !state.human_approved {
            "waiting_for_input".to_string()
        } else {
            "in_progress".to_string()
        };
        Ok(WorkflowStatusReport {
            run_id: run_id.to_string(),
            status: override_status.unwrap_or(inferred),
            current_task: session.current_task_id,
            state,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::JsonFileSessionStorage;
    use graph_flow::{ExecutionStatus, FlowRunner, Session, SessionStorage};
    use std::time::{SystemTime, UNIX_EPOCH};

    struct ScriptedStages {
        calls: std::sync::Mutex<Vec<WorkflowStage>>,
    }

    #[async_trait]
    impl StageRunner for ScriptedStages {
        async fn run_stage(
            &self,
            stage: WorkflowStage,
            state: &OuterWorkflowState,
        ) -> anyhow::Result<StageOutcome> {
            self.calls.lock().unwrap().push(stage);
            Ok(StageOutcome {
                text: format!("{} on {}", stage.task_id(), state.topic),
                passed: stage == WorkflowStage::Verify,
                touched_lines: if stage == WorkflowStage::Implement {
                    TouchedLinesMap::from([("Source/A.cpp".into(), vec![3, 4])])
                } else {
                    TouchedLinesMap::new()
                },
            })
        }
    }

    #[tokio::test]
    async fn outer_workflow_pauses_at_propose_and_resumes_from_json_checkpoint() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_wf_{stamp}"));
        let storage = Arc::new(JsonFileSessionStorage::new(&dir));
        let stages = Arc::new(ScriptedStages {
            calls: std::sync::Mutex::new(Vec::new()),
        });
        let graph = Arc::new(build_outer_workflow(stages.clone()).expect("graph should build"));
        let runner = FlowRunner::new(graph.clone(), storage.clone());

        let session_id = "run-001";
        let session = Session::new_from_task(session_id.to_string(), "analyze");
        let init_state = OuterWorkflowState {
            topic: "SequenceTree audio thread audit".into(),
            ..Default::default()
        };
        session.context.set("workflow_state", &init_state).unwrap();
        storage.save(session).await.unwrap();

        let mut status: Option<ExecutionStatus> = None;
        for _ in 0..8 {
            let res = runner.run(session_id).await.unwrap();
            status = Some(res.status);
            if matches!(status, Some(ExecutionStatus::WaitingForInput)) {
                break;
            }
        }
        assert!(matches!(status, Some(ExecutionStatus::WaitingForInput)));

        let unapproved = runner.run(session_id).await.unwrap();
        assert!(matches!(
            unapproved.status,
            ExecutionStatus::WaitingForInput
        ));

        let reloaded = storage.get(session_id).await.unwrap().unwrap();
        let mut st: OuterWorkflowState = reloaded.context.get("workflow_state").unwrap();
        st.human_approved = true;
        reloaded.context.set("workflow_state", &st).unwrap();
        storage.save(reloaded).await.unwrap();

        let runner2 = FlowRunner::new(graph, storage.clone());
        let mut final_status: Option<ExecutionStatus> = None;
        for _ in 0..8 {
            let res = runner2.run(session_id).await.unwrap();
            final_status = Some(res.status);
            if matches!(final_status, Some(ExecutionStatus::Completed)) {
                break;
            }
        }
        assert!(matches!(final_status, Some(ExecutionStatus::Completed)));
        let final_session = storage.get(session_id).await.unwrap().unwrap();
        let final_state: OuterWorkflowState = final_session.context.get("workflow_state").unwrap();
        assert!(final_state.verification_passed);
        assert_eq!(
            final_state
                .implemented_lines
                .get(std::path::Path::new("Source/A.cpp")),
            Some(&vec![3, 4])
        );
        assert_eq!(
            final_state.analysis_summary.as_deref(),
            Some("analyze on SequenceTree audio thread audit")
        );
        assert_eq!(
            *stages.calls.lock().unwrap(),
            vec![
                WorkflowStage::Analyze,
                WorkflowStage::Review,
                WorkflowStage::SecondOpinion,
                WorkflowStage::Propose,
                WorkflowStage::Implement,
                WorkflowStage::Verify,
            ],
            "each stage runs once; a resume without approval does not re-run Propose"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
