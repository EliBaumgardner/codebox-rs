//! The harness's own tools on Rig's kernel, end to end with a scripted model: each answers as it does in the
//! hand-written loop, `run_gates` reads the lines the turn changed, a `refactor.*` command that changes files is
//! refused on a turn that may not write, and the two C++ tools are offered only in a C++ project, each with the
//! description and parameters the loop gives it where the kernel takes them from the tool. Run with
//! `--features tui`.

mod kernel_support;

use codebox_rig_adapter::checks::harness_tool_definitions;
use kernel_support::*;

fn claim(quote: &str) -> Value {
    json!({"claims": [{"file": "Source/Engine.cpp", "line": 2, "quote": quote}]})
}

#[test]
fn verify_claims_checks_a_quote_against_the_file_on_disk() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(
        &dir,
        read_policy(&dir),
        None,
        vec![
            call("v1", "verify_claims", claim("return a;")),
            call("v2", "verify_claims", claim("return b;")),
            say("done"),
        ],
    );
    kernel.turn("check the clamp");
    let said = kernel.said();
    assert!(said.contains("Verified 1 claim(s) on disk."), "{said}");
    assert!(said.contains("Claim verification failed"), "{said}");
}

#[test]
fn run_gates_reports_on_the_lines_the_turn_changed_and_on_no_other() {
    let dir = cxx_project(ENGINE);
    fs::write(
        dir.join("Source/Old.cpp"),
        "int Old::pick(int a) {\n    return a > 0 ? a : 0;\n}\n",
    )
    .unwrap();
    let mut kernel = Kernel::new(
        &dir,
        without(&dir, &["post_edit_checks", "stop_gates"]),
        None,
        vec![
            call("r1", "read", json!({"path": "Source/Engine.cpp"})),
            edit(
                "e1",
                "Source/Engine.cpp",
                "    return a;",
                "    return a > 0 ? a : 0;",
            ),
            call("g1", "run_gates", json!({})),
            say("done"),
        ],
    );
    kernel.turn("clamp pick at zero");
    let said = kernel.said();
    assert!(
        said.contains("ternary") && said.contains("Engine.cpp:2"),
        "the gates report the line the turn changed: {said}"
    );
    assert!(
        !said.contains("Old.cpp"),
        "and not a line it left alone: {said}"
    );
    assert!(!said.contains("[POST_EDIT_CHECK]"), "{said}");
}

#[test]
fn a_refactor_command_that_changes_files_is_refused_on_a_turn_that_may_not_write() {
    let dir = cxx_project(ENGINE);
    let mut kernel = Kernel::new(
        &dir,
        read_policy(&dir),
        None,
        vec![
            call(
                "f1",
                "refactor_tool",
                json!({"tool": "refactor.encap", "args": []}),
            ),
            call("f2", "refactor_tool", json!({"tool": "nope"})),
            say("done"),
        ],
    );
    kernel.turn("extract the clamp");
    let said = kernel.said();
    assert!(
        said.contains(
            "BLOCKED [read_only_permission_mode]: mutating tool `refactor.encap` not permitted"
        ),
        "{said}"
    );
    assert!(said.contains("Unknown refactor tool `nope`"), "{said}");
}

fn offered(kernel: &Kernel) -> Vec<(String, String, Value)> {
    let request = kernel
        .model
        .requests()
        .into_iter()
        .next()
        .expect("the model was asked");
    request
        .tools
        .iter()
        .map(|tool| {
            (
                tool.name.as_str().to_string(),
                tool.description.clone(),
                tool.parameters.clone(),
            )
        })
        .collect()
}

#[test]
fn the_cxx_tools_are_offered_only_in_a_cxx_project_and_as_the_loop_defines_them() {
    let cxx = cxx_project(ENGINE);
    let mut kernel = Kernel::new(&cxx, read_policy(&cxx), None, vec![say("done")]);
    kernel.turn("hello");
    let tools = offered(&kernel);
    for definition in harness_tool_definitions() {
        let (_, description, parameters) = tools
            .iter()
            .find(|(name, ..)| name == definition.name.as_str())
            .unwrap_or_else(|| panic!("{} is offered", definition.name.as_str()));
        assert_eq!(description, &definition.description);
        if definition.name.as_str() != "run_gates" {
            assert_eq!(parameters, &definition.parameters);
        }
    }

    let plain = plain_project();
    let mut kernel = Kernel::new(&plain, read_policy(&plain), None, vec![say("done")]);
    kernel.turn("hello");
    let names: Vec<String> = offered(&kernel)
        .into_iter()
        .map(|(name, ..)| name)
        .collect();
    assert!(
        names.contains(&"verify_claims".to_string())
            && !names.contains(&"run_gates".to_string())
            && !names.contains(&"refactor_tool".to_string()),
        "{names:?}"
    );
}

#[test]
fn a_command_the_agent_runs_does_not_inherit_the_keys_the_harness_holds() {
    unsafe { std::env::set_var("AWS_SESSION_TOKEN", "held-by-the-harness") };
    let dir = plain_project();
    let mut kernel = Kernel::new(
        &dir,
        write_policy(&dir),
        None,
        vec![
            call(
                "s1",
                "shell",
                json!({"command": "echo \"[${AWS_SESSION_TOKEN:-unset}]\""}),
            ),
            say("done"),
        ],
    );
    kernel.turn("run it");
    let said = kernel.said();
    assert!(
        said.contains("[unset]") && !said.contains("held-by-the-harness"),
        "{said}"
    );
}
