//! A run of the harness on Rig's kernel with nobody at it: it answers its prompt, returns the run's totals and
//! writes the evaluation suite's trace, with the events, keys and tool names the suite reads. What the project's
//! flow reports for the person follows the answer. A session turn starts from the conversation so far and stops
//! when asked. A model call whose reply Rig leaves out of the conversation is charged once and has its own event.

mod kernel_support;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use async_trait::async_trait;
use codebox_rig_adapter::TraceToolCall;
use codebox_rig_adapter::kernel_models::provide_driver;
use codebox_rig_adapter::kernel_run::{
    KERNEL_ENGINE, SessionTurn, run_on_kernel, run_session_turn,
};
use codebox_rig_adapter::model_driver::{ModelTurnDriver, ModelTurnResponse, ScriptedDriver};
use kernel_support::*;
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::Message;

fn step(text: &str, call: Option<(&str, &str, Value)>, tokens: (u64, u64)) -> ModelTurnResponse {
    let tool_calls = call
        .into_iter()
        .map(|(id, name, arguments)| TraceToolCall {
            id: id.to_string(),
            name: name.to_string(),
            arguments,
        })
        .collect();
    ModelTurnResponse {
        text: text.to_string(),
        tool_calls,
        prompt_tokens: tokens.0,
        completion_tokens: tokens.1,
        ..Default::default()
    }
}

/// One task as a model would work it: read the file, try to append to it from the shell, edit it, answer.
/// `names` are the read, shell and edit tools it is scripted with.
fn task(names: [&str; 3]) -> Vec<ModelTurnResponse> {
    vec![
        step(
            "Reading.",
            Some(("c1", names[0], json!({"path": "Source/Engine.cpp"}))),
            (100, 5),
        ),
        step(
            "",
            Some((
                "c2",
                names[1],
                json!({"command": "echo '// x' >> Source/Engine.cpp"}),
            )),
            (120, 6),
        ),
        step(
            "Editing.",
            Some((
                "c3",
                names[2],
                if names[2] == "edit" {
                    json!({"path": "Source/Engine.cpp", "edits": [{"old_text": "    return a;", "new_text": "    return a + 1;"}]})
                } else {
                    json!({"path": "Source/Engine.cpp", "old_text": "    return a;", "new_text": "    return a + 1;"})
                },
            )),
            (140, 7),
        ),
        step("pick now adds one", None, (160, 8)),
    ]
}

fn trace(path: &Path) -> Vec<Value> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn kernel_run(
    dir: &Path,
    runtime: &tokio::runtime::Runtime,
    driver: Arc<dyn ModelTurnDriver>,
) -> KernelRun {
    let mut connector = Connector::default();
    let choice = provide_driver(
        &mut connector,
        "scripted-driver",
        "one",
        driver,
        runtime.handle().clone(),
    )
    .unwrap();
    KernelRun {
        config: HarnessConfig::for_project(dir),
        policy: write_policy(dir),
        flow: None,
        response: None,
        models: Models(connector),
        choice,
        session_id: None,
    }
}

/// A run whose model is the scripted one of `turns`, which can end a reply at the output limit.
fn scripted_run(
    dir: &Path,
    policy: TurnPolicyBridge,
    turns: Vec<Vec<MockStreamEvent>>,
) -> KernelRun {
    let (_, models) = scripted(turns);
    KernelRun {
        config: HarnessConfig::for_project(dir),
        policy,
        flow: None,
        response: None,
        models,
        choice: SCRIPTED.to_string(),
        session_id: None,
    }
}

fn tokens(event: &Value) -> u64 {
    event["usage"]["prompt_tokens"].as_u64().unwrap_or(0)
        + event["usage"]["completion_tokens"].as_u64().unwrap_or(0)
}

