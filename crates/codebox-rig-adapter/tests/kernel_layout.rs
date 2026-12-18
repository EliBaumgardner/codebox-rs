//! Declaration groups on Rig's kernel, end to end with a scripted model: on a turn whose policy switches the
//! check on, an edit that writes a run of declarations has the blank line between its groups opened on disk and
//! the tool's result says so; on a turn that leaves it off the file stays as the model wrote it. Run with
//! `--features tui`.

mod kernel_support;

use codebox_rig_adapter::TurnPolicyBridge;
use codebox_runtime::{
    GUARD_DECLARATION_GROUPS, GUARD_POST_EDIT_CHECKS, GUARD_STOP_GATES, PermissionMode, TurnProfile,
};
use kernel_support::*;

const SAVE: &str = "void Patch::save()\n{\n    const String savedName = file.getName();\n    const String savedPath = file.getPath();\n    const String previousName = patchName;\n    const String previousPath = oldFile;\n\n    use(savedName, savedPath, previousName, previousPath);\n}\n";
const DIVIDED: &str = "void Patch::save()\n{\n    const String savedName = file.getName();\n    const String savedPath = file.getPath();\n\n    const String previousName = patchName;\n    const String previousPath = patchFile;\n\n    use(savedName, savedPath, previousName, previousPath);\n}\n";

fn policy(dir: &Path, grouping: bool) -> TurnPolicyBridge {
    let mut profile = TurnProfile::for_mode(PermissionMode::WorkspaceWrite, "cxx");
    profile
        .active_guardrails
        .retain(|guard| guard != GUARD_POST_EDIT_CHECKS && guard != GUARD_STOP_GATES);
    if grouping {
        profile
            .active_guardrails
            .push(GUARD_DECLARATION_GROUPS.into());
    }
    TurnPolicyBridge::from_profile_for_project(profile, dir)
}

fn turn(grouping: bool) -> (String, String) {
    let dir = cxx_project(SAVE);
    let mut kernel = Kernel::new(
        &dir,
        policy(&dir, grouping),
        None,
        vec![
            call("r1", "read", json!({"path": "Source/Engine.cpp"})),
            edit(
                "e1",
                "Source/Engine.cpp",
                "    const String previousPath = oldFile;",
                "    const String previousPath = patchFile;",
            ),
            say("done"),
        ],
    );
    kernel.turn("read the previous path from the patch file");
    (
        fs::read_to_string(dir.join("Source/Engine.cpp")).unwrap(),
        kernel.said(),
    )
}

#[test]
fn an_edit_has_its_declaration_groups_opened_when_the_policy_switches_the_check_on() {
    let (on_disk, said) = turn(true);
    assert_eq!(on_disk, DIVIDED);
    assert!(
        said.contains(
            "[DECLARATION_GROUPS] The harness put a blank line above line 6 of Source/Engine.cpp"
        ),
        "{said}"
    );
}

#[test]
fn an_edit_is_left_as_written_when_the_policy_leaves_the_check_off() {
    let (on_disk, said) = turn(false);
    assert_eq!(on_disk, SAVE.replace("oldFile", "patchFile"));
    assert!(!said.contains("[DECLARATION_GROUPS]"), "{said}");
}
