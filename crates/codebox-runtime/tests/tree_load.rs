//! Loading behaviour taken from TreeJev's `loadTree`, `resolveTreeReferences` and `validateTree`
//! (`src/server/tree-repository.ts`, `src/models/tree-invariants.ts`).

use std::fs;
use std::path::{Path, PathBuf};

use codebox_runtime::trees::{DecisionConfig, load_tree, trees_dir_for, validate_tree};

mod common;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("codebox-tree-load-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_tree(dir: &Path, id: &str, json: &str) {
    fs::write(dir.join(format!("{id}.json")), json).unwrap();
}

fn one_action_tree(id: &str) -> String {
    format!(
        r#"{{"rootId":"a","nodes":{{"a":{{"id":"a","label":"{id} end","position":{{"x":0,"y":0}},"config":{{"kind":"action","description":"done"}}}}}},"edges":{{}},"globalState":{{}}}}"#
    )
}

fn encapsulating_tree(target: &str) -> String {
    format!(
        r#"{{"rootId":"e","nodes":{{"e":{{"id":"e","label":"wrap","position":{{"x":0,"y":0}},"config":{{"kind":"encapsulator","treeRef":"{target}"}}}}}},"edges":{{}},"globalState":{{}}}}"#
    )
}

#[test]
fn every_sequencetree_tree_loads() {
    let Some(trees) = common::private_fixtures("tree_parity/trees") else {
        return;
    };
    let mut count = 0;
    for entry in fs::read_dir(&trees).unwrap() {
        let path = entry.unwrap().path();
        let id = path.file_stem().unwrap().to_str().unwrap().to_string();
        let graph = load_tree(&trees, &id).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        assert!(graph.nodes.contains_key(&graph.root_id), "{id}");
        count += 1;
    }
    assert_eq!(count, 33);
}

#[test]
fn a_tree_ref_becomes_the_encapsulators_subgraph() {
    let Some(trees) = common::private_fixtures("tree_parity/trees") else {
        return;
    };
    let graph = load_tree(&trees, "sequence_tree_turn").unwrap();
    let DecisionConfig::Encapsulator(config) = &graph.nodes["change"].config else {
        panic!("change is an encapsulator");
    };
    let sub = config
        .subgraph
        .as_ref()
        .expect("treeRef resolved into a subgraph");
    let change = load_tree(&trees, "sequence_tree_change").unwrap();
    assert_eq!(sub.root_id, change.root_id);
    assert_eq!(sub.nodes.len(), change.nodes.len());
    assert_eq!(config.patch_name.as_deref(), Some("Change"));
}

#[test]
fn a_missing_tree_is_an_error_naming_it() {
    let trees = scratch("missing");
    let err = load_tree(&trees, "no_such_tree").unwrap_err();
    assert!(
        format!("{err:#}").contains("Tree \"no_such_tree\" not found"),
        "{err:#}"
    );
}

#[test]
fn a_reference_cycle_is_reported() {
    let dir = scratch("cycle");
    write_tree(&dir, "a", &encapsulating_tree("b"));
    write_tree(&dir, "b", &encapsulating_tree("a"));
    let err = load_tree(&dir, "a").unwrap_err();
    assert!(
        format!("{err:#}").contains("Tree reference cycle: a -> b -> a"),
        "{err:#}"
    );
}

#[test]
fn a_referenced_tree_must_end_in_actions() {
    let dir = scratch("leaf");
    write_tree(&dir, "outer", &encapsulating_tree("inner"));
    write_tree(
        &dir,
        "inner",
        r#"{"rootId":"q","nodes":{"q":{"id":"q","label":"q","position":{"x":0,"y":0},"config":{"kind":"noul","statement":"s","threshold":0.5}}},"edges":{},"globalState":{}}"#,
    );
    let err = load_tree(&dir, "outer").unwrap_err();
    assert!(
        format!("{err:#}").contains("Referenced tree \"inner\" has a non-action leaf \"q\""),
        "{err:#}"
    );
}

