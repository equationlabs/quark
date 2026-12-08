//! Minimalist workspace file tree respecting `.gitignore` with Git status badges.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use quark_git::FileGitStatus;

use crate::error::CoreError;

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

            let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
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

        // Sort deterministically: within the same parent, directories first, then alphabetical.
        nodes.sort_by(|a, b| {
            let a_parent = a.path.parent().unwrap_or_else(|| Path::new(""));
            let b_parent = b.path.parent().unwrap_or_else(|| Path::new(""));
            if a_parent == b_parent {
                b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name))
            } else {
                a.path.cmp(&b.path)
            }
        });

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
}
