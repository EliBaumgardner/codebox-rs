//! A run of the harness on Rig's kernel with nobody at it: it answers its prompt, returns the run's totals and
//! writes the evaluation suite's trace, with the events, keys and tool names the suite reads. What the project's
//! flow reports for the person follows the answer. A session turn starts from the conversation so far and stops
//! when asked.

mod kernel_support;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use async_trait::async_trait;
use codebox_rig_adapter::model_driver::{ModelTurnDriver, ModelTurnResponse, ScriptedDriver};
use codebox_rig_adapter::kernel_models::provide_driver;
use codebox_rig_adapter::kernel_run::{run_on_kernel, run_session_turn, SessionTurn, KERNEL_ENGINE};
use codebox_rig_adapter::TraceToolCall;
use kernel_support::*;
use rig_core::completion::message::Message;
use rig_core::completion::ToolDefinition;

fn step(text: &str, call: Option<(&str, &str, Value)>, tokens: (u64, u64)) -> ModelTurnResponse {
    let tool_calls = call.into_iter().map(|(id, name, arguments)| TraceToolCall { id: id.to_string(), name: name.to_string(), arguments }).collect();
    ModelTurnResponse { text: text.to_string(), tool_calls, prompt_tokens: tokens.0, completion_tokens: tokens.1, ..Default::default() }
}

/// One task as a model would work it: read the file, try to append to it from the shell, edit it, answer.
/// `names` are the read, shell and edit tools it is scripted with.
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
    KernelRun { config: HarnessConfig::for_project(dir), policy: write_policy(dir), flow: None, response: None, models: Models(connector), choice }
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

/// The shapes of the events of a task of three tool steps and an answer, as the evaluation suite reads them.
fn task_shape() -> Vec<EventShape> {
    let usage = |prompt: u64, completion: u64| json!({"prompt_tokens": prompt, "completion_tokens": completion, "cost_usd": 0.0});
    let keys = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let step = |tool: &str, tokens: Value| ("agent".to_string(), vec![tool.to_string()], 1, keys(&["session_id", "source", "message", "tool_calls", "observations", "usage"]), tokens);
    vec![
        ("user".to_string(), Vec::new(), 0, keys(&["session_id", "source", "message"]), Value::Null),
        step("read_file", usage(100, 5)),
        step("run_shell", usage(120, 6)),
        step("edit_file", usage(140, 7)),
        ("agent".to_string(), Vec::new(), 0, keys(&["session_id", "source", "message", "usage"]), usage(160, 8)),
    ]
}

#[test]
fn the_trace_of_a_task_has_the_events_keys_and_tool_names_the_evaluation_suite_reads() {
    let runtime = runtime();
    let dir = cxx_project(ENGINE);
    let out = dir.join("trace.jsonl");
    let run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(task(["read", "shell", "edit"]))));
    let output = run_on_kernel(run, "session-k", "make pick add one", Some(out.clone()), runtime.handle().clone()).unwrap();

    assert_eq!(shape(&trace(&out)), task_shape());
    assert_eq!((output.turns_executed, output.guardrail_interventions, output.prompt_tokens, output.completion_tokens), (4, 1, 520, 26));
    assert_eq!((output.touched_files, output.response.as_str()), (vec!["Source/Engine.cpp".to_string()], "pick now adds one"));
    assert_eq!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(), "int Engine::pick(int a) {\n    return a + 1;\n}\n");
}

fn held(event: &Value) -> (bool, bool) {
    let gate = &event["extra"]["stop_gate"];
    (gate["held"] == json!(true), gate["findings"].to_string().contains("Missing.cpp"))
}

#[test]
fn an_ending_sent_back_is_recorded_on_the_step_it_held() {
    let runtime = runtime();
    let dir = cxx_project(ENGINE);
    let out = dir.join("trace.jsonl");
    let replies = vec![step("pick is in Source/Missing.cpp:3", None, (50, 4)), step("pick is in Source/Engine.cpp:1", None, (60, 5))];
    let run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(replies)));
    let output = run_on_kernel(run, "session-k", "where is pick?", Some(out.clone()), runtime.handle().clone()).unwrap();

    let events = trace(&out);
    let sources: Vec<&str> = events.iter().map(|event| event["source"].as_str().unwrap()).collect();
    assert_eq!(sources, ["user", "agent", "agent"]);
    assert_eq!((&events[1]["usage"], &events[2]["usage"]), (&json!({"prompt_tokens": 50, "completion_tokens": 4, "cost_usd": 0.0}), &json!({"prompt_tokens": 60, "completion_tokens": 5, "cost_usd": 0.0})));
    assert_eq!((held(&events[1]), held(&events[2])), ((true, true), (false, false)), "{}", events[1]);
    assert!(output.response.contains("Source/Engine.cpp:1") && output.turns_executed == 2, "{}", output.response);
}

