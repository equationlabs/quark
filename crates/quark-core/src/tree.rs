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
    /// `true` if this entry is ignored by `.gitignore` / global gitignore / `.git/info/exclude`.
    pub is_ignored: bool,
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
    /// Scans `root` including ignored entries sitting inside non-ignored directories.
    ///
    /// Non-ignored directories are walked recursively; gitignored directories are listed
    /// without recursing into them so large ignored trees (e.g. `target/`, `node_modules/`)
    /// do not slow down workspace scans. Use [`Self::scan_with_expanded`] to lazily load
    /// direct children of expanded ignored directories.
    pub fn scan(
        root: &Path,
        statuses: &BTreeMap<PathBuf, FileGitStatus>,
    ) -> Result<Self, CoreError> {
        Self::scan_with_expanded(root, statuses, &HashSet::new())
    }

    /// Scans `root` including gitignored entries in non-ignored directories and the direct
    /// children of any directory present in `expanded_dirs`.
    pub fn scan_with_expanded(
        root: &Path,
        statuses: &BTreeMap<PathBuf, FileGitStatus>,
        expanded_dirs: &HashSet<PathBuf>,
    ) -> Result<Self, CoreError> {
        let mut nodes = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let mut non_ignored_dirs: Vec<PathBuf> = vec![PathBuf::new()];
        let mut non_ignored_dir_set: HashSet<PathBuf> = HashSet::new();
        non_ignored_dir_set.insert(PathBuf::new());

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
            let rel_buf = rel.to_path_buf();
            let is_dir = file_type.is_dir();
            if is_dir {
                non_ignored_dir_set.insert(rel_buf.clone());
                non_ignored_dirs.push(rel_buf.clone());
            }
            seen.insert(rel_buf.clone());

            let depth = rel.components().count().saturating_sub(1);
            let name = entry.file_name().to_string_lossy().into_owned();
            let git_status = if is_dir {
                None
            } else {
                statuses.get(rel).copied()
            };

            nodes.push(FileNode {
                path: rel_buf,
                name,
                is_dir,
                depth,
                git_status,
                is_ignored: false,
            });
        }

        // Surface ignored files & folders directly inside non-ignored directories.
        for dir_rel in &non_ignored_dirs {
            append_ignored_children(root, dir_rel, statuses, &mut seen, &mut nodes);
        }

        // Lazily expand direct children of any currently expanded ignored directory.
        for dir_rel in expanded_dirs {
            if dir_rel.as_os_str().is_empty() || non_ignored_dir_set.contains(dir_rel) {
                continue;
            }
            if resolve_safe_repo_path(root, dir_rel).is_none() {
                continue;
            }
            append_ignored_children(root, dir_rel, statuses, &mut seen, &mut nodes);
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

fn append_ignored_children(
    root: &Path,
    dir_rel: &Path,
    statuses: &BTreeMap<PathBuf, FileGitStatus>,
    seen: &mut HashSet<PathBuf>,
    nodes: &mut Vec<FileNode>,
) {
    let abs_dir = if dir_rel.as_os_str().is_empty() {
        root.to_path_buf()
    } else {
        root.join(dir_rel)
    };
    let Ok(read_dir) = fs::read_dir(&abs_dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let file_name = entry.file_name();
        if file_name == ".git" {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let rel = if dir_rel.as_os_str().is_empty() {
            PathBuf::from(&file_name)
        } else {
            dir_rel.join(&file_name)
        };
        if !seen.insert(rel.clone()) {
            continue;
        }
        let is_dir = file_type.is_dir();
        let depth = rel.components().count().saturating_sub(1);
        let name = file_name.to_string_lossy().into_owned();
        let git_status = if is_dir {
            None
        } else {
            statuses.get(&rel).copied()
        };
        nodes.push(FileNode {
            path: rel,
            name,
            is_dir,
            depth,
            git_status,
            is_ignored: true,
        });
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
    fn scan_includes_ignored_entries_excludes_dot_git_and_expands_lazily() {
        let dir = tempdir().expect("tempdir");
        fs::create_dir_all(dir.path().join(".git/objects")).expect("create .git");
        fs::create_dir_all(dir.path().join("src/nested")).expect("create src/nested");
        fs::create_dir_all(dir.path().join("target/debug")).expect("create target/debug");
        fs::write(dir.path().join(".gitignore"), "target/\nROADMAP.md\n")
            .expect("write .gitignore");
        fs::write(dir.path().join("src/main.rs"), "fn main() {}").expect("write main.rs");
        fs::write(dir.path().join("src/nested/mod.rs"), "// mod").expect("write mod.rs");
        fs::write(dir.path().join("target/ignored.txt"), "ignored").expect("write ignored");
        fs::write(dir.path().join("target/debug/deep.o"), "deep").expect("write deep");
        fs::write(dir.path().join("ROADMAP.md"), "# Roadmap").expect("write ROADMAP");
        fs::write(dir.path().join("README.md"), "# Quark").expect("write README");

        let mut statuses = BTreeMap::new();
        statuses.insert(PathBuf::from("src/nested/mod.rs"), FileGitStatus::Modified);

        let tree = FileTree::scan(dir.path(), &statuses).expect("scan file tree");
        let paths: Vec<PathBuf> = tree.nodes.iter().map(|n| n.path.clone()).collect();

        assert!(!paths.iter().any(|p| p.starts_with(".git")));
        assert!(paths.contains(&PathBuf::from("src/main.rs")));
        assert!(paths.contains(&PathBuf::from("src/nested/mod.rs")));
        assert!(paths.contains(&PathBuf::from("ROADMAP.md")));
        assert!(paths.contains(&PathBuf::from("target")));
        // Collapsed ignored dir should not recurse into its contents by default.
        assert!(!paths.contains(&PathBuf::from("target/ignored.txt")));
        assert!(!paths.contains(&PathBuf::from("target/debug/deep.o")));

        let roadmap = tree
            .nodes
            .iter()
            .find(|n| n.path == std::path::Path::new("ROADMAP.md"))
            .expect("roadmap node");
        assert!(roadmap.is_ignored);
        let target_dir = tree
            .nodes
            .iter()
            .find(|n| n.path == std::path::Path::new("target"))
            .expect("target node");
        assert!(target_dir.is_ignored);
        let readme = tree
            .nodes
            .iter()
            .find(|n| n.path == std::path::Path::new("README.md"))
            .expect("readme node");
        assert!(!readme.is_ignored);

        // Expanding `target` lazily loads its direct children without deep recursion.
        let mut expanded = std::collections::HashSet::new();
        expanded.insert(PathBuf::from("target"));
        let expanded_tree =
            FileTree::scan_with_expanded(dir.path(), &statuses, &expanded).expect("expanded tree");
        let expanded_paths: Vec<PathBuf> =
            expanded_tree.nodes.iter().map(|n| n.path.clone()).collect();
        assert!(expanded_paths.contains(&PathBuf::from("target/ignored.txt")));
        assert!(expanded_paths.contains(&PathBuf::from("target/debug")));
        assert!(!expanded_paths.contains(&PathBuf::from("target/debug/deep.o")));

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
