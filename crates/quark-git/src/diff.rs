//! Structured Git diff engine for working tree and base-branch comparisons.

use std::path::{Path, PathBuf};

use git2::{Delta, Diff, DiffOptions, ErrorCode, Patch, Repository};

use crate::{FileGitStatus, GitError};

/// Maximum number of diff lines rendered per file to keep UI responsive.
pub const MAX_DIFF_LINES_PER_FILE: usize = 2_000;

/// Target comparison mode for [`compute_diff`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffTarget {
    /// Working tree + staged index against `HEAD` (including untracked files).
    WorkingTree,
    /// Working tree + staged index against the merge-base with the given branch.
    BaseBranch(String),
}

/// Kind of a single line inside a [`DiffHunk`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Addition,
    Deletion,
}

/// Single line inside a diff hunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old_lineno: Option<u32>,
    pub new_lineno: Option<u32>,
    pub content: String,
}

/// Contiguous diff hunk (`@@ -a,b +c,d @@`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub lines: Vec<DiffLine>,
}

/// Structured diff for a single changed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    pub path: PathBuf,
    pub status: FileGitStatus,
    pub is_binary: bool,
    pub truncated: bool,
    pub additions: usize,
    pub deletions: usize,
    pub hunks: Vec<DiffHunk>,
}

/// Auto-detects a common base branch (`main`, `master`, `develop`, or `origin/*`).
#[must_use]
pub fn detect_base_branch(root: &Path) -> Option<String> {
    let repo = Repository::discover(root).ok()?;
    for candidate in [
        "main",
        "master",
        "develop",
        "origin/main",
        "origin/master",
        "origin/develop",
    ] {
        if repo.revparse_single(candidate).is_ok() {
            return Some(candidate.to_owned());
        }
    }
    None
}

/// Computes structured file diffs for `root` under the requested [`DiffTarget`].
pub fn compute_diff(root: &Path, target: &DiffTarget) -> Result<Vec<FileDiff>, GitError> {
    let repo = match Repository::discover(root) {
        Ok(repo) => repo,
        Err(err) if err.code() == ErrorCode::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(GitError::OpenRepository(err)),
    };

    const MAX_DIFF_FILE_BYTES: i64 = 5 * 1024 * 1024;
    let mut opts = DiffOptions::new();
    opts.include_untracked(true)
        .recurse_untracked_dirs(true)
        .show_untracked_content(true)
        .max_size(MAX_DIFF_FILE_BYTES);

    let diff = match target {
        DiffTarget::WorkingTree => {
            let head_tree = repo.head().ok().and_then(|h| h.peel_to_tree().ok());
            repo.diff_tree_to_workdir_with_index(head_tree.as_ref(), Some(&mut opts))
                .map_err(GitError::DiffQuery)?
        }
        DiffTarget::BaseBranch(branch_name) => {
            let base_obj = repo
                .revparse_single(branch_name)
                .map_err(GitError::BranchQuery)?;
            let base_commit = base_obj.peel_to_commit().map_err(GitError::BranchQuery)?;
            let compare_commit = match repo.head().ok().and_then(|h| h.peel_to_commit().ok()) {
                Some(head_commit) => repo
                    .merge_base(head_commit.id(), base_commit.id())
                    .ok()
                    .and_then(|oid| repo.find_commit(oid).ok())
                    .unwrap_or(base_commit),
                None => base_commit,
            };
            let base_tree = compare_commit.tree().map_err(GitError::DiffQuery)?;
            repo.diff_tree_to_workdir_with_index(Some(&base_tree), Some(&mut opts))
                .map_err(GitError::DiffQuery)?
        }
    };

    collect_file_diffs(&diff)
}

