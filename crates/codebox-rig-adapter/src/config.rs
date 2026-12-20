//! Configuration & prompt override loading for `codebox-rig` (supports GEPA/RRSI trials).

use anyhow::{Context, Result};
use codebox_guardrails::AgentRole;
use codebox_runtime::flow::plugins::{
    installed_plugins_path, plugin_env_name, resolve_plugin_path,
};
use codebox_runtime::{PermissionMode, SubagentRoute, TurnMode, TurnProfile};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Parsed from `--turn-profile <toml>` so GEPA/RRSI can vary policies without recompiling.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnProfileOverride {
    #[serde(default = "default_max_turns")]
    pub max_turns: usize,
    /// Experimental navigation and implementation prompt, opt in per run.
    #[serde(default)]
    pub source_first: bool,
    /// Only replace whole, byte-identical reads in an outgoing request.
    #[serde(default)]
    pub deduplicate_reads: bool,
    /// Local coder experiment. Leave this many reply tokens for a first edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_reserve_tokens: Option<std::num::NonZeroU32>,
    /// Require a changed source file before a local repair can complete.
    #[serde(default)]
    pub require_edit: bool,
    /// Retain revalidated read exchanges after a local length cutoff.
    #[serde(default)]
    pub retain_restart_reads: bool,
    #[serde(default)]
    pub mode: Option<TurnMode>,
    #[serde(default)]
    pub permission_mode: Option<PermissionMode>,
    #[serde(default)]
    pub subagent_route: Option<SubagentRoute>,
    #[serde(default)]
    pub active_guardrails: Option<Vec<String>>,
    /// Situation rules (`when.<situation> = "message"`): a message the model reads on entering a situation.
    /// See `kernel_situation`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub situation_rules: std::collections::BTreeMap<String, String>,
}

fn default_max_turns() -> usize {
    24
}

impl Default for TurnProfileOverride {
    fn default() -> Self {
        Self {
            max_turns: default_max_turns(),
            source_first: false,
            deduplicate_reads: false,
            edit_reserve_tokens: None,
            require_edit: false,
            retain_restart_reads: false,
            mode: None,
            permission_mode: None,
            subagent_route: None,
            active_guardrails: None,
            situation_rules: std::collections::BTreeMap::new(),
        }
    }
}

