use async_trait::async_trait;
use graph_flow::{Context, Graph, GraphBuilder, NextAction, Task, TaskResult};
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OuterWorkflowState {
    pub topic: String,
    pub analysis_summary: Option<String>,
    pub review_notes: Option<String>,
    pub second_opinion_notes: Option<String>,
    pub proposal_markdown: Option<String>,
    pub human_approved: bool,
    pub implementation_notes: Option<String>,
    pub verification_passed: bool,
}

struct StageTask {
    id: &'static str,
    next: Option<&'static str>,
    pause_for_approval: bool,
}

#[async_trait]
impl Task for StageTask {
    fn id(&self) -> &str {
        self.id
    }

    async fn run(&self, context: Context) -> graph_flow::Result<TaskResult> {
        let mut state: OuterWorkflowState = context
            .get::<OuterWorkflowState>("workflow_state")
            .unwrap_or_default();

        match self.id {
            "analyze" => {
                state.analysis_summary = Some(format!("Analyzed: {}", state.topic));
            }
            "review" => {
                state.review_notes = Some("Advisor review complete".into());
            }
            "second_opinion" => {
                state.second_opinion_notes = Some("Fresh second-opinion audit complete".into());
            }
            "propose" => {
                state.proposal_markdown = Some(format!("Proposal drafted for {}", state.topic));
                context.set("workflow_state", &state)?;
                if self.pause_for_approval && !state.human_approved {
                    return Ok(TaskResult::new(
                        Some("Proposal ready — awaiting human approval before Implement".into()),
                        NextAction::WaitForInput,
                    ));
                }
            }
            "implement" => {
                state.implementation_notes = Some("Implementation applied".into());
            }
            "verify" => {
                state.verification_passed = true;
            }
            _ => {}
        }

        context.set("workflow_state", &state)?;
        let action = match self.next {
            Some(next_id) => NextAction::GoTo(next_id.to_string()),
            None => NextAction::End,
        };
        Ok(TaskResult::new(Some(format!("completed {}", self.id)), action))
    }
}

pub fn build_outer_workflow() -> graph_flow::Result<Graph> {
    let analyze = Arc::new(StageTask {
        id: "analyze",
        next: Some("review"),
        pause_for_approval: false,
    });
    let review = Arc::new(StageTask {
        id: "review",
        next: Some("second_opinion"),
        pause_for_approval: false,
    });
    let second_opinion = Arc::new(StageTask {
        id: "second_opinion",
        next: Some("propose"),
        pause_for_approval: false,
    });
    let propose = Arc::new(StageTask {
        id: "propose",
        next: Some("implement"),
        pause_for_approval: true,
    });
    let implement = Arc::new(StageTask {
        id: "implement",
        next: Some("verify"),
        pause_for_approval: false,
    });
    let verify = Arc::new(StageTask {
        id: "verify",
        next: None,
        pause_for_approval: false,
    });

    GraphBuilder::new("codebox_outer_workflow")
        .add_task(analyze)
        .add_task(review)
        .add_task(second_opinion)
        .add_task(propose)
        .add_task(implement)
        .add_task(verify)
        .add_edge("analyze", "review")
        .add_edge("review", "second_opinion")
        .add_edge("second_opinion", "propose")
        .add_edge("propose", "implement")
        .add_edge("implement", "verify")
        .build()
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
    pub fn for_project(project_root: &std::path::Path) -> graph_flow::Result<Self> {
        Ok(Self {
            storage: Arc::new(crate::storage::JsonFileSessionStorage::for_project(project_root)),
            graph: Arc::new(build_outer_workflow()?),
        })
    }

    pub async fn start(&self, run_id: &str, topic: &str) -> graph_flow::Result<WorkflowStatusReport> {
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

    #[tokio::test]
    async fn outer_workflow_pauses_at_propose_and_resumes_from_json_checkpoint() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("codebox_wf_{stamp}"));
        let storage = Arc::new(JsonFileSessionStorage::new(&dir));
        let graph = Arc::new(build_outer_workflow().expect("graph should build"));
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

        let _ = std::fs::remove_dir_all(&dir);
    }
}
