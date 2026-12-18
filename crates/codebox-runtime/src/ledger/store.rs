//! Ledger rows, settings and storage, as CodeBox's `treeval/ledger_store.py`: the row kinds and their labels, the
//! `[pipeline]` and `[evals]` settings in `.claude/research.toml`, and the JSONL file.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::trees::py::float_repr;

use super::hub::{hub_of, read_rows, send_rows};

pub const REPLAY_ENV: &str = "CODEBOX_REPLAY";
pub const REPLAY_LEDGER_ENV: &str = "CODEBOX_REPLAY_LEDGER";

pub type Row = serde_json::Map<String, Value>;

pub const CAUSES: [&str; 8] = [
    "context",
    "misread",
    "coverage",
    "invented",
    "scope",
    "reasoning",
    "tooling",
    "noise",
];
pub const SEVERE: [&str; 2] = ["P0", "P1"];
pub const REALIGNED_ROLES: [&str; 5] = [
    "analyst",
    "worker",
    "builder",
    "coordinator",
    "orchestrator",
];
pub const FAILURE_KINDS: [&str; 6] = ["claim", "miss", "step", "judge", "outcome", "turn"];
pub const KINDS: [&str; 12] = [
    "claim",
    "miss",
    "report",
    "step",
    "judge",
    "outcome",
    "turn",
    "replay",
    "decision",
    "alignment",
    "align-event",
    "conclusion",
];

#[derive(Debug, Clone, PartialEq)]
pub struct LedgerSettings {
    pub ledger: PathBuf,
    pub root: PathBuf,
    pub directive_precision: f64,
    pub block_precision: f64,
    pub min_n: usize,
    pub postfix_days: i64,
    pub judge_sample: usize,
    pub realign: bool,
}

pub fn labels_of(kind: &str) -> &'static [(&'static str, Option<bool>)] {
    match kind {
        "claim" => &[
            ("confirmed", Some(true)),
            ("corrected", Some(true)),
            ("stale", Some(true)),
            ("refuted", Some(false)),
            ("unverified", None),
        ],
        "miss" => &[("missed", Some(false))],
        "report" => &[
            ("accept", Some(true)),
            ("accept with corrections", Some(true)),
            ("major revision", Some(false)),
            ("reject", Some(false)),
        ],
        "step" => &[
            ("accepted", Some(true)),
            ("revised", Some(false)),
            ("rejected", Some(false)),
        ],
        "judge" => &[("upheld", Some(true)), ("overturned", Some(false))],
        "outcome" => &[
            ("held", Some(true)),
            ("post-fixed", Some(false)),
            ("re-edited", None),
        ],
        "turn" => &[("1", Some(true)), ("0", Some(false))],
        "replay" => &[
            ("fixed", Some(true)),
            ("held", Some(true)),
            ("repeated", Some(false)),
            ("broke", Some(false)),
        ],
        "alignment" => &[("open", None), ("waived", None)],
        "align-event" => &[("reverted", None)],
        "conclusion" => &[("kept", None), ("changed", None), ("overruled", None)],
        _ => &[],
    }
}

pub fn rate_kind(role: &str) -> Option<&'static str> {
    match role {
        "analyst" | "worker" | "position" => Some("claim"),
        "builder" => Some("step"),
        "coordinator" => Some("judge"),
        "tree" => Some("decision"),
        "orchestrator" => Some("turn"),
        _ => None,
    }
}

pub fn rate_word(kind: &str) -> &'static str {
    match kind {
        "claim" => "valid",
        "step" => "accepted",
        "judge" => "refutations upheld",
        "decision" => "right",
        _ => "right first try",
    }
}

fn analyst_dir(root: &Path) -> PathBuf {
    let tooling = root.join("tooling").join("analyst");
    if tooling.exists() {
        tooling
    } else {
        root.join(".analyst")
    }
}

fn number_of(value: &toml::Value) -> Option<f64> {
    match value {
        toml::Value::Integer(n) => Some(*n as f64),
        toml::Value::Float(f) => Some(*f),
        _ => None,
    }
}

