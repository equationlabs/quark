//! Staging, unstaging, and quick-commit operations for local Git repositories.

use std::path::Path;

use git2::{ErrorCode, IndexAddOption, ObjectType, Repository};

use crate::GitError;

/// Summary of a newly created Git commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitResult {
    pub oid: String,
    pub short_oid: String,
    pub summary: String,
}

/// Stages a single repository-relative file (handling additions, modifications, and deletions).
pub fn stage_file(root: &Path, rel_path: &Path) -> Result<(), GitError> {
    if rel_path.as_os_str().is_empty() || rel_path.is_absolute() {
        return Err(GitError::InvalidPath);
    }

    let repo = Repository::discover(root).map_err(GitError::OpenRepository)?;
    let workdir = repo.workdir().ok_or(GitError::InvalidPath)?;
    let mut index = repo.index().map_err(GitError::StageError)?;

    if workdir.join(rel_path).exists() {
        index.add_path(rel_path).map_err(GitError::StageError)?;
    } else {
        index.remove_path(rel_path).map_err(GitError::StageError)?;
    }

    index.write().map_err(GitError::StageError)?;
    Ok(())
}

/// Unstages a single repository-relative file back to `HEAD` (or removes it from the index on unborn `HEAD`).
pub fn unstage_file(root: &Path, rel_path: &Path) -> Result<(), GitError> {
    if rel_path.as_os_str().is_empty() || rel_path.is_absolute() {
        return Err(GitError::InvalidPath);
    }

    let repo = Repository::discover(root).map_err(GitError::OpenRepository)?;
    if let Ok(head) = repo.head()
        && let Ok(target) = head.peel(ObjectType::Commit)
    {
        repo.reset_default(Some(&target), [rel_path])
            .map_err(GitError::StageError)?;
        return Ok(());
    }

    let mut index = repo.index().map_err(GitError::StageError)?;
    match index.remove_path(rel_path) {
        Ok(()) => {}
        Err(err) if err.code() == ErrorCode::NotFound => {}
        Err(err) => return Err(GitError::StageError(err)),
    }
    index.write().map_err(GitError::StageError)?;
    Ok(())
}

/// Stages all modified, untracked, and deleted files in the working tree.
pub fn stage_all(root: &Path) -> Result<(), GitError> {
    let repo = Repository::discover(root).map_err(GitError::OpenRepository)?;
    let mut index = repo.index().map_err(GitError::StageError)?;

    index
        .add_all(["*"], IndexAddOption::DEFAULT, None)
        .map_err(GitError::StageError)?;
    index
        .update_all(["*"], None)
        .map_err(GitError::StageError)?;
    index.write().map_err(GitError::StageError)?;
    Ok(())
}

/// Unstages all staged changes back to `HEAD` (or clears the index on unborn `HEAD`).
pub fn unstage_all(root: &Path) -> Result<(), GitError> {
    let repo = Repository::discover(root).map_err(GitError::OpenRepository)?;
    if let Ok(head) = repo.head()
        && let Ok(target) = head.peel(ObjectType::Commit)
    {
        repo.reset_default(Some(&target), ["*"])
            .map_err(GitError::StageError)?;
        return Ok(());
    }

    let mut index = repo.index().map_err(GitError::StageError)?;
    index.clear().map_err(GitError::StageError)?;
    index.write().map_err(GitError::StageError)?;
    Ok(())
}

/// Discards all local (staged and unstaged) changes for a single repository-relative file.
///
/// Untracked files are removed from the working tree; tracked files are restored to `HEAD`.
pub fn discard_file_changes(root: &Path, rel_path: &Path) -> Result<(), GitError> {
    if rel_path.as_os_str().is_empty() || rel_path.is_absolute() {
        return Err(GitError::InvalidPath);
    }

    let repo = Repository::discover(root).map_err(GitError::OpenRepository)?;
    let workdir = repo.workdir().ok_or(GitError::InvalidPath)?;
    let status = repo.status_file(rel_path).map_err(GitError::StatusQuery)?;

    if status.contains(git2::Status::WT_NEW)
        && !status.intersects(
            git2::Status::INDEX_NEW
                | git2::Status::INDEX_MODIFIED
                | git2::Status::INDEX_DELETED
                | git2::Status::INDEX_RENAMED
                | git2::Status::INDEX_TYPECHANGE,
        )
    {
        let abs = workdir.join(rel_path);
        if abs.exists() {
            std::fs::remove_file(&abs)
                .map_err(|err| GitError::CheckoutError(git2::Error::from_str(&err.to_string())))?;
        }
        return Ok(());
    }

    if let Ok(head) = repo.head()
        && let Ok(target) = head.peel(ObjectType::Commit)
    {
        repo.reset_default(Some(&target), [rel_path])
            .map_err(GitError::StageError)?;
        let mut checkout = git2::build::CheckoutBuilder::new();
        checkout.force().path(rel_path);
        repo.checkout_index(None, Some(&mut checkout))
            .map_err(GitError::CheckoutError)?;
        return Ok(());
    }

    // Unborn HEAD: remove from index and working tree.
    let mut index = repo.index().map_err(GitError::StageError)?;
    match index.remove_path(rel_path) {
        Ok(()) => {}
        Err(err) if err.code() == ErrorCode::NotFound => {}
        Err(err) => return Err(GitError::StageError(err)),
    }
    index.write().map_err(GitError::StageError)?;
    let abs = workdir.join(rel_path);
    if abs.exists() {
        std::fs::remove_file(&abs)
            .map_err(|err| GitError::CheckoutError(git2::Error::from_str(&err.to_string())))?;
    }
    Ok(())
}

