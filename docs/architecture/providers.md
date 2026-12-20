# How a request reaches the model

[configured_models_for_session](../../crates/codebox-rig-adapter/src/kernel_models.rs) resolves the selected vendor and model. A CLI or bridge gets a driver through the connector. API routes use Rig provider implementations.

| Selection | Behavior to verify |
|---|---|
| `openai` | A custom base URL selects the local compatible backend. Without one, the native API route applies. |
| `anthropic`, `gemini` | The configured API vendor is retained with its endpoint and key. |
| `claude-cli` | Native CLI tool calls use a loopback tool server by default. `CODEBOX_CLAUDE_TOOLS=text` selects the text path. |
| `agy-cli`, `codex-cli` | Support session resume. Compare the first full request with subsequent deltas. |
| `gemini-cli` | Declares full-history resend. |
| `bridge` | Uses the desktop reply channel and session chat key. |

[CLI configuration](../../crates/codebox-cli/src/main.rs) gives explicit options precedence. Unconfigured interactive use can fall back to Claude CLI. The [PC launcher](../../scripts/codebox-pc) separately supplies local coder defaults.

A resume-capable backend can still resend. Check `resumed_steps` and `full_history_steps` in [cli_driver.rs](../../crates/codebox-rig-adapter/src/cli_driver.rs). Do not infer cache hits from either count.

[Transport checks](../../docs/architecture/routes.md), [Bridge](../../docs/architecture/bridge.md), [Map](../../docs/architecture/README.md)