pub fn settings(root: &Path) -> LedgerSettings {
    let default_ledger = analyst_dir(root)
        .strip_prefix(root)
        .map(Path::to_path_buf)
        .unwrap_or_default()
        .join("evals")
        .join("ledger.jsonl");
    let mut values = LedgerSettings {
        ledger: default_ledger,
        root: root.to_path_buf(),
        directive_precision: 0.7,
        block_precision: 0.9,
        min_n: 20,
        postfix_days: 14,
        judge_sample: 2,
        realign: true,
    };
    for name in ["research.toml", "research.local.toml"] {
        let path = root.join(".claude").join(name);
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(table) = text.parse::<toml::Table>() else {
            continue;
        };
        if let Some(ledger) = table
            .get("pipeline")
            .and_then(|p| p.get("eval_ledger"))
            .and_then(toml::Value::as_str)
            .filter(|l| !l.is_empty())
        {
            values.ledger = PathBuf::from(ledger);
        }
        let Some(evals) = table.get("evals").and_then(toml::Value::as_table) else {
            continue;
        };
        for (key, value) in evals {
            match key.as_str() {
                "directive_precision" => {
                    values.directive_precision =
                        number_of(value).unwrap_or(values.directive_precision)
                }
                "block_precision" => {
                    values.block_precision = number_of(value).unwrap_or(values.block_precision)
                }
                "min_n" => {
                    values.min_n = number_of(value).map(|n| n as usize).unwrap_or(values.min_n)
                }
                "postfix_days" => {
                    values.postfix_days = number_of(value)
                        .map(|n| n as i64)
                        .unwrap_or(values.postfix_days)
                }
                "judge_sample" => {
                    values.judge_sample = number_of(value)
                        .map(|n| n as usize)
                        .unwrap_or(values.judge_sample)
                }
                "realign" => values.realign = value.as_bool().unwrap_or(values.realign),
                "ledger" => {
                    if let Some(ledger) = value.as_str() {
                        values.ledger = PathBuf::from(ledger);
                    }
                }
                _ => {}
            }
        }
    }
    values.ledger = root.join(&values.ledger);
    values
}

pub fn stamp() -> String {
    chrono::Local::now()
        .format("%Y-%m-%dT%H:%M:%S%.6f%:z")
        .to_string()
}

pub fn when(row: &Row) -> chrono::DateTime<chrono::FixedOffset> {
    let text = row.get("date").and_then(Value::as_str).unwrap_or("");
    chrono::DateTime::parse_from_rfc3339(text).unwrap_or_else(|_| {
        chrono::DateTime::from_timestamp(0, 0)
            .unwrap_or_default()
            .fixed_offset()
    })
}

pub fn current_session() -> String {
    for name in ["CLAUDE_CODE_SESSION_ID", "TREEJEV_SESSION"] {
        if let Ok(value) = std::env::var(name)
            && !value.is_empty()
        {
            return value;
        }
    }
    String::new()
}

pub fn role(subject: &str) -> &str {
    subject.split(':').next().unwrap_or(subject)
}

