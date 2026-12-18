//! The session's part of a turn on the kernel: the tools the policy offers, the one tool of a turn that only
//! talks, the directory the tools work in, and what the system prompt says of both. Run with `--features tui`.

mod kernel_support;

use codebox_runtime::TurnMode;
use kernel_support::*;

/// The names of the tools request `index` offered the model, sorted.
fn offered(kernel: &Kernel, index: usize) -> Vec<String> {
    let request = kernel
        .model
        .requests()
        .into_iter()
        .nth(index)
        .unwrap_or_else(|| panic!("the model was asked {} times", index + 1));
    let mut names: Vec<String> = request
        .tools
        .iter()
        .map(|tool| tool.name.as_str().to_string())
        .collect();
    names.sort();
    names
}

fn talking(dir: &Path) -> TurnPolicyBridge {
    let mut profile = TurnProfile::for_mode(PermissionMode::ReadOnly, "general");
    profile.mode = TurnMode::Chat;
    TurnPolicyBridge::from_profile_for_project(profile, dir)
}

fn names(tools: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = tools.iter().map(|tool| tool.to_string()).collect();
    names.sort();
    names
}

#[test]
fn a_turn_is_offered_the_tools_its_policy_allows_and_no_other() {
    let plain = plain_project();
    let mut reading = Kernel::new(&plain, read_policy(&plain), None, vec![say("done")]);
    reading.turn("what is here?");
    assert_eq!(
        offered(&reading, 0),
        names(&[
            "read",
            "list",
            "search",
            "change_directory",
            "verify_claims"
        ])
    );

    let cxx = cxx_project(ENGINE);
    let mut writing = Kernel::new(&cxx, write_policy(&cxx), None, vec![say("done")]);
    writing.turn("make pick add one");
    assert_eq!(
        offered(&writing, 0),
        names(&[
            "read",
            "list",
            "search",
            "change_directory",
            "verify_claims",
            "run_gates",
            "refactor_tool",
            "edit",
            "write",
            "shell"
        ])
    );
}

#[test]
fn a_turn_that_only_talks_is_offered_one_tool_until_the_model_asks_for_the_rest() {
    let plain = plain_project();
    let mut kernel = Kernel::new(
        &plain,
        talking(&plain),
        None,
        vec![
            call("l1", "load_tools", json!({})),
            say("the notes say one"),
            say("again"),
        ],
    );
    kernel.turn("hello");

    assert_eq!(offered(&kernel, 0), names(&["load_tools"]));
    assert_eq!(
        offered(&kernel, 1),
        names(&[
            "read",
            "list",
            "search",
            "change_directory",
            "verify_claims"
        ])
    );
    assert!(
        kernel.said().contains(
            "Loaded the workspace tools: read, list, search, change_directory, verify_claims."
        ),
        "{}",
        kernel.said()
    );

    kernel
        .app
        .world_mut()
        .entity_mut(kernel.agent)
        .insert(TurnPolicy(talking(&plain)));
    kernel.turn("and now?");
    assert_eq!(
        offered(&kernel, 2),
        names(&[
            "read",
            "list",
            "search",
            "change_directory",
            "verify_claims"
        ]),
        "a session that has had a reply is offered its tools on a later turn that only talks"
    );
}

#[test]
fn the_system_prompt_says_where_the_session_works_and_in_which_mode() {
    let plain = plain_project();
    let mut kernel = Kernel::new(&plain, read_policy(&plain), None, vec![say("done")]);
    kernel.turn("what is here?");

    let expected = format!(
        "<session_state>\ncwd={} permission_mode=read_only backend=general\nA relative path a tool is given is taken from cwd.\n</session_state>",
        plain.display()
    );
    assert!(
        system(&kernel, 0).contains(&expected),
        "{}",
        system(&kernel, 0)
    );
}

#[test]
fn change_directory_moves_where_the_tools_work_and_what_the_prompt_says() {
    let (first, second) = (plain_project(), plain_project());
    fs::write(second.join("beacon.txt"), "marker NEBULA-99\n").unwrap();
    let moves = vec![
        call(
            "m1",
            "change_directory",
            json!({"path": second.display().to_string()}),
        ),
        call("r1", "read", json!({"path": "beacon.txt"})),
        call("m2", "change_directory", json!({"path": "no-such-folder"})),
        say("the marker is NEBULA-99"),
    ];
    let mut kernel = Kernel::new(&first, read_policy(&first), None, moves);
    kernel.turn("move to the other workspace and read its marker");

    let said = kernel.said();
    assert!(
        said.contains(&format!(
            "Moved session directory to `{}`.",
            second.display()
        )),
        "{said}"
    );
    assert!(
        said.contains("marker NEBULA-99"),
        "the read after the move is taken from the new directory: {said}"
    );
    assert!(
        said.contains(&format!(
            "Directory not found: `{}`",
            second.join("no-such-folder").display()
        )),
        "{said}"
    );
    assert!(
        system(&kernel, 0).contains(&format!("cwd={} ", first.display()))
            && system(&kernel, 1).contains(&format!("cwd={} ", second.display())),
        "{}",
        system(&kernel, 1)
    );
}

#[test]
fn a_call_after_a_move_in_the_same_reply_works_in_the_new_directory() {
    let (first, second) = (plain_project(), plain_project());
    fs::write(second.join("beacon.txt"), "marker NEBULA-99\n").unwrap();
    let together = vec![
        MockStreamEvent::tool_call(
            "m1",
            "change_directory",
            json!({"path": second.display().to_string()}),
        ),
        MockStreamEvent::tool_call("r1", "read", json!({"path": "beacon.txt"})),
        MockStreamEvent::final_response_with_default_usage(),
    ];
    let mut kernel = Kernel::new(
        &first,
        read_policy(&first),
        None,
        vec![together, say("the marker is NEBULA-99")],
    );
    kernel.turn("move to the other workspace and read its marker");

    let said = kernel.said();
    assert!(
        said.contains("marker NEBULA-99"),
        "the read sent with the move is taken from the new directory: {said}"
    );
}

#[test]
fn a_tool_the_flow_registers_is_offered_whatever_the_turns_policy() {
    let dir = plain_project();
    let flow = handing_flow(&dir);
    let mut kernel = Kernel::new(&dir, read_policy(&dir), Some(flow), vec![say("done")]);
    kernel.turn("what is here?");

    let tools = offered(&kernel, 0);
    assert!(tools.contains(&"run_tree".to_string()), "{tools:?}");
    assert!(
        !tools.contains(&"write".to_string()),
        "a turn that may not write is still not offered the write tools: {tools:?}"
    );

    let request = kernel.model.requests().into_iter().next().unwrap();
    let tree_tool = request
        .tools
        .iter()
        .find(|tool| tool.name.as_str() == "run_tree")
        .unwrap();
    let catalog = codebox_rig_adapter::cli_driver::render_compact_tool_catalog(
        std::slice::from_ref(tree_tool),
    );
    assert!(
        catalog.contains("the tool the project's instructions call mcp__treejev__treejev_evaluate")
            && catalog.contains("a turn that may not write files gives the text itself"),
        "a command-line model, which sees only the description's first sentence, learns the name the project's instructions use: {catalog}"
    );
}
