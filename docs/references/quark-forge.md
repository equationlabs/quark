# `quark-forge` — Shared Pure Forge Domain Models & Parsers

## Purpose & Boundaries
`quark-forge` holds pure, zero-I/O domain types, unified diff parsing, remote target URL/shorthand parsing, and CLI executable resolution shared between `quark-github` and `quark-gitlab`.

**Must NOT depend on:** `gpui`, `gpui-kit`, `quark-ui`, `serde_json`, or OS process/network execution. Reuses `quark_git::FileDiff` and passes all tests inside Linux Docker.

## Module Map & Public APIs
- `src/model.rs`:
  - `ForgeKind` (`GitHub` | `GitLab`) with UI label/prefix/badge helpers.
  - `DiffRefs`, `PullRequestSummary`, `PullRequestDetail`, `PrReviewThread`, `PrReviewComment`, `PrReviewEvent`.
  - `PrCheck`, `PrCheckStatus`, `PrChecksRollupState`, `PrChecksSummary`, `summarize_pr_checks`.
  - `is_bot_author(login, typename, is_bot_flag)` — unified GitHub + GitLab bot detection (`[bot]`, `Bot`, `project_<id>_bot_*`, `group_<id>_bot_*`, `gitlab-bot`, CodeRabbit, Qodo, Greptile, Copilot, etc.).
- `src/patch.rs`:
  - `strip_ansi_codes(input)` & `parse_unified_diff(raw)` -> `Vec<quark_git::FileDiff>`.
- `src/remote.rs`:
  - `RepoSlug`, `RemotePrTarget`, `GitlabProjectSlug` (`host` + `project_path` supporting nested subgroups and self-hosted domains), `RemoteTarget`.
  - `parse_github_target(input)`, `parse_gitlab_target(input, custom_gitlab_hosts)`, `parse_remote_target(input, custom_gitlab_hosts)`.
  - `detect_forge_from_remote_url(remote_url, custom_gitlab_hosts)` -> `Option<ForgeKind>`.
- `src/cli_status.rs`:
  - `CliAvailability` (`Ready` | `NotAuthenticated` | `NotInstalled`), `ForgeCliStatus`.
  - `FALLBACK_CLI_DIRS`, `resolve_executable_in(...)`, `augmented_path_env(...)`.

## How to Verify
```bash
make fmt
make check-core
```
