//! Minimalist workspace file tree respecting `.gitignore` with Git status badges.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use ignore::WalkBuilder;
use quark_git::FileGitStatus;

use crate::error::CoreError;

/// Resolves `candidate` (relative to `repo_root` or absolute) to a canonical path
/// guaranteed to reside within canonicalized `repo_root`.
///
/// Rejects `..` components on relative inputs and rejects symlinks whose targets
/// escape `repo_root`. Returns `None` if either path cannot be canonicalized or
/// falls outside `repo_root`.
#[must_use]
pub fn resolve_safe_repo_path(repo_root: &Path, candidate: &Path) -> Option<PathBuf> {
    let canonical_root = fs::canonicalize(repo_root).ok()?;
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        if candidate.as_os_str().is_empty() {
            return None;
        }
        for comp in candidate.components() {
            match comp {
                Component::Normal(_) | Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
            }
        }
        canonical_root.join(candidate)
    };
    let canonical_target = fs::canonicalize(&joined).ok()?;
    if canonical_target.starts_with(&canonical_root) {
        Some(canonical_target)
    } else {
        None
    }
}

/// A single entry in the workspace file tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileNode {
    /// Repository-relative path.
    pub path: PathBuf,
    /// File or directory name.
    pub name: String,
    /// `true` if this entry is a directory.
    pub is_dir: bool,
    /// Nesting depth (`0` for top-level entries).
    pub depth: usize,
    /// Git status badge if modified/added/deleted/untracked.
    pub git_status: Option<FileGitStatus>,
}

/// Flattened, deterministically ordered workspace file tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTree {
    /// Root directory of the scanned workspace.
    pub root: PathBuf,
    /// Ordered tree nodes (directories before files, alphabetical per level).
    pub nodes: Vec<FileNode>,
}

