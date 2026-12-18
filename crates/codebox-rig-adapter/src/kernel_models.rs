//! The harness's models as providers of Rig's connector, so an agent on the kernel reaches its model the way
//! Rig reaches any other: by a `vendor/model` choice the connector resolves. A model behind an API (OpenAI,
//! Anthropic, Gemini, a local `llama-server`) is served by Rig's own provider for that vendor, given the
//! harness's key and address. A model reached through a subscription command line or the desktop bridge has no
//! provider in Rig, so its vendor is declared here and served by the turn driver the hand-written loop uses.

use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use rig_core::catalog::{Catalog, Connector, ModelSpec, Transport};
use rig_core::completion::message::{
    AssistantContent, CallId, Message, Text, ToolCall, ToolFunction, ToolName,
};
use rig_core::completion::{
    CompletionRequest, CompletionResponse, ModelRef, ProviderCapabilities, Usage,
};
use rig_core::effect::{
    Answered, EffectKind, FamilyDescriptor, HandlerDescriptor, family, model_key,
};
use rig_core::error::{ErrorKind, ErrorReport};
use rig_core::message::{Api, Origin};
use rig_core::providers::registry::{ConnectError, ConnectOptions, ProviderId};
use rig_core::serve::{Dispatch, ErasedHandler, Reply, Serve};
use rig_ecs::prelude::*;
use tokio::runtime::Handle;

use crate::bridge_driver::{BridgeConfig, BridgeDriver};
use crate::cli_driver::{CliSessionState, build_cli_driver, build_cli_driver_with_state};
use crate::config::{HarnessConfig, ModelProviderConfig};
use crate::model_driver::{ModelTurnDriver, ModelTurnResponse};

/// The wire format a turn driver's replies are filed under.
pub const DRIVER_API: Api = Api::from_static("codebox.driver");

/// The model id a command line is listed under when the harness names none and the command line picks its own.
pub const COMMAND_LINE_DEFAULT: &str = "default";

/// Gives `Models` to the app and `choice` to each agent that has chosen no model.
pub struct ModelsPlugin {
    models: Models,
    choice: String,
}

impl ModelsPlugin {
    pub fn new(models: Models, choice: impl Into<String>) -> Self {
        Self {
            models,
            choice: choice.into(),
        }
    }
}

impl Plugin for ModelsPlugin {
    fn build(&self, app: &mut App) {
        let choice = self.choice.clone();
        app.insert_resource(self.models.clone()).add_observer(
            move |added: On<Add<Agent>>,
                  chosen: Query<(), With<ModelChoice>>,
                  mut commands: Commands| {
                if !chosen.contains(added.entity) {
                    commands
                        .entity(added.entity)
                        .insert(ModelChoice(choice.clone()));
                }
            },
        );
    }
}

/// The connector for the provider the harness is configured with, and the `vendor/model` an agent chooses to
/// use it. `tokio` runs a driver's subprocess or connection.
pub async fn configured_models(
    config: &HarnessConfig,
    session_id: &str,
    tokio: Handle,
) -> Result<(Models, String)> {
    configured_models_for_session(config, session_id, SessionLinks::default(), tokio).await
}

/// What an interactive session keeps for its model across prompts.
#[derive(Default)]
pub struct SessionLinks {
    /// The session's bridge settings and chat, for the bridge. Without them the environment's are used.
    pub bridge: Option<BridgeConfig>,
    /// The command line's session, which it resumes with only the new messages. Without it each run starts one.
    pub command_line: Option<Arc<Mutex<CliSessionState>>>,
}

