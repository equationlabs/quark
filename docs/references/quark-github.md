# `quark-github` — GitHub Pull Request Integration

## Purpose & Boundaries
`quark-github` integrates with GitHub Pull Requests by shelling out to the user's authenticated local `gh` CLI and GitHub GraphQL API. Quark stores **zero** GitHub tokens or OAuth credentials.

**Must NOT depend on:** `gpui`, `gpui-kit`, or `quark-ui`. Reuses `quark_git::FileDiff` for unified diff representation. Must remain OS-agnostic and pass all tests inside Linux Docker.

## Hexagonal Module Map & Public APIs
`src/lib.rs` re-exports the curated public API at crate root for ergonomic consumption while separating pure domain logic from wire parsers and subprocess I/O:

- `src/error.rs` — `GithubError` (`GhNotFound`, `NotAuthenticated`, `CommandFailed`, `ParseError`, `InvalidInput`).
- `src/model.rs` *(Functional Core — zero I/O)*:
  - `RepoSlug`, `RemotePrTarget`, `parse_github_target(input)` — parses `https://github.com/owner/repo`, `https://github.com/owner/repo/pull/123`, `owner/repo#123`, or `owner/repo`.
  - `PullRequestSummary`, `PullRequestDetail`, `PrReviewThread`, `PrReviewComment`, `PrReviewEvent`.
  - `PrCheck`, `PrCheckStatus`, `PrChecksSummary`, `PrChecksRollupState`, `summarize_pr_checks(&[PrCheck])`.
  - `is_bot_author(login, typename)` & `PrReviewThread::is_bot_thread()` — detects `__typename == "Bot"`, `[bot]` suffix, and known AI/CI bots (CodeRabbit, Qodo, Greptile, Copilot, Dependabot, etc.).
  - `validate_pr_review_input(pr_node_id, event, body)` — enforces review submission invariants before invoking `gh`.
- `src/codec.rs` *(Wire Adapter — JSON/GraphQL DTOs → Domain)*:
  - `parse_repo_slug(json)`, `parse_open_prs_response(json)`, `parse_pr_detail_response(json, diff_text)`, `parse_pr_checks_json(json)`.
- `src/patch.rs` *(Pure Unified-Diff Parser)*:
  - `parse_unified_diff(diff_text)` -> `Vec<quark_git::FileDiff>` — parses `gh pr diff` output into Quark's shared diff model.
- `src/client.rs` *(Outbound Port & `gh` CLI Adapter)*:
  - `GhCommandRunner` *(Outbound Port trait)* & `GhCommandOutput` — abstracts `gh` invocation for deterministic offline unit testing.
  - `ProcessGhRunner` — default concrete OS subprocess adapter (`std::process::Command::new("gh")`).
  - `GhClient<R = ProcessGhRunner>` — `GhClient::new(repo_root)`, `GhClient::for_remote(slug)`, `GhClient::with_runner(...)`.
  - Operations: `detect_repo`, `list_open_prs`, `fetch_pr_detail`, `fetch_pr_checks`, `reply_to_thread`, `set_thread_resolved`, `create_review_thread`, `set_file_viewed`, `submit_pr_review`.

## Key Conventions & Pitfalls
- **Remote PR mode:** Uses `gh pr diff <num> -R owner/repo` and `temp_dir()` as `current_dir` so no local clone is required.
- **No network in unit tests:** Pure parsers (`codec`, `model`, `patch`) and `GhClient` orchestration (`client` with in-memory `FakeGhRunner`) are 100% unit-tested offline.
- **`gh pr checks` exit codes:** `gh pr checks` exits with `1` when checks fail and `8` when checks are pending even while emitting valid JSON to `stdout`. `run_gh_checks` accepts non-zero exits whenever `stdout` contains a JSON array, and treats `"no checks reported"` as `[]`.
- **GraphQL query limits:** Currently fetches `files(first: 100)`, `reviewThreads(first: 100)`, and `comments(first: 50)`.

## How to Verify
```bash
make fmt
make check-core
```