#[test]
fn a_reply_cut_off_with_nothing_in_it_is_charged_once_and_fails_the_turn_it_is_not_recovered_in() {
    let dir = header_project();
    let runtime = runtime();
    let out = dir.join("trace.jsonl");
    let turns = vec![
        counted(
            vec![MockStreamEvent::tool_call(
                "r1",
                "read",
                json!({"path": HALF_PATH}),
            )],
            (100, 5),
        ),
        cut_off((120, 64)),
    ];
    let run = scripted_run(&dir, write_policy(&dir), turns);

    let output = run_on_kernel(
        run,
        "session-c",
        "make half round down",
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();

    assert!(
        output.response.contains("needs you") && output.response.contains("finish_reason=Length"),
        "{}",
        output.response
    );
    assert_eq!(
        (
            output.prompt_tokens,
            output.completion_tokens,
            output.turns_executed
        ),
        (220, 69, 2),
        "the reply that was left out of the conversation is a model step with tokens: {}",
        output.response
    );
    let events = trace(&out);
    let sources: Vec<&str> = events
        .iter()
        .map(|event| event["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["user", "agent", "agent"]);
    assert_eq!(
        (
            &events[2]["message"],
            events[2].get("tool_calls"),
            &events[2]["usage"]
        ),
        (
            &json!(""),
            None,
            &json!({"prompt_tokens": 120, "completion_tokens": 64, "cost_usd": 0.0})
        )
    );
    assert!(
        events[2]["extra"]["unanswered"]
            .as_str()
            .unwrap()
            .contains("finish_reason=Length"),
        "{}",
        events[2]
    );
    assert_eq!(
        events.iter().map(tokens).sum::<u64>(),
        289,
        "the trace's tokens are the provider's"
    );
    assert_eq!(fs::read_to_string(dir.join(HALF_PATH)).unwrap(), HALF);
}

#[test]
fn a_recovered_turn_charges_the_reply_that_was_cut_off_once_between_the_steps_around_it() {
    let dir = header_project();
    let runtime = runtime();
    let out = dir.join("trace.jsonl");
    let turns = vec![
        counted(
            vec![MockStreamEvent::tool_call(
                "r1",
                "read",
                json!({"path": HALF_PATH}),
            )],
            (100, 5),
        ),
        cut_off((120, 64)),
        counted(
            recovered("half(7) == 3", HALF_BODY, "    return value / 2;"),
            (90, 30),
        ),
        counted(
            vec![MockStreamEvent::text("half now rounds down")],
            (140, 8),
        ),
    ];
    let run = scripted_run(&dir, recovering(&dir), turns);

    let output = run_on_kernel(
        run,
        "session-r",
        "make half round down",
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();

    assert!(
        output.response.contains("half now rounds down"),
        "{}",
        output.response
    );
    assert_eq!(
        (
            output.prompt_tokens,
            output.completion_tokens,
            output.turns_executed
        ),
        (450, 107, 4),
        "{}",
        output.response
    );
    assert_eq!(output.touched_files, vec![HALF_PATH.to_string()]);
    let events = trace(&out);
    let shape: Vec<(&str, u64, bool)> = events
        .iter()
        .map(|event| {
            (
                event["source"].as_str().unwrap(),
                tokens(event),
                event["extra"].get("unanswered").is_some(),
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            ("user", 0, false),
            ("agent", 105, false),
            ("agent", 184, true),
            ("agent", 120, false),
            ("agent", 148, false)
        ]
    );
    assert_eq!(events[3]["tool_calls"][0]["name"], "edit_file");
    assert!(
        events[3]["observations"][0]["content"]
            .as_str()
            .unwrap()
            .contains("[HEADER_CHECK]"),
        "the header check needs a C++ compiler: {}",
        events[3]
    );
    assert_eq!(
        events.iter().map(tokens).sum::<u64>(),
        output.prompt_tokens + output.completion_tokens
    );
}

#[test]
fn a_run_nobody_sits_at_answers_its_prompt_and_writes_the_trace() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let out = dir.join("trace.jsonl");
    let run = kernel_run(
        &dir,
        &runtime,
        Arc::new(ScriptedDriver::new(task(["read", "shell", "edit"]))),
    );

    let output = run_on_kernel(
        run,
        "session-1",
        "make pick add one",
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();

    assert!(
        output.response.contains("pick now adds one"),
        "{}",
        output.response
    );
    assert_eq!(
        (
            output.engine.as_str(),
            output.turns_executed,
            output.guardrail_interventions
        ),
        (KERNEL_ENGINE, 4, 1)
    );
    assert_eq!(
        (
            output.prompt_tokens,
            output.completion_tokens,
            output.context_tokens,
            output.tokens_estimated
        ),
        (520, 26, 168, false)
    );
    assert_eq!(output.touched_files, vec!["Source/Engine.cpp".to_string()]);
    assert!(
        fs::read_to_string(dir.join("Source/Engine.cpp"))
            .unwrap()
            .contains("return a + 1;")
    );

    let events = trace(&out);
    let sources: Vec<&str> = events
        .iter()
        .map(|event| event["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["user", "agent", "agent", "agent", "agent"]);
    assert_eq!(events[0]["message"], "make pick add one");
    assert_eq!(
        events[0]["extra"]["turn_policy"]["permission_mode"],
        json!(output.policy.permission_mode)
    );
    assert_eq!(events[0]["extra"]["project_dir"], dir.display().to_string());
    assert_eq!(
        (
            &events[1]["message"],
            &events[1]["tool_calls"][0]["name"],
            &events[1]["observations"][0]["call_id"]
        ),
        (&json!("Reading."), &json!("read_file"), &json!("c1"))
    );
    assert!(
        events[1]["observations"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Engine::pick"),
        "{}",
        events[1]
    );
    assert!(
        events[2]["observations"][0]["content"]
            .as_str()
            .unwrap()
            .contains("BLOCKED [shell_write_into_guarded_folder]"),
        "{}",
        events[2]
    );
    assert_eq!(
        events[3]["usage"],
        json!({"prompt_tokens": 140, "completion_tokens": 7, "cost_usd": 0.0})
    );
    assert_eq!(
        (&events[4]["message"], events[4].get("tool_calls")),
        (&json!("pick now adds one"), None)
    );
}

/// One trace event as the comparison reads it: its source, its tool names, how many results, its keys, its tokens.
type EventShape = (String, Vec<String>, usize, Vec<String>, Value);

fn shape(events: &[Value]) -> Vec<EventShape> {
    let count =
        |event: &Value, key: &str| event.get(key).and_then(Value::as_array).map_or(0, Vec::len);
    let names = |event: &Value| {
        event
            .get("tool_calls")
            .and_then(Value::as_array)
            .map_or(Vec::new(), |calls| {
                calls
                    .iter()
                    .map(|call| call["name"].as_str().unwrap().to_string())
                    .collect()
            })
    };
    let keys = |event: &Value| {
        event
            .as_object()
            .unwrap()
            .keys()
            .filter(|key| *key != "extra")
            .cloned()
            .collect()
    };
    events
        .iter()
        .map(|event| {
            (
                event["source"].as_str().unwrap().to_string(),
                names(event),
                count(event, "observations"),
                keys(event),
                event.get("usage").cloned().unwrap_or(Value::Null),
            )
        })
        .collect()
}

/// The shapes of the events of a task of three tool steps and an answer, as the evaluation suite reads them.
fn task_shape() -> Vec<EventShape> {
    let usage = |prompt: u64, completion: u64| json!({"prompt_tokens": prompt, "completion_tokens": completion, "cost_usd": 0.0});
    let keys = |names: &[&str]| {
        names
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
    };
    let step = |tool: &str, tokens: Value| {
        (
            "agent".to_string(),
            vec![tool.to_string()],
            1,
            keys(&[
                "session_id",
                "source",
                "message",
                "tool_calls",
                "observations",
                "usage",
            ]),
            tokens,
        )
    };
    vec![
        (
            "user".to_string(),
            Vec::new(),
            0,
            keys(&["session_id", "source", "message"]),
            Value::Null,
        ),
        step("read_file", usage(100, 5)),
        step("run_shell", usage(120, 6)),
        step("edit_file", usage(140, 7)),
        (
            "agent".to_string(),
            Vec::new(),
            0,
            keys(&["session_id", "source", "message", "usage"]),
            usage(160, 8),
        ),
    ]
}

#[test]
fn the_trace_of_a_task_has_the_events_keys_and_tool_names_the_evaluation_suite_reads() {
    let runtime = runtime();
    let dir = cxx_project(ENGINE);
    let out = dir.join("trace.jsonl");
    let run = kernel_run(
        &dir,
        &runtime,
        Arc::new(ScriptedDriver::new(task(["read", "shell", "edit"]))),
    );
    let output = run_on_kernel(
        run,
        "session-k",
        "make pick add one",
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();

    assert_eq!(shape(&trace(&out)), task_shape());
    assert_eq!(
        (
            output.turns_executed,
            output.guardrail_interventions,
            output.prompt_tokens,
            output.completion_tokens
        ),
        (4, 1, 520, 26)
    );
    assert_eq!(
        (output.touched_files, output.response.as_str()),
        (vec!["Source/Engine.cpp".to_string()], "pick now adds one")
    );
    assert_eq!(
        fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(),
        "int Engine::pick(int a) {\n    return a + 1;\n}\n"
    );
}

fn held(event: &Value) -> (bool, bool) {
    let gate = &event["extra"]["stop_gate"];
    (
        gate["held"] == json!(true),
        gate["findings"].to_string().contains("Missing.cpp"),
    )
}

#[cfg(target_os = "linux")]
#[test]
fn bounded_worker_shell_returns_control_after_timeout_or_excess_output() {
    const TEST: &str = "bounded_worker_shell_returns_control_after_timeout_or_excess_output";
    if std::env::var_os("CODEBOX_SHELL_TEST").is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST])
            .env("CODEBOX_SHELL_TEST", "1")
            .env("CODEBOX_EVAL_SHELL_SECONDS", "2")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }

    let dir = header_project();
    let runtime = runtime();
    let out = dir.join("trace.jsonl");
    let replies = vec![
        step(
            "",
            Some(("a", "shell", json!({"command":"sleep 4","timeout_secs":30}))),
            (10, 2),
        ),
        step(
            "",
            Some(("b", "shell", json!({"command":"sleep 4","timeout_secs":1}))),
            (10, 2),
        ),
        step(
            "",
            Some((
                "c",
                "shell",
                json!({"command":"yes test | head -c 131072","timeout_secs":30}),
            )),
            (10, 2),
        ),
        step(
            "",
            Some(("d", "shell", json!({"command":"echo intact >&2; exit 7"}))),
            (10, 2),
        ),
        step(
            "",
            Some(("e", "shell", json!({"command":"sleep 4"}))),
            (10, 2),
        ),
        step(
            "",
            Some(("f", "shell", json!({"command":"printf '%s' 'ok $1'"}))),
            (10, 2),
        ),
        step(
            "The last command succeeded. The previous commands failed.",
            None,
            (10, 2),
        ),
    ];
    let run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(replies)));
    run_on_kernel(
        run,
        "shell",
        "Run the checks.",
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();
    let events = trace(&out);
    let observed = |i: usize| events[i]["observations"][0]["content"].as_str().unwrap();
    assert!(
        observed(1).contains("timed out after 2s"),
        "{}",
        observed(1)
    );
    assert!(
        observed(2).contains("timed out after 1s"),
        "{}",
        observed(2)
    );
    assert!(
        observed(1).contains("at most 2s") && !observed(1).contains("give a larger"),
        "{}",
        observed(1)
    );
    assert!(
        observed(3).contains("shell output exceeded") && observed(3).contains("exit code 125"),
        "{}",
        observed(3)
    );
    assert!(
        observed(4).contains("intact") && observed(4).contains("exit code 7"),
        "{}",
        observed(4)
    );
    assert!(
        observed(5).contains("timed out after 2s"),
        "{}",
        observed(5)
    );
    assert!(
        observed(6).contains("ok $1") && observed(6).contains("exit code 0"),
        "{}",
        observed(6)
    );
    let charged = events.iter().skip(1).map(tokens).sum::<u64>();
    assert_eq!(charged, 84);
}

#[test]
fn final_answer_keeps_findings_without_another_request() {
    const TEST: &str = "final_answer_keeps_findings_without_another_request";
    if std::env::var_os("CODEBOX_FINAL_ANSWER_TEST").is_none() {
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST])
            .env("CODEBOX_FINAL_ANSWER_TEST", "1")
            .env("CODEBOX_CONTEXT_WINDOW", "16384")
            .env("CODEBOX_MAX_OUTPUT_TOKENS", "1024")
            .env("CODEBOX_EPISODE_TOKENS", "32768")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }

    let runtime = runtime();
    for spent in [0, 1] {
        let dir = cxx_project(ENGINE);
        let replies = vec![
            step("pick is in Source/Missing.cpp:3", None, (50, 4)),
            step("pick is in Source/Engine.cpp:1", None, (60, 5)),
        ];
        let mut run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(replies)));
        run.config.provider.provider = "openai".into();
        run.config.provider.model = "coder".into();

        let turn = SessionTurn {
            spent,
            earlier: Vec::new(),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let result = run_session_turn(
            run,
            "budget",
            "where is pick?",
            None,
            runtime.handle().clone(),
            turn,
        )
        .unwrap();
        let output = result.output;

        if spent == 0 {
            assert!(
                output.stop_findings.is_empty() && output.response.contains("Source/Engine.cpp:1"),
                "{}",
                output.response
            );
            assert_eq!(output.prompt_tokens + output.completion_tokens, 119);
        } else {
            assert!(
                output
                    .stop_findings
                    .join(" ")
                    .contains("Source/Missing.cpp"),
                "{}",
                output.response
            );
            assert_eq!(output.prompt_tokens + output.completion_tokens, 54);
        }
    }
}

#[test]
fn an_ending_sent_back_is_recorded_on_the_step_it_held() {
    let runtime = runtime();
    let dir = cxx_project(ENGINE);
    let out = dir.join("trace.jsonl");
    let replies = vec![
        step("pick is in Source/Missing.cpp:3", None, (50, 4)),
        step("pick is in Source/Engine.cpp:1", None, (60, 5)),
    ];
    let run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(replies)));
    let output = run_on_kernel(
        run,
        "session-k",
        "where is pick?",
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();

    let events = trace(&out);
    let sources: Vec<&str> = events
        .iter()
        .map(|event| event["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, ["user", "agent", "agent"]);
    assert_eq!(
        (&events[1]["usage"], &events[2]["usage"]),
        (
            &json!({"prompt_tokens": 50, "completion_tokens": 4, "cost_usd": 0.0}),
            &json!({"prompt_tokens": 60, "completion_tokens": 5, "cost_usd": 0.0})
        )
    );
    assert_eq!(
        (held(&events[1]), held(&events[2])),
        ((true, true), (false, false)),
        "{}",
        events[1]
    );
    assert!(
        output.response.contains("Source/Engine.cpp:1") && output.turns_executed == 2,
        "{}",
        output.response
    );
}

#[test]
fn what_the_flow_reports_for_the_person_follows_the_answer() {
    let runtime = runtime();
    let dir = cxx_project(ENGINE);
    let ran = vec![
        step(
            "",
            Some(("t1", "run_tree", json!({"tree_id": "helper", "state": {}}))),
            (40, 3),
        ),
        step("done", None, (50, 4)),
    ];
    let mut run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(ran)));
    run.flow = Some(handing_flow(&dir));
    let output =
        run_on_kernel(run, "session-f", "fix pick", None, runtime.handle().clone()).unwrap();
    assert_eq!(output.response, "done\n\n[codebox] helper ran");

    let skipped = vec![step("done", None, (40, 3)), step("done", None, (50, 4))];
    let mut run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(skipped)));
    run.flow = Some(handing_flow(&dir));
    let output =
        run_on_kernel(run, "session-g", "fix pick", None, runtime.handle().clone()).unwrap();
    assert!(
        output
            .response
            .contains("Tree helper was handed to the agent (before you finish) and was not run"),
        "{}",
        output.response
    );
    assert_eq!(
        output.turns_executed, 2,
        "a turn that ends without the tree it was handed is sent back once, then stopped with the reason"
    );
}