fn collect_file_diffs(diff: &Diff<'_>) -> Result<Vec<FileDiff>, GitError> {
    const MAX_DIFF_FILES: usize = 500;
    const MAX_DIFF_LINE_BYTES: usize = 16 * 1024;
    const MAX_TOTAL_DIFF_BYTES: usize = 32 * 1024 * 1024;

    let mut results = Vec::new();
    let count = diff.deltas().len().min(MAX_DIFF_FILES);
    let mut total_bytes = 0usize;

    for idx in 0..count {
        if total_bytes >= MAX_TOTAL_DIFF_BYTES {
            break;
        }
        let delta = diff.get_delta(idx).ok_or(GitError::InvalidPath)?;
        let path = delta
            .new_file()
            .path()
            .or_else(|| delta.old_file().path())
            .ok_or(GitError::InvalidPath)?
            .to_path_buf();
        let status = map_delta_status(delta.status());

        let Some(patch) = Patch::from_diff(diff, idx).map_err(GitError::DiffQuery)? else {
            if delta.flags().is_binary() {
                results.push(FileDiff {
                    path,
                    status,
                    is_binary: true,
                    truncated: false,
                    additions: 0,
                    deletions: 0,
                    hunks: Vec::new(),
                });
            }
            continue;
        };

        if patch.delta().flags().is_binary() {
            results.push(FileDiff {
                path,
                status,
                is_binary: true,
                truncated: false,
                additions: 0,
                deletions: 0,
                hunks: Vec::new(),
            });
            continue;
        }

        let mut hunks = Vec::new();
        let mut additions = 0usize;
        let mut deletions = 0usize;
        let mut total_lines = 0usize;
        let mut truncated = false;

        let hunk_count = patch.num_hunks();
        for h_idx in 0..hunk_count {
            let (hunk, line_count) = patch.hunk(h_idx).map_err(GitError::DiffQuery)?;
            let header = String::from_utf8_lossy(hunk.header())
                .trim_end_matches(['\r', '\n'])
                .to_owned();
            let mut lines = Vec::new();

            for l_idx in 0..line_count {
                if total_lines >= MAX_DIFF_LINES_PER_FILE || total_bytes >= MAX_TOTAL_DIFF_BYTES {
                    truncated = true;
                    break;
                }
                let line = patch
                    .line_in_hunk(h_idx, l_idx)
                    .map_err(GitError::DiffQuery)?;
                let kind = match line.origin() {
                    '+' => {
                        additions += 1;
                        DiffLineKind::Addition
                    }
                    '-' => {
                        deletions += 1;
                        DiffLineKind::Deletion
                    }
                    _ => DiffLineKind::Context,
                };
                let raw_bytes = line.content();
                let bounded_bytes = &raw_bytes[..raw_bytes.len().min(MAX_DIFF_LINE_BYTES)];
                let content = String::from_utf8_lossy(bounded_bytes)
                    .trim_end_matches(['\r', '\n'])
                    .to_owned();
                total_bytes = total_bytes.saturating_add(content.len());
                lines.push(DiffLine {
                    kind,
                    old_lineno: line.old_lineno(),
                    new_lineno: line.new_lineno(),
                    content,
                });
                total_lines += 1;
            }

            hunks.push(DiffHunk {
                header,
                old_start: hunk.old_start(),
                old_lines: hunk.old_lines(),
                new_start: hunk.new_start(),
                new_lines: hunk.new_lines(),
                lines,
            });

            if truncated {
                break;
            }
        }

        results.push(FileDiff {
            path,
            status,
            is_binary: false,
            truncated,
            additions,
            deletions,
            hunks,
        });
    }

    Ok(results)
}