#[test]
fn what_the_flow_reports_for_the_person_follows_the_answer() {
    let runtime = runtime();
    let dir = cxx_project(ENGINE);
    let ran = vec![step("", Some(("t1", "run_tree", json!({"tree_id": "helper", "state": {}}))), (40, 3)), step("done", None, (50, 4))];
    let mut run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(ran)));
    run.flow = Some(handing_flow(&dir));
    let output = run_on_kernel(run, "session-f", "fix pick", None, runtime.handle().clone()).unwrap();
    assert_eq!(output.response, "done\n\n[codebox] helper ran");

    let skipped = vec![step("done", None, (40, 3)), step("done", None, (50, 4))];
    let mut run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(skipped)));
    run.flow = Some(handing_flow(&dir));
    let output = run_on_kernel(run, "session-g", "fix pick", None, runtime.handle().clone()).unwrap();
    assert!(output.response.contains("Tree helper was handed to the agent (before you finish) and was not run"), "{}", output.response);
    assert_eq!(output.turns_executed, 2, "a turn that ends without the tree it was handed is sent back once, then stopped with the reason");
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
fn a_run_whose_model_fails_answers_that_it_needs_the_user_and_why() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let run = kernel_run(&dir, &runtime, Arc::new(Unreachable));

    let output = run_on_kernel(run, "session-2", "make pick add one", None, runtime.handle().clone()).unwrap();

    assert!(output.response.contains("needs you") && output.response.contains("the model cannot be reached"), "{}", output.response);
    assert_eq!(output.response_outcome.as_deref(), Some("needsYou"));
}

/// Keeps the conversation each request gave it and answers each from its replies, waiting `wait` first.
struct Remembering {
    asked: std::sync::Mutex<Vec<Vec<Message>>>,
    replies: std::sync::Mutex<std::collections::VecDeque<ModelTurnResponse>>,
    wait: std::time::Duration,
}

impl Remembering {
    fn new(replies: &[&str], wait: std::time::Duration) -> Self {
        let replies = replies.iter().map(|text| step(text, None, (10, 2))).collect();
        Self { asked: std::sync::Mutex::new(Vec::new()), replies: std::sync::Mutex::new(replies), wait }
    }
}

#[async_trait]
impl ModelTurnDriver for Remembering {
    async fn next_turn(&self, _: &str, messages: &[Message], _: &[ToolDefinition]) -> anyhow::Result<ModelTurnResponse> {
        self.asked.lock().unwrap().push(messages.to_vec());
        tokio::time::sleep(self.wait).await;
        self.replies.lock().unwrap().pop_front().ok_or_else(|| anyhow::anyhow!("the driver has no reply left"))
    }
}

fn said(messages: &[Message]) -> String {
    serde_json::to_string(messages).unwrap()
}

#[test]
fn a_session_turn_starts_from_the_conversation_so_far_and_gives_back_the_one_it_ends_with() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let driver = Arc::new(Remembering::new(&["Noted, Ada.", "Your name is Ada."], std::time::Duration::ZERO));
    let fresh = || SessionTurn { earlier: Vec::new(), stop: Arc::new(AtomicBool::new(false)) };

    let first = kernel_run(&dir, &runtime, driver.clone());
    let after_first = run_session_turn(first, "session-3", "my name is Ada", None, runtime.handle().clone(), fresh()).unwrap().conversation;
    assert!(said(&after_first).contains("my name is Ada") && said(&after_first).contains("Noted, Ada."), "{}", said(&after_first));

    let out = dir.join("second.jsonl");
    let second = kernel_run(&dir, &runtime, driver.clone());
    let turn = SessionTurn { earlier: after_first.clone(), ..fresh() };
    let ended = run_session_turn(second, "session-3", "what is my name?", Some(out.clone()), runtime.handle().clone(), turn).unwrap();
    let (output, after_second) = (ended.output, ended.conversation);

    assert!(output.response.contains("Your name is Ada."), "{}", output.response);
    let asked = driver.asked.lock().unwrap();
    assert!(said(&asked[1]).contains("my name is Ada") && said(&asked[1]).contains("what is my name?"), "{}", said(&asked[1]));
    assert_eq!(&after_second[..after_first.len()], &after_first[..]);
    assert!(said(&after_second[after_first.len()..]).contains("Your name is Ada."), "{}", said(&after_second));
    let events = trace(&out);
    let sources: Vec<&str> = events.iter().map(|event| event["source"].as_str().unwrap()).collect();
    assert_eq!((sources, &events[0]["message"]), (vec!["user", "agent"], &json!("what is my name?")));
}

