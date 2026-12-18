//! The trees the harness ships in `trees/` decide what every turn of the agent does, so each is measured
//! before it ships, as *Decision values are measured, not chosen* in `AGENT_PROCEDURES.md` says. Each tree
//! passes the runtime's structural check, has a labelled probe set in `trees/probes/<id>.jsonl` with a dev and
//! a test split and at least one case for every action it can end in, and has a recorded test-split run of its
//! current version in `trees/probes/<id>.runs.tsv`. A tree changed after its last recorded run fails here until
//! it is measured again with `codebox-tree eval run`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use codebox_runtime::trees::eval::tree_hash;
use codebox_runtime::trees::{DecisionConfig, TreeGraph, validate_tree};
use serde_json::Value;

fn trees_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("trees")
}

fn bundled() -> Vec<(String, PathBuf, TreeGraph)> {
    let mut trees = Vec::new();
    for entry in fs::read_dir(trees_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let id = path.file_stem().unwrap().to_string_lossy().into_owned();
        let graph: TreeGraph = serde_json::from_str(&fs::read_to_string(&path).unwrap())
            .unwrap_or_else(|error| panic!("{id} does not parse: {error}"));
        trees.push((id, path, graph));
    }
    assert!(!trees.is_empty(), "no trees in {}", trees_dir().display());
    trees
}

/// The hash `codebox-tree eval run` records for a tree, from a scratch root that holds only it.
fn recorded_hash_of(id: &str, path: &Path) -> String {
    let root =
        std::env::temp_dir().join(format!("codebox-bundled-tree-{}-{id}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("treejev/trees")).unwrap();
    fs::copy(path, root.join(format!("treejev/trees/{id}.json"))).unwrap();
    let hash = tree_hash(&root);
    let _ = fs::remove_dir_all(&root);
    hash
}

#[test]
fn every_bundled_tree_passes_the_structural_check() {
    for (id, _, graph) in bundled() {
        let problems = validate_tree(&graph);
        assert!(problems.is_empty(), "{id}: {problems:?}");
    }
}

#[test]
fn every_bundled_tree_has_a_split_probe_set_with_a_case_for_each_action() {
    for (id, _, graph) in bundled() {
        let probes = trees_dir().join(format!("probes/{id}.jsonl"));
        let text = fs::read_to_string(&probes)
            .unwrap_or_else(|_| panic!("{id} has no probe set at {}", probes.display()));
        let rows: Vec<Value> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let labels: BTreeSet<&str> = rows
            .iter()
            .filter_map(|row| row["label"].as_str())
            .collect();
        let splits: BTreeSet<&str> = rows
            .iter()
            .filter_map(|row| row["split"].as_str())
            .collect();
        let actions: BTreeSet<&str> = graph
            .nodes
            .values()
            .filter(|node| matches!(node.config, DecisionConfig::Action(_)))
            .map(|node| node.id.as_str())
            .collect();
        let uncovered: Vec<&&str> = actions.difference(&labels).collect();
        assert!(uncovered.is_empty(), "{id}: no probe ends in {uncovered:?}");
        assert_eq!(
            splits,
            BTreeSet::from(["dev", "test"]),
            "{id}: the probe set needs a dev and a test split"
        );
    }
}

#[test]
fn every_bundled_tree_has_a_recorded_test_run_of_its_current_version() {
    for (id, path, _) in bundled() {
        let record = trees_dir().join(format!("probes/{id}.runs.tsv"));
        let text = fs::read_to_string(&record)
            .unwrap_or_else(|_| panic!("{id} has no run record at {}", record.display()));
        let current = recorded_hash_of(&id, &path);
        let measured = text.lines().skip(1).any(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            fields.get(1) == Some(&"test") && fields.get(2) == Some(&current.as_str())
        });
        assert!(
            measured,
            "{id} changed since its last recorded test run: measure it with `codebox-tree eval run` and add the row to {}",
            record.display()
        );
    }
}
