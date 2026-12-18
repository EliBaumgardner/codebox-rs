use codebox_rig_adapter::config::HarnessConfig;
use codebox_rig_adapter::{InteractiveSession, SessionSnapshot};
use codebox_runtime::PermissionMode;
use rig_core::completion::message::Message;
use std::path::PathBuf;

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codebox-snapshot-{name}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("moved")).unwrap();
    dir
}

#[test]
fn snapshot_survives_json_and_restores_mid_session_changes() {
    let dir = scratch_dir("restore");
    let trace = dir.join("trace.jsonl");
    let mut session = InteractiveSession::new(
        "codebox-rig-repl-77",
        HarnessConfig::for_project(&dir),
        Some(trace.clone()),
    );
    let moved = session.set_project_dir("moved").unwrap();
    session.set_provider("bridge", Some("gemini-4-neon"));
    session.set_permission_mode(PermissionMode::ReadOnly);
    session.bridge_settings_mut().nudge_enabled = true;
    session.bridge_settings_mut().port = 7999;
    session.clear_history();
    session.prompts_completed = 3;
    session.total_guardrail_interventions = 2;
    session.total_prompt_tokens = 8_500;
    session.total_completion_tokens = 1_500;
    session.context_tokens = 4_200;
    session.tokens_estimated = false;
    session.touched_files.push("crates/a.rs".to_string());

    let mut snapshot = session.snapshot();
    snapshot.history.push(Message::user("first prompt"));
    snapshot.cli_session_state.resume_session_id = Some("claude-sess-99".to_string());
    snapshot.cli_session_state.synced_message_count = 1;
    snapshot.cli_session_state.synced_input_len = 1;
    snapshot.cli_session_state.synced_input_hash = 4242;
    snapshot.cli_session_state.provider = "claude_cli".to_string();
    snapshot.cli_session_state.model = "sonnet".to_string();
    let json = serde_json::to_string(&snapshot).unwrap();
    let loaded: SessionSnapshot = serde_json::from_str(&json).unwrap();

    let restored = InteractiveSession::from_snapshot(loaded, HarnessConfig::for_project(&dir));
    assert_eq!(restored.session_id(), "codebox-rig-repl-77");
    assert_eq!(restored.bridge_chat_key(), "codebox-rig-repl-77-2");
    assert_eq!(restored.project_dir(), moved.as_path());
    assert_eq!(restored.config().provider.provider, "bridge");
    assert_eq!(
        restored.config().provider.model,
        session.config().provider.model
    );
    assert_eq!(restored.permission_mode(), PermissionMode::ReadOnly);
    assert!(restored.bridge_settings().nudge_enabled);
    assert_eq!(restored.bridge_settings().port, 7999);
    assert_eq!(restored.history_len(), 1);
    assert_eq!(restored.prompts_completed, 3);
    assert_eq!(restored.total_guardrail_interventions, 2);
    assert_eq!(restored.total_prompt_tokens, 8_500);
    assert_eq!(restored.total_completion_tokens, 1_500);
    assert_eq!(restored.total_session_tokens(), 10_000);
    assert_eq!(restored.context_tokens, 4_200);
    assert_eq!(restored.context_window_tokens(), 1_000_000);
    assert_eq!(restored.compaction_threshold_tokens(), 200_000);
    assert_eq!(
        restored
            .cli_session_state_snapshot()
            .resume_session_id
            .as_deref(),
        Some("claude-sess-99")
    );
    assert_eq!(
        restored.cli_session_state_snapshot().synced_input_hash,
        4242
    );
    assert_eq!(restored.touched_files, vec!["crates/a.rs".to_string()]);
    assert_eq!(restored.trace_out(), Some(trace.as_path()));
    assert_eq!(
        restored.snapshot().started_at,
        session.snapshot().started_at
    );
}

#[test]
fn a_fresh_session_snapshot_has_no_history_and_generation_one() {
    let dir = scratch_dir("fresh");
    let session =
        InteractiveSession::new("codebox-rig-repl-1", HarnessConfig::for_project(&dir), None);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.session_id, "codebox-rig-repl-1");
    assert_eq!(snapshot.chat_generation, 1);
    assert!(snapshot.history.is_empty());
    assert_eq!(snapshot.trace_out, None);
    assert_eq!(snapshot.permission_mode, None);
}
