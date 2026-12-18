//! Runs the codebox-rig bridge MCP server on stdin/stdout. Gemini's Local MCP setting starts it;
//! install it outside `~/Documents` (`scripts/install-bridge-mcp.sh` copies it to `~/.local/bin`),
//! where Gemini's default sandbox may block it.
//!
//! Every launch and every message is traced to stderr, which Gemini's "View logs" shows, and to
//! `~/.local/state/codebox-bridge-mcp/trace.log` (inside the `~/.local` tree Gemini's default
//! sandbox allows), so a failed registration shows whether Gemini started the server and what
//! it asked.

use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const TRACE_MAX_BYTES: u64 = 512 * 1024;

fn trace_path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".local/state/codebox-bridge-mcp/trace.log"))
}

fn trace(line: &str) {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let entry = format!("{ms} pid={} {line}", std::process::id());
    eprintln!("codebox-bridge-mcp: {entry}");
    let Some(path) = trace_path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > TRACE_MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_extension("log.old"));
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{entry}");
    }
}

fn summary(message: &Value) -> String {
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("(response)");
    let id = message
        .get("id")
        .map(Value::to_string)
        .unwrap_or_else(|| "-".into());
    let tool = message
        .pointer("/params/name")
        .and_then(Value::as_str)
        .unwrap_or("");
    format!("recv method={method} id={id} {tool}")
        .trim_end()
        .to_string()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cwd = std::env::current_dir()
        .map(|d| d.display().to_string())
        .unwrap_or_default();
    trace(&format!("started args={args:?} cwd={cwd}"));
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = match line {
            Ok(line) => line,
            Err(err) => {
                trace(&format!("stdin error: {err}"));
                break;
            }
        };
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(message) => {
                trace(&summary(&message));
                codebox_bridge_mcp::handle_message(&message)
            }
            Err(err) => {
                trace(&format!(
                    "unparsable line ({err}): {}",
                    line.chars().take(200).collect::<String>()
                ));
                Some(json!({
                    "jsonrpc": "2.0", "id": null,
                    "error": {"code": -32700, "message": format!("parse error: {err}")}
                }))
            }
        };
        if let Some(answer) = answer {
            let outcome = if answer.get("error").is_some() {
                format!("error {}", answer["error"])
            } else if answer.pointer("/result/isError") == Some(&Value::Bool(true)) {
                format!(
                    "tool error {}",
                    answer
                        .pointer("/result/content/0/text")
                        .cloned()
                        .unwrap_or_default()
                )
            } else if answer
                .pointer("/result/content/0/text")
                .and_then(Value::as_str)
                .is_some_and(|text| text.contains(codebox_bridge_mcp::NEXT_TURN_MARKER))
            {
                "ok, handed the next turn".to_string()
            } else {
                "ok".to_string()
            };
            trace(&format!(
                "send id={} {outcome}",
                answer.get("id").map(Value::to_string).unwrap_or_default()
            ));
            if writeln!(stdout, "{answer}")
                .and_then(|_| stdout.flush())
                .is_err()
            {
                trace("stdout closed");
                break;
            }
        }
    }
    trace("stdin closed, exiting");
}
