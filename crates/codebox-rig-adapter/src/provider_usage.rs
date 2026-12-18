//! Provider-aware usage and quota telemetry for the `codebox-rig` TUI top bar.
//!
//! Dynamically adapts to the active provider:
//! - `agy-cli`: polls `agy usage --json` for active 5h / weekly account quota.
//! - `claude-cli`: queries Anthropic's OAuth usage endpoint using local Claude Code
//!   credentials (Keychain / `~/.claude/.credentials.json`) via stdin-fed curl config
//!   so tokens never appear in argv, falling back to estimated session USD cost.
//! - `codex-cli`: reads the latest local `~/.codex/sessions/**/*.jsonl` rollout file
//!   for `rate_limits` (`primary` 5h / `secondary` weekly used percent), falling back
//!   to session turn/token counts.
//! - `gemini-cli`: reports session token and request counts parsed from Gemini CLI stats.
//! - Direct APIs (`anthropic`, `gemini`, `openai`): estimates cumulative session USD cost.
//! - Local (`llamacpp` / custom `base_url`): reports `local`.
//! - `bridge`: reads live `Current usage` / `Weekly limit` % from Gemini Desktop
//!   Settings (`scripts/bridge-nudge.sh --usage`) via macOS Accessibility, falling
//!   back to session turn count. The read brings Gemini's window to the front, so it
//!   runs once per completed turn count, a failed read included, never on a timer.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const SUBPROCESS_TIMEOUT: Duration = Duration::from_secs(6);
const BRIDGE_USAGE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderUsageSnapshot {
    /// Short dynamic label matching the active provider (e.g. `Agy`, `Claude`, `Codex`, `Gemini`).
    pub label: String,
    /// Compact display string shown next to `Context:` (e.g. `5% 5h / 43% 7d`, `100% wk`, `$0.12`).
    pub summary: String,
    /// Primary utilization percentage (0..=100) for warning coloring, when quota-based.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_pct: Option<u64>,
    /// Telemetry source tag (e.g. `agy_cli`, `claude_oauth`, `codex_rollout`, `api_cost`).
    pub source: String,
    /// Unix epoch milliseconds when this snapshot was collected.
    #[serde(default)]
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Default)]
pub struct ProviderUsageQuery {
    pub provider: String,
    pub model: String,
    pub has_custom_base_url: bool,
    pub prompts_completed: usize,
    pub session_prompt_tokens: u64,
    pub session_completion_tokens: u64,
    pub session_cache_read_tokens: u64,
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Returns the concise human-readable header label for a provider.
pub fn provider_usage_label(provider: &str, has_custom_base_url: bool) -> &'static str {
    match provider.trim().to_ascii_lowercase().as_str() {
        "agy-cli" | "agy" | "antigravity" | "gemini-pro" => "Agy",
        "claude-cli" | "claude_cli" | "claude-code" => "Claude",
        "codex-cli" | "codex" | "codex_cli" => "Codex",
        "gemini-cli" | "gemini_cli" => "Gemini",
        "anthropic" => "Anthropic",
        "gemini" => "Gemini API",
        "llamacpp" | "llama-cpp" | "local" => "Local",
        "bridge" | "desktop-bridge" | "http-bridge" => "Bridge",
        "openai" if !has_custom_base_url => "OpenAI",
        _ if has_custom_base_url => "Local",
        _ => "Usage",
    }
}

