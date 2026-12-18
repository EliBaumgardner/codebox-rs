//! The recovery of a turn whose model reply was cut off at the output limit with nothing in it, end to end with
//! a scripted model and Rig's own `read` and `edit` tools on a scratch C++ project: the turn is carried on once,
//! to one `edit` call on the one file it read, only when its policy names the recovery, it may write and it
//! changed no file; the recovery call is sent the request, the read and the recovery's message, and is offered
//! `edit` alone; an edit written against text the file does not have changes nothing; and the boundary check
//! the reply states is compiled and run against the header and reported on the edit's result, once. The
//! boundary check's tests compile and run with the machine's C++ compiler.

mod kernel_support;

use codebox_rig_adapter::kernel_recovery::{BOUNDARY_LINE, HEADER_CHECK_MARK, RECOVERY_MARK};
use kernel_support::*;

const ROUND_DOWN: &str = "    return value / 2;";

fn read_half() -> Vec<MockStreamEvent> {
    call("r1", "read", json!({"path": HALF_PATH}))
}

/// The whole reply a recovery asks for, ended as the scripted model ends a reply.
fn recovered_reply(boundary: &str, old: &str, new: &str) -> Vec<MockStreamEvent> {
    let mut reply = recovered(boundary, old, new);
    reply.push(MockStreamEvent::final_response_with_default_usage());
    reply
}

fn failed(kernel: &Kernel) -> bool {
    matches!(kernel.app.world().resource::<Ended>().0.last(), Some(TurnOutcome::Failed(why)) if why.contains("finish_reason=Length"))
}

/// The messages request `index` carried that are not the system prompt, as text.
fn sent(kernel: &Kernel, index: usize) -> String {
    let request = kernel
        .model
        .requests()
        .into_iter()
        .nth(index)
        .unwrap_or_else(|| panic!("the model was asked {} times", index + 1));
    let messages: Vec<_> = request
        .chat_history
        .iter()
        .filter(|message| {
            !matches!(
                message.as_ref(),
                rig_core::completion::Message::System { .. }
            )
        })
        .cloned()
        .collect();
    serde_json::to_string(&messages).unwrap()
}

fn offered(kernel: &Kernel, index: usize) -> Vec<String> {
    kernel.model.requests()[index]
        .tools
        .iter()
        .map(|tool| tool.name.as_str().to_string())
        .collect()
}

#[test]
fn a_turn_cut_off_before_any_edit_is_carried_on_once_to_one_edit_of_the_file_it_read() {
    let dir = header_project();
    let script = vec![
        call("l1", "list", json!({})),
        read_half(),
        cut_off((120, 64)),
        recovered_reply("half(7) == 3", HALF_BODY, ROUND_DOWN),
        say("half now rounds down."),
    ];
    let mut kernel = Kernel::new(&dir, recovering(&dir), None, script);
    kernel.turn("make half round down");

    assert!(
        kernel.last_reply().contains("half now rounds down."),
        "{}",
        kernel.last_reply()
    );
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 5),
        "one turn, carried on after the reply that was cut off"
    );
    assert!(
        fs::read_to_string(dir.join(HALF_PATH))
            .unwrap()
            .contains(ROUND_DOWN)
    );

    let asked = sent(&kernel, 3);
    assert!(
        asked.contains(RECOVERY_MARK)
            && asked.contains("make half round down")
            && asked.contains(BOUNDARY_LINE),
        "{asked}"
    );
    assert!(
        asked.contains("inline int half(int value)"),
        "the read of the file goes with the request: {asked}"
    );
    assert!(
        !asked.contains("\"l1\""),
        "what the turn did besides reading the file is left out of the recovery call: {asked}"
    );
    assert_eq!(
        offered(&kernel, 3),
        vec!["edit".to_string()],
        "the recovery call is offered the edit tool alone"
    );
    assert!(
        offered(&kernel, 4).len() > 1 && sent(&kernel, 4).contains("\"l1\""),
        "the call after it is whole again"
    );

    let said = kernel.said();
    assert!(
        said.contains(HEADER_CHECK_MARK)
            && said.contains("syntax: passed")
            && said.contains("linkage: passed"),
        "the header check needs a C++ compiler (`CXX`, or `c++` on the path): {said}"
    );
    assert!(said.contains("behavior: passed"), "{said}");
}

#[test]
fn the_recovery_call_asks_for_no_reasoning() {
    let dir = header_project();
    let mut kernel = Kernel::new(
        &dir,
        recovering(&dir),
        None,
        vec![
            read_half(),
            cut_off((120, 64)),
            recovered_reply("half(7) == 3", HALF_BODY, ROUND_DOWN),
            say("done"),
        ],
    );
    kernel.turn("make half round down");
    let requests = kernel.model.requests();
    assert_eq!(
        (
            requests[1].options.reasoning,
            requests[2].options.reasoning,
            requests[3].options.reasoning
        ),
        (None, Some(Reasoning::Off), None)
    );
}

