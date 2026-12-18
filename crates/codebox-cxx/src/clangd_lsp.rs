//! Persistent async JSON-RPC 2.0 `clangd` LSP client for Phase 3 `NativeCxxBackend`.

use crate::{BackendError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LspLocation {
    pub file: PathBuf,
    pub line: usize,
    pub character: usize,
}

pub struct ClangdClient {
    _child: Mutex<Child>,
    stdin: Mutex<ChildStdin>,
    stdout: Mutex<BufReader<ChildStdout>>,
    next_id: AtomicI64,
    root_dir: PathBuf,
}

impl ClangdClient {
    pub async fn spawn(
        root_dir: impl Into<PathBuf>,
        compile_commands_dir: Option<&Path>,
    ) -> Result<Self> {
        let root_dir = root_dir.into();
        let mut cmd = Command::new("clangd");
        cmd.arg("--log=error")
            .arg("--background-index=false")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        if let Some(cc_dir) = compile_commands_dir {
            cmd.arg(format!("--compile-commands-dir={}", cc_dir.display()));
        }

        let mut child = cmd.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| BackendError::Parse("failed to open clangd stdin".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| BackendError::Parse("failed to open clangd stdout".into()))?;

        let client = Self {
            _child: Mutex::new(child),
            stdin: Mutex::new(stdin),
            stdout: Mutex::new(BufReader::new(stdout)),
            next_id: AtomicI64::new(1),
            root_dir,
        };
        client.initialize().await?;
        Ok(client)
    }

    fn path_to_uri(path: &Path) -> String {
        format!("file://{}", path.display())
    }

    fn uri_to_path(uri: &str) -> PathBuf {
        PathBuf::from(uri.strip_prefix("file://").unwrap_or(uri))
    }

    async fn send_raw(&self, payload: &Value) -> Result<()> {
        let body =
            serde_json::to_string(payload).map_err(|e| BackendError::Parse(e.to_string()))?;
        let header = format!("Content-Length: {}\r\n\r\n", body.len());
        let mut stdin = self.stdin.lock().await;
        stdin.write_all(header.as_bytes()).await?;
        stdin.write_all(body.as_bytes()).await?;
        stdin.flush().await?;
        Ok(())
    }

    async fn read_response(&self, expected_id: i64) -> Result<Value> {
        let mut stdout = self.stdout.lock().await;
        loop {
            let mut content_len: Option<usize> = None;
            loop {
                let mut line = String::new();
                let n = stdout.read_line(&mut line).await?;
                if n == 0 {
                    return Err(BackendError::Parse(
                        "clangd closed stdout unexpectedly".into(),
                    ));
                }
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    break;
                }
                if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                    content_len = rest.trim().parse::<usize>().ok();
                }
            }
            let len = content_len
                .ok_or_else(|| BackendError::Parse("missing Content-Length from clangd".into()))?;
            let mut buf = vec![0u8; len];
            stdout.read_exact(&mut buf).await?;
            let msg: Value =
                serde_json::from_slice(&buf).map_err(|e| BackendError::Parse(e.to_string()))?;
            if msg.get("id").and_then(Value::as_i64) == Some(expected_id) {
                if let Some(err) = msg.get("error") {
                    return Err(BackendError::Parse(format!("clangd error: {err}")));
                }
                return Ok(msg.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.send_raw(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .await?;
        self.read_response(id).await
    }

    async fn notify(&self, method: &str, params: Value) -> Result<()> {
        self.send_raw(&json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        }))
        .await
    }

    async fn initialize(&self) -> Result<()> {
        let root_uri = Self::path_to_uri(&self.root_dir);
        let _ = self
            .request(
                "initialize",
                json!({
                    "processId": std::process::id(),
                    "rootUri": root_uri,
                    "capabilities": {}
                }),
            )
            .await?;
        self.notify("initialized", json!({})).await
    }

    pub async fn open_document(&self, file: &Path) -> Result<()> {
        let text = tokio::fs::read_to_string(file).await?;
        self.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": Self::path_to_uri(file),
                    "languageId": "cpp",
                    "version": 1,
                    "text": text
                }
            }),
        )
        .await
    }

    pub async fn references(
        &self,
        file: &Path,
        line_1_based: usize,
        character: usize,
    ) -> Result<Vec<LspLocation>> {
        self.open_document(file).await?;
        let res = self
            .request(
                "textDocument/references",
                json!({
                    "textDocument": { "uri": Self::path_to_uri(file) },
                    "position": {
                        "line": line_1_based.saturating_sub(1),
                        "character": character
                    },
                    "context": { "includeDeclaration": false }
                }),
            )
            .await?;

        let mut locs = Vec::new();
        if let Some(arr) = res.as_array() {
            for item in arr {
                if let (Some(uri), Some(pos)) = (
                    item.get("uri").and_then(Value::as_str),
                    item.get("range").and_then(|r| r.get("start")),
                ) {
                    locs.push(LspLocation {
                        file: Self::uri_to_path(uri),
                        line: pos.get("line").and_then(Value::as_u64).unwrap_or(0) as usize + 1,
                        character: pos.get("character").and_then(Value::as_u64).unwrap_or(0)
                            as usize,
                    });
                }
            }
        }
        Ok(locs)
    }

    pub async fn shutdown(&self) -> Result<()> {
        let _ = self.request("shutdown", Value::Null).await;
        let _ = self.notify("exit", Value::Null).await;
        Ok(())
    }
}
