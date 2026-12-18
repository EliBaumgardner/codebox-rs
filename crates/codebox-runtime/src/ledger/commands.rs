//! The `ledger`, `align` and `realign` commands of CodeBox's `tree-eval`, as `treeval/ledger.py` runs them: the same
//! arguments, output text and exit codes. The fingerprints of added lines and the post-fix outcomes read from them
//! (`treeval/fingerprint.py`) and the review-table and batch parsers (`treeval/review_parser.py`) sit here too.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::{DateTime, FixedOffset, Local, NaiveDate, NaiveDateTime, TimeZone};
use indexmap::IndexMap;
use rand::seq::IndexedRandom;
use serde_json::{Value, json};

use crate::trees::py::format_fixed;

use super::stats::{
    alignment_status, alignments, failure_line, failures, floors, overlap, rate_text,
    replay_source, scoped_rows, status_line, subject_summary, subjects, summary_line, tally,
    unaligned,
};
use super::store::{
    CAUSES, FAILURE_KINDS, KINDS, LedgerSettings, Row, append, current_session, labels_of, load,
    make_row, py_dumps, py_truthy, role, settings, stamp, when,
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandOutput {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

const FINGERPRINT_MIN_LENGTH: usize = 16;

enum Arg {
    Value {
        name: &'static str,
        choices: Option<Vec<&'static str>>,
        required: bool,
        float: bool,
        default: Option<&'static str>,
    },
    Flag(&'static str),
    Positional {
        name: &'static str,
        choices: Option<Vec<&'static str>>,
        optional: bool,
    },
}

fn value(name: &'static str) -> Arg {
    Arg::Value {
        name,
        choices: None,
        required: false,
        float: false,
        default: None,
    }
}

fn required(name: &'static str) -> Arg {
    Arg::Value {
        name,
        choices: None,
        required: true,
        float: false,
        default: None,
    }
}

fn float(name: &'static str) -> Arg {
    Arg::Value {
        name,
        choices: None,
        required: false,
        float: true,
        default: None,
    }
}

fn positional(name: &'static str) -> Arg {
    Arg::Positional {
        name,
        choices: None,
        optional: false,
    }
}

#[derive(Default)]
struct Parsed {
    values: IndexMap<String, String>,
    flags: HashSet<String>,
}

impl Parsed {
    fn get(&self, name: &str) -> Option<&str> {
        self.values.get(name).map(String::as_str)
    }

    fn some(&self, name: &str) -> Option<&str> {
        self.get(name).filter(|text| !text.is_empty())
    }

    fn flag(&self, name: &str) -> bool {
        self.flags.contains(name)
    }
}

fn choice_text(choices: &[&str]) -> String {
    choices.join(", ")
}

fn usage_of(prog: &str, spec: &[Arg]) -> String {
    let mut words = vec![format!("usage: {prog} [-h]")];
    for arg in spec {
        let word = match arg {
            Arg::Value {
                name,
                choices,
                required,
                ..
            } => {
                let shown = match choices {
                    Some(choices) => format!("{{{}}}", choices.join(",")),
                    None => name.replace('-', "_").to_uppercase(),
                };
                let text = format!("--{name} {shown}");
                if *required { text } else { format!("[{text}]") }
            }
            Arg::Flag(name) => format!("[--{name}]"),
            Arg::Positional {
                name,
                choices,
                optional,
            } => {
                let text = match choices {
                    Some(choices) => format!("{{{}}}", choices.join(",")),
                    None => name.to_string(),
                };
                if *optional { format!("[{text}]") } else { text }
            }
        };
        words.push(word);
    }
    words.join(" ")
}

fn parse(argv: &[String], spec: &[Arg]) -> Result<Parsed, String> {
    let mut parsed = Parsed::default();
    let options: Vec<&'static str> = spec
        .iter()
        .filter_map(|arg| match arg {
            Arg::Value { name, .. } | Arg::Flag(name) => Some(*name),
            Arg::Positional { .. } => None,
        })
        .collect();
    let positionals: Vec<&Arg> = spec
        .iter()
        .filter(|arg| matches!(arg, Arg::Positional { .. }))
        .collect();
    let mut given_positionals: Vec<String> = Vec::new();
    let mut index = 0;
    let mut only_positionals = false;
    while index < argv.len() {
        let word = &argv[index];
        index += 1;
        if only_positionals || !word.starts_with("--") || word == "--" {
            if word == "--" && !only_positionals {
                only_positionals = true;
                continue;
            }
            given_positionals.push(word.clone());
            continue;
        }
        let (written, attached) = match word[2..].split_once('=') {
            Some((name, rest)) => (name.to_string(), Some(rest.to_string())),
            None => (word[2..].to_string(), None),
        };
        let matches: Vec<&&str> = options
            .iter()
            .filter(|name| name.starts_with(written.as_str()))
            .collect();
        let name = match options.iter().find(|name| **name == written) {
            Some(name) => *name,
            None if matches.len() == 1 => *matches[0],
            None if matches.len() > 1 => {
                let names: Vec<String> = matches.iter().map(|name| format!("--{name}")).collect();
                return Err(format!(
                    "ambiguous option: --{written} could match {}",
                    names.join(", ")
                ));
            }
            None => return Err(format!("unrecognized arguments: {word}")),
        };
        let arg = spec
            .iter()
            .find(|arg| matches!(arg, Arg::Value { name: n, .. } | Arg::Flag(n) if *n == name))
            .expect("listed");
        match arg {
            Arg::Flag(_) => {
                parsed.flags.insert(name.to_string());
            }
            Arg::Value { choices, float, .. } => {
                let given = match attached {
                    Some(text) => text,
                    None if index < argv.len()
                        && !(argv[index].starts_with("--") && argv[index].len() > 2) =>
                    {
                        index += 1;
                        argv[index - 1].clone()
                    }
                    None => return Err(format!("argument --{name}: expected one argument")),
                };
                if let Some(choices) = choices
                    && !choices.contains(&given.as_str())
                {
                    return Err(format!(
                        "argument --{name}: invalid choice: '{given}' (choose from {})",
                        choice_text(choices)
                    ));
                }
                if *float && given.trim().parse::<f64>().is_err() {
                    return Err(format!("argument --{name}: invalid float value: '{given}'"));
                }
                parsed.values.insert(name.to_string(), given);
            }
            Arg::Positional { .. } => unreachable!(),
        }
    }
    let mut missing: Vec<String> = Vec::new();
    for (position, arg) in positionals.iter().enumerate() {
        let Arg::Positional {
            name,
            choices,
            optional,
        } = arg
        else {
            continue;
        };
        match given_positionals.get(position) {
            Some(given) => {
                if let Some(choices) = choices
                    && !choices.contains(&given.as_str())
                {
                    return Err(format!(
                        "argument {name}: invalid choice: '{given}' (choose from {})",
                        choice_text(choices)
                    ));
                }
                parsed.values.insert(name.to_string(), given.clone());
            }
            None if !optional => missing.push(name.to_string()),
            None => {}
        }
    }
    for arg in spec {
        if let Arg::Value {
            name,
            required,
            default,
            ..
        } = arg
        {
            if *required && !parsed.values.contains_key(*name) {
                missing.push(format!("--{name}"));
            }
            if let Some(default) = default
                && !parsed.values.contains_key(*name)
            {
                parsed.values.insert(name.to_string(), default.to_string());
            }
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        ));
    }
    if given_positionals.len() > positionals.len() {
        return Err(format!(
            "unrecognized arguments: {}",
            given_positionals[positionals.len()..].join(" ")
        ));
    }
    Ok(parsed)
}

#[derive(Default)]
struct Out {
    stdout: String,
    stderr: String,
}

impl Out {
    fn line(&mut self, text: impl AsRef<str>) {
        self.stdout.push_str(text.as_ref());
        self.stdout.push('\n');
    }

    fn error(&mut self, text: impl AsRef<str>) {
        self.stderr.push_str(text.as_ref());
        self.stderr.push('\n');
    }
}

type Step = Result<i32, String>;

fn read_rows(values: &LedgerSettings) -> Result<Vec<Row>, String> {
    load(&values.ledger)
}

fn write_rows(values: &LedgerSettings, rows: &[Row]) -> Result<(), String> {
    append(&values.ledger, rows)
}

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

fn string_field(parsed: &Parsed, name: &str) -> Value {
    parsed
        .get(name)
        .map(|text| json!(text))
        .unwrap_or(Value::Null)
}

fn float_field(parsed: &Parsed, name: &str) -> Value {
    parsed
        .get(name)
        .and_then(|text| text.trim().parse::<f64>().ok())
        .map(|number| json!(number))
        .unwrap_or(Value::Null)
}

fn borrowed(fields: &[(String, Value)]) -> Vec<(&str, Value)> {
    fields
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect()
}

fn severity_of(cell: &str) -> String {
    let upper = cell.to_uppercase();
    let bytes = upper.as_bytes();
    (0..bytes.len().saturating_sub(1))
        .find(|&index| bytes[index] == b'P' && (b'0'..=b'3').contains(&bytes[index + 1]))
        .map(|index| upper[index..index + 2].to_string())
        .unwrap_or_default()
}

fn first_word(cell: &str) -> String {
    let pattern = fancy_regex::Regex::new(r"[A-Za-z][A-Za-z-]*").expect("word pattern");
    match pattern.find(&cell.replace('*', "")) {
        Ok(Some(found)) => found.as_str().to_lowercase(),
        _ => String::new(),
    }
}

fn cause_of(cell: &str) -> String {
    let word = first_word(cell);
    if CAUSES.contains(&word.as_str()) {
        word
    } else {
        String::new()
    }
}

fn split_cells(line: &str) -> Vec<String> {
    let pattern = fancy_regex::Regex::new(r"(?<!\\)\|").expect("cell pattern");
    let trimmed = line.trim().trim_matches('|');
    let mut cells = Vec::new();
    let mut start = 0;
    for found in pattern.find_iter(trimmed).flatten() {
        cells.push(trimmed[start..found.start()].trim().to_string());
        start = found.end();
    }
    cells.push(trimmed[start..].trim().to_string());
    cells
}

fn markdown_tables(source: &str) -> IndexMap<String, Vec<IndexMap<String, String>>> {
    let mut tables: IndexMap<String, Vec<IndexMap<String, String>>> = IndexMap::new();
    let mut heading = String::new();
    let mut header: Option<Vec<String>> = None;
    for line in source.lines() {
        if line.starts_with('#') {
            heading = line.trim_start_matches('#').trim().to_lowercase();
            header = None;
        } else if line.starts_with('|') {
            let cells = split_cells(line);
            match &header {
                None => {
                    header = Some(cells.iter().map(|cell| cell.to_lowercase()).collect());
                    tables.entry(heading.clone()).or_default();
                }
                Some(names) => {
                    if !cells
                        .iter()
                        .all(|cell| cell.chars().all(|c| matches!(c, '-' | ':' | ' ')))
                    {
                        let entry: IndexMap<String, String> =
                            names.iter().cloned().zip(cells).collect();
                        tables.entry(heading.clone()).or_default().push(entry);
                    }
                }
            }
        } else {
            header = None;
        }
    }
    tables
}

fn column<'a>(entry: &'a IndexMap<String, String>, word: &str) -> &'a str {
    entry
        .iter()
        .find(|(key, _)| key.starts_with(word))
        .map(|(_, value)| value.as_str())
        .unwrap_or("")
}