#[test]
fn a_turn_is_recovered_only_when_its_policy_names_it_and_it_may_write_read_one_file_and_changed_none()
 {
    let cut = || vec![read_half(), cut_off((120, 64)), say("unused")];

    let dir = header_project();
    let mut unnamed = Kernel::new(
        &dir,
        switched(&dir, &[], &[GUARD_POST_EDIT_CHECKS, GUARD_STOP_GATES]),
        None,
        cut(),
    );
    unnamed.turn("make half round down");
    assert!(
        failed(&unnamed) && unnamed.model.request_count() == 2,
        "no default profile names the recovery: {}",
        unnamed.said()
    );

    let mut reading = TurnProfile::for_mode(PermissionMode::ReadOnly, "cxx");
    reading
        .active_guardrails
        .push(GUARD_CUT_OFF_RECOVERY.to_string());
    let mut read_only = Kernel::new(
        &dir,
        TurnPolicyBridge::from_profile_for_project(reading, &dir),
        None,
        cut(),
    );
    read_only.turn("make half round down");
    assert!(
        failed(&read_only) && read_only.model.request_count() == 2,
        "a turn that may not write is not asked for an edit: {}",
        read_only.said()
    );

    let two_files = vec![
        read_half(),
        call("r2", "read", json!({"path": "Source/Engine.cpp"})),
        cut_off((120, 64)),
        say("unused"),
    ];
    let mut two = Kernel::new(&dir, recovering(&dir), None, two_files);
    two.turn("make half round down");
    assert!(
        failed(&two) && two.model.request_count() == 3,
        "two files read leave no one file to edit: {}",
        two.said()
    );

    let mut none = Kernel::new(
        &dir,
        recovering(&dir),
        None,
        vec![cut_off((120, 64)), say("unused")],
    );
    none.turn("make half round down");
    assert!(
        failed(&none) && none.model.request_count() == 1,
        "no file read leaves none to edit"
    );

    let edited = vec![
        read_half(),
        edit("e0", HALF_PATH, HALF_BODY, ROUND_DOWN),
        cut_off((120, 64)),
        say("unused"),
    ];
    let mut changed = Kernel::new(&dir, recovering(&dir), None, edited);
    changed.turn("make half round down");
    assert!(
        failed(&changed) && changed.model.request_count() == 3,
        "a turn that already changed a file keeps its change: {}",
        changed.said()
    );
    assert!(
        fs::read_to_string(dir.join(HALF_PATH))
            .unwrap()
            .contains(ROUND_DOWN)
    );
}

#[test]
fn a_recovery_call_that_is_cut_off_too_ends_the_turn() {
    let dir = header_project();
    let mut kernel = Kernel::new(
        &dir,
        recovering(&dir),
        None,
        vec![
            read_half(),
            cut_off((120, 64)),
            cut_off((90, 64)),
            say("unused"),
        ],
    );
    kernel.turn("make half round down");
    assert!(failed(&kernel), "{}", kernel.said());
    assert_eq!(kernel.model.request_count(), 3, "a turn is recovered once");
    assert_eq!(fs::read_to_string(dir.join(HALF_PATH)).unwrap(), HALF);
}

#[test]
fn an_edit_written_against_text_the_file_does_not_have_changes_nothing() {
    let dir = header_project();
    let stale = recovered_reply("half(7) == 3", "    return (value + 2) / 2;", ROUND_DOWN);
    let mut kernel = Kernel::new(
        &dir,
        recovering(&dir),
        None,
        vec![
            read_half(),
            cut_off((120, 64)),
            stale,
            say("The edit did not apply."),
        ],
    );
    kernel.turn("make half round down");
    assert_eq!(
        fs::read_to_string(dir.join(HALF_PATH)).unwrap(),
        HALF,
        "Rig's edit refuses text the file does not have: {}",
        kernel.said()
    );
    assert!(
        !kernel.said().contains(HEADER_CHECK_MARK),
        "a file that was not changed is not checked: {}",
        kernel.said()
    );
    assert!(
        kernel.last_reply().contains("The edit did not apply."),
        "{}",
        kernel.last_reply()
    );
    assert_eq!(kernel.model.request_count(), 4);
}

#[test]
fn a_boundary_check_that_does_not_hold_is_reported_once_on_the_edit_and_sends_nothing_back() {
    let dir = header_project();
    let wrong = recovered_reply("half(7) == 3", HALF_BODY, "    return value * 2;");
    let mut kernel = Kernel::new(
        &dir,
        recovering(&dir),
        None,
        vec![
            read_half(),
            cut_off((120, 64)),
            wrong,
            say("half is changed; the boundary check fails."),
        ],
    );
    kernel.turn("make half round down");
    let said = kernel.said();
    assert!(
        said.contains("linkage: passed")
            && said.contains("behavior: failed: `half(7) == 3` is false"),
        "the wrong value links and only the boundary check sees it: {said}"
    );
    assert_eq!(said.matches(HEADER_CHECK_MARK).count(), 1, "{said}");
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 4),
        "the report is information: nothing holds the turn for it: {said}"
    );
}
