//! Parity with TreeJev: every case in `fixtures/private/tree_parity/cases.jsonl` is TreeJev's own output for
//! one of SequenceTree's 33 trees, recorded on 2026-12-07 with `treejev run <tree> --mock --json`
//! (single runs) or `--units` (unit runs) from the SequenceTree root. The port must give the same
//! result on the same tree files and state.

use std::path::PathBuf;

use codebox_runtime::trees::{Evaluator, State, load_tree, run_tree, run_tree_over_units};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Case {
    tree: String,
    kind: String,
    state: State,
    #[serde(default)]
    units: Vec<Value>,
    #[serde(default)]
    header: String,
    expected: Value,
}

mod common;

fn fixtures() -> Option<PathBuf> {
    common::private_fixtures("tree_parity")
}

fn cases(fixtures: &std::path::Path, kind: &str) -> Vec<Case> {
    std::fs::read_to_string(fixtures.join("cases.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Case>(line).unwrap())
        .filter(|case| case.kind == kind)
        .collect()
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

#[tokio::test]
async fn single_runs_match_treejev() {
    let Some(fixtures) = fixtures() else { return };
    let all = cases(&fixtures, "single");
    assert_eq!(all.len(), 175);
    let mut mismatches = Vec::new();
    for (index, case) in all.iter().enumerate() {
        let graph = load_tree(&fixtures.join("trees"), &case.tree).unwrap();
        let result = run_tree(&graph, &case.tree, &case.state, &Evaluator::Mock, 50).await;
        let got = result.to_json();
        if !same(&got, &case.expected) {
            mismatches.push(format!(
                "case {index} ({}):\n  got      {got}\n  expected {}",
                case.tree, case.expected
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} differ:\n{}",
        mismatches.len(),
        all.len(),
        mismatches
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[tokio::test]
async fn unit_runs_match_treejev() {
    let Some(fixtures) = fixtures() else { return };
    let all = cases(&fixtures, "units");
    assert_eq!(all.len(), 19);
    let mut mismatches = Vec::new();
    for (index, case) in all.iter().enumerate() {
        let graph = load_tree(&fixtures.join("trees"), &case.tree).unwrap();
        let report = run_tree_over_units(
            &graph,
            &case.tree,
            &case.units,
            &case.state,
            &Evaluator::Mock,
            50,
            8,
        )
        .await
        .unwrap();
        if report.header() != case.header || !same(&report.to_json(), &case.expected) {
            mismatches.push(format!(
                "case {index} ({}):\n  got      {}\n           {}\n  expected {}\n           {}",
                case.tree,
                report.header(),
                report.to_json(),
                case.header,
                case.expected
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "{} of {} differ:\n{}",
        mismatches.len(),
        all.len(),
        mismatches
            .iter()
            .take(3)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[tokio::test]
async fn a_tree_without_a_unit_spec_cannot_run_over_units() {
    let Some(fixtures) = fixtures() else { return };
    let graph = load_tree(&fixtures.join("trees"), "rules_need").unwrap();
    let err = run_tree_over_units(
        &graph,
        "rules_need",
        &[],
        &State::new(),
        &Evaluator::Mock,
        50,
        8,
    )
    .await
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "Tree \"rules_need\" declares no unit spec; set its unit kind and fields before running it over units"
    );
}

#[tokio::test]
async fn a_walk_that_never_ends_stops_at_the_step_limit() {
    let graph: codebox_runtime::trees::TreeGraph = serde_json::from_str(
        r#"{"rootId":"q","nodes":{"q":{"id":"q","label":"loop","position":{"x":0,"y":0},"config":{"kind":"noul","statement":"s","threshold":0.0,"trueChildId":"q","falseChildId":"q"}}},"edges":{},"globalState":{}}"#,
    )
    .unwrap();
    let result = run_tree(&graph, "loop", &State::new(), &Evaluator::Mock, 5).await;
    assert_eq!(result.to_json()["status"], "max_steps_exceeded");
    assert_eq!(result.history.len(), 5);
    assert_eq!(
        result.report(),
        "[TreeJev: loop | Final Action: No terminal action reached]"
    );
}

#[tokio::test]
async fn reports_read_like_treejevs() {
    let Some(fixtures) = fixtures() else { return };
    let graph = load_tree(&fixtures.join("trees"), "rules_need").unwrap();
    let state: State =
        serde_json::from_str(r#"{"prompt":"rename x","previousMessage":""}"#).unwrap();
    let result = run_tree(&graph, "rules_need", &state, &Evaluator::Mock, 50).await;
    assert_eq!(
        result.report(),
        "[TreeJev: rules_need | Final Action: rulesNotNeeded]\nDirective: The work produces and judges no code for the project."
    );
}

#[test]
fn file_fields_are_replaced_by_the_files_text() {
    let path =
        std::env::temp_dir().join(format!("codebox-tree-file-field-{}.md", std::process::id()));
    std::fs::write(&path, "draft text").unwrap();
    let state: State = serde_json::from_value(serde_json::json!({
        "draft": {"file": path.to_str().unwrap()},
        "missing": {"file": "/no/such/file.md"},
        "plain": "kept",
        "object": {"other": 1}
    }))
    .unwrap();
    let (read, unreadable) = codebox_runtime::trees::read_file_fields(&state);
    assert_eq!(read["draft"], "draft text");
    assert_eq!(read["plain"], "kept");
    assert_eq!(read["object"], serde_json::json!({"other": 1}));
    assert_eq!(
        unreadable,
        vec!["- missing: no readable file at /no/such/file.md".to_string()]
    );
}

#[tokio::test]
async fn an_empty_directive_falls_back_to_the_interpolated_description() {
    let graph: codebox_runtime::trees::TreeGraph = serde_json::from_str(
        r#"{"rootId":"a","nodes":{"a":{"id":"a","label":"end","position":{"x":0,"y":0},"config":{"kind":"action","description":"Hi {{name}}","directive":""}}},"edges":{},"globalState":{}}"#,
    )
    .unwrap();
    let state: State = serde_json::from_str(r#"{"name":"Ada"}"#).unwrap();
    let result = run_tree(&graph, "t", &state, &Evaluator::Mock, 50).await;
    assert_eq!(result.to_json()["directive"], "Hi Ada");
}
