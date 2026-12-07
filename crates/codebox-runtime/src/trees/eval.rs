//! Measuring a tree on labelled rows, as CodeBox's `tree-eval split`, `run` and `compare` do: a split
//! stratified by label, runs on the dev rows and, once, on the held-back test rows, scored with the same
//! accuracy, baseline, per-label recall and precision, and written to the same files (`results.jsonl`,
//! `score.json`, `report.md`, `runs.tsv`, `test-ledger.tsv`), so a study kept with `tree-eval` carries on here.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, bail};
use chrono::NaiveDateTime;
use futures::stream::{self, StreamExt};
use indexmap::IndexMap;
use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

use super::evaluate::Evaluator;
use super::load::{load_tree, trees_dir_for};
use super::model::{State, TreeGraph};
use super::py::{PyRandom, float_repr, format_fixed, format_percent, json_dumps, round_half_even};
use super::walk::{DEFAULT_MAX_STEPS, run_tree};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn json_f64(x: f64) -> Value {
    Number::from_f64(x)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

fn str_field<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

fn py_str(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                float_repr(f)
            } else {
                n.to_string()
            }
        }
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn truncate_300(s: &str) -> String {
    s.trim().chars().take(300).collect()
}

pub fn read_jsonl(path: &Path) -> Result<Vec<Value>> {
    let content =
        fs::read_to_string(path).with_context(|| format!("Failed to read {}", path.display()))?;
    let mut rows = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            let value: Value = serde_json::from_str(trimmed)
                .with_context(|| format!("Failed to parse JSONL line in {}", path.display()))?;
            rows.push(value);
        }
    }
    Ok(rows)
}

pub fn split_rows(rows: &[Value], seed: i64, test_fraction: f64) -> Vec<Value> {
    let mut by_label: IndexMap<String, Vec<String>> = IndexMap::new();
    for r in rows {
        let label = str_field(r, "label").to_string();
        let id = str_field(r, "id").to_string();
        by_label.entry(label).or_default().push(id);
    }

    let mut test_ids_by_label: HashMap<String, HashSet<String>> = HashMap::new();
    for (label, mut ids) in by_label {
        ids.sort();
        let mut rng = PyRandom::from_str_seed(&format!("{seed}:{label}"));
        rng.shuffle(&mut ids);
        let n_test =
            (round_half_even(ids.len() as f64 * test_fraction).max(0) as usize).min(ids.len());
        let test_set: HashSet<String> = ids.into_iter().take(n_test).collect();
        test_ids_by_label.insert(label, test_set);
    }

    rows.iter()
        .map(|r| {
            let mut copy = r.clone();
            let label = str_field(r, "label");
            let id = str_field(r, "id");
            let split = if test_ids_by_label
                .get(label)
                .is_some_and(|set| set.contains(id))
            {
                "test"
            } else {
                "dev"
            };
            if let Some(obj) = copy.as_object_mut() {
                obj.insert("split".to_string(), Value::String(split.to_string()));
            }
            copy
        })
        .collect()
}

