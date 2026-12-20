//! The boundary cases of a header a turn edited, end to end with a scripted model and Rig's own `read` and
//! `edit` tools on a scratch C++ project: on a turn whose policy names `boundary_cases`, the first edit of a
//! header waits while the model is asked once, in a call of its own, for cases, from the user's request and
//! the header's declarations and not its bodies; the cases are compiled and run against the header as the
//! edit left it; the ones that do not hold are on the edit's result with what the call returned; a later
//! edit of the header runs the same cases again without asking; the derivation's reply never enters the
//! conversation; and its tokens are one event of the trace. The cases compile and run with the machine's
//! C++ compiler.

mod kernel_support;

use codebox_rig_adapter::kernel_run::run_on_kernel;
use codebox_rig_adapter::kernel_verification::{CASES_MARK, DERIVATION_PURPOSE, MAX_CORRECTIONS};
use codebox_runtime::GUARD_BOUNDARY_CASES;
use kernel_support::*;

const REQUEST: &str = "make half round toward zero";
const SHIFTED: &str = "    return value >> 1;";
const DIVIDED: &str = "    return value / 2;";
const CASES: &str = "Case: half(7) => 3\nCase: half(-7) => -3\nCase: half(0) => 0";

/// The write policy with the boundary cases on and without the two checks that warn against `inline` in a
/// header, so a script ends where the cases end.
fn verifying(dir: &Path) -> TurnPolicyBridge {
    switched(
        dir,
        &[GUARD_BOUNDARY_CASES],
        &[GUARD_POST_EDIT_CHECKS, GUARD_STOP_GATES],
    )
}

fn read_half() -> Vec<MockStreamEvent> {
    call("r1", "read", json!({"path": HALF_PATH}))
}

/// The messages request `index` carried, as text.
fn sent(kernel: &Kernel, index: usize) -> String {
    serde_json::to_string(&kernel.model.requests()[index].chat_history).unwrap()
}

#[test]
fn the_first_edit_of_a_header_is_checked_against_cases_written_without_its_code_and_a_later_edit_against_the_same()
 {
    let dir = header_project();
    let script = vec![
        read_half(),
        edit("e1", HALF_PATH, HALF_BODY, SHIFTED),
        say(CASES),
        edit("e2", HALF_PATH, SHIFTED, DIVIDED),
        say("half now rounds toward zero."),
    ];
    let mut kernel = Kernel::new(&dir, verifying(&dir), None, script);
    kernel.turn(REQUEST);

    assert!(
        kernel.last_reply().contains("half now rounds toward zero."),
        "{}",
        kernel.last_reply()
    );
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 5),
        "one turn, and one derivation for its two edits"
    );
    assert!(
        fs::read_to_string(dir.join(HALF_PATH))
            .unwrap()
            .contains(DIVIDED)
    );

    let requests = kernel.model.requests();
    let asked = sent(&kernel, 2);
    assert!(
        asked.contains(REQUEST) && asked.contains("inline int half(int value);"),
        "the derivation is sent the request and the declarations: {asked}"
    );
    assert!(
        !asked.contains("value >> 1") && !asked.contains("\\\"r1\\\"") && !asked.contains("\"r1\""),
        "and neither the function's body nor the turn's conversation: {asked}"
    );
    assert_eq!(
        (
            requests[2].chat_history.len(),
            requests[2].tools.len(),
            requests[2].options.reasoning
        ),
        (1, 0, Some(Reasoning::Off))
    );
    assert!(
        !requests[3].tools.is_empty() && requests[3].options.reasoning == Some(Reasoning::Off),
        "the call that follows a case that does not hold keeps its tools and asks for no reasoning"
    );
    assert!(
        requests[1].options.reasoning.is_none() && requests[4].options.reasoning.is_none(),
        "the turn's other calls are as they were, the one after the cases all hold too"
    );

    let said = kernel.said();
    assert_eq!(
        said.matches(CASES_MARK).count(),
        2,
        "each edit of the header carries the report: {said}"
    );
    assert!(said.contains("2 of 3 cases hold. These 1 do not:") && said.contains("`half(-7)` returned `-4`. The case expects `-3`. Before this turn's edits the call returned the expected value: an edit of this turn broke it."), "these tests need a C++ compiler (`CXX`, or `c++` on the path): {said}");
    assert!(
        said.contains("All 3 cases hold."),
        "the corrected header holds for the same cases: {said}"
    );
    assert!(
        !said.contains("Case: half(7)"),
        "the derivation's reply is not part of the conversation: {said}"
    );
    let first = sent(&kernel, 3);
    assert!(
        first.contains("`half(-7)` returned `-4`"),
        "the model reads the counterexample before its next step: {first}"
    );
}

