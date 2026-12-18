//! The harness's models on Rig's kernel, end to end: a turn driver serves an agent through Rig's connector and
//! is given the system prompt, the conversation and the kernel's tools; a subscription command line runs as a
//! subprocess under the kernel; the configured provider decides the vendor; and a model behind an address is
//! reached through Rig's own provider with the harness's key. Run with `--features tui`.

mod kernel_support;

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use codebox_rig_adapter::TraceToolCall;
use codebox_rig_adapter::cli_driver::{AgyCliBackend, SubprocessCliDriver};
use codebox_rig_adapter::config::ModelProviderConfig;
use codebox_rig_adapter::kernel_models::{configured_models, provide_driver};
use codebox_rig_adapter::kernel_run::{CRITERIA_PROCEDURE, KERNEL_WORKSPACE_PROMPT};
use codebox_rig_adapter::model_driver::{ModelTurnDriver, ModelTurnResponse};
use kernel_support::*;
use rig_core::completion::ToolDefinition;
use rig_core::completion::message::Message;

struct Asked {
    system: String,
    messages: Vec<Message>,
    tools: Vec<String>,
}

#[derive(Default)]
struct Recording {
    replies: Mutex<VecDeque<ModelTurnResponse>>,
    asked: Mutex<Vec<Asked>>,
}

#[async_trait]
impl ModelTurnDriver for Recording {
    async fn next_turn(
        &self,
        system_prompt: &str,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> anyhow::Result<ModelTurnResponse> {
        let tools = tools
            .iter()
            .map(|tool| tool.name.as_str().to_string())
            .collect();
        self.asked.lock().unwrap().push(Asked {
            system: system_prompt.to_string(),
            messages: messages.to_vec(),
            tools,
        });
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| anyhow::anyhow!("the driver has no reply left"))
    }
}

fn reads_then_says(text: &str) -> VecDeque<ModelTurnResponse> {
    let read = TraceToolCall {
        id: "d1".to_string(),
        name: "read".to_string(),
        arguments: json!({"path": "Source/Engine.cpp"}),
    };
    let first = ModelTurnResponse {
        text: "Reading.".to_string(),
        tool_calls: vec![read],
        prompt_tokens: 11,
        completion_tokens: 3,
        ..Default::default()
    };
    VecDeque::from([
        first,
        ModelTurnResponse {
            text: text.to_string(),
            ..Default::default()
        },
    ])
}

#[test]
fn a_turn_driver_serves_a_kernel_agent_and_is_given_the_system_prompt_the_conversation_and_the_tools()
 {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let driver = Arc::new(Recording {
        replies: Mutex::new(reads_then_says("pick returns its argument")),
        ..Default::default()
    });
    let mut connector = Connector::default();
    let choice = provide_driver(
        &mut connector,
        "recorded",
        "one",
        driver.clone(),
        runtime.handle().clone(),
    )
    .unwrap();
    assert_eq!(choice, "recorded/one");

    let mut kernel = Kernel::on(
        &dir,
        read_policy(&dir),
        None,
        runtime,
        Models(connector),
        &choice,
    );
    kernel.turn("what does pick return?");

    let said = kernel.said();
    assert!(
        said.contains("Engine::pick") && kernel.last_reply().contains("pick returns its argument"),
        "the driver's call ran and its reply ended the turn: {said}"
    );
    let asked = driver.asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "one request per step");
    assert!(
        asked[0].system.starts_with(KERNEL_WORKSPACE_PROMPT)
            && asked[0].system.contains("<session_state>"),
        "the harness's prompt names the kernel's tools and the session's state: {}",
        asked[0].system
    );
    assert!(
        asked[0].system.contains(CRITERIA_PROCEDURE),
        "a model reached through a driver, as the bridge is, is told the criteria procedure: {}",
        asked[0].system
    );
    assert!(
        asked[0]
            .messages
            .iter()
            .all(|message| !matches!(message, Message::System { .. })),
        "the system prompt is not also a message"
    );
    for tool in [
        "read",
        "list",
        "search",
        "change_directory",
        "verify_claims",
    ] {
        assert!(
            asked[0].tools.contains(&tool.to_string()),
            "{tool} is offered: {:?}",
            asked[0].tools
        );
    }
    let second = serde_json::to_string(&asked[1].messages).unwrap();
    assert!(
        second.contains("what does pick return?")
            && second.contains("Reading.")
            && second.contains("Engine::pick"),
        "the second request carries the call and its result: {second}"
    );
}

