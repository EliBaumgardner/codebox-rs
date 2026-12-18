//! Native tool calls for the `claude` CLI.
//!
//! The text protocol (`<tool_calls>[...]</tool_calls>` in a reply, results sent back as `[TOOL_RESULT]` text)
//! gives Claude its tools in a format it was not trained on and nothing that ends its reply at the call. On
//! 2026-12-18 sonnet went on after its call block in 7 of 20 benchmark runs, in 5 of them writing the tools'
//! results itself, and once wrote its trained `<invoke>` markup about 5,900 tokens long; in the owner's own
//! session a reply that was only `<invoke_placeholder>` tags reached the screen. With native tools the API
//! ends the message at the call (`stop_reason: tool_use`), so no reply can carry a result the harness did not
//! send.
//!
//! One `claude -p` process runs per run of model steps. Its only tools are the workspace tools, served by an
//! MCP server inside the harness on a loopback address with a random path. When a message ends at its calls,
//! the step returns them to the kernel, which runs them as it runs every call; the next step hands the
//! kernel's results to the tool calls the CLI is waiting on, and reads the next message from the same
//! process. When the kernel offers other tools from one step to the next (a turn that only talks starts with
//! `load_tools` alone), the server serves the new set and says so (`notifications/tools/list_changed`) on the
//! event stream that carries the first result, and the CLI fetches the tools again before its next request. A
//! final answer ends the process, and the next turn resumes its session with `--resume`, as the text protocol
//! does; the tools are not part of what a resume must match, since the API takes them with each request. A
//! step the waiting process cannot continue (another system prompt or model, or a conversation that no longer
//! ends with its calls and their results) ends it, and since its session then records the calls as failed,
//! the step starts a new session from the whole conversation.

use crate::TraceToolCall;
use crate::cli_driver::{
    CliSessionState, claude_env_remove, claude_env_set, hash_messages_prefix, hash_str,
    render_delta_messages, render_turn_prompt_with_system, resume_point, short_tool_description,
};
use crate::model_driver::ModelTurnResponse;
use anyhow::{Context, Result, anyhow};
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::{AssistantContent, Message, ToolResultContent, UserContent};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, Hasher};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

/// The MCP server's name: the CLI shows its tools as `mcp__codebox__<tool>`.
const SERVER: &str = "codebox";
const TOOL_PREFIX: &str = "mcp__codebox__";
/// The provider name the session state records, as the text protocol's backend does.
const PROVIDER: &str = "claude_cli";
/// A comment sent on a waiting tool call's event stream, so the CLI's HTTP client does not give up on a tool
/// the kernel takes minutes to run.
const KEEPALIVE: Duration = Duration::from_secs(15);
/// How long a finished process is given to exit after its result.
const EXIT_GRACE: Duration = Duration::from_secs(10);
const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
const STDERR_TAIL: usize = 8 * 1024;

/// The CLI could not reach the harness's tool server, so the step can go by the text protocol instead.
#[derive(Debug)]
struct Unavailable(String);

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Unavailable {}

/// Whether `err` says the native tools could not be used, rather than that the step failed.
pub(crate) fn is_unavailable(err: &anyhow::Error) -> bool {
    err.downcast_ref::<Unavailable>().is_some()
}

/// One model step as the driver is asked for it.
pub(crate) struct Step<'a> {
    pub model: Option<&'a str>,
    pub timeout: Duration,
    pub state: &'a Arc<Mutex<CliSessionState>>,
    pub system_prompt: &'a str,
    pub messages: &'a [Message],
    pub tools: &'a [ToolDefinition],
}

pub(crate) struct NativeClaude {
    binary: String,
    live: tokio::sync::Mutex<Option<Live>>,
}

/// A tool call the CLI made to the harness's server, waiting for its result.
struct ToolRequest {
    name: String,
    arguments: Value,
    reply: oneshot::Sender<Answer>,
}

/// A tool call's result, and whether the server's tools changed since the CLI last listed them.
struct Answer {
    text: String,
    is_error: bool,
    tools_changed: bool,
}

/// A `claude` process waiting for the results of the calls its last message made.
struct Live {
    child: Child,
    events: mpsc::UnboundedReceiver<Value>,
    requests: mpsc::UnboundedReceiver<ToolRequest>,
    /// Calls the CLI has made that the next step answers.
    held: Vec<ToolRequest>,
    /// Events read while answering calls that belong to the next message.
    pending: VecDeque<Value>,
    /// The calls of the last message, as the kernel was given them.
    awaiting: Vec<TraceToolCall>,
    /// `messages.len()` when the last message was returned, and the hash of those messages.
    base_len: usize,
    base_hash: u64,
    key: u64,
    /// The tools the server serves, and their hash.
    tools: Arc<Mutex<Value>>,
    tools_hash: u64,
    session_id: Option<String>,
    server: tokio::task::JoinHandle<()>,
    stderr: Arc<Mutex<String>>,
}

impl Drop for Live {
    fn drop(&mut self) {
        self.server.abort();
        let _ = self.child.start_kill();
    }
}

/// One message read from the CLI.
struct Reply {
    text: String,
    calls: Vec<TraceToolCall>,
    /// Uncached input, cache writes, cache reads, output.
    usage: [u64; 4],
    /// The message ended at its calls; otherwise it was the final answer and the process has ended.
    awaits_results: bool,
}