/// As `configured_models`, with the bridge and the command line's session the interactive session keeps.
pub async fn configured_models_for_session(
    config: &HarnessConfig,
    session_id: &str,
    links: SessionLinks,
    tokio: Handle,
) -> Result<(Models, String)> {
    let SessionLinks {
        bridge,
        command_line,
    } = links;
    let provider = &config.provider;
    let mut connector = Connector::default();
    let reference = if provider.is_cli_driver() {
        let driver = Arc::new(match command_line {
            Some(state) => build_cli_driver_with_state(provider, state)?,
            None => build_cli_driver(provider)?,
        });
        provide_driver(
            &mut connector,
            command_line_vendor(&provider.provider)?,
            &provider.model,
            driver,
            tokio,
        )?
    } else if provider.is_bridge() {
        let bridge = bridge.unwrap_or_else(|| {
            let started = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|since| since.as_millis())
                .unwrap_or(0);
            BridgeConfig::from_env(
                &config.project_dir,
                &provider.model,
                format!("{session_id}-{started}"),
            )
        });
        let driver = Arc::new(BridgeDriver::start(bridge).await?);
        provide_driver(&mut connector, "bridge", &provider.model, driver, tokio)?
    } else {
        provide_api(&mut connector, provider)?
    };
    Ok((Models(connector), reference))
}

/// Declares `vendor`, lists its `model` in the connector's catalog and serves it with `driver`. Returns the
/// model's reference.
pub fn provide_driver(
    connector: &mut Connector,
    vendor: &str,
    model: &str,
    driver: Arc<dyn ModelTurnDriver>,
    tokio: Handle,
) -> Result<String> {
    let vendor = ProviderId::declare(vendor).map_err(|error| anyhow!("{error}"))?;
    let model = if model.trim().is_empty() {
        COMMAND_LINE_DEFAULT
    } else {
        model.trim()
    };
    let spec = ModelSpec::new(vendor, model).with_tools(true);
    let reference = spec.reference();
    connector.catalog_mut().insert(spec);
    connector.provide(
        vendor,
        move |spec: &ModelSpec,
              _: &Catalog,
              _: &Transport|
              -> Result<ErasedHandler, ConnectError> {
            Ok(ErasedHandler::new(DriverModel {
                label: ModelRef::from(spec.reference()),
                vendor: spec.provider.vendor().to_string(),
                model: spec.id.clone(),
                driver: driver.clone(),
                tokio: tokio.clone(),
            }))
        },
    );
    Ok(reference)
}

/// Gives Rig's own provider for the configured vendor the harness's key and address, and lists the model when
/// Rig's catalog does not. An address with no vendor of its own is a local `llama-server`, as in the loop.
fn provide_api(connector: &mut Connector, provider: &ModelProviderConfig) -> Result<String> {
    let name = match (provider.provider.as_str(), &provider.base_url) {
        ("anthropic", _) => "anthropic",
        ("gemini", _) => "gcp.gemini",
        (_, Some(_)) => "llamacpp",
        (_, None) => "openai",
    };
    let vendor =
        ProviderId::catalog(name).ok_or_else(|| anyhow!("Rig has no provider named `{name}`"))?;
    let reference = format!("{name}/{}", provider.model);
    if connector.catalog().resolve(&reference).is_err() {
        let mut spec = ModelSpec::new(vendor, provider.model.clone()).with_tools(true);
        if reference == "llamacpp/coder" && provider.provider == "openai" {
            // An unlisted model defaults to ReasoningSupport::None, so Rig strips
            // explicit effort before sending. The local alias uses a reasoning
            // template. Let the served template validate its supported levels.
            spec =
                spec.with_reasoning(rig_core::catalog::ReasoningSupport::Unknown { default: None });
        }
        connector.catalog_mut().insert(spec);
    }
    let mut options = ConnectOptions::new();
    if let Some(key) = &provider.api_key {
        options = options.api_key(key.clone());
    }
    if let Some(address) = &provider.base_url {
        options = options.base_url(address.clone());
    }
    if provider.api_key.is_some() || provider.base_url.is_some() {
        connector.provide(vendor, options);
    }
    Ok(reference)
}

