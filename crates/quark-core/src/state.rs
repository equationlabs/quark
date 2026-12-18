//! Zero-pollution local workspace state and recent-repositories persistence.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::CoreError;

/// Maximum number of recent workspaces persisted in `recent_workspaces.json`.
pub const MAX_RECENT_WORKSPACES: usize = 20;

/// Computes a deterministic 16-character hex hash for `repo_root`.
#[must_use]
pub fn workspace_hash(repo_root: &Path) -> String {
    let canonical = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// Returns the native OS application data directory for Quark:
/// - macOS: `~/Library/Application Support/Quark`
/// - Windows: `%LOCALAPPDATA%\Quark`
/// - Linux/other Unix: `$XDG_DATA_HOME/quark` or `~/.local/share/quark`
#[must_use]
pub fn default_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        resolve_macos_data_dir(std::env::var_os("HOME").map(PathBuf::from))
    }
    #[cfg(target_os = "windows")]
    {
        resolve_windows_data_dir(std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        resolve_xdg_data_dir(
            std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
            std::env::var_os("HOME").map(PathBuf::from),
        )
    }
}

#[cfg(any(target_os = "macos", test))]
fn resolve_macos_data_dir(home: Option<PathBuf>) -> Option<PathBuf> {
    home.filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("Library/Application Support/Quark"))
}

#[cfg(any(target_os = "windows", test))]
fn resolve_windows_data_dir(local_app_data: Option<PathBuf>) -> Option<PathBuf> {
    local_app_data
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("Quark"))
}

#[cfg(any(not(any(target_os = "macos", target_os = "windows")), test))]
fn resolve_xdg_data_dir(xdg_data_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(xdg) = xdg_data_home.filter(|p| !p.as_os_str().is_empty()) {
        return Some(xdg.join("quark"));
    }
    home.filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join(".local/share/quark"))
}

/// Returns `<base_data_dir>/workspaces/<repo-hash>`.
#[must_use]
pub fn workspace_state_dir(base_data_dir: &Path, repo_root: &Path) -> PathBuf {
    base_data_dir
        .join("workspaces")
        .join(workspace_hash(repo_root))
}

/// Returns `<base_data_dir>/remote_gitlab/<project-hash>` for zero-pollution remote GitLab MR state.
#[must_use]
pub fn remote_gitlab_state_dir(base_data_dir: &Path, host: &str, project_path: &str) -> PathBuf {
    let mut hasher = Sha256::new();
    hasher.update(host.trim().to_ascii_lowercase().as_bytes());
    hasher.update(b"/");
    hasher.update(project_path.trim().as_bytes());
    let digest = hasher.finalize();
    let hash: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    base_data_dir.join("remote_gitlab").join(hash)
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

/// Target opened from the Welcome Window or `File → Open Recent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RecentWorkspaceTarget {
    /// Local repository directory on disk.
    Local { path: PathBuf },
    /// Remote GitHub repository or Pull Request opened without a local clone.
    RemoteGithub {
        owner: String,
        repo: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pr_number: Option<u64>,
    },
    /// Remote GitLab project or Merge Request opened without a local clone.
    RemoteGitlab {
        host: String,
        project_path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mr_iid: Option<u64>,
    },
}

/// Persisted recent workspace entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentWorkspaceEntry {
    /// Display label (repository folder name or `owner/repo` / `owner/repo#42`).
    pub label: String,
    /// Target location to reopen.
    pub target: RecentWorkspaceTarget,
    /// Unix timestamp in seconds when last opened.
    pub last_opened_unix: u64,
}

/// Persisted list of recently opened local repositories and remote GitHub PRs/repos.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentWorkspacesStore {
    /// Ordered most-recent-first, capped at [`MAX_RECENT_WORKSPACES`].
    pub entries: Vec<RecentWorkspaceEntry>,
}

impl RecentWorkspacesStore {
    /// Loads `recent_workspaces.json` from `data_dir`, returning empty defaults if missing.
    pub fn load(data_dir: &Path) -> Result<Self, CoreError> {
        let path = data_dir.join("recent_workspaces.json");
        match fs::read_to_string(path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(CoreError::Io(err)),
        }
    }

    /// Loads `recent_workspaces.json`, falling back to empty defaults on I/O or parse errors.
    #[must_use]
    pub fn load_or_default(data_dir: &Path) -> Self {
        Self::load(data_dir).unwrap_or_default()
    }

