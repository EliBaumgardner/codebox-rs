//! The project's unit checks at a turn's end, on Rig's kernel with a scripted model: a check the project's flow
//! declares runs on a turn whose action names it, measures only the lines the turn changed, and holds the
//! turn's ending once for each fact the project's tree flags. A turn whose action does not name the check, and
//! a turn that changes no source line, measure nothing.

mod kernel_support;

use kernel_support::*;

const FLAGGED: &str = "Source/Engine.cpp:2:crowded: put a blank line between them.";

/// A project whose flow takes a prompt that starts with "fix" as `code`, which names the `grouping` unit
/// check, and any other as `light`, which names no check. The check's command notes that it ran and prints
/// one fact on line 2 of the engine and one on line 1; its tree flags a fact whose check is `crowded`.
fn checked_project() -> (PathBuf, FlowHarness) {
    let dir = cxx_project(ENGINE);
    let base = dir.join("tooling/treejev");
    fs::create_dir_all(base.join("trees")).unwrap();
    fs::create_dir_all(base.join("flows")).unwrap();
    let matched = |id: &str, field: &str, prefix: &str, yes: &str, no: &str| {
        json!({"id": id, "label": id, "position": {"x": 0, "y": 0}, "config": {
            "kind": "noul", "statement": id, "threshold": 0.5, "match": {"field": field, "prefix": prefix}, "trueChildId": yes, "falseChildId": no}})
    };
    let turn = json!({"id": "turn", "name": "turn", "rootId": "isFix", "edges": {}, "globalState": {}, "nodes": {
        "isFix": matched("isFix", "prompt", "fix", "code", "light"),
        "code": action("code", "isFix", json!({"directive": "Fix {{prompt}}."})),
        "light": action("light", "isFix", json!({"directive": "Answer {{prompt}}."})),
    }});
    let facts = json!({"id": "facts", "name": "facts", "rootId": "isCrowded", "edges": {}, "globalState": {},
        "unitSpec": {"kind": "grouping fact", "fields": [{"name": "check", "description": "the fact measured", "required": true}]},
        "nodes": {
            "isCrowded": matched("isCrowded", "check", "crowded", "separate", "leave"),
            "separate": action("separate", "isCrowded", json!({"outcome": "flag", "directive": "{{id}}: put a blank line between them."})),
            "leave": action("leave", "isCrowded", json!({"outcome": "pass"})),
        }});
    let measured = json!([
        {"id": "Source/Engine.cpp:2:crowded", "check": "crowded", "file": "Source/Engine.cpp", "line": 2, "statements": "2      return a + 1;"},
        {"id": "Source/Engine.cpp:1:crowded", "check": "crowded", "file": "Source/Engine.cpp", "line": 1, "statements": "1  int Engine::pick(int a) {"},
    ]);
    let measure = dir.join("measure.sh");
    fs::write(&measure, "echo \"$@\" >> \"$(dirname \"$0\")/measured\"\ncat \"$(dirname \"$0\")/facts.json\"\n").unwrap();
    fs::write(dir.join("facts.json"), measured.to_string()).unwrap();
    let flow = json!({"id": "codebox_flow", "name": "Codebox flow",
        "unitChecks": {"grouping": {"tree": "facts", "measure": ["sh", measure.to_string_lossy()]}},
        "lanes": {"UserPromptSubmit": {"steps": [
            {"id": "turn", "label": "Turn", "kind": "tree", "treeId": "turn", "writes": ["code", "light"], "guardrails": {"code": ["grouping"], "light": []}},
        ]}}});
    fs::write(base.join("trees/turn.json"), turn.to_string()).unwrap();
    fs::write(base.join("trees/facts.json"), facts.to_string()).unwrap();
    fs::write(base.join("flows/codebox_flow.json"), flow.to_string()).unwrap();
    fs::write(base.join("config.json"), json!({"harnessFlows": {"codebox": "codebox_flow"}}).to_string()).unwrap();
    fs::write(dir.join(".treejev.json"), json!({"evaluationMode": "mock"}).to_string()).unwrap();
    let state = std::env::temp_dir().join(format!("codebox-kernel-unit-checks-state-{}", std::process::id()));
    unsafe { std::env::set_var("CODEBOX_FLOW_STATE_DIR", &state) };
    let flow = FlowHarness::discover(&dir, "unit-checks").unwrap().expect("the project names a harness flow");
    (dir, flow)
}

fn add_one(then: &[&str]) -> Vec<Vec<MockStreamEvent>> {
    let mut script = vec![call("r1", "read", json!({"path": "Source/Engine.cpp"})), edit("e1", "Source/Engine.cpp", "    return a;", "    return a + 1;")];
    script.extend(then.iter().map(|reply| say(reply)));
    script
}

#[test]
fn a_fact_the_tree_flags_on_a_changed_line_holds_the_ending_once() {
    let (dir, flow) = checked_project();
    let mut kernel = Kernel::new(&dir, write_policy(&dir), Some(flow), add_one(&["Done.", "The return is one statement; nothing to separate.", "unused"]));
    kernel.turn("fix the pick");
    let said = kernel.said();
    assert_eq!(kernel.guardrails(), vec!["grouping".to_string()]);
    assert!(said.contains("[UNIT_CHECK] grouping") && said.contains(FLAGGED), "the turn was sent back with the tree's directive: {said}");
    assert!(!said.contains("Source/Engine.cpp:1:crowded"), "a fact on a line the turn did not change is not the turn's: {said}");
    assert_eq!(said.matches("[UNIT_CHECK]").count(), 1, "a fact the turn was told about does not hold it again: {said}");
    assert!(kernel.last_reply().contains("nothing to separate"), "{}", kernel.last_reply());
    assert_eq!((kernel.app.world().resource::<Ended>().0.len(), kernel.model.request_count()), (1, 4));
    assert_eq!(fs::read_to_string(dir.join("measured")).unwrap().lines().next(), Some("Source/Engine.cpp"), "the changed file is what the command was given");
}

#[test]
fn a_turn_whose_action_does_not_name_the_check_or_that_changes_no_source_line_measures_nothing() {
    let (dir, flow) = checked_project();
    let mut script = add_one(&["Tidied."]);
    script.push(say("It returns its argument plus one."));
    script.push(say("unused"));
    let mut kernel = Kernel::new(&dir, write_policy(&dir), Some(flow), script);

    kernel.turn("tidy the pick");
    assert!(kernel.guardrails().is_empty());
    assert!(fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap().contains("a + 1"), "{}", kernel.said());

    kernel.turn("fix: what does pick return?");
    assert_eq!(kernel.guardrails(), vec!["grouping".to_string()], "the check is on, and the turn changed nothing");

    assert!(!kernel.said().contains("[UNIT_CHECK]"), "{}", kernel.said());
    assert!(!dir.join("measured").exists(), "the measuring command never ran");
    assert_eq!((kernel.app.world().resource::<Ended>().0.len(), kernel.model.request_count()), (2, 4));
}
