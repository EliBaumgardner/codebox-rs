//! The harness's guardrails as a plugin on Rig's kernel, end to end with a scripted model and Rig's own
//! `read`, `edit`, `write` and `shell` tools on a scratch C++ project: a check runs only on a turn whose policy
//! switched it on, a change a check turns down never reaches the disk, a finding on a changed line is added to
//! the call's result and holds the turn's ending, and the project's flow chooses the checks per action of its
//! turn tree. The header check's tests compile and link with the machine's C++ compiler. Run with `--features tui`.

mod kernel_support;

use kernel_support::*;

fn append() -> Vec<Vec<MockStreamEvent>> {
    vec![
        call(
            "s1",
            "shell",
            json!({"command": "echo '// x' >> Source/Engine.cpp"}),
        ),
        say("done"),
    ]
}

#[test]
fn a_command_that_writes_into_the_source_tree_is_refused_only_while_its_check_is_on() {
    let dir = cxx_project(ENGINE);
    let mut guarded = Kernel::new(&dir, write_policy(&dir), None, append());
    guarded.turn("append");
    assert!(
        guarded
            .said()
            .contains("BLOCKED [shell_write_into_guarded_folder]"),
        "{}",
        guarded.said()
    );
    assert_eq!(
        fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(),
        ENGINE
    );

    let mut unguarded = Kernel::new(&dir, without(&dir, &["shell_writes"]), None, append());
    unguarded.turn("append");
    assert!(
        !unguarded.said().contains("BLOCKED"),
        "{}",
        unguarded.said()
    );
    assert!(
        fs::read_to_string(dir.join("Source/Engine.cpp"))
            .unwrap()
            .contains("// x")
    );
}

fn remove_rebalance() -> Vec<Vec<MockStreamEvent>> {
    vec![
        call("r1", "read", json!({"path": "Source/Node.cpp"})),
        edit(
            "e1",
            "Source/Node.cpp",
            "void Node::rebalance() {\n    step();\n}\n\n",
            "",
        ),
        say("done"),
    ]
}

#[test]
fn an_edit_that_removes_a_function_still_called_is_refused_before_it_reaches_the_disk() {
    let dir = cxx_project("int x;\n");
    fs::write(dir.join("Source/Node.cpp"), NODE).unwrap();
    let mut guarded = Kernel::new(&dir, write_policy(&dir), None, remove_rebalance());
    guarded.turn("remove rebalance");
    let said = guarded.said();
    assert!(
        said.contains("RETRY_WITH_FEEDBACK [orphaned_caller_use_refactor_decap]")
            && said.contains("Node::rebalance"),
        "{said}"
    );
    assert_eq!(
        fs::read_to_string(dir.join("Source/Node.cpp")).unwrap(),
        NODE,
        "tick() still calls rebalance()"
    );

    let mut unguarded = Kernel::new(
        &dir,
        without(&dir, &[GUARD_ORPHANED_CALLER]),
        None,
        remove_rebalance(),
    );
    unguarded.turn("remove rebalance");
    assert!(
        !unguarded.said().contains("RETRY_WITH_FEEDBACK"),
        "{}",
        unguarded.said()
    );
    assert!(
        !fs::read_to_string(dir.join("Source/Node.cpp"))
            .unwrap()
            .contains("void Node::rebalance()")
    );
}

fn change_half(old: &str, new: &str) -> Vec<Vec<MockStreamEvent>> {
    vec![
        call("r1", "read", json!({"path": HALF_PATH})),
        edit("e1", HALF_PATH, old, new),
        say("done"),
    ]
}