/// The vendor a subscription command line's models are listed under, whichever of its names the harness was
/// configured with.
fn command_line_vendor(provider: &str) -> Result<&'static str> {
    match provider.to_lowercase().as_str() {
        "claude-cli" | "claude_cli" | "claude-code" => Ok("claude-cli"),
        "agy-cli" | "agy" | "antigravity" | "gemini-pro" => Ok("agy-cli"),
        "gemini-cli" | "gemini_cli" => Ok("gemini-cli"),
        "codex-cli" | "codex" | "codex_cli" => Ok("codex-cli"),
        other => Err(anyhow!(
            "`{other}` is not a command line the harness drives"
        )),
    }
}

/// A turn driver as the handler of one model's calls.
struct DriverModel {
    label: ModelRef,
    vendor: String,
    model: String,
    driver: Arc<dyn ModelTurnDriver>,
    tokio: Handle,
}

impl DriverModel {
    fn response(&self, turn: ModelTurnResponse) -> CompletionResponse {
        let raw = serde_json::to_value(&turn).unwrap_or_default();
        let mut choice = Vec::new();
        // A step with no text and no call is an empty reply, not a missing message: with nothing in it Rig fails
        // the turn and the run ends unanswered, while an empty reply is sent back once by the response check
        // (claude-cli after tool results, 2026-12-12 and 2026-12-13).
        if !turn.text.is_empty() || turn.tool_calls.is_empty() {
            choice.push(AssistantContent::Text(Text::from(turn.text)));
        }
        for call in turn.tool_calls {
            let name = ToolName::new(call.name)
                .unwrap_or_else(|_| ToolName::new("unknown").expect("a plain name is a tool name"));
            choice.push(AssistantContent::ToolCall(ToolCall {
                id: CallId::from_wire(call.id),
                function: ToolFunction::new(name, call.arguments),
                native: None,
            }));
        }
        let mut usage = Usage::default();
        usage.input_tokens = Some(turn.prompt_tokens);
        usage.output_tokens = Some(turn.completion_tokens);
        usage.cached_input_tokens = Some(turn.cache_read_tokens);
        usage.cache_creation_input_tokens = Some(turn.cache_creation_tokens);
        CompletionResponse::new(
            choice,
            usage,
            Origin::new(DRIVER_API, self.vendor.clone(), self.model.clone()),
            raw,
        )
    }
}

/// The request as a driver takes it: the system messages as one prompt, and the rest of the conversation.
fn driver_request(request: &CompletionRequest) -> (String, Vec<Message>) {
    let mut system = Vec::new();
    let mut messages = Vec::new();
    for message in &request.chat_history {
        match message.as_ref() {
            Message::System { content } => system.push(content.clone()),
            other => messages.push(other.clone()),
        }
    }
    (system.join("\n\n"), messages)
}

impl Serve for DriverModel {
    type Family = family::Completion;

    fn descriptor(&self) -> HandlerDescriptor {
        let family = FamilyDescriptor::Completion {
            model: self.label.clone(),
            capabilities: ProviderCapabilities::default(),
        };
        HandlerDescriptor {
            key: model_key(self.label.as_str()),
            family,
            layers: Vec::new(),
        }
    }

    async fn serve(&self, kind: EffectKind, _: Dispatch) -> Reply {
        let EffectKind::Completion { request, .. } = kind else {
            return Reply::Outcome(Err(ErrorReport::new(
                ErrorKind::HandlerUnavailable,
                format!("{} answers completions only", self.label.as_str()),
            )));
        };
        let (system, messages) = driver_request(&request);
        let tools: Vec<_> = request
            .tools
            .iter()
            .map(|tool| tool.as_ref().clone())
            .collect();
        let driver = self.driver.clone();
        let turn = self
            .tokio
            .spawn(async move { driver.next_turn(&system, &messages, &tools).await })
            .await;
        match turn {
            Ok(Ok(turn)) => Reply::Outcome(Ok(Answered::Completion(Arc::new(self.response(turn))))),
            Ok(Err(error)) => Reply::Outcome(Err(ErrorReport::new(
                ErrorKind::Provider,
                format!("{error:#}"),
            ))),
            Err(join) => {
                Reply::Outcome(Err(ErrorReport::new(ErrorKind::Internal, join.to_string())))
            }
        }
    }
}
