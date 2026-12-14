# `quark-git` — Git Inspection & Diff Engine

## Purpose & Boundaries
`quark-git` provides repository inspection (active branch, working-tree/index file statuses) and diff computation (working tree, staged, and base-branch comparisons) using `git2`.

**Must NOT depend on:** `gpui`, `gpui-kit`, `quark-ui`, or `gh` CLI. Must remain OS-agnostic and pass all tests inside Linux Docker.

## Module Map & Public APIs
- `src/lib.rs`:
  - `inspect_repo(root: &Path) -> Result<Option<RepoSnapshot>, GitError>` — discovers the Git repo and returns `None` if `root` is not inside a Git repository.
  - `RepoSnapshot` — `{ branch: Option<String>, statuses: BTreeMap<PathBuf, FileGitStatus>, staged_paths: BTreeSet<PathBuf>, unstaged_paths: BTreeSet<PathBuf> }`.
  - `FileGitStatus` — `Modified`, `Added`, `Deleted`, `Untracked`, `Renamed`, `Conflicted` (with `.badge()` returning `"M"`, `"A"`, `"D"`, `"?"`, `"R"`, `"!"`).
  - `GitError` — `OpenRepository`, `StatusQuery`, `DiffQuery`, `BranchQuery`, `InvalidPath`, `StageError`, `CommitError`, `EmptyCommitMessage`, `NothingStaged`, `MissingSignature`.
- `src/branch.rs`:
  - `list_local_branches(root: &Path) -> Result<Vec<BranchEntry>, GitError>`
  - `checkout_local_branch(root: &Path, branch_name: &str) -> Result<(), GitError>`
  - `list_worktrees(root: &Path) -> Result<Vec<WorktreeEntry>, GitError>`
  - `BranchEntry`, `WorktreeEntry`
- `src/commit.rs`:
  - `stage_file(root, rel_path)`, `unstage_file(root, rel_path)`, `stage_all(root)`, `unstage_all(root)`
  - `commit_staged(root, message) -> Result<CommitResult, GitError>` (`CommitResult { oid, short_oid, summary }`)
- `src/diff.rs`:
  - `compute_diff(root: &Path, target: DiffTarget) -> Result<Vec<FileDiff>, GitError>`
  - `detect_base_branch(root: &Path) -> Option<String>`
  - `DiffTarget`, `FileDiff`, `DiffHunk`, `DiffLine`, `DiffLineKind`, `MAX_DIFF_LINES_PER_FILE` — shared diff data structures also reused by `quark-github` (`parse_unified_diff`) and `quark-ui` (`diff_view`).

## Key Conventions & Pitfalls
- **SHA-1 & SHA-256 support:** Both object formats are supported via `git2 0.21`. Always test against both SHA-1 and SHA-256 repos when changing `inspect_repo` or `compute_diff`.
- **Unborn / empty repos:** An unborn `HEAD` returns `branch: None` and lists untracked files without failing.
- **Binary files:** Flagged with `is_binary: true` and empty `hunks` so the UI can show a clean binary notice without crashing.

## How to Verify
```bash
make fmt
make check-core
```
