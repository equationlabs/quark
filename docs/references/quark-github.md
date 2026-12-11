# `quark-github` — GitHub Pull Request Integration

## Purpose & Boundaries
`quark-github` integrates with GitHub Pull Requests by shelling out to the user's authenticated local `gh` CLI and GitHub GraphQL API. Quark stores **zero** GitHub tokens or OAuth credentials.

**Must NOT depend on:** `gpui`, `gpui-kit`, or `quark-ui`. Reuses `quark_git::FileDiff` for unified diff representation. Must remain OS-agnostic and pass all tests inside Linux Docker.

## Module Map & Public APIs
- `src/lib.rs`:
  - `GhClient::new(repo_root)` / `GhClient::for_remote(slug)` — local repo or remote-only (`quark pr <github-url>`) client.
  - `parse_github_target(input)` — parses `https://github.com/owner/repo`, `https://github.com/owner/repo/pull/123`, `owner/repo#123`, or `owner/repo` into `RemotePrTarget`.
  - `list_open_prs()` -> `Vec<PullRequestSummary>`
  - `fetch_pr_detail(number)` -> `PullRequestDetail` (summary, `body` Markdown description, `checks` CI runs, parsed `files`, inline `threads`, and `viewed_files: HashSet<PathBuf>` from `viewerViewedState`).
  - `fetch_pr_checks(number)` / `parse_pr_checks_json(json)` -> `Vec<PrCheck>` (`PrCheckStatus`: `Pass`, `Fail`, `Pending`, `Skipping`, `Cancel`, `Unknown`), plus `summarize_pr_checks(&[PrCheck])` -> `PrChecksSummary` (`PrChecksRollupState`).
  - `reply_to_thread(thread_id, body)`
  - `set_thread_resolved(thread_id, resolved)` (`resolveReviewThread` / `unresolveReviewThread`)
  - `create_review_thread(pr_node_id, path, line, body)`
  - `set_file_viewed(pr_node_id, path, viewed)` (`markFileAsViewed` / `unmarkFileAsViewed`)
  - `submit_pr_review(pr_node_id, event, body)` (`addPullRequestReview` with `PrReviewEvent::{Approve, RequestChanges, Comment}`) & `validate_pr_review_input(...)`
  - `PullRequestSummary.review_decision` (`APPROVED`, `CHANGES_REQUESTED`, `REVIEW_REQUIRED`)
  - `is_bot_author(login, typename)` & `PrReviewThread::is_bot_thread()` — detects `__typename == "Bot"`, `[bot]` suffix, and known AI/CI bots (`coderabbitai`, `qodo-merge-pro`, `greptile-apps`, `copilot`, `dependabot`, etc.).
- `src/patch.rs`:
  - `parse_unified_diff(diff_text)` -> `Vec<quark_git::FileDiff>` — parses `gh pr diff` output into Quark's shared diff model.

## Key Conventions & Pitfalls
- **Remote PR mode:** Uses `gh pr diff <num> -R owner/repo` and `temp_dir()` as `current_dir` so no local clone is required.
- **No network in unit tests:** Pure parsers (`parse_repo_slug`, `parse_open_prs_response`, `parse_pr_detail_response`, `parse_pr_checks_json`, `parse_github_target`, `is_bot_author`, `parse_unified_diff`) are unit-tested with fixture JSON/diff strings.
- **`gh pr checks` exit codes:** `gh pr checks` exits with `1` when checks fail and `8` when checks are pending even while emitting valid JSON to `stdout`. `run_gh_checks` accepts non-zero exits whenever `stdout` contains a JSON array, and treats `"no checks reported"` as `[]`.
- **GraphQL query limits:** Currently fetches `files(first: 100)`, `reviewThreads(first: 100)`, and `comments(first: 50)`.

## How to Verify
```bash
make fmt
make check-core
```
