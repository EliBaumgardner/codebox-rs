//! Default-on local-staging -> Dropbox-archive session storage layer.
//!
//! Architecture:
//! 1. During an active interactive session, `RunTraceWriter` appends secret-scrubbed
//!    `RunTraceEvent` JSONL lines to a local staging directory outside target git repos
//!    (`~/.local/share/codebox-rig/active/<session_id>.jsonl`) so Dropbox sync never
//!    thrashes on live append-only files and target repos stay clean.
//! 2. On session exit (or `codebox-rig sessions sync`), completed traces are gzipped
//!    (`.jsonl.gz`) and moved into `<dropbox_root>/codebox-rig/sessions/` (auto-detecting
//!    `CODEBOX_DROPBOX_DIR`, `~/Library/CloudStorage/Dropbox`, or `~/Dropbox`), then
//!    deleted from local staging so the laptop does not accumulate duplicates.
//! 3. If Dropbox is not mounted, completed traces move to a bounded local archive
//!    (`~/.local/share/codebox-rig/archive/`) that automatically prunes the oldest
//!    entries once `max_local_archive_bytes` (default 100 MB) is exceeded.
//! 4. `list_sessions`, `read_session`, and `promote_to_capsule` let you review full
//!    untruncated transcripts and handpick specific turns into `.codebox/eval-ledger/capsules/`
//!    while blocking accidental `heldout` leakage.

use crate::RunTraceEvent;
use crate::cassette::scrub_secrets;
use crate::ledger::{FailureCapsule, FailureLedger};
use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_MAX_LOCAL_ARCHIVE_MB: u64 = 100;

#[derive(Debug, Clone)]
pub struct SessionStoreConfig {
    pub active_dir: PathBuf,
    pub local_archive_dir: PathBuf,
    pub dropbox_root: Option<PathBuf>,
    pub max_local_archive_bytes: u64,
}

impl SessionStoreConfig {
    /// Resolves default staging, local fallback archive, and macOS/env Dropbox root.
    pub fn from_env() -> Self {
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));

        let base = std::env::var("CODEBOX_SESSION_DIR")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local").join("share").join("codebox-rig"));

        let dropbox_root = detect_dropbox_root(&home);

        let max_mb = std::env::var("CODEBOX_SESSION_MAX_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_MAX_LOCAL_ARCHIVE_MB);

        Self {
            active_dir: base.join("active"),
            local_archive_dir: base.join("archive"),
            dropbox_root,
            max_local_archive_bytes: max_mb * 1024 * 1024,
        }
    }

    pub fn dropbox_codebox_dir(&self) -> Option<PathBuf> {
        self.dropbox_root.as_ref().map(|r| r.join("codebox-rig"))
    }

    pub fn dropbox_sessions_dir(&self) -> Option<PathBuf> {
        self.dropbox_codebox_dir().map(|d| d.join("sessions"))
    }

    pub fn dropbox_eval_artifacts_dir(&self) -> Option<PathBuf> {
        self.dropbox_codebox_dir().map(|d| d.join("eval-artifacts"))
    }

    pub fn dropbox_training_dir(&self) -> Option<PathBuf> {
        self.dropbox_codebox_dir().map(|d| d.join("training"))
    }
}

