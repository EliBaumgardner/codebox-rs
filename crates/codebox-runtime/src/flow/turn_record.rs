//! The turn record every hook event of a turn shares, as TreeJev's `src/flow/turn-record.ts` keeps it:
//! `<global>/sessions/<project key>/<session>/turn.json` under a lock file, with the last 20 turns in
//! `history/`.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Result, bail};
use chrono::Utc;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};

pub const KEPT_TURNS: usize = 20;

pub const SESSION_RETENTION_MS: u64 = 30 * 24 * 60 * 60 * 1000;

const STALE_LOCK_MS: u64 = 10_000;

const LOCK_WAIT_MS: u64 = STALE_LOCK_MS + 2_000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnDelegation {
    pub tree_id: String,
    pub instruction: String,
    pub from_step: String,
    pub satisfied: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TurnEventRecord {
    pub event: String,
    pub at: String,
    pub ms: u64,
    pub result: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnHalt {
    pub reason: String,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnRecord {
    pub session_id: String,
    pub project_dir: String,
    pub turn: u64,
    pub started_at: String,
    pub prompt: String,
    pub steps: IndexMap<String, Value>,
    pub values: IndexMap<String, Value>,
    pub checks_owed: Vec<String>,
    pub trees_owed: Vec<String>,
    pub delegations: Vec<TurnDelegation>,
    pub tree_runs: Vec<Value>,
    pub events: Vec<TurnEventRecord>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_runs: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub halted: Option<TurnHalt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed: Option<bool>,
    #[serde(flatten)]
    pub extra: IndexMap<String, Value>,
}

struct LockGuard {
    path: PathBuf,
    file: Option<File>,
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        self.file.take();
        let _ = fs::remove_file(&self.path);
    }
}

/// Resolves `path` against the current directory and normalizes `.` and `..` without following symlinks.
pub(crate) fn resolve_path(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        normalized
    }
}

/// Replaces every UTF-16 code unit outside `A-Za-z0-9_-` with `_`.
pub(crate) fn replace_non_ident_utf16(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for unit in input.encode_utf16() {
        if unit < 128 && matches!(unit as u8, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-')
        {
            out.push(unit as u8 as char);
        } else {
            out.push('_');
        }
    }
    out
}

/// Sanitizes a session id for folder paths, falling back to `unknown` when empty.
pub(crate) fn clean_session(session_id: &str) -> String {
    let cleaned = replace_non_ident_utf16(session_id);
    if cleaned.is_empty() {
        "unknown".to_string()
    } else {
        cleaned
    }
}

/// Current epoch timestamp in milliseconds.
pub(crate) fn current_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn iso_now() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn empty_record(project_dir: &Path, session_id: &str, turn: u64, prompt: &str) -> TurnRecord {
    TurnRecord {
        session_id: session_id.to_string(),
        project_dir: resolve_path(project_dir).to_string_lossy().into_owned(),
        turn,
        started_at: iso_now(),
        prompt: prompt.to_string(),
        steps: IndexMap::new(),
        values: IndexMap::new(),
        checks_owed: Vec::new(),
        trees_owed: Vec::new(),
        delegations: Vec::new(),
        tree_runs: Vec::new(),
        events: Vec::new(),
        reported_runs: None,
        halted: None,
        resumed: None,
        extra: IndexMap::new(),
    }
}

fn merge_turn_json(raw: &str, base_record: TurnRecord) -> Option<TurnRecord> {
    let Value::Object(stored) = serde_json::from_str::<Value>(raw).ok()? else {
        return None;
    };
    let Value::Object(mut merged) = serde_json::to_value(&base_record).ok()? else {
        return None;
    };
    for (key, value) in stored {
        merged.insert(key, value);
    }
    serde_json::from_value(Value::Object(merged)).ok()
}

fn lock_is_stale(lock_path: &Path) -> bool {
    let Ok(meta) = fs::metadata(lock_path) else {
        return false;
    };
    let Ok(modified) = meta.modified() else {
        return false;
    };
    SystemTime::now()
        .duration_since(modified)
        .is_ok_and(|age| age > Duration::from_millis(STALE_LOCK_MS))
}

fn lock_holder_is_gone(lock_path: &Path) -> bool {
    let Ok(raw) = fs::read_to_string(lock_path) else {
        return false;
    };
    let digits: String = raw
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let Ok(holder) = digits.parse::<u32>() else {
        return false;
    };
    if holder == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        if cfg!(target_os = "linux") && Path::new("/proc").is_dir() {
            return !Path::new("/proc").join(holder.to_string()).exists();
        }
        if let Ok(output) = std::process::Command::new("kill")
            .args(["-0", &holder.to_string()])
            .output()
        {
            if output.status.success() {
                return false;
            }
            let stderr = String::from_utf8_lossy(&output.stderr).to_ascii_lowercase();
            return !stderr.contains("permitted");
        }
    }
    false
}

fn with_session_lock<T>(dir: &Path, action: impl FnOnce() -> Result<T>) -> Result<T> {
    fs::create_dir_all(dir)?;
    let lock_path = dir.join(".lock");
    let deadline = Instant::now() + Duration::from_millis(LOCK_WAIT_MS);
    let guard = loop {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(mut file) => {
                let mut guard = LockGuard {
                    path: lock_path.clone(),
                    file: None,
                };
                file.write_all(std::process::id().to_string().as_bytes())?;
                guard.file = Some(file);
                break guard;
            }
            Err(_) => {
                if lock_is_stale(&lock_path) || lock_holder_is_gone(&lock_path) {
                    let _ = fs::remove_file(&lock_path);
                    continue;
                }
                if Instant::now() > deadline {
                    bail!(
                        "Turn record for {} is locked by another hook",
                        dir.display()
                    );
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
    };
    let result = action();
    drop(guard);
    result
}

fn write_atomically(file_path: &Path, record: &TurnRecord) -> Result<()> {
    let mut tmp_os = file_path.as_os_str().to_os_string();
    tmp_os.push(format!(".{}.tmp", std::process::id()));
    let temporary = PathBuf::from(tmp_os);
    let text = serde_json::to_string_pretty(record)?;
    fs::write(&temporary, text)?;
    if let Err(err) = fs::rename(&temporary, file_path) {
        let _ = fs::remove_file(&temporary);
        return Err(err.into());
    }
    Ok(())
}

fn sorted_json_files(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".json"))
        .collect();
    files.sort();
    files
}

pub fn global_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TREEJEV_GLOBAL_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join(".treejev");
    }
    PathBuf::from(".treejev")
}

