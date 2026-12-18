//! A bridge turn answered through the codebox-bridge MCP tool, as Neon answers it from the
//! Gemini app: a reply the bridge refuses comes back as the tool's error and leaves the turn
//! open, and the corrected reply, carrying code full of quotes and backslashes, is taken intact.

use codebox_rig_adapter::{BridgeConfig, BridgeDriver, ModelTurnDriver, harness_tool_definitions};
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::Message;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn submit(arguments: Value) -> Value {
    codebox_bridge_mcp::handle_message(&json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "submit_reply", "arguments": arguments}
    }))
    .unwrap()["result"]
        .clone()
}

/// Whether `value` holds `wanted` as a string anywhere, either directly or inside a string that
/// is itself JSON (tool arguments may be carried serialized).
fn holds_string(value: &Value, wanted: &str) -> bool {
    match value {
        Value::String(s) => {
            s == wanted
                || serde_json::from_str::<Value>(s)
                    .is_ok_and(|inner| inner.is_object() && holds_string(&inner, wanted))
        }
        Value::Array(items) => items.iter().any(|v| holds_string(v, wanted)),
        Value::Object(map) => map.values().any(|v| holds_string(v, wanted)),
        _ => false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_tool_reply_is_checked_by_the_bridge_and_taken_intact() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("codebox_bridge_mcp_{stamp}"));
    let driver = Arc::new(
        BridgeDriver::start(BridgeConfig {
            port: 0,
            bridge_dir: dir.join(".codebox/bridge"),
            model: "gemini-4-neon".into(),
            chat_key: "test-chat".into(),
            timeout_secs: 20,
            nudge_cmd: None,
            nudge_delay_ms: 0,
            stall_secs: 0,
            chain_secs: 0,
            publish_cmd: None,
        })
        .await
        .unwrap(),
    );
    let bridge = driver.base_url();
    let request_file = driver.request_file();
    let tools: Vec<ToolDefinition> = harness_tool_definitions();
    let turn = {
        let driver = Arc::clone(&driver);
        tokio::spawn(async move {
            driver
                .next_turn("system", &[Message::user("add a regex")], &tools)
                .await
        })
    };
    let turn_id = loop {
        tokio::time::sleep(Duration::from_millis(20)).await;
        if let Ok(raw) = std::fs::read_to_string(&request_file) {
            let request: Value = serde_json::from_str(&raw).unwrap();
            break request["turn_id"].as_str().unwrap().to_string();
        }
    };

    let refused = {
        let (bridge, turn_id) = (bridge.clone(), turn_id.clone());
        tokio::task::spawn_blocking(move || {
            submit(
                json!({"bridge": bridge, "turn_id": turn_id, "text": "Editing.",
                          "tool_calls": [{"name": "write_file", "arguments": "path=a.rs"}]}),
            )
        })
        .await
        .unwrap()
    };
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(
        refused["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("needs `arguments` as a JSON object"),
        "{refused}"
    );
    assert!(!turn.is_finished());

    let code = "fn re() -> Regex {\n    Regex::new(r\"^\\s*\\\"(\\d+)\\\"$\").unwrap() // \"quoted\" \\ backslash\n}\n".repeat(40);
    let taken = {
        let (bridge, turn_id, code) = (bridge.clone(), turn_id.clone(), code.clone());
        tokio::task::spawn_blocking(move || {
            submit(json!({"bridge": bridge, "turn_id": turn_id, "text": "Editing.",
                          "tool_calls": [{"id": "call_1", "name": "write_file", "arguments": {"path": "a.rs", "content": code}}]}))
        })
        .await
        .unwrap()
    };
    assert_eq!(taken["isError"], false, "{taken}");

    let reply = turn.await.unwrap().unwrap();
    assert_eq!(reply.tool_calls.len(), 1);
    let call = serde_json::to_value(&reply.tool_calls[0]).unwrap();
    assert!(
        holds_string(&call, &code),
        "the code did not arrive intact: {call}"
    );
    let log = std::fs::read_to_string(dir.join(".codebox/bridge/bridge.log")).unwrap();
    assert!(
        log.contains("POST reply refused") && log.contains("reply taken from HTTP POST"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Starts a driver whose nudge command records each nudged turn id in `nudges.txt`.
async fn recording_driver(name: &str, chain_secs: u64) -> (std::path::PathBuf, Arc<BridgeDriver>) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("codebox_bridge_mcp_{name}_{stamp}"));
    let driver = BridgeDriver::start(BridgeConfig {
        port: 0,
        bridge_dir: dir.join(".codebox/bridge"),
        model: "gemini-4-neon".into(),
        chat_key: "test-chat".into(),
        timeout_secs: 20,
        nudge_cmd: Some(
            r#"printf '%s\n' "$CODEBOX_BRIDGE_TURN_ID" >> "$(dirname "$CODEBOX_BRIDGE_REQUEST_FILE")/nudges.txt""#.into(),
        ),
        nudge_delay_ms: 0,
        stall_secs: 0,
        chain_secs,
        publish_cmd: None,
    })
    .await
    .unwrap();
    (dir, Arc::new(driver))
}

async fn nudged_turn_id(dir: &std::path::Path) -> String {
    loop {
        tokio::time::sleep(Duration::from_millis(20)).await;
        if let Ok(nudged) = std::fs::read_to_string(dir.join(".codebox/bridge/nudges.txt"))
            && let Some(turn_id) = nudged.lines().next()
        {
            return turn_id.to_string();
        }
    }
}

async fn submit_blocking(arguments: Value) -> Value {
    tokio::task::spawn_blocking(move || submit(arguments))
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn turn_after_a_tool_run_reaches_the_reply_tool_without_a_nudge() {
    let (dir, driver) = recording_driver("chain", 5).await;
    let bridge = driver.base_url();
    let tools: Vec<ToolDefinition> = harness_tool_definitions();
    let request = {
        let (driver, tools) = (Arc::clone(&driver), tools.clone());
        tokio::spawn(async move {
            let asks = driver
                .next_turn("system", &[Message::user("find render")], &tools)
                .await
                .unwrap();
            assert_eq!(asks.tool_calls.len(), 1);
            tokio::time::sleep(Duration::from_millis(300)).await;
            driver
                .next_turn("system", &[Message::user("find render")], &tools)
                .await
                .unwrap()
        })
    };
    let first_id = nudged_turn_id(&dir).await;

    let taken = submit_blocking(json!({"bridge": bridge, "turn_id": first_id, "text": "Searching.",
        "tool_calls": [{"id": "call_1", "name": "search_files", "arguments": {"pattern": "render"}}]}))
    .await;
    assert_eq!(taken["isError"], false, "{taken}");
    let told = taken["content"][0]["text"].as_str().unwrap();
    let second_id = told
        .split_once(codebox_bridge_mcp::NEXT_TURN_MARKER)
        .and_then(|(_, rest)| rest.split_once(','))
        .map(|(turn_id, _)| turn_id.to_string())
        .unwrap_or_else(|| panic!("the tool named no next turn: {told}"));
    assert!(
        told.contains(&driver.request_file().display().to_string()),
        "{told}"
    );
    let on_file: Value =
        serde_json::from_str(&std::fs::read_to_string(driver.request_file()).unwrap()).unwrap();
    assert_eq!(on_file["turn_id"], second_id.as_str());

    let done = submit_blocking(
        json!({"bridge": bridge, "turn_id": second_id, "text": "Found it.", "tool_calls": []}),
    )
    .await;
    assert_eq!(
        done["content"][0]["text"],
        format!("codebox-rig took the reply for {second_id}.")
    );
    assert_eq!(request.await.unwrap().text, "Found it.");

    let nudged = std::fs::read_to_string(dir.join(".codebox/bridge/nudges.txt")).unwrap();
    assert_eq!(
        nudged.lines().collect::<Vec<_>>(),
        [first_id.as_str()],
        "two turns, one nudge"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn tool_run_longer_than_the_wait_leaves_the_next_turn_to_a_nudge() {
    let (dir, driver) = recording_driver("chain_slow", 1).await;
    let bridge = driver.base_url();
    let tools: Vec<ToolDefinition> = harness_tool_definitions();
    let request = {
        let (driver, tools) = (Arc::clone(&driver), tools.clone());
        tokio::spawn(async move {
            driver
                .next_turn("system", &[Message::user("find render")], &tools)
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(1600)).await;
            driver
                .next_turn("system", &[Message::user("find render")], &tools)
                .await
                .unwrap()
        })
    };
    let first_id = nudged_turn_id(&dir).await;

    let taken = submit_blocking(json!({"bridge": bridge, "turn_id": first_id, "text": "Searching.",
        "tool_calls": [{"id": "call_1", "name": "search_files", "arguments": {"pattern": "render"}}]}))
    .await;
    assert_eq!(
        taken["content"][0]["text"],
        format!("codebox-rig took the reply for {first_id}.")
    );

    let second_id = loop {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let nudged = std::fs::read_to_string(dir.join(".codebox/bridge/nudges.txt")).unwrap();
        if let Some(turn_id) = nudged.lines().nth(1) {
            break turn_id.to_string();
        }
    };
    submit_blocking(
        json!({"bridge": bridge, "turn_id": second_id, "text": "Found it.", "tool_calls": []}),
    )
    .await;
    assert_eq!(request.await.unwrap().text, "Found it.");
    let _ = std::fs::remove_dir_all(&dir);
}
