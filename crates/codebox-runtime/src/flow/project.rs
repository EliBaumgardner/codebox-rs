//! Where a project keeps its trees, flows and config, and which flow it runs, as TreeJev's
//! `src/server/tree-repository.ts`, `src/server/flow-repository.ts` and `src/flow/default-flow.ts` decide.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use indexmap::IndexMap;
use serde_json::{Map, Value};

use super::model::{FlowDocument, FlowInput, FlowLane, FlowStep};
use super::turn_record::{current_time_ms, replace_non_ident_utf16, resolve_path};

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectPaths {
    pub project_dir: PathBuf,
    pub trees_dir: PathBuf,
    pub flows_dir: PathBuf,
    pub config_path: PathBuf,
}

fn visible_trees_dir(base_dir: &Path) -> Option<PathBuf> {
    let tooling = base_dir.join("tooling").join("treejev").join("trees");
    if tooling.exists() {
        return Some(tooling);
    }
    let plain = base_dir.join("treejev").join("trees");
    if plain.exists() {
        return Some(plain);
    }
    None
}

fn find_local_project_tree_dir(start_dir: &Path) -> Option<PathBuf> {
    let mut curr = resolve_path(start_dir);
    loop {
        if let Some(visible) = visible_trees_dir(&curr) {
            return Some(visible);
        }
        let dot_treejev = curr.join(".treejev");
        let dot_treejev_trees = dot_treejev.join("trees");
        if dot_treejev_trees.exists() || dot_treejev.exists() {
            return Some(dot_treejev_trees);
        }
        let dot_jev = curr.join(".jev");
        let dot_jev_trees = dot_jev.join("trees");
        if dot_jev_trees.exists() || dot_jev.exists() {
            return Some(dot_jev_trees);
        }
        match curr.parent() {
            Some(parent) if parent != curr => curr = parent.to_path_buf(),
            _ => break,
        }
    }
    None
}

pub fn sanitize_tree_id(identifier: &str, now_ms: u64) -> String {
    let trimmed = identifier.trim();
    let without_ext = match trimmed.len().checked_sub(5) {
        Some(idx)
            if trimmed.is_char_boundary(idx) && trimmed[idx..].eq_ignore_ascii_case(".json") =>
        {
            &trimmed[..idx]
        }
        _ => trimmed,
    };
    let cleaned = replace_non_ident_utf16(without_ext).to_ascii_lowercase();
    let stripped = cleaned.trim_matches('_');
    if stripped.is_empty() {
        format!("tree_{now_ms}")
    } else {
        stripped.to_string()
    }
}

pub fn project_treejev_dir(project_dir: &Path) -> PathBuf {
    let tooling = project_dir.join("tooling").join("treejev");
    if tooling.exists() {
        return tooling;
    }
    project_dir.join("treejev")
}

pub fn project_paths(project_dir: &Path) -> ProjectPaths {
    let resolved_project = resolve_path(project_dir);
    let trees_dir = match std::env::var_os("TREEJEV_TREES_DIR").filter(|v| !v.is_empty()) {
        Some(custom) => resolve_path(Path::new(&custom)),
        None => find_local_project_tree_dir(&resolved_project)
            .filter(|dir| dir.parent().is_some_and(Path::exists))
            .unwrap_or_else(|| project_treejev_dir(&resolved_project).join("trees")),
    };
    let flows_dir = match std::env::var_os("TREEJEV_FLOWS_DIR").filter(|v| !v.is_empty()) {
        Some(custom) => resolve_path(Path::new(&custom)),
        None => {
            if trees_dir.file_name().is_some_and(|name| name == "trees") {
                trees_dir.parent().unwrap_or(&trees_dir).join("flows")
            } else {
                trees_dir.join("flows")
            }
        }
    };
    let config_path = flows_dir.parent().unwrap_or(&flows_dir).join("config.json");
    ProjectPaths {
        project_dir: resolved_project,
        trees_dir,
        flows_dir,
        config_path,
    }
}

pub fn read_project_config(paths: &ProjectPaths) -> Map<String, Value> {
    let Ok(raw) = fs::read_to_string(&paths.config_path) else {
        return Map::new();
    };
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

pub fn active_flow_id(paths: &ProjectPaths) -> Option<String> {
    read_project_config(paths)
        .get("activeFlow")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn harness_flow_id(paths: &ProjectPaths, harness: &str) -> Option<String> {
    read_project_config(paths)
        .get("harnessFlows")
        .and_then(|flows| flows.get(harness))
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

pub fn load_flow(paths: &ProjectPaths, flow_id: &str) -> Result<FlowDocument> {
    let flow_path = paths.flows_dir.join(format!(
        "{}.json",
        sanitize_tree_id(flow_id, current_time_ms())
    ));
    if !flow_path.exists() {
        bail!(
            "Flow \"{flow_id}\" not found in {}",
            paths.flows_dir.display()
        );
    }
    let raw = fs::read_to_string(&flow_path)?;
    match serde_json::from_str::<FlowDocument>(&raw) {
        Ok(flow) => Ok(flow),
        Err(err) => bail!("Flow \"{flow_id}\" is not valid JSON: {err}"),
    }
}

pub fn default_flow_for(
    project_config: &Map<String, Value>,
    explicit_tree_id: Option<&str>,
) -> FlowDocument {
    let tree_id = match explicit_tree_id {
        Some(id) if !id.is_empty() => id.to_string(),
        _ => project_config
            .get("activeTree")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| "default_policy".to_string()),
    };

    let mut lanes = IndexMap::new();
    lanes.insert(
        "UserPromptSubmit".to_string(),
        FlowLane {
            steps: vec![FlowStep {
                id: "turn".to_string(),
                label: "Turn".to_string(),
                kind: "tree".to_string(),
                tree_id: Some(tree_id),
                input: Some(FlowInput {
                    from: "payload".to_string(),
                    command: None,
                    fields: None,
                }),
                ..Default::default()
            }],
        },
    );
    lanes.insert(
        "Stop".to_string(),
        FlowLane {
            steps: vec![FlowStep {
                id: "report".to_string(),
                label: "Report".to_string(),
                kind: "treeReport".to_string(),
                ..Default::default()
            }],
        },
    );

    FlowDocument {
        id: "default".to_string(),
        name: "Default flow".to_string(),
        description: Some("The project tree on every prompt".to_string()),
        plugins: None,
        report_trees: Some(
            project_config
                .get("reportTreesOnStop")
                .and_then(Value::as_bool)
                == Some(true),
        ),
        inject_instructions: Some(true),
        checks: None,
        hook_descriptions: None,
        deferred_trees: None,
        deferred_checks: None,
        agent_trees: None,
        unit_checks: None,
        lanes,
        updated_at: None,
    }
}

pub fn project_root_for(working_dir: &Path) -> PathBuf {
    let resolved = resolve_path(working_dir);
    let mut current = resolved.clone();
    loop {
        let parent = current.parent().map(Path::to_path_buf);
        if project_treejev_dir(&current).join("config.json").exists()
            || current.join(".treejev").join("config.json").exists()
        {
            if let Some(ref p) = parent
                && p != &current
                && project_treejev_dir(p) == project_treejev_dir(&current)
            {
                return p.clone();
            }
            return current;
        }
        match parent {
            Some(p) if p != current => current = p,
            _ => break,
        }
    }
    let Some(trees_dir) = find_local_project_tree_dir(&resolved) else {
        return resolved;
    };
    trees_dir
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or(resolved)
}