#[test]
fn an_edit_that_makes_a_header_repeat_a_definition_is_refused_only_while_its_check_is_on() {
    let dir = header_project();
    let drop_inline = || change_half("inline int half(int value) {", "int half(int value) {");

    let mut guarded = Kernel::new(&dir, with(&dir, &[GUARD_HEADER_LINK]), None, drop_inline());
    guarded.turn("tidy half");
    let said = guarded.said();
    assert!(
        said.contains("BLOCKED [header_link]") && said.contains(HALF_PATH),
        "the header check needs a C++ compiler (`CXX`, or `c++` on the path): {said}"
    );
    assert!(
        said.contains("is unchanged") && said.contains("keeps the words `inline`"),
        "the refusal says what happened and what to send: {said}"
    );
    assert_eq!(
        fs::read_to_string(dir.join(HALF_PATH)).unwrap(),
        HALF,
        "two source files that include the header no longer link"
    );

    let mut unguarded = Kernel::new(&dir, write_policy(&dir), None, drop_inline());
    unguarded.turn("tidy half");
    assert!(
        !unguarded.said().contains("BLOCKED"),
        "no default profile names the check: {}",
        unguarded.said()
    );
    assert!(
        !fs::read_to_string(dir.join(HALF_PATH))
            .unwrap()
            .contains("inline")
    );
}

/// The harness's own scan warns against `inline` on a function a turn touched, in a header too, and the stop
/// check holds the turn for it. A model that obeys takes `inline` off a function its header defines, and two
/// source files that include the header no longer link. On a turn whose policy names `header_link` the scan
/// does not ask for the edit that check refuses.
#[test]
fn the_scan_does_not_warn_against_inline_in_a_header_while_the_link_check_is_on() {
    let obeying = || {
        vec![
            call("r1", "read", json!({"path": HALF_PATH})),
            edit("e1", HALF_PATH, HALF_BODY, "    return value / 2;"),
            say("half now rounds down."),
            edit(
                "e2",
                HALF_PATH,
                "inline int half(int value) {",
                "int half(int value) {",
            ),
            say("inline is removed."),
            say("spare"),
        ]
    };

    let dir = header_project();
    let mut guarded = Kernel::new(&dir, with(&dir, &[GUARD_HEADER_LINK]), None, obeying());
    guarded.turn("make half round down");
    let said = guarded.said();
    assert!(!said.contains("Never use inline functions"), "{said}");
    assert!(
        said.contains("[HEADER_CHECK]")
            && said.contains("syntax: passed")
            && said.contains("linkage: passed"),
        "the header check needs a C++ compiler (`CXX`, or `c++` on the path): {said}"
    );
    assert!(
        guarded.last_reply().contains("half now rounds down."),
        "nothing holds the turn: {}",
        guarded.last_reply()
    );
    let kept = fs::read_to_string(dir.join(HALF_PATH)).unwrap();
    assert!(
        kept.contains("inline int half(int value) {") && kept.contains("return value / 2;"),
        "the fix stands and still links: {kept}"
    );

    let dir = header_project();
    let mut unguarded = Kernel::new(&dir, write_policy(&dir), None, obeying());
    unguarded.turn("make half round down");
    assert!(
        unguarded
            .said()
            .contains("[VIOLATION] Never use inline functions: Source/half.h:4"),
        "{}",
        unguarded.said()
    );
    let lost = fs::read_to_string(dir.join(HALF_PATH)).unwrap();
    assert!(
        !lost.contains("inline") && lost.contains("return value / 2;"),
        "without the check the warning costs the header its `inline`: {lost}"
    );
}

#[test]
fn a_wrong_implementation_that_still_links_is_not_refused_and_the_projects_test_reports_it() {
    let dir = header_project();
    fs::create_dir_all(dir.join("tests")).unwrap();
    fs::write(
        dir.join("tests/half_test.cpp"),
        "#include \"../Source/half.h\"\nint main() {\n    return half(7) == 3 ? 0 : 1;\n}\n",
    )
    .unwrap();
    let mut kernel = Kernel::new(
        &dir,
        with(&dir, &[GUARD_HEADER_LINK]),
        None,
        change_half(HALF_BODY, "    return value * 2;"),
    );
    kernel.turn("make half round down");
    let said = kernel.said();
    assert!(
        !said.contains("BLOCKED"),
        "linking says nothing about the value a function returns: {said}"
    );
    assert!(
        fs::read_to_string(dir.join(HALF_PATH))
            .unwrap()
            .contains("return value * 2;")
    );
    assert!(
        said.contains("linkage: passed")
            && said.contains("behavior (project test `tests/half_test.cpp`): failed"),
        "the project's test is the executable check: {said}"
    );

    fs::write(dir.join(HALF_PATH), HALF).unwrap();
    let mut right = Kernel::new(
        &dir,
        with(&dir, &[GUARD_HEADER_LINK]),
        None,
        change_half(HALF_BODY, "    return value / 2;"),
    );
    right.turn("make half round down");
    assert!(
        right
            .said()
            .contains("behavior (project test `tests/half_test.cpp`): passed"),
        "{}",
        right.said()
    );

    fs::write(dir.join(HALF_PATH), HALF).unwrap();
    let mut unnamed = Kernel::new(
        &dir,
        write_policy(&dir),
        None,
        change_half(HALF_BODY, "    return value / 2;"),
    );
    unnamed.turn("make half round down");
    assert!(
        !unnamed.said().contains("[HEADER_CHECK]"),
        "no default profile names the check: {}",
        unnamed.said()
    );
}

