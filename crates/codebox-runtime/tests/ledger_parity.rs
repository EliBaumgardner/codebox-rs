//! Parity with CodeBox's eval ledger. `fixtures/ledger/expected.json` was written by CodeBox's own Python
//! (`tests/fixtures/record_ledger.py`, run against `treeval/`) on 2026-12-07: a synthetic ledger of every row kind,
//! the statistics on it, every read command's output, and a sequence of write commands with the rows they filed.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use codebox_runtime::ledger::stats::{
    alignment_status, alignments, failure_line, failures, floors, overlap, rate_text, recall,
    status_line, subject_summary, subjects, summary_line, unaligned, validity, wilson,
};
use codebox_runtime::ledger::store::{SEVERE, load, make_row};
use codebox_runtime::ledger::{
    LedgerSettings, Row, run_ledger_command, run_ledger_command_with_stdin, settings,
};
use serde_json::{Value, json};

fn expected() -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ledger/expected.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

static ENVIRONMENT: Mutex<()> = Mutex::new(());
static PROJECTS: AtomicUsize = AtomicUsize::new(0);

fn project(name: &str, fx: &Value) -> PathBuf {
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "codebox-ledger-{name}-{}-{number}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join(".claude")).unwrap();
    fs::create_dir_all(dir.join("data")).unwrap();
    fs::write(
        dir.join(".claude/research.toml"),
        "[pipeline]\neval_ledger = \"data/ledger.jsonl\"\n\n[evals]\nmin_n = 4\n",
    )
    .unwrap();
    let text: String = fx["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row.to_string() + "\n")
        .collect();
    fs::write(dir.join("data/ledger.jsonl"), text).unwrap();
    dir.canonicalize().unwrap()
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() < 1e-9
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn loaded(fx: &Value) -> (Vec<Row>, LedgerSettings, PathBuf) {
    let dir = project("stats", fx);
    let values = settings(&dir);
    (load(&values.ledger).unwrap(), values, dir)
}

#[test]
fn settings_and_loading_match_the_python_store() {
    let fx = expected();
    let (rows, values, dir) = loaded(&fx);
    assert_eq!(values.ledger, dir.join("data/ledger.jsonl"));
    assert_eq!(values.root, dir);
    let recorded = &fx["values"];
    assert_eq!(
        values.directive_precision,
        recorded["directive_precision"].as_f64().unwrap()
    );
    assert_eq!(
        values.block_precision,
        recorded["block_precision"].as_f64().unwrap()
    );
    assert_eq!(values.min_n as u64, recorded["min_n"].as_u64().unwrap());
    assert_eq!(
        values.postfix_days as u64,
        recorded["postfix_days"].as_u64().unwrap()
    );
    assert_eq!(
        values.judge_sample as u64,
        recorded["judge_sample"].as_u64().unwrap()
    );
    assert_eq!(values.realign, recorded["realign"].as_bool().unwrap());
    let ids: Vec<&str> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
    assert_eq!(json!(ids), fx["loadedIds"]);
    for row in &rows {
        let id = row["id"].as_str().unwrap();
        assert_eq!(json!(validity(row)), fx["validity"][id], "validity of {id}");
    }
}

#[test]
fn rows_are_made_and_refused_as_the_python_store_does() {
    let fx = expected();
    for case in fx["makeRow"].as_array().unwrap() {
        let fields: Vec<(&str, Value)> = case["fields"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.as_str(), value.clone()))
            .collect();
        let got = make_row(
            case["kind"].as_str().unwrap(),
            "analyst:x",
            case["label"].as_str().unwrap(),
            Some("s9"),
            fields,
        );
        match (&got, case.get("error")) {
            (Err(message), Some(want)) => assert_eq!(message, want.as_str().unwrap()),
            (Ok(row), None) => {
                let id = row["id"].as_str().unwrap();
                assert!(
                    id.len() == 9
                        && id.starts_with('r')
                        && id[1..].chars().all(|c| c.is_ascii_hexdigit()),
                    "{id}"
                );
                chrono::DateTime::parse_from_rfc3339(row["date"].as_str().unwrap()).unwrap();
                let mut rest = row.clone();
                rest.remove("id");
                rest.remove("date");
                assert_eq!(Value::Object(rest), case["row"]);
                let keys: Vec<&String> = row.keys().collect();
                assert_eq!(
                    &keys[..6],
                    ["id", "date", "session", "kind", "subject", "label"]
                );
            }
            _ => panic!("{case}: got {got:?}"),
        }
    }
}

#[test]
fn intervals_rates_and_summaries_match_the_python_statistics() {
    let fx = expected();
    for case in fx["wilson"].as_array().unwrap() {
        let (low, high) = wilson(
            case[0].as_u64().unwrap() as usize,
            case[1].as_u64().unwrap() as usize,
        );
        assert!(
            (low - case[2].as_f64().unwrap()).abs() < 1e-12
                && (high - case[3].as_f64().unwrap()).abs() < 1e-12,
            "{case}"
        );
    }
    for case in fx["rateText"].as_array().unwrap() {
        assert_eq!(
            rate_text(
                case[0].as_u64().unwrap() as usize,
                case[1].as_u64().unwrap() as usize
            ),
            case[2].as_str().unwrap()
        );
    }
    let (rows, values, _) = loaded(&fx);
    assert_eq!(json!(subjects(&rows)), fx["subjects"]);
    for subject in subjects(&rows) {
        let summary = subject_summary(&rows, &subject);
        assert!(
            same(&summary, &fx["summaries"][&subject]),
            "{subject}\n got  {summary}\n want {}",
            fx["summaries"][&subject]
        );
        assert_eq!(
            summary_line(&summary),
            fx["summaryLines"][&subject].as_str().unwrap(),
            "{subject}"
        );
        let (all, severe) = (
            recall(&rows, &subject, None),
            recall(&rows, &subject, Some(&SEVERE)),
        );
        assert_eq!(
            json!([[all.0, all.1], [severe.0, severe.1]]),
            fx["recall"][&subject],
            "{subject}"
        );
        if subject.starts_with("tree:") {
            assert_eq!(
                json!(floors(&rows, &subject, &values)),
                fx["floors"][&subject],
                "{subject}"
            );
        }
    }
    assert_eq!(json!(overlap(&rows, None)), fx["overlap"]["all"]);
    assert_eq!(json!(overlap(&rows, Some("q1"))), fx["overlap"]["q1"]);
    assert_eq!(json!(overlap(&rows, Some("q9"))), fx["overlap"]["none"]);
    let ids = |list: Vec<&Row>| json!(list.iter().map(|row| row["id"].clone()).collect::<Vec<_>>());
    assert_eq!(ids(failures(&rows)), fx["failures"]);
    assert_eq!(ids(unaligned(&rows)), fx["unaligned"]);
    let lines: Vec<String> = failures(&rows).into_iter().map(failure_line).collect();
    assert_eq!(json!(lines), fx["failureLines"]);
    for (index, alignment) in alignments(&rows).into_iter().enumerate() {
        let status = alignment_status(alignment, &rows, &values);
        assert!(
            same(&status, &fx["alignmentStatus"][index]),
            "status {index}\n got  {status}\n want {}",
            fx["alignmentStatus"][index]
        );
        assert_eq!(
            status_line(&status, &values),
            fx["statusLines"][index].as_str().unwrap()
        );
    }
}

fn run(argv: &[String], dir: &Path) -> Value {
    let out = run_ledger_command(argv, dir, "<tree-eval>");
    let scrub = |text: &str| text.replace(dir.to_str().unwrap(), "<work>");
    json!({"argv": argv, "code": out.code, "stdout": scrub(&out.stdout), "stderr": scrub(&out.stderr)})
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word.as_str().unwrap().to_string())
        .collect()
}

