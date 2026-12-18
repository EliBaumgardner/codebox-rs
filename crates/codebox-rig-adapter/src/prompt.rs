//! The system prompt the harness gives a turn: one fixed text for a workspace turn, so a provider's prefix cache
//! holds across turns, and the route's own text for an analysis or inquiry turn.

use codebox_runtime::TurnMode;

use crate::TurnPolicyBridge;
use crate::config::HarnessConfig;

/// Providers with server-side KV prefix caching + persistent `--resume` benefit far more
/// from a byte-immutable system prompt & tool catalog than from a smaller Turn-1 Chat stub.
pub(crate) fn preserves_kv_prefix_cache(config: &HarnessConfig) -> bool {
    config.provider.is_claude_cli() || config.provider.provider == "anthropic"
}

/// The loop's system prompt for work in a project. It names the loop's own tools.
pub(crate) const WORKSPACE_PROMPT: &str = "You are codebox-rig, a disciplined software engineering agent. \
     Inspect before acting using the mounted workspace tools (`list_dir`, `find_files`, `read_file`, `search_files`, `change_directory`). \
     When writes are permitted, always use `edit_file` or `write_file` (never `run_shell` sed/redirects) so CodeBox guardrails apply. \
     Keep tool calls minimal and accurate. If a `[SESSION_STATE ...]` line appears in a user message, honor its updated directory, permission mode, and backend.";

pub(crate) fn build_system_prompt(
    config: &HarnessConfig,
    policy: &TurnPolicyBridge,
    has_prior_tool_activity: bool,
) -> String {
    if policy.profile.mode == TurnMode::Chat
        && !has_prior_tool_activity
        && !preserves_kv_prefix_cache(config)
        && config.inquiry_prompt.is_none()
    {
        return "You are codebox-rig, a concise engineering assistant.".to_string();
    }

    if let Some(custom) = match policy.profile.mode {
        TurnMode::Inquiry | TurnMode::Chat => config.inquiry_prompt.as_deref(),
        TurnMode::Analysis | TurnMode::Deep => config.analyst_prompt.as_deref(),
        TurnMode::Code => None,
    } {
        return custom.to_string();
    }

    // Byte-immutable workspace system prompt so `--resume` KV prefix caches never bust
    // when `cwd`, `permission_mode`, or `TurnMode` shifts mid-session.
    WORKSPACE_PROMPT.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebox_runtime::{PermissionMode, TurnProfile};
    use std::path::PathBuf;

    #[test]
    fn workspace_system_prompt_is_byte_immutable_across_dir_and_mode_changes() {
        let cfg_a = HarnessConfig::for_project(PathBuf::from("/tmp/proj_a"));
        let cfg_b = HarnessConfig::for_project(PathBuf::from("/tmp/proj_b"));
        let inquiry = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "where is processBlock",
            "cxx",
        ));
        let code = TurnPolicyBridge::from_profile(TurnProfile::classify_heuristic(
            "implement commit_safe in Source/Engine.cpp",
            "cxx",
        ));

        assert_eq!(
            build_system_prompt(&cfg_a, &inquiry, false),
            build_system_prompt(&cfg_b, &code, true)
        );
    }

    #[test]
    fn claude_cli_keeps_system_prompt_immutable_across_routes() {
        let mut cfg = HarnessConfig::for_project(PathBuf::from("/tmp/proj_cache"));
        cfg.provider.provider = "claude-cli".to_string();
        cfg.provider.model = "sonnet".to_string();
        let mut chat = TurnProfile::classify_heuristic("hello", "general");
        chat.permission_mode = PermissionMode::WorkspaceWrite;
        let mut audit = TurnProfile::classify_heuristic("audit src/lib.rs", "general");
        audit.permission_mode = PermissionMode::WorkspaceWrite;
        let code = TurnProfile::classify_heuristic("fix bug in src/lib.rs", "general");

        let chat = build_system_prompt(&cfg, &TurnPolicyBridge::from_profile(chat), false);
        let audit = build_system_prompt(&cfg, &TurnPolicyBridge::from_profile(audit), false);
        let code = build_system_prompt(&cfg, &TurnPolicyBridge::from_profile(code), true);
        assert_eq!((&chat, &audit), (&audit, &code));
    }
}
