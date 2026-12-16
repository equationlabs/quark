//! Local branch listing, safe checkout, and Git worktree discovery.

use std::fs;
use std::path::{Path, PathBuf};

use git2::build::CheckoutBuilder;
use git2::{BranchType, Repository, WorktreeLockStatus};

use crate::{GitError, read_branch_name};

/// A local Git branch in the current repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchEntry {
    /// Short branch name (e.g., `main`, `feat/switcher`).
    pub name: String,
    /// Whether this branch is currently checked out as `HEAD`.
    pub is_head: bool,
    /// Abbreviated 7-character commit OID at the branch tip, if available.
    pub last_commit_short: Option<String>,
}

/// A Git working tree (main repository or linked `git worktree`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeEntry {
    /// Worktree name (directory name for main worktree, or registered worktree name).
    pub name: String,
    /// Canonical filesystem path to the worktree root.
    pub path: PathBuf,
    /// Currently checked-out branch in this worktree, or `None` for detached/unborn `HEAD`.
    pub branch: Option<String>,
    /// Whether this is the primary repository worktree.
    pub is_main: bool,
    /// Whether this worktree matches the currently open workspace root.
    pub is_current: bool,
    /// Whether the linked worktree is locked via `git worktree lock`.
    pub is_locked: bool,
}