#[test]
fn any_link_failure_an_edit_brings_to_a_header_is_refused_and_a_syntax_failure_or_a_rename_is_not()
{
    let dir = header_project();
    let declare = change_half(
        "inline int half(int value) {\n    return (value + 1) / 2;\n}",
        "int half(int value);",
    );
    let mut declared = Kernel::new(&dir, with(&dir, &[GUARD_HEADER_LINK]), None, declare);
    declared.turn("move half's body into a source file");
    let said = declared.said();
    assert!(
        said.contains("BLOCKED [header_link]")
            && said.contains("keeps a definition for every function"),
        "a function the header declares and no longer defines does not link: {said}"
    );
    assert_eq!(fs::read_to_string(dir.join(HALF_PATH)).unwrap(), HALF);

    let mut broken = Kernel::new(
        &dir,
        with(&dir, &[GUARD_HEADER_LINK]),
        None,
        change_half(HALF_BODY, "    return value / 2"),
    );
    broken.turn("make half round down");
    let said = broken.said();
    assert!(
        !said.contains("BLOCKED [header_link]") && said.contains("syntax: failed"),
        "an edit that does not compile is a syntax failure, reported as one: {said}"
    );

    fs::write(dir.join(HALF_PATH), HALF).unwrap();
    let mut renamed = Kernel::new(
        &dir,
        with(&dir, &[GUARD_HEADER_LINK]),
        None,
        change_half(
            "inline int half(int value) {",
            "inline int halve(int value) {",
        ),
    );
    renamed.turn("rename half to halve");
    assert!(
        !renamed.said().contains("BLOCKED"),
        "a function the header no longer names is not one it has to define: {}",
        renamed.said()
    );
    assert!(
        fs::read_to_string(dir.join(HALF_PATH))
            .unwrap()
            .contains("halve")
    );
}

#[test]
fn a_write_that_moves_a_block_into_a_new_function_by_hand_is_refused_before_it_reaches_the_disk() {
    let body = "    int b = a + 1;\n    int c = b * 2;\n    int d = c - 3;\n    int e = d + 4;\n    int f = e * 5;\n    int g = f - 6;\n";
    let before = format!("int Engine::run(int a) {{\n{body}    return g;\n}}\n");
    let after = format!(
        "int Engine::run(int a) {{\n    return helper(a);\n}}\n\nint Engine::helper(int a) {{\n{body}    return g;\n}}\n"
    );
    let dir = cxx_project(&before);
    let mut kernel = Kernel::new(
        &dir,
        write_policy(&dir),
        None,
        vec![
            call("r1", "read", json!({"path": "Source/Engine.cpp"})),
            call(
                "w1",
                "write",
                json!({"path": "Source/Engine.cpp", "content": after}),
            ),
            say("done"),
        ],
    );
    kernel.turn("split run");
    assert!(
        kernel
            .said()
            .contains("RETRY_WITH_FEEDBACK [moved_block_use_refactor_encap]"),
        "{}",
        kernel.said()
    );
    assert_eq!(
        fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(),
        before
    );
}