#[test]
fn a_driver_that_fails_ends_the_turn_failed_with_its_reason() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let mut connector = Connector::default();
    let choice = provide_driver(
        &mut connector,
        "recorded",
        "none",
        Arc::new(Recording::default()),
        runtime.handle().clone(),
    )
    .unwrap();

    let mut kernel = Kernel::on(
        &dir,
        read_policy(&dir),
        None,
        runtime,
        Models(connector),
        &choice,
    );
    kernel.turn("what does pick return?");

    let ended = format!("{:?}", kernel.app.world().resource::<Ended>().0.last());
    assert!(
        ended.contains("Failed") && ended.contains("the driver has no reply left"),
        "{ended}"
    );
}

#[cfg(unix)]
fn fake_command_line(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let (state, script) = (dir.join("turn.txt"), dir.join("fake-agy.sh"));
    let body = format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
COUNT=0
[ -f "{state}" ] && COUNT=$(cat "{state}")
COUNT=$((COUNT + 1))
echo "$COUNT" > "{state}"
# The envelope `agy -p --output-format json` prints (agy 1.5.25).
if [ "$COUNT" -eq 1 ]; then
  echo '{{"conversation_id":"conv-1","status":"SUCCESS","response":"{{\"text\":\"Reading.\",\"tool_calls\":[{{\"name\":\"read\",\"arguments\":{{\"path\":\"Source/Engine.cpp\"}}}}]}}"}}'
else
  echo '{{"conversation_id":"conv-1","status":"SUCCESS","response":"{{\"text\":\"pick returns its argument\",\"tool_calls\":[]}}"}}'
fi
"#,
        state = state.display()
    );
    fs::write(&script, body).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
#[test]
fn a_subscription_command_line_runs_as_a_subprocess_under_the_kernel() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let backend = AgyCliBackend {
        binary: fake_command_line(&dir).display().to_string(),
    };
    let driver = Arc::new(SubprocessCliDriver::new(
        Box::new(backend),
        Some("Gemini 4 Neon".to_string()),
        30,
    ));
    let mut connector = Connector::default();
    let choice = provide_driver(
        &mut connector,
        "agy-cli",
        "gemini-4-neon",
        driver,
        runtime.handle().clone(),
    )
    .unwrap();

    let mut kernel = Kernel::on(
        &dir,
        read_policy(&dir),
        None,
        runtime,
        Models(connector),
        &choice,
    );
    kernel.turn("what does pick return?");

    let said = kernel.said();
    assert!(
        said.contains("Engine::pick") && kernel.last_reply().contains("pick returns its argument"),
        "{said}"
    );
    assert_eq!(
        fs::read_to_string(dir.join("turn.txt")).unwrap().trim(),
        "2",
        "the command line ran once per step"
    );
}

fn configured(
    dir: &Path,
    provider: &str,
    model: &str,
    address: Option<&str>,
    key: Option<&str>,
) -> HarnessConfig {
    let mut config = HarnessConfig::for_project(dir);
    config.provider = ModelProviderConfig {
        provider: provider.to_string(),
        model: model.to_string(),
        base_url: address.map(str::to_string),
        api_key: key.map(str::to_string),
    };
    config
}