/// Lists all local branches in the repository containing `root`.
///
/// The active `HEAD` branch (if any) is sorted first, followed alphabetically.
pub fn list_local_branches(root: &Path) -> Result<Vec<BranchEntry>, GitError> {
    let repo = Repository::discover(root)?;
    let branches = repo
        .branches(Some(BranchType::Local))
        .map_err(GitError::BranchQuery)?;

    let mut entries = Vec::new();
    for item in branches {
        let (branch, _) = item.map_err(GitError::BranchQuery)?;
        let Some(name) = branch
            .name()
            .map_err(GitError::BranchQuery)?
            .map(str::to_owned)
        else {
            continue;
        };
        let is_head = branch.is_head();
        let last_commit_short = branch
            .get()
            .peel_to_commit()
            .ok()
            .map(|commit| commit.id().to_string().chars().take(7).collect());
        entries.push(BranchEntry {
            name,
            is_head,
            last_commit_short,
        });
    }

    entries.sort_by(|a, b| {
        b.is_head
            .cmp(&a.is_head)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

/// Safely checks out a local branch in the repository containing `root`.
///
/// Uses `git2`'s safe checkout strategy so uncommitted changes that would
/// conflict with the target branch are preserved and an error is returned.
pub fn checkout_local_branch(root: &Path, branch_name: &str) -> Result<(), GitError> {
    let repo = Repository::discover(root)?;
    let refname = format!("refs/heads/{branch_name}");
    let target = repo
        .revparse_single(&refname)
        .map_err(GitError::CheckoutError)?;

    let mut checkout = CheckoutBuilder::new();
    checkout.safe();
    repo.checkout_tree(&target, Some(&mut checkout))
        .map_err(GitError::CheckoutError)?;
    repo.set_head(&refname).map_err(GitError::CheckoutError)?;
    Ok(())
}

/// Lists the main worktree and any linked `git worktree` entries for `root`.
pub fn list_worktrees(root: &Path) -> Result<Vec<WorktreeEntry>, GitError> {
    let repo = Repository::discover(root)?;
    let current_workdir = repo
        .workdir()
        .map(|p| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()));

    let main_repo = if repo.is_worktree() {
        Repository::open(repo.commondir())?
    } else {
        repo
    };

    let mut entries = Vec::new();
    if let Some(main_workdir) = main_repo.workdir() {
        let canonical_main =
            fs::canonicalize(main_workdir).unwrap_or_else(|_| main_workdir.to_path_buf());
        let name = canonical_main
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("main")
            .to_owned();
        let branch = read_branch_name(&main_repo).ok().flatten();
        let is_current = current_workdir
            .as_ref()
            .is_some_and(|current| current == &canonical_main);
        entries.push(WorktreeEntry {
            name,
            path: canonical_main,
            branch,
            is_main: true,
            is_current,
            is_locked: false,
        });
    }

    let main_commondir = fs::canonicalize(main_repo.commondir())
        .unwrap_or_else(|_| main_repo.commondir().to_path_buf());
    let worktrees = main_repo.worktrees().map_err(GitError::WorktreeQuery)?;
    for wt_name in worktrees.iter() {
        let Some(wt_name) = wt_name.map_err(GitError::WorktreeQuery)? else {
            continue;
        };
        let Ok(wt) = main_repo.find_worktree(wt_name) else {
            continue;
        };
        if wt.validate().is_err() {
            continue;
        }
        let Ok(canonical_path) = fs::canonicalize(wt.path()) else {
            continue;
        };
        if !canonical_path.is_dir() {
            continue;
        }
        let Ok(wt_repo) = Repository::open(&canonical_path) else {
            continue;
        };
        let wt_commondir = fs::canonicalize(wt_repo.commondir())
            .unwrap_or_else(|_| wt_repo.commondir().to_path_buf());
        if wt_commondir != main_commondir {
            continue;
        }
        let is_locked = !matches!(wt.is_locked(), Ok(WorktreeLockStatus::Unlocked));
        let branch = read_branch_name(&wt_repo).ok().flatten();
        let is_current = current_workdir
            .as_ref()
            .is_some_and(|current| current == &canonical_path);
        entries.push(WorktreeEntry {
            name: wt_name.to_owned(),
            path: canonical_path,
            branch,
            is_main: false,
            is_current,
            is_locked,
        });
    }

    entries.sort_by(|a, b| {
        b.is_main
            .cmp(&a.is_main)
            .then_with(|| b.is_current.cmp(&a.is_current))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use git2::{IndexAddOption, ObjectFormat, Repository, RepositoryInitOptions, Signature};
    use tempfile::tempdir;

    use super::{checkout_local_branch, list_local_branches, list_worktrees};

    fn commit_file(repo: &Repository, dir: &Path, name: &str, content: &str, message: &str) {
        fs::write(dir.join(name), content).expect("write file");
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
    fn list_and_checkout_local_branches() {
        let dir = tempdir().expect("tempdir");
        let repo = Repository::init(dir.path()).expect("init repo");
        commit_file(&repo, dir.path(), "app.rs", "fn main() {}\n", "init");

        let head_commit = repo.head().expect("head").peel_to_commit().expect("commit");
        repo.branch("feat/switcher", &head_commit, false)
            .expect("create branch");

        let branches = list_local_branches(dir.path()).expect("list branches");
        assert_eq!(branches.len(), 2);
        assert!(branches[0].is_head);
        let initial_branch = branches[0].name.clone();
        assert_eq!(branches[1].name, "feat/switcher");
        assert!(!branches[1].is_head);
        assert!(branches[0].last_commit_short.is_some());

        checkout_local_branch(dir.path(), "feat/switcher").expect("checkout feat/switcher");
        let after = list_local_branches(dir.path()).expect("list after checkout");
        assert_eq!(after[0].name, "feat/switcher");
        assert!(after[0].is_head);

        checkout_local_branch(dir.path(), &initial_branch).expect("checkout back");
    }

    #[test]
    fn safe_checkout_rejects_conflicting_local_changes() {
        let dir = tempdir().expect("tempdir");
        let repo = Repository::init(dir.path()).expect("init repo");
        commit_file(&repo, dir.path(), "app.rs", "v1\n", "v1");

        let c1 = repo.head().expect("head").peel_to_commit().expect("c1");
        repo.branch("other", &c1, false).expect("create other");
        checkout_local_branch(dir.path(), "other").expect("checkout other");
        commit_file(&repo, dir.path(), "app.rs", "v2\n", "v2");

        // Switch back to initial branch, then modify app.rs locally so checkout to `other` conflicts.
        let initial = list_local_branches(dir.path())
            .expect("branches")
            .into_iter()
            .find(|b| b.name != "other")
            .expect("initial branch")
            .name;
        checkout_local_branch(dir.path(), &initial).expect("checkout initial");
        fs::write(dir.path().join("app.rs"), "dirty local edit\n").expect("dirty write");

        let err = checkout_local_branch(dir.path(), "other").expect_err("conflict must fail");
        assert!(err.to_string().contains("checkout"));
        assert_eq!(
            fs::read_to_string(dir.path().join("app.rs")).expect("read file"),
            "dirty local edit\n"
        );
    }

    #[test]
    fn list_worktrees_includes_main_and_linked_from_either_root() {
        let dir = tempdir().expect("tempdir");
        let main_dir = dir.path().join("main-repo");
        fs::create_dir_all(&main_dir).expect("mkdir main");
        let repo = Repository::init(&main_dir).expect("init repo");
        commit_file(&repo, &main_dir, "README.md", "# Quark\n", "init");

        let wt_dir = dir.path().join("wt-feature");
        repo.worktree("wt-feature", &wt_dir, None)
            .expect("create worktree");

        let from_main = list_worktrees(&main_dir).expect("list from main");
        assert_eq!(from_main.len(), 2);
        assert!(from_main[0].is_main);
        assert!(from_main[0].is_current);
        assert!(!from_main[1].is_main);
        assert!(!from_main[1].is_current);
        assert_eq!(from_main[1].name, "wt-feature");

        let from_wt = list_worktrees(&wt_dir).expect("list from worktree");
        assert_eq!(from_wt.len(), 2);
        assert!(from_wt[0].is_main);
        assert!(!from_wt[0].is_current);
        assert!(!from_wt[1].is_main);
        assert!(from_wt[1].is_current);
        assert_eq!(from_wt[1].branch.as_deref(), Some("wt-feature"));
    }

    #[test]
    fn sha256_repo_branches_work() {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.object_format(ObjectFormat::Sha256);
        let repo = Repository::init_opts(dir.path(), &opts).expect("init sha256 repo");
        commit_file(&repo, dir.path(), "main.rs", "fn main() {}\n", "init");

        let branches = list_local_branches(dir.path()).expect("list sha256 branches");
        assert_eq!(branches.len(), 1);
        assert!(branches[0].is_head);
    }
}
