//! Rates, Wilson intervals, subject summaries, confidence floors and alignment states, as CodeBox's
//! `treeval/ledger_stats.py` reads them from the ledger's rows.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::{Map, Value, json};

use crate::trees::py::{format_fixed, format_percent};

use super::store::{FAILURE_KINDS, LedgerSettings, REALIGNED_ROLES, Row, SEVERE, labels_of, py_truthy, rate_kind, rate_word, role, when};

fn text<'a>(row: &'a Row, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

fn number(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn validity(row: &Row) -> Option<bool> {
    if text(row, "kind") == "decision" {
        return Some(row.get("label") == row.get("predicted"));
    }
    let label = text(row, "label");
    labels_of(text(row, "kind")).iter().find(|(name, _)| *name == label).and_then(|(_, valid)| *valid)
}

pub fn wilson(k: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let z = 1.96_f64;
    let n = n as f64;
    let p = k as f64 / n;
    let denominator = 1.0 + z * z / n;
    let centre = (p + z * z / (2.0 * n)) / denominator;
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt() / denominator;
    ((centre - half).max(0.0), (centre + half).min(1.0))
}

pub fn tally(rows: &[&Row]) -> (usize, usize) {
    let judged: Vec<bool> = rows.iter().filter_map(|row| validity(row)).collect();
    (judged.iter().filter(|valid| **valid).count(), judged.len())
}

pub fn rate_text(k: usize, n: usize) -> String {
    if n == 0 {
        return "0 of 0".to_string();
    }
    let (low, high) = wilson(k, n);
    format!("{k} of {n} [{}-{}]", format_percent(low, 0), format_percent(high, 0))
}

pub fn rate_rows<'a>(rows: &'a [Row], subject: &str) -> Vec<&'a Row> {
    let Some(kind) = rate_kind(role(subject)) else { return Vec::new() };
    rows.iter()
        .filter(|row| text(row, "subject") == subject && text(row, "kind") == kind && text(row, "source") != "replay")
        .collect()
}

pub fn failures(rows: &[Row]) -> Vec<&Row> {
    rows.iter()
        .filter(|row| {
            REALIGNED_ROLES.contains(&role(text(row, "subject")))
                && FAILURE_KINDS.contains(&text(row, "kind"))
                && validity(row) == Some(false)
        })
        .collect()
}

pub fn alignments(rows: &[Row]) -> Vec<&Row> {
    rows.iter().filter(|row| text(row, "kind") == "alignment").collect()
}

