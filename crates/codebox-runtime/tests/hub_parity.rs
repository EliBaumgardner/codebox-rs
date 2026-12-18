//! Parity with CodeBox's session-data hub sink. `fixtures/hub/expected.json` was written by CodeBox's own Python
//! (`tests/fixtures/record_hub.py`, run against `treeval/`) on 2026-12-07, and again on 2026-12-18 at CodeBox 37ee4eb
//! after the ledger's baseline changed (an alignment's baseline now counts only rows exposed to its mechanism, and this
//! one names none): ledger commands run on a project whose `[session_data]` names a bare, shallow, blobless clone of a
//! local origin, with what each printed, the ledger in the clone after each write and the commit it made, plus the
//! commit-message and fast-import path cases.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use codebox_runtime::ledger::hub::{describe, fast_import_path};
use codebox_runtime::ledger::run_ledger_command;
use serde_json::Value;

fn expected() -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hub/expected.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap().to_string())
        .collect()
}

struct Ids {
    names: Vec<(String, String)>,
}

impl Ids {
    fn normalize(&mut self, text: &str, work: &str) -> String {
        let bytes = text.as_bytes();
        for start in 0..bytes.len() {
            let end = start + 9;
            if end > bytes.len() || bytes[start] != b'r' {
                continue;
            }
            let word = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
            let bounded = (start == 0 || !word(bytes[start - 1]))
                && (end == bytes.len() || !word(bytes[end]));
            let hex = bytes[start + 1..end]
                .iter()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte));
            let found = &text[start..end];
            if bounded && hex && !self.names.iter().any(|(id, _)| id == found) {
                let name = format!("<id{}>", self.names.len());
                self.names.push((found.to_string(), name));
            }
        }
        let mut text = text.to_string();
        for (id, name) in &self.names {
            text = text.replace(id, name);
        }
        let mut dated = String::new();
        let mut rest = text.as_str();
        while let Some(start) = rest.find("\"date\": \"") {
            let value = start + "\"date\": \"".len();
            let close = rest[value..]
                .find('"')
                .map(|offset| value + offset)
                .unwrap_or(rest.len());
            dated.push_str(&rest[..value]);
            dated.push_str("<date>");
            rest = &rest[close..];
        }
        dated.push_str(rest);
        dated.replace(work, "<work>")
    }
}

fn git_out(clone: &PathBuf, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(clone)
        .args(args)
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn ledger_rows_are_read_from_and_filed_into_the_hub_as_the_python_sink_does() {
    let fx = expected();
    let work = std::env::temp_dir().join(format!("codebox-hub-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).unwrap();
    let work = work.canonicalize().unwrap();
    fs::write(work.join("ledger.seed"), fx["seed"].as_str().unwrap()).unwrap();
    let built = Command::new("sh")
        .arg("-c")
        .arg(fx["setup"].as_str().unwrap())
        .current_dir(&work)
        .status()
        .unwrap();
    assert!(built.success());
    let project = work.join("project");
    let clone = work.join("clone.git");
    let place = work.to_str().unwrap().to_string();
    unsafe {
        std::env::set_var("CLAUDE_CODE_SESSION_ID", "sess-h");
        std::env::remove_var("CODEBOX_REPLAY");
    }

    let mut results = Vec::new();
    for case in fx["runs"].as_array().unwrap() {
        let out = run_ledger_command(&strings(&case["argv"]), &project, "<tree-eval>");
        let ledger = git_out(&clone, &["show", "refs/heads/main:P/eval/ledger.jsonl"]);
        let message = git_out(&clone, &["log", "-1", "--format=%B", "refs/heads/main"]);
        let commits = git_out(&clone, &["rev-list", "--count", "refs/heads/main"])
            .trim()
            .to_string();
        let files = git_out(&clone, &["ls-tree", "-r", "--name-only", "refs/heads/main"]);
        results.push((case.clone(), out, ledger, message, commits, files));
    }

    let mut ids = Ids { names: Vec::new() };
    for (case, out, ledger, message, commits, files) in results {
        let argv = &case["argv"];
        assert_eq!(
            out.code as i64,
            case["code"].as_i64().unwrap(),
            "{argv}: {}",
            out.stderr
        );
        assert_eq!(
            ids.normalize(&out.stdout, &place),
            case["stdout"].as_str().unwrap(),
            "{argv}"
        );
        assert_eq!(
            ids.normalize(&out.stderr, &place),
            case["stderr"].as_str().unwrap(),
            "{argv}"
        );
        assert_eq!(
            ids.normalize(&ledger, &place),
            case["ledger"].as_str().unwrap(),
            "{argv}"
        );
        assert_eq!(message, case["message"].as_str().unwrap(), "{argv}");
        assert_eq!(commits, case["commits"].as_str().unwrap(), "{argv}");
        assert_eq!(files, case["files"].as_str().unwrap(), "{argv}");
    }
    assert!(
        !project.join("data/ledger.jsonl").exists(),
        "rows went to a local file instead of the hub"
    );
}

#[test]
fn commit_messages_and_fast_import_paths_are_written_as_the_python_sink_writes_them() {
    let fx = expected();
    for case in fx["describe"].as_array().unwrap() {
        let changes: Vec<(char, String)> = case["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|change| {
                (
                    change[0].as_str().unwrap().chars().next().unwrap(),
                    change[1].as_str().unwrap().to_string(),
                )
            })
            .collect();
        let text = describe(
            case["label"].as_str().unwrap(),
            &changes,
            case["session"].as_str(),
        );
        assert_eq!(text, case["text"].as_str().unwrap());
    }
    for (path, quoted) in fx["fastImportPath"].as_object().unwrap() {
        assert_eq!(fast_import_path(path), quoted.as_str().unwrap(), "{path}");
    }
}