pub fn score(results: &[Value]) -> Value {
    let n = results.len();
    let correct = results
        .iter()
        .filter(|r| str_field(r, "predicted") == str_field(r, "label"))
        .count();
    let accuracy = if n > 0 {
        correct as f64 / n as f64
    } else {
        0.0
    };

    let mut label_counts: IndexMap<String, usize> = IndexMap::new();
    for r in results {
        *label_counts
            .entry(str_field(r, "label").to_string())
            .or_insert(0) += 1;
    }

    let (baseline_label, baseline_accuracy) = if let Some((best_label, best_count)) = label_counts
        .iter()
        .min_by(|(la, ca), (lb, cb)| cb.cmp(ca).then_with(|| la.cmp(lb)))
    {
        (
            Value::String(best_label.clone()),
            json_f64(*best_count as f64 / n as f64),
        )
    } else {
        (Value::Null, json_f64(0.0))
    };

    let errors = results
        .iter()
        .filter(|r| str_field(r, "predicted") == "error")
        .count();

    let mut labels = BTreeSet::new();
    for r in results {
        let label = str_field(r, "label");
        if label != "error" {
            labels.insert(label.to_string());
        }
        let predicted = str_field(r, "predicted");
        if predicted != "error" {
            labels.insert(predicted.to_string());
        }
    }

    let mut per_label = Map::new();
    for lbl in &labels {
        let mut support = 0usize;
        let mut tp = 0usize;
        let mut fp = 0usize;
        let mut fn_ = 0usize;
        for r in results {
            let r_label = str_field(r, "label");
            let r_pred = str_field(r, "predicted");
            if r_label == lbl {
                support += 1;
                if r_pred == lbl {
                    tp += 1;
                } else {
                    fn_ += 1;
                }
            } else if r_pred == lbl {
                fp += 1;
            }
        }
        let recall = if support > 0 {
            json_f64(tp as f64 / support as f64)
        } else {
            Value::Null
        };
        let precision = if tp + fp > 0 {
            json_f64(tp as f64 / (tp + fp) as f64)
        } else {
            Value::Null
        };

        let mut info = Map::new();
        info.insert("support".to_string(), Value::from(support));
        info.insert("tp".to_string(), Value::from(tp));
        info.insert("fp".to_string(), Value::from(fp));
        info.insert("fn".to_string(), Value::from(fn_));
        info.insert("recall".to_string(), recall);
        info.insert("precision".to_string(), precision);
        per_label.insert(lbl.clone(), Value::Object(info));
    }

    let mut confusion = Map::new();
    for r in results {
        let actual = str_field(r, "label");
        let pred = str_field(r, "predicted");
        let inner = confusion
            .entry(actual.to_string())
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .expect("confusion entry is an object");
        let next = inner.get(pred).and_then(Value::as_u64).unwrap_or(0) + 1;
        inner.insert(pred.to_string(), Value::from(next));
    }

    let mut misses = Vec::new();
    for r in results {
        let r_label = str_field(r, "label");
        let r_pred = str_field(r, "predicted");
        if r_pred != r_label {
            let mut miss = Map::new();
            miss.insert(
                "id".to_string(),
                r.get("id").cloned().unwrap_or(Value::Null),
            );
            miss.insert(
                "label".to_string(),
                r.get("label").cloned().unwrap_or(Value::Null),
            );
            miss.insert(
                "predicted".to_string(),
                r.get("predicted").cloned().unwrap_or(Value::Null),
            );
            miss.insert(
                "confidence".to_string(),
                r.get("confidence").cloned().unwrap_or(Value::Null),
            );
            misses.push(Value::Object(miss));
        }
    }

    let mut out = Map::new();
    out.insert("n".to_string(), Value::from(n));
    out.insert("correct".to_string(), Value::from(correct));
    out.insert("accuracy".to_string(), json_f64(accuracy));
    out.insert("baseline_label".to_string(), baseline_label);
    out.insert("baseline_accuracy".to_string(), baseline_accuracy);
    out.insert("errors".to_string(), Value::from(errors));
    out.insert("per_label".to_string(), Value::Object(per_label));
    out.insert("confusion".to_string(), Value::Object(confusion));
    out.insert("misses".to_string(), Value::Array(misses));
    Value::Object(out)
}

