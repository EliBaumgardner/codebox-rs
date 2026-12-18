//! The explicit overrides of a turn's profile: a key the harness does not know is refused, and a permission
//! override brings the write guardrails with it, in the profile and in the policy a prompt is given. The
//! recovery profile the evaluation suite ships names the write checks and the two checks no default list has,
//! and the verification profile names those and the boundary cases.

use codebox_rig_adapter::{HarnessConfig, TurnProfileOverride, heuristic_turn_policy};
use codebox_runtime::profile::GUARD_NAMES;
use codebox_runtime::{
    GUARD_BOUNDARY_CASES, GUARD_CUT_OFF_RECOVERY, GUARD_HEADER_LINK, GUARD_STOP_GATES,
    PermissionMode, TurnProfile,
};

#[test]
fn a_turn_profile_key_the_harness_does_not_know_is_refused() {
    let known = TurnProfileOverride::from_toml_str("max_turns = 24\nmode = \"code\"\n").unwrap();
    let unknown =
        TurnProfileOverride::from_toml_str("max_turns = 24\nratchet_write_after_plan = true\n");

    assert_eq!(known.max_turns, 24);
    assert!(
        unknown
            .unwrap_err()
            .to_string()
            .contains("ratchet_write_after_plan")
    );
}

#[test]
fn the_recovery_profiles_name_every_write_check_and_the_two_no_default_list_has() {
    for file in ["coding-recovery.toml", "recovery.toml", "verification.toml"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../eval-train/turn_profiles")
            .join(file);
        let profile = TurnProfileOverride::from_file(&path).unwrap();
        assert_eq!(
            profile.mode.is_some(),
            file == "coding-recovery.toml",
            "{file}: only the coding profile fixes the kind of turn"
        );
        let named = profile.active_guardrails.unwrap();

        let unknown: Vec<&String> = named
            .iter()
            .filter(|name| !GUARD_NAMES.contains(&name.as_str()))
            .collect();
        assert!(
            unknown.is_empty(),
            "{file}: every name is a check the harness has: {unknown:?}"
        );
        let writes = TurnProfile::default_guardrails(PermissionMode::WorkspaceWrite);
        assert!(
            writes.iter().all(|check| named.contains(check)),
            "{file}: the list replaces the turn's, so it names the write checks: {named:?}"
        );
        assert!(
            !writes
                .iter()
                .any(|check| check == GUARD_HEADER_LINK || check == GUARD_CUT_OFF_RECOVERY),
            "no default list has the two"
        );
        assert!(
            named.iter().any(|name| name == GUARD_HEADER_LINK)
                && named.iter().any(|name| name == GUARD_CUT_OFF_RECOVERY),
            "{file}: {named:?}"
        );
        assert!(
            !writes.iter().any(|check| check == GUARD_BOUNDARY_CASES),
            "no default list has the boundary cases"
        );
        assert_eq!(
            named.iter().any(|name| name == GUARD_BOUNDARY_CASES),
            file == "verification.toml",
            "{file}: only the verification profile names the boundary cases: {named:?}"
        );
    }
}

#[test]
fn a_permission_override_brings_the_write_guardrails_with_it() {
    let chat = TurnProfile::classify_heuristic("make the play button larger", "cxx");
    assert_eq!(chat.permission_mode, PermissionMode::ReadOnly);
    let override_cfg = TurnProfileOverride {
        permission_mode: Some(PermissionMode::WorkspaceWrite),
        ..TurnProfileOverride::default()
    };
    let applied = override_cfg.apply_to(chat);
    assert_eq!(applied.permission_mode, PermissionMode::WorkspaceWrite);
    assert!(applied.guard_active(GUARD_STOP_GATES));
}

#[test]
fn a_prompt_is_given_the_policy_its_words_ask_for_with_the_overrides_applied() {
    let dir = std::env::temp_dir().join(format!("codebox-turn-profile-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = HarnessConfig::for_project(&dir);
    assert_eq!(
        heuristic_turn_policy("hello", &config).permission_mode,
        PermissionMode::ReadOnly
    );

    config.turn_profile_override = TurnProfileOverride::from_toml_str(
        "max_turns = 12\npermission_mode = \"workspace_write\"\n",
    )
    .unwrap();
    let policy = heuristic_turn_policy("hello", &config);
    assert!(policy.allow_writes);
    assert_eq!(policy.permission_mode, PermissionMode::WorkspaceWrite);
}