impl TurnProfileOverride {
    /// Minimal zero-dependency parser for flat `turn_profile.toml` key/value files.
    pub fn from_toml_str(raw: &str) -> Result<Self> {
        let mut cfg = Self::default();
        for (idx, line) in raw.lines().enumerate() {
            if let Some((k, v)) = line.split_once('=')
                && let Some(name) = k.trim().strip_prefix("when.")
            {
                // A rule's message is a quoted string that may hold `#` and `=`; \n and \" are its escapes.
                anyhow::ensure!(
                    crate::kernel_situation::SITUATIONS.contains(&name),
                    "unknown situation `{name}` at line {}; known: {}",
                    idx + 1,
                    crate::kernel_situation::SITUATIONS.join(", ")
                );
                let v = v.trim();
                anyhow::ensure!(
                    v.len() >= 2 && v.starts_with('"') && v.ends_with('"'),
                    "a situation rule's message must be one quoted string, at line {}",
                    idx + 1
                );
                let text = v[1..v.len() - 1].replace("\\n", "\n").replace("\\\"", "\"");
                anyhow::ensure!(!text.trim().is_empty(), "empty situation rule at line {}", idx + 1);
                cfg.situation_rules.insert(name.to_string(), text);
                continue;
            }
            let trimmed = line.split('#').next().unwrap_or("").trim();
            if trimmed.is_empty() || trimmed.starts_with('[') {
                continue;
            }
            let Some((k, v)) = trimmed.split_once('=') else {
                anyhow::bail!("invalid TOML syntax at line {}: `{trimmed}`", idx + 1);
            };
            let key = k.trim();
            let val = v.trim();
            let unquote = |s: &str| s.trim_matches('"').trim_matches('\'').to_string();
            match key {
                "deduplicate_reads" => {
                    cfg.deduplicate_reads = val.parse().context("invalid deduplicate_reads")?
                }
                "require_edit" => cfg.require_edit = val.parse().context("invalid require_edit")?,
                "retain_restart_reads" => {
                    cfg.retain_restart_reads =
                        val.parse().context("invalid retain_restart_reads")?;
                }
                "edit_reserve_tokens" => {
                    cfg.edit_reserve_tokens =
                        Some(val.parse().context("invalid edit_reserve_tokens")?);
                }
                "source_first" => cfg.source_first = val.parse().context("invalid source_first")?,
                "max_turns" => {
                    cfg.max_turns = val
                        .parse()
                        .with_context(|| format!("invalid max_turns `{val}`"))?;
                }
                "mode" => {
                    let s = unquote(val);
                    cfg.mode = Some(
                        serde_json::from_value(serde_json::Value::String(s.clone()))
                            .with_context(|| format!("invalid TurnMode `{s}`"))?,
                    );
                }
                "permission_mode" => {
                    let s = unquote(val);
                    cfg.permission_mode = Some(
                        serde_json::from_value(serde_json::Value::String(s.clone()))
                            .with_context(|| format!("invalid PermissionMode `{s}`"))?,
                    );
                }
                "subagent_route" => {
                    let s = unquote(val);
                    cfg.subagent_route = Some(
                        serde_json::from_value(serde_json::Value::String(s.clone()))
                            .with_context(|| format!("invalid SubagentRoute `{s}`"))?,
                    );
                }
                "active_guardrails" => {
                    let inner = val.trim_start_matches('[').trim_end_matches(']');
                    let items: Vec<String> = inner
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(unquote)
                        .collect();
                    cfg.active_guardrails = Some(items);
                }
                unknown => {
                    anyhow::bail!(
                        "unknown turn-profile key `{unknown}` at line {}; known keys: max_turns, source_first, deduplicate_reads, edit_reserve_tokens, require_edit, retain_restart_reads, mode, permission_mode, subagent_route, active_guardrails, when.<situation>",
                        idx + 1
                    );
                }
            }
        }
        Ok(cfg)
    }

    pub fn from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read turn profile `{}`", path.display()))?;
        Self::from_toml_str(&raw)
    }

    /// Applies the explicit settings over a classified profile. When the permission mode is
    /// overridden and the guardrails are not, the guardrails follow the new permission mode, so
    /// a turn classified read-only but run with writes allowed still runs every write check.
    pub fn apply_to(&self, mut profile: TurnProfile) -> TurnProfile {
        if let Some(m) = self.mode {
            profile.mode = m;
        }
        if let Some(pm) = self.permission_mode {
            if profile.permission_mode != pm && self.active_guardrails.is_none() {
                profile.active_guardrails = TurnProfile::default_guardrails(pm);
            }
            profile.permission_mode = pm;
        }
        if let Some(r) = self.subagent_route {
            profile.subagent_route = r;
        }
        if let Some(g) = &self.active_guardrails {
            profile.active_guardrails = g.clone();
        }
        profile
    }
}

/// Provider endpoint & credential settings resolved from environment or CLI overrides.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelProviderConfig {
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    #[serde(skip_serializing)]
    pub api_key: Option<String>,
}

impl ModelProviderConfig {
    pub fn from_env() -> Self {
        let provider = std::env::var("CODEBOX_PROVIDER")
            .unwrap_or_else(|_| "openai".to_string())
            .to_lowercase();
        let base_url = std::env::var("CODEBOX_BASE_URL")
            .or_else(|_| std::env::var("OPENAI_BASE_URL"))
            .ok()
            .filter(|s| !s.trim().is_empty());
        let api_key = std::env::var("CODEBOX_API_KEY")
            .or_else(|_| std::env::var("OPENAI_API_KEY"))
            .or_else(|_| std::env::var("ANTHROPIC_API_KEY"))
            .or_else(|_| std::env::var("GEMINI_API_KEY"))
            .ok()
            .filter(|s| !s.trim().is_empty());
        let model = std::env::var("CODEBOX_MODEL")
            .map(|m| Self::normalize_model_for(&provider, &m))
            .unwrap_or_else(|_| Self::default_model_for(&provider));

        Self {
            provider,
            model,
            base_url,
            api_key,
        }
    }

