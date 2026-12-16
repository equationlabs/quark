# Threat model: Quark
<!-- threat-model-format: 1 -->

## System
Quark (`Quark.app`, optional single-path launcher `quark [path]`) is a native macOS desktop code-review application built in Rust and GPUI (`gpui-kit`) with zero Electron/WebView. It runs locally under the developer's macOS user account, inspects local Git repositories via vendored `libgit2` (`git2`), integrates with GitHub Pull Requests by spawning the local `gh` CLI, fetches remote Markdown images/badges via `curl`, and embeds a local PTY shell (`alacritty_terminal`). Test suites (`crates/*/tests/**`), `Dockerfile`, `docker-compose*.yml`, and `Makefile` do not ship in `Quark.app`.

## Principals
- P1 Untrusted repository author: controls all files, filenames, symlinks, `.gitignore`, `.git` metadata, Markdown/SVG/image content, and Git commit/diff content inside a local repository opened by the user. Trusted for: nothing.
- P2 Untrusted GitHub PR / comment author (human or bot): controls PR titles, descriptions, unified diffs, file paths, review comments, and remote URLs returned by GitHub or pasted by the user as a GitHub PR URL. Trusted for: nothing.
- P3 Remote image / web server: controls HTTP status, redirect targets, headers, and response bytes fetched when rendering remote images/badges in Markdown previews. Trusted for: nothing.
- P4 Local OS user (Quark operator): runs `Quark.app` under their own macOS account, owns `~/.config/quark/settings.json`, `~/Library/Application Support/Quark/`, and their authenticated `gh` CLI session. Trusted for: intentionally executing commands in the embedded PTY, editing local files, and authorizing Git/GitHub actions.

## Assets
- A1 Host code execution & developer credentials: arbitrary command execution on the developer's macOS host, or misuse/exfiltration of the user's `gh` CLI / GitHub credentials and local SSH/Git keys.
- A2 Local filesystem integrity & confidentiality: arbitrary file read, overwrite, or deletion outside the opened repository or Quark's own data directory (`~/Library/Application Support/Quark/`).
- A3 GitHub repository & review integrity: unauthorized GitHub API mutations (posting reviews, approving PRs, resolving threads, or targeting unintended repositories) triggered by crafted PR/repo data.
- A4 Availability & responsiveness of the desktop app: crash, panic, unbounded memory/disk consumption, or UI freeze triggered by opening a malicious repository, PR, diff, or Markdown preview.

## Wanted
- W1 Command or argument injection into external subprocesses (`gh`, `curl`, or PTY shell) controlled by P1 or P2. Where: S1, S2, S5. Why: grants A1 or A3.
- W2 SSRF, scheme/redirect abuse, or arbitrary local file access through remote image fetching (`curl`) triggered by P1 or P2 Markdown content. Where: S2. Why: leaks local/internal network data or triggers unintended requests.
- W3 Path traversal, symlink escape, or TOCTOU file overwrite outside the opened repository or Quark's app data directory when viewing, rolling back, staging, or persisting state. Where: S3, S4, S6. Why: compromises A2.
- W4 Malicious repository or GitHub PR payload causing unintended GitHub mutations or confusing the developer into executing attacker-controlled actions (e.g., via crafted PR metadata or "Copy for Agent" handoff). Where: S1, S6. Why: compromises A1 or A3.
- W5 Denial of service via unbounded memory/CPU/file reads from crafted diffs, patches, regex search, Markdown/SVG previews, or watcher storms from P1/P2. Where: S1, S2, S3, S6. Why: compromises A4.
- W6 Supply-chain or CI/CD compromise in build configuration, workflows, or dependency provenance. Where: S7. Why: compromises A1 for all Quark users.

## Not wanted
- N1 Self-impact by P4 running arbitrary commands directly in the embedded PTY or manually editing their own `settings.json` to point to a custom shell.
  Reason: trusted principal operating within their own OS account authority. Source: desktop app security model.
- N2 Plaintext storage of non-secret UI state (`state.json`, `recent_workspaces.json`, local review comments) readable only by P4's own macOS user account.
  Reason: accepted risk for same-user desktop app state without stored secrets. Source: `crates/quark-core/src/state.rs`.

## Validation
- V1 Every finding must name the untrusted principal (P1, P2, or P3), the concrete input they control, the exact code path (`file:line`), the missing or bypassed control, and the concrete impact on A1–A4.
- V2 Do not report missing web-app headers, TLS/proxy assumptions inapplicable to a native desktop app, or self-harm by P4.
- V3 Core crate tests run via `make check-core` (Docker); UI/CLI tests run via `make check-mac` and `make test-ui` (macOS host).