fn label_known(kind: &str, label: &str) -> bool {
    labels_of(kind).iter().any(|(name, _)| *name == label)
}

fn review_rows(
    path: &Path,
    root: &Path,
    subject: &str,
    session: &str,
    known: &HashSet<String>,
) -> Result<(Vec<Row>, Vec<String>), String> {
    let source = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let group = match resolved.strip_prefix(root) {
        Ok(relative) => relative.to_string_lossy().into_owned(),
        Err(_) => path.to_string_lossy().into_owned(),
    };
    let mut rows = Vec::new();
    let mut skipped = Vec::new();
    let verdict = fancy_regex::Regex::new(r"(?m)^>\s*Verdict:\s*(.+)$").expect("verdict pattern");
    if let Ok(Some(found)) = verdict.captures(&source)
        && !known.contains(&format!("{group}#report"))
    {
        let label = found[1].trim().trim_end_matches('.').to_lowercase();
        if label_known("report", &label) {
            rows.push(make_row(
                "report",
                subject,
                &label,
                Some(session),
                vec![
                    ("unit", json!(format!("{group}#report"))),
                    ("group", json!(group)),
                    ("source", json!("review")),
                ],
            )?);
        }
    }
    let tables = markdown_tables(&source);
    for (heading, kind) in [("claim ledger", "claim"), ("missed findings", "miss")] {
        for entry in tables.get(heading).map(Vec::as_slice).unwrap_or_default() {
            let number = column(entry, "#");
            let unit = format!("{group}#{}{number}", if kind == "miss" { "m" } else { "" });
            if number.is_empty() || known.contains(&unit) {
                continue;
            }
            let label = if kind == "miss" {
                "missed".to_string()
            } else {
                first_word(column(entry, "verdict"))
            };
            if !label_known(kind, &label) {
                skipped.push(format!(
                    "{unit}: verdict {}",
                    py_repr(column(entry, "verdict"))
                ));
                continue;
            }
            let claim = if column(entry, "claim").is_empty() {
                column(entry, "finding")
            } else {
                column(entry, "claim")
            };
            let note: String = claim.chars().take(300).collect();
            rows.push(make_row(
                kind,
                subject,
                &label,
                Some(session),
                vec![
                    ("unit", json!(unit)),
                    ("group", json!(group)),
                    ("source", json!("review")),
                    ("severity", json!(severity_of(column(entry, "severity")))),
                    ("cause", json!(cause_of(column(entry, "cause")))),
                    ("evidence", json!(column(entry, "where"))),
                    ("note", json!(note)),
                ],
            )?);
        }
    }
    Ok((rows, skipped))
}

fn py_repr(text: &str) -> String {
    if text.contains('\'') && !text.contains('"') {
        return format!("\"{text}\"");
    }
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn batch_rows(
    path: &Path,
    subject: &str,
    group: &str,
    kind: &str,
    session: &str,
    question: Option<&str>,
) -> Result<Vec<Row>, String> {
    let source = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let mut rows = Vec::new();
    for line in source.lines() {
        let mut cells: Vec<&str> = line.split('\t').collect();
        if line.trim().is_empty() || cells[0].trim().to_lowercase() == "label" {
            continue;
        }
        while cells.len() < 7 {
            cells.push("");
        }
        let cell: Vec<&str> = cells[..7].iter().map(|text| text.trim()).collect();
        rows.push(make_row(
            kind,
            subject,
            cell[0],
            Some(session),
            vec![
                ("unit", json!(format!("{group}#{}", cell[1]))),
                ("group", json!(group)),
                ("source", json!("review")),
                ("severity", json!(severity_of(cell[2]))),
                ("cause", json!(cell[3].to_lowercase())),
                ("evidence", json!(cell[4])),
                ("note", json!(cell[5])),
                (
                    "question",
                    question.map(|q| json!(q)).unwrap_or(Value::Null),
                ),
                ("finding", json!(cell[6])),
            ],
        )?);
    }
    Ok(rows)
}

fn claim_lines(source: &str, section: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut inside = false;
    for line in source.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            inside = rest.trim().starts_with(section);
            continue;
        }
        if inside && line.starts_with("- ") {
            lines.push(line.to_string());
        }
    }
    lines
}