    pub fn default_model_for(provider: &str) -> String {
        match provider.to_lowercase().as_str() {
            "claude-cli" | "claude_cli" | "claude-code" => "sonnet".to_string(),
            "agy-cli" | "agy" | "antigravity" | "gemini-pro" => {
                "gemini-4-hydrogen-high".to_string()
            }
            "gemini-cli" | "gemini_cli" | "codex-cli" | "codex" | "codex_cli" => String::new(),
            "bridge" | "desktop-bridge" | "http-bridge" => "gemini-4-neon".to_string(),
            "anthropic" => "claude-sonnet-4-6".to_string(),
            "gemini" => "gemini-2.5-flash".to_string(),
            _ => "gpt-5-mini".to_string(),
        }
    }

    /// Normalizes friendly display names or shorthand aliases into valid provider model IDs.
    /// In particular, `agy` requires kebab-case model slugs (e.g. `gemini-4-neon`,
    /// `gemini-4-hydrogen-high`) and rejects display strings like `"Gemini 4 Neon"`.
    pub fn normalize_model_for(provider: &str, raw_model: &str) -> String {
        let trimmed = raw_model.trim();
        if trimmed.is_empty() {
            return String::new();
        }
        match provider.to_lowercase().as_str() {
            "agy-cli" | "agy" | "antigravity" | "gemini-pro" => {
                let slug = trimmed
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join("-")
                    .to_lowercase();
                match slug.as_str() {
                    "neon" | "gemini-4-neon" => "gemini-4-neon".to_string(),
                    "hydrogen"
                    | "hydrogen-high"
                    | "gemini-4-hydrogen"
                    | "gemini-4-hydrogen-high" => "gemini-4-hydrogen-high".to_string(),
                    "hydrogen-low" | "gemini-4-hydrogen-low" => "gemini-4-hydrogen-low".to_string(),
                    "hydrogen-medium" | "gemini-4-hydrogen-medium" => {
                        "gemini-4-hydrogen-medium".to_string()
                    }
                    "hydrogen-xhigh" | "gemini-4-hydrogen-xhigh" => {
                        "gemini-4-hydrogen-xhigh".to_string()
                    }
                    "carbon" | "gemini-4-carbon" => "gemini-4-carbon".to_string(),
                    "argon" | "gemini-4-argon" => "gemini-4-argon".to_string(),
                    _ if trimmed.contains(char::is_whitespace) => slug,
                    _ => trimmed.to_string(),
                }
            }
            _ => trimmed.to_string(),
        }
    }

    pub fn is_claude_cli(&self) -> bool {
        matches!(
            self.provider.as_str(),
            "claude-cli" | "claude_cli" | "claude-code"
        )
    }

    pub fn is_cli_driver(&self) -> bool {
        matches!(
            self.provider.as_str(),
            "claude-cli"
                | "claude_cli"
                | "claude-code"
                | "agy-cli"
                | "agy"
                | "antigravity"
                | "gemini-pro"
                | "gemini-cli"
                | "gemini_cli"
                | "codex-cli"
                | "codex"
                | "codex_cli"
        )
    }

    pub fn is_bridge(&self) -> bool {
        matches!(
            self.provider.as_str(),
            "bridge" | "desktop-bridge" | "http-bridge"
        )
    }

    pub fn is_live_configured(&self) -> bool {
        self.is_cli_driver()
            || self.is_bridge()
            || self.api_key.is_some()
            || self.base_url.is_some()
    }
}