/// Computes a fast, synchronous usage snapshot for providers that do not require
/// network or subprocess polling (direct APIs, local models, Gemini CLI session stats,
/// and bridge). Returns `None` for providers that should be polled asynchronously.
pub fn compute_sync_provider_usage(query: &ProviderUsageQuery) -> Option<ProviderUsageSnapshot> {
    let norm = query.provider.trim().to_ascii_lowercase();
    let label = provider_usage_label(&norm, query.has_custom_base_url).to_string();
    let updated_at_ms = now_epoch_ms();

    match norm.as_str() {
        "agy-cli" | "agy" | "antigravity" | "gemini-pro" | "claude-cli" | "claude_cli"
        | "claude-code" | "codex-cli" | "codex" | "codex_cli" | "bridge" | "desktop-bridge"
        | "http-bridge" => None,
        "gemini-cli" | "gemini_cli" => {
            let new_in = query
                .session_prompt_tokens
                .saturating_sub(query.session_cache_read_tokens);
            let total_tok = new_in + query.session_completion_tokens;
            let summary = if total_tok > 0 {
                format!(
                    "{} tok ({} req)",
                    format_compact_count(total_tok),
                    query.prompts_completed
                )
            } else {
                format!("{} req", query.prompts_completed)
            };
            Some(ProviderUsageSnapshot {
                label,
                summary,
                used_pct: None,
                source: "gemini_session".to_string(),
                updated_at_ms,
            })
        }
        "llamacpp" | "llama-cpp" | "local" => Some(ProviderUsageSnapshot {
            label,
            summary: "local".to_string(),
            used_pct: None,
            source: "local".to_string(),
            updated_at_ms,
        }),
        _ if query.has_custom_base_url && norm != "anthropic" && norm != "gemini" => {
            Some(ProviderUsageSnapshot {
                label,
                summary: "local".to_string(),
                used_pct: None,
                source: "local".to_string(),
                updated_at_ms,
            })
        }
        _ => {
            let cost = estimate_cost_usd(
                &norm,
                &query.model,
                query.session_prompt_tokens,
                query.session_completion_tokens,
                query.session_cache_read_tokens,
            );
            Some(ProviderUsageSnapshot {
                label,
                summary: format_usd(cost),
                used_pct: None,
                source: "api_cost".to_string(),
                updated_at_ms,
            })
        }
    }
}

/// Fetches live provider usage asynchronously, falling back cleanly when external
/// quota sources are unavailable.
pub async fn fetch_provider_usage(query: &ProviderUsageQuery) -> Option<ProviderUsageSnapshot> {
    if let Some(sync_snap) = compute_sync_provider_usage(query) {
        return Some(sync_snap);
    }

    let norm = query.provider.trim().to_ascii_lowercase();
    match norm.as_str() {
        "agy-cli" | "agy" | "antigravity" | "gemini-pro" => fetch_agy_usage().await,
        "claude-cli" | "claude_cli" | "claude-code" => match fetch_claude_oauth_usage().await {
            Some(snap) => Some(snap),
            None => {
                let cost = estimate_cost_usd(
                    "anthropic",
                    &query.model,
                    query.session_prompt_tokens,
                    query.session_completion_tokens,
                    query.session_cache_read_tokens,
                );
                Some(ProviderUsageSnapshot {
                    label: "Claude".to_string(),
                    summary: format!("~{}", format_usd(cost)),
                    used_pct: None,
                    source: "claude_session_cost".to_string(),
                    updated_at_ms: now_epoch_ms(),
                })
            }
        },
        "codex-cli" | "codex" | "codex_cli" => match fetch_codex_rollout_usage().await {
            Some(snap) => Some(snap),
            None => Some(ProviderUsageSnapshot {
                label: "Codex".to_string(),
                summary: format!("{} req", query.prompts_completed),
                used_pct: None,
                source: "codex_session".to_string(),
                updated_at_ms: now_epoch_ms(),
            }),
        },
        "bridge" | "desktop-bridge" | "http-bridge" => {
            match fetch_bridge_usage(query.prompts_completed).await {
                Some(snap) => Some(snap),
                None => {
                    let unit = if query.prompts_completed == 1 {
                        "turn"
                    } else {
                        "turns"
                    };
                    Some(ProviderUsageSnapshot {
                        label: "Bridge".to_string(),
                        summary: format!("{} {unit}", query.prompts_completed),
                        used_pct: None,
                        source: "bridge".to_string(),
                        updated_at_ms: now_epoch_ms(),
                    })
                }
            }
        }
        _ => None,
    }
}

// ============================================================================
// 1. Agy CLI (`agy usage --json`)
// ============================================================================