impl NativeClaude {
    pub(crate) fn new(binary: String) -> Self {
        Self {
            binary,
            live: tokio::sync::Mutex::new(None),
        }
    }

    pub(crate) async fn turn(&self, step: Step<'_>) -> Result<ModelTurnResponse> {
        let tools = mcp_tools(step.tools);
        let tools_hash = hash_str(&tools.to_string());
        let model = step.model.unwrap_or("");
        let key = hash_str(&format!("{}\0{model}", step.system_prompt));
        let mut slot = self.live.lock().await;

        if let Some(live) = slot.as_mut() {
            if let Some(results) = continuation(live, key, step.messages) {
                let tools_changed = live.tools_hash != tools_hash;
                if tools_changed {
                    *lock(&live.tools) = tools.clone();
                    live.tools_hash = tools_hash;
                }
                let reply = match live.answer(results, tools_changed, step.timeout).await {
                    Ok(()) => live.read_message(step.timeout).await,
                    Err(err) => Err(err),
                };
                return match reply {
                    Ok(reply) => Ok(self.finish(&mut slot, reply, &step, key, true).await),
                    Err(err) => {
                        *slot = None;
                        lock(step.state).reset();
                        Err(err)
                    }
                };
            }
            // The conversation went another way than this process's calls, or a cancelled step left it without
            // its answer: its session records the calls as failed, so it is not resumed.
            *slot = None;
            lock(step.state).reset();
        }

        let resume = resume_point(&lock(step.state), PROVIDER, model, key, step.messages);
        let (prompt, resume_id) = match &resume {
            Some((sid, start)) => (
                render_delta_messages(&step.messages[*start..]),
                Some(sid.as_str()),
            ),
            None => (render_turn_prompt_with_system(None, step.messages), None),
        };
        let mut live = self.start(&step, &tools, key, &prompt, resume_id).await?;
        let reply = match live.read_message(step.timeout).await {
            Ok(reply) => reply,
            Err(err) if resume_id.is_some() && !is_unavailable(&err) => {
                // A session that cannot be resumed is started again from the whole conversation.
                drop(live);
                lock(step.state).reset();
                let prompt = render_turn_prompt_with_system(None, step.messages);
                live = self.start(&step, &tools, key, &prompt, None).await?;
                let reply = live.read_message(step.timeout).await?;
                *slot = Some(live);
                return Ok(self.finish(&mut slot, reply, &step, key, false).await);
            }
            Err(err) => return Err(err),
        };
        *slot = Some(live);
        Ok(self
            .finish(&mut slot, reply, &step, key, resume_id.is_some())
            .await)
    }

    /// Records the message in the session state, keeps the process while it waits for results, and turns the
    /// message into the step's response.
    async fn finish(
        &self,
        slot: &mut Option<Live>,
        reply: Reply,
        step: &Step<'_>,
        key: u64,
        resumed: bool,
    ) -> ModelTurnResponse {
        let session_id = slot.as_ref().and_then(|live| live.session_id.clone());
        if reply.awaits_results {
            if let Some(live) = slot.as_mut() {
                live.awaiting = reply.calls.clone();
                live.base_len = step.messages.len();
                live.base_hash = hash_messages_prefix(step.messages);
                live.key = key;
            }
        } else if let Some(mut live) = slot.take() {
            let _ = tokio::time::timeout(EXIT_GRACE, live.child.wait()).await;
        }
        let [input, cache_write, cache_read, output] = reply.usage;
        {
            let mut st = lock(step.state);
            st.last_cache_read_tokens = cache_read;
            st.last_cache_creation_tokens = cache_write;
            st.total_cache_read_tokens += cache_read;
            if resumed {
                st.resumed_steps += 1;
            } else {
                st.full_history_steps += 1;
            }
            if let Some(sid) = session_id {
                st.resume_session_id = Some(sid);
                st.system_prompt_hash = key;
                st.synced_input_len = step.messages.len();
                st.synced_input_hash = hash_messages_prefix(step.messages);
                st.provider = PROVIDER.to_string();
                st.model = step.model.unwrap_or("").to_string();
                let pushed = usize::from(!reply.text.is_empty() || !reply.calls.is_empty());
                st.synced_message_count = step.messages.len() + pushed;
            }
        }
        ModelTurnResponse {
            text: reply.text,
            tool_calls: reply.calls,
            prompt_tokens: input + cache_write + cache_read,
            completion_tokens: output,
            cache_read_tokens: cache_read,
            cache_creation_tokens: cache_write,
        }
    }