impl FileTree {
    /// Scans `root` respecting `.gitignore` and attaches `statuses` to matching files.
    pub fn scan(
        root: &Path,
        statuses: &BTreeMap<PathBuf, FileGitStatus>,
    ) -> Result<Self, CoreError> {
        let mut nodes = Vec::new();

        let walker = WalkBuilder::new(root)
            .hidden(false)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            .filter_entry(|entry| entry.file_name() != ".git")
            .sort_by_file_name(|a, b| a.cmp(b))
            .build();

        for result in walker {
            let entry = result?;
            let path = entry.path();
            if path == root {
                continue;
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            if rel.as_os_str().is_empty() {
                continue;
            }

            let Some(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let is_dir = file_type.is_dir();
            let depth = rel.components().count().saturating_sub(1);
            let name = entry.file_name().to_string_lossy().into_owned();
            let git_status = if is_dir {
                None
            } else {
                statuses.get(rel).copied()
            };

            nodes.push(FileNode {
                path: rel.to_path_buf(),
                name,
                is_dir,
                depth,
                git_status,
            });
        }

        // Sort deterministically with a strict total order: directories before files at every level.
        nodes.sort_by_key(tree_sort_key);

        Ok(Self {
            root: root.to_path_buf(),
            nodes,
        })
    }

    /// Returns only files with a Git status and their ancestor directories, preserving tree order.
    #[must_use]
    pub fn filter_modified(&self) -> Vec<&FileNode> {
        let mut keep_dirs: HashSet<PathBuf> = HashSet::new();

        for node in &self.nodes {
            if !node.is_dir && node.git_status.is_some() {
                let mut current = node.path.parent();
                while let Some(parent) = current {
                    if parent.as_os_str().is_empty() {
                        break;
                    }
                    keep_dirs.insert(parent.to_path_buf());
                    current = parent.parent();
                }
            }
        }

        self.nodes
            .iter()
            .filter(|node| {
                if node.is_dir {
                    keep_dirs.contains(&node.path)
                } else {
                    node.git_status.is_some()
                }
            })
            .collect()
    }
}

fn tree_sort_key(node: &FileNode) -> Vec<(u8, String, String)> {
    let comps: Vec<_> = node.path.components().collect();
    let len = comps.len();
    comps
        .into_iter()
        .enumerate()
        .map(|(i, comp)| {
            let is_dir_segment = i + 1 < len || node.is_dir;
            let rank = if is_dir_segment { 0 } else { 1 };
            let raw = comp.as_os_str().to_string_lossy().into_owned();
            let lower = raw.to_ascii_lowercase();
            (rank, lower, raw)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::PathBuf;

    use quark_git::FileGitStatus;
    use tempfile::tempdir;

    use super::FileTree;

    #[test]
    fn scan_respects_gitignore_excludes_dot_git_and_filters_modified() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join(".git/objects")).expect("create .git");
        fs::create_dir_all(dir.path().join("src/nested")).expect("create src/nested");
        fs::create_dir_all(dir.path().join("target")).expect("create target");
        fs::write(dir.path().join(".gitignore"), "target/\n").expect("write .gitignore");
        fs::write(dir.path().join("src/main.rs"), "fn main() {}").expect("write main.rs");
        fs::write(dir.path().join("src/nested/mod.rs"), "// mod").expect("write mod.rs");
        fs::write(dir.path().join("target/ignored.txt"), "ignored").expect("write ignored");
        fs::write(dir.path().join("README.md"), "# Quark").expect("write README");

        let mut statuses = BTreeMap::new();
        statuses.insert(PathBuf::from("src/nested/mod.rs"), FileGitStatus::Modified);

        let tree = FileTree::scan(dir.path(), &statuses).expect("scan file tree");
        let paths: Vec<PathBuf> = tree.nodes.iter().map(|n| n.path.clone()).collect();

        assert!(!paths.iter().any(|p| p.starts_with(".git")));
        assert!(!paths.iter().any(|p| p.starts_with("target")));
        assert!(paths.contains(&PathBuf::from("src/main.rs")));
        assert!(paths.contains(&PathBuf::from("src/nested/mod.rs")));

        let modified = tree.filter_modified();
        let mod_paths: Vec<PathBuf> = modified.iter().map(|n| n.path.clone()).collect();
        assert_eq!(
            mod_paths,
            vec![
                PathBuf::from("src"),
                PathBuf::from("src/nested"),
                PathBuf::from("src/nested/mod.rs"),
            ]
        );
    }

    #[test]
    fn sort_order_handles_mixed_case_files_and_nested_dirs_without_panic() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join("assets")).expect("create assets");
        fs::create_dir_all(dir.path().join("crates/quark-core/src")).expect("create crates");
        fs::write(dir.path().join("Cargo.toml"), "").expect("write Cargo.toml");
        fs::write(dir.path().join("Makefile"), "").expect("write Makefile");
        fs::write(dir.path().join("assets/logo.svg"), "").expect("write logo");
        fs::write(dir.path().join("crates/quark-core/src/lib.rs"), "").expect("write lib.rs");

        let tree = FileTree::scan(dir.path(), &BTreeMap::new()).expect("scan tree");
        let paths: Vec<PathBuf> = tree.nodes.into_iter().map(|n| n.path).collect();
        assert_eq!(
            paths,
            vec![
                PathBuf::from("assets"),
                PathBuf::from("assets/logo.svg"),
                PathBuf::from("crates"),
                PathBuf::from("crates/quark-core"),
                PathBuf::from("crates/quark-core/src"),
                PathBuf::from("crates/quark-core/src/lib.rs"),
                PathBuf::from("Cargo.toml"),
                PathBuf::from("Makefile"),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn skips_symlinks_and_blocks_escaping_repo_paths() {
        use std::os::unix::fs::symlink;
        use std::path::Path;

        let repo = tempdir().expect("repo");
        let outside = tempdir().expect("outside");
        let secret = outside.path().join("secret.txt");
        fs::write(&secret, "top-secret").expect("write secret");
        let inside = repo.path().join("README.md");
        fs::write(&inside, "hello").expect("write readme");
        let link = repo.path().join("leak.txt");
        symlink(&secret, &link).expect("create symlink");

        let tree = FileTree::scan(repo.path(), &BTreeMap::new()).expect("scan tree");
        assert!(tree.nodes.iter().any(|n| n.path == Path::new("README.md")));
        assert!(!tree.nodes.iter().any(|n| n.path == Path::new("leak.txt")));

        assert!(super::resolve_safe_repo_path(repo.path(), Path::new("README.md")).is_some());
        assert!(super::resolve_safe_repo_path(repo.path(), Path::new("leak.txt")).is_none());
        assert!(super::resolve_safe_repo_path(repo.path(), &link).is_none());
        assert!(
            super::resolve_safe_repo_path(repo.path(), Path::new("../outside/secret.txt"))
                .is_none()
        );
        assert!(super::resolve_safe_repo_path(repo.path(), &secret).is_none());
    }
}