#[test]
fn a_finding_on_a_changed_line_is_added_to_the_result_and_holds_the_turn_until_it_is_fixed() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(
        &dir,
        write_policy(&dir),
        None,
        vec![
            call("r1", "read", json!({"path": "Source/Engine.cpp"})),
            edit(
                "e1",
                "Source/Engine.cpp",
                "    return a;",
                "    return a > 0 ? a : 0;",
            ),
            say("Done."),
            edit(
                "e2",
                "Source/Engine.cpp",
                "    return a > 0 ? a : 0;",
                "    if (a > 0) {\n        return a;\n    }\n    return 0;",
            ),
            say("Fixed."),
        ],
    );
    kernel.turn("clamp pick at zero");
    let said = kernel.said();
    assert!(
        said.contains("[POST_EDIT_CHECK]") && said.contains("ternary"),
        "the finding is on the edit's result: {said}"
    );
    assert!(
        said.contains("[STOP_GATE]"),
        "the turn was sent back with the stop check's finding: {said}"
    );
    assert!(
        kernel.last_reply().contains("Fixed."),
        "{}",
        kernel.last_reply()
    );
    assert_eq!(
        kernel.app.world().resource::<Ended>().0.len(),
        1,
        "one turn, carried on after the hold"
    );
    assert_eq!(kernel.model.request_count(), 5);
    assert!(
        fs::read_to_string(dir.join("Source/Engine.cpp"))
            .unwrap()
            .contains("if (a > 0)")
    );
}

#[test]
fn the_projects_full_gates_hold_a_turn_only_when_its_policy_names_them() {
    let dir = cxx_project(ENGINE);
    let codebox = dir.join("codebox");
    fs::create_dir_all(codebox.join("bin")).unwrap();
    fs::write(
        codebox.join("bin/design-rules.sh"),
        "echo 'bare number on a changed line:'\ncat \"$2\"\nexit 1\n",
    )
    .unwrap();
    fs::write(codebox.join("bin/readability.sh"), "exit 0\n").unwrap();
    let naming = |check: &str| {
        let mut profile = TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx");
        profile.active_guardrails = vec![check.to_string()];
        TurnPolicyBridge::from_profile_for_project(profile, &dir)
    };
    let add_one = |check: &str| {
        fs::write(dir.join("Source/Engine.cpp"), ENGINE).unwrap();
        let mut config = HarnessConfig::for_project(&dir);
        config.codebox_dir = codebox.clone();
        let mut kernel = Kernel::configured(
            config,
            naming(check),
            vec![
                call("r1", "read", json!({"path": "Source/Engine.cpp"})),
                edit(
                    "e1",
                    "Source/Engine.cpp",
                    "    return a;",
                    "    return a + 1;",
                ),
                say("Done."),
                say("Left as it is."),
                say("Still left."),
            ],
        );
        kernel.turn("add one");
        kernel.said()
    };

    let quick = add_one("stop_gates");
    assert!(
        !quick.contains("[STOP_GATE]"),
        "the harness's own scan has no rule the edit breaks: {quick}"
    );
    let full = add_one("full_gates");
    assert!(
        full.contains("[STOP_GATE]") && full.contains("bare number on a changed line:"),
        "the project's own gate held the turn: {full}"
    );
    assert!(
        full.contains("Source/Engine.cpp:2"),
        "the gate was given the line the turn changed: {full}"
    );
}

#[test]
fn a_turn_that_may_not_write_has_its_writes_and_commands_refused() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(
        &dir,
        read_policy(&dir),
        None,
        vec![
            call("w1", "write", json!({"path": "new.txt", "content": "x\n"})),
            call("s1", "shell", json!({"command": "touch made.txt"})),
            say("done"),
        ],
    );
    kernel.turn("what is here?");
    let said = kernel.said();
    assert_eq!(
        said.matches("BLOCKED [read_only_permission_mode]").count(),
        2,
        "{said}"
    );
    assert!(!dir.join("new.txt").exists() && !dir.join("made.txt").exists());
}

