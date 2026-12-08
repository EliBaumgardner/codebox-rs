//! A run of the harness on Rig's kernel with nobody at it: it answers its prompt, returns what the hand-written
//! loop's headless run returns and writes the evaluation suite's trace, event for event as the loop writes it
//! for the same scripted task. Run with `--features tui`.
#![cfg(feature = "tui")]

mod kernel_support;

use std::sync::Arc;

use async_trait::async_trait;
use codebox_rig_adapter::agent_loop::{run_multi_turn_agent, ModelTurnDriver, ModelTurnResponse, ScriptedDriver};
use codebox_rig_adapter::kernel_models::provide_driver;
use codebox_rig_adapter::kernel_run::{run_on_kernel, KERNEL_ENGINE};
use codebox_rig_adapter::TraceToolCall;
use kernel_support::*;
use rig_core::completion::message::Message;
use rig_core::completion::ToolDefinition;

fn step(text: &str, call: Option<(&str, &str, Value)>, tokens: (u64, u64)) -> ModelTurnResponse {
    let tool_calls = call.into_iter().map(|(id, name, arguments)| TraceToolCall { id: id.to_string(), name: name.to_string(), arguments }).collect();
    ModelTurnResponse { text: text.to_string(), tool_calls, prompt_tokens: tokens.0, completion_tokens: tokens.1, ..Default::default() }
}

/// One task as a model would work it: read the file, try to append to it from the shell, edit it, answer.
/// `names` are the read, shell and edit tools of the loop it is scripted for.
fn task(names: [&str; 3]) -> Vec<ModelTurnResponse> {
    vec![
        step("Reading.", Some(("c1", names[0], json!({"path": "Source/Engine.cpp"}))), (100, 5)),
        step("", Some(("c2", names[1], json!({"command": "echo '// x' >> Source/Engine.cpp"}))), (120, 6)),
        step("Editing.", Some(("c3", names[2], if names[2] == "edit" {
            json!({"path": "Source/Engine.cpp", "edits": [{"old_text": "    return a;", "new_text": "    return a + 1;"}]})
        } else {
            json!({"path": "Source/Engine.cpp", "old_text": "    return a;", "new_text": "    return a + 1;"})
        })), (140, 7)),
        step("pick now adds one", None, (160, 8)),
    ]
}

fn trace(path: &Path) -> Vec<Value> {
    fs::read_to_string(path).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn kernel_run(dir: &Path, runtime: &tokio::runtime::Runtime, driver: Arc<dyn ModelTurnDriver>) -> KernelRun {
    let mut connector = Connector::default();
    let choice = provide_driver(&mut connector, "scripted-driver", "one", driver, runtime.handle().clone()).unwrap();
    KernelRun { config: HarnessConfig::for_project(dir), policy: write_policy(dir), flow: None, models: Models(connector), choice }
}

#[test]
fn a_run_nobody_sits_at_answers_its_prompt_and_writes_the_trace() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let out = dir.join("trace.jsonl");
    let run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(task(["read", "shell", "edit"]))));

    let output = run_on_kernel(run, "session-1", "make pick add one", Some(out.clone()), runtime.handle().clone()).unwrap();

    assert!(output.response.contains("pick now adds one"), "{}", output.response);
    assert_eq!((output.engine.as_str(), output.turns_executed, output.guardrail_interventions), (KERNEL_ENGINE, 4, 1));
    assert_eq!((output.prompt_tokens, output.completion_tokens, output.context_tokens, output.tokens_estimated), (520, 26, 168, false));
    assert_eq!(output.touched_files, vec!["Source/Engine.cpp".to_string()]);
    assert!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap().contains("return a + 1;"));

    let events = trace(&out);
    let sources: Vec<&str> = events.iter().map(|event| event["source"].as_str().unwrap()).collect();
    assert_eq!(sources, ["user", "agent", "agent", "agent", "agent"]);
    assert_eq!(events[0]["message"], "make pick add one");
    assert_eq!(events[0]["extra"]["turn_policy"]["permission_mode"], json!(output.policy.permission_mode));
    assert_eq!(events[0]["extra"]["project_dir"], dir.display().to_string());
    assert_eq!((&events[1]["message"], &events[1]["tool_calls"][0]["name"], &events[1]["observations"][0]["call_id"]), (&json!("Reading."), &json!("read_file"), &json!("c1")));
    assert!(events[1]["observations"][0]["content"].as_str().unwrap().contains("Engine::pick"), "{}", events[1]);
    assert!(events[2]["observations"][0]["content"].as_str().unwrap().contains("BLOCKED [shell_write_into_guarded_folder]"), "{}", events[2]);
    assert_eq!(events[3]["usage"], json!({"prompt_tokens": 140, "completion_tokens": 7, "cost_usd": 0.0}));
    assert_eq!((&events[4]["message"], events[4].get("tool_calls")), (&json!("pick now adds one"), None));
}

/// One trace event as the comparison reads it: its source, its tool names, how many results, its keys, its tokens.
type EventShape = (String, Vec<String>, usize, Vec<String>, Value);

