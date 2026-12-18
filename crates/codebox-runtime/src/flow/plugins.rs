//! The Claude Code plugins a flow names, as TreeJev's `src/flow/plugins.ts` finds them: the install path
//! from `~/.claude/plugins/installed_plugins.json` and the environment variable a command reads it from.

use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value};

pub fn installed_plugins_path(home: &Path) -> PathBuf {
    if let Some(path) = std::env::var_os("TREEJEV_CLAUDE_PLUGINS_FILE")
        && !path.is_empty()
    {
        return PathBuf::from(path);
    }
    home.join(".claude")
        .join("plugins")
        .join("installed_plugins.json")
}

fn resolve_path(path: &Path) -> PathBuf {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

pub fn resolve_plugin_path(
    name: &str,
    project_dir: &Path,
    registry_file: &Path,
) -> Option<PathBuf> {
    let raw = std::fs::read_to_string(registry_file).ok()?;
    let registry: Value = serde_json::from_str(&raw).ok()?;
    let registry_obj = registry.as_object()?;
    let plugins = match registry_obj.get("plugins") {
        Some(Value::Object(map)) => map,
        None | Some(Value::Null) | Some(Value::Bool(false)) => registry_obj,
        Some(Value::String(s)) if s.is_empty() => registry_obj,
        Some(Value::Number(n)) if n.as_f64() == Some(0.0) => registry_obj,
        _ => return None,
    };

    let entries: Vec<&Map<String, Value>> = plugins
        .iter()
        .filter(|(key, value)| key.split('@').next() == Some(name) && value.is_array())
        .filter_map(|(_, value)| value.as_array())
        .flatten()
        .filter_map(Value::as_object)
        .collect();

    let project = resolve_path(project_dir);
    let project_entry = entries.iter().copied().find(|entry| {
        entry.get("scope").and_then(Value::as_str) == Some("project")
            && entry
                .get("projectPath")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .is_some_and(|p| resolve_path(Path::new(p)) == project)
    });
    let user_entry = entries
        .iter()
        .copied()
        .find(|entry| entry.get("scope").and_then(Value::as_str) == Some("user"));

    for entry in [project_entry, user_entry].into_iter().flatten() {
        if let Some(install_path) = entry
            .get("installPath")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            && Path::new(install_path).exists()
        {
            return Some(PathBuf::from(install_path));
        }
    }
    None
}

pub fn plugin_env_name(name: &str) -> String {
    let mut out = String::from("TREEJEV_PLUGIN_");
    for unit in name.to_uppercase().encode_utf16() {
        if (b'A' as u16..=b'Z' as u16).contains(&unit)
            || (b'0' as u16..=b'9' as u16).contains(&unit)
        {
            out.push(unit as u8 as char);
        } else {
            out.push('_');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plugins_behavior() {
        assert_eq!(plugin_env_name("codebox"), "TREEJEV_PLUGIN_CODEBOX");
        assert_eq!(
            plugin_env_name("research-suite"),
            "TREEJEV_PLUGIN_RESEARCH_SUITE"
        );
        assert_eq!(plugin_env_name("a.b@c"), "TREEJEV_PLUGIN_A_B_C");
        assert_eq!(plugin_env_name("Ünï"), "TREEJEV_PLUGIN__N_");
        assert_eq!(plugin_env_name("a😀b"), "TREEJEV_PLUGIN_A__B");

        let dir = std::env::temp_dir().join(format!("codebox-plugins-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let user_dir = dir.join("cache/user");
        let proj_dir = dir.join("cache/project");
        std::fs::create_dir_all(&user_dir).unwrap();
        std::fs::create_dir_all(&proj_dir).unwrap();

        let reg = dir.join("installed_plugins.json");
        let content = json!({
            "version": 2,
            "plugins": {
                "codebox@codebox": [
                    {"scope": "user", "installPath": user_dir},
                    {"scope": "project", "projectPath": dir.join("a/../proj"), "installPath": proj_dir}
                ],
                "gone@x": [{"scope": "user", "installPath": dir.join("missing")}],
                "only@x": [{"scope": "project", "projectPath": "/elsewhere", "installPath": user_dir}]
            }
        });
        std::fs::write(&reg, content.to_string()).unwrap();

        assert_eq!(
            resolve_plugin_path("codebox", &dir.join("proj"), &reg),
            Some(proj_dir.clone())
        );
        assert_eq!(
            resolve_plugin_path("codebox", &dir.join("other"), &reg),
            Some(user_dir.clone())
        );
        assert_eq!(resolve_plugin_path("gone", &dir, &reg), None);
        assert_eq!(resolve_plugin_path("only", &dir, &reg), None);
        assert_eq!(resolve_plugin_path("none", &dir, &reg), None);

        let flat_reg = dir.join("flat_plugins.json");
        std::fs::write(
            &flat_reg,
            json!({"codebox@x": [{"scope": "user", "installPath": user_dir}]}).to_string(),
        )
        .unwrap();
        assert_eq!(
            resolve_plugin_path("codebox", &dir, &flat_reg),
            Some(user_dir.clone())
        );

        let home = Path::new("/tmp/fake-home");
        unsafe { std::env::remove_var("TREEJEV_CLAUDE_PLUGINS_FILE") };
        assert_eq!(
            installed_plugins_path(home),
            PathBuf::from("/tmp/fake-home/.claude/plugins/installed_plugins.json")
        );
        unsafe { std::env::set_var("TREEJEV_CLAUDE_PLUGINS_FILE", "/custom/plugins.json") };
        assert_eq!(
            installed_plugins_path(home),
            PathBuf::from("/custom/plugins.json")
        );
        unsafe { std::env::set_var("TREEJEV_CLAUDE_PLUGINS_FILE", "") };
        assert_eq!(
            installed_plugins_path(home),
            PathBuf::from("/tmp/fake-home/.claude/plugins/installed_plugins.json")
        );
        unsafe { std::env::remove_var("TREEJEV_CLAUDE_PLUGINS_FILE") };

        let _ = std::fs::remove_dir_all(&dir);
    }
}