fn py_repr(text: &str) -> String {
    if text.contains('\'') && !text.contains('"') {
        return format!("\"{text}\"");
    }
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

fn empty_field(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

pub fn make_row(
    kind: &str,
    subject: &str,
    label: &str,
    session: Option<&str>,
    fields: Vec<(&str, Value)>,
) -> Result<Row, String> {
    let label = label.trim().to_lowercase();
    if !KINDS.contains(&kind) {
        return Err(format!(
            "unknown kind {}; one of {}",
            py_repr(kind),
            KINDS.join(", ")
        ));
    }
    let labels = labels_of(kind);
    if !labels.is_empty() && !labels.iter().any(|(name, _)| *name == label) {
        let names: Vec<&str> = labels.iter().map(|(name, _)| *name).collect();
        return Err(format!(
            "{kind} label {} is not one of {}",
            py_repr(&label),
            names.join(", ")
        ));
    }
    let field = |name: &str| {
        fields
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
    };
    if kind == "decision" && field("predicted").is_none_or(|value| !py_truthy(value)) {
        return Err("a decision row needs --predicted, the action the tree reached".to_string());
    }
    if let Some(Value::String(cause)) = field("cause")
        && !cause.is_empty()
        && !CAUSES.contains(&cause.as_str())
    {
        return Err(format!(
            "cause {} is not one of {}",
            py_repr(cause),
            CAUSES.join(", ")
        ));
    }
    let session = session
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(current_session);
    let mut row = Row::new();
    row.insert(
        "id".to_string(),
        Value::String(format!(
            "r{}",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        )),
    );
    row.insert("date".to_string(), Value::String(stamp()));
    row.insert("session".to_string(), Value::String(session));
    row.insert("kind".to_string(), Value::String(kind.to_string()));
    row.insert("subject".to_string(), Value::String(subject.to_string()));
    row.insert("label".to_string(), Value::String(label));
    for (key, value) in fields {
        if !empty_field(&value) {
            row.insert(key.to_string(), value);
        }
    }
    Ok(row)
}

fn python_json(value: &Value, ascii: bool, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match (n.as_i64(), n.as_u64(), n.as_f64()) {
            (Some(i), _, _) => out.push_str(&i.to_string()),
            (_, Some(u), _) => out.push_str(&u.to_string()),
            (_, _, Some(f)) => out.push_str(&float_repr(f)),
            _ => out.push_str(&n.to_string()),
        },
        Value::String(text) => python_string(text, ascii, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                python_json(item, ascii, out);
            }
            out.push(']');
        }
        Value::Object(fields) => {
            out.push('{');
            for (index, (key, item)) in fields.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                python_string(key, ascii, out);
                out.push_str(": ");
                python_json(item, ascii, out);
            }
            out.push('}');
        }
    }
}

fn python_string(text: &str, ascii: bool, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (ascii && (c as u32) > 0x7e) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn py_dumps(value: &Value, ascii: bool) -> String {
    let mut out = String::new();
    python_json(value, ascii, &mut out);
    out
}

pub fn row_json(row: &Row) -> String {
    py_dumps(&Value::Object(row.clone()), false)
}

pub fn load(path: &Path) -> Result<Vec<Row>, String> {
    let rows: Vec<Row> = match hub_of(path) {
        Some(hub) => read_rows(&hub)?,
        None => {
            let text = if path.is_file() {
                fs::read_to_string(path).map_err(|error| error.to_string())?
            } else {
                String::new()
            };
            let mut rows = Vec::new();
            for line in text.lines().filter(|line| !line.trim().is_empty()) {
                match serde_json::from_str::<Value>(line) {
                    Ok(Value::Object(row)) => rows.push(row),
                    Ok(_) => return Err(format!("a ledger row is not an object: {line}")),
                    Err(error) => return Err(error.to_string()),
                }
            }
            rows
        }
    };
    let superseded: std::collections::HashSet<String> = rows
        .iter()
        .filter_map(|row| row.get("supersedes").and_then(Value::as_str))
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .collect();
    Ok(rows
        .into_iter()
        .filter(|row| {
            !row.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| superseded.contains(id))
        })
        .collect())
}

pub fn append(path: &Path, rows: &[Row]) -> Result<(), String> {
    let mut path = path.to_path_buf();
    let mut hub = hub_of(&path);
    if std::env::var_os(REPLAY_ENV).is_some_and(|value| !value.is_empty()) {
        hub = None;
        path = std::env::var_os(REPLAY_LEDGER_ENV)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("codebox-replay-ledger.jsonl"));
    }
    if let Some(hub) = hub {
        if !send_rows(rows, &hub) {
            return Err("the session-data repository did not take the ledger rows".to_string());
        }
        return Ok(());
    }
    let written = (|| -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        for row in rows {
            writeln!(file, "{}", row_json(row))?;
        }
        Ok(())
    })();
    written.map_err(|error| error.to_string())
}