#[test]
fn a_model_that_reports_no_tokens_has_them_estimated_and_marked_so() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let run = kernel_run(
        &dir,
        &runtime,
        Arc::new(ScriptedDriver::new(vec![step(
            "pick is in Source/Engine.cpp:1",
            None,
            (0, 0),
        )])),
    );

    let output = run_on_kernel(
        run,
        "session-3",
        "where is pick?",
        None,
        runtime.handle().clone(),
    )
    .unwrap();

    assert_eq!(
        (
            output.prompt_tokens,
            output.completion_tokens,
            output.context_tokens,
            output.tokens_estimated
        ),
        (4, 8, 12, true),
        "{}",
        output.response
    );
}

struct Unreachable;

#[async_trait]
impl ModelTurnDriver for Unreachable {
    async fn next_turn(
        &self,
        _: &str,
        _: &[Message],
        _: &[ToolDefinition],
    ) -> anyhow::Result<ModelTurnResponse> {
        Err(anyhow::anyhow!("the model cannot be reached"))
    }
}

/// A command line's step with no text and no call after the tool results (claude-cli, 2026-12-12 and 2026-12-13)
/// is sent back once as an empty reply is, and the reply after it is the answer.
#[test]
fn a_driver_step_with_nothing_in_it_after_tool_results_is_sent_back() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let driver = Arc::new(ScriptedDriver::new(vec![
        step(
            "Reading.",
            Some(("c1", "read", json!({"path": "Source/Engine.cpp"}))),
            (100, 5),
        ),
        step("", None, (120, 0)),
        step("Engine.cpp defines pick.", None, (130, 6)),
    ]));
    let output = run_on_kernel(
        kernel_run(&dir, &runtime, driver),
        "session-empty",
        "what does Engine.cpp define?",
        None,
        runtime.handle().clone(),
    )
    .unwrap();

    assert!(
        output.response.contains("Engine.cpp defines pick."),
        "{}",
        output.response
    );
    assert_eq!(output.turns_executed, 3);
}

