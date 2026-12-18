//! The workflow's model stages run on Rig's kernel: an analysis stage answers read-only, and Implement edits the
//! project and gives Verify the lines it changed.

mod kernel_support;

use std::sync::Arc;

use codebox_rig_adapter::model_driver::{ModelTurnDriver, ModelTurnResponse, ScriptedDriver};
use codebox_rig_adapter::{ModelStageRunner, SubagentFactory, TraceToolCall};
use codebox_runtime::{OuterWorkflowState, StageRunner, WorkflowStage};
use kernel_support::*;

fn reply(text: &str, call: Option<(&str, Value)>) -> ModelTurnResponse {
    let tool_calls = call
        .into_iter()
        .map(|(name, arguments)| TraceToolCall {
            id: "w1".to_string(),
            name: name.to_string(),
            arguments,
        })
        .collect();
    ModelTurnResponse {
        text: text.to_string(),
        tool_calls,
        prompt_tokens: 10,
        completion_tokens: 2,
        ..Default::default()
    }
}

/// A stage runner whose model answers from `replies`. The project names no decision model, so the scripted
/// replies are not sent to the account of whoever runs the test for judging.
fn runner(dir: &Path, replies: Vec<ModelTurnResponse>) -> ModelStageRunner {
    fs::write(
        dir.join(".treejev.json"),
        json!({"evaluationMode": "mock"}).to_string(),
    )
    .unwrap();
    let mut config = HarnessConfig::for_project(dir);
    let replies = Arc::new(std::sync::Mutex::new(Some(replies)));
    config.subagent_factory = Some(SubagentFactory(Arc::new(move || {
        let replies = replies.lock().unwrap().take()?;
        Some(Box::new(ScriptedDriver::new(replies)) as Box<dyn ModelTurnDriver>)
    })));
    ModelStageRunner::new(config)
}

fn state() -> OuterWorkflowState {
    OuterWorkflowState {
        topic: "pick".to_string(),
        proposal_markdown: Some("1. Make pick add one.".to_string()),
        human_approved: true,
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_analysis_stage_answers_on_the_kernel_and_may_not_write() {
    let dir = cxx_project(ENGINE);
    let write =
        json!({"path": "Source/Engine.cpp", "content": "int Engine::pick(int a) { return 0; }\n"});
    let runner = runner(
        &dir,
        vec![
            reply("", Some(("write", write))),
            reply("pick returns its argument", None),
        ],
    );

    let outcome = runner
        .run_stage(WorkflowStage::Analyze, &state())
        .await
        .unwrap();

    assert!(
        outcome.text.contains("pick returns its argument"),
        "{}",
        outcome.text
    );
    assert!(outcome.passed && outcome.touched_lines.is_empty());
    assert_eq!(
        fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(),
        ENGINE
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn implement_edits_on_the_kernel_and_hands_verify_the_lines_it_changed() {
    let dir = cxx_project(ENGINE);
    let edit = json!({"path": "Source/Engine.cpp", "edits": [{"old_text": "    return a;", "new_text": "    return a + 1;"}]});
    let runner = runner(
        &dir,
        vec![
            reply("Editing.", Some(("edit", edit))),
            reply("Source/Engine.cpp: Engine::pick now adds one.", None),
        ],
    );

    let outcome = runner
        .run_stage(WorkflowStage::Implement, &state())
        .await
        .unwrap();

    assert!(outcome.text.contains("now adds one"), "{}", outcome.text);
    assert!(
        fs::read_to_string(dir.join("Source/Engine.cpp"))
            .unwrap()
            .contains("return a + 1;")
    );
    assert_eq!(
        outcome.touched_lines.get(Path::new("Source/Engine.cpp")),
        Some(&vec![2]),
        "{:?}",
        outcome.touched_lines
    );
}