    /// Starts the tool server and a `claude` process given `prompt`.
    async fn start(
        &self,
        step: &Step<'_>,
        tools: &Value,
        key: u64,
        prompt: &str,
        resume_id: Option<&str>,
    ) -> Result<Live> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|err| Unavailable(format!("cannot open the tool server: {err}")))?;
        let port = listener
            .local_addr()
            .map_err(|err| Unavailable(format!("cannot open the tool server: {err}")))?
            .port();
        let path = format!("/mcp/{}", random_token());
        let (requests_tx, requests) = mpsc::unbounded_channel();
        let served = Arc::new(Mutex::new(tools.clone()));
        let server = tokio::spawn(serve(
            listener,
            path.clone(),
            Arc::clone(&served),
            requests_tx,
        ));
        let config = json!({
            "mcpServers": { SERVER: { "type": "http", "url": format!("http://127.0.0.1:{port}{path}") } }
        });

        let mut args: Vec<String> = [
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--tools",
            "",
            "--strict-mcp-config",
            "--mcp-config",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        args.push(config.to_string());
        args.extend(
            [
                "--allowedTools",
                &format!("mcp__{SERVER}"),
                "--disable-slash-commands",
                "--setting-sources",
                "",
                "--settings",
                "{\"disableAllHooks\":true}",
                "--permission-mode",
                "dontAsk",
                // The kernel bounds the steps of a turn; the CLI's own bound must not end it first.
                "--max-turns",
                "10000",
                "--system-prompt",
                step.system_prompt,
            ]
            .into_iter()
            .map(String::from),
        );
        if let Some(sid) = resume_id {
            args.extend(["--resume".to_string(), sid.to_string()]);
        }
        if let Some(model) = step.model.filter(|m| !m.trim().is_empty()) {
            args.extend(["--model".to_string(), model.to_string()]);
        }

        let mut cmd = Command::new(&self.binary);
        cmd.args(&args)
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for name in claude_env_remove() {
            cmd.env_remove(name);
        }
        for (name, value) in claude_env_set(false) {
            cmd.env(name, value);
        }
        // A tool call waits as long as the kernel takes to run it; the CLI must not cut it short, shorten its
        // output, or hide the tools behind a search.
        cmd.env("MCP_TOOL_TIMEOUT", "86400000")
            .env("MAX_MCP_OUTPUT_TOKENS", "1000000")
            .env("ENABLE_TOOL_SEARCH", "false");

        let mut child = cmd.spawn().with_context(|| {
            format!(
                "failed to spawn `{}` for `claude_cli` driver (ensure CLI is installed and on PATH)",
                self.binary
            )
        })?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(prompt.as_bytes())
                .await
                .with_context(|| format!("failed to write prompt to `{}` stdin", self.binary))?;
            stdin.shutdown().await.ok();
        }
        let (events_tx, events) = mpsc::unbounded_channel();
        if let Some(stdout) = child.stdout.take() {
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Ok(event) = serde_json::from_str::<Value>(&line)
                        && events_tx.send(event).is_err()
                    {
                        break;
                    }
                }
            });
        }
        let stderr = Arc::new(Mutex::new(String::new()));
        if let Some(mut pipe) = child.stderr.take() {
            let tail = Arc::clone(&stderr);
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    let mut tail = lock(&tail);
                    tail.push_str(&String::from_utf8_lossy(&buf[..n]));
                    if tail.len() > STDERR_TAIL {
                        let cut = tail.len() - STDERR_TAIL;
                        let cut = (cut..tail.len())
                            .find(|i| tail.is_char_boundary(*i))
                            .unwrap_or(cut);
                        tail.drain(..cut);
                    }
                }
            });
        }
        Ok(Live {
            child,
            events,
            requests,
            held: Vec::new(),
            pending: VecDeque::new(),
            awaiting: Vec::new(),
            base_len: 0,
            base_hash: 0,
            key,
            tools: served,
            tools_hash: hash_str(&tools.to_string()),
            session_id: None,
            server,
            stderr,
        })
    }
}

impl Live {
    fn ended(&self, when: &str) -> anyhow::Error {
        let stderr = lock(&self.stderr).trim().to_string();
        if stderr.is_empty() {
            anyhow!("claude CLI ended {when}")
        } else {
            anyhow!("claude CLI ended {when}: {stderr}")
        }
    }

    /// Answers the calls the last message made with the kernel's `results`; the first answer says the tools
    /// changed when they did.
    async fn answer(
        &mut self,
        mut results: HashMap<String, (String, bool)>,
        mut tools_changed: bool,
        timeout: Duration,
    ) -> Result<()> {
        let mut open = std::mem::take(&mut self.awaiting);
        for request in std::mem::take(&mut self.held) {
            reply(
                request,
                &mut open,
                &mut results,
                std::mem::take(&mut tools_changed),
            );
        }
        let deadline = Instant::now() + timeout;
        while !open.is_empty() {
            tokio::select! {
                request = self.requests.recv() => match request {
                    Some(request) => reply(request, &mut open, &mut results, std::mem::take(&mut tools_changed)),
                    None => return Err(self.ended("while its tool calls were answered")),
                },
                event = self.events.recv() => match event {
                    None => return Err(self.ended("before it asked for every result")),
                    Some(event) => {
                        // A new message or a result means the CLI went on without asking for the rest.
                        let next = event["type"] == "result"
                            || (event["type"] == "stream_event" && event["event"]["type"] == "message_start");
                        self.pending.push_back(event);
                        if next {
                            break;
                        }
                    }
                },
                _ = tokio::time::sleep_until(deadline) => {
                    return Err(anyhow!("claude CLI did not ask for its tool results within {}s", timeout.as_secs()));
                }
            }
        }
        Ok(())
    }