fn id_list(row: &Row, key: &str) -> Vec<String> {
    row.get(key).and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

pub fn unaligned(rows: &[Row]) -> Vec<&Row> {
    let reverted: HashSet<&str> = rows
        .iter()
        .filter(|row| text(row, "kind") == "align-event" && text(row, "label") == "reverted")
        .map(|row| text(row, "alignment"))
        .collect();
    let covered: HashSet<String> = alignments(rows)
        .into_iter()
        .filter(|alignment| !reverted.contains(text(alignment, "id")))
        .flat_map(|alignment| id_list(alignment, "failures"))
        .collect();
    failures(rows).into_iter().filter(|row| !covered.contains(text(row, "id"))).collect()
}

pub fn recall(rows: &[Row], subject: &str, severities: Option<&[&str]>) -> (usize, usize) {
    let counted = |row: &Row| severities.is_none_or(|wanted| wanted.contains(&text(row, "severity")));
    let found = rows
        .iter()
        .filter(|row| text(row, "subject") == subject && text(row, "kind") == "claim" && validity(row) == Some(true) && counted(row))
        .count();
    let missed = rows.iter().filter(|row| text(row, "subject") == subject && text(row, "kind") == "miss" && counted(row)).count();
    (found, found + missed)
}

fn k_n(value: &Value) -> (f64, f64) {
    (number(value.get("k")).unwrap_or(0.0), number(value.get("n")).unwrap_or(0.0))
}

pub fn alignment_status(alignment: &Row, rows: &[Row], values: &LedgerSettings) -> Value {
    let subject = text(alignment, "subject");
    let id = text(alignment, "id");
    let ids: HashSet<&str> = rows.iter().map(|row| text(row, "id")).collect();
    let targeted: HashSet<String> = id_list(alignment, "failures").into_iter().filter(|failure| ids.contains(failure.as_str())).collect();
    let replays: Vec<&Row> = rows.iter().filter(|row| text(row, "kind") == "replay" && text(row, "alignment") == id).collect();
    let events: Vec<&Row> = rows.iter().filter(|row| text(row, "kind") == "align-event" && text(row, "alignment") == id).collect();
    let opened = when(alignment);
    let recurred = failures(rows)
        .into_iter()
        .filter(|row| {
            text(row, "subject") == subject
                && row.get("cause") == alignment.get("cause")
                && !targeted.contains(text(row, "id"))
                && when(row) > opened
        })
        .count();
    let fixed_units: HashSet<String> =
        replays.iter().filter(|row| text(row, "label") == "fixed").map(|row| text(row, "unit").to_string()).collect();
    let fixed = fixed_units.intersection(&targeted).count();
    let broke = replays.iter().filter(|row| validity(row) == Some(false)).count();
    let baseline = alignment.get("baseline").cloned().unwrap_or_else(|| json!({"k": 0, "n": 0}));

    let mut status = Map::new();
    status.insert("id".to_string(), json!(id));
    status.insert("subject".to_string(), json!(subject));
    status.insert("cause".to_string(), alignment.get("cause").cloned().unwrap_or_else(|| json!("")));
    status.insert("opened".to_string(), alignment.get("date").cloned().unwrap_or(Value::Null));
    status.insert("change".to_string(), alignment.get("change").cloned().unwrap_or_else(|| json!("")));
    status.insert("targeted".to_string(), json!(targeted.len()));
    status.insert("fixed".to_string(), json!(fixed));
    status.insert("broke".to_string(), json!(broke));
    status.insert("recurred".to_string(), json!(recurred));
    status.insert("baseline".to_string(), baseline.clone());
    status.insert("online".to_string(), json!({"k": 0, "n": 0}));

    let state = if text(alignment, "label") == "waived" {
        "waived"
    } else if events.iter().any(|row| text(row, "label") == "reverted") {
        "reverted"
    } else if replays.is_empty() {
        "open"
    } else if broke > 0 {
        "replay-failed"
    } else if fixed < targeted.len() {
        "replaying"
    } else {
        let replayed = replays.iter().map(|row| when(row)).max().expect("replays is not empty");
        let after: Vec<&Row> = rate_rows(rows, subject).into_iter().filter(|row| when(row) > replayed).collect();
        let (k, n) = tally(&after);
        status.insert("online".to_string(), json!({"k": k, "n": n}));
        let (base_k, base_n) = k_n(&baseline);
        if n < values.min_n {
            "replayed"
        } else {
            let (low, high) = wilson(k, n);
            if base_n == 0.0 {
                "measured"
            } else if low > base_k / base_n {
                "improved"
            } else if high < base_k / base_n {
                "regressed"
            } else {
                "unchanged"
            }
        }
    };
    status.insert("state".to_string(), json!(state));
    Value::Object(status)
}

fn label_counts(rows: &[&Row], kind: &str) -> Value {
    let mut counts = Map::new();
    for (label, _) in labels_of(kind) {
        counts.insert(label.to_string(), json!(rows.iter().filter(|row| text(row, "label") == *label).count()));
    }
    Value::Object(counts)
}

pub fn subject_summary(rows: &[Row], subject: &str) -> Value {
    let kind = rate_kind(role(subject));
    let mut summary = Map::new();
    summary.insert("subject".to_string(), json!(subject));
    if let Some(kind) = kind {
        let (k, n) = tally(&rate_rows(rows, subject));
        summary.insert("rate".to_string(), json!([k, n]));
        summary.insert("word".to_string(), json!(rate_word(kind)));
    }
    let of_subject: Vec<&Row> = rows.iter().filter(|row| text(row, "subject") == subject).collect();
    if kind == Some("claim") {
        let rated = rate_rows(rows, subject);
        summary.insert("exact".to_string(), json!(rated.iter().filter(|row| matches!(text(row, "label"), "confirmed" | "stale")).count()));
        summary.insert("misses".to_string(), json!(of_subject.iter().filter(|row| text(row, "kind") == "miss").count()));
        let (found, total) = recall(rows, subject, None);
        summary.insert("recall".to_string(), json!([found, total]));
        let (found, total) = recall(rows, subject, Some(&SEVERE));
        summary.insert("severeRecall".to_string(), json!([found, total]));
        let unverified = of_subject.iter().filter(|row| text(row, "kind") == "claim" && validity(row).is_none()).count();
        summary.insert("unverified".to_string(), json!(unverified));
        let valid = tally(&rated).0;
        let cost: f64 = of_subject.iter().map(|row| row.get("cost").filter(|c| py_truthy(c)).and_then(|c| number(Some(c))).unwrap_or(0.0)).sum();
        if valid > 0 && cost != 0.0 {
            summary.insert("costPerValid".to_string(), json!(cost / valid as f64));
        }
    }
    for (kind, key) in [("outcome", "outcomes"), ("report", "reports"), ("conclusion", "conclusions")] {
        let found: Vec<&Row> = of_subject.iter().copied().filter(|row| text(row, "kind") == kind).collect();
        if !found.is_empty() {
            summary.insert(key.to_string(), label_counts(&found, kind));
        }
    }
    Value::Object(summary)
}

fn counts_text(counts: &Value) -> String {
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

fn pair(value: &Value) -> (usize, usize) {
    (value.get(0).and_then(Value::as_u64).unwrap_or(0) as usize, value.get(1).and_then(Value::as_u64).unwrap_or(0) as usize)
}

pub fn summary_line(summary: &Value) -> String {
    let subject = summary.get("subject").and_then(Value::as_str).unwrap_or("");
    let mut parts: Vec<String> = Vec::new();
    match summary.get("rate") {
        Some(rate) => {
            let (k, n) = pair(rate);
            parts.push(format!("{subject} {} {}", rate_text(k, n), summary.get("word").and_then(Value::as_str).unwrap_or("")));
        }
        None => parts.push(subject.to_string()),
    }
    if let Some(exact) = summary.get("exact") {
        parts.push(format!("{exact} exact"));
    }
    let misses = summary.get("misses").and_then(Value::as_u64).unwrap_or(0);
    if let Some(severe) = summary.get("severeRecall") {
        let (found, total) = pair(severe);
        if misses > 0 && total > 0 {
            parts.push(format!("P0/P1 recall {found} of {total}"));
        }
    }
    if let Some(outcomes) = summary.get("outcomes").filter(|o| o.as_object().is_some_and(|f| !f.is_empty())) {
        parts.push(counts_text(outcomes));
    }
    if let Some(conclusions) = summary.get("conclusions").filter(|c| c.as_object().is_some_and(|f| !f.is_empty())) {
        parts.push(format!("conclusions {}", counts_text(conclusions)));
    }
    parts.join(", ")
}

pub fn subjects(rows: &[Row]) -> Vec<String> {
    let set: BTreeSet<String> = rows
        .iter()
        .filter(|row| !matches!(text(row, "kind"), "alignment" | "align-event" | "replay"))
        .map(|row| text(row, "subject").to_string())
        .collect();
    set.into_iter().collect()
}

pub fn overlap(rows: &[Row], question: Option<&str>) -> Vec<String> {
    let mut by_question: BTreeMap<String, BTreeMap<String, BTreeSet<String>>> = BTreeMap::new();
    for row in rows {
        let asked = text(row, "question");
        let finding = text(row, "finding");
        if text(row, "kind") == "claim" && validity(row) == Some(true) && !asked.is_empty() && !finding.is_empty() && question.is_none_or(|q| q == asked) {
            by_question.entry(asked.to_string()).or_default().entry(text(row, "subject").to_string()).or_default().insert(finding.to_string());
        }
    }
    let mut lines = Vec::new();
    for (name, finders) in &by_question {
        if finders.len() < 2 {
            continue;
        }
        let everything: BTreeSet<&String> = finders.values().flatten().collect();
        for (subject, found) in finders {
            let others: BTreeSet<&String> = finders.iter().filter(|(key, _)| *key != subject).flat_map(|(_, other)| other).collect();
            let unique = found.iter().filter(|finding| !others.contains(finding)).count();
            lines.push(format!(
                "{name}: {subject} found {} of {} valid findings, {unique} that no other finder did",
                found.len(),
                everything.len()
            ));
        }
    }
    lines
}

pub fn floors(rows: &[Row], subject: &str, values: &LedgerSettings) -> Vec<String> {
    let decisions: Vec<&Row> = rows
        .iter()
        .filter(|row| text(row, "subject") == subject && text(row, "kind") == "decision" && row.get("confidence").is_some_and(|c| !c.is_null()))
        .collect();
    let confidence = |row: &Row| number(row.get("confidence")).unwrap_or(0.0);
    let mut lines = Vec::new();
    let predicted: BTreeSet<&str> = decisions.iter().map(|row| text(row, "predicted")).collect();
    for action in predicted {
        let chosen: Vec<&Row> = decisions.iter().copied().filter(|row| text(row, "predicted") == action).collect();
        let mut levels: Vec<f64> = chosen.iter().map(|row| confidence(row)).collect();
        levels.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        levels.dedup();
        let mut found: Vec<(&str, String)> = Vec::new();
        for floor in levels {
            let above: Vec<&Row> = chosen.iter().copied().filter(|row| confidence(row) >= floor).collect();
            let (k, n) = tally(&above);
            for (name, bar) in [("directive", values.directive_precision), ("block", values.block_precision)] {
                if !found.iter().any(|(key, _)| *key == name) && n >= values.min_n && n > 0 && k as f64 / n as f64 >= bar {
                    found.push((name, format!("{} ({})", format_fixed(floor, 2), rate_text(k, n))));
                }
            }
        }
        let (k, n) = tally(&chosen);
        if n < values.min_n {
            lines.push(format!("{subject} -> {action}: {n} labelled of the {} a floor needs ({} right)", values.min_n, rate_text(k, n)));
            continue;
        }
        let pick = |name: &str| found.iter().find(|(key, _)| *key == name).map(|(_, text)| text.clone()).unwrap_or_else(|| "not reached".to_string());
        lines.push(format!(
            "{subject} -> {action}: {} right; directive floor {}; block floor {}",
            rate_text(k, n),
            pick("directive"),
            pick("block")
        ));
    }
    if decisions.is_empty() {
        lines.push(format!("{subject}: no labelled decisions with a confidence"));
    }
    lines
}

pub fn failure_line(row: &Row) -> String {
    let detail: Vec<&str> = ["severity", "cause", "unit"].iter().map(|key| text(row, key)).filter(|part| !part.is_empty()).collect();
    format!("{} {} {} {} {}", text(row, "id"), text(row, "subject"), text(row, "kind"), text(row, "label"), detail.join(" ")).trim().to_string()
}

pub fn status_line(status: &Value, values: &LedgerSettings) -> String {
    let get = |key: &str| status.get(key).and_then(Value::as_str).unwrap_or("");
    let count = |key: &str| status.get(key).and_then(Value::as_u64).unwrap_or(0);
    let cause = if get("cause").is_empty() { "no cause" } else { get("cause") };
    let state = get("state");
    let mut line = format!("{} {} ({cause}): {state}", get("id"), get("subject"));
    if matches!(state, "open" | "replaying" | "replay-failed" | "replayed" | "measured" | "improved" | "unchanged" | "regressed") {
        line.push_str(&format!("; replay fixed {} of {}", count("fixed"), count("targeted")));
        if count("broke") > 0 {
            line.push_str(&format!(", {} broke", count("broke")));
        }
    }
    let online = status.get("online").cloned().unwrap_or(Value::Null);
    let (online_k, online_n) = k_n(&online);
    if online_n > 0.0 || state == "replayed" {
        let (base_k, base_n) = k_n(&status.get("baseline").cloned().unwrap_or(Value::Null));
        line.push_str(&format!(
            "; online {} of {} needed vs baseline {}",
            rate_text(online_k as usize, online_n as usize),
            values.min_n,
            rate_text(base_k as usize, base_n as usize)
        ));
    }
    if count("recurred") > 0 {
        line.push_str(&format!("; recurred {}", count("recurred")));
    }
    line
}