pub fn project_key(project_dir: &Path) -> String {
    let absolute = resolve_path(project_dir);
    let digest = Sha1::digest(absolute.as_os_str().as_encoded_bytes());
    let hash = format!(
        "{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3]
    );
    let base = absolute
        .file_name()
        .map(|name| name.to_string_lossy())
        .unwrap_or_default();
    let cleaned = replace_non_ident_utf16(&base);
    let name = if cleaned.is_empty() {
        "root"
    } else {
        cleaned.as_str()
    };
    format!("{name}-{hash}")
}

pub fn session_dir(global: &Path, project_dir: &Path, session_id: &str) -> PathBuf {
    global
        .join("sessions")
        .join(project_key(project_dir))
        .join(clean_session(session_id))
}

pub fn turn_record_path(global: &Path, project_dir: &Path, session_id: &str) -> PathBuf {
    session_dir(global, project_dir, session_id).join("turn.json")
}

pub fn read_turn(global: &Path, project_dir: &Path, session_id: &str) -> TurnRecord {
    let fallback = empty_record(project_dir, session_id, 0, "");
    let path = turn_record_path(global, project_dir, session_id);
    let Ok(raw) = fs::read_to_string(path) else {
        return fallback;
    };
    merge_turn_json(&raw, fallback.clone()).unwrap_or(fallback)
}

pub fn prune_old_sessions(global: &Path, now_ms: u64) {
    let sessions_root = global.join("sessions");
    let Ok(projects) = fs::read_dir(&sessions_root) else {
        return;
    };
    for project in projects.flatten() {
        let Ok(sessions) = fs::read_dir(project.path()) else {
            continue;
        };
        for session in sessions.flatten() {
            let session_path = session.path();
            let Ok(meta) = fs::metadata(&session_path) else {
                continue;
            };
            let Ok(modified) = meta.modified() else {
                continue;
            };
            let mtime_ms = modified
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            if now_ms.saturating_sub(mtime_ms) > SESSION_RETENTION_MS {
                if session_path.is_dir() {
                    let _ = fs::remove_dir_all(&session_path);
                } else {
                    let _ = fs::remove_file(&session_path);
                }
            }
        }
    }
}

pub fn start_turn(
    global: &Path,
    project_dir: &Path,
    session_id: &str,
    prompt: &str,
) -> Result<TurnRecord> {
    let dir = session_dir(global, project_dir, session_id);
    let record_path = turn_record_path(global, project_dir, session_id);
    prune_old_sessions(global, current_time_ms());

    with_session_lock(&dir, || {
        let mut previous_turn = 0u64;
        if record_path.exists() {
            let raw = fs::read_to_string(&record_path)?;
            let previous: Value = serde_json::from_str(&raw)?;
            previous_turn = previous
                .get("turn")
                .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
                .unwrap_or(0);
            let history_dir = dir.join("history");
            fs::create_dir_all(&history_dir)?;
            fs::rename(
                &record_path,
                history_dir.join(format!("{previous_turn:06}.json")),
            )?;
            let kept = sorted_json_files(&history_dir);
            let remove_count = kept.len().saturating_sub(KEPT_TURNS);
            for old in kept.into_iter().take(remove_count) {
                let _ = fs::remove_file(history_dir.join(old));
            }
        }
        let record = empty_record(project_dir, session_id, previous_turn + 1, prompt);
        write_atomically(&record_path, &record)?;
        Ok(record)
    })
}

pub fn update_turn(
    global: &Path,
    project_dir: &Path,
    session_id: &str,
    mutate: impl FnOnce(&mut TurnRecord),
) -> Result<TurnRecord> {
    let dir = session_dir(global, project_dir, session_id);
    with_session_lock(&dir, || {
        let mut record = read_turn(global, project_dir, session_id);
        mutate(&mut record);
        write_atomically(&turn_record_path(global, project_dir, session_id), &record)?;
        Ok(record)
    })
}

pub fn read_turn_history(global: &Path, project_dir: &Path, session_id: &str) -> Vec<TurnRecord> {
    let history_dir = session_dir(global, project_dir, session_id).join("history");
    if !history_dir.exists() {
        return Vec::new();
    }
    sorted_json_files(&history_dir)
        .into_iter()
        .filter_map(|name| {
            let raw = fs::read_to_string(history_dir.join(name)).ok()?;
            serde_json::from_str::<TurnRecord>(&raw)
                .ok()
                .or_else(|| merge_turn_json(&raw, empty_record(project_dir, session_id, 0, "")))
        })
        .collect()
}