    /// Reads the CLI's next message.
    async fn read_message(&mut self, timeout: Duration) -> Result<Reply> {
        let mut text: Vec<String> = Vec::new();
        let mut calls: Vec<TraceToolCall> = Vec::new();
        let mut usage = [0u64; 4];
        let deadline = Instant::now() + timeout;
        loop {
            let event = match self.pending.pop_front() {
                Some(event) => event,
                None => tokio::select! {
                    event = self.events.recv() => match event {
                        Some(event) => event,
                        None => return Err(self.ended("before its reply was complete")),
                    },
                    request = self.requests.recv() => {
                        if let Some(request) = request {
                            self.held.push(request);
                        }
                        continue;
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        return Err(anyhow!("claude_cli CLI turn timed out after {}s", timeout.as_secs()));
                    }
                },
            };
            if let Some(sid) = event["session_id"].as_str().filter(|s| !s.is_empty()) {
                self.session_id = Some(sid.to_string());
            }
            match event["type"].as_str() {
                Some("system") if event["subtype"] == "init" => {
                    let connected = event["mcp_servers"].as_array().is_some_and(|servers| {
                        servers
                            .iter()
                            .any(|s| s["name"] == SERVER && s["status"] == "connected")
                    });
                    if !connected {
                        return Err(Unavailable(format!(
                            "the CLI did not connect to the tool server: {}",
                            event["mcp_servers"]
                        ))
                        .into());
                    }
                }
                Some("stream_event") => {
                    let inner = &event["event"];
                    match inner["type"].as_str() {
                        Some("message_start") => {
                            text.clear();
                            calls.clear();
                            let u = &inner["message"]["usage"];
                            usage = [
                                u["input_tokens"].as_u64().unwrap_or(0),
                                u["cache_creation_input_tokens"].as_u64().unwrap_or(0),
                                u["cache_read_input_tokens"].as_u64().unwrap_or(0),
                                u["output_tokens"].as_u64().unwrap_or(0),
                            ];
                        }
                        Some("message_delta") => {
                            if let Some(out) = inner["usage"]["output_tokens"].as_u64() {
                                usage[3] = out;
                            }
                            if inner["delta"]["stop_reason"] == "tool_use" && !calls.is_empty() {
                                return Ok(Reply {
                                    text: text.join("\n\n").trim().to_string(),
                                    calls,
                                    usage,
                                    awaits_results: true,
                                });
                            }
                        }
                        _ => {}
                    }
                }
                Some("assistant") => {
                    for block in event["message"]["content"].as_array().into_iter().flatten() {
                        match block["type"].as_str() {
                            Some("text") => {
                                if let Some(t) = block["text"].as_str().filter(|t| !t.is_empty()) {
                                    text.push(t.to_string());
                                }
                            }
                            Some("tool_use") => {
                                let id = block["id"].as_str().unwrap_or_default().to_string();
                                let name = block["name"].as_str().unwrap_or_default();
                                // A tool the harness does not serve is the CLI's to refuse.
                                let Some(name) = name.strip_prefix(TOOL_PREFIX) else {
                                    continue;
                                };
                                if !id.is_empty() && !calls.iter().any(|c| c.id == id) {
                                    let arguments = match &block["input"] {
                                        Value::Object(map) => Value::Object(map.clone()),
                                        _ => json!({}),
                                    };
                                    calls.push(TraceToolCall {
                                        id,
                                        name: name.to_string(),
                                        arguments,
                                    });
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Some("result") => {
                    if event["is_error"].as_bool().unwrap_or(false)
                        || event["subtype"].as_str().is_some_and(|s| s != "success")
                    {
                        let detail = event["result"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_string)
                            .or_else(|| {
                                event["errors"].as_array().map(|e| {
                                    e.iter()
                                        .filter_map(Value::as_str)
                                        .collect::<Vec<_>>()
                                        .join("; ")
                                })
                            })
                            .unwrap_or_else(|| "unknown error from claude CLI".to_string());
                        let subtype = event["subtype"].as_str().unwrap_or("error");
                        return Err(anyhow!("claude CLI turn failed [{subtype}]: {detail}"));
                    }
                    let joined = text.join("\n\n").trim().to_string();
                    let text = if joined.is_empty() {
                        event["result"].as_str().unwrap_or("").trim().to_string()
                    } else {
                        joined
                    };
                    return Ok(Reply {
                        text,
                        calls: Vec::new(),
                        usage,
                        awaits_results: false,
                    });
                }
                _ => {}
            }
        }
    }
}

/// Answers `request` with the result of the open call it is: the one with its name and arguments, or else the
/// first open call with its name.
fn reply(
    request: ToolRequest,
    open: &mut Vec<TraceToolCall>,
    results: &mut HashMap<String, (String, bool)>,
    tools_changed: bool,
) {
    let at = open
        .iter()
        .position(|c| c.name == request.name && c.arguments == request.arguments)
        .or_else(|| open.iter().position(|c| c.name == request.name));
    let (text, is_error) = match at {
        Some(at) => {
            let call = open.remove(at);
            results
                .remove(&call.id)
                .unwrap_or_else(|| ("The harness has no result for this call.".to_string(), true))
        }
        None => (
            "The harness did not ask for this call; it was not run.".to_string(),
            true,
        ),
    };
    let _ = request.reply.send(Answer {
        text,
        is_error,
        tools_changed,
    });
}

/// The kernel's results for `live`'s calls, when `messages` is the conversation `live` last answered followed
/// by its calls and their results. Text the kernel added after the results goes at the end of the last result,
/// the one place a waiting process can still be given it.
fn continuation(
    live: &Live,
    key: u64,
    messages: &[Message],
) -> Option<HashMap<String, (String, bool)>> {
    let base = live.base_len;
    if live.awaiting.is_empty()
        || live.key != key
        || messages.len() < base + 2
        || hash_messages_prefix(&messages[..base]) != live.base_hash
    {
        return None;
    }
    let Message::Assistant(assistant) = &messages[base] else {
        return None;
    };
    let ids: Vec<String> = assistant
        .content
        .iter()
        .filter_map(|item| match item {
            AssistantContent::ToolCall(call) => Some(call.id.to_string()),
            _ => None,
        })
        .collect();
    if ids.len() != live.awaiting.len() || !live.awaiting.iter().all(|c| ids.contains(&c.id)) {
        return None;
    }
    let mut results = HashMap::new();
    let mut notes = Vec::new();
    for message in &messages[base + 1..] {
        let Message::User { content } = message else {
            return None;
        };
        for item in content.iter() {
            match item {
                UserContent::ToolResult(result) => {
                    let text = result
                        .content
                        .iter()
                        .filter_map(|block| match block {
                            ToolResultContent::Text(t) => Some(t.text.as_str()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    results.insert(result.call.to_string(), (text, result.is_error));
                }
                UserContent::Text(t) => notes.push(t.text.clone()),
                _ => return None,
            }
        }
    }
    if !live.awaiting.iter().all(|c| results.contains_key(&c.id)) {
        return None;
    }
    if !notes.is_empty() {
        let last = &live.awaiting[live.awaiting.len() - 1].id;
        if let Some((text, _)) = results.get_mut(last) {
            text.push_str("\n\n");
            text.push_str(&notes.join("\n\n"));
        }
    }
    Some(results)
}

/// The workspace tools as MCP tools: the description the text catalog showed, and the parameter schema
/// without its property descriptions, which the text catalog did not show either.
fn mcp_tools(tools: &[ToolDefinition]) -> Value {
    Value::Array(
        tools
            .iter()
            .map(|tool| {
                let mut schema = without_descriptions(&tool.parameters);
                if let Value::Object(map) = &mut schema {
                    map.entry("type").or_insert_with(|| json!("object"));
                } else {
                    schema = json!({"type": "object", "properties": {}});
                }
                json!({
                    "name": tool.name,
                    "description": short_tool_description(&tool.description),
                    "inputSchema": schema,
                })
            })
            .collect(),
    )
}

fn without_descriptions(schema: &Value) -> Value {
    match schema {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(k, v)| !(k.as_str() == "description" && v.is_string()))
                .map(|(k, v)| (k.clone(), without_descriptions(v)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(without_descriptions).collect()),
        other => other.clone(),
    }
}

fn random_token() -> String {
    let state = std::collections::hash_map::RandomState::new();
    let mut a = state.build_hasher();
    a.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    let mut b = std::collections::hash_map::RandomState::new().build_hasher();
    b.write_u32(std::process::id());
    format!("{:016x}{:016x}", a.finish(), b.finish())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

// ---------------------------------------------------------------------------------------------------------
// The tool server: MCP over HTTP (streamable HTTP transport), one request per connection.
// ---------------------------------------------------------------------------------------------------------

async fn serve(
    listener: TcpListener,
    path: String,
    tools: Arc<Mutex<Value>>,
    requests: mpsc::UnboundedSender<ToolRequest>,
) {
    while let Ok((socket, _)) = listener.accept().await {
        let (path, tools, requests) = (path.clone(), Arc::clone(&tools), requests.clone());
        tokio::spawn(async move {
            let _ = connection(socket, &path, &tools, &requests).await;
        });
    }
}

async fn connection(
    socket: TcpStream,
    path: &str,
    tools: &Mutex<Value>,
    requests: &mpsc::UnboundedSender<ToolRequest>,
) -> Result<()> {
    let (read, mut write) = socket.into_split();
    let mut read = BufReader::new(read);
    let Some((method, target, body)) = read_request(&mut read).await? else {
        return Ok(());
    };
    if target != path {
        return respond(&mut write, "404 Not Found", None).await;
    }
    match method.as_str() {
        "POST" => {}
        "DELETE" => return respond(&mut write, "200 OK", None).await,
        _ => return respond(&mut write, "405 Method Not Allowed", None).await,
    }
    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        let error = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32700, "message": "parse error"}});
        return respond(&mut write, "400 Bad Request", Some(&error)).await;
    };
    let Some(id) = message.get("id").cloned() else {
        // A notification or a response: nothing to answer.
        return respond(&mut write, "202 Accepted", None).await;
    };
    let result = match message["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": message["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": {"tools": {"listChanged": true}},
            "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
        }),
        Some("ping") => json!({}),
        Some("tools/list") => json!({"tools": *lock(tools)}),
        Some("tools/call") => {
            let (tx, rx) = oneshot::channel();
            let request = ToolRequest {
                name: message["params"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                arguments: match &message["params"]["arguments"] {
                    Value::Object(map) => Value::Object(map.clone()),
                    _ => json!({}),
                },
                reply: tx,
            };
            let _ = requests.send(request);
            return stream_result(&mut write, id, rx).await;
        }
        _ => {
            let error = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}});
            return respond(&mut write, "200 OK", Some(&error)).await;
        }
    };
    let body = json!({"jsonrpc": "2.0", "id": id, "result": result});
    respond(&mut write, "200 OK", Some(&body)).await
}

/// Answers a tool call on an event stream: comments keep it open while the kernel runs the tool, and the
/// result is its one message.
async fn stream_result(
    write: &mut (impl AsyncWriteExt + Unpin),
    id: Value,
    mut result: oneshot::Receiver<Answer>,
) -> Result<()> {
    write
        .write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        )
        .await?;
    write.flush().await?;
    let answer = loop {
        tokio::select! {
            answer = &mut result => break answer.unwrap_or_else(|_| Answer {
                text: "The harness ended this call before it ran.".to_string(),
                is_error: true,
                tools_changed: false,
            }),
            _ = tokio::time::sleep(KEEPALIVE) => {
                write.write_all(b": waiting for the harness\n\n").await?;
                write.flush().await?;
            }
        }
    };
    if answer.tools_changed {
        let notice = json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"});
        write
            .write_all(format!("event: message\ndata: {notice}\n\n").as_bytes())
            .await?;
    }
    let body = json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {"content": [{"type": "text", "text": answer.text}], "isError": answer.is_error},
    });
    write
        .write_all(format!("event: message\ndata: {body}\n\n").as_bytes())
        .await?;
    write.flush().await?;
    write.shutdown().await.ok();
    Ok(())
}

