use codebox_rig_adapter::config::HarnessConfig;
use codebox_rig_adapter::{BridgeSettings, InteractiveSession, run_nudge_command};
use std::path::PathBuf;

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codebox-chat-key-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn chat_key_is_session_id_and_generation_and_clear_starts_a_new_one() {
    let dir = scratch_dir("session");
    let mut session = InteractiveSession::new(
        "codebox-rig-repl-42",
        HarnessConfig::for_project(&dir),
        None,
    );
    assert_eq!(session.bridge_chat_key(), "codebox-rig-repl-42-1");
    assert_eq!(session.bridge_chat_key(), "codebox-rig-repl-42-1");
    session.clear_history();
    assert_eq!(session.bridge_chat_key(), "codebox-rig-repl-42-2");
    session.clear_history();
    assert_eq!(session.bridge_chat_key(), "codebox-rig-repl-42-3");
}

#[test]
fn bridge_config_carries_the_chat_key() {
    let dir = scratch_dir("config");
    let cfg = BridgeSettings::from_env().to_config(&dir, "gemini-4-neon", "key-7");
    assert_eq!(cfg.chat_key, "key-7");
    assert_eq!(cfg.model, "gemini-4-neon");
}

#[tokio::test]
async fn nudge_command_receives_the_chat_key() {
    let dir = scratch_dir("nudge");
    let out = dir.join("seen.txt");
    let cmd = format!(
        "printf '%s|%s' \"$CODEBOX_BRIDGE_TURN_ID\" \"$CODEBOX_BRIDGE_CHAT_KEY\" > '{}'",
        out.display()
    );
    run_nudge_command(
        &cmd,
        "turn-1",
        "chat-abc",
        "http://127.0.0.1:1",
        &dir.join("request.json"),
        &dir.join("response.json"),
        "gemini-4-neon",
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "turn-1|chat-abc");
}
