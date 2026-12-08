//! The explicit overrides of a turn's profile: a key the harness does not know is refused, and a permission
//! override brings the write guardrails with it, in the profile and in the policy a prompt is given.

use codebox_rig_adapter::{heuristic_turn_policy, HarnessConfig, TurnProfileOverride};
use codebox_runtime::{PermissionMode, TurnProfile, GUARD_STOP_GATES};

#[test]
fn a_turn_profile_key_the_harness_does_not_know_is_refused() {
    let known = TurnProfileOverride::from_toml_str("max_turns = 24\nmode = \"code\"\n").unwrap();
    let unknown = TurnProfileOverride::from_toml_str("max_turns = 24\nratchet_write_after_plan = true\n");

    assert_eq!(known.max_turns, 24);
    assert!(unknown.unwrap_err().to_string().contains("ratchet_write_after_plan"));
}

#[test]
fn a_permission_override_brings_the_write_guardrails_with_it() {
    let chat = TurnProfile::classify_heuristic("make the play button larger", "cxx");
    assert_eq!(chat.permission_mode, PermissionMode::ReadOnly);
    let override_cfg = TurnProfileOverride { permission_mode: Some(PermissionMode::WorkspaceWrite), ..TurnProfileOverride::default() };
    let applied = override_cfg.apply_to(chat);
    assert_eq!(applied.permission_mode, PermissionMode::WorkspaceWrite);
    assert!(applied.guard_active(GUARD_STOP_GATES));
}

#[test]
fn a_prompt_is_given_the_policy_its_words_ask_for_with_the_overrides_applied() {
    let dir = std::env::temp_dir().join(format!("codebox-turn-profile-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = HarnessConfig::for_project(&dir);
    assert_eq!(heuristic_turn_policy("hello", &config).permission_mode, PermissionMode::ReadOnly);

    config.turn_profile_override = TurnProfileOverride::from_toml_str("max_turns = 12\npermission_mode = \"workspace_write\"\n").unwrap();
    let policy = heuristic_turn_policy("hello", &config);
    assert!(policy.allow_writes);
    assert_eq!(policy.permission_mode, PermissionMode::WorkspaceWrite);
}