async fn respond(
    write: &mut (impl AsyncWriteExt + Unpin),
    status: &str,
    body: Option<&Value>,
) -> Result<()> {
    let body = body.map(Value::to_string).unwrap_or_default();
    let kind = if body.is_empty() {
        ""
    } else {
        "Content-Type: application/json\r\n"
    };
    write
        .write_all(
            format!(
                "HTTP/1.1 {status}\r\n{kind}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .as_bytes(),
        )
        .await?;
    write.flush().await?;
    write.shutdown().await.ok();
    Ok(())
}

/// Reads one HTTP request: its method, target and body.
async fn read_request(
    read: &mut BufReader<impl AsyncRead + Unpin>,
) -> Result<Option<(String, String, Vec<u8>)>> {
    let mut line = String::new();
    if read.read_line(&mut line).await? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    let mut length = 0usize;
    let mut chunked = false;
    loop {
        let mut header = String::new();
        if read.read_line(&mut header).await? == 0 {
            break;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            let value = value.trim();
            if name.eq_ignore_ascii_case("content-length") {
                length = value.parse().unwrap_or(0);
            } else if name.eq_ignore_ascii_case("transfer-encoding") {
                chunked = value.to_ascii_lowercase().contains("chunked");
            }
        }
    }
    let mut body = Vec::new();
    if chunked {
        loop {
            let mut size = String::new();
            read.read_line(&mut size).await?;
            let size = usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16)?;
            if size == 0 {
                let mut end = String::new();
                read.read_line(&mut end).await?;
                break;
            }
            if body.len() + size > MAX_REQUEST_BYTES {
                return Err(anyhow!("request too large"));
            }
            let start = body.len();
            body.resize(start + size, 0);
            read.read_exact(&mut body[start..]).await?;
            let mut crlf = [0u8; 2];
            read.read_exact(&mut crlf).await?;
        }
    } else {
        if length > MAX_REQUEST_BYTES {
            return Err(anyhow!("request too large"));
        }
        body.resize(length, 0);
        read.read_exact(&mut body).await?;
    }
    Ok(Some((method, target, body)))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::TurnPolicyBridge;
    use crate::cli_driver::{ClaudeCliBackend, SubprocessCliDriver};
    use crate::config::HarnessConfig;
    use crate::kernel_run::run_with_driver;
    use crate::model_driver::ModelTurnDriver;
    use codebox_runtime::TurnProfile;
    use rig_core::completion::message::{
        AssistantMessage, CallId, ToolCall, ToolFunction, ToolName,
    };
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// A stand-in `claude` that speaks the CLI's stream-json and calls the harness's tool server over HTTP, as
    /// the real CLI does. Its first process reads `note.txt` and answers with what the tool returned; a later
    /// process answers without tools. Each process logs its arguments, prompt, tool list and tool result.
    const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, sys, urllib.request
log = os.environ["FAKE_CLAUDE_LOG"]
n = len([f for f in os.listdir(log) if f.startswith("args-")])
args = sys.argv[1:]
open(f"{log}/args-{n}", "w").write("\n".join(args))
open(f"{log}/stdin-{n}", "w").write(sys.stdin.read())
url = json.loads(args[args.index("--mcp-config") + 1])["mcpServers"]["codebox"]["url"]
def rpc(method, params, id):
    body = json.dumps({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).encode()
    req = urllib.request.Request(url, data=body, headers={"Content-Type": "application/json", "Accept": "application/json, text/event-stream"})
    text = urllib.request.urlopen(req, timeout=60).read().decode()
    if text.startswith("{"):
        return json.loads(text), text
    return json.loads([l for l in text.splitlines() if l.startswith("data: ") and '"id"' in l][0][6:]), text
def emit(o):
    print(json.dumps(o), flush=True)
sid = args[args.index("--resume") + 1] if "--resume" in args else "sess-native-%d" % n
rpc("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "fake", "version": "1"}}, 1)
tools = rpc("tools/list", {}, 2)[0]["result"]["tools"]
open(f"{log}/tools-{n}", "w").write(json.dumps(tools))
emit({"type": "system", "subtype": "init", "session_id": sid, "mcp_servers": [{"name": "codebox", "status": "connected"}]})
def message(mid, blocks, stop):
    emit({"type": "stream_event", "session_id": sid, "event": {"type": "message_start", "message": {"id": mid, "usage": {"input_tokens": 3, "cache_creation_input_tokens": 50, "cache_read_input_tokens": 900}}}})
    for b in blocks:
        emit({"type": "assistant", "session_id": sid, "message": {"id": mid, "content": [b]}})
    emit({"type": "stream_event", "session_id": sid, "event": {"type": "message_delta", "delta": {"stop_reason": stop}, "usage": {"output_tokens": 7}}})
if "--resume" not in args and not any(t["name"] == "read" for t in tools):
    message("m0", [{"type": "tool_use", "id": "toolu_0", "name": "mcp__codebox__load_tools", "input": {}}], "tool_use")
    _, raw = rpc("tools/call", {"name": "load_tools", "arguments": {}}, 4)
    open(f"{log}/announced-{n}", "w").write(str("notifications/tools/list_changed" in raw))
    tools = rpc("tools/list", {}, 5)[0]["result"]["tools"]
    open(f"{log}/tools-{n}", "w").write(json.dumps(tools))
if "--resume" not in args:
    message("m1", [{"type": "text", "text": "Reading the note."}, {"type": "tool_use", "id": "toolu_1", "name": "mcp__codebox__read", "input": {"path": "note.txt"}}], "tool_use")
    result = rpc("tools/call", {"name": "read", "arguments": {"path": "note.txt"}}, 3)[0]["result"]
    text = result["content"][0]["text"]
    open(f"{log}/result-{n}", "w").write(text)
    answer = "The note says: " + text.strip()
else:
    answer = "Second turn answered."
message("m2", [{"type": "text", "text": answer}], "end_turn")
emit({"type": "result", "subtype": "success", "is_error": False, "session_id": sid, "result": answer})
"#;

    struct Fixture {
        root: PathBuf,
        log: PathBuf,
        binary: String,
    }

    impl Fixture {
        fn new(name: &str) -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!("codebox_native_{name}_{stamp}"));
            let log = root.join("log");
            fs::create_dir_all(root.join("project")).unwrap();
            fs::create_dir_all(&log).unwrap();
            fs::write(root.join("project/note.txt"), "PELICAN-42\n").unwrap();
            let binary = root.join("fake-claude.py");
            fs::write(&binary, FAKE_CLAUDE).unwrap();
            fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
            Self {
                binary: binary.display().to_string(),
                root,
                log,
            }
        }

        fn driver(&self) -> SubprocessCliDriver {
            // The stand-in finds its log folder through the environment the CLI inherits.
            // SAFETY: set before the driver starts any process; every test sets the same name to its own folder
            // only through the argument it passes, so the value is read once per spawned process.
            unsafe { std::env::set_var("FAKE_CLAUDE_LOG", &self.log) };
            SubprocessCliDriver::new(
                Box::new(ClaudeCliBackend {
                    binary: self.binary.clone(),
                }),
                Some("sonnet".to_string()),
                30,
            )
            .with_native_claude_tools(self.binary.clone())
        }

        fn read(&self, file: &str) -> String {
            fs::read_to_string(self.log.join(file)).unwrap_or_default()
        }

        fn processes(&self) -> usize {
            fs::read_dir(&self.log)
                .unwrap()
                .filter(|e| {
                    e.as_ref()
                        .is_ok_and(|e| e.file_name().to_string_lossy().starts_with("args-"))
                })
                .count()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn read_tool() -> ToolDefinition {
        ToolDefinition {
            name: ToolName::new("read").unwrap(),
            description: "Read a text file. Returns its lines (numbered).".to_string(),
            parameters: json!({
                "type": "object",
                "properties": {"path": {"type": "string", "description": "The file to read."}},
                "required": ["path"]
            }),
            ..serde_json::from_value(json!({"name": "read", "description": "", "parameters": {}}))
                .unwrap()
        }
    }

    fn calls_message(id: &str) -> Message {
        Message::Assistant(AssistantMessage::new(vec![AssistantContent::ToolCall(
            ToolCall::new(
                CallId::from_wire(id.to_string()),
                ToolFunction::new(ToolName::new("read").unwrap(), json!({"path": "note.txt"})),
            ),
        )]))
    }

    // Serialises the tests that set FAKE_CLAUDE_LOG.
    static ENV: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn arg_list(args: &str) -> Vec<&str> {
        args.split('\n').collect()
    }

    fn has_flag(args: &str, flag: &str, value: &str) -> bool {
        arg_list(args)
            .windows(2)
            .any(|w| w[0] == flag && w[1] == value)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_run_reads_through_native_tool_calls_in_one_claude_process() {
        let _env = ENV.lock().await;
        let fx = Fixture::new("run");
        let driver = Arc::new(fx.driver());
        let cfg = HarnessConfig::for_project(fx.root.join("project"));
        let policy = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "what does note.txt say",
            "general",
        ));
        let out = run_with_driver(
            driver.clone(),
            "sess-native",
            "what does note.txt say",
            cfg,
            policy,
        )
        .await
        .unwrap();

        // The tool's result reached the model through the CLI's own tool call, from the kernel's `read`.
        assert!(
            fx.read("result-0").contains("PELICAN-42"),
            "{}",
            fx.read("result-0")
        );
        assert!(
            out.response.contains("The note says:") && out.response.contains("PELICAN-42"),
            "{}",
            out.response
        );
        // Both model messages came from one process, which was given native tools and no text catalog.
        assert_eq!(fx.processes(), 1);
        let args = fx.read("args-0");
        assert!(has_flag(&args, "--tools", ""), "{args}");
        assert!(has_flag(&args, "--allowedTools", "mcp__codebox"), "{args}");
        assert!(has_flag(&args, "--output-format", "stream-json"), "{args}");
        assert!(
            !args.contains("## Workspace Tools") && !args.contains("<tool_calls>"),
            "{args}"
        );
        assert_eq!(fx.read("stdin-0").trim(), "what does note.txt say");
        // The turn started with `load_tools` alone; the server announced the tools it gave, in the same process.
        assert_eq!(fx.read("announced-0"), "True");
        let tools: Value = serde_json::from_str(&fx.read("tools-0")).unwrap();
        assert!(
            tools
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == "read"),
            "{tools}"
        );
        let st = driver.session_state();
        assert_eq!(st.resume_session_id.as_deref(), Some("sess-native-0"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_next_turn_resumes_the_session_with_only_the_new_message() {
        let _env = ENV.lock().await;
        let fx = Fixture::new("resume");
        let driver = fx.driver();
        let tools = vec![read_tool()];
        let mut messages = vec![Message::user("what does note.txt say")];

        let first = driver
            .next_turn("You are a test.", &messages, &tools)
            .await
            .unwrap();
        assert_eq!(first.text, "Reading the note.");
        assert_eq!(first.tool_calls.len(), 1);
        assert_eq!(first.tool_calls[0].id, "toolu_1");
        assert_eq!(first.tool_calls[0].name, "read");
        assert_eq!(first.tool_calls[0].arguments, json!({"path": "note.txt"}));

        messages.push(calls_message("toolu_1"));
        messages.push(Message::tool_result(
            CallId::from_wire("toolu_1".to_string()),
            ToolName::new("read").unwrap(),
            "KESTREL-7",
        ));
        let second = driver
            .next_turn("You are a test.", &messages, &tools)
            .await
            .unwrap();
        // The kernel's result, not the file, is what the waiting call was given.
        assert_eq!(second.text, "The note says: KESTREL-7");
        assert_eq!(fx.read("result-0"), "KESTREL-7");
        assert_eq!(fx.processes(), 1);
        assert_eq!(second.cache_read_tokens, 900);
        assert_eq!(second.completion_tokens, 7);

        messages.push(Message::assistant(second.text.clone()));
        messages.push(Message::user("and again?"));
        let third = driver
            .next_turn("You are a test.", &messages, &tools)
            .await
            .unwrap();
        assert_eq!(third.text, "Second turn answered.");
        assert_eq!(fx.processes(), 2);
        assert!(has_flag(&fx.read("args-1"), "--resume", "sess-native-0"));
        assert_eq!(fx.read("stdin-1").trim(), "and again?");
        let st = driver.session_state();
        assert_eq!((st.full_history_steps, st.resumed_steps), (1, 2));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_conversation_that_leaves_the_calls_unanswered_starts_a_new_session() {
        let _env = ENV.lock().await;
        let fx = Fixture::new("abandon");
        let driver = fx.driver();
        let tools = vec![read_tool()];
        let mut messages = vec![Message::user("what does note.txt say")];
        let first = driver
            .next_turn("You are a test.", &messages, &tools)
            .await
            .unwrap();
        assert_eq!(first.tool_calls.len(), 1);

        // The kernel answered with a message of its own instead of the call's result.
        messages.push(calls_message("toolu_1"));
        messages.push(Message::user("Stop: use the search tool first."));
        let second = driver
            .next_turn("You are a test.", &messages, &tools)
            .await
            .unwrap();
        assert_eq!(fx.processes(), 2);
        let args = fx.read("args-1");
        assert!(
            !args.contains("--resume"),
            "the abandoned session is not resumed: {args}"
        );
        let prompt = fx.read("stdin-1");
        assert!(
            prompt.contains("what does note.txt say")
                && prompt.contains("Stop: use the search tool first."),
            "{prompt}"
        );
        assert_eq!(second.tool_calls.len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn text_the_kernel_adds_after_the_results_reaches_the_waiting_call() {
        let _env = ENV.lock().await;
        let fx = Fixture::new("note");
        let driver = fx.driver();
        let tools = vec![read_tool()];
        let mut messages = vec![Message::user("what does note.txt say")];
        driver
            .next_turn("You are a test.", &messages, &tools)
            .await
            .unwrap();
        messages.push(calls_message("toolu_1"));
        messages.push(Message::tool_result(
            CallId::from_wire("toolu_1".to_string()),
            ToolName::new("read").unwrap(),
            "KESTREL-7",
        ));
        messages.push(Message::user("[HARNESS] Cite the line you read."));
        let second = driver
            .next_turn("You are a test.", &messages, &tools)
            .await
            .unwrap();
        assert_eq!(fx.processes(), 1);
        assert_eq!(
            fx.read("result-0"),
            "KESTREL-7\n\n[HARNESS] Cite the line you read."
        );
        assert!(second.text.starts_with("The note says: KESTREL-7"));
    }

    #[test]
    fn served_tools_keep_the_catalog_description_and_drop_property_descriptions() {
        let tools = mcp_tools(&[read_tool()]);
        assert_eq!(
            tools,
            json!([{
                "name": "read",
                "description": "Read a text file",
                "inputSchema": {"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}
            }])
        );
    }
}
