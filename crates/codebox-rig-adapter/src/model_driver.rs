//! What a model that is not one of Rig's own providers is driven through: a subscription command line or the
//! desktop bridge answers one request at a time with text and tool calls, and the kernel serves it as a model.
//! `ScriptedDriver` answers from a list, for tests.

use anyhow::Result;
use async_trait::async_trait;
use rig_core::completion::message::Message;
use rig_core::completion::ToolDefinition;
use serde::{Deserialize, Serialize};

use crate::TraceToolCall;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelTurnResponse {
    pub text: String,
    pub tool_calls: Vec<TraceToolCall>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_creation_tokens: u64,
}

#[async_trait]
pub trait ModelTurnDriver: Send + Sync {
    async fn next_turn(
        &self,
        system_prompt: &str,
        messages: &[Message],
        tools: &[ToolDefinition],
    ) -> Result<ModelTurnResponse>;
}

/// Deterministic scripted driver for offline unit & integration tests.
pub struct ScriptedDriver {
    turns: tokio::sync::Mutex<std::collections::VecDeque<ModelTurnResponse>>,
}

impl ScriptedDriver {
    pub fn new(turns: Vec<ModelTurnResponse>) -> Self {
        Self {
            turns: tokio::sync::Mutex::new(turns.into()),
        }
    }
}

#[async_trait]
impl ModelTurnDriver for ScriptedDriver {
    async fn next_turn(
        &self,
        _system_prompt: &str,
        _messages: &[Message],
        _tools: &[ToolDefinition],
    ) -> Result<ModelTurnResponse> {
        let mut q = self.turns.lock().await;
        Ok(q.pop_front().unwrap_or(ModelTurnResponse {
            text: "Done.".to_string(),
            tool_calls: vec![],
            prompt_tokens: 10,
            completion_tokens: 5,
            ..Default::default()
        }))
    }
}