#[test]
fn an_agent_run_encapsulator_keeps_its_ref_unresolved_but_must_exist() {
    let dir = scratch("agent");
    write_tree(
        &dir,
        "outer",
        r#"{"rootId":"e","nodes":{"e":{"id":"e","label":"hand","position":{"x":0,"y":0},"config":{"kind":"encapsulator","runBy":"agent","treeRef":"inner"}}},"edges":{},"globalState":{}}"#,
    );
    let err = load_tree(&dir, "outer").unwrap_err();
    assert!(
        format!("{err:#}").contains("hands the agent tree \"inner\", which does not exist"),
        "{err:#}"
    );
    write_tree(&dir, "inner", &one_action_tree("inner"));
    let graph = load_tree(&dir, "outer").unwrap();
    let DecisionConfig::Encapsulator(config) = &graph.nodes["e"].config else {
        panic!()
    };
    assert!(config.subgraph.is_none());
}

#[test]
fn validation_reports_structural_faults() {
    let dir = scratch("invalid");
    write_tree(
        &dir,
        "bad",
        r#"{"rootId":"x","nodes":{"a":{"id":"a","label":"A","position":{"x":0,"y":0},"config":{"kind":"action","description":"d"}},"b":{"id":"b","label":"B","parentId":"gone","position":{"x":0,"y":0},"config":{"kind":"action","description":"d"}}},"edges":{},"globalState":{}}"#,
    );
    let err = format!("{:#}", load_tree(&dir, "bad").unwrap_err());
    assert!(
        err.contains("Tree \"bad\" failed structural validation"),
        "{err}"
    );
    assert!(
        err.contains("Declared rootId \"x\" does not exist in nodes"),
        "{err}"
    );
    assert!(
        err.contains("Node \"b\" references non-existent parent \"gone\""),
        "{err}"
    );

    let graph: codebox_runtime::trees::TreeGraph =
        serde_json::from_str(&one_action_tree("ok")).unwrap();
    assert!(validate_tree(&graph).is_empty());
}

#[test]
fn trees_dir_prefers_tooling_then_plain_then_hidden_folders_walking_up() {
    let root = scratch("dirs");
    let nested = root.join("one/two");
    fs::create_dir_all(&nested).unwrap();
    assert_eq!(trees_dir_for(&nested), None);
    fs::create_dir_all(root.join(".treejev/trees")).unwrap();
    assert_eq!(trees_dir_for(&nested), Some(root.join(".treejev/trees")));
    fs::create_dir_all(root.join("treejev/trees")).unwrap();
    assert_eq!(trees_dir_for(&nested), Some(root.join("treejev/trees")));
    fs::create_dir_all(root.join("tooling/treejev/trees")).unwrap();
    assert_eq!(
        trees_dir_for(&nested),
        Some(root.join("tooling/treejev/trees"))
    );
}

#[test]
fn a_referenced_tree_without_a_patch_name_is_named_by_its_name_or_id() {
    let dir = scratch("patchname");
    write_tree(&dir, "outer", &encapsulating_tree("inner"));
    write_tree(&dir, "inner", &one_action_tree("inner"));
    let graph = load_tree(&dir, "outer").unwrap();
    let DecisionConfig::Encapsulator(config) = &graph.nodes["e"].config else {
        panic!()
    };
    assert_eq!(config.patch_name.as_deref(), Some("inner"));
}

#[test]
fn action_effects_are_checked_for_shape() {
    let graph: codebox_runtime::trees::TreeGraph = serde_json::from_str(
        r#"{"rootId":"a","nodes":{"a":{"id":"a","label":"A","position":{"x":0,"y":0},"config":{"kind":"action","description":"d","effects":{"block":1,"report":"ok","set":{"k":[1]},"delegate":[{"treeId":"","instruction":2}]}}}},"edges":{},"globalState":{}}"#,
    )
    .unwrap();
    assert_eq!(
        validate_tree(&graph),
        vec![
            "Node \"a\" (A) has a block effect that is not text".to_string(),
            "Node \"a\" (A) sets \"k\" to a value that is not text, a number or true/false"
                .to_string(),
            "Node \"a\" (A) delegates to a tree without a treeId".to_string(),
            "Node \"a\" (A) delegates without an instruction".to_string(),
        ]
    );
    let not_list: codebox_runtime::trees::TreeGraph = serde_json::from_str(
        r#"{"rootId":"a","nodes":{"a":{"id":"a","label":"A","position":{"x":0,"y":0},"config":{"kind":"action","description":"d","effects":{"delegate":{"treeId":"t"}}}}},"edges":{},"globalState":{}}"#,
    )
    .unwrap();
    assert_eq!(
        validate_tree(&not_list),
        vec!["Node \"a\" (A) has a delegate effect that is not a list".to_string()]
    );
}
