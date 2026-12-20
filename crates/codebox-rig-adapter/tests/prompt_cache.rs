//! A session's turn calls ask every API provider for its prompt cache through Rig's provider-neutral options,
//! and each provider's request carries only what that provider takes: the marker on Anthropic, the session's
//! key on OpenAI, nothing extra on Gemini or a local `llama-server`. Each request goes to a local server that
//! keeps it and refuses it, so no model is reached.

mod kernel_support;

use std::io::{Read as _, Write as _};
use std::sync::{Arc, Mutex};

use codebox_rig_adapter::config::ModelProviderConfig;
use codebox_rig_adapter::kernel_models::configured_models;
use kernel_support::*;
use rig_core::providers::registry::{ConnectOptions, ProviderId};

const SESSION: &str = "prompt-cache-session";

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

/// A local server that keeps the body of each POST and answers it with a refusal no provider retries.
fn refusing_server() -> (String, Arc<Mutex<Vec<serde_json::Value>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let kept = bodies.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let request = whole_request(&mut stream);
            if request.starts_with("POST")
                && let Some(head) = request.find("\r\n\r\n")
                && let Ok(body) = serde_json::from_str(&request[head + 4..])
            {
                kept.lock().unwrap().push(body);
            }
            let refusal = r#"{"error":{"type":"invalid_request_error","message":"refused by the test server","code":400,"status":"INVALID_ARGUMENT"}}"#;
            let response = format!(
                "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{refusal}",
                refusal.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (address, bodies)
}

fn provider(dir: &Path, provider: &str, model: &str, address: Option<&str>) -> HarnessConfig {
    let mut config = HarnessConfig::for_project(dir);
    config.provider = ModelProviderConfig {
        provider: provider.to_string(),
        model: model.to_string(),
        base_url: address.map(str::to_string),
        api_key: Some("stub-key".to_string()),
    };
    config
}

/// The body of the first request a one-turn session on `config` sends through `models` to `choice`.
fn first_body(
    dir: &Path,
    config: HarnessConfig,
    models: Models,
    choice: String,
    bodies: &Arc<Mutex<Vec<serde_json::Value>>>,
    runtime: &tokio::runtime::Runtime,
) -> serde_json::Value {
    let run = KernelRun::with_models(config, SESSION, read_policy(dir), models, choice).unwrap();
    let _ = codebox_rig_adapter::kernel_run::run_on_kernel(
        run,
        SESSION,
        "say hello",
        None,
        runtime.handle().clone(),
    );
    let bodies = bodies.lock().unwrap();
    let first = bodies
        .first()
        .unwrap_or_else(|| panic!("no request reached the provider"))
        .clone();
    assert!(
        first.to_string().contains("say hello"),
        "the request carries the turn: {first}"
    );
    first
}

fn configured_body(provider_name: &str, model: &str) -> serde_json::Value {
    let dir = plain_project();
    let runtime = runtime();
    let (address, bodies) = refusing_server();
    let address = format!("{address}/v1");
    let config = provider(&dir, provider_name, model, Some(&address));
    let (models, choice) = runtime
        .block_on(configured_models(&config, SESSION, runtime.handle().clone()))
        .unwrap();
    first_body(&dir, config, models, choice, &bodies, &runtime)
}

fn openai_body(model: &str) -> serde_json::Value {
    let dir = plain_project();
    let runtime = runtime();
    let (address, bodies) = refusing_server();
    let config = provider(&dir, "openai", model, None);
    let mut connector = Connector::default();
    connector.provide(
        ProviderId::catalog("openai").unwrap(),
        ConnectOptions::new()
            .api_key("stub-key")
            .base_url(format!("{address}/v1")),
    );
    let choice = format!("openai/{model}");
    first_body(&dir, config, Models(connector), choice, &bodies, &runtime)
}

fn key() -> String {
    format!(
        "codebox-{}",
        &rig_core::tool::content_hash(SESSION.as_bytes()).0[..32]
    )
}

#[test]
fn anthropic_is_asked_for_a_cache_marker_and_is_sent_no_key() {
    // Haiku 5.5's catalog entry has no retention data: before this, Rig sent it no marker (measured
    // 2026-12-19); the entries for Opus 5.5 and Sonnet 4.6 list the short retention and always had one.
    for model in ["claude-haiku-5-5", "claude-opus-5-5", "claude-sonnet-4-6"] {
        let body = configured_body("anthropic", model);
        assert_eq!(
            body["cache_control"],
            json!({"type": "ephemeral"}),
            "{model}: {body}"
        );
        assert!(body.get("prompt_cache_key").is_none(), "{model}: {body}");
    }
}

#[test]
fn openai_is_sent_the_session_key_at_its_default_retention() {
    for model in ["gpt-6-luna", "gpt-5.5"] {
        let body = openai_body(model);
        assert_eq!(body["prompt_cache_key"], json!(key()), "{model}: {body}");
        assert!(body.get("prompt_cache_retention").is_none(), "{model}: {body}");
        assert!(body.get("prompt_cache_options").is_none(), "{model}: {body}");
    }
}

#[test]
fn gemini_and_a_local_llama_server_are_sent_nothing_extra() {
    for (provider_name, model) in [("gemini", "gemini-3.8-flash"), ("openai", "coder")] {
        let body = configured_body(provider_name, model);
        let text = body.to_string();
        for field in ["cache_control", "prompt_cache_key", "cache_prompt", "cachedContent"] {
            assert!(!text.contains(field), "{provider_name}/{model} sent {field}: {text}");
        }
    }
}