#[test]
fn a_run_whose_model_fails_answers_that_it_needs_the_user_and_why() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let run = kernel_run(&dir, &runtime, Arc::new(Unreachable));

    let output = run_on_kernel(
        run,
        "session-2",
        "make pick add one",
        None,
        runtime.handle().clone(),
    )
    .unwrap();

    assert!(
        output.response.contains("needs you")
            && output.response.contains("the model cannot be reached"),
        "{}",
        output.response
    );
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
        let replies = replies
            .iter()
            .map(|text| step(text, None, (10, 2)))
            .collect();
        Self {
            asked: std::sync::Mutex::new(Vec::new()),
            replies: std::sync::Mutex::new(replies),
            wait,
        }
    }
}

#[async_trait]
impl ModelTurnDriver for Remembering {
    async fn next_turn(
        &self,
        _: &str,
        messages: &[Message],
        _: &[ToolDefinition],
    ) -> anyhow::Result<ModelTurnResponse> {
        self.asked.lock().unwrap().push(messages.to_vec());
        tokio::time::sleep(self.wait).await;
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| anyhow::anyhow!("the driver has no reply left"))
    }
}

fn said(messages: &[Message]) -> String {
    serde_json::to_string(messages).unwrap()
}

#[test]
fn a_session_turn_starts_from_the_conversation_so_far_and_gives_back_the_one_it_ends_with() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let driver = Arc::new(Remembering::new(
        &["Noted, Ada.", "Your name is Ada."],
        std::time::Duration::ZERO,
    ));
    let fresh = || SessionTurn {
        earlier: Vec::new(),
        spent: 0,
        stop: Arc::new(AtomicBool::new(false)),
    };

    let first = kernel_run(&dir, &runtime, driver.clone());
    let after_first = run_session_turn(
        first,
        "session-3",
        "my name is Ada",
        None,
        runtime.handle().clone(),
        fresh(),
    )
    .unwrap()
    .conversation;
    assert!(
        said(&after_first).contains("my name is Ada") && said(&after_first).contains("Noted, Ada."),
        "{}",
        said(&after_first)
    );

    let out = dir.join("second.jsonl");
    let second = kernel_run(&dir, &runtime, driver.clone());
    let turn = SessionTurn {
        earlier: after_first.clone(),
        ..fresh()
    };
    let ended = run_session_turn(
        second,
        "session-3",
        "what is my name?",
        Some(out.clone()),
        runtime.handle().clone(),
        turn,
    )
    .unwrap();
    let (output, after_second) = (ended.output, ended.conversation);

    assert!(
        output.response.contains("Your name is Ada."),
        "{}",
        output.response
    );
    let asked = driver.asked.lock().unwrap();
    assert!(
        said(&asked[1]).contains("my name is Ada") && said(&asked[1]).contains("what is my name?"),
        "{}",
        said(&asked[1])
    );
    assert_eq!(&after_second[..after_first.len()], &after_first[..]);
    assert!(
        said(&after_second[after_first.len()..]).contains("Your name is Ada."),
        "{}",
        said(&after_second)
    );
    let events = trace(&out);
    let sources: Vec<&str> = events
        .iter()
        .map(|event| event["source"].as_str().unwrap())
        .collect();
    assert_eq!(
        (sources, &events[0]["message"]),
        (vec!["user", "agent"], &json!("what is my name?"))
    );
}

