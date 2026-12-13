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
            s == wanted || serde_json::from_str::<Value>(s).is_ok_and(|inner| inner.is_object() && holds_string(&inner, wanted))
        }
        Value::Array(items) => items.iter().any(|v| holds_string(v, wanted)),
        Value::Object(map) => map.values().any(|v| holds_string(v, wanted)),
        _ => false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_tool_reply_is_checked_by_the_bridge_and_taken_intact() {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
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
        })
        .await
        .unwrap(),
    );
    let bridge = driver.base_url();
    let request_file = driver.request_file();
    let tools: Vec<ToolDefinition> = harness_tool_definitions();
    let turn = {
        let driver = Arc::clone(&driver);
        tokio::spawn(async move { driver.next_turn("system", &[Message::user("add a regex")], &tools).await })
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
            submit(json!({"bridge": bridge, "turn_id": turn_id, "text": "Editing.",
                          "tool_calls": [{"name": "write_file", "arguments": "path=a.rs"}]}))
        })
        .await
        .unwrap()
    };
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(refused["content"][0]["text"].as_str().unwrap().contains("needs `arguments` as a JSON object"), "{refused}");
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
    assert!(holds_string(&call, &code), "the code did not arrive intact: {call}");
    let log = std::fs::read_to_string(dir.join(".codebox/bridge/bridge.log")).unwrap();
    assert!(log.contains("POST reply refused") && log.contains("reply taken from HTTP POST"), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}