## Surfaces

### S1 GitHub CLI integration & PR parsing
- paths: `crates/quark-github/src/**`
- reached by: P1, P2, P4
- input: GitHub PR/repo URLs or shorthands, `gh` CLI JSON/diff stdout, PR comments, file paths, and local Git remote metadata.
- invariants:
  - I1 `gh` is invoked directly via `Command::new("gh").args(...)` without invoking a shell, with a 30s wall-clock timeout and bounded stdout/stderr readers. Enforced: `crates/quark-github/src/client.rs` `ProcessGhRunner::run`.
  - I2 Remote GitHub URLs restrict the host to `github.com/` and parse PR numbers as `u64`. Enforced: `crates/quark-github/src/model.rs` `parse_github_target`.
  - I13 `PrCheck.link` values parsed from `gh pr checks` are restricted to `http://` or `https://` schemes. Enforced: `crates/quark-github/src/codec.rs` `parse_pr_checks_json`.
  - I14 Unified PR diff parsing caps total files, per-line bytes, total bytes, and stops allocating hunks once `MAX_DIFF_LINES_PER_FILE` is reached. Enforced: `crates/quark-github/src/patch.rs` `parse_unified_diff`.
- sinks: `ProcessGhRunner::run` (`Command::new("gh")`), GitHub GraphQL/REST mutations (`reply`, `resolve`, `submit_review`).

### S2 Remote HTTP image fetcher (`curl`)
- paths: `crates/quark-ui/src/http_client.rs`, `crates/quark-ui/src/markdown.rs`
- reached by: P1, P2, P3
- input: image URLs embedded in repository Markdown files or GitHub PR comments, and HTTP responses/redirects from remote servers.
- invariants:
  - I3 Only `GET` requests are accepted by the HTTP client, with bounded concurrency (`MAX_CONCURRENT_FETCHES`). Enforced: `crates/quark-ui/src/http_client.rs` `QuarkHttpClient::send`.
  - I4 Every initial URL and manual redirect hop (max 3) must use `http://` or `https://`, contain no credentials, and resolve exclusively to non-loopback, non-private, non-link-local public IPs; `curl` runs with `--proto =http,https --proto-redir =http,https --max-redirs 0 --globoff --`. Enforced: `crates/quark-ui/src/http_client.rs` `validate_remote_http_url`, `fetch_via_curl`.
  - I5 Requests have a 10-second wall-clock timeout (`--max-time 10`) and a strict 10 MiB response size cap (`--max-filesize` + `Read::take`). Enforced: `crates/quark-ui/src/http_client.rs` `fetch_via_curl`.
  - I15 Local Markdown image resolution rejects absolute paths, parent traversal, symlinks escaping `repo_root`, non-regular files, and oversized files. Enforced: `crates/quark-ui/src/markdown.rs` `resolve_markdown_image_target`.
- sinks: `Command::new("curl")` in `fetch_via_curl`, GPUI image/SVG decoding.

### S3 Local filesystem, search, watcher & state persistence
- paths: `crates/quark-core/src/**`
- reached by: P1, P4
- input: repository directory trees, symlinks, `.gitignore` rules, file contents, user search queries, `settings.json`, and workspace state files.
- invariants:
  - I6 Workspace tree walking skips `.git` entries and symlinks, and strips the `root` prefix. Enforced: `crates/quark-core/src/tree.rs` `FileTree::scan`.
  - I7 Workspace state and recent workspaces are stored under Quark's OS data directory (never inside the target repository). Enforced: `crates/quark-core/src/state.rs` `workspace_state_dir`, `RecentWorkspacesStore::save`.
  - I16 Project search bounds file size (`5 MiB`), line heap (`2 MiB`), and max scanned files (`10,000`), and `WorkspaceWatcher` uses bounded `sync_channel` queues with a maximum flush deadline. Enforced: `crates/quark-core/src/search.rs` `search_project`, `crates/quark-core/src/watcher.rs` `WorkspaceWatcher::new`.
  - I17 Copy-for-Agent handoff prompts use dynamic backtick fences, sanitize single-line metadata, and include an untrusted-data framing notice. Enforced: `crates/quark-core/src/review.rs` `format_comments_for_agent`, `format_pr_threads_for_agent`, `format_review_request_for_agent`.
- sinks: `std::fs` reads/writes/renames (`WorkspaceState::save`, `RecentWorkspacesStore::save`), `ignore::WalkBuilder`, `notify` file watcher, `grep-regex` search.