const fn map_delta_status(delta: Delta) -> FileGitStatus {
    match delta {
        Delta::Added => FileGitStatus::Added,
        Delta::Deleted => FileGitStatus::Deleted,
        Delta::Renamed => FileGitStatus::Renamed,
        Delta::Untracked => FileGitStatus::Untracked,
        Delta::Conflicted => FileGitStatus::Conflicted,
        _ => FileGitStatus::Modified,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use git2::{IndexAddOption, ObjectFormat, Repository, RepositoryInitOptions, Signature};
    use tempfile::tempdir;

    use super::{DiffTarget, FileGitStatus, compute_diff, detect_base_branch};

    fn commit_all(repo: &Repository, message: &str) {
        let mut index = repo.index().expect("open index");
        index
            .add_all(["*"].iter(), IndexAddOption::DEFAULT, None)
            .expect("stage files");
        index.write().expect("write index");
        let tree_id = index.write_tree().expect("write tree");
        let tree = repo.find_tree(tree_id).expect("find tree");
        let sig = Signature::now("Quark Test", "test@equationlabs.io").expect("sig");
        let parents = match repo.head() {
            Ok(head) => vec![head.peel_to_commit().expect("peel head")],
            Err(_) => Vec::new(),
        };
        let parent_refs: Vec<&git2::Commit<'_>> = parents.iter().collect();
        repo.commit(Some("HEAD"), &sig, &sig, message, &tree, &parent_refs)
            .expect("commit");
    }

    #[test]
    fn working_tree_diff_includes_modified_staged_and_untracked_files() {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main").expect("initial_head");
        let repo = Repository::init_opts(dir.path(), &opts).expect("init repo");

        fs::write(dir.path().join("lib.rs"), "fn a() {}\n").expect("write lib.rs");
        commit_all(&repo, "init");

        fs::write(dir.path().join("lib.rs"), "fn b() {}\n").expect("modify lib.rs");
        fs::write(dir.path().join("new.rs"), "pub fn c() {}\n").expect("write new.rs");

        let diffs = compute_diff(dir.path(), &DiffTarget::WorkingTree).expect("compute diff");
        assert_eq!(diffs.len(), 2);

        let lib_diff = diffs
            .iter()
            .find(|d| d.path == Path::new("lib.rs"))
            .expect("lib.rs diff");
        assert_eq!(lib_diff.status, FileGitStatus::Modified);
        assert_eq!(lib_diff.additions, 1);
        assert_eq!(lib_diff.deletions, 1);

        let new_diff = diffs
            .iter()
            .find(|d| d.path == Path::new("new.rs"))
            .expect("new.rs diff");
        assert_eq!(new_diff.status, FileGitStatus::Untracked);
        assert_eq!(new_diff.additions, 1);
    }

    #[test]
    fn base_branch_diff_uses_merge_base_against_main() {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main").expect("initial_head");
        let repo = Repository::init_opts(dir.path(), &opts).expect("init repo");

        fs::write(dir.path().join("app.rs"), "v1\n").expect("write app.rs");
        commit_all(&repo, "main init");

        let head_commit = repo
            .head()
            .expect("head")
            .peel_to_commit()
            .expect("head commit");
        repo.branch("feat/diff", &head_commit, false)
            .expect("create branch");
        repo.set_head("refs/heads/feat/diff")
            .expect("checkout feat");

        fs::write(dir.path().join("app.rs"), "v2\n").expect("modify app.rs");
        commit_all(&repo, "feat commit");

        assert_eq!(detect_base_branch(dir.path()).as_deref(), Some("main"));
        let diffs = compute_diff(dir.path(), &DiffTarget::BaseBranch("main".to_owned()))
            .expect("base branch diff");
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].path, Path::new("app.rs"));
        assert_eq!(diffs[0].additions, 1);
        assert_eq!(diffs[0].deletions, 1);
    }

    #[test]
    fn binary_file_is_flagged_without_hunks() {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main").expect("initial_head");
        let repo = Repository::init_opts(dir.path(), &opts).expect("init repo");

        fs::write(dir.path().join("img.bin"), [0x00, 0x01, 0x02]).expect("write bin");
        commit_all(&repo, "init");

        fs::write(dir.path().join("img.bin"), [0x00, 0xFF, 0x02]).expect("modify bin");

        let diffs = compute_diff(dir.path(), &DiffTarget::WorkingTree).expect("binary diff");
        assert_eq!(diffs.len(), 1);
        assert!(diffs[0].is_binary);
        assert!(diffs[0].hunks.is_empty());
    }

    #[test]
    fn sha256_repo_diff_is_supported() {
        let dir = tempdir().expect("tempdir");
        let mut opts = RepositoryInitOptions::new();
        opts.initial_head("main").expect("initial_head");
        opts.object_format(ObjectFormat::Sha256);
        let repo = Repository::init_opts(dir.path(), &opts).expect("init sha256");

        fs::write(dir.path().join("main.rs"), "fn one() {}\n").expect("write main.rs");
        commit_all(&repo, "init sha256");

        fs::write(dir.path().join("main.rs"), "fn two() {}\n").expect("modify main.rs");
        let diffs = compute_diff(dir.path(), &DiffTarget::WorkingTree).expect("sha256 diff");
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].additions, 1);
        assert_eq!(diffs[0].deletions, 1);
    }
}
