//! Parity with CodeBox's `tree-eval` (`treeval/cli.py`, `runner.py`, `score.py`). Every expected value
//! was written by Python itself on 2026-12-07: `fixtures/tree_eval/expected.json` holds synthetic cases
//! (Python's random, formats and `json.dumps`, a split, a score, a comparison) and
//! `fixtures/private/tree_eval/` holds `tree-eval split` on a real labelled study and `tree-eval run`
//! over three trees' probe sets in a mock-mode project.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use codebox_runtime::trees::Evaluator;
use codebox_runtime::trees::eval::{
    RunOptions, cache_key, compare, compare_text, read_jsonl, render_markdown, run_eval, run_rows,
    score, split_rows, tree_hash,
};
use codebox_runtime::trees::py::{
    PyRandom, float_repr, format_fixed, format_percent, json_dumps, round_half_even,
};
use serde_json::{Value, json};

mod common;

fn public_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tree_eval")
}

fn expected() -> Value {
    serde_json::from_str(&fs::read_to_string(public_dir().join("expected.json")).unwrap()).unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codebox-tree-eval-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn as_rows(value: &Value) -> Vec<Value> {
    value.as_array().unwrap().clone()
}

#[test]
fn shuffles_match_pythons_random_seeded_with_a_string() {
    let fx = expected();
    for case in fx["random"].as_array().unwrap() {
        let n = case["n"].as_u64().unwrap() as usize;
        let mut items: Vec<String> = (0..n).map(|i| format!("id{i:03}")).collect();
        PyRandom::from_str_seed(case["seed"].as_str().unwrap()).shuffle(&mut items);
        let want: Vec<String> = serde_json::from_value(case["shuffled"].clone()).unwrap();
        assert_eq!(items, want, "seed {} n {n}", case["seed"]);
    }
    for case in fx["getrandbits"].as_array().unwrap() {
        let mut random = PyRandom::from_str_seed(case["seed"].as_str().unwrap());
        let k = case["k"].as_u64().unwrap() as u32;
        let got: Vec<u64> = (0..6).map(|_| random.getrandbits(k)).collect();
        let want: Vec<u64> = serde_json::from_value(case["values"].clone()).unwrap();
        assert_eq!(got, want, "seed {} k {k}", case["seed"]);
    }
}

#[test]
fn numbers_print_and_round_as_python_does() {
    let fx = expected();
    for pair in fx["fixed4"].as_array().unwrap() {
        assert_eq!(
            format_fixed(pair[0].as_f64().unwrap(), 4),
            pair[1].as_str().unwrap(),
            "{pair}"
        );
    }
    for pair in fx["percent1"].as_array().unwrap() {
        assert_eq!(
            format_percent(pair[0].as_f64().unwrap(), 1),
            pair[1].as_str().unwrap(),
            "{pair}"
        );
    }
    for pair in fx["round"].as_array().unwrap() {
        assert_eq!(
            round_half_even(pair[0].as_f64().unwrap()),
            pair[1].as_i64().unwrap(),
            "{pair}"
        );
    }
    assert_eq!(float_repr(1e-7), "1e-07");
    assert_eq!(float_repr(1e16), "1e+16");
    assert_eq!(float_repr(1.5e16), "1.5e+16");
    assert_eq!(float_repr(0.0001), "0.0001");
    assert_eq!(float_repr(0.00001), "1e-05");
    assert_eq!(float_repr(3.0), "3.0");
    assert_eq!(float_repr(-0.0), "-0.0");
    assert_eq!(float_repr(123456789012345.0), "123456789012345.0");
    assert_eq!(float_repr(0.1 + 0.2), "0.30000000000000004");
}

#[test]
fn json_text_matches_pythons_json_dumps() {
    let fx = expected();
    for case in fx["dumps"].as_array().unwrap() {
        assert_eq!(
            json_dumps(&case["value"], false, None),
            case["plain"].as_str().unwrap()
        );
        assert_eq!(
            json_dumps(&case["value"], true, None),
            case["sorted"].as_str().unwrap()
        );
    }
}

fn split_text(dataset: &Path, seed: i64, fraction: f64) -> String {
    let rows = read_jsonl(dataset).unwrap();
    split_rows(&rows, seed, fraction)
        .iter()
        .map(|row| json_dumps(row, false, None) + "\n")
        .collect()
}

#[test]
fn a_split_is_the_one_tree_eval_writes() {
    let fx = expected();
    for case in fx["split"].as_array().unwrap() {
        let dir = public_dir().join("split");
        let got = split_text(
            &dir.join(case["dataset"].as_str().unwrap()),
            case["seed"].as_i64().unwrap(),
            case["fraction"].as_f64().unwrap(),
        );
        let want = fs::read_to_string(dir.join(case["expected"].as_str().unwrap())).unwrap();
        assert_eq!(got, want, "{case}");
    }
}

#[test]
fn a_real_studys_split_is_reproduced() {
    let Some(private) = common::private_fixtures("tree_eval") else {
        return;
    };
    let fx: Value =
        serde_json::from_str(&fs::read_to_string(private.join("expected.json")).unwrap()).unwrap();
    for case in fx["split"].as_array().unwrap() {
        let dir = private.join("split");
        let got = split_text(
            &dir.join(case["dataset"].as_str().unwrap()),
            case["seed"].as_i64().unwrap(),
            case["fraction"].as_f64().unwrap(),
        );
        let want = fs::read_to_string(dir.join(case["expected"].as_str().unwrap())).unwrap();
        assert_eq!(got, want, "{case}");
    }
}

#[test]
fn scores_and_reports_match_tree_evals() {
    let fx = expected();
    for case in fx["score"].as_array().unwrap() {
        let scored = score(&as_rows(&case["results"]));
        assert_eq!(
            json_dumps(&scored, false, Some(2)),
            case["score_json"].as_str().unwrap(),
            "{}",
            case["name"]
        );
        assert_eq!(
            render_markdown(&scored, "rules_need dev run", true),
            case["dev"].as_str().unwrap()
        );
        assert_eq!(
            render_markdown(&scored, "rules_need test run", false),
            case["test"].as_str().unwrap()
        );
    }
}

#[test]
fn a_comparison_lists_fixed_broken_and_both_wrong() {
    let fx = expected();
    let a = as_rows(&fx["compare"]["a"]);
    let b = as_rows(&fx["compare"]["b"]);
    let comparison = compare(&a, &b).unwrap();
    assert_eq!(comparison, fx["compare"]["result"]);
    assert_eq!(
        compare_text(&comparison),
        fx["compare"]["stdout"].as_str().unwrap()
    );
    let err = compare(&a, &b[1..]).unwrap_err();
    assert_eq!(
        err.to_string(),
        "Results lists must hold the same set of ids"
    );
}

fn mock_root(name: &str, trees: &Path) -> PathBuf {
    let root = scratch(name);
    let dest = root.join("tooling/treejev/trees");
    fs::create_dir_all(&dest).unwrap();
    for entry in fs::read_dir(trees).unwrap() {
        let path = entry.unwrap().path();
        fs::copy(&path, dest.join(path.file_name().unwrap())).unwrap();
    }
    fs::write(root.join(".treejev.json"), r#"{"evaluationMode": "mock"}"#).unwrap();
    root
}

#[test]
fn the_tree_hash_covers_every_tree_file() {
    let Some(private) = common::private_fixtures("tree_eval") else {
        return;
    };
    let fx: Value =
        serde_json::from_str(&fs::read_to_string(private.join("expected.json")).unwrap()).unwrap();
    let trees = common::private_fixtures("tree_parity/trees").unwrap();
    let root = mock_root("hash", &trees);
    assert_eq!(tree_hash(&root), fx["tree_hash"].as_str().unwrap());
    fs::write(root.join("tooling/treejev/trees/notes.txt"), "ignored").unwrap();
    assert_eq!(tree_hash(&root), fx["tree_hash"].as_str().unwrap());
    let plain = scratch("hash-plain");
    fs::create_dir_all(plain.join("treejev/trees")).unwrap();
    fs::write(plain.join("treejev/trees/a.json"), "{}").unwrap();
    assert_eq!(
        tree_hash(&plain),
        "67de32f1e66b5683d1881cb396b840a4f793ad7eae7dbc281f9503e907b299ef"
    );
    assert_eq!(
        tree_hash(&scratch("hash-none")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn a_cache_key_hashes_the_tree_hash_the_tree_and_the_sorted_state() {
    let state = json!({"prompt": "é", "previousMessage": "", "n": 1.0});
    let raw = format!("h\nt\n{}", json_dumps(&state, true, None));
    assert_eq!(
        raw,
        "h\nt\n{\"n\": 1.0, \"previousMessage\": \"\", \"prompt\": \"\\u00e9\"}"
    );
    let key = cache_key("h", "t", &state);
    assert_eq!(key.len(), 64);
    assert_eq!(
        key,
        cache_key(
            "h",
            "t",
            &json!({"n": 1.0, "prompt": "é", "previousMessage": ""})
        )
    );
    assert_ne!(key, cache_key("h2", "t", &state));
}

fn at(second: u32) -> NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2026, 12, 7)
        .unwrap()
        .and_hms_opt(13, 40, second)
        .unwrap()
}

#[tokio::test]
async fn runs_write_what_tree_eval_writes() {
    let Some(private) = common::private_fixtures("tree_eval") else {
        return;
    };
    let fx: Value =
        serde_json::from_str(&fs::read_to_string(private.join("expected.json")).unwrap()).unwrap();
    let trees = common::private_fixtures("tree_parity/trees").unwrap();
    for case in fx["run"].as_array().unwrap() {
        let tree = case["tree"].as_str().unwrap();
        let root = mock_root(&format!("run-{tree}"), &trees);
        let out = scratch(&format!("out-{tree}"));
        let cache = scratch(&format!("cache-{tree}"));
        let dataset = private.join("run").join(case["dataset"].as_str().unwrap());
        let mut stamps = Vec::new();
        for (index, call) in case["calls"].as_array().unwrap().iter().enumerate() {
            let flags: Vec<String> = serde_json::from_value(call["flags"].clone()).unwrap();
            let options = RunOptions {
                dataset: dataset.clone(),
                tree: tree.to_string(),
                root: root.clone(),
                split: call["split"].as_str().unwrap().to_string(),
                out: out.clone(),
                final_run: flags.iter().any(|f| f == "--final"),
                allow_retest: flags.iter().any(|f| f == "--allow-retest"),
                workers: 8,
                note: "fixture\tnote".to_string(),
                cache: Some(cache.clone()),
                mock: false,
                global_config_dir: scratch("no-global"),
            };
            let now = at(index as u32);
            let outcome = run_eval(&options, now).await.unwrap();
            assert_eq!(
                outcome.code as i64,
                call["code"].as_i64().unwrap(),
                "{tree} call {index}"
            );
            assert_eq!(
                outcome.stdout,
                call["stdout"].as_str().unwrap(),
                "{tree} call {index}"
            );
            assert_eq!(
                outcome.stderr,
                call["stderr"].as_str().unwrap(),
                "{tree} call {index}"
            );
            if outcome.code == 0 {
                stamps.push((now, options.split.clone()));
            }
        }
        let mut folders: Vec<String> = fs::read_dir(out.join("runs"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        folders.sort();
        let want_folders: Vec<String> = stamps
            .iter()
            .map(|(now, split)| format!("{}-{split}", now.format("%Y%m%d-%H%M%S")))
            .collect();
        assert_eq!(folders, want_folders);
        for (folder, files) in folders.iter().zip(case["runs"].as_array().unwrap()) {
            for name in ["results.jsonl", "score.json", "report.md"] {
                let got = fs::read_to_string(out.join("runs").join(folder).join(name)).unwrap();
                assert_eq!(got, files[name].as_str().unwrap(), "{tree} {folder} {name}");
            }
        }
        let runs_tsv = fs::read_to_string(out.join("runs.tsv")).unwrap();
        let rows: Vec<Vec<&str>> = runs_tsv.lines().map(|l| l.split('\t').collect()).collect();
        let want_rows = case["runs_tsv"].as_array().unwrap();
        assert_eq!(rows.len(), want_rows.len());
        assert_eq!(
            rows[0],
            [
                "date",
                "split",
                "tree_hash",
                "n",
                "correct",
                "accuracy",
                "note",
                "run_dir"
            ]
        );
        for ((row, want), (now, _)) in rows[1..].iter().zip(&want_rows[1..]).zip(&stamps) {
            assert_eq!(row[0], now.format("%Y-%m-%d %H:%M:%S").to_string());
            for column in 1..7 {
                assert_eq!(
                    row[column],
                    want[column].as_str().unwrap(),
                    "{tree} runs.tsv column {column}"
                );
            }
            assert!(
                row[7].starts_with(out.join("runs").to_str().unwrap()),
                "{}",
                row[7]
            );
        }
        let ledger = fs::read_to_string(out.join("test-ledger.tsv")).unwrap();
        let ledger_rows: Vec<Vec<&str>> = ledger.lines().map(|l| l.split('\t').collect()).collect();
        let want_ledger = case["ledger"].as_array().unwrap();
        assert_eq!(ledger_rows.len(), want_ledger.len());
        for (row, want) in ledger_rows.iter().zip(want_ledger) {
            for column in 1..7 {
                assert_eq!(
                    row[column],
                    want[column].as_str().unwrap(),
                    "{tree} ledger column {column}"
                );
            }
        }
        let mut cached: Vec<String> = fs::read_dir(&cache)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        cached.sort();
        let want_cache = case["cache"].as_object().unwrap();
        assert_eq!(
            cached,
            want_cache.keys().cloned().collect::<Vec<_>>(),
            "{tree} cache files"
        );
        for (name, want) in want_cache {
            let got: Value =
                serde_json::from_str(&fs::read_to_string(cache.join(name)).unwrap()).unwrap();
            assert_eq!(&got, want, "{tree} cache {name}");
        }
    }
}

#[tokio::test]
async fn a_missing_tree_gives_error_rows_without_effects() {
    let root = scratch("missing-tree");
    fs::create_dir_all(root.join("tooling/treejev/trees")).unwrap();
    let rows = vec![json!({"id": "x", "label": "a", "state": {"prompt": "p"}})];
    let results = run_rows(&rows, "no_such_tree", &root, &Evaluator::Mock, 2, None).await;
    assert_eq!(results.len(), 1);
    let row = results[0].as_object().unwrap();
    assert_eq!(
        row.keys().cloned().collect::<Vec<_>>(),
        [
            "id",
            "label",
            "predicted",
            "confidence",
            "decisionPath",
            "error"
        ]
    );
    assert_eq!(row["predicted"], "error");
    assert!(
        row["error"].as_str().unwrap().contains("not found"),
        "{}",
        row["error"]
    );
}

#[tokio::test]
async fn a_cached_answer_is_used_without_running_the_tree() {
    let root = scratch("cached");
    fs::create_dir_all(root.join("tooling/treejev/trees")).unwrap();
    let cache = scratch("cached-dir");
    let state = json!({"prompt": "p"});
    let key = cache_key(&tree_hash(&root), "no_such_tree", &state);
    fs::write(
        cache.join(format!("{key}.json")),
        r#"{"predicted": "kept", "confidence": 0.9, "decisionPath": ["d"], "effects": null, "error": null}"#,
    )
    .unwrap();
    let rows = vec![json!({"id": "x", "label": "kept", "state": state})];
    let results = run_rows(
        &rows,
        "no_such_tree",
        &root,
        &Evaluator::Mock,
        2,
        Some(&cache),
    )
    .await;
    assert_eq!(
        json_dumps(&results[0], false, None),
        r#"{"id": "x", "label": "kept", "predicted": "kept", "confidence": 0.9, "decisionPath": ["d"], "effects": null, "error": null}"#
    );
}