/// Auto-detects the local Dropbox folder (`CODEBOX_DROPBOX_DIR`, macOS File Provider
/// `~/Library/CloudStorage/Dropbox`, or classic `~/Dropbox`).
pub fn detect_dropbox_root(home: &Path) -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("CODEBOX_DROPBOX_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    let cloud_storage = home.join("Library").join("CloudStorage").join("Dropbox");
    if cloud_storage.is_dir() {
        return Some(cloud_storage);
    }
    let classic = home.join("Dropbox");
    if classic.is_dir() {
        return Some(classic);
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMetadata {
    pub session_id: String,
    pub started_at: u64,
    pub ended_at: u64,
    pub project_dir: String,
    pub provider: String,
    pub model: String,
    pub prompts_completed: usize,
    pub guardrail_interventions: usize,
    pub first_prompt_preview: String,
    pub storage_tier: String,
    pub trace_file: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinalizeReport {
    pub session_id: String,
    pub archived: bool,
    pub compressed: bool,
    pub storage_tier: String,
    pub archive_path: Option<PathBuf>,
    pub size_bytes: u64,
    pub pruned_local_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncReport {
    pub dropbox_connected: bool,
    pub dropbox_sessions_dir: Option<PathBuf>,
    pub synced_count: usize,
    pub synced_files: Vec<PathBuf>,
    pub pruned_local_files: usize,
}

#[derive(Debug, Clone)]
pub struct SessionStore {
    cfg: SessionStoreConfig,
}

impl SessionStore {
    pub fn new(cfg: SessionStoreConfig) -> Self {
        Self { cfg }
    }

    pub fn from_env() -> Self {
        Self::new(SessionStoreConfig::from_env())
    }

    pub fn config(&self) -> &SessionStoreConfig {
        &self.cfg
    }

    pub fn sanitize_id(session_id: &str) -> String {
        session_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }

    pub fn active_trace_path(&self, session_id: &str) -> PathBuf {
        let safe = Self::sanitize_id(session_id);
        self.cfg.active_dir.join(format!("{safe}.jsonl"))
    }

    /// Creates `<dropbox_root>/codebox-rig/{sessions,eval-artifacts,training}` if Dropbox is mounted.
    pub fn ensure_dropbox_layout(&self) -> Result<Option<PathBuf>> {
        let Some(root) = self.cfg.dropbox_codebox_dir() else {
            return Ok(None);
        };
        fs::create_dir_all(root.join("sessions"))?;
        fs::create_dir_all(root.join("eval-artifacts"))?;
        fs::create_dir_all(root.join("training"))?;
        Ok(Some(root))
    }

    /// Compresses a finished session trace and archives it to Dropbox (deleting the local copy),
    /// or to the bounded local archive if Dropbox is not mounted.
    pub fn finalize_session(
        &self,
        session_id: &str,
        mut meta: SessionMetadata,
    ) -> Result<FinalizeReport> {
        let active_path = self.active_trace_path(session_id);
        if !active_path.is_file() {
            return Ok(FinalizeReport {
                session_id: session_id.to_string(),
                archived: false,
                compressed: false,
                storage_tier: "none".to_string(),
                archive_path: None,
                size_bytes: 0,
                pruned_local_files: 0,
            });
        }

        let raw_len = fs::metadata(&active_path).map(|m| m.len()).unwrap_or(0);
        if raw_len == 0 {
            let _ = fs::remove_file(&active_path);
            return Ok(FinalizeReport {
                session_id: session_id.to_string(),
                archived: false,
                compressed: false,
                storage_tier: "none".to_string(),
                archive_path: None,
                size_bytes: 0,
                pruned_local_files: 0,
            });
        }

        let safe = Self::sanitize_id(session_id);
        let now = unix_now();
        if meta.ended_at == 0 {
            meta.ended_at = now;
        }
        meta.first_prompt_preview = scrub_secrets(&meta.first_prompt_preview);

        let (dest_dir, storage_tier) = if let Some(dbx_sessions) = self.cfg.dropbox_sessions_dir() {
            self.ensure_dropbox_layout()?;
            (dbx_sessions, "dropbox".to_string())
        } else {
            fs::create_dir_all(&self.cfg.local_archive_dir)?;
            (
                self.cfg.local_archive_dir.clone(),
                "local_archive".to_string(),
            )
        };

        let gz_dest = dest_dir.join(format!("{safe}.jsonl.gz"));
        let plain_dest = dest_dir.join(format!("{safe}.jsonl"));

        let (final_path, compressed) = if compress_file_gzip(&active_path, &gz_dest) {
            (gz_dest, true)
        } else {
            fs::copy(&active_path, &plain_dest).with_context(|| {
                format!(
                    "failed to copy session trace `{}` to `{}`",
                    active_path.display(),
                    plain_dest.display()
                )
            })?;
            (plain_dest, false)
        };

        // Remove local active staging file once archived
        let _ = fs::remove_file(&active_path);

        let size_bytes = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
        meta.storage_tier = storage_tier.clone();
        meta.trace_file = final_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        meta.size_bytes = size_bytes;

        let meta_path = dest_dir.join(format!("{safe}.meta.json"));
        let meta_json = serde_json::to_string_pretty(&meta)?;
        let _ = fs::write(&meta_path, format!("{meta_json}\n"));

        let pruned_local_files = if storage_tier == "local_archive" {
            self.prune_local_archive()?
        } else {
            0
        };

        Ok(FinalizeReport {
            session_id: session_id.to_string(),
            archived: true,
            compressed,
            storage_tier,
            archive_path: Some(final_path),
            size_bytes,
            pruned_local_files,
        })
    }

    /// Sweeps any unarchived files in `active_dir` or `local_archive_dir` into Dropbox.
    pub fn sync_pending(&self) -> Result<SyncReport> {
        let Some(dbx_sessions) = self.cfg.dropbox_sessions_dir() else {
            let pruned = self.prune_local_archive()?;
            return Ok(SyncReport {
                dropbox_connected: false,
                dropbox_sessions_dir: None,
                synced_count: 0,
                synced_files: Vec::new(),
                pruned_local_files: pruned,
            });
        };

        self.ensure_dropbox_layout()?;
        let mut synced_files = Vec::new();

        // 1. Archive leftover active .jsonl files
        if self.cfg.active_dir.is_dir() {
            for entry in fs::read_dir(&self.cfg.active_dir)?.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let events = read_trace_events_from_path(&path).unwrap_or_default();
                let meta = synthesize_metadata_from_events(stem, &path, "active", &events);
                let rep = self.finalize_session(stem, meta)?;
                if let Some(p) = rep.archive_path {
                    synced_files.push(p);
                }
            }
        }

        // 2. Move any local_archive traces + metadata into Dropbox and delete local copies
        if self.cfg.local_archive_dir.is_dir() {
            for entry in fs::read_dir(&self.cfg.local_archive_dir)?.flatten() {
                let path = entry.path();
                let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if !(fname.ends_with(".jsonl.gz")
                    || fname.ends_with(".jsonl")
                    || fname.ends_with(".meta.json"))
                {
                    continue;
                }
                let dest = dbx_sessions.join(fname);
                if fname.ends_with(".meta.json")
                    && let Ok(raw) = fs::read_to_string(&path)
                    && let Ok(mut meta) = serde_json::from_str::<SessionMetadata>(&raw)
                {
                    meta.storage_tier = "dropbox".to_string();
                    if let Ok(updated) = serde_json::to_string_pretty(&meta) {
                        let _ = fs::write(&dest, format!("{updated}\n"));
                        let _ = fs::remove_file(&path);
                        continue;
                    }
                }
                fs::copy(&path, &dest)?;
                let _ = fs::remove_file(&path);
                if !fname.ends_with(".meta.json") {
                    synced_files.push(dest);
                }
            }
        }

        Ok(SyncReport {
            dropbox_connected: true,
            dropbox_sessions_dir: Some(dbx_sessions),
            synced_count: synced_files.len(),
            synced_files,
            pruned_local_files: 0,
        })
    }

    /// Enforces `max_local_archive_bytes` in `local_archive_dir` by pruning oldest files first.
    pub fn prune_local_archive(&self) -> Result<usize> {
        if !self.cfg.local_archive_dir.is_dir() {
            return Ok(0);
        }
        let mut files: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
        let mut total_bytes = 0u64;
        for entry in fs::read_dir(&self.cfg.local_archive_dir)?.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Ok(md) = fs::metadata(&path) else {
                continue;
            };
            let len = md.len();
            let modified = md.modified().unwrap_or(UNIX_EPOCH);
            total_bytes = total_bytes.saturating_add(len);
            files.push((path, len, modified));
        }

        if total_bytes <= self.cfg.max_local_archive_bytes {
            return Ok(0);
        }

        files.sort_by_key(|(_, _, modified)| *modified);
        let mut pruned = 0usize;
        for (path, len, _) in files {
            if total_bytes <= self.cfg.max_local_archive_bytes {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total_bytes = total_bytes.saturating_sub(len);
                pruned += 1;
            }
        }
        Ok(pruned)
    }

    /// Lists all recorded sessions across active staging, local archive, and Dropbox (newest first).
    pub fn list_sessions(&self) -> Result<Vec<SessionMetadata>> {
        let mut by_id: HashMap<String, SessionMetadata> = HashMap::new();

        let mut scan_dirs: Vec<(PathBuf, &str)> = vec![
            (self.cfg.active_dir.clone(), "active"),
            (self.cfg.local_archive_dir.clone(), "local_archive"),
        ];
        if let Some(dbx) = self.cfg.dropbox_sessions_dir() {
            scan_dirs.push((dbx, "dropbox"));
        }

        for (dir, tier) in scan_dirs {
            if !dir.is_dir() {
                continue;
            }
            let mut traces_without_meta_yet: Vec<(String, PathBuf)> = Vec::new();
            for entry in fs::read_dir(&dir)?.flatten() {
                let path = entry.path();
                let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if let Some(id) = fname.strip_suffix(".meta.json") {
                    if let Ok(raw) = fs::read_to_string(&path)
                        && let Ok(mut meta) = serde_json::from_str::<SessionMetadata>(&raw)
                    {
                        meta.storage_tier = tier.to_string();
                        by_id.insert(id.to_string(), meta);
                    }
                    continue;
                }
                let trace_id = fname
                    .strip_suffix(".jsonl.gz")
                    .or_else(|| fname.strip_suffix(".jsonl"));
                if let Some(id) = trace_id {
                    traces_without_meta_yet.push((id.to_string(), path.clone()));
                }
            }
            // Traces are read only after every `.meta.json` in the folder: an online-only
            // Dropbox trace is downloaded when opened, so one with metadata is never opened.
            for (id, path) in traces_without_meta_yet {
                by_id.entry(id).or_insert_with_key(|id| {
                    let events = read_trace_events_from_path(&path).unwrap_or_default();
                    synthesize_metadata_from_events(id, &path, tier, &events)
                });
            }
        }

        let mut list: Vec<SessionMetadata> = by_id.into_values().collect();
        list.sort_by(|a, b| {
            b.ended_at
                .max(b.started_at)
                .cmp(&a.ended_at.max(a.started_at))
                .then_with(|| b.session_id.cmp(&a.session_id))
        });
        Ok(list)
    }

    /// Locates a session trace by exact ID or unique prefix across active, local archive, and Dropbox.
    pub fn find_session_trace(&self, id_or_prefix: &str) -> Result<PathBuf> {
        let needle = id_or_prefix.trim();
        let mut candidates = Vec::new();
        let mut dirs = vec![
            self.cfg.active_dir.clone(),
            self.cfg.local_archive_dir.clone(),
        ];
        if let Some(dbx) = self.cfg.dropbox_sessions_dir() {
            dirs.push(dbx);
        }

        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            for entry in fs::read_dir(&dir)?.flatten() {
                let path = entry.path();
                let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let Some(id) = fname
                    .strip_suffix(".jsonl.gz")
                    .or_else(|| fname.strip_suffix(".jsonl"))
                else {
                    continue;
                };
                if id == needle {
                    return Ok(path);
                }
                if id.starts_with(needle) || id.contains(needle) {
                    candidates.push(path);
                }
            }
        }

        match candidates.len() {
            0 => Err(anyhow!(
                "Session `{needle}` not found in active, local archive, or Dropbox."
            )),
            1 => Ok(candidates.remove(0)),
            n => Err(anyhow!(
                "Ambiguous session prefix `{needle}` matched {n} sessions; pass a more specific ID."
            )),
        }
    }

    /// Reads all `RunTraceEvent` records for a session (decompressing `.jsonl.gz` transparently).
    pub fn read_session(&self, id_or_prefix: &str) -> Result<(PathBuf, Vec<RunTraceEvent>)> {
        let path = self.find_session_trace(id_or_prefix)?;
        let events = read_trace_events_from_path(&path)?;
        Ok((path, events))
    }

    /// Handpicks a user turn from a recorded session and writes a secret-scrubbed `FailureCapsule`
    /// into `<project_dir>/.codebox/eval-ledger/capsules/<id>.json`.
    ///
    /// Enforces anti-leakage: refuses `split == "heldout"` unless `allow_heldout` is explicitly set.
    #[allow(clippy::too_many_arguments)]
    pub fn promote_to_capsule(
        &self,
        id_or_prefix: &str,
        turn_index: Option<usize>,
        subject: &str,
        cause: &str,
        split: &str,
        allow_heldout: bool,
        fallback_project_dir: &Path,
    ) -> Result<PathBuf> {
        if split == "heldout" && !allow_heldout {
            anyhow::bail!(
                "Refusing to promote a manually inspected session into sealed `heldout` split (anti-leakage rule). Use `evolve` or `val`, or pass `--allow-heldout` explicitly."
            );
        }

        let (trace_path, events) = self.read_session(id_or_prefix)?;
        let user_events: Vec<&RunTraceEvent> =
            events.iter().filter(|e| e.source == "user").collect();
        if user_events.is_empty() {
            anyhow::bail!("Session `{id_or_prefix}` has no recorded user prompts.");
        }

        let selected = match turn_index {
            Some(idx) if idx >= 1 && idx <= user_events.len() => user_events[idx - 1],
            Some(idx) => {
                anyhow::bail!(
                    "Invalid turn index {idx}: session has {} user prompt(s).",
                    user_events.len()
                )
            }
            None => user_events[user_events.len() - 1],
        };

        let project_dir = selected
            .extra
            .as_ref()
            .and_then(|e| e.get("project_dir"))
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(|| fallback_project_dir.to_path_buf());

        let turn_profile = selected
            .extra
            .as_ref()
            .and_then(|e| e.get("turn_policy"))
            .and_then(|tp| tp.get("profile"))
            .and_then(|p| p.get("mode"))
            .and_then(|m| m.as_str())
            .unwrap_or("code")
            .to_lowercase();

        let repo = project_dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "workspace".to_string());

        // The checkout may have moved since the session. Unpinned cases need curation.
        let commit = selected
            .extra
            .as_ref()
            .and_then(|extra| extra.get("start_commit"))
            .and_then(|value| value.as_str())
            .unwrap_or("unrecorded")
            .to_owned();
        let ts = unix_now();
        let cap_id = format!("cap-{}-{ts}", Self::sanitize_id(&selected.session_id));

        let ledger = FailureLedger::for_project(&project_dir);
        ledger.record(FailureCapsule {
            id: cap_id,
            timestamp: ts,
            repo,
            commit,
            diff_path: None,
            prompt: selected.message.clone(),
            turn_profile,
            trace_path: Some(trace_path.display().to_string()),
            subject: subject.to_string(),
            cause: cause.to_string(),
            split: split.to_string(),
        })
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn clean_head(dir: &Path) -> Option<String> {
    let status = Command::new("git")
        .args([
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--ignore-submodules=none",
        ])
        .current_dir(dir)
        .output()
        .ok()?;
    if !status.status.success() || !status.stdout.is_empty() {
        return None;
    }
    let out = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD"])
        .current_dir(dir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}

fn compress_file_gzip(src: &Path, dst: &Path) -> bool {
    let Ok(out) = Command::new("gzip").arg("-9").arg("-c").arg(src).output() else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    fs::write(dst, &out.stdout).is_ok()
}

pub fn read_trace_events_from_path(path: &Path) -> Result<Vec<RunTraceEvent>> {
    let text = if path.extension().and_then(|e| e.to_str()) == Some("gz") {
        let out = Command::new("gzip")
            .arg("-dc")
            .arg(path)
            .output()
            .with_context(|| format!("failed to run gzip -dc on `{}`", path.display()))?;
        if !out.status.success() {
            anyhow::bail!(
                "gzip -dc failed on `{}`: {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        }
        String::from_utf8_lossy(&out.stdout).to_string()
    } else {
        fs::read_to_string(path)
            .with_context(|| format!("failed to read trace `{}`", path.display()))?
    };

    let mut events = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(ev) = serde_json::from_str::<RunTraceEvent>(trimmed) {
            events.push(ev);
        }
    }
    Ok(events)
}

fn synthesize_metadata_from_events(
    session_id: &str,
    path: &Path,
    tier: &str,
    events: &[RunTraceEvent],
) -> SessionMetadata {
    let md = fs::metadata(path).ok();
    let size_bytes = md.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = md
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let user_events: Vec<&RunTraceEvent> = events.iter().filter(|e| e.source == "user").collect();
    let first_prompt = user_events
        .first()
        .map(|e| truncate_preview(&e.message, 80))
        .unwrap_or_default();
    let first_extra = user_events.first().and_then(|e| e.extra.as_ref());

    let project_dir = first_extra
        .and_then(|e| e.get("project_dir"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let provider = first_extra
        .and_then(|e| e.get("provider"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let model = first_extra
        .and_then(|e| e.get("model"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    SessionMetadata {
        session_id: session_id.to_string(),
        started_at: mtime,
        ended_at: mtime,
        project_dir,
        provider,
        model,
        prompts_completed: user_events.len(),
        guardrail_interventions: 0,
        first_prompt_preview: scrub_secrets(&first_prompt),
        storage_tier: tier.to_string(),
        trace_file: path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        size_bytes,
    }
}

pub fn truncate_preview(text: &str, max_chars: usize) -> String {
    let single_line: String = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = single_line.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RunTraceWriter, TraceObservation, TraceToolCall};

    #[test]
    fn finalize_compresses_moves_to_dropbox_deletes_local_and_reads_full_content() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("codebox_session_store_{stamp}"));
        let active_dir = root.join("active");
        let archive_dir = root.join("archive");
        let fake_dropbox = root.join("Dropbox");
        fs::create_dir_all(&fake_dropbox).unwrap();

        let store = SessionStore::new(SessionStoreConfig {
            active_dir: active_dir.clone(),
            local_archive_dir: archive_dir,
            dropbox_root: Some(fake_dropbox.clone()),
            max_local_archive_bytes: 1024 * 1024,
        });

        let sid = "codebox-rig-repl-999";
        let trace_path = store.active_trace_path(sid);
        let writer = RunTraceWriter::new(&trace_path).unwrap();
        writer
            .append(&RunTraceEvent {
                session_id: sid.into(),
                source: "user".into(),
                message: "Check build with Bearer super-secret-tok-12345".into(),
                tool_calls: vec![],
                observations: vec![],
                usage: None,
                extra: Some(serde_json::json!({
                    "project_dir": root.display().to_string(),
                    "provider": "claude-cli",
                    "model": "sonnet"
                })),
            })
            .unwrap();
        writer
            .append(&RunTraceEvent {
                session_id: sid.into(),
                source: "agent".into(),
                message: "Ran build.".into(),
                tool_calls: vec![TraceToolCall {
                    id: "c1".into(),
                    name: "run_shell".into(),
                    arguments: serde_json::json!({"command": "ctest"}),
                }],
                observations: vec![TraceObservation {
                    call_id: "c1".into(),
                    content: "short model view".into(),
                    full_content: Some(
                        "complete untruncated build output line 1\nerror: undefined symbol".into(),
                    ),
                }],
                usage: None,
                extra: None,
            })
            .unwrap();

        let meta = SessionMetadata {
            session_id: sid.into(),
            started_at: 1700000000,
            ended_at: 1700000060,
            project_dir: root.display().to_string(),
            provider: "claude-cli".into(),
            model: "sonnet".into(),
            prompts_completed: 1,
            guardrail_interventions: 0,
            first_prompt_preview: "Check build".into(),
            storage_tier: "active".into(),
            trace_file: String::new(),
            size_bytes: 0,
        };

        let report = store.finalize_session(sid, meta).unwrap();
        assert!(report.archived);
        assert_eq!(report.storage_tier, "dropbox");
        assert!(!trace_path.exists(), "local active file should be removed");
        assert!(fake_dropbox.join("codebox-rig/sessions").is_dir());
        assert!(fake_dropbox.join("codebox-rig/eval-artifacts").is_dir());
        assert!(fake_dropbox.join("codebox-rig/training").is_dir());

        let listed = store.list_sessions().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].session_id, sid);
        assert_eq!(listed[0].storage_tier, "dropbox");

        let (_, events) = store.read_session(sid).unwrap();
        assert_eq!(events.len(), 2);
        assert!(!events[0].message.contains("super-secret-tok-12345"));
        assert_eq!(
            events[1].observations[0].full_content.as_deref(),
            Some("complete untruncated build output line 1\nerror: undefined symbol")
        );

        // Anti-leakage guard: heldout rejected by default
        assert!(
            store
                .promote_to_capsule(sid, None, "build", "linker_error", "heldout", false, &root)
                .is_err()
        );

        // Valid handpick promotion into evolve
        let cap_path = store
            .promote_to_capsule(sid, None, "build", "linker_error", "evolve", false, &root)
            .unwrap();
        assert!(cap_path.is_file());

        let _ = fs::remove_dir_all(&root);
    }

    /// Each trace is a plain `.jsonl` FIFO with no writer (gzip refuses FIFOs instead of
    /// blocking on them), so opening one blocks: `list_sessions` finishes
    /// only if it lists every session from its `.meta.json` without opening the trace,
    /// as it must for Dropbox traces that are online-only.
    #[cfg(unix)]
    #[test]
    fn list_sessions_does_not_open_traces_that_have_metadata() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("codebox_list_meta_{stamp}"));
        let fake_dropbox = root.join("Dropbox");
        let sessions_dir = fake_dropbox.join("codebox-rig/sessions");
        fs::create_dir_all(&sessions_dir).unwrap();

        let session_count = 20;
        let mut fifos = Vec::new();
        for i in 0..session_count {
            let id = format!("session-{i:02}");
            let meta = SessionMetadata {
                session_id: id.clone(),
                started_at: 1700000000 + i as u64,
                ended_at: 1700000060 + i as u64,
                project_dir: root.display().to_string(),
                provider: "claude-cli".into(),
                model: "sonnet".into(),
                prompts_completed: 1,
                guardrail_interventions: 0,
                first_prompt_preview: "preview".into(),
                storage_tier: "dropbox".into(),
                trace_file: format!("{id}.jsonl"),
                size_bytes: 0,
            };
            fs::write(
                sessions_dir.join(format!("{id}.meta.json")),
                serde_json::to_string(&meta).unwrap(),
            )
            .unwrap();
            let fifo = sessions_dir.join(format!("{id}.jsonl"));
            assert!(
                Command::new("mkfifo")
                    .arg(&fifo)
                    .status()
                    .unwrap()
                    .success()
            );
            fifos.push(fifo);
        }

        let store = SessionStore::new(SessionStoreConfig {
            active_dir: root.join("active"),
            local_archive_dir: root.join("archive"),
            dropbox_root: Some(fake_dropbox),
            max_local_archive_bytes: 1024,
        });
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(store.list_sessions().map(|list| list.len()));
        });
        let listed = rx.recv_timeout(std::time::Duration::from_secs(10));

        if listed.is_err() {
            for fifo in fifos {
                std::thread::spawn(move || {
                    let _ = fs::OpenOptions::new().write(true).open(fifo);
                });
            }
        }
        let listed = listed.expect("list_sessions opened a trace that has a .meta.json");
        assert_eq!(listed.unwrap(), session_count);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn local_archive_prunes_oldest_files_above_byte_cap() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("codebox_prune_{stamp}"));
        let archive_dir = root.join("archive");
        fs::create_dir_all(&archive_dir).unwrap();

        fs::write(archive_dir.join("old.jsonl"), vec![b'a'; 600]).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(archive_dir.join("new.jsonl"), vec![b'b'; 600]).unwrap();

        let store = SessionStore::new(SessionStoreConfig {
            active_dir: root.join("active"),
            local_archive_dir: archive_dir.clone(),
            dropbox_root: None,
            max_local_archive_bytes: 800,
        });

        let pruned = store.prune_local_archive().unwrap();
        assert_eq!(pruned, 1);
        assert!(!archive_dir.join("old.jsonl").exists());
        assert!(archive_dir.join("new.jsonl").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
