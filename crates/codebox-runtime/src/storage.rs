use async_trait::async_trait;
use graph_flow::{GraphError, Session, SessionStorage};
use std::path::{Path, PathBuf};
use tokio::fs;

/// Local JSON file `SessionStorage` checkpointing `.codebox/workflows/<run_id>.json`
/// with optimistic-locking version checks (`GraphError::SessionConflict`) and zero Postgres dependency.
#[derive(Debug, Clone)]
pub struct JsonFileSessionStorage {
    dir: PathBuf,
}

impl JsonFileSessionStorage {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn for_project(project_root: &Path) -> Self {
        Self::new(project_root.join(".codebox").join("workflows"))
    }

    fn session_path(&self, id: &str) -> PathBuf {
        let sanitized: String = id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.dir.join(format!("{sanitized}.json"))
    }
}

#[async_trait]
impl SessionStorage for JsonFileSessionStorage {
    async fn save(&self, session: Session) -> graph_flow::Result<()> {
        fs::create_dir_all(&self.dir)
            .await
            .map_err(|e| GraphError::StorageError(e.to_string()))?;

        let path = self.session_path(&session.id);
        if path.exists() {
            let existing_raw = fs::read_to_string(&path)
                .await
                .map_err(|e| GraphError::StorageError(e.to_string()))?;
            let existing: Session = serde_json::from_str(&existing_raw)
                .map_err(|e| GraphError::StorageError(e.to_string()))?;
            if existing.version > session.version {
                return Err(GraphError::SessionConflict(format!(
                    "session `{}` version conflict (stored={}, incoming={})",
                    session.id, existing.version, session.version
                )));
            }
        }

        let mut next = session;
        next.version = next.version.saturating_add(1);
        let serialized = serde_json::to_string_pretty(&next)
            .map_err(|e| GraphError::StorageError(e.to_string()))?;
        fs::write(&path, serialized)
            .await
            .map_err(|e| GraphError::StorageError(e.to_string()))?;
        Ok(())
    }

    async fn get(&self, id: &str) -> graph_flow::Result<Option<Session>> {
        let path = self.session_path(id);
        if !path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path)
            .await
            .map_err(|e| GraphError::StorageError(e.to_string()))?;
        let session: Session = serde_json::from_str(&raw)
            .map_err(|e| GraphError::StorageError(e.to_string()))?;
        Ok(Some(session))
    }

    async fn delete(&self, id: &str) -> graph_flow::Result<()> {
        let path = self.session_path(id);
        if path.exists() {
            fs::remove_file(&path)
                .await
                .map_err(|e| GraphError::StorageError(e.to_string()))?;
        }
        Ok(())
    }
}
