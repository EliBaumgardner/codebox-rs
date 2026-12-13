//! A local MCP server (stdio, newline-delimited JSON-RPC 2.0) that the Gemini desktop app runs,
//! so the model hands a `codebox-rig` bridge turn its reply through a tool call. The tool's
//! arguments arrive as structured data, so a reply carrying a large code edit needs no
//! hand-escaped JSON, and the bridge's verdict comes back as the tool's result: a reply the
//! bridge rejects is corrected by the model in the same task.
//!
//! `submit_reply` posts to the bridge's `POST /turn/<turn_id>/reply` on the loopback address the
//! turn's message names. Gemini's sandbox for local MCP servers allows loopback connections.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub const SERVER_NAME: &str = "codebox-bridge";
pub const TOOL_NAME: &str = "submit_reply";
const DEFAULT_PROTOCOL_VERSION: &str = "2025-06-18";
/// Gemini ends a tool call after about 25 seconds; the bridge answers in milliseconds.
const BRIDGE_IO_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;

fn tool_definition() -> Value {
    json!({
        "name": TOOL_NAME,
        "description": "Hand codebox-rig your reply to one bridge turn. Call it once per turn, with the bridge address and turn_id copied from the turn's message. The result says whether codebox-rig took the reply; if it reports an error, fix what it names and call again. Do not answer the turn as done until a call succeeds.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "bridge": {
                    "type": "string",
                    "description": "The bridge address from the turn's message, such as 127.0.0.1:7878."
                },
                "turn_id": {
                    "type": "string",
                    "description": "The turn id from the turn's message, copied verbatim."
                },
                "text": {
                    "type": "string",
                    "description": "A one-line note while tool_calls asks for more, or the full answer for the user when tool_calls is empty."
                },
                "tool_calls": {
                    "type": "array",
                    "description": "The workspace tools codebox-rig should run, using exactly the tool names and parameter schemas from the request file. Empty when text is the final answer.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "id": {"type": "string"},
                            "name": {"type": "string"},
                            "arguments": {"type": "object"}
                        },
                        "required": ["name", "arguments"]
                    }
                }
            },
            "required": ["bridge", "turn_id", "text", "tool_calls"]
        },
        "annotations": {
            "title": "Submit codebox-rig reply",
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }
    })
}