#[test]
fn a_reply_that_cites_a_file_not_on_disk_is_sent_back_and_the_corrected_one_ends_the_turn() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(
        &dir,
        read_policy(&dir),
        None,
        vec![
            say("The clamp is at Source/Missing.cpp:3."),
            say("The clamp is at Source/Engine.cpp:2."),
        ],
    );
    kernel.turn("where is the clamp?");
    let said = kernel.said();
    assert!(
        said.contains("[REPLY_PATHS]") && said.contains("Source/Missing.cpp:3"),
        "{said}"
    );
    assert!(
        kernel.last_reply().contains("Source/Engine.cpp:2"),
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
fn a_turn_is_sent_back_twice_at_most_and_then_ends_with_the_findings_on_its_reply() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(
        &dir,
        read_policy(&dir),
        None,
        vec![
            say("See Source/One.cpp:1."),
            say("See Source/Two.cpp:1."),
            say("See Source/Three.cpp:1."),
        ],
    );
    kernel.turn("where is the clamp?");
    let reply = kernel.last_reply();
    assert!(
        reply.contains("Stop checks still failing after 2 hold(s)")
            && reply.contains("Source/Three.cpp:1"),
        "{reply}"
    );
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 3)
    );
}

#[test]
fn a_citation_a_reply_was_told_about_does_not_hold_the_turn_a_second_time() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(
        &dir,
        read_policy(&dir),
        None,
        vec![
            say("See Source/Missing.cpp:3."),
            say("Still Source/Missing.cpp:3."),
        ],
    );
    kernel.turn("where is the clamp?");
    assert_eq!(
        kernel.said().matches("[REPLY_PATHS]").count(),
        1,
        "{}",
        kernel.said()
    );
    assert!(
        kernel.last_reply().contains("Still Source/Missing.cpp:3"),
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
fn the_flow_chooses_the_checks_of_each_turn_by_the_action_of_its_turn_tree() {
    let dir = cxx_project(ENGINE);
    let flow = project_flow(&dir, true);
    let mut script = append();
    script.extend(append());
    let mut kernel = Kernel::new(&dir, read_policy(&dir), Some(flow), script);

    kernel.turn("fix the bug");
    assert_eq!(kernel.guardrails(), vec!["shell_writes".to_string()]);
    assert!(
        kernel
            .said()
            .contains("BLOCKED [shell_write_into_guarded_folder]"),
        "{}",
        kernel.said()
    );
    assert_eq!(
        fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(),
        ENGINE
    );

    kernel.turn("tidy the file");
    assert!(kernel.guardrails().is_empty());
    assert!(
        fs::read_to_string(dir.join("Source/Engine.cpp"))
            .unwrap()
            .contains("// x"),
        "{}",
        kernel.said()
    );
}

#[test]
fn an_ending_two_checks_send_back_goes_back_once_with_both_findings() {
    let dir = cxx_project(ENGINE);
    let flow = project_flow(&dir, false);
    let mut kernel = Kernel::new(
        &dir,
        read_policy(&dir),
        Some(flow),
        vec![say("See Source/Missing.cpp:3."), say("done"), say("unused")],
    );
    kernel.turn("where is the clamp?");
    let said = kernel.said();
    assert!(
        said.contains("[REPLY_PATHS]") && said.contains("Say done first."),
        "{said}"
    );
    assert_eq!(
        (
            kernel.app.world().resource::<Ended>().0.len(),
            kernel.model.request_count()
        ),
        (1, 2),
        "{said}"
    );
}

#[test]
fn temporary_cpp_outside_the_project_never_holds_a_completed_repair() {
    let project = cxx_project(ENGINE);
    let scratch = cxx_project(ENGINE);
    for remove in [false, true] {
        let file = scratch.join(if remove { "removed.cpp" } else { "kept.cpp" });
        let mut turns = vec![call(
            "first",
            "write",
            json!({"path":file,"content":"// standalone scratch test\nint main() {return 0;}\n"}),
        )];
        if remove {
            turns.push(call(
                "cleanup",
                "shell",
                json!({"command":format!("rm '{}'", file.display())}),
            ));
        }
        turns.push(say("verified"));
        let mut kernel = Kernel::new(&project, write_policy(&project), None, turns);
        kernel.turn("check with a temporary file");
        assert_eq!(file.exists(), !remove, "{}", kernel.said());
        assert!(
            !kernel.said().contains("[STOP_GATE]") && !kernel.said().contains("[VIOLATION]"),
            "{}",
            kernel.said()
        );
        assert!(kernel.last_reply().contains("verified"));
    }
}
