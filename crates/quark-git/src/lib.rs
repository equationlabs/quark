//! Git repository inspection for Quark.
//!
//! Supports both SHA-1 and SHA-256 object-format repositories via `git2`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use git2::{ErrorCode, Repository, Status, StatusOptions};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod branch;
pub mod commit;
pub mod diff;

pub use branch::{
    BranchEntry, WorktreeEntry, checkout_local_branch, list_local_branches, list_worktrees,
};
pub use commit::{
    CommitResult, commit_staged, discard_file_changes, stage_all, stage_file, unstage_all,
    unstage_file,
};
pub use diff::{
    DiffHunk, DiffLine, DiffLineKind, DiffTarget, FileDiff, MAX_DIFF_LINES_PER_FILE, compute_diff,
    detect_base_branch,
};

/// Errors returned while inspecting a Git repository.
#[derive(Debug, Error)]
pub enum GitError {
    /// Failed to open the repository at the given path.
    #[error("failed to open git repository: {0}")]
    OpenRepository(#[from] git2::Error),

    /// Failed to query working-tree/index status.
    #[error("failed to query git status: {0}")]
    StatusQuery(git2::Error),

    /// Failed to compute repository diff.
    #[error("failed to compute git diff: {0}")]
    DiffQuery(git2::Error),

    /// Failed to inspect current HEAD / branch.
    #[error("failed to query git branch: {0}")]
    BranchQuery(git2::Error),

    /// Repository path entry was not valid UTF-8 or lacked a workdir.
    #[error("repository entry has an invalid path")]
    InvalidPath,

    /// Failed to stage or unstage changes in the index.
    #[error("failed to update git index: {0}")]
    StageError(git2::Error),

    /// Failed to create a Git commit.
    #[error("failed to create git commit: {0}")]
    CommitError(git2::Error),

    /// Commit message was empty or whitespace-only.
    #[error("commit message cannot be empty")]
    EmptyCommitMessage,

    /// No staged changes were present in the index.
    #[error("no staged changes to commit")]
    NothingStaged,

    /// Git author/committer signature could not be resolved.
    #[error("{0}")]
    MissingSignature(String),

    /// Failed to checkout a Git branch or target revision.
    #[error("failed to checkout git branch: {0}")]
    CheckoutError(git2::Error),

    /// Failed to query Git worktrees.
    #[error("failed to query git worktrees: {0}")]
    WorktreeQuery(git2::Error),
}

/// Normalized Git status for a file in the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileGitStatus {
    /// Modified in working tree or index.
    Modified,
    /// Newly staged in index.
    Added,
    /// Deleted in working tree or index.
    Deleted,
    /// Untracked file in working tree.
    Untracked,
    /// Renamed in index or working tree.
    Renamed,
    /// Merge conflict.
    Conflicted,
}

impl FileGitStatus {
    /// Returns the short single-character badge used in the Quark file tree.
    #[must_use]
    pub const fn badge(self) -> &'static str {
        match self {
            Self::Modified => "M",
            Self::Added => "A",
            Self::Deleted => "D",
            Self::Untracked => "?",
            Self::Renamed => "R",
            Self::Conflicted => "!",
        }
    }
}

/// Point-in-time snapshot of a repository's branch and file statuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSnapshot {
    /// Active branch name, or `None` for detached HEAD or an unborn repository.
    pub branch: Option<String>,
    /// Map of repository-relative file paths to their Git status.
    pub statuses: BTreeMap<PathBuf, FileGitStatus>,
    /// Repository-relative paths that have staged changes in the index.
    pub staged_paths: BTreeSet<PathBuf>,
    /// Repository-relative paths that have unstaged changes in the working tree.
    pub unstaged_paths: BTreeSet<PathBuf>,
}

/// Inspects `root` for Git status and current branch.
///
/// Returns `Ok(None)` when `root` is not inside a Git repository.
pub fn inspect_repo(root: &Path) -> Result<Option<RepoSnapshot>, GitError> {
    let repo = match Repository::discover(root) {
        Ok(repo) => repo,
        Err(err) if err.code() == ErrorCode::NotFound => return Ok(None),
        Err(err) => return Err(GitError::OpenRepository(err)),
    };

    let branch = read_branch_name(&repo)?;

    let mut opts = StatusOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .renames_head_to_index(true);

    let entries = repo
        .statuses(Some(&mut opts))
        .map_err(GitError::StatusQuery)?;
    let mut statuses = BTreeMap::new();
    let mut staged_paths = BTreeSet::new();
    let mut unstaged_paths = BTreeSet::new();

    for entry in entries.iter() {
        let rel_path = entry.path().map_err(|_| GitError::InvalidPath)?;
        let status = entry.status();
        let path_buf = PathBuf::from(rel_path);
        if is_staged_status(status) {
            staged_paths.insert(path_buf.clone());
        }
        if is_unstaged_status(status) {
            unstaged_paths.insert(path_buf.clone());
        }
        if let Some(mapped) = map_status(status) {
            statuses.insert(path_buf, mapped);
        }
    }

    Ok(Some(RepoSnapshot {
        branch,
        statuses,
        staged_paths,
        unstaged_paths,
    }))
}

