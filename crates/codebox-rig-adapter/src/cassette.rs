//! Passive secret-scrubbed effect recording (`rig-cassette` compatible JSONL).
//!
//! Writes append-only effect logs for live `codebox-rig` sessions without blocking
//! or mutating harness prompts, trees, or Rust code.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Scrubs API keys, Bearer tokens, and common secret patterns before persisting logs or capsules.
pub fn scrub_secrets(input: &str) -> String {
    let mut out = input.to_string();

    // Redact Bearer tokens
    let mut result = String::with_capacity(out.len());
    let mut rest = out.as_str();
    while let Some(idx) = rest.find("Bearer ") {
        result.push_str(&rest[..idx]);
        result.push_str("Bearer [REDACTED]");
        let after = &rest[idx + "Bearer ".len()..];
        let tok_len = after
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == '}')
            .unwrap_or(after.len());
        rest = &after[tok_len..];
    }
    result.push_str(rest);
    out = result;

    // Redact well-known key prefixes
    for prefix in [
        "sk-ant-",
        "sk-proj-",
        "sk-",
        "AIza",
        "ghp_",
        "gho_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
    ] {
        let mut scrubbed = String::with_capacity(out.len());
        let mut cur = out.as_str();
        while let Some(idx) = cur.find(prefix) {
            let after = &cur[idx + prefix.len()..];
            let tok_len = after
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .unwrap_or(after.len());
            if tok_len >= 8 {
                scrubbed.push_str(&cur[..idx]);
                scrubbed.push_str("[REDACTED_SECRET]");
                cur = &after[tok_len..];
            } else {
                scrubbed.push_str(&cur[..idx + prefix.len()]);
                cur = after;
            }
        }
        scrubbed.push_str(cur);
        out = scrubbed;
    }

    // Redact env-style secret assignments: KEY=value
    for key in [
        "CODEBOX_API_KEY=",
        "OPENAI_API_KEY=",
        "ANTHROPIC_API_KEY=",
        "GEMINI_API_KEY=",
    ] {
        let mut scrubbed = String::with_capacity(out.len());
        let mut cur = out.as_str();
        while let Some(idx) = cur.find(key) {
            scrubbed.push_str(&cur[..idx + key.len()]);
            let after = &cur[idx + key.len()..];
            let val_len = after
                .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == '}')
                .unwrap_or(after.len());
            scrubbed.push_str("[REDACTED]");
            cur = &after[val_len..];
        }
        scrubbed.push_str(cur);
        out = scrubbed;
    }

    out
}

fn is_token_count_key(lower_key: &str) -> bool {
    lower_key == "token_allocation"
        || lower_key == "tokens_estimated"
        || lower_key == "token_count"
        || lower_key == "token_limit"
        || lower_key == "token_budget"
        || lower_key == "tokenizer"
        || lower_key.ends_with("_tokens")
        || lower_key.ends_with("_token_count")
}

pub fn scrub_json(val: &serde_json::Value) -> serde_json::Value {
    match val {
        serde_json::Value::String(s) => serde_json::Value::String(scrub_secrets(s)),
        serde_json::Value::Array(arr) => {
            serde_json::Value::Array(arr.iter().map(scrub_json).collect())
        }
        serde_json::Value::Object(map) => {
            let mut next = serde_json::Map::new();
            for (k, v) in map {
                let lower = k.to_lowercase();
                if lower.contains("api_key")
                    || lower.contains("authorization")
                    || lower.contains("secret")
                    || lower.contains("token") && !is_token_count_key(&lower)
                {
                    next.insert(k.clone(), serde_json::Value::String("[REDACTED]".into()));
                } else {
                    next.insert(k.clone(), scrub_json(v));
                }
            }
            serde_json::Value::Object(next)
        }
        other => other.clone(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CassetteEffectRecord {
    pub timestamp_ms: u128,
    pub session_id: String,
    pub effect_kind: String,
    pub name: String,
    pub input: serde_json::Value,
    pub output: serde_json::Value,
    pub latency_ms: u64,
}

#[derive(Debug, Clone)]
pub struct CassetteEffectLogger {
    path: PathBuf,
}

impl CassetteEffectLogger {
    pub fn new(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        Ok(Self { path })
    }

    pub fn for_session(project_root: &Path, session_id: &str) -> Result<Self> {
        let sanitized: String = session_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Self::new(
            project_root
                .join(".codebox")
                .join("cassettes")
                .join(format!("{sanitized}.jsonl")),
        )
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn record(
        &self,
        session_id: &str,
        effect_kind: &str,
        name: &str,
        input: &serde_json::Value,
        output: &serde_json::Value,
        latency_ms: u64,
    ) -> Result<()> {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let rec = CassetteEffectRecord {
            timestamp_ms,
            session_id: session_id.to_string(),
            effect_kind: effect_kind.to_string(),
            name: name.to_string(),
            input: scrub_json(input),
            output: scrub_json(output),
            latency_ms,
        };
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        writeln!(file, "{}", serde_json::to_string(&rec)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_secrets_masks_api_keys_and_bearer_tokens() {
        let raw = "Authorization: Bearer my-secret-token-12345 key=sk-proj-abcdef1234567890 CODEBOX_API_KEY=AIzaSyDummyKey1234567890";
        let clean = scrub_secrets(raw);
        assert!(!clean.contains("my-secret-token-12345"));
        assert!(!clean.contains("sk-proj-abcdef1234567890"));
        assert!(!clean.contains("AIzaSyDummyKey1234567890"));
        assert!(clean.contains("[REDACTED]"));
    }

    #[test]
    fn cassette_logger_writes_scrubbed_jsonl() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("codebox_cassette_{stamp}.jsonl"));
        let logger = CassetteEffectLogger::new(&path).unwrap();
        logger
            .record(
                "s1",
                "model_call",
                "openai/gpt-5-mini",
                &serde_json::json!({"api_key": "sk-supersecret123456", "prompt": "hi Bearer tok99999"}),
                &serde_json::json!({"ok": true}),
                42,
            )
            .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("sk-supersecret123456"));
        assert!(!text.contains("tok99999"));
        let parsed: CassetteEffectRecord = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(parsed.latency_ms, 42);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn scrub_json_preserves_token_telemetry_while_redacting_auth_tokens() {
        let val = serde_json::json!({
            "tokens_estimated": true,
            "token_budget": 200000,
            "access_token": "secret-abc",
            "refresh_token": "secret-def"
        });
        let clean = scrub_json(&val);
        assert_eq!(clean["tokens_estimated"], true);
        assert_eq!(clean["token_budget"], 200000);
        assert_eq!(clean["access_token"], "[REDACTED]");
        assert_eq!(clean["refresh_token"], "[REDACTED]");
    }
}