pub fn render_markdown(score: &Value, title: &str, show_misses: bool) -> String {
    let correct = score.get("correct").and_then(Value::as_u64).unwrap_or(0);
    let n = score.get("n").and_then(Value::as_u64).unwrap_or(0);
    let accuracy = score.get("accuracy").and_then(Value::as_f64).unwrap_or(0.0);
    let baseline_label = py_str(score.get("baseline_label").unwrap_or(&Value::Null));
    let baseline_accuracy = score
        .get("baseline_accuracy")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let errors = score.get("errors").and_then(Value::as_u64).unwrap_or(0);

    let mut lines = vec![
        format!("# {title}"),
        String::new(),
        format!("Accuracy: {correct}/{n} ({})", format_percent(accuracy, 1)),
        format!(
            "Baseline ({baseline_label}): {}",
            format_percent(baseline_accuracy, 1)
        ),
        format!("Errors: {errors}"),
        String::new(),
        "| label | support | recall | precision |".to_string(),
        "| --- | --- | --- | --- |".to_string(),
    ];

    if let Some(per_label) = score.get("per_label").and_then(Value::as_object) {
        let mut keys: Vec<&String> = per_label.keys().collect();
        keys.sort();
        for lbl in keys {
            let info = &per_label[lbl];
            let support = info.get("support").and_then(Value::as_u64).unwrap_or(0);
            let rec_str = match info.get("recall").and_then(Value::as_f64) {
                Some(r) => format_percent(r, 1),
                None => "-".to_string(),
            };
            let prec_str = match info.get("precision").and_then(Value::as_f64) {
                Some(p) => format_percent(p, 1),
                None => "-".to_string(),
            };
            lines.push(format!("| {lbl} | {support} | {rec_str} | {prec_str} |"));
        }
    }

    if show_misses {
        lines.push(String::new());
        lines.push("## Misses".to_string());
        if let Some(misses) = score.get("misses").and_then(Value::as_array) {
            for m in misses {
                let id = py_str(m.get("id").unwrap_or(&Value::Null));
                let label = py_str(m.get("label").unwrap_or(&Value::Null));
                let predicted = py_str(m.get("predicted").unwrap_or(&Value::Null));
                let confidence = py_str(m.get("confidence").unwrap_or(&Value::Null));
                lines.push(format!(
                    "- {id}: expected {label}, got {predicted} (confidence {confidence})"
                ));
            }
        }
    }

    lines.join("\n") + "\n"
}

pub fn compare(a: &[Value], b: &[Value]) -> Result<Value> {
    let mut set_a = HashSet::with_capacity(a.len());
    for ra in a {
        let id = str_field(ra, "id");
        if !set_a.insert(id) {
            bail!("Results lists must hold the same set of ids");
        }
    }

    let mut b_by_id = HashMap::with_capacity(b.len());
    for rb in b {
        let id = str_field(rb, "id");
        if b_by_id.insert(id, rb).is_some() {
            bail!("Results lists must hold the same set of ids");
        }
    }

    if set_a.len() != b_by_id.len() || set_a.iter().any(|id| !b_by_id.contains_key(id)) {
        bail!("Results lists must hold the same set of ids");
    }

    let mut fixed = Vec::new();
    let mut broken = Vec::new();
    let mut both_wrong = Vec::new();

    for ra in a {
        let row_id = str_field(ra, "id");
        let rb = b_by_id[row_id];
        let a_correct = str_field(ra, "predicted") == str_field(ra, "label");
        let b_correct = str_field(rb, "predicted") == str_field(rb, "label");

        if !a_correct && b_correct {
            fixed.push(Value::String(row_id.to_string()));
        } else if a_correct && !b_correct {
            broken.push(Value::String(row_id.to_string()));
        } else if !a_correct && !b_correct {
            both_wrong.push(Value::String(row_id.to_string()));
        }
    }

    let net = fixed.len() as i64 - broken.len() as i64;
    let mut out = Map::new();
    out.insert("fixed".to_string(), Value::Array(fixed));
    out.insert("broken".to_string(), Value::Array(broken));
    out.insert("both_wrong".to_string(), Value::Array(both_wrong));
    out.insert("net".to_string(), Value::from(net));
    Ok(Value::Object(out))
}

pub fn compare_text(comparison: &Value) -> String {
    let mut out = String::new();
    for (key, label) in [
        ("fixed", "Fixed"),
        ("broken", "Broken"),
        ("both_wrong", "Both wrong"),
    ] {
        let ids: Vec<String> = comparison
            .get(key)
            .and_then(Value::as_array)
            .map(|arr| arr.iter().map(py_str).collect())
            .unwrap_or_default();
        let _ = write!(out, "{label}: {}", ids.len());
        if !ids.is_empty() {
            let _ = write!(out, ": {}", ids.join(", "));
        }
        out.push('\n');
    }
    let net = comparison.get("net").and_then(Value::as_i64).unwrap_or(0);
    let _ = writeln!(out, "Net: {net}");
    out
}