/// Commits currently staged changes in the index with `message`.
pub fn commit_staged(root: &Path, message: &str) -> Result<CommitResult, GitError> {
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(GitError::EmptyCommitMessage);
    }

    let repo = Repository::discover(root).map_err(GitError::OpenRepository)?;
    let mut index = repo.index().map_err(GitError::CommitError)?;

    let head_commit = repo.head().ok().and_then(|h| h.peel_to_commit().ok());
    let head_tree = head_commit.as_ref().and_then(|c| c.tree().ok());

    let staged_diff = repo
        .diff_tree_to_index(head_tree.as_ref(), Some(&index), None)
        .map_err(GitError::CommitError)?;
    if staged_diff.deltas().len() == 0 {
        return Err(GitError::NothingStaged);
    }

    let signature = repo.signature().map_err(|err| {
        GitError::MissingSignature(format!(
            "configure git user.name and user.email before committing: {err}"
        ))
    })?;

    let tree_id = index.write_tree().map_err(GitError::CommitError)?;
    let tree = repo.find_tree(tree_id).map_err(GitError::CommitError)?;

    let parents: Vec<&git2::Commit<'_>> = head_commit.iter().collect();
    let oid = repo
        .commit(
            Some("HEAD"),
            &signature,
            &signature,
            trimmed,
            &tree,
            &parents,
        )
        .map_err(GitError::CommitError)?;

    let oid_str = oid.to_string();
    let short_oid: String = oid_str.chars().take(7).collect();
    let summary = trimmed.lines().next().unwrap_or(trimmed).to_owned();

    Ok(CommitResult {
        oid: oid_str,
        short_oid,
        summary,
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use git2::{ObjectFormat, Repository, RepositoryInitOptions};
    use tempfile::tempdir;

    use super::{
        commit_staged, discard_file_changes, stage_all, stage_file, unstage_all, unstage_file,
    };
    use crate::{GitError, inspect_repo};

    fn configure_test_identity(repo: &Repository) {
        let mut config = repo.config().expect("open repo config");
        config
            .set_str("user.name", "Quark Test")
            .expect("set user.name");
        config
            .set_str("user.email", "test@equationlabs.io")
            .expect("set user.email");
    }

    fn run_stage_unstage_commit_flow(object_format: ObjectFormat) {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main").object_format(object_format);
        let repo = Repository::init_opts(dir.path(), &opts).expect("init repo");
        configure_test_identity(&repo);

        // Unborn repo: stage and create initial commit
        fs::write(dir.path().join("a.txt"), "one\n").expect("write a.txt");
        fs::write(dir.path().join("b.txt"), "two\n").expect("write b.txt");

        assert!(matches!(
            commit_staged(dir.path(), "   "),
            Err(GitError::EmptyCommitMessage)
        ));
        assert!(matches!(
            commit_staged(dir.path(), "initial"),
            Err(GitError::NothingStaged)
        ));

        stage_file(dir.path(), Path::new("a.txt")).expect("stage a.txt");
        let snap = inspect_repo(dir.path()).unwrap().unwrap();
        assert!(snap.staged_paths.contains(Path::new("a.txt")));
        assert!(!snap.staged_paths.contains(Path::new("b.txt")));
        assert!(snap.unstaged_paths.contains(Path::new("b.txt")));

        unstage_file(dir.path(), Path::new("a.txt")).expect("unstage a.txt");
        let snap = inspect_repo(dir.path()).unwrap().unwrap();
        assert!(!snap.staged_paths.contains(Path::new("a.txt")));

        stage_all(dir.path()).expect("stage all");
        let initial = commit_staged(dir.path(), "feat: initial commit\n\nbody").expect("commit");
        assert_eq!(initial.short_oid.len(), 7);
        assert_eq!(initial.summary, "feat: initial commit");

        // Modify a.txt, delete b.txt, add c.txt
        fs::write(dir.path().join("a.txt"), "one-v2\n").expect("modify a.txt");
        fs::remove_file(dir.path().join("b.txt")).expect("delete b.txt");
        fs::write(dir.path().join("c.txt"), "three\n").expect("write c.txt");

        stage_file(dir.path(), Path::new("a.txt")).expect("stage modified a.txt");
        fs::write(dir.path().join("a.txt"), "one-v3\n").expect("modify a.txt again");

        let snap = inspect_repo(dir.path()).unwrap().unwrap();
        assert!(snap.staged_paths.contains(Path::new("a.txt")));
        assert!(snap.unstaged_paths.contains(Path::new("a.txt")));

        unstage_all(dir.path()).expect("unstage all");
        let snap = inspect_repo(dir.path()).unwrap().unwrap();
        assert!(snap.staged_paths.is_empty());

        stage_all(dir.path()).expect("stage all including deletion");
        let second = commit_staged(dir.path(), "chore: update files").expect("second commit");
        assert_eq!(second.summary, "chore: update files");

        let snap = inspect_repo(dir.path()).unwrap().unwrap();
        assert!(snap.statuses.is_empty());
        assert!(snap.staged_paths.is_empty());
        assert!(snap.unstaged_paths.is_empty());
    }

    #[test]
    fn stage_unstage_and_commit_in_sha1_repo() {
        run_stage_unstage_commit_flow(ObjectFormat::Sha1);
    }

    #[test]
    fn stage_unstage_and_commit_in_sha256_repo() {
        run_stage_unstage_commit_flow(ObjectFormat::Sha256);
    }

    #[test]
    fn invalid_paths_are_rejected() {
        let dir = tempdir().expect("tempdir");
        let _repo = Repository::init(dir.path()).expect("init repo");
        for bad in [Path::new(""), Path::new("/abs/path.txt")] {
            assert!(matches!(
                stage_file(dir.path(), bad),
                Err(GitError::InvalidPath)
            ));
            assert!(matches!(
                unstage_file(dir.path(), bad),
                Err(GitError::InvalidPath)
            ));
            assert!(matches!(
                discard_file_changes(dir.path(), bad),
                Err(GitError::InvalidPath)
            ));
        }
    }

    #[test]
    fn discard_file_changes_restores_tracked_and_removes_untracked_and_unborn() {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main");
        let repo = Repository::init_opts(dir.path(), &opts).expect("init repo");
        configure_test_identity(&repo);

        // Unborn HEAD: staged file is removed from index and disk.
        let unborn = dir.path().join("unborn.txt");
        fs::write(&unborn, "temp\n").expect("write unborn");
        stage_file(dir.path(), Path::new("unborn.txt")).expect("stage unborn");
        discard_file_changes(dir.path(), Path::new("unborn.txt")).expect("discard unborn");
        assert!(!unborn.exists());
        assert!(
            inspect_repo(dir.path())
                .unwrap()
                .unwrap()
                .statuses
                .is_empty()
        );

        // Create initial commit with tracked.txt.
        let tracked = dir.path().join("tracked.txt");
        fs::write(&tracked, "original\n").expect("write tracked");
        stage_file(dir.path(), Path::new("tracked.txt")).expect("stage tracked");
        commit_staged(dir.path(), "initial").expect("initial commit");

        // Modify + stage + modify again, then discard -> restored to HEAD.
        fs::write(&tracked, "staged-v2\n").expect("modify tracked");
        stage_file(dir.path(), Path::new("tracked.txt")).expect("stage modified");
        fs::write(&tracked, "unstaged-v3\n").expect("modify tracked again");
        discard_file_changes(dir.path(), Path::new("tracked.txt")).expect("discard tracked");
        assert_eq!(fs::read_to_string(&tracked).unwrap(), "original\n");

        // Untracked file -> removed from working tree.
        let untracked = dir.path().join("scratch.txt");
        fs::write(&untracked, "junk\n").expect("write untracked");
        discard_file_changes(dir.path(), Path::new("scratch.txt")).expect("discard untracked");
        assert!(!untracked.exists());
        assert!(
            inspect_repo(dir.path())
                .unwrap()
                .unwrap()
                .statuses
                .is_empty()
        );
    }
}
