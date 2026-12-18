# `quark-gitlab` — GitLab Merge Request Integration (`glab` CLI)

## Purpose & Boundaries
`quark-gitlab` integrates with GitLab Merge Requests (`gitlab.com` and self-hosted GitLab instances, including nested subgroups) by shelling out to the user's authenticated local `glab` CLI and GitLab GraphQL API. Quark stores **zero** GitLab tokens or OAuth credentials.

**Must NOT depend on:** `gpui`, `gpui-kit`, or `quark-ui`. Reuses shared domain models from `quark-forge` and `quark_git::FileDiff`. Must remain OS-agnostic and pass all tests inside Linux Docker.

## Hexagonal Module Map & Public APIs
- `src/error.rs` — `GitlabError` (`GlabNotFound`, `NotAuthenticated`, `CommandFailed`, `ParseError`, `InvalidInput`).
- `src/codec.rs` *(Wire Adapter — JSON/GraphQL DTOs → Shared Forge Domain)*:
  - `parse_project_slug(json, fallback_host)`, `parse_open_mrs_response(json)`, `parse_mr_detail_response(json, diff_text)`, `parse_mr_checks_response(json, base_origin)`, `check_graphql_errors(json)`.
- `src/client.rs` *(Outbound Port & `glab` CLI Adapter)*:
  - `GlabCommandRunner` *(Outbound Port trait)* & `GlabCommandOutput` — abstracts `glab` invocation for deterministic offline unit & E2E testing.
  - `ProcessGlabRunner` — default concrete OS subprocess adapter (`std::process::Command::new("glab")` with `NO_COLOR=1`, 30s timeout, bounded stdout/stderr, and fallback `PATH` resolution).
  - `probe_glab_availability(&runner)` -> `CliAvailability`.
  - `GlabClient<R = ProcessGlabRunner>` — `GlabClient::new(repo_root)`, `GlabClient::for_remote(slug)`, `GlabClient::with_runner(...)`.
  - Operations: `detect_project`, `list_open_mrs`, `fetch_mr_detail`, `fetch_mr_checks`, `reply_to_discussion`, `set_discussion_resolved`, `create_diff_discussion`, `submit_mr_review`.

## Key Conventions & Pitfalls
- **Self-hosted GitLab & nested subgroups:** GraphQL calls pass `--hostname <slug.host>` and `fullPath=<slug.project_path>`; `glab mr diff` / `glab mr approve` pass `-R <host>/<project_path>`.
- **Local `"Viewed"` persistence:** GitLab has no public API for per-file `"Viewed"` state; `quark-ui` persists MR viewed files via `quark_core::ViewedFilesStore` (`mr_viewed.json`) in Quark's native OS data directory without polluting the target repo.
- **Inline diff comments:** `createDiffNote` requires `diffRefs` (`baseSha`, `headSha`, `startSha`), fetched in `fetch_mr_detail` and carried on `PullRequestDetail::diff_refs`.
- **No network in unit tests:** `codec` and `GlabClient` orchestration (with `FakeGlabRunner`) are 100% unit-tested offline inside Docker.

## How to Verify
```bash
make fmt
make check-core
```