    /// Atomically persists `recent_workspaces.json` via a PID-scoped temp file and rename.
    pub fn save(&self, data_dir: &Path) -> Result<(), CoreError> {
        fs::create_dir_all(data_dir)?;
        let target = data_dir.join("recent_workspaces.json");
        let tmp = data_dir.join(format!("recent_workspaces.{}.tmp", std::process::id()));
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, json)?;
        fs::rename(tmp, target)?;
        Ok(())
    }

    /// Records a local repository at the front of the list, canonicalizing and deduplicating.
    pub fn record_local(&mut self, repo_root: &Path) {
        let canonical = fs::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
        let label = canonical
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .unwrap_or("repository")
            .to_owned();
        let target = RecentWorkspaceTarget::Local { path: canonical };
        self.push_front(label, target);
    }

    /// Records a remote GitHub repository or Pull Request at the front of the list.
    pub fn record_remote_github(&mut self, owner: &str, repo: &str, pr_number: Option<u64>) {
        let label = match pr_number {
            Some(num) => format!("{owner}/{repo}#{num}"),
            None => format!("{owner}/{repo}"),
        };
        let target = RecentWorkspaceTarget::RemoteGithub {
            owner: owner.to_owned(),
            repo: repo.to_owned(),
            pr_number,
        };
        self.push_front(label, target);
    }

    /// Records a remote GitLab project or Merge Request at the front of the list.
    pub fn record_remote_gitlab(&mut self, host: &str, project_path: &str, mr_iid: Option<u64>) {
        let prefix = if host.eq_ignore_ascii_case("gitlab.com") {
            project_path.to_owned()
        } else {
            format!("{host}/{project_path}")
        };
        let label = match mr_iid {
            Some(iid) => format!("{prefix}!{iid}"),
            None => prefix,
        };
        let target = RecentWorkspaceTarget::RemoteGitlab {
            host: host.to_owned(),
            project_path: project_path.to_owned(),
            mr_iid,
        };
        self.push_front(label, target);
    }

    /// Removes the matching entry from the list, returning `true` if one was removed.
    pub fn remove(&mut self, target: &RecentWorkspaceTarget) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| &entry.target != target);
        self.entries.len() != before
    }

    fn push_front(&mut self, label: String, target: RecentWorkspaceTarget) {
        self.entries.retain(|entry| entry.target != target);
        self.entries.insert(
            0,
            RecentWorkspaceEntry {
                label,
                target,
                last_opened_unix: unix_now_seconds(),
            },
        );
        self.entries.truncate(MAX_RECENT_WORKSPACES);
    }
}

/// Formats `path` for display, contracting a leading `$HOME` prefix to `~`.
#[must_use]
pub fn format_display_path(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    format_display_path_with_home(path, home.as_deref())
}

fn format_display_path_with_home(path: &Path, home: Option<&Path>) -> String {
    if let Some(home_dir) = home.filter(|h| !h.as_os_str().is_empty())
        && let Ok(rel) = path.strip_prefix(home_dir)
    {
        if rel.as_os_str().is_empty() {
            return String::from("~");
        }
        return format!("~/{}", rel.display());
    }
    path.display().to_string()
}

