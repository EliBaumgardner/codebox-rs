//! Finding and loading a project's trees, as TreeJev's `loadTree` and `validateTree` do.

use std::collections::{HashSet, VecDeque};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use indexmap::IndexMap;
use serde_json::Value;

use super::model::{DecisionConfig, TreeGraph};

pub fn trees_dir_for(project_root: &Path) -> Option<PathBuf> {
    for dir in project_root.ancestors() {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let tooling = dir.join("tooling/treejev/trees");
        if tooling.is_dir() {
            return Some(tooling);
        }
        let plain = dir.join("treejev/trees");
        if plain.is_dir() {
            return Some(plain);
        }
        let dot_treejev = dir.join(".treejev");
        let dot_treejev_trees = dot_treejev.join("trees");
        if dot_treejev_trees.is_dir() || dot_treejev.is_dir() {
            return Some(dot_treejev_trees);
        }
        let dot_jev = dir.join(".jev");
        let dot_jev_trees = dot_jev.join("trees");
        if dot_jev_trees.is_dir() || dot_jev.is_dir() {
            return Some(dot_jev_trees);
        }
    }
    None
}

fn tree_id_stem(tree_id: &str) -> &str {
    tree_id.strip_suffix(".json").unwrap_or(tree_id)
}

fn tree_file_path(trees_dir: &Path, tree_id: &str) -> PathBuf {
    let filename = if tree_id.ends_with(".json") {
        tree_id.to_string()
    } else {
        format!("{tree_id}.json")
    };
    trees_dir.join(filename)
}

pub fn load_tree(trees_dir: &Path, tree_id: &str) -> Result<TreeGraph> {
    load_tree_with_open(trees_dir, tree_id, &[])
}

fn load_tree_with_open(trees_dir: &Path, tree_id: &str, open: &[String]) -> Result<TreeGraph> {
    let file_path = tree_file_path(trees_dir, tree_id);
    let raw = match fs::read_to_string(&file_path) {
        Ok(content) => content,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            bail!("Tree \"{tree_id}\" not found in {}", trees_dir.display());
        }
        Err(err) => {
            return Err(err).with_context(|| format!("Failed to read {}", file_path.display()));
        }
    };
    let mut graph: TreeGraph = serde_json::from_str(&raw)
        .with_context(|| format!("Failed to parse tree file {}", file_path.display()))?;

    let errors = validate_tree(&graph);
    if !errors.is_empty() {
        bail!(
            "Tree \"{tree_id}\" failed structural validation: {}",
            errors.join("; ")
        );
    }

    let current_id = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .map(tree_id_stem)
        .unwrap_or_else(|| tree_id_stem(tree_id));
    let next_open: Vec<String> = if open.is_empty() {
        vec![current_id.to_string()]
    } else {
        open.to_vec()
    };

    resolve_references(trees_dir, &mut graph, &next_open)?;
    Ok(graph)
}

fn resolve_references(trees_dir: &Path, graph: &mut TreeGraph, open: &[String]) -> Result<()> {
    for (node_id, node) in &mut graph.nodes {
        let DecisionConfig::Encapsulator(enc) = &mut node.config else {
            continue;
        };
        let Some(tree_ref) = enc.tree_ref.clone().filter(|s| !s.is_empty()) else {
            continue;
        };

        if enc.run_by.as_deref() == Some("agent") {
            if !tree_file_path(trees_dir, &tree_ref).exists() {
                bail!(
                    "Encapsulator \"{node_id}\" hands the agent tree \"{tree_ref}\", which does not exist"
                );
            }
            continue;
        }

        if enc.subgraph.is_some() {
            bail!("Encapsulator \"{node_id}\" has both treeRef and an embedded subgraph");
        }

        let ref_id = tree_id_stem(&tree_ref);
        if open.iter().any(|id| id == ref_id) {
            let mut chain = open.to_vec();
            chain.push(tree_ref.clone());
            bail!("Tree reference cycle: {}", chain.join(" -> "));
        }

        let mut child_open = open.to_vec();
        child_open.push(ref_id.to_string());
        let referenced = load_tree_with_open(trees_dir, &tree_ref, &child_open)?;

        let parents: HashSet<&str> = referenced
            .nodes
            .values()
            .filter_map(|n| n.parent_id.as_deref())
            .collect();
        for (leaf_id, leaf_node) in &referenced.nodes {
            if !parents.contains(leaf_id.as_str())
                && !matches!(leaf_node.config, DecisionConfig::Action(_))
            {
                bail!("Referenced tree \"{tree_ref}\" has a non-action leaf \"{leaf_id}\"");
            }
        }

        if enc.patch_name.is_none() {
            enc.patch_name = Some(
                referenced
                    .name
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| tree_ref.clone()),
            );
        }
        enc.subgraph = Some(Box::new(referenced));
    }
    Ok(())
}

