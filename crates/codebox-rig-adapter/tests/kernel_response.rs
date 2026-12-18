//! The response stage on Rig's kernel, end to end with a scripted model: every answered turn's ending is held
//! while the response check reads the reply beside the user's request and what the turn did. An empty reply is
//! never the turn's answer (a reply with no message at all fails the turn in Rig, and the run writes the response), a reply the response tree flags goes back with the tree's directive, a reply it
//! passes ends the turn with its outcome kept on the agent, and a turn goes back at most twice. Run with
//! `--features tui`.

mod kernel_support;

use codebox_rig_adapter::kernel_flow::HeldReplies;
use codebox_rig_adapter::kernel_response::{EMPTY_REPLY, LastResponse, ResponseCheck};
use codebox_runtime::trees::{Evaluator, TreeGraph};
use kernel_support::*;

/// A reply with thinking and no text, as a model gives when it plans a tool call it never makes.
fn only_thinking() -> Vec<MockStreamEvent> {
    vec![
        MockStreamEvent::reasoning("I should list the directory first."),
        MockStreamEvent::final_response_with_default_usage(),
    ]
}

fn pass(id: &str, outcome: &str) -> Value {
    json!({"id": id, "label": id, "position": {"x": 0, "y": 0}, "config": {
        "kind": "action", "description": id, "outcome": "pass", "effects": {"outcome": outcome}}})
}

fn flag(id: &str, directive: &str) -> Value {
    json!({"id": id, "label": id, "position": {"x": 0, "y": 0}, "config": {
        "kind": "action", "description": id, "outcome": "flag", "directive": directive}})
}

/// A response tree that passes a reply whose `field` starts with `prefix` as done, and flags any other with
/// `directive`. Its questions are matched, not judged, so the test needs no decision model.
fn tree(field: &str, prefix: &str, directive: &str) -> ResponseCheck {
    let graph: TreeGraph = serde_json::from_value(json!({"id": "response_check", "rootId": "starts", "edges": {}, "globalState": {}, "nodes": {
        "starts": {"id": "starts", "label": "starts", "position": {"x": 0, "y": 0}, "config": {
            "kind": "noul", "statement": "starts", "threshold": 0.5, "match": {"field": field, "prefix": prefix}, "trueChildId": "done", "falseChildId": "fix"}},
        "done": pass("done", "done"),
        "fix": flag("fix", directive),
    }}))
    .unwrap();
    ResponseCheck::new(graph, Evaluator::Mock)
}

fn outcome(kernel: &Kernel) -> Option<String> {
    kernel
        .app
        .world()
        .get::<LastResponse>(kernel.agent)
        .and_then(|last| last.outcome.clone())
}

#[test]
fn a_reply_with_no_text_is_sent_back_and_the_reply_after_it_ends_the_turn() {
    let dir = plain_project();
    let mut kernel = Kernel::new(
        &dir,
        read_policy(&dir),
        None,
        vec![
            only_thinking(),
            say("Hello. What would you like to work on?"),
        ],
    );
    kernel.turn("hello");
    assert!(kernel.said().contains(EMPTY_REPLY), "{}", kernel.said());
    assert!(
        kernel.last_reply().contains("Hello. What would you like"),
        "{}",
        kernel.last_reply()
    );
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 2)
    );
}

#[test]
fn a_reply_with_text_ends_the_turn_when_no_response_tree_is_set() {
    let dir = plain_project();
    let mut kernel = Kernel::new(&dir, read_policy(&dir), None, vec![say("Hello.")]);
    kernel.turn("hello");
    assert!(!kernel.said().contains(EMPTY_REPLY), "{}", kernel.said());
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 1)
    );
}

#[test]
fn a_reply_the_response_tree_flags_goes_back_with_its_directive_and_a_passing_one_ends_the_turn_as_done()
 {
    let dir = plain_project();
    let check = tree(
        "reply",
        "Done",
        "Say what you did and how it answers the request.",
    );
    let mut kernel = Kernel::answering(
        &dir,
        read_policy(&dir),
        check,
        vec![say("Working on it."), say("Done: the file has one line.")],
    );
    kernel.turn("how many lines does notes.txt have?");
    assert!(
        kernel
            .said()
            .contains("Say what you did and how it answers the request."),
        "{}",
        kernel.said()
    );
    assert!(
        kernel.last_reply().contains("Done: the file has one line."),
        "{}",
        kernel.last_reply()
    );
    assert_eq!(kernel.model.request_count(), 2);
    assert_eq!(outcome(&kernel).as_deref(), Some("done"));
}

#[test]
fn the_response_tree_reads_the_users_request() {
    let dir = plain_project();
    let check = tree("request", "count the lines", "NOT THE REQUEST");
    let mut kernel = Kernel::answering(&dir, read_policy(&dir), check, vec![say("One line.")]);
    kernel.turn("count the lines of notes.txt");
    assert!(
        !kernel.said().contains("NOT THE REQUEST"),
        "{}",
        kernel.said()
    );
    assert_eq!(kernel.model.request_count(), 1);
}

#[test]
fn the_response_tree_reads_the_files_the_turn_changed() {
    let dir = plain_project();
    let check = tree("changedFiles", "notes.txt", "NO CHANGE RECORDED");
    let turns = vec![
        edit("e1", "notes.txt", "one", "two"),
        say("Changed notes.txt to say two."),
    ];
    let mut kernel = Kernel::answering(&dir, write_policy(&dir), check, turns);
    kernel.turn("make notes.txt say two");
    assert_eq!(fs::read_to_string(dir.join("notes.txt")).unwrap(), "two\n");
    assert!(
        !kernel.said().contains("NO CHANGE RECORDED"),
        "{}",
        kernel.said()
    );
    assert_eq!(kernel.model.request_count(), 2);
}

#[test]
fn a_reply_that_keeps_failing_goes_back_twice_and_then_ends_with_the_findings_on_it() {
    let dir = plain_project();
    let check = tree("reply", "Done", "Say what you did.");
    let mut kernel = Kernel::answering(
        &dir,
        read_policy(&dir),
        check,
        vec![say("a"), say("b"), say("c")],
    );
    kernel.turn("count the lines of notes.txt");
    let reply = kernel.last_reply();
    assert!(
        reply.contains("Stop checks still failing after 2 hold(s)")
            && reply.contains("Say what you did."),
        "{reply}"
    );
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 3)
    );
    assert_eq!(outcome(&kernel), None);
}

/// The flow's hold asks the model to end without more text when nothing needs correcting; that ending stands,
/// and the held reply is the answer.
#[test]
fn an_empty_reply_after_the_flow_held_one_stands() {
    let dir = plain_project();
    let flow = project_flow(&dir, false);
    let check = tree("reply", "Answer", "Answer the question.");
    let mut kernel = Kernel::flowing_and_answering(
        &dir,
        read_policy(&dir),
        flow,
        check,
        vec![say("Answer one."), only_thinking()],
    );
    kernel.turn("what is a node?");
    assert!(!kernel.said().contains(EMPTY_REPLY), "{}", kernel.said());
    assert_eq!(
        kernel
            .app
            .world()
            .get::<HeldReplies>(kernel.agent)
            .unwrap()
            .0,
        vec!["Answer one.".to_string()]
    );
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 2)
    );
}