fn fingerprint_dir(values: &LedgerSettings) -> PathBuf {
    values
        .ledger
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
        .join("fingerprints")
}

fn added_lines(lines: &[String]) -> Vec<String> {
    let mut kept: Vec<String> = Vec::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.chars().count() >= FINGERPRINT_MIN_LENGTH
            && !kept.iter().any(|seen| seen == trimmed)
        {
            kept.push(trimmed.to_string());
        }
    }
    kept
}

fn write_fingerprint(
    values: &LedgerSettings,
    key: &str,
    subject: &str,
    files: &[String],
    lines: &[String],
) -> Result<Option<PathBuf>, String> {
    let kept = added_lines(lines);
    if kept.is_empty() {
        return Ok(None);
    }
    let folder = fingerprint_dir(values);
    fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join(format!("{key}.json"));
    let files: BTreeSet<&String> = files.iter().collect();
    let mark =
        json!({"key": key, "subject": subject, "date": stamp(), "files": files, "lines": kept});
    fs::write(&path, py_dumps(&mark, true)).map_err(|error| error.to_string())?;
    Ok(Some(path))
}

fn run_fingerprint(
    values: &LedgerSettings,
    key: &str,
    subject: &str,
    before: &Path,
    sources: &str,
) -> Result<Option<PathBuf>, String> {
    let output = Command::new("git")
        .args(["diff", "--no-index", "-U0", "--"])
        .arg(before.join(sources))
        .arg(sources)
        .current_dir(&values.root)
        .output()
        .map_err(|error| error.to_string())?;
    let mut files = Vec::new();
    let mut lines = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some(name) = line.strip_prefix("+++ ") {
            let name = name.strip_prefix("b/").unwrap_or(name);
            if name != "/dev/null" {
                files.push(name.to_string());
            }
        } else if let Some(added) = line.strip_prefix('+') {
            lines.push(added.to_string());
        }
    }
    write_fingerprint(values, key, subject, &files, &lines)
}