fn unix_now_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Local `"Viewed"` file tracking per Merge Request IID for GitLab workspaces (`mr_viewed.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewedFilesStore {
    pub by_mr: BTreeMap<u64, BTreeSet<PathBuf>>,
}

impl ViewedFilesStore {
    /// Loads `mr_viewed.json` from `state_dir`, returning empty defaults if missing.
    pub fn load(state_dir: &Path) -> Result<Self, CoreError> {
        let path = state_dir.join("mr_viewed.json");
        match fs::read_to_string(path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(CoreError::Io(err)),
        }
    }

    /// Atomically persists `mr_viewed.json` inside `state_dir` via a PID-scoped temp file and rename.
    pub fn save(&self, state_dir: &Path) -> Result<(), CoreError> {
        fs::create_dir_all(state_dir)?;
        let target = state_dir.join("mr_viewed.json");
        let tmp = state_dir.join(format!("mr_viewed.{}.tmp", std::process::id()));
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, json)?;
        fs::rename(tmp, target)?;
        Ok(())
    }

    /// Returns the set of viewed file paths for Merge Request `mr_iid`.
    #[must_use]
    pub fn viewed_for(&self, mr_iid: u64) -> BTreeSet<PathBuf> {
        self.by_mr.get(&mr_iid).cloned().unwrap_or_default()
    }

    /// Marks or unmarks `path` as viewed for Merge Request `mr_iid`.
    pub fn set_viewed(&mut self, mr_iid: u64, path: PathBuf, viewed: bool) {
        if viewed {
            self.by_mr.entry(mr_iid).or_default().insert(path);
        } else if let Some(set) = self.by_mr.get_mut(&mr_iid) {
            set.remove(&path);
            if set.is_empty() {
                self.by_mr.remove(&mr_iid);
            }
        }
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

    #[test]
    fn native_data_dir_resolvers_follow_os_conventions() {
        assert_eq!(
            super::resolve_macos_data_dir(Some(PathBuf::from("/Users/alice"))),
            Some(PathBuf::from(
                "/Users/alice/Library/Application Support/Quark"
            ))
        );
        assert_eq!(
            super::resolve_windows_data_dir(Some(PathBuf::from("C:/Users/alice/AppData/Local"))),
            Some(PathBuf::from("C:/Users/alice/AppData/Local/Quark"))
        );
        assert_eq!(
            super::resolve_xdg_data_dir(
                Some(PathBuf::from("/custom/data")),
                Some(PathBuf::from("/home/alice")),
            ),
            Some(PathBuf::from("/custom/data/quark"))
        );
        assert_eq!(
            super::resolve_xdg_data_dir(None, Some(PathBuf::from("/home/alice"))),
            Some(PathBuf::from("/home/alice/.local/share/quark"))
        );
    }

    #[test]
    fn recent_workspaces_store_dedupes_caps_removes_and_recovers_corrupt_json() {
        let data_dir = tempdir().expect("data tempdir");
        let repo_a = tempdir().expect("repo a");
        let repo_b = tempdir().expect("repo b");

        let mut store = super::RecentWorkspacesStore::load_or_default(data_dir.path());
        assert!(store.entries.is_empty());

        store.record_local(repo_a.path());
        store.record_remote_github("equationlabs", "quark", Some(22));
        store.record_local(repo_b.path());
        store.record_local(repo_a.path());

        assert_eq!(store.entries.len(), 3);
        assert_eq!(
            store.entries[0].target,
            super::RecentWorkspaceTarget::Local {
                path: std::fs::canonicalize(repo_a.path()).expect("canonical repo a"),
            }
        );

        store.save(data_dir.path()).expect("save recent workspaces");
        let reloaded = super::RecentWorkspacesStore::load(data_dir.path()).expect("reload");
        assert_eq!(reloaded, store);

        assert!(store.remove(&super::RecentWorkspaceTarget::RemoteGithub {
            owner: String::from("equationlabs"),
            repo: String::from("quark"),
            pr_number: Some(22),
        }));
        assert_eq!(store.entries.len(), 2);

        for idx in 0..25 {
            store.record_remote_github("org", &format!("repo-{idx}"), None);
        }
        assert_eq!(store.entries.len(), super::MAX_RECENT_WORKSPACES);

        std::fs::write(
            data_dir.path().join("recent_workspaces.json"),
            "{broken json",
        )
        .expect("write corrupt json");
        assert!(super::RecentWorkspacesStore::load(data_dir.path()).is_err());
        assert!(
            super::RecentWorkspacesStore::load_or_default(data_dir.path())
                .entries
                .is_empty()
        );
    }

    #[test]
    fn format_display_path_contracts_home_prefix() {
        let home = PathBuf::from("/Users/alice");
        assert_eq!(
            super::format_display_path_with_home(
                &PathBuf::from("/Users/alice/Documents/quark"),
                Some(&home)
            ),
            "~/Documents/quark"
        );
        assert_eq!(
            super::format_display_path_with_home(&PathBuf::from("/Users/alice"), Some(&home)),
            "~"
        );
        assert_eq!(
            super::format_display_path_with_home(&PathBuf::from("/opt/src/quark"), Some(&home)),
            "/opt/src/quark"
        );
    }

    #[test]
    fn recent_workspaces_supports_remote_gitlab_and_viewed_store_persists() {
        let data_dir = tempdir().expect("data tempdir");
        let mut store = super::RecentWorkspacesStore::default();
        store.record_remote_gitlab("gitlab.com", "acme/sub/api", Some(17));
        store.record_remote_gitlab("git.corp.io", "team/app", None);
        assert_eq!(store.entries[1].label, "acme/sub/api!17");
        assert_eq!(store.entries[0].label, "git.corp.io/team/app");

        store.save(data_dir.path()).expect("save recent");
        let reloaded = super::RecentWorkspacesStore::load(data_dir.path()).expect("reload recent");
        assert_eq!(reloaded, store);

        let mr_state_dir =
            super::remote_gitlab_state_dir(data_dir.path(), "gitlab.com", "acme/sub/api");
        let mut viewed = super::ViewedFilesStore::load(&mr_state_dir).expect("load viewed");
        assert!(viewed.viewed_for(17).is_empty());

        viewed.set_viewed(17, PathBuf::from("src/main.rs"), true);
        viewed.save(&mr_state_dir).expect("save viewed");
        let reloaded_viewed = super::ViewedFilesStore::load(&mr_state_dir).expect("reload viewed");
        assert!(
            reloaded_viewed
                .viewed_for(17)
                .contains(&PathBuf::from("src/main.rs"))
        );

        let mut mutable = reloaded_viewed;
        mutable.set_viewed(17, PathBuf::from("src/main.rs"), false);
        assert!(mutable.viewed_for(17).is_empty());
    }
}