### S4 Local Git operations (`libgit2`)
- paths: `crates/quark-git/src/**`
- reached by: P1, P4
- input: local repository `.git` objects/refs/worktrees, branch names, file paths, and working-tree diffs.
- invariants:
  - I8 `stage_file`, `unstage_file`, and `discard_file_changes` reject empty, absolute, or `..` paths; `discard_file_changes` verifies no intermediate directory symlink exists and canonical parent stays inside `workdir` before `remove_file`. Enforced: `crates/quark-git/src/commit.rs` `remove_file_safely_within_workdir`.
  - I18 `compute_diff` sets `DiffOptions::max_size` (`5 MiB`) and bounds max files, per-line bytes, and total diff bytes; `list_worktrees` validates linked worktrees with `wt.validate()` and matching `commondir`. Enforced: `crates/quark-git/src/diff.rs` `compute_diff`, `crates/quark-git/src/branch.rs` `list_worktrees`.
- sinks: `git2::Repository` FFI calls (`vendored-libgit2`), index staging/unstaging, commits, branch/worktree checkout, file rollback.

### S5 Embedded PTY terminal
- paths: `crates/quark-terminal/src/**`, `crates/quark-ui/src/terminal_view.rs`, `crates/quark-ui/src/workspace/terminal.rs`
- reached by: P1, P4
- input: working directory path, user keyboard/paste input, and PTY output bytes (ANSI/OSC escape sequences) from programs running in the terminal.
- invariants:
  - I9 Terminal sessions are isolated behind `alacritty_terminal` without direct `unsafe` Rust code in Quark. Enforced: `Cargo.toml` `unsafe_code = "forbid"`.
  - I19 Clipboard paste into the PTY honors `TermMode::BRACKETED_PASTE`, strips embedded `\x1b[200~`/`\x1b[201~`, and flattens CR/LF and ESC when bracketed paste is inactive. Enforced: `crates/quark-terminal/src/lib.rs` `TerminalSession::paste_str`, `format_terminal_paste`.
- sinks: PTY shell spawn (`alacritty_terminal::tty`), terminal escape sequence processing, clipboard paste into PTY.

### S6 Desktop UI, CLI launcher & workspace orchestration
- paths: `crates/quark/src/**`, `crates/quark-ui/src/**`
- reached by: P1, P2, P4
- input: CLI launch argument (`quark [path]`), opened file contents, Git/PR diffs, PR comment threads, and clipboard handoff payloads.
- invariants:
  - I10 Launcher ignores empty arguments and macOS `-psn_*` flags and treats the single optional argument as a local path without shell evaluation. Enforced: `crates/quark/src/main.rs` `resolve_launch_target`.
  - I20 Editor open, reload, save, and PR/branch file navigation enforce canonical containment within `self.repo_root` (except `self.settings_path`), and `read_file_for_editor` requires a regular file bounded via `Read::take`. Enforced: `crates/quark-ui/src/workspace/editor.rs` `resolve_allowed_editor_path`, `crates/quark-ui/src/language.rs` `read_file_for_editor`.
  - I21 External URL clicks in PR CI checks require `http://` or `https://` schemes, and `switch_worktree` validates the target against `list_worktrees`. Enforced: `crates/quark-ui/src/workspace/pull_requests/review_panel.rs`, `crates/quark-ui/src/workspace/overlays/branch_switcher.rs` `switch_worktree`.
- sinks: local file read/write/rollback in workspace actions, clipboard writes (`"Copy for Agent"`), preview rendering (Markdown/SVG/images).

### S7 Build, dependencies & CI/CD supply chain
- paths: `Cargo.toml`, `deny.toml`, `Dockerfile`, `docker-compose.yml`, `Makefile`, `.github/workflows/**`
- reached by: P1, external dependency maintainers
- input: crate dependency graph (`Cargo.lock`), GitHub Actions event contexts, Docker base images.
- invariants:
  - I11 Unknown crate registries, wildcard dependency versions, and Git dependencies are denied. Enforced: `deny.toml` `[bans]` and `[sources]`.
  - I12 CI security workflow runs with minimal `contents: read` permissions. Enforced: `.github/workflows/security.yml` `permissions`.
- sinks: CI workflow execution, Cargo build scripts (`build.rs`) and proc-macros, Docker image builds.

## Global invariants
- G1 Zero `unsafe` Rust code across all workspace crates. Enforced: `Cargo.toml` `[workspace.lints.rust] unsafe_code = "forbid"`.
- G2 Zero repository pollution: Quark never writes `.quark/` or metadata files inside an opened target repository. Enforced: `crates/quark-core/src/state.rs` `default_data_dir`, `workspace_state_dir`.