pub fn validate_tree(graph: &TreeGraph) -> Vec<String> {
    if graph.nodes.is_empty() {
        return vec!["Graph has no nodes".to_string()];
    }

    let mut errors = Vec::new();
    let roots: Vec<&str> = graph
        .nodes
        .iter()
        .filter(|(_, n)| n.parent_id.is_none())
        .map(|(id, _)| id.as_str())
        .collect();
    if roots.is_empty() {
        errors.push("No root node found (every node has a parent)".to_string());
    } else if roots.len() > 1 {
        errors.push(format!(
            "Multiple root candidates found: {}",
            roots.join(", ")
        ));
    }

    match graph.nodes.get(&graph.root_id) {
        None => {
            errors.push(format!(
                "Declared rootId \"{}\" does not exist in nodes",
                graph.root_id
            ));
        }
        Some(root) => {
            if root.parent_id.is_some() {
                errors.push(format!(
                    "Root node \"{}\" cannot have a parent",
                    graph.root_id
                ));
            }
        }
    }

    for (id, node) in &graph.nodes {
        let pos_ok = node
            .position
            .as_ref()
            .is_some_and(|p| p.x.is_finite() && p.y.is_finite());
        if !pos_ok {
            errors.push(format!(
                "Node \"{id}\" ({}) has invalid non-finite coordinates",
                node.label
            ));
        }

        if let DecisionConfig::Encapsulator(enc) = &node.config
            && let Some(ref run_by) = enc.run_by
        {
            if run_by != "walker" && run_by != "agent" {
                errors.push(format!(
                    "Node \"{id}\" ({}) has runBy \"{run_by}\", which is neither walker nor agent",
                    node.label
                ));
            } else if run_by == "agent" && enc.tree_ref.as_deref().is_none_or(str::is_empty) {
                errors.push(format!(
                    "Node \"{id}\" ({}) is run by the agent but names no treeRef",
                    node.label
                ));
            }
        }

        if let DecisionConfig::Action(action) = &node.config
            && let Some(effects) = &action.effects
        {
            errors.extend(effects_shape_errors(id, &node.label, effects));
        }

        if id != &graph.root_id {
            match node.parent_id.as_deref() {
                None => errors.push(format!(
                    "Non-root node \"{id}\" ({}) is missing a parentId",
                    node.label
                )),
                Some(parent) => {
                    if !graph.nodes.contains_key(parent) {
                        errors.push(format!(
                            "Node \"{id}\" references non-existent parent \"{parent}\""
                        ));
                    }
                }
            }
        }
    }

    if graph.nodes.contains_key(&graph.root_id) {
        let mut visited: HashSet<&str> = HashSet::new();
        let mut queue = VecDeque::new();
        queue.push_back(graph.root_id.as_str());
        while let Some(cur) = queue.pop_front() {
            if !visited.insert(cur) {
                errors.push(format!("Cycle detected involving node \"{cur}\""));
                break;
            }
            for (child_id, child) in &graph.nodes {
                if child.parent_id.as_deref() == Some(cur) {
                    queue.push_back(child_id.as_str());
                }
            }
        }
        for (id, node) in &graph.nodes {
            if !visited.contains(id.as_str()) {
                errors.push(format!(
                    "Node \"{id}\" ({}) is disconnected from root",
                    node.label
                ));
            }
        }
    }

    errors
}

fn effects_shape_errors(id: &str, label: &str, effects: &IndexMap<String, Value>) -> Vec<String> {
    let place = format!("Node \"{id}\" ({label})");
    let mut errors = Vec::new();
    for key in ["block", "report"] {
        if effects.get(key).is_some_and(|value| !value.is_string()) {
            errors.push(format!("{place} has a {key} effect that is not text"));
        }
    }
    if let Some(Value::Object(set)) = effects.get("set") {
        for (key, value) in set {
            if !(value.is_string() || value.is_number() || value.is_boolean()) {
                errors.push(format!(
                    "{place} sets \"{key}\" to a value that is not text, a number or true/false"
                ));
            }
        }
    }
    match effects.get("delegate") {
        None => {}
        Some(Value::Array(delegated)) => {
            for entry in delegated {
                if !entry["treeId"]
                    .as_str()
                    .is_some_and(|tree| !tree.is_empty())
                {
                    errors.push(format!("{place} delegates to a tree without a treeId"));
                }
                if !entry["instruction"].is_string() {
                    errors.push(format!("{place} delegates without an instruction"));
                }
            }
        }
        Some(_) => errors.push(format!("{place} has a delegate effect that is not a list")),
    }
    errors
}