#[test]
fn read_commands_print_what_the_python_ledger_prints() {
    let fx = expected();
    let dir = project("read", &fx);
    let _guard = ENVIRONMENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    unsafe {
        std::env::remove_var("CLAUDE_CODE_SESSION_ID");
        std::env::remove_var("TREEJEV_SESSION");
    }
    for case in fx["commands"].as_array().unwrap() {
        let got = run(&strings(&case["argv"]), &dir);
        assert_eq!(got, *case, "{}", case["argv"]);
    }
}

struct Ids {
    names: Vec<(String, String)>,
}

impl Ids {
    fn normalize(&mut self, text: &str) -> String {
        let pattern = regex_lite(text);
        for found in pattern {
            if !self.names.iter().any(|(id, _)| *id == found) {
                let name = format!("<id{}>", self.names.len());
                self.names.push((found, name));
            }
        }
        let mut text = text.to_string();
        for (id, name) in &self.names {
            text = text.replace(id, name);
        }
        text
    }

    fn real(&self, name: &str) -> Option<&str> {
        self.names
            .iter()
            .find(|(_, n)| n == name)
            .map(|(id, _)| id.as_str())
    }
}

fn regex_lite(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    for start in 0..bytes.len() {
        let end = start + 9;
        if end > bytes.len() || bytes[start] != b'r' {
            continue;
        }
        let word_before =
            start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
        let word_after =
            end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
        if !word_before
            && !word_after
            && bytes[start + 1..end]
                .iter()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            found.push(text[start..end].to_string());
        }
    }
    found
}