/// Builds a fresh model driver for a subagent (an analyst, an inquiry worker or a workflow
/// stage). Fresh means no shared CLI `--resume` state, so a child never sees the parent's
/// conversation and a second opinion is really blind.
#[derive(Clone)]
pub struct SubagentFactory(
    pub  std::sync::Arc<
        dyn Fn() -> Option<Box<dyn crate::model_driver::ModelTurnDriver>> + Send + Sync,
    >,
);

impl std::fmt::Debug for SubagentFactory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SubagentFactory(..)")
    }
}

/// How a turn's `TurnProfile` is decided before any explicit override applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnClassifierChoice {
    /// The keyword heuristic only (offline; the library default).
    Heuristic,
    /// TypeSafe Jev with confidence floors, falling back to the heuristic when unavailable.
    Jev,
}

impl TurnClassifierChoice {
    /// `CODEBOX_CLASSIFIER=heuristic` turns Jev off; anything else asks for Jev.
    pub fn from_env() -> Self {
        match std::env::var("CODEBOX_CLASSIFIER")
            .map(|v| v.trim().to_lowercase())
            .as_deref()
        {
            Ok("heuristic") | Ok("off") | Ok("none") => Self::Heuristic,
            _ => Self::Jev,
        }
    }
}

/// `CODEBOX_DELEGATE` is what CodeBox's `delegate-step.sh` sets while another agent builds a
/// delegated step; a run under it is the delegate, which may never touch `Tests/`.
fn delegate_role_from_env() -> AgentRole {
    match std::env::var("CODEBOX_DELEGATE") {
        Ok(v) if !v.trim().is_empty() => AgentRole::Delegate,
        _ => AgentRole::Primary,
    }
}

