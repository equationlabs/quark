//! Zero-pollution local workspace state persistence (`~/.local/share/quark/workspaces/<repo-hash>/`).

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::CoreError;

/// Computes a deterministic 16-character hex hash for `repo_root`.
#[must_use]
pub fn workspace_hash(repo_root: &Path) -> String {
    let canonical = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Returns `~/.local/share/quark` when `HOME` is set.
#[must_use]
pub fn default_data_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/quark"))
}

/// Returns `<base_data_dir>/workspaces/<repo-hash>`.
#[must_use]
pub fn workspace_state_dir(base_data_dir: &Path, repo_root: &Path) -> PathBuf {
    base_data_dir
        .join("workspaces")
        .join(workspace_hash(repo_root))
}

/// Persisted UI state for a single repository workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceState {
    /// Open editor tabs (repository-relative paths).
    pub open_files: Vec<PathBuf>,
    /// Currently focused file tab.
    pub active_file: Option<PathBuf>,
    /// Whether the right/left workspace sidebar is visible.
    pub sidebar_visible: bool,
    /// Whether the Files view is filtered to modified files only.
    pub modified_only_filter: bool,
}

impl Default for WorkspaceState {
    fn default() -> Self {
        Self {
            open_files: Vec::new(),
            active_file: None,
            sidebar_visible: true,
            modified_only_filter: false,
        }
    }
}

impl WorkspaceState {
    /// Loads `state.json` from `state_dir`, returning defaults if it does not exist yet.
    pub fn load(state_dir: &Path) -> Result<Self, CoreError> {
        let path = state_dir.join("state.json");
        match fs::read_to_string(path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(CoreError::Io(err)),
        }
    }

    /// Atomically persists `state.json` inside `state_dir` via temp file + rename.
    pub fn save(&self, state_dir: &Path) -> Result<(), CoreError> {
        fs::create_dir_all(state_dir)?;
        let target = state_dir.join("state.json");
        let tmp = state_dir.join("state.json.tmp");
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, json)?;
        fs::rename(tmp, target)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use tempfile::tempdir;

    use super::{WorkspaceState, workspace_hash, workspace_state_dir};

    #[test]
    fn workspace_hash_is_deterministic() {
        let dir = tempdir().expect("tempdir");
        let h1 = workspace_hash(dir.path());
        let h2 = workspace_hash(dir.path());
        assert_eq!(h1.len(), 16);
        assert_eq!(h1, h2);
    }

    #[test]
    fn state_save_and_load_roundtrip_without_polluting_repo() {
        let repo = tempdir().expect("repo tempdir");
        let data_dir = tempdir().expect("data tempdir");
        let state_dir = workspace_state_dir(data_dir.path(), repo.path());

        assert_eq!(
            WorkspaceState::load(&state_dir).expect("load missing state"),
            WorkspaceState::default()
        );

        let state = WorkspaceState {
            open_files: vec![PathBuf::from("src/main.rs")],
            active_file: Some(PathBuf::from("src/main.rs")),
            sidebar_visible: false,
            modified_only_filter: true,
        };
        state.save(&state_dir).expect("save state");

        let reloaded = WorkspaceState::load(&state_dir).expect("reload state");
        assert_eq!(reloaded, state);
        assert_eq!(
            std::fs::read_dir(repo.path())
                .expect("read repo dir")
                .count(),
            0,
            "target repository must remain completely clean"
        );
    }
}