#[test]
fn a_session_turn_whose_stop_is_raised_ends_without_waiting_for_the_model() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let run = kernel_run(
        &dir,
        &runtime,
        Arc::new(Remembering::new(
            &["too late"],
            std::time::Duration::from_secs(60),
        )),
    );
    let stop = Arc::new(AtomicBool::new(false));
    let raise = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        raise.store(true, std::sync::atomic::Ordering::SeqCst);
    });

    let started = std::time::Instant::now();
    let ended = run_session_turn(
        run,
        "session-4",
        "make pick add one",
        None,
        runtime.handle().clone(),
        SessionTurn {
            earlier: Vec::new(),
            spent: 0,
            stop,
        },
    );

    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "the run waited {:?}",
        started.elapsed()
    );
    assert!(ended.is_err_and(|why| why.to_string().contains("stopped")));
}

#[test]
fn a_run_returns_the_directory_the_agent_moved_to_so_the_session_starts_its_next_prompt_there() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let moves = vec![
        step(
            "Moving.",
            Some(("m1", "change_directory", json!({"path": "Source"}))),
            (10, 2),
        ),
        step("Now in Source.", None, (12, 2)),
    ];
    let run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(moves)));

    let output = run_on_kernel(
        run,
        "session-5",
        "work in Source",
        None,
        runtime.handle().clone(),
    )
    .unwrap();

    assert_eq!(
        fs::canonicalize(&output.project_dir).unwrap(),
        fs::canonicalize(dir.join("Source")).unwrap(),
        "{}",
        output.response
    );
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
    // The recorder may first append between the two lists. Give both the same directory.
    fs::File::create_new(&out).unwrap();
    let steps = vec![
        step("", Some(("a", "list", json!({}))), (1, 1)),
        step("", Some(("b", "list", json!({}))), (1, 1)),
        step(
            "",
            Some((
                "c",
                "write",
                json!({"path":"Added.h", "content":"#pragma once\n"}),
            )),
            (1, 1),
        ),
        step("", Some(("d", "list", json!({}))), (1, 1)),
        step(
            "",
            Some(("e", "list", json!({"glob":"**/Engine.cpp"}))),
            (1, 1),
        ),
        step("", Some(("f", "list", json!({"depth":3}))), (1, 1)),
        step("Done", None, (1, 1)),
    ];
    let mut run = kernel_run(&dir, &runtime, Arc::new(ScriptedDriver::new(steps)));
    assert!(!run.config.turn_profile_override.source_first);
    run.config.turn_profile_override =
        codebox_rig_adapter::TurnProfileOverride::from_toml_str("source_first = true").unwrap();
    run_on_kernel(
        run,
        "listing",
        "add Added.h",
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();
    let events = trace(&out);
    let obs = |i: usize| events[i]["observations"][0]["content"].as_str().unwrap();
    assert!(obs(1).starts_with("Source/\n"), "{}", obs(1));
    assert!(obs(1).contains("omitted") && !obs(1).contains("unit-"));
    assert!(obs(2).contains("Same listing"), "{}", obs(2));
    assert!(obs(4).contains("Added.h"), "{} {}", obs(3), obs(4));
    assert!(obs(5).contains("Source/Engine.cpp"));
    assert!(obs(6).contains("Dependencies/lib/unit-89.cpp"));
}

