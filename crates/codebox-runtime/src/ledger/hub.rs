//! The session-data hub as the ledger reaches it, as CodeBox's `treeval/sessiondata.py` and `treeval/githubsink.py`
//! do: a private GitHub repository named under `[session_data]` in `.claude/research.toml`, kept on this machine only
//! as a bare, shallow, blobless clone. Rows are read from `<project>/eval/ledger.jsonl` in it and filed by a
//! `git fast-import` commit; the push is left to the Stop collector's `finish`, as the Python sink leaves it. Every
//! reader and writer holds the lock file beside the clone, the same file the Python sink locks.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha1::{Digest, Sha1};

use super::store::{Row, row_json};

const BRANCH: &str = "refs/heads/main";
const LOCK: &str = "sessiondata.lock";
const LOCK_SECONDS: u64 = 180;
const MAX_FILE_BYTES: usize = 95 * 1024 * 1024;
const SUBJECT_AREAS: usize = 3;
const AREAS: [&str; 12] = [
    "eval",
    "per-prompt",
    "session-summaries",
    "snapshots",
    "config",
    "replay",
    "transcripts",
    "treejev-turn-records",
    "analyst-runs",
    "delegation",
    "token-usage",
    "docs",
];
const SAFE_PATH_CHARACTERS: &str =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._/@+=,-";
const LEDGER_FILE: &str = "eval/ledger.jsonl";

#[derive(Debug, Clone, PartialEq)]
pub struct Hub {
    pub project: String,
    pub github: String,
    pub clone: Option<String>,
}

fn find_root(ledger: &Path) -> Option<PathBuf> {
    let resolved = if ledger.is_absolute() {
        ledger.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(ledger)
    };
    resolved
        .ancestors()
        .skip(1)
        .find(|folder| folder.join(".claude").join("research.toml").is_file())
        .map(Path::to_path_buf)
}

pub fn hub_of(ledger: &Path) -> Option<Hub> {
    let root = find_root(ledger)?;
    let mut table = toml::Table::new();
    for name in ["research.toml", "research.local.toml"] {
        let Ok(text) = fs::read_to_string(root.join(".claude").join(name)) else {
            continue;
        };
        let Ok(parsed) = text.parse::<toml::Table>() else {
            continue;
        };
        if let Some(data) = parsed.get("session_data").and_then(toml::Value::as_table) {
            for (key, value) in data {
                table.insert(key.clone(), value.clone());
            }
        }
    }
    let field = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_string)
    };
    let github = field("github").filter(|name| !name.is_empty())?;
    Some(Hub {
        project: field("project").unwrap_or_default(),
        github,
        clone: field("github_clone").filter(|path| !path.is_empty()),
    })
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

pub fn clone_of(hub: &Hub) -> PathBuf {
    match &hub.clone {
        Some(configured) => match configured.strip_prefix("~/") {
            Some(rest) => home().join(rest),
            None => PathBuf::from(configured),
        },
        None => {
            let name = hub.github.rsplit('/').next().unwrap_or(&hub.github);
            home().join(".sessiondata").join(format!("{name}.git"))
        }
    }
}

fn git(clone: &Path, args: &[&str], stdin: Option<&[u8]>) -> Output {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(clone)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let failed = |message: String| Output {
        status: ExitStatusExt::from_raw(1 << 8),
        stdout: Vec::new(),
        stderr: message.into_bytes(),
    };
    let Ok(mut child) = command.spawn() else {
        return failed("git did not start".to_string());
    };
    if let (Some(bytes), Some(mut input)) = (stdin, child.stdin.take()) {
        let _ = input.write_all(bytes);
    }
    child
        .wait_with_output()
        .unwrap_or_else(|error| failed(error.to_string()))
}