#[test]
fn the_configured_provider_decides_the_vendor_and_every_choice_connects() {
    let dir = plain_project();
    let runtime = runtime();
    let cases = [
        (
            configured(&dir, "agy", "gemini-4-hydrogen-high", None, None),
            "agy-cli/gemini-4-hydrogen-high",
        ),
        (
            configured(&dir, "claude-code", "sonnet", None, None),
            "claude-cli/sonnet",
        ),
        (
            configured(&dir, "codex", "", None, None),
            "codex-cli/default",
        ),
        (
            configured(
                &dir,
                "anthropic",
                "claude-sonnet-4-6",
                None,
                Some("stub-key"),
            ),
            "anthropic/claude-sonnet-4-6",
        ),
        (
            configured(&dir, "gemini", "gemini-2.5-flash", None, Some("stub-key")),
            "gcp.gemini/gemini-2.5-flash",
        ),
        (
            configured(&dir, "openai", "gpt-5-mini", None, Some("stub-key")),
            "openai/gpt-5-mini",
        ),
        (
            configured(
                &dir,
                "openai",
                "a-model-rig-does-not-list",
                None,
                Some("stub-key"),
            ),
            "openai/a-model-rig-does-not-list",
        ),
        (
            configured(
                &dir,
                "openai",
                "local-model",
                Some("http://127.0.0.1:9/v1"),
                None,
            ),
            "llamacpp/local-model",
        ),
    ];
    for (config, expected) in cases {
        let (models, choice) = runtime
            .block_on(configured_models(
                &config,
                "session",
                runtime.handle().clone(),
            ))
            .unwrap();
        assert_eq!(choice, expected);
        let connected = models
            .connect(&choice)
            .map(|connection| connection.spec.reference())
            .map_err(|error| error.to_string());
        assert_eq!(connected, Ok(expected.to_string()));
    }
}

const STREAMED: &str = "data: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"created\":0,\"model\":\"local-model\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"hello from the stub\"},\"finish_reason\":null}]}\n\ndata: {\"id\":\"c1\",\"object\":\"chat.completion.chunk\",\"created\":0,\"model\":\"local-model\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":4,\"total_tokens\":7}}\n\ndata: [DONE]\n\n";
const WHOLE: &str = "{\"id\":\"c1\",\"object\":\"chat.completion\",\"created\":0,\"model\":\"local-model\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":\"hello from the stub\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":4,\"total_tokens\":7}}";

fn whole_request(stream: &mut std::net::TcpStream) -> String {
    let mut request = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let read = stream.read(&mut buffer).unwrap_or(0);
        request.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&request).to_string();
        let Some(head) = text.find("\r\n\r\n") else {
            if read == 0 {
                return text;
            }
            continue;
        };
        let length = text[..head].lines().find_map(|line| {
            line.to_lowercase()
                .strip_prefix("content-length:")
                .map(|value| value.trim().parse::<usize>().unwrap_or(0))
        });
        if read == 0 || request.len() >= head + 4 + length.unwrap_or(0) {
            return text;
        }
    }
}

/// A local server that answers a chat completion as a `llama-server` would, and keeps each request it was sent.
fn chat_server() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let kept = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let request = whole_request(&mut stream);
            let first = request.lines().next().unwrap_or_default().to_string();
            let response = match (
                first.contains("/chat/completions"),
                request.contains("\"stream\":true"),
            ) {
                (true, true) => format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n{STREAMED}"
                ),
                (true, false) => format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{WHOLE}",
                    WHOLE.len()
                ),
                (false, _) => {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                }
            };
            kept.lock().unwrap().push(request);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (address, requests)
}

#[test]
fn a_model_behind_an_address_is_reached_through_rigs_own_provider_with_the_harness_key() {
    let dir = cxx_project(ENGINE);
    let runtime = runtime();
    let (address, requests) = chat_server();
    let config = configured(
        &dir,
        "openai",
        "local-model",
        Some(&address),
        Some("stub-key"),
    );
    let (models, choice) = runtime
        .block_on(configured_models(
            &config,
            "session",
            runtime.handle().clone(),
        ))
        .unwrap();

    let mut kernel = Kernel::on(&dir, read_policy(&dir), None, runtime, models, &choice);
    kernel.turn("say hello");

    assert!(
        kernel.last_reply().contains("hello from the stub"),
        "{}",
        kernel.said()
    );
    let requests = requests.lock().unwrap();
    let chat = requests
        .iter()
        .find(|request| {
            request
                .lines()
                .next()
                .unwrap_or_default()
                .contains("/chat/completions")
        })
        .unwrap_or_else(|| panic!("a chat completion was asked for: {requests:?}"));
    assert!(chat.starts_with("POST /v1/chat/completions"), "{chat}");
    assert!(
        chat.to_lowercase()
            .contains("authorization: bearer stub-key"),
        "the harness's key is sent: {chat}"
    );
    assert!(
        chat.contains("\"model\":\"local-model\"")
            && chat.contains("say hello")
            && chat.contains("verify_claims"),
        "the model, the prompt and the kernel's tools are sent: {chat}"
    );
}