/// Answers one JSON-RPC message; `None` for a notification, which gets no answer.
pub fn handle_message(message: &Value) -> Option<Value> {
    let id = message.get("id").cloned()?;
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let result = match method {
        "initialize" => {
            let version = message
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_PROTOCOL_VERSION);
            json!({
                "protocolVersion": version,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION")}
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools": [tool_definition()]}),
        "tools/call" => {
            let name = message.pointer("/params/name").and_then(Value::as_str).unwrap_or("");
            if name != TOOL_NAME {
                return Some(error_response(id, -32602, &format!("unknown tool `{name}`")));
            }
            let arguments = message.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            let (text, is_error) = match submit_reply(&arguments) {
                Ok(text) => (text, false),
                Err(text) => (text, true),
            };
            json!({"content": [{"type": "text", "text": text}], "isError": is_error})
        }
        _ => return Some(error_response(id, -32601, &format!("method `{method}` not found"))),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Checks the arguments, posts the reply to the bridge and turns its answer into the tool's
/// text: `Ok` when the bridge took the reply, `Err` with what to fix otherwise.
pub fn submit_reply(arguments: &Value) -> Result<String, String> {
    let field = |name: &str| arguments.get(name).and_then(Value::as_str).map(str::trim);
    let bridge = field("bridge").filter(|s| !s.is_empty()).ok_or("`bridge` is missing: copy the bridge address from the turn's message")?;
    let turn_id = field("turn_id").filter(|s| !s.is_empty()).ok_or("`turn_id` is missing: copy it from the turn's message")?;
    let addr = loopback_address(bridge)?;
    if !turn_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("`turn_id` `{turn_id}` is not a turn id; copy it verbatim from the turn's message"));
    }
    let body = json!({
        "turn_id": turn_id,
        "text": arguments.get("text").cloned().unwrap_or(json!("")),
        "tool_calls": arguments.get("tool_calls").cloned().unwrap_or(json!([])),
    })
    .to_string();
    let (status, response) = post(addr, &format!("/turn/{turn_id}/reply"), &body)
        .map_err(|e| format!("could not reach the codebox-rig bridge at {addr}: {e}. Check the bridge address in the turn's message; if it is right, codebox-rig is no longer waiting for this turn"))?;
    if status == 200 {
        return Ok(format!("codebox-rig took the reply for {turn_id}."));
    }
    let detail = serde_json::from_str::<Value>(&response)
        .ok()
        .map(|v| v.to_string())
        .unwrap_or(response);
    Err(format!("codebox-rig did not take the reply for {turn_id} (HTTP {status}): {detail}"))
}

/// Accepts `127.0.0.1:<port>`, `localhost:<port>` or either with `http://`; anything that is not
/// the loopback interface is refused, so the tool cannot be pointed at another host.
fn loopback_address(bridge: &str) -> Result<SocketAddr, String> {
    let hostport = bridge
        .trim_start_matches("http://")
        .split('/')
        .next()
        .unwrap_or("");
    let (host, port) = hostport
        .rsplit_once(':')
        .ok_or_else(|| format!("`bridge` `{bridge}` has no port; copy it from the turn's message"))?;
    let port: u16 = port
        .parse()
        .map_err(|_| format!("`bridge` `{bridge}` has no valid port"))?;
    match host {
        "127.0.0.1" | "localhost" => Ok(SocketAddr::from(([127, 0, 0, 1], port))),
        _ => Err(format!("`bridge` `{bridge}` is not a loopback address; the bridge only listens on 127.0.0.1")),
    }
}

fn post(addr: SocketAddr, path: &str, body: &str) -> std::io::Result<(u16, String)> {
    let mut stream = TcpStream::connect_timeout(&addr, BRIDGE_IO_TIMEOUT)?;
    stream.set_read_timeout(Some(BRIDGE_IO_TIMEOUT))?;
    stream.set_write_timeout(Some(BRIDGE_IO_TIMEOUT))?;
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes())?;
    let mut raw = Vec::new();
    stream.take(MAX_RESPONSE_BYTES).read_to_end(&mut raw)?;
    let raw = String::from_utf8_lossy(&raw);
    let (head, response_body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| std::io::Error::other("the bridge sent no HTTP status"))?;
    Ok((status, response_body.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    /// A one-request bridge stand-in: answers `status` and `body`, hands back what it was sent.
    fn fake_bridge(status: u16, body: &'static str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = vec![0u8; 65536];
            let mut got = Vec::new();
            loop {
                let n = stream.read(&mut buf).unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got);
                if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                    let len: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .unwrap()
                        .parse()
                        .unwrap();
                    if rest.len() >= len {
                        break;
                    }
                }
            }
            write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        (addr, handle)
    }

    fn call(arguments: Value) -> Value {
        handle_message(&json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": {"name": TOOL_NAME, "arguments": arguments}
        }))
        .unwrap()
    }

    #[test]
    fn reply_with_code_reaches_the_bridge_as_valid_json() {
        let (addr, bridge) = fake_bridge(200, r#"{"status":"accepted"}"#);
        let code = "let re = Regex::new(r\"\\d+\").unwrap();\nprintln!(\"{}\", \"quoted\");";
        let answer = call(json!({
            "bridge": addr, "turn_id": "turn-1-2", "text": "Editing.",
            "tool_calls": [{"id": "call_1", "name": "write_file", "arguments": {"path": "a.rs", "content": code}}]
        }));

        assert_eq!(answer["result"]["isError"], false, "{answer}");
        let sent = bridge.join().unwrap();
        assert!(sent.starts_with("POST /turn/turn-1-2/reply HTTP/1.1"));
        let body: Value = serde_json::from_str(sent.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body["turn_id"], "turn-1-2");
        assert_eq!(body["tool_calls"][0]["arguments"]["content"], code);
    }

    #[test]
    fn bridge_rejection_is_the_tool_error_with_its_reason() {
        let (addr, _bridge) = fake_bridge(409, r#"{"error":"turn_id mismatch","expected":"turn-9-9","got":"turn-1-2"}"#);
        let answer = call(json!({"bridge": addr, "turn_id": "turn-1-2", "text": "x", "tool_calls": []}));

        assert_eq!(answer["result"]["isError"], true);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("HTTP 409") && text.contains("turn-9-9"), "{text}");
    }

    #[test]
    fn non_loopback_bridge_and_missing_turn_id_are_refused_without_a_connection() {
        let remote = call(json!({"bridge": "example.com:80", "turn_id": "turn-1-2", "text": "", "tool_calls": []}));
        assert_eq!(remote["result"]["isError"], true);
        assert!(remote["result"]["content"][0]["text"].as_str().unwrap().contains("loopback"));

        let missing = call(json!({"bridge": "127.0.0.1:7878", "text": "", "tool_calls": []}));
        assert!(missing["result"]["content"][0]["text"].as_str().unwrap().contains("turn_id"));
    }

    #[test]
    fn unreachable_bridge_is_reported_as_a_tool_error() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let answer = call(json!({"bridge": format!("127.0.0.1:{port}"), "turn_id": "turn-1-2", "text": "", "tool_calls": []}));

        assert_eq!(answer["result"]["isError"], true);
        assert!(answer["result"]["content"][0]["text"].as_str().unwrap().contains("could not reach"));
    }

    #[test]
    fn handshake_lists_the_tool_and_ignores_notifications() {
        let init = handle_message(&json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}})).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert!(handle_message(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        let list = handle_message(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        assert_eq!(list["result"]["tools"][0]["name"], TOOL_NAME);
        let unknown = handle_message(&json!({"jsonrpc": "2.0", "id": 3, "method": "resources/list"})).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }
}