#[test]
fn write_commands_file_the_rows_the_python_ledger_files() {
    let fx = expected();
    let dir = project("write", &fx);
    let _guard = ENVIRONMENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    unsafe {
        std::env::set_var("CLAUDE_CODE_SESSION_ID", "sess-w");
    }
    let mut ids = Ids { names: Vec::new() };
    let mut opened: Option<String> = None;
    let recorded_opened = fx["writes"].as_array().unwrap()[9]["argv"][2]
        .as_str()
        .unwrap()
        .to_string();
    for case in fx["writes"].as_array().unwrap() {
        let argv: Vec<String> = strings(&case["argv"])
            .into_iter()
            .map(|word| {
                if word == recorded_opened {
                    opened.clone().unwrap()
                } else {
                    word
                }
            })
            .collect();
        let out = run_ledger_command(&argv, &dir, "<tree-eval>");
        if argv[0] == "align" && argv[1] == "open" && opened.is_none() && out.code == 0 {
            opened = out.stdout.split_whitespace().next().map(str::to_string);
        }
        let stdout = ids.normalize(&out.stdout);
        let stderr = ids.normalize(&out.stderr);
        assert_eq!(
            out.code as i64,
            case["code"].as_i64().unwrap(),
            "{}",
            case["argv"]
        );
        assert_eq!(stdout, case["stdout"].as_str().unwrap(), "{}", case["argv"]);
        assert_eq!(stderr, case["stderr"].as_str().unwrap(), "{}", case["argv"]);
    }
    let text = fs::read_to_string(dir.join("data/ledger.jsonl")).unwrap();
    let written: Vec<Value> = text
        .lines()
        .skip(fx["rows"].as_array().unwrap().len())
        .map(|line| {
            let mut row: Value = serde_json::from_str(&ids.normalize(line)).unwrap();
            row.as_object_mut().unwrap().remove("date");
            row
        })
        .collect();
    assert!(
        same(&json!(written), &fx["written"]),
        "got  {}\nwant {}",
        json!(written),
        fx["written"]
    );
    assert!(ids.real("<id0>").is_some());
    assert_eq!(
        fs::read_to_string(dir.join(".claude/research.local.toml")).unwrap(),
        fx["localToml"].as_str().unwrap()
    );
}

#[test]
fn usage_errors_end_as_argparses_do() {
    let fx = expected();
    let dir = project("usage", &fx);
    for case in fx["usageErrors"].as_array().unwrap() {
        let out = run_ledger_command(&strings(&case["argv"]), &dir, "<tree-eval>");
        assert_eq!(
            out.code as i64,
            case["code"].as_i64().unwrap(),
            "{}",
            case["argv"]
        );
        let last = out
            .stderr
            .trim_end_matches('\n')
            .rsplit('\n')
            .next()
            .unwrap_or("")
            .to_string();
        assert_eq!(last, case["error"].as_str().unwrap(), "{}", case["argv"]);
    }
}