#[test]
fn only_the_first_calls_that_follow_failing_cases_ask_for_no_reasoning() {
    let dir = header_project();
    let lower = "    return (value - 1) / 2;";
    let script = vec![
        read_half(),
        edit("e1", HALF_PATH, HALF_BODY, SHIFTED),
        say(CASES),
        edit("e2", HALF_PATH, SHIFTED, lower),
        edit("e3", HALF_PATH, lower, "    return (value >> 1);"),
        edit("e4", HALF_PATH, "    return (value >> 1);", DIVIDED),
        say("half(-7) returns -3."),
    ];
    let mut kernel = Kernel::new(&dir, verifying(&dir), None, script);
    kernel.turn(REQUEST);
    let said = kernel.said();
    assert_eq!(
        said.matches("2 of 3 cases hold.").count(),
        3,
        "the first three edits leave half(-7) wrong: {said}"
    );
    assert!(
        said.contains("All 3 cases hold."),
        "the fourth edit divides: {said}"
    );
    assert!(said.contains("Before this turn's edits the call returned the expected value: an edit of this turn broke it."), "{said}");
    let reasoning: Vec<bool> = kernel
        .model
        .requests()
        .iter()
        .map(|request| request.options.reasoning == Some(Reasoning::Off))
        .collect();
    assert_eq!(MAX_CORRECTIONS, 2);
    assert_eq!(
        reasoning,
        [false, false, true, true, true, false, false],
        "the derivation and the first two calls that follow failing cases ask for no reasoning; the third such call and the call after the cases all hold are as any other"
    );
}

#[test]
fn a_reply_none_of_whose_cases_compiles_is_asked_for_once_more_with_the_compilers_error() {
    let dir = header_project();
    let unbuilt = "Case: half(7, 1) => 3\nCase: half() => 0";
    let script = vec![
        read_half(),
        edit("e1", HALF_PATH, HALF_BODY, SHIFTED),
        say(unbuilt),
        say(CASES),
        edit("e2", HALF_PATH, SHIFTED, DIVIDED),
        say("half now rounds toward zero."),
    ];
    let mut kernel = Kernel::new(&dir, verifying(&dir), None, script);
    kernel.turn(REQUEST);
    let said = kernel.said();
    assert!(
        said.contains("2 of 3 cases hold.") && said.contains("All 3 cases hold."),
        "the second reply's cases are the header's: {said}"
    );
    let again = sent(&kernel, 3);
    assert!(
        again.contains("Case: half(7, 1) => 3")
            && again.contains("None of its cases compiled. For the first one the compiler said:")
            && again.contains("make half round toward zero"),
        "{again}"
    );
    assert!(
        kernel.model.requests()[3].tools.is_empty() && !again.contains(SHIFTED.trim()),
        "the second derivation sees no tool and no body either"
    );
    assert_eq!(kernel.model.requests().len(), 6);

    let dir = header_project();
    let script = vec![
        read_half(),
        edit("e1", HALF_PATH, HALF_BODY, SHIFTED),
        say(unbuilt),
        say(unbuilt),
        edit("e2", HALF_PATH, SHIFTED, DIVIDED),
        say("half is changed."),
    ];
    let mut kernel = Kernel::new(&dir, verifying(&dir), None, script);
    kernel.turn(REQUEST);
    assert!(
        !kernel.said().contains(CASES_MARK),
        "cases that do not compile twice report nothing: {}",
        kernel.said()
    );
    assert_eq!(
        kernel.model.requests().len(),
        6,
        "and the header is not asked about a third time, on this edit or the next"
    );

    let broken = "    return value >> ;";
    let dir = header_project();
    let script = vec![
        read_half(),
        edit("e1", HALF_PATH, HALF_BODY, broken),
        say(CASES),
        say("half is changed."),
    ];
    let mut kernel = Kernel::new(&dir, verifying(&dir), None, script);
    kernel.turn(REQUEST);
    assert_eq!(
        kernel.model.requests().len(),
        4,
        "cases that do not compile because the edit left the header not compiling are the edit's fault, and no second reply is asked for"
    );

    let dir = header_project();
    let script = vec![
        read_half(),
        edit("e1", HALF_PATH, HALF_BODY, SHIFTED),
        say(CASES),
        edit("e2", HALF_PATH, SHIFTED, broken),
        edit("e3", HALF_PATH, broken, DIVIDED),
        say("half now rounds toward zero."),
    ];
    let mut kernel = Kernel::new(&dir, verifying(&dir), None, script);
    kernel.turn(REQUEST);
    assert_eq!(
        kernel.model.requests().len(),
        6,
        "nor when a later edit of the turn breaks the header"
    );
    assert!(
        kernel.said().contains("All 3 cases hold."),
        "and the header keeps the cases it had: {}",
        kernel.said()
    );
}