/// `CODEBOX_DELEGATE_OWNED_PATHS` (a `:`-separated path list) names the source files a delegate
/// owns while it runs; the primary agent is refused writes to them until it finishes.
fn delegate_owned_paths_from_env() -> Vec<PathBuf> {
    std::env::var_os("CODEBOX_DELEGATE_OWNED_PATHS")
        .map(|raw| {
            std::env::split_paths(&raw)
                .filter(|p| !p.as_os_str().is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Full runtime configuration passed into `HarnessRunner`.
#[derive(Debug, Clone)]
pub struct HarnessConfig {
    pub project_dir: PathBuf,
    pub codebox_dir: PathBuf,
    pub turn_profile_override: TurnProfileOverride,
    pub inquiry_prompt: Option<String>,
    pub analyst_prompt: Option<String>,
    pub provider: ModelProviderConfig,
    pub cassette_out: Option<PathBuf>,
    pub agent_role: AgentRole,
    pub delegate_owned_paths: Vec<PathBuf>,
    /// Overrides how subagent drivers are built (tests inject scripted drivers here); when
    /// `None` they are built from `provider`.
    pub subagent_factory: Option<SubagentFactory>,
    /// Whether this run may start subagents. A subagent's own run has it off, so subagents
    /// never nest.
    pub allow_subagents: bool,
    pub turn_classifier: TurnClassifierChoice,
}

/// Where CodeBox is when no `--codebox-dir` names it: the folder `TREEJEV_PLUGIN_CODEBOX` gives, then
/// a `Documents/GitHub/CodeBox` checkout under the home folder when one exists, then the folder Claude
/// Code's plugin registry gives for `codebox` in this project, and that checkout's path otherwise.
pub fn default_codebox_dir(project_dir: &Path) -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    codebox_dir_from(
        std::env::var_os(plugin_env_name("codebox")).map(PathBuf::from),
        &home,
        project_dir,
        &installed_plugins_path(&home),
    )
}

fn codebox_dir_from(
    named: Option<PathBuf>,
    home: &Path,
    project_dir: &Path,
    registry_file: &Path,
) -> PathBuf {
    if let Some(dir) = named.filter(|dir| !dir.as_os_str().is_empty()) {
        return dir;
    }
    let checkout = home.join("Documents").join("GitHub").join("CodeBox");
    if checkout.is_dir() {
        return checkout;
    }
    resolve_plugin_path("codebox", project_dir, registry_file).unwrap_or(checkout)
}

impl HarnessConfig {
    pub fn for_project(project_dir: impl Into<PathBuf>) -> Self {
        let project_dir = project_dir.into();
        Self {
            project_dir: project_dir.clone(),
            codebox_dir: default_codebox_dir(&project_dir),
            turn_profile_override: TurnProfileOverride::default(),
            inquiry_prompt: None,
            analyst_prompt: None,
            provider: ModelProviderConfig::from_env(),
            cassette_out: None,
            agent_role: delegate_role_from_env(),
            delegate_owned_paths: delegate_owned_paths_from_env(),
            subagent_factory: None,
            allow_subagents: true,
            turn_classifier: TurnClassifierChoice::Heuristic,
        }
    }

    pub fn with_overrides(
        mut self,
        turn_profile_path: Option<&Path>,
        inquiry_prompt_path: Option<&Path>,
        analyst_prompt_path: Option<&Path>,
    ) -> Result<Self> {
        if let Some(p) = turn_profile_path {
            self.turn_profile_override = TurnProfileOverride::from_file(p)?;
        }
        if let Some(p) = inquiry_prompt_path {
            self.inquiry_prompt = Some(
                fs::read_to_string(p)
                    .with_context(|| format!("failed to read inquiry prompt `{}`", p.display()))?,
            );
        }
        if let Some(p) = analyst_prompt_path {
            self.analyst_prompt = Some(
                fs::read_to_string(p)
                    .with_context(|| format!("failed to read analyst prompt `{}`", p.display()))?,
            );
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_names_situation_rules_with_any_text_in_one_quoted_string() {
        let cfg = TurnProfileOverride::from_toml_str(concat!(
            "edit_reserve_tokens = 804 # a comment\n",
            "when.edit_public_fail = \"Read check #2's output = first.\\nThen \\\"fix\\\" it.\"\n",
        ))
        .unwrap();
        assert_eq!(cfg.edit_reserve_tokens.map(|v| v.get()), Some(804));
        assert_eq!(
            cfg.situation_rules.get("edit_public_fail").map(String::as_str),
            Some("Read check #2's output = first.\nThen \"fix\" it.")
        );
        assert!(TurnProfileOverride::from_toml_str("when.somewhere = \"x\"").is_err());
        assert!(TurnProfileOverride::from_toml_str("when.edit_unchecked = unquoted").is_err());
        assert!(TurnProfileOverride::from_toml_str("when.edit_unchecked = \"  \"").is_err());
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("codebox-dir-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn codebox_dir_takes_the_named_folder_then_the_home_checkout_then_the_registry() {
        let home = scratch("home");
        let project = scratch("project");
        let installed = home.join("installed");
        fs::create_dir_all(&installed).unwrap();
        let registry = home.join("installed_plugins.json");
        fs::write(
            &registry,
            serde_json::json!({"plugins": {"codebox@codebox": [{"scope": "user", "installPath": installed}]}}).to_string(),
        )
        .unwrap();
        let checkout = home.join("Documents").join("GitHub").join("CodeBox");

        assert_eq!(
            codebox_dir_from(None, &home, &project, &registry),
            installed
        );
        assert_eq!(
            codebox_dir_from(None, &home, &project, &home.join("absent.json")),
            checkout
        );

        fs::create_dir_all(&checkout).unwrap();
        assert_eq!(codebox_dir_from(None, &home, &project, &registry), checkout);
        assert_eq!(
            codebox_dir_from(Some(PathBuf::new()), &home, &project, &registry),
            checkout
        );

        let named = PathBuf::from("/named/CodeBox");
        assert_eq!(
            codebox_dir_from(Some(named.clone()), &home, &project, &registry),
            named
        );

        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&project);
    }
}