#[test]
fn reviews_batches_fingerprints_and_outcomes_file_what_the_python_ledger_files() {
    let fx = expected();
    let ingest = &fx["ingest"];
    let _guard = ENVIRONMENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let number = PROJECTS.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "codebox-ledger-ingest-{}-{number}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("Source")).unwrap();
    let dir = dir.canonicalize().unwrap();
    let place = dir.to_str().unwrap().to_string();
    for (relative, content) in ingest["files"].as_object().unwrap() {
        let path = dir.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content.as_str().unwrap().replace("<ingest>", &place)).unwrap();
    }
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(
        dir.join("fake/bin/turn-scope.sh"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let built = std::process::Command::new("sh")
        .arg("-c")
        .arg(ingest["repoScript"].as_str().unwrap())
        .current_dir(&dir)
        .status()
        .unwrap();
    assert!(built.success());

    let previous = std::env::current_dir().unwrap();
    std::env::set_current_dir(&dir).unwrap();
    unsafe {
        std::env::set_var("CLAUDE_CODE_SESSION_ID", "sess-i");
    }
    let tree_eval = dir.join("fake/bin/tree-eval");
    let mut ids = Ids { names: Vec::new() };
    let mut outputs = Vec::new();
    for case in ingest["runs"].as_array().unwrap() {
        let stdin = case["stdin"]
            .as_str()
            .map(|text| text.replace("<ingest>", &place));
        let out = run_ledger_command_with_stdin(
            &strings(&case["argv"]),
            &dir,
            tree_eval.to_str().unwrap(),
            stdin.as_deref(),
        );
        outputs.push((case.clone(), out));
    }
    std::env::set_current_dir(previous).unwrap();

    let text = fs::read_to_string(dir.join("data/ledger.jsonl")).unwrap();
    let written: Vec<Value> = text
        .lines()
        .map(|line| {
            let mut row: Value =
                serde_json::from_str(&ids.normalize(line).replace(&place, "<ingest>")).unwrap();
            row.as_object_mut().unwrap().remove("date");
            row
        })
        .collect();
    assert!(
        same(&json!(written), &ingest["written"]),
        "got  {}\nwant {}",
        json!(written),
        ingest["written"]
    );

    for (case, out) in outputs {
        let stdout = ids.normalize(&out.stdout).replace(&place, "<ingest>");
        assert_eq!(
            out.code as i64,
            case["code"].as_i64().unwrap(),
            "{} {}",
            case["argv"],
            out.stderr
        );
        assert_eq!(stdout, case["stdout"].as_str().unwrap(), "{}", case["argv"]);
        if out.code == 2 && case["stderr"].as_str().unwrap().starts_with("usage:") {
            let last = out
                .stderr
                .trim_end_matches('\n')
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .to_string();
            assert!(
                case["stderr"].as_str().unwrap().trim_end().ends_with(&last),
                "{}: {last}",
                case["argv"]
            );
        } else {
            assert_eq!(
                ids.normalize(&out.stderr).replace(&place, "<ingest>"),
                case["stderr"].as_str().unwrap(),
                "{}",
                case["argv"]
            );
        }
    }

    let mut prints = serde_json::Map::new();
    let mut names: Vec<PathBuf> = fs::read_dir(dir.join("data/fingerprints"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    names.sort();
    for path in names {
        let mut mark: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        mark.as_object_mut().unwrap().remove("date");
        prints.insert(
            path.file_name().unwrap().to_str().unwrap().to_string(),
            mark,
        );
    }
    assert_eq!(Value::Object(prints), ingest["fingerprints"]);
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    assert_eq!(
        fs::read_to_string(dir.join("data/.outcomes-checked")).unwrap(),
        today
    );
}