#[test]
fn a_turn_whose_policy_does_not_name_the_cases_is_asked_for_none() {
    let dir = header_project();
    let script = vec![
        read_half(),
        edit("e1", HALF_PATH, HALF_BODY, SHIFTED),
        say("half is changed."),
    ];
    let mut kernel = Kernel::new(
        &dir,
        switched(&dir, &[], &[GUARD_POST_EDIT_CHECKS, GUARD_STOP_GATES]),
        None,
        script,
    );
    kernel.turn(REQUEST);
    assert_eq!(
        kernel.model.request_count(),
        3,
        "no default profile names the cases"
    );
    assert!(!kernel.said().contains(CASES_MARK), "{}", kernel.said());
}

#[test]
fn a_derivation_that_states_no_case_reports_nothing_and_is_not_asked_again() {
    let dir = header_project();
    let script = vec![
        read_half(),
        edit("e1", HALF_PATH, HALF_BODY, SHIFTED),
        say("I cannot tell what half must return."),
        edit("e2", HALF_PATH, SHIFTED, DIVIDED),
        say("half is changed."),
    ];
    let mut kernel = Kernel::new(&dir, verifying(&dir), None, script);
    kernel.turn(REQUEST);
    assert_eq!(
        kernel.model.request_count(),
        5,
        "the second edit of the header asks for no second derivation"
    );
    assert!(!kernel.said().contains(CASES_MARK), "{}", kernel.said());
    assert!(
        kernel.last_reply().contains("half is changed."),
        "{}",
        kernel.last_reply()
    );
}

#[test]
fn an_edit_that_changes_no_header_or_does_not_apply_is_not_checked() {
    let dir = header_project();
    let source = vec![
        call("r1", "read", json!({"path": "Source/Engine.cpp"})),
        edit(
            "e1",
            "Source/Engine.cpp",
            "    return a;",
            "    return a + 1;",
        ),
        say("pick adds one."),
    ];
    let mut other = Kernel::new(&dir, verifying(&dir), None, source);
    other.turn("make pick add one");
    assert_eq!(
        other.model.request_count(),
        3,
        "a source file is not a header: {}",
        other.said()
    );

    let stale = vec![
        read_half(),
        edit("e1", HALF_PATH, "    return (value + 2) / 2;", SHIFTED),
        say("The edit did not apply."),
    ];
    let mut unchanged = Kernel::new(&dir, verifying(&dir), None, stale);
    unchanged.turn(REQUEST);
    assert_eq!(
        unchanged.model.request_count(),
        3,
        "an edit that changed nothing is not checked: {}",
        unchanged.said()
    );
    assert_eq!(fs::read_to_string(dir.join(HALF_PATH)).unwrap(), HALF);
}

#[test]
fn the_derivation_is_one_event_of_the_trace_with_its_tokens_and_its_reply() {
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
        counted(
            vec![MockStreamEvent::tool_call(
                "e1",
                "edit",
                json!({"path": HALF_PATH, "edits": [{"old_text": HALF_BODY, "new_text": DIVIDED}]}),
            )],
            (120, 30),
        ),
        counted(vec![MockStreamEvent::text(CASES)], (300, 40)),
        counted(
            vec![MockStreamEvent::text("half now rounds toward zero")],
            (160, 8),
        ),
    ];
    let (_, models) = scripted(turns);
    let run = KernelRun {
        config: HarnessConfig::for_project(&dir),
        policy: verifying(&dir),
        flow: None,
        response: None,
        models,
        choice: SCRIPTED.to_string(),
        session_id: None,
    };

    let output = run_on_kernel(
        run,
        "session-v",
        REQUEST,
        Some(out.clone()),
        runtime.handle().clone(),
    )
    .unwrap();

    assert!(
        output.response.contains("half now rounds toward zero"),
        "{}",
        output.response
    );
    assert_eq!(
        (
            output.prompt_tokens,
            output.completion_tokens,
            output.turns_executed
        ),
        (680, 83, 4),
        "the derivation is a model step with tokens: {}",
        output.response
    );
    let events: Vec<Value> = fs::read_to_string(&out)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let tokens = |event: &Value| {
        event["usage"]["prompt_tokens"].as_u64().unwrap_or(0)
            + event["usage"]["completion_tokens"].as_u64().unwrap_or(0)
    };
    let derivations: Vec<&Value> = events
        .iter()
        .filter(|event| event["extra"]["side_call"] == DERIVATION_PURPOSE)
        .collect();
    assert_eq!(derivations.len(), 1, "{events:?}");
    assert_eq!(
        (
            derivations[0]["source"].as_str(),
            derivations[0]["message"].as_str(),
            tokens(derivations[0])
        ),
        (Some("agent"), Some(CASES), 340)
    );
    assert_eq!(
        events.iter().map(tokens).sum::<u64>(),
        output.prompt_tokens + output.completion_tokens,
        "the trace's tokens are the provider's"
    );
    let edited = events
        .iter()
        .find(|event| event["tool_calls"][0]["name"] == "edit_file")
        .expect("the edit's step");
    assert!(
        edited["observations"][0]["content"]
            .as_str()
            .unwrap()
            .contains("All 3 cases hold."),
        "these tests need a C++ compiler: {edited}"
    );
}