#[test]
fn local_context_restarts_keep_work_and_charge_each_cutoff_once() {
    let dir = header_project();
    let runtime = runtime();
    let out = dir.join("trace.jsonl");
    let turns = vec![
        call("read1", "read", json!({"path": HALF_PATH})),
        call("read2", "read", json!({"path": "Source/Engine.cpp"})),
        cut_off((120, 64)),
        edit(
            "edit1",
            "Source/Engine.cpp",
            "    return a;",
            "    return a + 1;",
        ),
        cut_off((130, 67)),
        cut_off((131, 68)),
        say("updated Engine"),
    ];
    let (model, models) = scripted(turns);
    let mut config = HarnessConfig::for_project(&dir);
    config.provider.provider = "openai".into();
    config.provider.model = "coder".into();
    let run = KernelRun {
        config,
        policy: write_policy(&dir),
        flow: None,
        response: None,
        models,
        choice: SCRIPTED.to_string(),
        session_id: None,
    };
    let output = run_on_kernel(
        run,
        "session-restart",
        "add one without changing the API",
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();
    assert!(
        output.response.contains("updated Engine"),
        "{}",
        output.response
    );
    assert_eq!(output.turns_executed, 7);
    let requests = model.requests();
    assert_eq!(requests.len(), 7);
    for (i, number) in [(3, 1), (4, 1), (5, 2), (6, 3)] {
        let sent = serde_json::to_string(&requests[i].chat_history).unwrap();
        assert!(
            sent.contains("add one without changing the API") && sent.contains(HALF_PATH),
            "{sent}"
        );
        assert!(
            sent.contains(&format!("[CONTEXT_RESTART {number}]")),
            "{sent}"
        );
        assert_eq!(sent.matches("[CONTEXT_RESTART ").count(), 1, "{sent}");
        assert!(!sent.contains("read1") && !sent.contains("read2"), "{sent}");
        assert!(requests[i].tools.len() > 1);
        if i >= 5 {
            assert!(
                sent.contains("changed_project_files") && sent.contains("return a + 1;"),
                "{sent}"
            );
        }
    }
    assert!(
        fs::read_to_string(dir.join("Source/Engine.cpp"))
            .unwrap()
            .contains("return a + 1;")
    );
    let events = trace(&out);
    assert_eq!(
        events
            .iter()
            .filter(|e| e["extra"]["context_restart"] == true)
            .count(),
        3,
        "{events:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| e["extra"]["unanswered"].is_string())
            .count(),
        3
    );
    assert_eq!(events.iter().filter(|e| e["source"] == "user").count(), 1);
    assert_eq!(
        events.iter().map(tokens).sum::<u64>(),
        output.prompt_tokens + output.completion_tokens
    );
}