pub fn tree_hash(root: &Path) -> String {
    let treejev_dir = if root.join("tooling").join("treejev").exists() {
        root.join("tooling").join("treejev")
    } else {
        root.join("treejev")
    };
    let trees_dir = treejev_dir.join("trees");

    let mut hasher = Sha256::new();
    if trees_dir.is_dir()
        && let Ok(entries) = fs::read_dir(&trees_dir)
    {
        let mut files: Vec<(String, PathBuf)> = entries
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = entry.path();
                if name.ends_with(".json") && path.is_file() {
                    Some((name, path))
                } else {
                    None
                }
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0));

        for (name, path) in files {
            if let Ok(bytes) = fs::read(&path) {
                hasher.update(name.as_bytes());
                hasher.update(&bytes);
            }
        }
    }
    hex_lower(&hasher.finalize())
}

pub fn cache_key(tree_hash: &str, tree_id: &str, state: &Value) -> String {
    let state_json = json_dumps(state, true, None);
    let raw = format!("{tree_hash}\n{tree_id}\n{state_json}");
    hex_lower(&Sha256::digest(raw.as_bytes()))
}

fn error_row(row_id: Value, row_label: Value, msg: String) -> Value {
    let mut out = Map::new();
    out.insert("id".to_string(), row_id);
    out.insert("label".to_string(), row_label);
    out.insert("predicted".to_string(), Value::String("error".to_string()));
    out.insert("confidence".to_string(), Value::Null);
    out.insert("decisionPath".to_string(), Value::Array(Vec::new()));
    out.insert("error".to_string(), Value::String(msg));
    Value::Object(out)
}

fn try_read_cache(cache_file: &Path, row_id: &Value, row_label: &Value) -> Option<Value> {
    if !cache_file.is_file() {
        return None;
    }
    let text = fs::read_to_string(cache_file).ok()?;
    let cached: Value = serde_json::from_str(&text).ok()?;
    let predicted = cached.get("predicted")?.clone();
    let confidence = cached.get("confidence")?.clone();
    let decision_path = cached.get("decisionPath")?.clone();
    let error = cached.get("error")?.clone();
    let effects = cached.get("effects").cloned().unwrap_or(Value::Null);

    let mut out = Map::new();
    out.insert("id".to_string(), row_id.clone());
    out.insert("label".to_string(), row_label.clone());
    out.insert("predicted".to_string(), predicted);
    out.insert("confidence".to_string(), confidence);
    out.insert("decisionPath".to_string(), decision_path);
    out.insert("effects".to_string(), effects);
    out.insert("error".to_string(), error);
    Some(Value::Object(out))
}