fn shape(events: &[Value]) -> Vec<EventShape> {
    let count = |event: &Value, key: &str| event.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let names = |event: &Value| event.get("tool_calls").and_then(Value::as_array).map_or(Vec::new(), |calls| calls.iter().map(|call| call["name"].as_str().unwrap().to_string()).collect());
    let keys = |event: &Value| event.as_object().unwrap().keys().filter(|key| *key != "extra").cloned().collect();
    events.iter().map(|event| (event["source"].as_str().unwrap().to_string(), names(event), count(event, "observations"), keys(event), event.get("usage").cloned().unwrap_or(Value::Null))).collect()
}

#[test]
fn the_kernel_writes_the_trace_event_for_event_as_the_loop_does_for_the_same_task() {
    let runtime = runtime();
    let kernel_dir = cxx_project(ENGINE);
    let kernel_out = kernel_dir.join("trace.jsonl");
    let run = kernel_run(&kernel_dir, &runtime, Arc::new(ScriptedDriver::new(task(["read", "shell", "edit"]))));
    let kernel = run_on_kernel(run, "session-k", "make pick add one", Some(kernel_out.clone()), runtime.handle().clone()).unwrap();

    let loop_dir = cxx_project(ENGINE);
    let loop_out = loop_dir.join("trace.jsonl");
    let driver = ScriptedDriver::new(task(["read_file", "run_shell", "edit_file"]));
    let looped = runtime.block_on(run_multi_turn_agent(&driver, "session-l", "make pick add one", HarnessConfig::for_project(&loop_dir), write_policy(&loop_dir), Some(&loop_out))).unwrap();

    assert_eq!(shape(&trace(&kernel_out)), shape(&trace(&loop_out)));
    assert_eq!((kernel.turns_executed, kernel.guardrail_interventions, kernel.prompt_tokens, kernel.completion_tokens), (looped.turns_executed, looped.guardrail_interventions, looped.total_prompt_tokens, looped.total_completion_tokens));
    assert_eq!(kernel.touched_files, looped.touched_files);
    assert_eq!(kernel.response, looped.response);
    assert_eq!(fs::read_to_string(kernel_dir.join("Source/Engine.cpp")).unwrap(), fs::read_to_string(loop_dir.join("Source/Engine.cpp")).unwrap());
}

fn held(event: &Value) -> (bool, bool) {
    let gate = &event["extra"]["stop_gate"];
    (gate["held"] == json!(true), gate["findings"].to_string().contains("Missing.cpp"))
}

#[test]
fn an_ending_sent_back_is_recorded_on_the_step_it_held_as_the_loop_records_it() {
    let runtime = runtime();
    let replies = || vec![step("pick is in Source/Missing.cpp:3", None, (50, 4)), step("pick is in Source/Engine.cpp:1", None, (60, 5))];
    let kernel_dir = cxx_project(ENGINE);
    let kernel_out = kernel_dir.join("trace.jsonl");
    let run = kernel_run(&kernel_dir, &runtime, Arc::new(ScriptedDriver::new(replies())));
    let kernel = run_on_kernel(run, "session-k", "where is pick?", Some(kernel_out.clone()), runtime.handle().clone()).unwrap();

    let loop_dir = cxx_project(ENGINE);
    let loop_out = loop_dir.join("trace.jsonl");
    let driver = ScriptedDriver::new(replies());
    runtime.block_on(run_multi_turn_agent(&driver, "session-l", "where is pick?", HarnessConfig::for_project(&loop_dir), write_policy(&loop_dir), Some(&loop_out))).unwrap();

    let (kernel_events, loop_events) = (trace(&kernel_out), trace(&loop_out));
    assert_eq!(shape(&kernel_events), shape(&loop_events));
    assert_eq!((held(&kernel_events[1]), held(&kernel_events[2])), ((true, true), (false, false)), "{}", kernel_events[1]);
    assert_eq!((held(&loop_events[1]), held(&loop_events[2])), ((true, true), (false, false)), "{}", loop_events[1]);
    assert!(kernel.response.contains("Source/Engine.cpp:1") && kernel.turns_executed == 2, "{}", kernel.response);
}

#[test]
fn a_model_that_reports_no_tokens_has_them_estimated_and_marked_so() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(vec![step("pick is in Source/Engine.cpp:1", None, (0, 0))])));

    let output = run_on_kernel(run, "session-3", "where is pick?", None, runtime.handle().clone()).unwrap();

    assert_eq!((output.prompt_tokens, output.completion_tokens, output.context_tokens, output.tokens_estimated), (4, 8, 12, true), "{}", output.response);
}

struct Unreachable;

#[async_trait]
impl ModelTurnDriver for Unreachable {
    async fn next_turn(&self, _: &str, _: &[Message], _: &[ToolDefinition]) -> anyhow::Result<ModelTurnResponse> {
        Err(anyhow::anyhow!("the model cannot be reached"))
    }
}

#[test]
fn a_run_whose_model_fails_returns_the_reason() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let run = kernel_run(&dir, &runtime, Arc::new(Unreachable));

    let failed = run_on_kernel(run, "session-2", "make pick add one", None, runtime.handle().clone()).map(|output| output.response).map_err(|error| format!("{error:#}"));

    assert!(matches!(&failed, Err(why) if why.contains("the run ended with no answer") && why.contains("the model cannot be reached")), "{failed:?}");
}