/// Inspects `root` and returns the configured Git remote URL, preferring `origin`
/// and falling back to the first configured remote.
///
/// Returns `Ok(None)` when `root` is not inside a Git repository or has no remotes.
pub fn detect_remote_url(root: &Path) -> Result<Option<String>, GitError> {
    let repo = match Repository::discover(root) {
        Ok(repo) => repo,
        Err(err) if err.code() == ErrorCode::NotFound => return Ok(None),
        Err(err) => return Err(GitError::OpenRepository(err)),
    };

    if let Ok(origin) = repo.find_remote("origin") {
        return Ok(origin
            .url()
            .ok()
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(str::to_owned));
    }

    let remotes = repo.remotes().map_err(GitError::OpenRepository)?;
    for idx in 0..remotes.len() {
        if let Ok(Some(name)) = remotes.get(idx)
            && let Ok(remote) = repo.find_remote(name)
            && let Some(url) = remote.url().ok().map(str::trim).filter(|u| !u.is_empty())
        {
            return Ok(Some(url.to_owned()));
        }
    }

    Ok(None)
}

fn is_staged_status(status: Status) -> bool {
    status.is_index_new()
        || status.is_index_modified()
        || status.is_index_deleted()
        || status.is_index_renamed()
        || status.is_index_typechange()
}

fn is_unstaged_status(status: Status) -> bool {
    status.is_wt_new()
        || status.is_wt_modified()
        || status.is_wt_deleted()
        || status.is_wt_renamed()
        || status.is_wt_typechange()
        || status.is_conflicted()
}

fn read_branch_name(repo: &Repository) -> Result<Option<String>, GitError> {
    match repo.head() {
        Ok(head) => {
            if !head.is_branch() {
                return Ok(None);
            }
            Ok(Some(
                head.shorthand().map_err(GitError::BranchQuery)?.to_owned(),
            ))
        }
        Err(err) if err.code() == ErrorCode::UnbornBranch || err.code() == ErrorCode::NotFound => {
            Ok(None)
        }
        Err(err) => Err(GitError::BranchQuery(err)),
    }
}