fn write_cache_entry(cache_dir: &Path, cache_file: &Path, result: &Value) {
    let mut payload = Map::new();
    payload.insert(
        "predicted".to_string(),
        result.get("predicted").cloned().unwrap_or(Value::Null),
    );
    payload.insert(
        "confidence".to_string(),
        result.get("confidence").cloned().unwrap_or(Value::Null),
    );
    payload.insert(
        "decisionPath".to_string(),
        result
            .get("decisionPath")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    payload.insert(
        "effects".to_string(),
        result.get("effects").cloned().unwrap_or(Value::Null),
    );
    payload.insert(
        "error".to_string(),
        result.get("error").cloned().unwrap_or(Value::Null),
    );

    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let base_name = cache_file
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("cache.json");
    let tmp_path = cache_dir.join(format!(".tmp_{base_name}.{}.{seq}", std::process::id()));
    let json_text = json_dumps(&Value::Object(payload), false, None);
    if fs::write(&tmp_path, json_text).is_ok() {
        if fs::rename(&tmp_path, cache_file).is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
    } else {
        let _ = fs::remove_file(&tmp_path);
    }
}

async fn process_single_row(
    row: &Value,
    tree_id: &str,
    graph_result: &std::result::Result<TreeGraph, String>,
    evaluator: &Evaluator,
    current_tree_hash: &str,
    cache_dir: Option<&Path>,
) -> Value {
    let row_id = row.get("id").cloned().unwrap_or(Value::Null);
    let row_label = row.get("label").cloned().unwrap_or(Value::Null);
    let state_val = row
        .get("state")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));

    let cache_file = cache_dir.map(|dir| {
        let key = cache_key(current_tree_hash, tree_id, &state_val);
        dir.join(format!("{key}.json"))
    });

    if let Some(ref path) = cache_file
        && let Some(cached) = try_read_cache(path, &row_id, &row_label)
    {
        return cached;
    }

    let graph = match graph_result {
        Ok(g) => g,
        Err(msg) => return error_row(row_id, row_label, msg.clone()),
    };

    let mut state_map = State::new();
    if let Some(obj) = state_val.as_object() {
        for (k, v) in obj {
            state_map.insert(k.clone(), v.clone());
        }
    }

    let result = run_tree(graph, tree_id, &state_map, evaluator, DEFAULT_MAX_STEPS).await;
    let j = result.to_json();

    let status_ok = j.get("status").and_then(Value::as_str) == Some("completed");
    let error_null = j.get("error").is_none_or(Value::is_null);
    let final_action = j.get("finalAction").filter(|v| !v.is_null());

    if status_ok
        && error_null
        && let Some(action_val) = final_action
    {
        let predicted = match action_val {
            Value::String(s) => s.clone(),
            other => py_str(other),
        };
        let confidence = j
            .get("confidence")
            .and_then(Value::as_f64)
            .map(json_f64)
            .unwrap_or(Value::Null);
        let decision_path = j
            .get("decisionPath")
            .filter(|v| v.is_array())
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        let effects = j.get("effects").cloned().unwrap_or(Value::Null);

        let mut out = Map::new();
        out.insert("id".to_string(), row_id);
        out.insert("label".to_string(), row_label);
        out.insert("predicted".to_string(), Value::String(predicted.clone()));
        out.insert("confidence".to_string(), confidence);
        out.insert("decisionPath".to_string(), decision_path);
        out.insert("effects".to_string(), effects);
        out.insert("error".to_string(), Value::Null);
        let row_out = Value::Object(out);

        if let (Some(dir), Some(path)) = (cache_dir, cache_file.as_deref())
            && predicted != "error"
        {
            write_cache_entry(dir, path, &row_out);
        }

        return row_out;
    }

    let err_msg = j
        .get("error")
        .filter(|v| !v.is_null())
        .map(|v| match v {
            Value::String(s) => s.clone(),
            other => py_str(other),
        })
        .map(|s| truncate_300(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Execution did not complete".to_string());

    error_row(row_id, row_label, err_msg)
}

pub async fn run_rows(
    rows: &[Value],
    tree_id: &str,
    root: &Path,
    evaluator: &Evaluator,
    workers: usize,
    cache_dir: Option<&Path>,
) -> Vec<Value> {
    if let Some(dir) = cache_dir {
        let _ = fs::create_dir_all(dir);
    }

    let current_tree_hash = tree_hash(root);
    if rows.is_empty() {
        return Vec::new();
    }

    let trees_dir = trees_dir_for(root).unwrap_or_else(|| root.join("tooling/treejev/trees"));
    let graph_result: std::result::Result<TreeGraph, String> = load_tree(&trees_dir, tree_id)
        .map_err(|e| {
            let msg = truncate_300(&format!("{e:#}"));
            if msg.is_empty() {
                "Failed to load tree".to_string()
            } else {
                msg
            }
        });

    let max_workers = workers.max(1);
    stream::iter(rows.iter().map(|row| {
        process_single_row(
            row,
            tree_id,
            &graph_result,
            evaluator,
            &current_tree_hash,
            cache_dir,
        )
    }))
    .buffered(max_workers)
    .collect()
    .await
}

#[derive(Debug, Clone)]
pub struct RunOptions {
    pub dataset: PathBuf,
    pub tree: String,
    pub root: PathBuf,
    pub split: String,
    pub out: PathBuf,
    pub final_run: bool,
    pub allow_retest: bool,
    pub workers: usize,
    pub note: String,
    pub cache: Option<PathBuf>,
    pub mock: bool,
    pub global_config_dir: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub async fn run_eval(options: &RunOptions, now: NaiveDateTime) -> Result<Outcome> {
    if options.split == "test" && !options.final_run {
        return Ok(Outcome {
            code: 2,
            stdout: String::new(),
            stderr: "Error: --final is required for test split\n".to_string(),
        });
    }

    let ledger_path = options.out.join("test-ledger.tsv");
    let mut dataset_sha256 = String::new();
    let mut is_retest = false;
    if options.split == "test" {
        let bytes = fs::read(&options.dataset)
            .with_context(|| format!("Failed to read {}", options.dataset.display()))?;
        dataset_sha256 = hex_lower(&Sha256::digest(&bytes));

        if ledger_path.exists() {
            let ledger_text = fs::read_to_string(&ledger_path)
                .with_context(|| format!("Failed to read {}", ledger_path.display()))?;
            for line in ledger_text.lines() {
                let mut parts = line.trim().split('\t');
                if parts.nth(1) == Some(dataset_sha256.as_str()) {
                    is_retest = true;
                    break;
                }
            }
        }

        if is_retest && !options.allow_retest {
            return Ok(Outcome {
                code: 3,
                stdout: String::new(),
                stderr: "Error: dataset already tested. Pass --allow-retest to re-run.\n"
                    .to_string(),
            });
        }
    }

    let rows: Vec<Value> = read_jsonl(&options.dataset)?
        .into_iter()
        .filter(|item| item.get("split").and_then(Value::as_str) == Some(options.split.as_str()))
        .collect();

    let evaluator = if options.mock {
        Evaluator::Mock
    } else {
        match super::live::LiveJev::from_config(&options.root, &options.global_config_dir) {
            Some(live) => Evaluator::Live(live),
            None => Evaluator::Mock,
        }
    };

    let results = run_rows(
        &rows,
        &options.tree,
        &options.root,
        &evaluator,
        options.workers,
        options.cache.as_deref(),
    )
    .await;
    let s = score(&results);

    let date_str = now.format("%Y-%m-%d %H:%M:%S").to_string();
    let time_prefix = now.format("%Y%m%d-%H%M%S").to_string();
    let base_folder_name = format!("{time_prefix}-{}", options.split);
    let runs_dir = options.out.join("runs");
    fs::create_dir_all(&runs_dir)?;

    let mut folder_name = base_folder_name.clone();
    if runs_dir.join(&folder_name).exists() {
        let mut i = 2usize;
        while runs_dir.join(format!("{base_folder_name}-{i}")).exists() {
            i += 1;
        }
        folder_name = format!("{base_folder_name}-{i}");
    }
    let run_folder = runs_dir.join(&folder_name);
    fs::create_dir_all(&run_folder)?;

    let mut results_text = String::new();
    for r in &results {
        results_text.push_str(&json_dumps(r, false, None));
        results_text.push('\n');
    }
    fs::write(run_folder.join("results.jsonl"), results_text)?;

    fs::write(
        run_folder.join("score.json"),
        json_dumps(&s, false, Some(2)),
    )?;

    let report_text = render_markdown(
        &s,
        &format!("{} {} run", options.tree, options.split),
        options.split == "dev",
    );
    fs::write(run_folder.join("report.md"), &report_text)?;

    let clean_note = options.note.replace(['\t', '\r', '\n'], " ");
    let th = tree_hash(&options.root);
    let n = s.get("n").and_then(Value::as_u64).unwrap_or(0);
    let correct = s.get("correct").and_then(Value::as_u64).unwrap_or(0);
    let accuracy = s.get("accuracy").and_then(Value::as_f64).unwrap_or(0.0);

    let runs_tsv = options.out.join("runs.tsv");
    let is_new = match fs::metadata(&runs_tsv) {
        Ok(meta) => meta.len() == 0,
        Err(_) => true,
    };
    let mut runs_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&runs_tsv)?;
    if is_new {
        runs_file.write_all(b"date\tsplit\ttree_hash\tn\tcorrect\taccuracy\tnote\trun_dir\n")?;
    }
    let runs_line = format!(
        "{date_str}\t{}\t{th}\t{n}\t{correct}\t{}\t{clean_note}\t{}\n",
        options.split,
        format_fixed(accuracy, 4),
        run_folder.display(),
    );
    runs_file.write_all(runs_line.as_bytes())?;

    if options.split == "test" {
        let status = if is_retest { "retest" } else { "first" };
        let mut ledger_file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&ledger_path)?;
        let ledger_line =
            format!("{date_str}\t{dataset_sha256}\t{th}\t{correct}\t{n}\t{clean_note}\t{status}\n");
        ledger_file.write_all(ledger_line.as_bytes())?;
    }

    Ok(Outcome {
        code: 0,
        stdout: report_text,
        stderr: String::new(),
    })
}