#[test]
fn a_session_turn_whose_stop_is_raised_ends_without_waiting_for_the_model() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let run = kernel_run(&dir, &runtime, Arc::new(Remembering::new(&["too late"], std::time::Duration::from_secs(60))));
    let stop = Arc::new(AtomicBool::new(false));
    let raise = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        raise.store(true, std::sync::atomic::Ordering::SeqCst);
    });

    let started = std::time::Instant::now();
    let ended = run_session_turn(run, "session-4", "make pick add one", None, runtime.handle().clone(), SessionTurn { earlier: Vec::new(), stop });

    assert!(started.elapsed() < std::time::Duration::from_secs(20), "the run waited {:?}", started.elapsed());
    assert!(ended.is_err_and(|why| why.to_string().contains("stopped")));
}

#[test]
fn a_run_returns_the_directory_the_agent_moved_to_so_the_session_starts_its_next_prompt_there() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let moves = vec![step("Moving.", Some(("m1", "change_directory", json!({"path": "Source"}))), (10, 2)), step("Now in Source.", None, (12, 2))];
    let run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(moves)));

    let output = run_on_kernel(run, "session-5", "work in Source", None, runtime.handle().clone()).unwrap();

    assert_eq!(fs::canonicalize(&output.project_dir).unwrap(), fs::canonicalize(dir.join("Source")).unwrap(), "{}", output.response);
}

#[test]
fn workspace_list_is_bounded_refreshes_and_honours_explicit_queries() {
    let dir = cxx_project(ENGINE);
    fs::create_dir_all(dir.join("Dependencies/lib")).unwrap();
    for index in 0..90 {
        fs::write(dir.join(format!("asset-{index}.txt")), "").unwrap();
        fs::write(dir.join(format!("Dependencies/lib/unit-{index}.cpp")), "").unwrap();
    }
    let runtime = runtime();
    let out = dir.join("trace.jsonl");
    let steps = vec![
        step("", Some(("a", "list", json!({}))), (1, 1)),
        step("", Some(("b", "list", json!({}))), (1, 1)),
        step("", Some(("c", "write", json!({"path":"Added.h", "content":"#pragma once\n"}))), (1, 1)),
        step("", Some(("d", "list", json!({}))), (1, 1)),
        step("", Some(("e", "list", json!({"glob":"**/Engine.cpp"}))), (1, 1)),
        step("", Some(("f", "list", json!({"depth":3}))), (1, 1)),
        step("Done", None, (1, 1)),
    ];
    let mut run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(steps)));
    assert!(!run.config.turn_profile_override.source_first);
    run.config.turn_profile_override = codebox_rig_adapter::TurnProfileOverride::from_toml_str("source_first = true").unwrap();
    run_on_kernel(run, "listing", "add Added.h", Some(out.clone()), runtime.handle().clone()).unwrap();
    let events = trace(&out);
    let obs = |i: usize| events[i]["observations"][0]["content"].as_str().unwrap();
    assert!(obs(1).starts_with("Source/\n"), "{}", obs(1));
    assert!(obs(1).contains("omitted") && !obs(1).contains("unit-"));
    assert!(obs(2).contains("Same listing"), "{}", obs(2));
    assert!(obs(4).contains("Added.h"), "{} {}", obs(3), obs(4));
    assert!(obs(5).contains("Source/Engine.cpp"));
    assert!(obs(6).contains("Dependencies/lib/unit-89.cpp"));
}