fn map_status(status: Status) -> Option<FileGitStatus> {
    if status.is_conflicted() {
        Some(FileGitStatus::Conflicted)
    } else if status.is_wt_deleted() || status.is_index_deleted() {
        Some(FileGitStatus::Deleted)
    } else if status.is_wt_renamed() || status.is_index_renamed() {
        Some(FileGitStatus::Renamed)
    } else if status.is_index_new() {
        Some(FileGitStatus::Added)
    } else if status.is_wt_modified()
        || status.is_index_modified()
        || status.is_wt_typechange()
        || status.is_index_typechange()
    {
        Some(FileGitStatus::Modified)
    } else if status.is_wt_new() {
        Some(FileGitStatus::Untracked)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use git2::{IndexAddOption, ObjectFormat, Repository, RepositoryInitOptions, Signature};
    use tempfile::tempdir;

    use super::{FileGitStatus, detect_remote_url, inspect_repo};

    fn commit_all(repo: &Repository, message: &str) {
        let mut index = repo.index().expect("open index");
        index
            .add_all(["*"].iter(), IndexAddOption::DEFAULT, None)
            .expect("stage files");
        index.write().expect("write index");

        let tree_id = index.write_tree().expect("write tree");
        let tree = repo.find_tree(tree_id).expect("find tree");
        let sig = Signature::now("Quark Test", "test@equationlabs.io").expect("signature");

        let parents = match repo.head() {
            Ok(head) => vec![head.peel_to_commit().expect("peel head")],
            Err(_) => Vec::new(),
        };
        let parent_refs: Vec<&git2::Commit<'_>> = parents.iter().collect();

        repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parent_refs)
            .expect("commit");
    }

    #[test]
    fn non_git_directory_returns_none() {
        let dir = tempdir().expect("tempdir");
        let result = inspect_repo(dir.path()).expect("inspect non-git dir");
        assert!(result.is_none());
    }

    #[test]
    fn empty_unborn_repo_reports_untracked_and_no_branch() {
        let dir = tempdir().expect("tempdir");
        let _repo = Repository::init(dir.path()).expect("init repo");
        fs::write(dir.path().join("hello.txt"), "hello").expect("write file");

        let snapshot = inspect_repo(dir.path())
            .expect("inspect unborn repo")
            .expect("expected repo snapshot");

        assert_eq!(snapshot.branch, None);
        assert_eq!(
            snapshot.statuses.get(Path::new("hello.txt")),
            Some(&FileGitStatus::Untracked)
        );
    }

    #[test]
    fn sha1_repo_reports_branch_and_all_status_variants() {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main").expect("initial_head");
        let repo = Repository::init_opts(dir.path(), &opts).expect("init sha1 repo");

        fs::write(dir.path().join("mod.rs"), "v1\n").expect("write mod.rs");
        fs::write(dir.path().join("del.rs"), "gone\n").expect("write del.rs");
        commit_all(&repo, "initial commit");

        // Modified in working tree
        fs::write(dir.path().join("mod.rs"), "v2\n").expect("modify mod.rs");
        // Deleted in working tree
        fs::remove_file(dir.path().join("del.rs")).expect("remove del.rs");
        // Added (staged)
        fs::write(dir.path().join("added.rs"), "new\n").expect("write added.rs");
        let mut index = repo.index().expect("open index");
        index
            .add_path(Path::new("added.rs"))
            .expect("stage added.rs");
        index.write().expect("write index");
        // Untracked
        fs::write(dir.path().join("untracked.rs"), "?\n").expect("write untracked.rs");

        let snapshot = inspect_repo(dir.path())
            .expect("inspect sha1 repo")
            .expect("expected repo snapshot");

        assert_eq!(snapshot.branch.as_deref(), Some("main"));
        assert_eq!(
            snapshot.statuses.get(Path::new("mod.rs")),
            Some(&FileGitStatus::Modified)
        );
        assert_eq!(
            snapshot.statuses.get(Path::new("del.rs")),
            Some(&FileGitStatus::Deleted)
        );
        assert_eq!(
            snapshot.statuses.get(Path::new("added.rs")),
            Some(&FileGitStatus::Added)
        );
        assert_eq!(
            snapshot.statuses.get(Path::new("untracked.rs")),
            Some(&FileGitStatus::Untracked)
        );
    }

    #[test]
    fn sha256_repo_is_supported() {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main").expect("initial_head");
        opts.object_format(ObjectFormat::Sha256);
        let repo = Repository::init_opts(dir.path(), &opts).expect("init sha256 repo");

        fs::write(dir.path().join("lib.rs"), "pub fn a() {}\n").expect("write lib.rs");
        commit_all(&repo, "initial sha256 commit");

        fs::write(dir.path().join("lib.rs"), "pub fn b() {}\n").expect("modify lib.rs");
        fs::write(dir.path().join("extra.rs"), "// extra\n").expect("write extra.rs");

        let snapshot = inspect_repo(dir.path())
            .expect("inspect sha256 repo")
            .expect("expected repo snapshot");

        assert_eq!(snapshot.branch.as_deref(), Some("main"));
        assert_eq!(
            snapshot.statuses.get(Path::new("lib.rs")),
            Some(&FileGitStatus::Modified)
        );
        assert_eq!(
            snapshot.statuses.get(Path::new("extra.rs")),
            Some(&FileGitStatus::Untracked)
        );
    }

    #[test]
    fn detect_remote_url_handles_non_git_no_remotes_origin_and_fallback() {
        let non_git = tempdir().expect("non-git tempdir");
        assert_eq!(detect_remote_url(non_git.path()).unwrap(), None);

        let dir = tempdir().expect("git tempdir");
        let repo = Repository::init(dir.path()).expect("init repo");
        assert_eq!(detect_remote_url(dir.path()).unwrap(), None);

        repo.remote("upstream", "https://gitlab.com/group/sub/project.git")
            .expect("add upstream");
        assert_eq!(
            detect_remote_url(dir.path()).unwrap().as_deref(),
            Some("https://gitlab.com/group/sub/project.git")
        );

        repo.remote("origin", "git@github.com:equationlabs/quark.git")
            .expect("add origin");
        assert_eq!(
            detect_remote_url(dir.path()).unwrap().as_deref(),
            Some("git@github.com:equationlabs/quark.git")
        );
    }
}