fn written_this_turn(transcript: &str, root: &Path) -> Option<BTreeSet<String>> {
    let source = fs::read_to_string(transcript).ok()?;
    let mut entries: Vec<Value> = Vec::new();
    for line in source.lines().filter(|line| !line.trim().is_empty()) {
        entries.push(serde_json::from_str(line).ok()?);
    }
    let start = entries
        .iter()
        .rposition(|entry| {
            entry.get("type").and_then(Value::as_str) == Some("user")
                && entry
                    .pointer("/message/content")
                    .is_some_and(Value::is_string)
        })
        .unwrap_or(0);
    let pattern = fancy_regex::Regex::new(r"Source/[\w./-]+").expect("source pattern");
    let refactor = fancy_regex::Regex::new(r"refactor\.\w+").expect("refactor pattern");
    let prefix = format!("{}/", root.display());
    let mut written = BTreeSet::new();
    let found_in = |text: &str, into: &mut BTreeSet<String>| {
        for found in pattern.find_iter(text).flatten() {
            into.insert(found.as_str().to_string());
        }
    };
    for entry in &entries[start..] {
        if entry.get("type").and_then(Value::as_str) != Some("assistant")
            || entry.get("isSidechain").is_some_and(py_truthy)
        {
            continue;
        }
        for block in entry
            .pointer("/message/content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                continue;
            }
            let input = block.get("input").cloned().unwrap_or(Value::Null);
            match block.get("name").and_then(Value::as_str) {
                Some("Edit" | "Write" | "MultiEdit") => {
                    let path = input.get("file_path").and_then(Value::as_str).unwrap_or("");
                    let path = path.strip_prefix(&prefix).unwrap_or(path);
                    if path.starts_with("Source/") {
                        written.insert(path.to_string());
                    }
                }
                Some("Bash") => {
                    let command = input.get("command").and_then(Value::as_str).unwrap_or("");
                    if !matches!(refactor.is_match(command), Ok(true)) {
                        continue;
                    }
                    found_in(command, &mut written);
                    for word in command.split_whitespace() {
                        let candidate = Path::new(word.trim_matches(|c| c == '\'' || c == '"'));
                        if candidate.is_file()
                            && fs::metadata(candidate).is_ok_and(|meta| meta.len() < 1_000_000)
                        {
                            let bytes = fs::read(candidate).unwrap_or_default();
                            found_in(&String::from_utf8_lossy(&bytes), &mut written);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Some(written)
}

fn turn_fingerprint(
    values: &LedgerSettings,
    turn_file: &str,
    session: &str,
    written: Option<&BTreeSet<String>>,
    tree_eval: &str,
) -> Option<PathBuf> {
    let turn: Value = serde_json::from_str(&fs::read_to_string(turn_file).ok()?).ok()?;
    let turn_values = turn.get("values").cloned().unwrap_or_else(|| json!({}));
    let mode = turn_values
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("");
    if mode != "code" && mode != "deep" {
        return None;
    }
    let scope = Path::new(tree_eval).with_file_name("turn-scope.sh");
    let output = Command::new(&scope)
        .args(["--added", session])
        .current_dir(&values.root)
        .output()
        .ok();
    let stdout = output
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let mut by_file: IndexMap<String, Vec<usize>> = IndexMap::new();
    for entry in stdout.lines() {
        let Some((name, number)) = entry.rsplit_once(':') else {
            continue;
        };
        if name.starts_with("Source/")
            && !number.is_empty()
            && number.chars().all(|c| c.is_ascii_digit())
            && written.is_none_or(|files| files.contains(name))
        {
            by_file
                .entry(name.to_string())
                .or_default()
                .push(number.parse().unwrap_or(0));
        }
    }
    let mut lines = Vec::new();
    for (name, numbers) in &by_file {
        let path = values.root.join(name);
        if path.is_file() {
            let source = String::from_utf8_lossy(&fs::read(&path).unwrap_or_default()).into_owned();
            let all: Vec<&str> = source.lines().collect();
            lines.extend(
                numbers
                    .iter()
                    .filter(|n| **n > 0 && **n <= all.len())
                    .map(|n| all[n - 1].to_string()),
            );
        }
    }
    let size = turn_values
        .get("size")
        .filter(|size| py_truthy(size))
        .and_then(Value::as_str)
        .unwrap_or("unsized");
    let key = format!(
        "turn-{session}-{}",
        turn.get("turn").cloned().unwrap_or(json!(0))
    );
    let files: Vec<String> = by_file.keys().cloned().collect();
    write_fingerprint(
        values,
        &key,
        &format!("route:{mode}/{size}"),
        &files,
        &lines,
    )
    .ok()
    .flatten()
}

fn iso(moment: &DateTime<FixedOffset>) -> String {
    if moment.timestamp_subsec_micros() == 0 {
        moment.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
    } else {
        moment.format("%Y-%m-%dT%H:%M:%S%.6f%:z").to_string()
    }
}

fn removed_by_commits(
    root: &Path,
    since: &DateTime<FixedOffset>,
    until: &DateTime<FixedOffset>,
    files: &[String],
) -> BTreeMap<String, BTreeSet<String>> {
    let output = Command::new("git")
        .args([
            "log",
            &format!("--since={}", iso(since)),
            &format!("--until={}", iso(until)),
            "-p",
            "-U0",
            "--format=commit %h",
            "--",
        ])
        .args(files)
        .current_dir(root)
        .output();
    let stdout = output
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let mut removed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut commit = String::new();
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("commit ") {
            commit = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix('-')
            && !line.starts_with("---")
        {
            removed
                .entry(rest.trim().to_string())
                .or_default()
                .insert(commit.clone());
        }
    }
    removed
}

fn record_outcomes(values: &LedgerSettings, rows: &[Row]) -> Result<Vec<Row>, String> {
    let folder = fingerprint_dir(values);
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let done: HashSet<&str> = rows
        .iter()
        .filter(|row| text(row, "kind") == "outcome")
        .filter_map(|row| row.get("unit").and_then(Value::as_str))
        .collect();
    let window = chrono::Duration::days(values.postfix_days);
    let now = Local::now().fixed_offset();
    let mut paths: Vec<PathBuf> = fs::read_dir(&folder)
        .map_err(|error| error.to_string())?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    paths.sort();
    let mut written = Vec::new();
    for path in paths {
        let key = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        if done.contains(key.as_str()) {
            continue;
        }
        let mark: Value =
            serde_json::from_str(&fs::read_to_string(&path).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        let start =
            DateTime::parse_from_rfc3339(mark.get("date").and_then(Value::as_str).unwrap_or(""))
                .map_err(|error| error.to_string())?;
        if start + window > now {
            continue;
        }
        let files: Vec<String> = mark
            .get("files")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        let lines: Vec<&str> = mark
            .get("lines")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let removed = removed_by_commits(&values.root, &start, &(start + window), &files);
        let commits: BTreeSet<&String> = lines
            .iter()
            .flat_map(|line| removed.get(*line).into_iter().flatten())
            .collect();
        let label = if commits.is_empty() {
            "held"
        } else {
            "re-edited"
        };
        let evidence: Vec<&str> = commits.iter().map(|commit| commit.as_str()).collect();
        written.push(make_row(
            "outcome",
            mark.get("subject").and_then(Value::as_str).unwrap_or(""),
            label,
            Some("outcomes"),
            vec![
                ("unit", json!(key)),
                ("source", json!("outcome")),
                ("evidence", json!(evidence.join(" "))),
                (
                    "note",
                    json!(format!(
                        "{} added lines checked over {} days",
                        lines.len(),
                        values.postfix_days
                    )),
                ),
            ],
        )?);
    }
    if !written.is_empty() {
        write_rows(values, &written)?;
    }
    Ok(written)
}

fn outcomes_due_today(values: &LedgerSettings) -> bool {
    let marker = values
        .ledger
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
        .join(".outcomes-checked");
    let today = Local::now().format("%Y-%m-%d").to_string();
    if marker.is_file() && fs::read_to_string(&marker).is_ok_and(|text| text.trim() == today) {
        return false;
    }
    if let Some(parent) = marker.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&marker, today);
    true
}

fn parse_since(since: &str) -> Result<DateTime<FixedOffset>, String> {
    let invalid = || format!("Invalid isoformat string: {}", py_repr(since));
    if let Ok(moment) = DateTime::parse_from_rfc3339(since) {
        return Ok(moment);
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(since, format) {
            return Local
                .from_local_datetime(&naive)
                .earliest()
                .map(|moment| moment.fixed_offset())
                .ok_or_else(invalid);
        }
    }
    let date = NaiveDate::parse_from_str(since, "%Y-%m-%d").map_err(|_| invalid())?;
    let naive = date.and_hms_opt(0, 0, 0).ok_or_else(invalid)?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|moment| moment.fixed_offset())
        .ok_or_else(invalid)
}

struct LabelScore {
    support: usize,
    tp: usize,
    fp: usize,
}

fn per_label(results: &[(&str, &str)]) -> BTreeMap<String, LabelScore> {
    let mut labels = BTreeSet::new();
    for (label, predicted) in results {
        if *label != "error" {
            labels.insert(label.to_string());
        }
        if *predicted != "error" {
            labels.insert(predicted.to_string());
        }
    }
    labels
        .into_iter()
        .map(|name| {
            let support = results.iter().filter(|(label, _)| *label == name).count();
            let tp = results
                .iter()
                .filter(|(label, predicted)| *label == name && *predicted == name)
                .count();
            let fp = results
                .iter()
                .filter(|(label, predicted)| *predicted == name && *label != name)
                .count();
            (name, LabelScore { support, tp, fp })
        })
        .collect()
}

fn counts_line(counts: &Value) -> String {
    counts
        .as_object()
        .map(|fields| {
            fields
                .iter()
                .filter(|(_, count)| count.as_u64().unwrap_or(0) > 0)
                .map(|(label, count)| format!("{count} {label}"))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn cmd_add(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    if args.get("kind") == Some("replay") {
        out.error("ledger: use align replay to link a verified case");
        return Ok(2);
    }
    let fields: Vec<(String, Value)> = vec![
        ("unit".into(), string_field(args, "unit")),
        ("started_at".into(), string_field(args, "started-at")),
        (
            "exposures".into(),
            args.some("exposure")
                .map(|key| json!([key]))
                .unwrap_or(Value::Null),
        ),
        ("group".into(), string_field(args, "group")),
        ("predicted".into(), string_field(args, "predicted")),
        (
            "severity".into(),
            json!(severity_of(args.get("severity").unwrap_or(""))),
        ),
        ("cause".into(), string_field(args, "cause")),
        ("confidence".into(), float_field(args, "confidence")),
        ("cost".into(), float_field(args, "cost")),
        ("source".into(), string_field(args, "source")),
        ("evidence".into(), string_field(args, "evidence")),
        ("note".into(), string_field(args, "note")),
        ("supersedes".into(), string_field(args, "supersedes")),
        ("alignment".into(), string_field(args, "alignment")),
        ("question".into(), string_field(args, "question")),
        ("finding".into(), string_field(args, "finding")),
    ];
    let row = make_row(
        args.get("kind").unwrap_or(""),
        args.get("subject").unwrap_or(""),
        args.get("label").unwrap_or(""),
        args.get("session"),
        borrowed(&fields),
    )?;
    write_rows(values, std::slice::from_ref(&row))?;
    out.line(text(&row, "id"));
    Ok(0)
}

fn cmd_review(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let known: HashSet<String> = rows
        .iter()
        .filter_map(|row| row.get("unit").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let file = args.get("file").unwrap_or("");
    let session = args
        .some("session")
        .map(str::to_string)
        .unwrap_or_else(current_session);
    let (written, skipped) = review_rows(
        Path::new(file),
        &values.root,
        args.get("subject").unwrap_or(""),
        &session,
        &known,
    )?;
    write_rows(values, &written)?;
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for row in &written {
        *counts.entry(text(row, "label")).or_default() += 1;
    }
    let summary: Vec<String> = counts
        .iter()
        .map(|(label, count)| format!("{count} {label}"))
        .collect();
    let summary = if summary.is_empty() {
        "none new".to_string()
    } else {
        summary.join(", ")
    };
    out.line(format!(
        "ledger: {} rows from {file}: {summary}",
        written.len()
    ));
    for line in skipped {
        out.error(format!("ledger: skipped {line}"));
    }
    Ok(0)
}

fn cmd_batch(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let session = args
        .some("session")
        .map(str::to_string)
        .unwrap_or_else(current_session);
    let subject = args.get("subject").unwrap_or("");
    let group = args.get("group").unwrap_or("");
    let written = batch_rows(
        Path::new(args.get("file").unwrap_or("")),
        subject,
        group,
        args.get("kind").unwrap_or("claim"),
        &session,
        args.get("question"),
    )?;
    let findings = Path::new(group);
    let mut wrong = Vec::new();
    if findings.is_file() {
        let listed = claim_lines(
            &fs::read_to_string(findings).map_err(|error| error.to_string())?,
            "Claims",
        );
        for row in &written {
            let unit = text(row, "unit");
            let number = unit.rsplit_once('#').map(|(_, n)| n).unwrap_or(unit);
            let evidence = text(row, "evidence");
            let (place, line) = evidence.rsplit_once(':').unwrap_or(("", evidence));
            if place.is_empty() || number.is_empty() || !number.chars().all(|c| c.is_ascii_digit())
            {
                continue;
            }
            let index = number.parse::<usize>().unwrap_or(0);
            let name = Path::new(place)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if index == 0
                || index > listed.len()
                || !listed[index - 1].contains(&format!("{name}:{line}"))
            {
                wrong.push(format!("#{number} {evidence}"));
            }
        }
    }
    if !wrong.is_empty() {
        out.error(format!(
            "ledger: nothing filed; these claim numbers do not name that place in {group}: {}",
            wrong.join("; ")
        ));
        return Ok(2);
    }
    write_rows(values, &written)?;
    let refs: Vec<&Row> = written.iter().collect();
    let (k, n) = tally(&refs);
    out.line(format!(
        "ledger: {} rows for {subject}, {k} of {n} valid",
        written.len()
    ));
    Ok(0)
}

fn cmd_judge(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let id = args.get("claim").unwrap_or("");
    let Some(claim) = rows
        .iter()
        .find(|row| text(row, "id") == id)
        .filter(|row| text(row, "kind") == "claim")
    else {
        out.error(format!("ledger: no claim row {id}"));
        return Ok(2);
    };
    let verdict = args.get("verdict").unwrap_or("");
    let mut written = vec![make_row(
        "judge",
        args.get("subject").unwrap_or("coordinator:claude"),
        verdict,
        None,
        vec![
            ("unit", json!(text(claim, "id"))),
            ("group", claim.get("group").cloned().unwrap_or(Value::Null)),
            ("source", json!("judge")),
            ("cause", string_field(args, "cause")),
            ("note", string_field(args, "note")),
            (
                "evidence",
                claim.get("evidence").cloned().unwrap_or(Value::Null),
            ),
        ],
    )?];
    if verdict == "overturned" {
        let mut corrected: Vec<(String, Value)> = claim
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "id" | "session" | "label" | "cause"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let note = format!(
            "judge overturned the refutation: {}",
            args.get("note").unwrap_or("")
        )
        .trim()
        .to_string();
        for (key, value) in [
            ("supersedes", json!(text(claim, "id"))),
            ("source", json!("judge")),
            ("note", json!(note)),
        ] {
            match corrected.iter_mut().find(|(name, _)| name == key) {
                Some(slot) => slot.1 = value,
                None => corrected.push((key.to_string(), value)),
            }
        }
        let subject = corrected
            .iter()
            .find(|(key, _)| key == "subject")
            .map(|(_, value)| value.as_str().unwrap_or("").to_string())
            .unwrap_or_default();
        let rest: Vec<(String, Value)> = corrected
            .into_iter()
            .filter(|(key, _)| key != "subject" && key != "kind")
            .collect();
        written.push(make_row(
            "claim",
            &subject,
            "confirmed",
            None,
            borrowed(&rest),
        )?);
    }
    write_rows(values, &written)?;
    out.line(
        written
            .iter()
            .map(|row| text(row, "id"))
            .collect::<Vec<_>>()
            .join(" "),
    );
    Ok(0)
}

fn cmd_sample(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let judged: HashSet<&str> = rows
        .iter()
        .filter(|row| text(row, "kind") == "judge")
        .filter_map(|row| row.get("unit").and_then(Value::as_str))
        .collect();
    let group = args.some("group");
    let pool: Vec<&Row> = rows
        .iter()
        .filter(|row| {
            text(row, "kind") == "claim"
                && text(row, "label") == "refuted"
                && !judged.contains(text(row, "id"))
                && group
                    .is_none_or(|wanted| row.get("group").and_then(Value::as_str) == Some(wanted))
        })
        .collect();
    let count = match args.get("n") {
        Some(given) => given
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("invalid int value: {}", py_repr(given)))?,
        None => values.judge_sample,
    };
    let mut generator = rand::rng();
    for row in pool.choose_multiple(&mut generator, count.min(pool.len())) {
        let picked: serde_json::Map<String, Value> = ["id", "subject", "unit", "evidence", "note"]
            .iter()
            .map(|key| {
                (
                    key.to_string(),
                    row.get(*key).cloned().unwrap_or(Value::Null),
                )
            })
            .collect();
        out.line(py_dumps(&Value::Object(picked), false));
    }
    Ok(0)
}

fn cmd_report(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let mut rows = read_rows(values)?;
    if let Some(since) = args.some("since") {
        let cutoff = parse_since(since)?;
        rows.retain(|row| when(row) >= cutoff);
    }
    let wanted = args.some("subject");
    let chosen: Vec<String> = subjects(&rows)
        .into_iter()
        .filter(|subject| wanted.is_none_or(|prefix| subject.starts_with(prefix)))
        .collect();
    if chosen.is_empty() {
        out.line(format!("ledger: no rows in {}", values.ledger.display()));
    }
    for subject in &chosen {
        let summary = subject_summary(&rows, subject);
        out.line(summary_line(&summary));
        let misses = summary.get("misses").and_then(Value::as_u64).unwrap_or(0);
        let unverified = summary.get("unverified").cloned().unwrap_or(Value::Null);
        if let Some(recall) = summary.get("recall") {
            if misses > 0 {
                out.line(format!("  recall {} of {} (lower bound: only what a review found); unverified {unverified}", recall[0], recall[1]));
            } else {
                out.line(format!("  recall not measured: no review recorded Missed Findings; unverified {unverified}"));
            }
        }
        if let Some(cost) = summary.get("costPerValid").and_then(Value::as_f64) {
            out.line(format!(
                "  cost per valid finding ${}",
                format_fixed(cost, 2)
            ));
        }
        if let Some(reports) = summary.get("reports") {
            out.line(format!("  reports: {}", counts_line(reports)));
        }
        if role(subject) == "tree" {
            let results: Vec<(&str, &str)> = rows
                .iter()
                .filter(|row| text(row, "subject") == subject && text(row, "kind") == "decision")
                .map(|row| (text(row, "label"), text(row, "predicted")))
                .collect();
            for (label, info) in per_label(&results) {
                let precision = if info.tp + info.fp == 0 {
                    "-".to_string()
                } else {
                    format!("{} of {}", info.tp, info.tp + info.fp)
                };
                out.line(format!(
                    "  {label}: precision {precision}, recall {} of {}",
                    info.tp, info.support
                ));
            }
        }
    }
    let pending = unaligned(&rows);
    if !pending.is_empty() {
        out.line(format!("unaligned failures: {}", pending.len()));
    }
    Ok(0)
}

fn cmd_floors(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let tree = args.some("tree");
    let trees: Vec<String> = subjects(&rows)
        .into_iter()
        .filter(|subject| {
            role(subject) == "tree" && tree.is_none_or(|id| *subject == format!("tree:{id}"))
        })
        .collect();
    if trees.is_empty() {
        out.line("ledger: no labelled tree decisions");
    }
    for subject in &trees {
        for line in floors(&rows, subject, values) {
            out.line(line);
        }
    }
    Ok(0)
}

fn cmd_overlap(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let lines = overlap(&read_rows(values)?, args.get("question"));
    for line in &lines {
        out.line(line);
    }
    if lines.is_empty() {
        out.line("ledger: no question has valid findings keyed by more than one finder");
    }
    Ok(0)
}

fn cmd_failures(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let chosen = if args.flag("unaligned") {
        unaligned(&rows)
    } else {
        failures(&rows)
    };
    let wanted = args.some("subject");
    for row in chosen {
        if wanted.is_none_or(|prefix| text(row, "subject").starts_with(prefix)) {
            let evidence = [row.get("evidence"), row.get("note")]
                .into_iter()
                .flatten()
                .find(|value| py_truthy(value));
            match evidence {
                Some(found) => out.line(format!(
                    "{}  {}",
                    failure_line(row),
                    found
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| found.to_string())
                )),
                None => out.line(failure_line(row)),
            }
        }
    }
    Ok(0)
}

fn session_of(args: &Parsed) -> String {
    args.some("session")
        .map(str::to_string)
        .unwrap_or_else(current_session)
}

fn in_session(row: &Row, session: &str) -> bool {
    row.get("session").and_then(Value::as_str) == Some(session)
}

fn cmd_state(args: &Parsed, values: &LedgerSettings, tree_eval: &str, out: &mut Out) -> Step {
    if !values.realign {
        return Ok(0);
    }
    let rows = read_rows(values)?;
    let session = session_of(args);
    let fresh: Vec<&Row> = unaligned(&rows)
        .into_iter()
        .filter(|row| in_session(row, &session))
        .collect();
    let due: Vec<Value> = alignments(&rows)
        .into_iter()
        .filter(|alignment| in_session(alignment, &session))
        .map(|alignment| alignment_status(alignment, &rows, values))
        .filter(|status| {
            matches!(
                status.get("state").and_then(Value::as_str),
                Some("open" | "replaying" | "replay-failed")
            )
        })
        .collect();
    if fresh.is_empty() && due.is_empty() {
        return Ok(0);
    }
    let mut groups: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for row in &fresh {
        let cause = row
            .get("cause")
            .filter(|cause| py_truthy(cause))
            .and_then(Value::as_str)
            .unwrap_or("no cause");
        groups
            .entry((text(row, "subject").to_string(), cause.to_string()))
            .or_default()
            .push(text(row, "id").to_string());
    }
    let fresh_list: Vec<String> = groups
        .iter()
        .map(|((subject, cause), ids)| {
            format!("{subject} {cause}: {} ({})", ids.len(), ids.join(", "))
        })
        .collect();
    let due_list: Vec<String> = due
        .iter()
        .map(|status| status_line(status, values))
        .collect();
    let mut state = serde_json::Map::new();
    state.insert(
        "fresh".into(),
        json!(if fresh.is_empty() { "no" } else { "yes" }),
    );
    state.insert("freshCount".into(), json!(fresh.len().to_string()));
    state.insert("freshList".into(), json!(fresh_list.join("; ")));
    state.insert(
        "due".into(),
        json!(if due.is_empty() { "no" } else { "yes" }),
    );
    state.insert("dueList".into(), json!(due_list.join("; ")));
    state.insert("treeEval".into(), json!(tree_eval));
    out.line(py_dumps(&Value::Object(state), true));
    Ok(0)
}

fn write_realign_switch(root: &Path, enabled: bool) -> Result<PathBuf, String> {
    let path = root.join(".claude").join("research.local.toml");
    let mut source = if path.is_file() {
        fs::read_to_string(&path).map_err(|error| error.to_string())?
    } else {
        String::new()
    };
    let line = format!("realign = {}", if enabled { "true" } else { "false" });
    let table =
        fancy_regex::Regex::new(r"(?ms)^\[evals\][ \t]*\n(.*?)(?=^\[|\z)").expect("table pattern");
    let setting = fancy_regex::Regex::new(r"(?m)^realign\s*=.*$").expect("setting pattern");
    let found = table
        .captures(&source)
        .ok()
        .flatten()
        .and_then(|captures| captures.get(1).map(|body| (body.start(), body.end())));
    match found {
        None => {
            let gap = if !source.is_empty() && !source.ends_with("\n\n") {
                "\n"
            } else {
                ""
            };
            source = format!("{source}{gap}[evals]\n{line}\n");
        }
        Some((start, end)) => {
            let body = &source[start..end];
            let replaced = if matches!(setting.is_match(body), Ok(true)) {
                setting.replace_all(body, line.as_str()).into_owned()
            } else {
                let kept = body.trim_end_matches('\n');
                format!(
                    "{}{line}\n",
                    if kept.is_empty() {
                        String::new()
                    } else {
                        format!("{kept}\n")
                    }
                )
            };
            source = format!("{}{replaced}{}", &source[..start], &source[end..]);
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    fs::write(&path, source).map_err(|error| error.to_string())?;
    Ok(path)
}

fn cmd_realign(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let mut realign = values.realign;
    if let Some(state) = args.get("state") {
        write_realign_switch(&values.root, state == "on")?;
        realign = settings(&values.root).realign;
    }
    out.line(format!("realign: {}", if realign { "on" } else { "off" }));
    Ok(0)
}

fn cmd_line(
    args: &Parsed,
    values: &LedgerSettings,
    tree_eval: &str,
    stdin: Option<&str>,
    out: &mut Out,
) -> Step {
    let session = session_of(args);
    if let Some(turn_file) = args.some("turn-file") {
        let mut written = None;
        if let Some(input) = stdin {
            let payload: Value = serde_json::from_str(if input.is_empty() { "{}" } else { input })
                .unwrap_or_else(|_| json!({}));
            if let Some(transcript) = payload
                .get("transcript_path")
                .filter(|path| py_truthy(path))
                .and_then(Value::as_str)
            {
                written = Some(written_this_turn(transcript, &values.root).unwrap_or_default());
            }
        }
        turn_fingerprint(values, turn_file, &session, written.as_ref(), tree_eval);
    }
    let mut rows = read_rows(values)?;
    if outcomes_due_today(values) {
        record_outcomes(values, &rows)?;
        rows = read_rows(values)?;
    }
    let touched: BTreeSet<&str> = rows
        .iter()
        .filter(|row| {
            in_session(row, &session)
                && (FAILURE_KINDS.contains(&text(row, "kind"))
                    || matches!(text(row, "kind"), "decision" | "report"))
        })
        .map(|row| text(row, "subject"))
        .collect();
    let mut parts: Vec<String> = touched
        .iter()
        .map(|subject| summary_line(&subject_summary(&rows, subject)))
        .collect();
    let statuses: Vec<Value> = alignments(&rows)
        .into_iter()
        .map(|alignment| alignment_status(alignment, &rows, values))
        .collect();
    let state = |status: &Value| {
        status
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let live: Vec<&Value> = statuses
        .iter()
        .filter(|status| {
            !matches!(
                state(status).as_str(),
                "waived" | "reverted" | "improved" | "inconclusive" | "measured"
            )
        })
        .collect();
    for status in &live {
        if matches!(state(status).as_str(), "regressed" | "replay-failed") {
            parts.push(format!(
                "realign {} {}",
                status.get("id").and_then(Value::as_str).unwrap_or(""),
                state(status)
            ));
        }
    }
    if !live.is_empty() {
        parts.push(format!("{} alignments under evaluation", live.len()));
    }
    let pending = if values.realign {
        unaligned(&rows).len()
    } else {
        0
    };
    if pending > 0 {
        parts.push(format!("{pending} failures unaligned"));
    }
    let to_judge = rows
        .iter()
        .filter(|row| {
            text(row, "kind") == "outcome"
                && text(row, "label") == "re-edited"
                && role(text(row, "subject")) == "builder"
        })
        .count();
    if to_judge > 0 {
        parts.push(format!("{to_judge} builder re-edits to judge"));
    }
    if !parts.is_empty() {
        out.line(py_dumps(
            &json!({"systemMessage": format!("Evals: {}", parts.join(" | "))}),
            true,
        ));
    }
    Ok(0)
}

fn cmd_fingerprint(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let path = run_fingerprint(
        values,
        args.get("key").unwrap_or(""),
        args.get("subject").unwrap_or(""),
        Path::new(args.get("before").unwrap_or("")),
        args.get("sources").unwrap_or("Source"),
    )?;
    match path {
        Some(path) => out.line(format!("ledger: fingerprint {}", path.display())),
        None => out.line("ledger: nothing added to fingerprint"),
    }
    Ok(0)
}

fn cmd_outcomes(values: &LedgerSettings, out: &mut Out) -> Step {
    let written = record_outcomes(values, &read_rows(values)?)?;
    for row in &written {
        out.line(
            format!(
                "{} {} {} {} {}",
                text(row, "id"),
                text(row, "subject"),
                text(row, "unit"),
                text(row, "label"),
                text(row, "evidence")
            )
            .trim(),
        );
    }
    if written.is_empty() {
        out.line("ledger: no fingerprint has finished its window");
    }
    Ok(0)
}

fn cmd_align_open(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let pending: IndexMap<&str, &Row> = unaligned(&rows)
        .into_iter()
        .map(|row| (text(row, "id"), row))
        .collect();
    let subject = args.get("subject").unwrap_or("");
    let cause = args.get("cause").unwrap_or("");
    let given = args.get("failures").unwrap_or("");
    let chosen: Vec<String> = if given == "all" {
        pending
            .values()
            .filter(|row| text(row, "subject") == subject && text(row, "cause") == cause)
            .map(|row| text(row, "id").to_string())
            .collect()
    } else {
        given
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(str::to_string)
            .collect()
    };
    let unknown: Vec<&str> = chosen
        .iter()
        .map(String::as_str)
        .filter(|item| !pending.contains_key(item))
        .collect();
    if !unknown.is_empty() || chosen.is_empty() {
        let named = if unknown.is_empty() {
            "none chosen".to_string()
        } else {
            unknown.join(", ")
        };
        out.error(format!("ledger: not unaligned failures: {named}"));
        return Ok(2);
    }
    if chosen
        .iter()
        .any(|id| text(pending[id.as_str()], "subject") != subject)
    {
        out.error("ledger: failures must belong to this subject");
        return Ok(2);
    }
    let eligible = scoped_rows(&rows, subject, args.get("mechanism").unwrap_or(""));
    let observations: Vec<_> = eligible.into_iter().map(|(_, row)| row).collect();
    let (k, n) = tally(&observations);
    let label = if args.some("waive").is_some() {
        "waived"
    } else {
        "open"
    };
    let change = args.some("change").or(args.get("waive"));
    let files: Vec<&str> = args
        .get("files")
        .unwrap_or("")
        .split(',')
        .filter(|item| !item.is_empty())
        .collect();
    let row = make_row(
        "alignment",
        subject,
        label,
        None,
        vec![
            ("cause", string_field(args, "cause")),
            ("failures", json!(chosen)),
            ("mechanism", string_field(args, "mechanism")),
            ("finding", string_field(args, "finding")),
            (
                "change",
                change.map(|text| json!(text)).unwrap_or(Value::Null),
            ),
            ("files", json!(files)),
            ("replay", string_field(args, "replay")),
            ("baseline", json!({"k": k, "n": n})),
        ],
    )?;
    write_rows(values, std::slice::from_ref(&row))?;
    out.line(format!(
        "{} {label}: {} failures, baseline {}",
        text(&row, "id"),
        chosen.len(),
        rate_text(k, n)
    ));
    Ok(0)
}

fn alignment_failures(alignment: &Row) -> Vec<String> {
    alignment
        .get("failures")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn replay_evidence(path: &str, case: &Row) -> Option<String> {
    use sha2::{Digest, Sha256};
    let data = fs::read(path).ok()?;
    let content = std::str::from_utf8(&data).ok()?;
    let mut found = false;
    for line in content.lines().filter(|line| !line.trim().is_empty()) {
        let result: Value = serde_json::from_str(line).ok()?;
        let unit = result.get("unit").and_then(Value::as_str).unwrap_or("");
        if unit.is_empty() || (unit != text(case, "id") && unit != text(case, "unit")) {
            continue;
        }
        if result["pass"] != true || result["ok"] == false || py_truthy(&result["error"]) {
            return None;
        }
        found = true;
    }
    found.then(|| format!("{:x}", Sha256::digest(&data)))
}

fn cmd_align_replay(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let id = args.get("alignment").unwrap_or("");
    let Some(alignment) = alignments(&rows)
        .into_iter()
        .find(|row| text(row, "id") == id)
        .cloned()
    else {
        out.error(format!("ledger: no alignment {id}"));
        return Ok(2);
    };
    let unit = args.get("unit").unwrap_or("");
    let result = args.get("result").unwrap_or("");
    let listed = alignment_failures(&alignment);
    let targeted = listed.iter().any(|failure| failure == unit);
    let own = text(&alignment, "id");
    if matches!(result, "fixed" | "repeated") && !targeted {
        out.error(format!(
            "ledger: {result} is recorded on one of {own}'s failures ({}), and {unit} is not one",
            listed.join(", ")
        ));
        return Ok(2);
    }
    if matches!(result, "held" | "broke") && targeted {
        out.error(format!("ledger: {result} is recorded on a case the worker got right, and {unit} is one of {own}'s failures; name a passing row instead"));
        return Ok(2);
    }
    let Some(case) = rows
        .iter()
        .find(|row| text(row, "id") == unit && replay_source(&alignment, row, result))
    else {
        out.error(
            "ledger: replay needs an existing original case of the right subject and outcome",
        );
        return Ok(2);
    };
    if matches!(result, "held" | "broke")
        && !text(case, "unit").is_empty()
        && rows.iter().any(|row| {
            listed.iter().any(|id| id == text(row, "id")) && text(row, "unit") == text(case, "unit")
        })
    {
        out.error("ledger: the protected success must be a distinct unit");
        return Ok(2);
    }
    let mut digest = Value::Null;
    if matches!(result, "held" | "fixed") {
        let Some(hash) = replay_evidence(args.get("evidence").unwrap_or(""), case) else {
            out.error("ledger: --evidence needs passing JSONL results for this unit");
            return Ok(2);
        };
        digest = json!(hash);
    }
    let row = make_row(
        "replay",
        text(&alignment, "subject"),
        result,
        None,
        vec![
            ("alignment", json!(own)),
            ("unit", json!(unit)),
            ("source", json!("replay")),
            ("note", string_field(args, "note")),
            ("evidence", string_field(args, "evidence")),
            ("evidence_sha256", digest),
        ],
    )?;
    write_rows(values, &[row])?;
    let reloaded = read_rows(values)?;
    out.line(status_line(
        &alignment_status(&alignment, &reloaded, values),
        values,
    ));
    Ok(0)
}

fn cmd_align_revert(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let id = args.get("alignment").unwrap_or("");
    let Some(alignment) = alignments(&rows)
        .into_iter()
        .find(|row| text(row, "id") == id)
    else {
        out.error(format!("ledger: no alignment {id}"));
        return Ok(2);
    };
    let row = make_row(
        "align-event",
        text(alignment, "subject"),
        "reverted",
        None,
        vec![
            ("alignment", json!(text(alignment, "id"))),
            ("note", string_field(args, "note")),
        ],
    )?;
    write_rows(values, &[row])?;
    out.line(format!("{} reverted", text(alignment, "id")));
    Ok(0)
}

fn cmd_align_status(args: &Parsed, values: &LedgerSettings, out: &mut Out) -> Step {
    let rows = read_rows(values)?;
    let wanted = args.some("alignment");
    let chosen: Vec<&Row> = alignments(&rows)
        .into_iter()
        .filter(|row| wanted.is_none_or(|id| text(row, "id") == id))
        .collect();
    if chosen.is_empty() {
        out.line("ledger: no alignments");
    }
    for alignment in chosen {
        let status = alignment_status(alignment, &rows, values);
        if args.flag("json") {
            out.line(py_dumps(&status, true));
        } else {
            out.line(status_line(&status, values));
            out.line(format!(
                "  change: {}",
                status.get("change").and_then(Value::as_str).unwrap_or("")
            ));
        }
    }
    Ok(0)
}

fn add_kinds() -> Vec<&'static str> {
    KINDS
        .iter()
        .copied()
        .filter(|kind| !matches!(*kind, "alignment" | "align-event"))
        .collect()
}

fn spec_for(group: &str, command: &str) -> Option<Vec<Arg>> {
    let causes: Vec<&'static str> = CAUSES.to_vec();
    let cause = || Arg::Value {
        name: "cause",
        choices: Some(causes.clone()),
        required: false,
        float: false,
        default: None,
    };
    Some(match (group, command) {
        ("ledger", "add") => {
            let mut spec = vec![
                Arg::Value {
                    name: "kind",
                    choices: Some(add_kinds()),
                    required: true,
                    float: false,
                    default: None,
                },
                required("subject"),
                required("label"),
            ];
            for name in [
                "unit",
                "group",
                "predicted",
                "severity",
                "source",
                "evidence",
                "note",
                "supersedes",
                "alignment",
                "session",
                "question",
                "finding",
                "started-at",
                "exposure",
            ] {
                spec.push(value(name));
            }
            spec.extend([cause(), float("confidence"), float("cost")]);
            spec
        }
        ("ledger", "review") => vec![positional("file"), required("subject"), value("session")],
        ("ledger", "batch") => vec![
            positional("file"),
            required("subject"),
            required("group"),
            Arg::Value {
                name: "kind",
                choices: Some(vec!["claim", "miss", "decision"]),
                required: false,
                float: false,
                default: Some("claim"),
            },
            value("session"),
            value("question"),
        ],
        ("ledger", "overlap") => vec![value("question")],
        ("ledger", "judge") => vec![
            positional("claim"),
            Arg::Positional {
                name: "verdict",
                choices: Some(vec!["upheld", "overturned"]),
                optional: false,
            },
            Arg::Value {
                name: "subject",
                choices: None,
                required: false,
                float: false,
                default: Some("coordinator:claude"),
            },
            cause(),
            value("note"),
        ],
        ("ledger", "sample") => vec![value("group"), value("n")],
        ("ledger", "report") => vec![value("subject"), value("since")],
        ("ledger", "floors") => vec![value("tree")],
        ("ledger", "failures") => vec![Arg::Flag("unaligned"), value("subject")],
        ("ledger", "state") => vec![value("session")],
        ("ledger", "line") => vec![value("session"), value("turn-file")],
        ("ledger", "fingerprint") => vec![
            required("key"),
            required("subject"),
            required("before"),
            Arg::Value {
                name: "sources",
                choices: None,
                required: false,
                float: false,
                default: Some("Source"),
            },
        ],
        ("ledger", "outcomes") => vec![],
        ("realign", _) => vec![Arg::Positional {
            name: "state",
            choices: Some(vec!["on", "off"]),
            optional: true,
        }],
        ("align", "open") => vec![
            required("subject"),
            required("failures"),
            cause(),
            value("change"),
            value("files"),
            value("replay"),
            value("waive"),
            value("mechanism"),
            value("finding"),
        ],
        ("align", "replay") => vec![
            positional("alignment"),
            positional("unit"),
            Arg::Positional {
                name: "result",
                choices: Some(vec!["fixed", "held", "repeated", "broke"]),
                optional: false,
            },
            value("note"),
            value("evidence"),
        ],
        ("align", "revert") => vec![positional("alignment"), value("note")],
        ("align", "status") => vec![
            Arg::Positional {
                name: "alignment",
                choices: None,
                optional: true,
            },
            Arg::Flag("json"),
        ],
        _ => return None,
    })
}

const LEDGER_COMMANDS: [&str; 13] = [
    "add",
    "review",
    "batch",
    "overlap",
    "judge",
    "sample",
    "report",
    "floors",
    "failures",
    "state",
    "line",
    "fingerprint",
    "outcomes",
];
const ALIGN_COMMANDS: [&str; 4] = ["open", "replay", "revert", "status"];

fn usage_error(prog: &str, usage: &str, message: &str) -> CommandOutput {
    CommandOutput {
        code: 2,
        stdout: String::new(),
        stderr: format!("{usage}\n{prog}: error: {message}\n"),
    }
}

const TOP_USAGE: &str = "usage: tree-eval [-h] [--root ROOT] {ledger,realign,align} ...";

pub fn run_ledger_command(argv: &[String], root: &Path, tree_eval: &str) -> CommandOutput {
    run_ledger_command_with_stdin(argv, root, tree_eval, None)
}

pub fn run_ledger_command_with_stdin(
    argv: &[String],
    root: &Path,
    tree_eval: &str,
    stdin: Option<&str>,
) -> CommandOutput {
    let Some(group) = argv.first().map(String::as_str) else {
        return usage_error(
            "tree-eval",
            TOP_USAGE,
            "the following arguments are required: group",
        );
    };
    let (command, rest) = match group {
        "realign" => ("", &argv[1..]),
        "ledger" | "align" => {
            let listed: &[&str] = if group == "ledger" {
                &LEDGER_COMMANDS
            } else {
                &ALIGN_COMMANDS
            };
            match argv.get(1) {
                Some(command) if listed.contains(&command.as_str()) => {
                    (command.as_str(), &argv[2..])
                }
                Some(command) => {
                    let message = format!(
                        "argument command: invalid choice: '{command}' (choose from {})",
                        choice_text(listed)
                    );
                    return usage_error(
                        &format!("tree-eval {group}"),
                        &format!("usage: tree-eval {group} [-h] {{{}}} ...", listed.join(",")),
                        &message,
                    );
                }
                None => {
                    let usage =
                        format!("usage: tree-eval {group} [-h] {{{}}} ...", listed.join(","));
                    return usage_error(
                        &format!("tree-eval {group}"),
                        &usage,
                        "the following arguments are required: command",
                    );
                }
            }
        }
        other => {
            let message = format!(
                "argument group: invalid choice: '{other}' (choose from ledger, realign, align)"
            );
            return usage_error("tree-eval", TOP_USAGE, &message);
        }
    };
    let spec = spec_for(group, command).expect("every listed command has a spec");
    let prog = if command.is_empty() {
        format!("tree-eval {group}")
    } else {
        format!("tree-eval {group} {command}")
    };
    let args = match parse(rest, &spec) {
        Ok(args) => args,
        Err(message) if message.starts_with("unrecognized arguments") => {
            return usage_error("tree-eval", TOP_USAGE, &message);
        }
        Err(message) => return usage_error(&prog, &usage_of(&prog, &spec), &message),
    };
    let values = settings(root);
    let mut out = Out::default();
    let result = match (group, command) {
        ("ledger", "add") => cmd_add(&args, &values, &mut out),
        ("ledger", "review") => cmd_review(&args, &values, &mut out),
        ("ledger", "batch") => cmd_batch(&args, &values, &mut out),
        ("ledger", "overlap") => cmd_overlap(&args, &values, &mut out),
        ("ledger", "judge") => cmd_judge(&args, &values, &mut out),
        ("ledger", "sample") => cmd_sample(&args, &values, &mut out),
        ("ledger", "report") => cmd_report(&args, &values, &mut out),
        ("ledger", "floors") => cmd_floors(&args, &values, &mut out),
        ("ledger", "failures") => cmd_failures(&args, &values, &mut out),
        ("ledger", "state") => cmd_state(&args, &values, tree_eval, &mut out),
        ("ledger", "line") => cmd_line(&args, &values, tree_eval, stdin, &mut out),
        ("ledger", "fingerprint") => cmd_fingerprint(&args, &values, &mut out),
        ("ledger", "outcomes") => cmd_outcomes(&values, &mut out),
        ("realign", _) => cmd_realign(&args, &values, &mut out),
        ("align", "open") => cmd_align_open(&args, &values, &mut out),
        ("align", "replay") => cmd_align_replay(&args, &values, &mut out),
        ("align", "revert") => cmd_align_revert(&args, &values, &mut out),
        _ => cmd_align_status(&args, &values, &mut out),
    };
    let code = match result {
        Ok(code) => code,
        Err(message) => {
            let _ = writeln!(out.stderr, "ledger: {message}");
            2
        }
    };
    CommandOutput {
        code,
        stdout: out.stdout,
        stderr: out.stderr,
    }
}