#[derive(Debug, Deserialize)]
struct AgyUsageEnvelope {
    #[serde(default)]
    status: String,
    #[serde(default)]
    command: Option<AgyUsageCommand>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageCommand {
    #[serde(default)]
    data: Option<AgyUsageData>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageData {
    #[serde(default)]
    groups: Vec<AgyUsageGroup>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageGroup {
    #[serde(default)]
    buckets: Vec<AgyUsageBucket>,
}

#[derive(Debug, Deserialize)]
struct AgyUsageBucket {
    #[serde(default)]
    window: String,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    remaining_fraction: f64,
}

/// Parses the JSON output of `agy usage --json` into a `ProviderUsageSnapshot`.
pub fn parse_agy_usage_json(raw: &str) -> Option<ProviderUsageSnapshot> {
    let env: AgyUsageEnvelope = serde_json::from_str(raw.trim()).ok()?;
    if !env.status.is_empty() && !env.status.eq_ignore_ascii_case("SUCCESS") {
        return None;
    }
    let groups = env.command?.data?.groups;
    let mut buckets: Vec<&AgyUsageBucket> = groups
        .iter()
        .flat_map(|g| g.buckets.iter())
        .filter(|b| !b.disabled)
        .collect();
    if buckets.is_empty() {
        buckets = groups.iter().flat_map(|g| g.buckets.iter()).collect();
    }
    if buckets.is_empty() {
        return None;
    }

    let mut five_hour: Option<u64> = None;
    let mut weekly: Option<u64> = None;
    let mut fallback: Option<(String, u64)> = None;

    for b in buckets {
        let used = ((1.0 - b.remaining_fraction.clamp(0.0, 1.0)) * 100.0).round() as u64;
        let win = b.window.trim().to_ascii_lowercase();
        if win == "5h" || win.contains("5h") || win.contains("five") {
            five_hour = Some(five_hour.map_or(used, |cur| cur.max(used)));
        } else if win == "weekly" || win == "7d" || win.contains("week") {
            weekly = Some(weekly.map_or(used, |cur| cur.max(used)));
        } else if fallback.is_none() {
            let tag = if win.is_empty() {
                "quota".to_string()
            } else {
                win
            };
            fallback = Some((tag, used));
        }
    }

    let (summary, used_pct) = match (five_hour, weekly) {
        (Some(h5), Some(wk)) => (format!("{h5}% 5h / {wk}% wk"), Some(h5.max(wk))),
        (Some(h5), None) => (format!("{h5}% 5h"), Some(h5)),
        (None, Some(wk)) => (format!("{wk}% wk"), Some(wk)),
        (None, None) => {
            let (tag, pct) = fallback?;
            (format!("{pct}% {tag}"), Some(pct))
        }
    };

    Some(ProviderUsageSnapshot {
        label: "Agy".to_string(),
        summary,
        used_pct,
        source: "agy_cli".to_string(),
        updated_at_ms: now_epoch_ms(),
    })
}

async fn fetch_agy_usage() -> Option<ProviderUsageSnapshot> {
    let bin = std::env::var("CODEBOX_AGY_BIN")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "agy".to_string());
    let fut = Command::new(bin)
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let output = tokio::time::timeout(SUBPROCESS_TIMEOUT, fut)
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    parse_agy_usage_json(&stdout)
}

// ============================================================================
// 2. Claude Code OAuth Usage (`https://api.anthropic.com/api/oauth/usage`)
// ============================================================================

#[derive(Debug, Deserialize)]
struct ClaudeCredentialsFile {
    #[serde(rename = "claudeAiOauth", default)]
    claude_ai_oauth: Option<ClaudeOAuthTokens>,
}

#[derive(Debug, Deserialize)]
struct ClaudeOAuthTokens {
    #[serde(rename = "accessToken", default)]
    access_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ClaudeOAuthUsageResponse {
    #[serde(default)]
    five_hour: Option<ClaudeUsageWindow>,
    #[serde(default)]
    seven_day: Option<ClaudeUsageWindow>,
}

#[derive(Debug, Deserialize)]
struct ClaudeUsageWindow {
    #[serde(default)]
    utilization: Option<f64>,
}

/// Parses Anthropic's `/api/oauth/usage` JSON payload into a `ProviderUsageSnapshot`.
pub fn parse_claude_oauth_usage_json(raw: &str) -> Option<ProviderUsageSnapshot> {
    let resp: ClaudeOAuthUsageResponse = serde_json::from_str(raw.trim()).ok()?;
    let h5 = resp
        .five_hour
        .and_then(|w| w.utilization)
        .map(|v| v.clamp(0.0, 100.0).round() as u64);
    let d7 = resp
        .seven_day
        .and_then(|w| w.utilization)
        .map(|v| v.clamp(0.0, 100.0).round() as u64);

    let (summary, used_pct) = match (h5, d7) {
        (Some(a), Some(b)) => (format!("{a}% 5h / {b}% 7d"), Some(a.max(b))),
        (Some(a), None) => (format!("{a}% 5h"), Some(a)),
        (None, Some(b)) => (format!("{b}% 7d"), Some(b)),
        (None, None) => return None,
    };

    Some(ProviderUsageSnapshot {
        label: "Claude".to_string(),
        summary,
        used_pct,
        source: "claude_oauth".to_string(),
        updated_at_ms: now_epoch_ms(),
    })
}

async fn read_claude_oauth_access_token() -> Option<String> {
    // 1. Try macOS Keychain ("Claude Code-credentials")
    #[cfg(target_os = "macos")]
    {
        let fut = Command::new("security")
            .args([
                "find-generic-password",
                "-s",
                "Claude Code-credentials",
                "-w",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output();
        if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(3), fut).await
            && out.status.success()
            && let Ok(text) = String::from_utf8(out.stdout)
            && let Ok(creds) = serde_json::from_str::<ClaudeCredentialsFile>(text.trim())
            && let Some(tok) = creds
                .claude_ai_oauth
                .and_then(|o| o.access_token)
                .filter(|t| !t.trim().is_empty())
        {
            return Some(tok);
        }
    }

    // 2. Fallback to ~/.claude/.credentials.json (Linux / file-backed Claude Code)
    if let Some(home) = std::env::var_os("HOME") {
        let path = PathBuf::from(home)
            .join(".claude")
            .join(".credentials.json");
        if let Ok(text) = tokio::fs::read_to_string(path).await
            && let Ok(creds) = serde_json::from_str::<ClaudeCredentialsFile>(text.trim())
            && let Some(tok) = creds
                .claude_ai_oauth
                .and_then(|o| o.access_token)
                .filter(|t| !t.trim().is_empty())
        {
            return Some(tok);
        }
    }
    None
}

async fn fetch_claude_oauth_usage() -> Option<ProviderUsageSnapshot> {
    let token = read_claude_oauth_access_token().await?;
    // Pass Authorization header via curl `-K -` on stdin so the token never appears in argv/ps.
    let mut child = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            "5",
            "-K",
            "-",
            "https://api.anthropic.com/api/oauth/usage",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    if let Some(mut stdin) = child.stdin.take() {
        let sanitized = token.replace(['\r', '\n', '"'], "");
        let cfg = format!(
            "header = \"Authorization: Bearer {sanitized}\"\n\
             header = \"anthropic-beta: oauth-2025-04-20\"\n\
             header = \"User-Agent: codebox-rig\"\n"
        );
        let _ = stdin.write_all(cfg.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    let output = tokio::time::timeout(SUBPROCESS_TIMEOUT, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    parse_claude_oauth_usage_json(&stdout)
}

// ============================================================================
// 3. Codex CLI Rollout Rate Limits (`~/.codex/sessions/**/*.jsonl`)
// ============================================================================

#[derive(Debug, Deserialize)]
struct CodexRolloutLine {
    #[serde(default)]
    payload: Option<CodexRolloutPayload>,
}

#[derive(Debug, Deserialize)]
struct CodexRolloutPayload {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    rate_limits: Option<CodexRateLimits>,
}

#[derive(Debug, Deserialize)]
struct CodexRateLimits {
    #[serde(default)]
    primary: Option<CodexRateWindow>,
    #[serde(default)]
    secondary: Option<CodexRateWindow>,
}

#[derive(Debug, Deserialize)]
struct CodexRateWindow {
    #[serde(default)]
    used_percent: Option<f64>,
    #[serde(default)]
    window_minutes: Option<u64>,
}

fn codex_window_label(window_minutes: Option<u64>, fallback: &str) -> String {
    match window_minutes {
        Some(300) => "5h".to_string(),
        Some(10080) => "wk".to_string(),
        Some(m) if m >= 1440 && m % 1440 == 0 => format!("{}d", m / 1440),
        Some(m) if m >= 60 && m % 60 == 0 => format!("{}h", m / 60),
        Some(m) => format!("{m}m"),
        None => fallback.to_string(),
    }
}

/// Parses the most recent `token_count` / `rate_limits` event from a Codex rollout JSONL.
pub fn parse_codex_rollout_rate_limits(contents: &str) -> Option<ProviderUsageSnapshot> {
    for line in contents.lines().rev() {
        if !line.contains("rate_limits") || !line.contains("token_count") {
            continue;
        }
        let Ok(parsed) = serde_json::from_str::<CodexRolloutLine>(line) else {
            continue;
        };
        let Some(payload) = parsed.payload else {
            continue;
        };
        if payload.kind != "token_count" {
            continue;
        }
        let Some(rl) = payload.rate_limits else {
            continue;
        };
        let p = rl.primary.and_then(|w| {
            w.used_percent.map(|pct| {
                (
                    pct.clamp(0.0, 100.0).round() as u64,
                    codex_window_label(w.window_minutes, "5h"),
                )
            })
        });
        let s = rl.secondary.and_then(|w| {
            w.used_percent.map(|pct| {
                (
                    pct.clamp(0.0, 100.0).round() as u64,
                    codex_window_label(w.window_minutes, "wk"),
                )
            })
        });
        let (summary, used_pct) = match (p, s) {
            (Some((a, la)), Some((b, lb))) => (format!("{a}% {la} / {b}% {lb}"), Some(a.max(b))),
            (Some((a, la)), None) => (format!("{a}% {la}"), Some(a)),
            (None, Some((b, lb))) => (format!("{b}% {lb}"), Some(b)),
            (None, None) => continue,
        };
        return Some(ProviderUsageSnapshot {
            label: "Codex".to_string(),
            summary,
            used_pct,
            source: "codex_rollout".to_string(),
            updated_at_ms: now_epoch_ms(),
        });
    }
    None
}

fn find_latest_jsonl(dir: &Path, best: &mut Option<(SystemTime, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            find_latest_jsonl(&path, best);
        } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            if best.as_ref().is_none_or(|(best_t, _)| mtime > *best_t) {
                *best = Some((mtime, path));
            }
        }
    }
}

async fn fetch_codex_rollout_usage() -> Option<ProviderUsageSnapshot> {
    let home = std::env::var_os("HOME")?;
    let sessions_dir = PathBuf::from(home).join(".codex").join("sessions");
    tokio::task::spawn_blocking(move || {
        let mut latest = None;
        find_latest_jsonl(&sessions_dir, &mut latest);
        let (_, path) = latest?;
        let contents = std::fs::read_to_string(path).ok()?;
        parse_codex_rollout_rate_limits(&contents)
    })
    .await
    .ok()?
}

// ============================================================================
// 4. Gemini Desktop Bridge (`scripts/bridge-nudge.sh --usage` via macOS AX)
// ============================================================================

#[derive(Debug, Deserialize)]
struct BridgeAxUsageResponse {
    #[serde(default)]
    current_pct: Option<u64>,
    #[serde(default)]
    weekly_pct: Option<u64>,
}

/// Parses JSON emitted by `scripts/bridge-nudge.sh --usage` (e.g. `{"current_pct":10,"weekly_pct":7}`).
pub fn parse_bridge_ax_usage_json(raw: &str) -> Option<ProviderUsageSnapshot> {
    let resp: BridgeAxUsageResponse = serde_json::from_str(raw.trim()).ok()?;
    let cur = resp.current_pct.map(|v| v.min(100));
    let wk = resp.weekly_pct.map(|v| v.min(100));
    let (summary, used_pct) = match (cur, wk) {
        (Some(c), Some(w)) => (format!("{c}% / {w}% wk"), Some(c.max(w))),
        (Some(c), None) => (format!("{c}%"), Some(c)),
        (None, Some(w)) => (format!("{w}% wk"), Some(w)),
        (None, None) => return None,
    };
    Some(ProviderUsageSnapshot {
        label: "Bridge".to_string(),
        summary,
        used_pct,
        source: "bridge_ax".to_string(),
        updated_at_ms: now_epoch_ms(),
    })
}

fn locate_bridge_nudge_script() -> Option<PathBuf> {
    if let Ok(cmd) = std::env::var("CODEBOX_BRIDGE_NUDGE_CMD") {
        let trimmed = cmd.trim();
        if !trimmed.is_empty() {
            let path = PathBuf::from(trimmed);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1) {
            let candidate = ancestor.join("scripts/bridge-nudge.sh");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let manifest_candidate = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join("scripts/bridge-nudge.sh"));
    manifest_candidate.filter(|p| p.is_file())
}

struct BridgeUsageRead {
    prompts_completed: usize,
    snapshot: Option<ProviderUsageSnapshot>,
}

async fn fetch_bridge_usage(prompts_completed: usize) -> Option<ProviderUsageSnapshot> {
    static LAST_READ: OnceLock<Mutex<Option<BridgeUsageRead>>> = OnceLock::new();
    let last_read = LAST_READ.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = last_read.lock()
        && let Some(read) = guard.as_ref()
        && read.prompts_completed == prompts_completed
    {
        return read.snapshot.clone();
    }

    let snapshot = read_bridge_usage().await;
    if let Ok(mut guard) = last_read.lock() {
        *guard = Some(BridgeUsageRead {
            prompts_completed,
            snapshot: snapshot.clone(),
        });
    }
    snapshot
}

async fn read_bridge_usage() -> Option<ProviderUsageSnapshot> {
    let script = locate_bridge_nudge_script()?;
    let fut = Command::new("bash")
        .arg(&script)
        .arg("--usage")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let output = tokio::time::timeout(BRIDGE_USAGE_TIMEOUT, fut)
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8(output.stdout).ok()?;
    parse_bridge_ax_usage_json(&stdout)
}

// ============================================================================
// 5. API Cost Estimation & Formatting Helpers
// ============================================================================

/// Estimates cumulative USD cost for direct API providers based on nominal per-1M token rates.
/// `prompt_tokens` includes `cache_read_tokens`; cached reads are billed at 10% of input rate.
pub fn estimate_cost_usd(
    provider: &str,
    model: &str,
    prompt_tokens: u64,
    completion_tokens: u64,
    cache_read_tokens: u64,
) -> f64 {
    let m = model.to_ascii_lowercase();
    let p = provider.to_ascii_lowercase();
    // (input_usd_per_1m, output_usd_per_1m)
    let (in_rate, out_rate) = if m.contains("opus") {
        (15.0, 75.0)
    } else if m.contains("sonnet") {
        (3.0, 15.0)
    } else if m.contains("haiku") {
        (0.8, 4.0)
    } else if m.contains("flash") {
        (0.15, 0.60)
    } else if m.contains("gemini") {
        (1.25, 10.0)
    } else if m.contains("o3") || m.contains("o4-mini") {
        (1.10, 4.40)
    } else if m.contains("gpt-4o-mini") {
        (0.15, 0.60)
    } else if m.contains("gpt-4o") || m.contains("gpt-5") {
        (2.50, 10.0)
    } else if p.contains("anthropic") || p.contains("claude") {
        (3.0, 15.0)
    } else if p.contains("gemini") {
        (1.25, 10.0)
    } else {
        (2.50, 10.0)
    };

    let uncached_in = prompt_tokens.saturating_sub(cache_read_tokens) as f64;
    let cached_in = cache_read_tokens as f64;
    let out = completion_tokens as f64;
    (uncached_in * in_rate + cached_in * (in_rate * 0.1) + out * out_rate) / 1_000_000.0
}

fn format_usd(cost: f64) -> String {
    if cost < 0.01 && cost > 0.0 {
        format!("${cost:.3}")
    } else {
        format!("${cost:.2}")
    }
}

fn format_compact_count(n: u64) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    if n < 10_000 {
        let k = n as f64 / 1_000.0;
        let s = format!("{k:.1}");
        return format!("{}k", s.trim_end_matches(".0"));
    }
    if n < 1_000_000 {
        return format!("{}k", n / 1_000);
    }
    let m = n as f64 / 1_000_000.0;
    let s = format!("{m:.1}");
    format!("{}M", s.trim_end_matches(".0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_agy_usage_json_with_weekly_and_disabled_5h() {
        let raw = r#"{
            "status": "SUCCESS",
            "command": {
                "name": "usage",
                "data": {
                    "groups": [{
                        "name": "Gemini Models",
                        "buckets": [
                            {"id": "gemini-weekly", "window": "weekly", "remaining_fraction": 0.0},
                            {"id": "gemini-5h", "window": "5h", "disabled": true, "remaining_fraction": 1.0}
                        ]
                    }]
                }
            }
        }"#;
        let snap = parse_agy_usage_json(raw).expect("should parse agy usage");
        assert_eq!(snap.label, "Agy");
        assert_eq!(snap.summary, "100% wk");
        assert_eq!(snap.used_pct, Some(100));
        assert_eq!(snap.source, "agy_cli");
    }

    #[test]
    fn parses_agy_usage_json_with_both_active_windows() {
        let raw = r#"{
            "status": "SUCCESS",
            "command": {
                "data": {
                    "groups": [{
                        "buckets": [
                            {"window": "5h", "remaining_fraction": 0.58},
                            {"window": "weekly", "remaining_fraction": 0.82}
                        ]
                    }]
                }
            }
        }"#;
        let snap = parse_agy_usage_json(raw).unwrap();
        assert_eq!(snap.summary, "42% 5h / 18% wk");
        assert_eq!(snap.used_pct, Some(42));
    }

    #[test]
    fn parses_claude_oauth_usage_json() {
        let raw = r#"{
            "five_hour": {"utilization": 5.0, "resets_at": "2026-12-13T01:19:59Z"},
            "seven_day": {"utilization": 43.0, "resets_at": "2026-12-17T15:59:59Z"}
        }"#;
        let snap = parse_claude_oauth_usage_json(raw).unwrap();
        assert_eq!(snap.label, "Claude");
        assert_eq!(snap.summary, "5% 5h / 43% 7d");
        assert_eq!(snap.used_pct, Some(43));
        assert_eq!(snap.source, "claude_oauth");
    }

    #[test]
    fn parses_codex_rollout_rate_limits_from_latest_event() {
        let jsonl = concat!(
            r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":10.0,"window_minutes":300},"secondary":{"used_percent":2.0,"window_minutes":10080}}}}"#,
            "\n",
            r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":23.0,"window_minutes":300},"secondary":{"used_percent":4.0,"window_minutes":10080}}}}"#,
            "\n"
        );
        let snap = parse_codex_rollout_rate_limits(jsonl).unwrap();
        assert_eq!(snap.label, "Codex");
        assert_eq!(snap.summary, "23% 5h / 4% wk");
        assert_eq!(snap.used_pct, Some(23));
        assert_eq!(snap.source, "codex_rollout");
    }

    #[test]
    fn computes_sync_usage_for_api_local_gemini_and_bridge() {
        let api = compute_sync_provider_usage(&ProviderUsageQuery {
            provider: "anthropic".into(),
            model: "claude-sonnet-4-5".into(),
            session_prompt_tokens: 100_000,
            session_completion_tokens: 10_000,
            session_cache_read_tokens: 50_000,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(api.label, "Anthropic");
        assert_eq!(api.summary, "$0.32");
        assert_eq!(api.used_pct, None);

        let local = compute_sync_provider_usage(&ProviderUsageQuery {
            provider: "openai".into(),
            model: "qwen".into(),
            has_custom_base_url: true,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(local.label, "Local");
        assert_eq!(local.summary, "local");

        let gemini = compute_sync_provider_usage(&ProviderUsageQuery {
            provider: "gemini-cli".into(),
            prompts_completed: 3,
            session_prompt_tokens: 12_000,
            session_completion_tokens: 2_400,
            session_cache_read_tokens: 0,
            ..Default::default()
        })
        .unwrap();
        assert_eq!(gemini.label, "Gemini");
        assert_eq!(gemini.summary, "14k tok (3 req)");

        assert!(
            compute_sync_provider_usage(&ProviderUsageQuery {
                provider: "bridge".into(),
                prompts_completed: 2,
                ..Default::default()
            })
            .is_none()
        );
    }

    #[test]
    fn parses_bridge_ax_usage_json() {
        let snap = parse_bridge_ax_usage_json(r#"{"current_pct":10,"weekly_pct":7}"#).unwrap();
        assert_eq!(snap.label, "Bridge");
        assert_eq!(snap.summary, "10% / 7% wk");
        assert_eq!(snap.used_pct, Some(10));
        assert_eq!(snap.source, "bridge_ax");
    }
}