fn ensure_clone(hub: &Hub) -> Option<PathBuf> {
    let clone = clone_of(hub);
    if clone.join("HEAD").is_file() {
        return Some(clone);
    }
    fs::create_dir_all(clone.parent()?).ok()?;
    let done = Command::new("gh")
        .args(["repo", "clone", &hub.github])
        .arg(&clone)
        .args(["--", "--bare", "--depth=1", "--filter=blob:none"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !done.status.success() {
        return None;
    }
    git(
        &clone,
        &[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/origin/*",
        ],
        None,
    );
    git(&clone, &["fetch", "-q", "origin"], None);
    Some(clone)
}

struct Locked {
    _handle: File,
}

impl Locked {
    fn take(clone: &Path) -> std::io::Result<Locked> {
        let path = clone
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
            .join(LOCK);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let handle = File::create(&path)?;
        let deadline = Instant::now() + Duration::from_secs(LOCK_SECONDS);
        loop {
            match handle.try_lock() {
                Ok(()) => return Ok(Locked { _handle: handle }),
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(500))
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(std::io::Error::other(
                        "the session-data lock was held too long",
                    ));
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    }
}

fn repo_path(hub: &Hub, relative: &str) -> String {
    format!("{}/{relative}", hub.project)
}

pub fn tree_of(clone: &Path) -> BTreeMap<String, String> {
    let listing = git(clone, &["ls-tree", "-r", "-z", BRANCH], None).stdout;
    let mut tree = BTreeMap::new();
    for entry in listing.split(|byte| *byte == 0) {
        let entry = String::from_utf8_lossy(entry);
        if let Some((header, path)) = entry.split_once('\t')
            && let Some(sha) = header.split_whitespace().nth(2)
        {
            tree.insert(path.to_string(), sha.to_string());
        }
    }
    tree
}

fn read_blobs(clone: &Path, shas: &[String]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut blobs = BTreeMap::new();
    if shas.is_empty() {
        return Ok(blobs);
    }
    let listed = git(
        clone,
        &[
            "cat-file",
            "--batch-check=%(objectname)",
            "--batch-all-objects",
            "--unordered",
        ],
        None,
    )
    .stdout;
    let present: std::collections::HashSet<String> = String::from_utf8_lossy(&listed)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let mut missing: Vec<&String> = shas.iter().filter(|sha| !present.contains(*sha)).collect();
    missing.sort();
    missing.dedup();
    if !missing.is_empty() {
        let request: String = missing.iter().map(|sha| format!("{sha}\n")).collect();
        let fetch = [
            "-c",
            "fetch.negotiationAlgorithm=noop",
            "fetch",
            "-q",
            "--no-tags",
            "--no-write-fetch-head",
            "--recurse-submodules=no",
            "--filter=blob:none",
            "--stdin",
            "origin",
        ];
        git(clone, &fetch, Some(request.as_bytes()));
    }
    let request: String = shas.iter().map(|sha| format!("{sha}\n")).collect();
    let output = git(clone, &["cat-file", "--batch"], Some(request.as_bytes())).stdout;
    let mut position = 0;
    for sha in shas {
        let end = output[position..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|offset| position + offset)
            .ok_or("git cat-file ended early")?;
        let header = String::from_utf8_lossy(&output[position..end]).into_owned();
        let size: usize = header
            .split_whitespace()
            .nth(2)
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| format!("git cat-file: {header}"))?;
        blobs.insert(sha.clone(), output[end + 1..end + 1 + size].to_vec());
        position = end + 2 + size;
    }
    Ok(blobs)
}

fn blob_sha(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", data.len()).as_bytes());
    hasher.update(data);
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn area_of(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > 2 {
        parts[1].to_string()
    } else {
        "docs".to_string()
    }
}

fn area_counts(counts: &[usize; 3]) -> String {
    let removed = if counts[2] > 0 {
        format!(" -{}", counts[2])
    } else {
        String::new()
    };
    format!("+{} ~{}{removed}", counts[0], counts[1])
}

pub fn describe(label: &str, changes: &[(char, String)], session: Option<&str>) -> String {
    let mut counts: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    for (status, path) in changes {
        let slot = "AMD".find(*status).unwrap_or(1);
        counts.entry(area_of(path)).or_insert([0, 0, 0])[slot] += 1;
    }
    let mut ordered: Vec<&String> = counts.keys().collect();
    ordered.sort_by_key(|area| {
        (
            AREAS
                .iter()
                .position(|known| known == area)
                .unwrap_or(AREAS.len()),
            area.to_string(),
        )
    });
    let named: Vec<String> = ordered
        .iter()
        .map(|area| format!("{area} {}", area_counts(&counts[*area])))
        .collect();
    let shown = named
        .iter()
        .take(SUBJECT_AREAS)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let more = if named.len() > SUBJECT_AREAS {
        format!(" and {} more", named.len() - SUBJECT_AREAS)
    } else {
        String::new()
    };
    let mut body: Vec<String> = session
        .map(|id| vec![format!("session: {id}")])
        .unwrap_or_default();
    body.push("areas:".to_string());
    body.extend(
        ordered
            .iter()
            .map(|area| format!("  {area}: {}", area_counts(&counts[*area]))),
    );
    format!("{label}: {shown}{more}\n\n{}\n", body.join("\n"))
}

pub fn fast_import_path(path: &str) -> String {
    if path
        .chars()
        .all(|character| SAFE_PATH_CHARACTERS.contains(character))
    {
        return path.to_string();
    }
    let mut quoted = String::new();
    for byte in path.as_bytes() {
        if (32..127).contains(byte) && *byte != b'"' && *byte != b'\\' {
            quoted.push(*byte as char);
        } else {
            quoted.push_str(&format!("\\{byte:03o}"));
        }
    }
    format!("\"{quoted}\"")
}

fn identity(clone: &Path) -> String {
    let read = |key: &str| {
        String::from_utf8_lossy(&git(clone, &["config", "--get", key], None).stdout)
            .trim()
            .to_string()
    };
    let name = Some(read("user.name"))
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "session-data".to_string());
    let email = Some(read("user.email"))
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| "session-data@localhost".to_string());
    format!("{name} <{email}>")
}

fn write_commit(clone: &Path, message: &str, path: &str, data: &[u8]) -> bool {
    let parent =
        String::from_utf8_lossy(&git(clone, &["rev-parse", "-q", "--verify", BRANCH], None).stdout)
            .trim()
            .to_string();
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let mut stream: Vec<u8> = format!(
        "commit {BRANCH}\ncommitter {} {seconds} +0000\ndata {}\n",
        identity(clone),
        message.len()
    )
    .into_bytes();
    stream.extend_from_slice(message.as_bytes());
    stream.push(b'\n');
    if !parent.is_empty() {
        stream.extend_from_slice(format!("from {parent}\n").as_bytes());
    }
    stream.extend_from_slice(
        format!(
            "M 100644 inline {}\ndata {}\n",
            fast_import_path(path),
            data.len()
        )
        .as_bytes(),
    );
    stream.extend_from_slice(data);
    stream.push(b'\n');
    git(clone, &["fast-import", "--quiet"], Some(&stream))
        .status
        .success()
}

fn commit_file(clone: &Path, path: &str, data: &[u8], label: &str) -> bool {
    if data.len() > MAX_FILE_BYTES {
        return true;
    }
    let tree = tree_of(clone);
    if tree.get(path).is_some_and(|sha| *sha == blob_sha(data)) {
        return true;
    }
    let status = if tree.contains_key(path) { 'M' } else { 'A' };
    let message = describe(label, &[(status, path.to_string())], None);
    write_commit(clone, &message, path, data)
}

fn ledger_blob(clone: &Path, hub: &Hub) -> Result<Option<Vec<u8>>, String> {
    let Some(sha) = tree_of(clone).get(&repo_path(hub, LEDGER_FILE)).cloned() else {
        return Ok(None);
    };
    let mut blobs = read_blobs(clone, std::slice::from_ref(&sha))?;
    Ok(blobs.remove(&sha))
}

pub fn read_rows(hub: &Hub) -> Result<Vec<Row>, String> {
    let unavailable = || "the session-data repository is not available".to_string();
    let clone = clone_of(hub);
    let _lock = Locked::take(&clone).map_err(|error| error.to_string())?;
    let clone = ensure_clone(hub).ok_or_else(unavailable)?;
    let raw = ledger_blob(&clone, hub)?.unwrap_or_default();
    let mut rows = Vec::new();
    for line in String::from_utf8_lossy(&raw)
        .lines()
        .filter(|line| !line.trim().is_empty())
    {
        match serde_json::from_str::<serde_json::Value>(line) {
            Ok(serde_json::Value::Object(row)) => rows.push(row),
            _ => {
                return Err(format!(
                    "a ledger row in the session-data repository does not parse: {line}"
                ));
            }
        }
    }
    Ok(rows)
}

pub fn send_rows(rows: &[Row], hub: &Hub) -> bool {
    let clone = clone_of(hub);
    let Ok(_lock) = Locked::take(&clone) else {
        return false;
    };
    let Some(clone) = ensure_clone(hub) else {
        return false;
    };
    let Ok(earlier) = ledger_blob(&clone, hub) else {
        return false;
    };
    let mut data = earlier.unwrap_or_default();
    for row in rows {
        data.extend_from_slice(row_json(row).as_bytes());
        data.push(b'\n');
    }
    commit_file(&clone, &repo_path(hub, LEDGER_FILE), &data, "eval")
}
