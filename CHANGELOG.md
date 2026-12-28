# Changelog

All notable changes to **Quark IDE** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [1.6.1] - 2026-12-28

### Security
- `Cargo.lock`: Updated transitive `zbus` dependencies (`5.19.0` → `5.19.1` and `6.6.0` → `6.9.0`, along with `zbus_macros`, `zocket 0.2.2`, and `zruntime` `0.2.4` → `0.2.5`) to resolve [RUSTSEC-2026-0724](https://rustsec.org/advisories/RUSTSEC-2026-0724) reported by `cargo-deny`.

## [1.6.0] - 2026-12-23

### Added
- `crates/quark-ui` (`markdown.rs`, `workspace/editor.rs`, `workspace.rs`, `workspace/pull_requests/{diff_view,thread_card}.rs`): Added safe internal repository Markdown link resolution (`resolve_markdown_link_target`, `slugify_markdown_heading`, `find_markdown_anchor_source_range`) supporting relative, parent (`../`), repo-root (`/...`), percent-encoded, `#L<line>`, and directory links (opening `README.md` or expanding the directory in *Files*), plus in-document Table of Contents (`#anchor`) and cross-document (`file.md#anchor`) smooth scrolling via `TextViewState::reveal_range` + `ScrollHandle`, automatic preview continuation for linked Markdown/SVG documents, `Ctrl+-` back navigation, and strict repo-root containment blocking traversal, escaping symlinks, out-of-repo `file://` URLs, and unsafe schemes.
- `crates/quark-ui` (`workspace/editor.rs`, `lib.rs`, `workspace.rs`): Added user-reorderable open editor tabs via drag-and-drop (`DraggedEditorTab`, directional insertion border highlight, trailing tab-strip drop-to-end, horizontal scrolling) and keyboard/View-menu actions (`MoveTabLeft` `Cmd+Ctrl+Left` / `Ctrl+Shift+PageUp`, `MoveTabRight` `Cmd+Ctrl+Right` / `Ctrl+Shift+PageDown`), preserving active buffer state and persisting custom tab order in `WorkspaceState`.
- `crates/quark-ui` (`i18n.rs`, `i18n/{en,es,it,de,fr}.rs`): Added 5-locale translations for `Move Tab Left` / `Move Tab Right` menu items and Markdown link/anchor status messages (`md_link_outside_repo`, `md_link_not_found`, `md_link_unsupported_scheme`, `md_anchor_not_found`).
- `crates/quark-ui/tests/e2e_files_and_editor.rs`: Added 3 black-box E2E regression tests covering internal Markdown document links & security guards, same-document ToC `#anchor` scrolling & missing-anchor feedback, and drag-and-drop/keyboard tab reordering with restart persistence.

### Changed
- `ROADMAP.md` & `docs/references/quark-ui.md`: Inserted `v1.6.0` (Milestone 34), shifted subsequent milestones to `v1.7.0`–`v1.11.0`, checked off `v1.6.0`, and updated `quark-ui.md`.

## [1.5.0] - 2026-12-23

### Added
- `crates/quark-core` (`fs_ops.rs`, `error.rs`): Added OS-agnostic, workspace-bounded filesystem operations (`CreateEntryKind`, `MoveOutcome`, `validate_relative_entry_path`, `create_workspace_entry`, `validate_move_entry`, `move_workspace_entry`, `validate_rename_entry`, `rename_workspace_entry`, `format_copy_name`, `copy_workspace_entry`, `validate_delete_entry`, `delete_workspace_entry`) with semantic `CoreError` variants, atomic `create_new(true)` creation, APFS case-only rename support, Finder-style copy suffixes, recursive directory copy skipping `.git` and symlinks, anti-overwrite collision guards, and symlink-escape blocking.
- `crates/quark-ui` (`workspace/file_ops.rs`, `workspace/shell.rs`, `workspace/overlays.rs`, `workspace/actions.rs`, `lib.rs`): Added full **Files** view file & folder management — right-click Floating-Island context menu with macOS shortcut hints, application **File** menu actions and shortcuts (**New File...** `Cmd+N`, **New Folder...** `Cmd+Alt+N`, **Rename...** `F2`, **Delete...** `Cmd+Backspace` / `Cmd+Shift+Backspace`, **Cut / Copy / Paste** `Cmd+X` / `Cmd+C` / `Cmd+V`, **Copy Relative Path** `Cmd+Alt+C`, **Reveal in Finder** `Cmd+Alt+R`), drag-and-drop moves (file → folder, folder → folder, item → repo root), compact creation/rename/delete confirmation modals, and full open-tab, Tree-sitter highlighter & LSP (`didClose` / `didOpen`) path synchronization.
- `crates/quark-ui` (`i18n.rs`, `i18n/{en,es,it,de,fr}.rs`): Added complete 5-locale translations (`FileOpsStrings` and `MenuStrings`) for all file management menus, modals, errors, and status bar feedback.
- `crates/quark-ui/tests/e2e_files_and_editor.rs`: Added 7 black-box E2E regression tests covering shortcuts + auto-switch to *Files*, right-click context menu creation & overwrite rejection, drag-and-drop moves with open-tab save sync, rename, delete confirmation & editor shortcut protection, Cut/Copy/Paste + Copy Relative Path + Reveal in Finder, and remote workspace guards.

### Fixed
- `crates/quark-ui` (`workspace/overlays.rs`): Added `.items_start()` to `#workspace-overlay-backdrop` so compact modals size to their content instead of stretching vertically to the bottom of the window.

### Changed
- `ROADMAP.md` & `docs/references/`: Inserted `v1.5.0` (Milestone 33), shifted subsequent milestones to `v1.6.0`–`v1.10.0`, checked off `v1.5.0`, and updated `quark-core.md` and `quark-ui.md` references.

## [1.4.0] - 2026-12-21

### Added
- `crates/quark-lsp`: New OS-agnostic lightweight LSP client crate (`Content-Length` JSON-RPC 2.0 codec, built-in server registry for Rust/Go/TS/JS/Python/C/C++/PHP/Swift/Zig/Lua/Ruby, `file://` URI conversion, `LspServerLauncher` port with `ProcessLspLauncher` stdio adapter, lazy per-language `LspManager`, and diagnostics cache).
- `crates/quark-lsp` (`symbol_fallback.rs`): Added zero-dependency lexical fallback (`find_symbol_definitions`, `extract_identifier_at`, `match_definition_in_line`, `related_extensions`) powered by `ignore::WalkBuilder` so *Go to Definition* works inside every local repository even when no host LSP server is installed.
- `crates/quark-ui` (`workspace/lsp.rs`): Wired native `gpui-kit` `DefinitionProvider` (LSP-first with automatic lexical fallback), `HoverProvider` (when a host LSP server is present), deferred `ShowDocumentHandler` (enforcing the `repo_root` boundary), debounced `didChange` sync, `DiagnosticSet` updates, status bar server & clickable diagnostic indicators, and navigation actions (`F12`, `Cmd+Click`, `Ctrl+-`, `F8`, `Shift+F8`).
- `crates/quark-ui/tests/e2e_lsp.rs`: Added 4 black-box E2E tests covering LSP diagnostics, *Go to Definition* + *Navigate Back*, outside-repository blocking, and zero-LSP fallback navigation.

### Changed
- `crates/quark-ui` (`lib.rs`, `i18n.rs`, `i18n/{en,es,it,de,fr}.rs`): Added `SharedLspLauncher` and `QuarkEnv::with_lsp_launcher` (defaulting isolated test environments to `None`), plus localized LSP status messages across all 5 languages.
- `Makefile`, `AGENTS.md`, `ROADMAP.md`, & `docs/references/`: Added `quark-lsp` to `CORE_PKGS` and `audit-unsafe`, checked off `v1.4.0` (Milestone 32), added `docs/references/quark-lsp.md`, and updated `quark-ui.md`.

## [1.3.0] - 2026-12-20

### Added
- `crates/quark-core` (`settings.rs`): Added `Locale` (`En`, `Es`, `It`, `De`, `Fr`), `Locale::from_system_tag`, `Locale::from_apple_languages_output`, `detect_system_locale()` (checking `LC_ALL`/`LC_MESSAGES`/`LANG` with macOS `defaults read -g AppleLanguages` fallback), `Settings::locale`, and `Settings::load_or_detect` for first-launch OS locale auto-detection.
- `crates/quark-ui` (`i18n.rs`, `i18n/{en,es,it,de,fr}.rs`): Added a zero-dependency, compile-time-exhaustive translation catalog for **English**, **Spanish**, **Italian**, **German**, and **French** covering native macOS menus, Settings Window, Welcome Window, Workspace shell, PR/MR thread actions, and live input placeholders.
- `crates/quark-ui/tests/e2e_i18n.rs`: Added black-box E2E tests covering first-launch system locale auto-detection (`QuarkEnv::with_system_locale`) and live language switching across all 5 locales plus Reset to Defaults.

### Changed
- `crates/quark-ui` (`lib.rs`, `settings.rs`, `settings/sections.rs`): Added the **Language** picker exclusively inside **Settings → Appearance** with immediate live reload across all open windows and native macOS menus; widened the Settings Window default dimensions (`960×720`, min `760×520`); replaced the Font Family text input + pill buttons with a searchable native `Select` combo box.
- `ROADMAP.md` & `docs/references/`: Checked off `v1.3.0` (Milestone 31) and updated `quark-core.md` and `quark-ui.md` references.

## [1.2.0] - 2026-12-20

### Added
- `crates/quark-core` (`settings.rs`): Added atomic `Settings::save_to_path` and pure validation/normalization helpers (`normalize_hex_accent`, `clamp_font_size`, `clamp_line_height`, `clamp_tab_size`, `clamp_markdown_max_width`, `normalize_gitlab_host`).
- `crates/quark-core` (`state.rs`): Added `WindowGeometryStore` (`window_geometry.json` with legacy `last_display_uuid` fallback), `WindowKind`, `WindowMode`, `SavedWindowBounds`, and `clamp_window_bounds_to_display` to persist window position, size, and presentation mode per monitor and window kind.
- `crates/quark-ui` (`settings.rs`, `settings/controls.rs`, `settings/sections.rs`): Added singleton native Settings Window (`Cmd+,`, `Quark → Settings...`, and titlebar/Welcome gear buttons) styled with Quark's Floating Islands design system across **Appearance**, **Typography**, and **Editor** categories, with immediate live updates across all open windows via global `AppSettings` and a **Reset to Defaults** action.
- `crates/quark-ui/tests/e2e_settings_window.rs`: Added black-box E2E tests covering Settings Window launch, singleton behavior, atomic persistence, and reset-to-defaults.

### Changed
- `crates/quark-ui` (`lib.rs`, `workspace.rs`, `welcome.rs`, `workspace/actions.rs`, `workspace/editor.rs`, `workspace/shell.rs`): Removed all user-facing `settings.json` editor flows (including the `settings_path` bypass in `resolve_allowed_editor_path`) so settings are modified exclusively through the native Settings Window; updated all top-level windows (`Workspace`, `Welcome`, `Settings`) to persist and restore per-display position, size, and mode.
- `ROADMAP.md` & `docs/references/`: Reordered post-`v1.1.2` milestones (`v1.2.0` Native Settings Window, `v1.3.0` i18n, `v1.4.0` Lightweight LSP, shifting subsequent milestones down) and updated `quark-core.md` / `quark-ui.md` references.

## [1.1.2] - 2026-12-18

### Added
- `crates/quark-forge`: Added optional `avatar_url: Option<String>` field to `PrReviewComment`.
- `crates/quark-github`: Requested `author { __typename login avatarUrl(size: 64) }` in `PR_DETAIL_QUERY` and parsed `avatarUrl` via `sanitize_http_url` (`http://` / `https://` only).
- `crates/quark-gitlab`: Requested `author { username bot avatarUrl }` in `MR_DETAIL_QUERY` and parsed `avatarUrl` resolving relative `/uploads/...` paths against `base_origin` via `resolve_job_link`.
- `crates/quark-ui` (`workspace/pull_requests/thread_card.rs`): Rendered circular `22×22` user avatars alongside `@author` in GitHub PR and GitLab MR review thread cards using `gpui_kit::img`, with clean bot-icon and uppercase-initial fallbacks.

### Changed
- `crates/quark-ui` (`chrome.rs`, `workspace/pull_requests/thread_card.rs`, `workspace/pull_requests/diff_view.rs`, `workspace/changes/diff_view.rs`, `workspace/pull_requests/review_panel.rs`): Refined `accent_card` and all comment cards, reply composers, local inline comment boxes, and review composers with Floating-Island rounded borders (`OVERLAY_RADIUS` `10 px` cards, `ISLAND_RADIUS` `8 px` input containers, `CONTROL_RADIUS` buttons, and inset pill-shaped left accent bars).

## [1.1.0] - 2026-12-18

### Added
- `crates/quark-forge`: Extracted shared pure Forge domain models (`ForgeKind`, `PullRequestSummary`, `PullRequestDetail`, `DiffRefs`, `PrReviewThread`, `PrCheck`), unified diff parser (`parse_unified_diff` with ANSI stripping), GitHub/GitLab URL & shorthand parsers (`parse_remote_target`, `detect_forge_from_remote_url`), unified bot detection (`is_bot_author` including GitLab project/group token bots), and CLI availability/path resolution helpers.
- `crates/quark-gitlab`: Added `glab` CLI / GraphQL adapter (`GlabCommandRunner`, `ProcessGlabRunner`, `GlabClient`, `probe_glab_availability`) supporting `gitlab.com`, self-hosted GitLab instances, and nested subgroups (`list_open_mrs`, `fetch_mr_detail`, `fetch_mr_checks`, `reply_to_discussion`, `set_discussion_resolved`, `create_diff_discussion` with `diffRefs`, and `submit_mr_review`).
- `crates/quark-git`: Added `detect_remote_url` (preferring `origin` with fallback to the first configured remote) for automatic GitHub/GitLab forge detection.
- `crates/quark-core`: Added `Settings::gitlab_hosts` for custom self-hosted GitLab domains, `RecentWorkspaceTarget::RemoteGitlab`, `ViewedFilesStore` (`mr_viewed.json`) for zero-pollution local `"Viewed"` tracking on GitLab MRs, and `MR !N` formatting in `"Copy for Agent"` and `"Ask My CLI to Review"` prompts.
- `crates/quark-ui`: Added multi-forge Merge Request review parity (`MRs`, `!N`, `Remote MR`, `CI Pipeline`), embedded GitHub/GitLab SVG logos in the workspace titlebar and PR/MR sidebar header, `gh`/`glab` CLI availability indicators in the Welcome Window, scrollable Recent Repositories list, and automatic Welcome Window reopening when closing the last Workspace window.
- `crates/quark-ui/tests/e2e_gitlab_mrs.rs` & `docs/references/`: Added black-box E2E tests for GitLab MR workflows (`ScriptedGlabRunner`) and updated per-crate reference docs (`quark-forge.md`, `quark-gitlab.md`).

### Changed
- `crates/quark-github`: Re-exported shared domain models and `parse_unified_diff` from `quark-forge` and added `probe_gh_availability`.
- `crates/quark-ui`: Replaced the Quark icon in the workspace titlebar with the detected GitHub/GitLab logo when a known remote is present, increased titlebar (`48 px`) and PR/MR list header height for visual balance, and set native macOS window titlebar text to `"Quark"`.

## [1.0.0] - 2026-12-18

### Added
- `crates/quark-core` (`tree.rs`): Added `FileNode::is_ignored` and `FileTree::scan_with_expanded` so local workspaces display gitignored files and folders (excluding `.git` and symlinks) while lazily loading direct children of expanded ignored directories (`target/`, `node_modules/`, etc.) without recursive slowdown.
- `crates/quark-ui` (`workspace/shell.rs`): Rendered gitignored entries dimmed (`text_muted`) and added `compute_dir_statuses` to propagate the highest-priority Git status color (`Conflicted` > `Modified` > `Deleted` > `Renamed` > `Added` > `Untracked`) to ancestor folders in the Files tree.
- `crates/quark-ui` (`workspace/editor_git_gutter.rs`): Added `3 px` Git gutter bars next to line numbers (added/modified/deleted indicators) and a `4 px` right-edge overview ruler inside the code editor reflecting uncommitted working-tree changes.

## [0.28.0] - 2026-12-18

### Added
- `README.md`: Embedded a 42-second demo video showcasing Quark's core workflows (via GitHub user-attachments) between **Why Quark?** and **Core Features**.

## [0.27.0] - 2026-12-18

### Added
- `packaging/homebrew/`: Added Homebrew Cask foundation (`quark.rb.template` targeting GitHub Releases `Quark-#{version}-aarch64.dmg` with `:github_latest` livecheck, `depends_on arch: :arm64`, `depends_on macos: ">= :sonoma"`, and `zap trash` paths for `io.equationlabs.quark`, plus `render_cask.sh` validating SemVer, 64-hex SHA-256, and Ruby syntax via `ruby -c`).
- `Makefile`: Added `make cask-mac` target to render and syntax-check `target/packaging/Casks/quark.rb` from `SHA256SUMS.txt`.

### Changed
- `.github/workflows/release.yml`: Added dry-run Homebrew Cask rendering and Ruby syntax validation step and included `Casks/quark.rb` in the uploaded dry-run artifact.
- `docs/pr-driven-releases.md`: Documented the post-release Homebrew Cask bump step for `equationlabs/homebrew-tap` once `v1.0.0+` signed `.dmg` releases are live.

## [0.26.0] - 2026-12-18

### Added
- `.github/workflows/release.yml`: Added manual (`workflow_dispatch`) macOS release dry-run workflow on `macos-15` with SHA-pinned GitHub Actions, minimal `contents: read` permissions, workspace version verification, locked `aarch64-apple-darwin` release build, `Quark.app` / `.dmg` / `SHA256SUMS.txt` packaging and verification, and ephemeral dry-run artifact upload, with documented hooks ready for `v1.0.0` Developer ID signing, Apple notarization, and SLSA build provenance attestations.

## [0.25.0] - 2026-12-18

### Added
- `packaging/macos/`: Added native macOS packaging pipeline (`Info.plist.template` with canonical `io.equationlabs.quark` Bundle ID, minimal Hardened Runtime `entitlements.plist`, transparent RGBA `generate_icns.sh`, and `package_macos.sh` assembling `Quark.app`, `Quark-<version>-aarch64.dmg`, and `SHA256SUMS.txt` with local ad-hoc signing by default and Developer ID signing support via `QUARK_SIGN_IDENTITY`).
- `Makefile`: Added `make bundle-mac` and `make dmg-mac` targets for local native macOS `.app` and `.dmg` packaging.
- `crates/quark-core` (`launcher.rs`) & `crates/quark-ui`: Added optional **Quark → Install Command-Line Launcher...** action installing an atomic, POSIX-safe `quark [path]` wrapper script (in `/usr/local/bin` with fallback to `~/.local/bin`, refusing to overwrite non-Quark binaries) to launch `Quark.app` from the terminal.

### Changed
- `assets/quark_app_icon.svg`: Synced squircle tile palette to Warm Carbon (`#141416` / `#28282E`) and refined macOS Dock proportions (`416x416`, `rx=94`) with true RGBA transparency.

### Fixed
- `crates/quark-github`: Updated `ProcessGhRunner` to resolve `gh` from standard Homebrew/local install directories (`/opt/homebrew/bin`, `/usr/local/bin`, `/opt/local/bin`, `~/.local/bin`, `~/bin`) and enrich the subprocess `PATH` when `Quark.app` is launched from macOS Finder/Dock with LaunchServices' minimal `PATH`.

## [0.24.0] - 2026-12-17

### Changed
- `.gitignore`: Ignore local-only `DISTRIBUTION-AND-RELEASE.md` alongside `ROADMAP.md` so internal macOS release publishing and distribution security planning stays out of the public repository.
- `docs/pr-driven-releases.md`: Updated step 8 release note to reference signed, notarized `.dmg` artifacts and checksums for `v1.0.0` macOS packaging.

## [0.23.1] - 2026-12-17

### Added
- `.github/ISSUE_TEMPLATE/`: Added structured GitHub Issue Forms for **Bug Reports** (`bug_report.yml`) and **Feature Requests** (`feature_request.yml`) tailored to Quark's native macOS / Git / `gh` CLI workflows, plus `config.yml` disabling blank issues and linking to GitHub Security Advisories and `CONTRIBUTING.md`.

### Changed
- `CONTRIBUTING.md`: Removed broken public `ROADMAP.md` reference, aligned scope wording with `v1.0.0` and post-`v1.0.0` plans, added a **Reporting Bugs & Requesting Features** section referencing the new Issue Forms and private security reporting, and unified the core verification command to `make check-core`.

## [0.23.0] - 2026-12-16

### Added
- `THREAT-MODEL.md`: Added Quark's formal Threat Model (`threat-model-format: 1`) documenting principals (`P1`–`P4`), assets (`A1`–`A4`), 7 attack surfaces (`S1`–`S7`), and 21 enforced security invariants (`I1`–`I21`, `G1`–`G2`), linked from `README.md`.
- `Dockerfile`, `docker-compose.yml`, `Makefile`, `.gitignore`: Added zero-host-dependency security auditing infrastructure — pinned `cargo-geiger` (`0.14.0`), `cargo-deny` (`0.22.3`), and `cargo-llvm-cov` (`0.9.4`) inside `quark-core` (`rust:1-slim` by SHA-256 digest), added an offline `audit-node` (`node:lts-slim` + `git`, `network_mode: none`) service, added `make build-audit-docker`, `make audit-unsafe`, `make audit-unsafe-mac`, `make audit-secrets` (using `betterleaks` v2.0.3 pinned by SHA-256), `make audit-supply-chain`, and `make security-check`, and git-ignored `security/`.
- Security regression tests across `quark-core`, `quark-git`, `quark-github`, `quark-terminal`, and `quark-ui` covering symlink escape, `discard_file_changes` traversal, prompt fence breakout, PR check URL scheme filtering, PTY paste-jacking, SSRF IP/scheme blocking, and Markdown image containment.

### Security
- **Repository Path & Symlink Containment (`quark-core`, `quark-git`, `quark-ui`):** Added `quark_core::resolve_safe_repo_path`, skipped symlinks in `FileTree::scan`, enforced canonical `repo_root` containment across editor open/reload/save, branch checkout reload, persisted tab restore, and PR diff navigation (with explicit exception only for `settings.json`), hardened `discard_file_changes` against `..` and intermediate directory symlinks, and required regular files bounded via `Read::take` in `read_file_for_editor` (blocking `/dev/zero`, `/dev/urandom`, and FIFOs).
- **SSRF & Resource Hardening in Remote Image Fetcher (`quark-ui`):** Hardened `QuarkHttpClient` (`http_client.rs`) with `validate_remote_http_url` / `is_blocked_ip` (rejecting non-HTTP(S) schemes, credentials, `localhost`, loopback, RFC1918, CGNAT, ULA, and link-local/metadata IPs on every hop), manual redirect handling (max 3 hops), `--proto =http,https --proto-redir =http,https --max-redirs 0 --globoff --max-filesize --`, bounded concurrency (`8`), and bounded `Read::take` stdout reading.
- **Markdown Image Containment & Linear Normalization (`quark-ui`):** Constrained `resolve_markdown_image_target` to regular files inside `repo_root` within `MAX_IMAGE_FILE_BYTES`, and eliminated quadratic `O(n²)` UI-thread scans in `collapse_picture_blocks`, `convert_badge_paragraphs`, and `try_parse_badge_row`.
- **PTY Paste-Jacking Protection (`quark-terminal`, `quark-ui`):** Added `TerminalSession::paste_str` and `format_terminal_paste` honoring `TermMode::BRACKETED_PASTE`, stripping embedded `\x1b[200~`/`\x1b[201~`, and neutralizing CR/LF and ESC when bracketed paste is disabled.
- **External URL Scheme Filtering (`quark-github`, `quark-ui`):** Restricted `PrCheck.link` in `parse_pr_checks_json` and `review_panel.rs` (`cx.open_url`) to `https://` and `http://` schemes only.
- **Prompt Injection Hardening (`quark-core`):** Updated `"Copy for Agent"` and `"Ask My CLI to Review"` formatters (`review.rs`) with dynamic backtick fence lengths, inline metadata sanitization, and explicit untrusted-data framing.
- **Defensive Resource & Worktree Limits (`quark-core`, `quark-git`, `quark-github`, `quark-ui`):** Added a 30s timeout and bounded stdout/stderr readers to `ProcessGhRunner::run`, bounded diff/patch/search/watcher memory and queue caps, validated linked worktrees via `wt.validate()` and matching `commondir`, and moved `extract_hunk_context` in `changes/diff_view.rs` from per-frame rendering to lazy on-click evaluation.

## [0.22.0] - 2026-12-16

### Added
- `THIRD_PARTY_NOTICES.md`: Added centralized third-party license attributions and trademark notices covering Lucide Icons (ISC License via `gpui-kit`), Simple Icons (CC0-1.0 artwork dedication + nominative trademark disclaimer for the 12 embedded language file-type SVGs), `gpui-kit` / `gpui` (Apache-2.0), and `cargo-deny` crate auditing.

### Changed
- `README.md`: Linked `THIRD_PARTY_NOTICES.md` under the License section and removed public `ROADMAP.md` links.
- `.gitignore`: Untracked `ROADMAP.md` from Git so roadmap tracking remains local-only.

## [0.21.0] - 2026-12-16

### Added
- `Dockerfile`, `Makefile`, `.github/workflows/ci.yml`: Integrated `llvm-tools-preview` and `cargo-llvm-cov` into the zero-host-dependency Docker image, added `make coverage-core`, `make coverage-ui`, and `make test-e2e` targets, and wired coverage reporting (`core` job) plus headless UI E2E execution (`macos` job) into CI.
- `crates/quark-git`, `crates/quark-github`, `crates/quark-terminal`: Closed critical unit-test coverage gaps (`discard_file_changes` across tracked/untracked/unborn HEAD and invalid path checks in `commit.rs`, PTY resize/dirty/exit lifecycle and ANSI/RGB color mapping in `quark-terminal`, `list_open_prs` / `unresolveReviewThread` / `markFileAsViewed` / error classification in `client.rs`, and `GIT binary patch` / multi-hunk / truncation in `patch.rs`), lifting core line coverage from `89.34%` to `92.94%`.
- `crates/quark-ui`: Added `SharedGhRunner`, `QuarkEnv` (GPUI `Global` for thread-safe isolated storage/settings and scripted `gh` execution without `unsafe` env mutation), and `init_app(cx)` shared by production launch and headless tests.
- `crates/quark-ui/tests/`: Added 5 black-box GPUI headless E2E regression test suites (`e2e_welcome_and_launch`, `e2e_files_and_editor`, `e2e_changes_and_local_review`, `e2e_pull_requests`, `e2e_overlays_and_terminal` — 10 tests) exercising real temporary Git repos, isolated persistence, clipboard handoff (`"Copy for Agent"` / `"Ask CLI to Review"`), and scripted `gh` mutations via `gpui-kit` `test-support`.
- `docs/references/quark-ui.md`: Documented the black-box E2E architecture, `QuarkEnv` isolation pattern, and `make test-e2e` verification command.

### Fixed
- `crates/quark-ui`: Added a root `FocusHandle` (`shell.focus`) to `WorkspaceView` and focused it on initialization so global keyboard shortcuts (`Cmd+P`, `Cmd+Shift+F`, `Cmd+B`, `Ctrl+\``) work immediately upon opening a workspace window (discovered by E2E tests).
- `crates/quark-ui`: Added `.flex_wrap()` to the Pull Request detail action bar (`Ask CLI to Review`, `Review`, `Copy Unresolved`) so the third button no longer clips at the default `280px` sidebar width (discovered by E2E tests).

## [0.20.0] - 2026-12-16

### Added
- `crates/quark-git`: Added `discard_file_changes(root, rel_path)` to revert tracked files to `HEAD` (discarding staged and unstaged changes) and remove untracked files.
- `crates/quark-ui`: Added contextual local rollback (`↺`) buttons in both the **Files** tree and **Changes** sidebar, automatically reloading open tabs and refreshing repository state.
- `crates/quark-ui`: Added `chrome::loading_overlay` featuring a large rotating Quark logo spinner (`64px`) with contextual status text, wired separately to `list_loading` (sidebar PR list fetch) and `detail_loading` (Review Surface PR detail fetch).

### Changed
- `crates/quark-ui`: Promoted **Pull Requests** (`PRs | Files | Changes`) as the primary default sidebar/mode view (`LaunchConfig::default().initial_view = SidebarView::PullRequests`) to align with Quark's Review Surface focus.
- `crates/quark-ui`: Stopped auto-selecting a PR on initial list fetch so users explicitly choose which Pull Request to review from the sidebar.
- `crates/quark-ui`: Colored modified/added/deleted/untracked filenames in the **Files** sidebar to match their Git status badge color.

### Fixed
- `crates/quark-ui`: Fixed **Split** diff view in both **Pull Requests** and **Changes** so left/right columns remain strictly `50/50` of the viewport across window resizes and file switches, with independent horizontal scrollbars (`overflow_x_scrollbar()`) for long lines.

## [0.19.0] - 2026-12-16

### Added
- `Cargo.toml`, `clippy.toml`: Configured centralized `[workspace.lints]` (`unsafe_code = "forbid"`, `clippy::unwrap_used = "warn"`, `clippy::expect_used = "warn"`) inherited across all 6 crates, paired with `allow-unwrap-in-tests = true` and `allow-expect-in-tests = true`.
- `docs/rust-coding-guidelines.md`: Documented Quark's idiomatic Rust Clean Code, Domain-Driven Design (DDD), pragmatic Hexagonal Architecture (Bounded Contexts, Functional Core / Imperative Shell, static-dispatch `trait` Ports, explicit OOP anti-patterns), soft module/function size guardrails, dead-code audit & minimal visibility rules, and GPUI decomposition conventions.
- `docs/references/quark-ui.md`: Added missing per-crate reference for `quark-ui` documenting its modular `workspace/` architecture, sub-state boundaries, and minimal public API.
- `crates/quark-github`: Added the `GhCommandRunner` outbound port trait, `ProcessGhRunner` concrete adapter, `GhClient::with_runner(...)` static-dispatch constructor, and offline `FakeGhRunner` unit tests covering all `GhClient` operations.
- `crates/quark-ui`: Added pure unit tests for extracted workspace domain helpers (`PrThreadFilter::matches`, `select_target_pr_number`, `viewed_progress`, `filter_switcher_entries`, `build_switcher_items`, `step_match_index`, `format_byte_size`, and `next_active_tab_after_close`).

### Changed
- `crates/quark-ui`: Decomposed the 7,608-line `workspace.rs` monolith into a slim 655-line root coordinator (`WorkspaceView`) backed by 6 cohesive sub-state structs (`ShellState`, `EditorWorkspaceState`, `ChangesState`, `PullRequestState`, `OverlayState`, `TerminalDrawerState`) and 16 vertical domain modules (`workspace/shell.rs`, `actions.rs`, `editor.rs`, `editor_pr_overlay.rs`, `changes/{sidebar,diff_view}.rs`, `pull_requests/{sidebar,review_panel,diff_view,thread_card}.rs`, `overlays/branch_switcher.rs`, `terminal.rs`).
- `crates/quark-github`: Split the 1,376-line `src/lib.rs` into focused hexagonal modules (`error.rs`, `model.rs`, `codec.rs`, `patch.rs`, `client.rs`) with a backward-compatible facade in `lib.rs` and deduplicated `gh` CLI error classification.
- `crates/quark-ui`: Narrowed internal module visibility in `src/lib.rs` from `pub mod` to crate-private `mod` so `rustc` automatically enforces dead-code detection.
- `AGENTS.md`, `ROADMAP.md`, `docs/references/quark-core.md`, `docs/references/quark-github.md`, `docs/references/quark.md`: Synchronized crate references and removed stale `v0.15.x` / `v0.16.0` migration wording.

### Fixed
- `crates/quark-ui`: Replaced silent `let _ =` disk I/O error discards in `persist_state`, `persist_comments`, `on_open_settings`, and `RecentWorkspacesStore::save` so persistence failures surface in the status bar or stderr.

### Removed
- Removed confirmed dead code across the workspace: `quark_github::CRATE_NAME`, `quark_terminal::CRATE_NAME`, `quark_ui::diff_view::{InlineThread, InlineThreadKind}`, and `quark_ui::chrome::ButtonTone::Success`.

## [0.18.0] - 2026-12-16

### Added
- `crates/quark-ui`: Added stateless UI primitive helpers (`chrome.rs`: `island`, `button(ButtonTone)`, `icon_button`, `segmented_track`, `segment_item`, `pill_badge`, `accent_card`, `overlay_card`) for consistent borders, radii, elevation, and hover/active states across Workspace and Welcome views.
- `crates/quark-ui`: Added WCAG 2.1 `contrasting_foreground()`, `with_alpha()`, and `hsla_rgba()` helpers in `theme.rs` so custom `"accent"` hex overrides in `settings.json` automatically preserve readable foreground contrast, tints, and borders.
- `crates/quark-ui`: Added a unified empty-canvas splash (`render_empty_canvas`) shared across **Files**, **Changes**, and **Pull Requests** when no file or PR is selected.

### Changed
- `crates/quark-ui`: Evolved `QuarkPalette` to **Warm Carbon** (Dark) and **Warm Paper** (Light) with **Electric Cyan** brand accent, refreshed syntax highlighting to **Quark Warm Editorial**, and upgraded `sync_gpui_theme()` to use `gpui-kit`'s drift-free `Theme::update(...)` path across inputs, textareas, scrollbars, carets, selections, and radii.
- `crates/quark-ui`: Adopted a **Floating Islands** desktop silhouette (`bg_shell` frame + `8px` rounded inset panels with `6px` gutters) across Editor/Diff, Sidebar, Terminal, and Welcome Window.
- `crates/quark-ui`: Replaced the vertical `44px` Activity Rail with a 3-zone top titlebar featuring a centered **Segmented Mode Switcher** (`Files | Changes | PRs` with live count badges), hero `Copy for Agent` CTA, and compact utility icon triggers (`Search`, `Terminal`, `Settings`, `Sidebar`), reclaiming horizontal space for side-by-side diffs.
- `crates/quark-ui`: Upgraded editor tabs to capsule/pill tabs with a Quark orbital dot indicator, migrated diff/PR inline cards to `accent_card` with styled `BOT` badges, elevated modal overlays with keyboard-hint footers, and aligned terminal ANSI/cursor colors and `WelcomeView` with the new palette.
- `docs/rust-coding-guidelines.md`: Updated layout defaults to reflect the right-default collapsible Sidebar Island paired with the top Segmented Mode Switcher.

### Fixed
- `crates/quark-ui`: Fixed GPUI border-color overwrite on local review and PR thread cards so the perimeter keeps `border_subtle` while only the dedicated `3px` left strip carries the semantic accent color.
- `crates/quark-ui`: Replaced 31 hardcoded status/overlay hex colors in `workspace.rs` with calibrated semantic palette tokens for Dark and Light parity.
- `crates/quark-ui`: Updated `compute_terminal_grid()` to use dynamic `sidebar_width` and Floating Island gutters instead of hardcoded Activity Rail (`44px`) and sidebar (`260px`) widths.

## [0.17.0] - 2026-12-15

### Added
- `crates/quark-ui`: Wired standard macOS/editor shortcuts (`Undo`, `Redo`, `Cut`, `Copy`, `Paste`, `Select All`, `Find in File`, `Zoom In`/`Zoom Out`/`Reset Zoom`, `Close Tab`/`Close Window`, `Quit`) into the native macOS menu bar (*File*, *Edit*, *Selection*, *View*).
- `crates/quark-ui`: Enabled built-in `EditorState` `SearchPanel` (`Cmd+F`), added an inline Diff Find bar (`Cmd+F`) and unified patch copy (`Cmd+C`) in the Diff Viewer, and added session zoom (`Cmd+=` / `Cmd+-` / `Cmd+0`, clamped `9..=28`) across Editor, Diff, Markdown, and Terminal.
- `crates/quark-ui`: Added `Terminal` key context (`Cmd+C` copies visible terminal snapshot via `snapshot_to_clipboard_text`, `Cmd+V` pastes into PTY while keeping `Ctrl+C`/`Ctrl+Z` intact) and `Cmd+W` / `Cmd+Shift+W` window-closing ergonomics across `WorkspaceView` and `WelcomeView`.

### Fixed
- `crates/quark-ui`: Bound `Cmd+Shift+F` (`OpenProjectSearch`) in `"Input"` context so *Find in Project* is not shadowed by `gpui-base`'s `Replace` action while editing.

## [0.16.0] - 2026-12-15

### Added
- `crates/quark-core`: Added `default_config_dir()`, native OS storage resolution (`~/Library/Application Support/Quark/` on macOS, `$XDG_CONFIG_HOME` / `$XDG_DATA_HOME` on Linux, `%LOCALAPPDATA%\Quark\` on Windows), `RecentWorkspacesStore` (`recent_workspaces.json` with atomic writes, canonicalized dedupe, 20-entry cap, and corrupt-JSON fallback), and `format_display_path()`.
- `crates/quark-ui`: Added `WelcomeView` (native Welcome / Launcher window with **Open Local Repository...**, **Open GitHub PR URL** input, and **Recent** list), native `NSOpenPanel` folder picker (`Cmd+O`), dynamic `File → Open Recent` submenu, `File → Welcome Window` (`Cmd+Shift+N`), `File → Open GitHub PR...` (`Cmd+Shift+O`), multi-window support, and Dock `on_reopen` support.
- `crates/quark-ui`: Embedded theme-aware Quark SVG brand logos (`brand/quark_logo.svg` and `brand/quark_logo_light.svg`) across `WelcomeView`, empty-editor splash state, and the workspace top titlebar.

### Changed
- `crates/quark`, `Cargo.toml`, `Makefile`: Removed `clap` and CLI subcommands (`diff`, `pr`), simplifying `crates/quark` to a desktop-first entrypoint (`LaunchTarget::Welcome` by default, ignoring macOS `-psn_*` flags, with optional `quark [path]`). Updated `make dev` to launch the Welcome Window and added `make dev-repo`.

## [0.15.1] - 2026-12-15

### Changed
- `ROADMAP.md`, `README.md`, `AGENTS.md`, `docs/rust-coding-guidelines.md`, `docs/references/quark-core.md`, `docs/references/quark.md`: Aligned product architecture and roadmap to a classic native desktop app (`Quark.app`) with an optional single-path command-line launcher (`quark [path]`) instead of a subcommand CLI.
- `ROADMAP.md`, `docs/rust-coding-guidelines.md`, `docs/references/quark-core.md`: Standardized settings and workspace/review persistence to native OS storage (`~/Library/Application Support/Quark/` on macOS; XDG on Linux and `%LOCALAPPDATA%` on Windows in `v1.1.0+`), scheduled for implementation in `v0.16.0`.

## [0.15.0] - 2026-12-14

### Added
- `crates/quark-core`: Added `editor.inline_pr_comments` setting (default `true`) with hot-reload support.
- `crates/quark-ui`: Added `PrThreadSpacerProvider` (`gpui_kit::component::input::SpacerProvider`) and an inline PR comment cards overlay directly between lines of the Tree-sitter editor, supporting reply, resolve/unresolve, "Copy for Agent", `PrThreadFilter`, and an `Inline` toggle in the editor tab bar.

## [0.14.0] - 2026-12-14

### Added
- `crates/quark-git`: Added `branch` module (`list_local_branches`, `checkout_local_branch`, `list_worktrees`, `BranchEntry`, `WorktreeEntry`) and `GitError::CheckoutError` / `GitError::WorktreeQuery` supporting both SHA-1 and SHA-256 repositories.
- `crates/quark-ui`: Interactive top-bar Git branch & worktree switcher (`OverlayKind::BranchSwitcher`) with live filtering, keyboard navigation, safe local branch checkout, and seamless worktree switching.

## [0.13.2] - 2026-12-11

### Changed
- `README.md`: Simplified intro copy and removed redundant copyright line from the License section.
- `README.md`, `CONTRIBUTING.md`, `ROADMAP.md`, `AGENTS.md`, `CHANGELOG.md`, `docs/rust-coding-guidelines.md`: Removed explicit third-party editor comparisons and tightened license guardrail wording.
- `.github/workflows/security.yml`: Removed `paths-ignore` so `cargo-deny` always runs as a required status check on every PR.

## [0.13.1] - 2026-12-11

### Added
- `crates/quark-core`: Added `markdown_preview_max_width` setting (default `1000`px, `0` = full width) with hot-reload support.

### Changed
- `README.md`: Removed the `Development (Hybrid Docker + GNU Make)` section (already covered in `AGENTS.md` and `CONTRIBUTING.md`).
- `AGENTS.md`: Added `make audit` to the Dockerized core targets list in section 5.

### Fixed
- `crates/quark-ui`: Polished Markdown preview with a clean native layout respecting user `font_family`/`font_size`, uniform left alignment, theme-aware `<picture>` logo & inline badge row normalization, relative image resolution, and a lightweight `QuarkHttpClient` for remote badges/images.

## [0.13.0] - 2026-12-11

### Added
- `Cargo.toml` & `crates/quark-ui`: Expanded `gpui-kit` Tree-sitter grammars (`tsx`, `markdown-inline`, `html`, `css`, `make`, `diff`, `c`, `cpp`, `ruby`, `java`, `kotlin`, `swift`, `graphql`, `proto`, `lua`, `zig`, `cmake`, `svelte`, `astro`), filename/extension detection (`Dockerfile`, `Makefile`, `Cargo.lock`, `.env*`, etc.), and full 41-scope `quark-dark`/`quark-light` `HighlightTheme` syntax token coverage.
- `crates/quark-ui`: Toggleable `Preview` / `Source` mode for Markdown (`TextView::markdown`) and SVG files, plus native raster image preview (`.png`, `.jpg`, `.jpeg`, `.webp`, `.gif`).
- `crates/quark-ui`: Enriched status bar showing cursor `Ln/Col`, detected indentation (`Spaces`/`Tabs`), `UTF-8`, language, Git branch, and clickable active PR unresolved badge.

### Changed
- `ROADMAP.md`: Split Top-Bar Git Branch & Worktree Switcher (`v0.14.0`) and Inline PR Comment Cards (`v0.15.0`) into dedicated milestones.

### Fixed
- `crates/quark-ui`: Fixed **Split** diff mode in *Pull Requests* so it renders side-by-side left/right columns instead of collapsing to a single inline column.

## [0.12.0] - 2026-12-11

### Added
- `crates/quark-github`: `PrReviewEvent` (`Approve`, `RequestChanges`, `Comment`), `GhClient::submit_pr_review` (`addPullRequestReview` GraphQL mutation), `validate_pr_review_input`, and `PullRequestSummary.review_decision`.
- `crates/quark-git`: `RepoSnapshot.staged_paths` / `unstaged_paths`, plus `stage_file`, `unstage_file`, `stage_all`, `unstage_all`, and `commit_staged` (`CommitResult`) supporting both SHA-1 and SHA-256 repositories.
- `crates/quark-ui`: Inline PR Review composer (`Approve` / `Request Changes` / `Comment`) with review decision badges in *Pull Requests*; split *STAGED CHANGES* / *UNSTAGED CHANGES* sections, per-file stage/unstage toggles, and Quick Commit panel in *Changes*; resizable sidebar across all sections (*Files*, *Changes*, *Pull Requests*).

## [0.11.0] - 2026-12-11

### Added
- `crates/quark-github`: PR Markdown description (`PullRequestDetail.body`) and CI checks integration via `gh pr checks` (`PrCheck`, `PrCheckStatus`, `PrChecksSummary`, `summarize_pr_checks`, `parse_pr_checks_json`, `GhClient::fetch_pr_checks`).
- `crates/quark-core`: `"Ask My CLI to Review"` structured prompt serializer (`format_review_request_for_agent`, `ReviewRequestContext`, `ReviewRequestFile`, `ReviewRequestCheck`).
- `crates/quark-ui`: Collapsible PR Summary header with native Markdown (`TextView::markdown`), CI Checks rollup pill with refresh & expandable check links, and one-click `"Ask CLI to Review"` handoff in both *Pull Requests* and *Changes*.

## [0.10.0] - 2026-12-11

### Changed
- **Modular Agent Context:** Reorganized internal product/design docs into `docs/internal/` and narrowed `.gitignore` to `docs/internal/` so `docs/references/` is tracked in Git.
- **Per-Crate References:** Added bounded-context reference guides under `docs/references/` (`quark-core.md`, `quark-git.md`, `quark-github.md`, `quark-terminal.md`, `quark-ui.md`, `quark.md`).
- **Guidelines & Release Docs:** Extracted `docs/rust-coding-guidelines.md` (with curated Rust/GPUI rules) and `docs/pr-driven-releases.md`, and refactored root `AGENTS.md` into a lean progressive-disclosure index.

## [0.9.0] - 2026-12-11

### Added
- `crates/quark-github`: GitHub `viewerViewedState` file tracking (`PullRequestDetail.viewed_files`), `markFileAsViewed` / `unmarkFileAsViewed` GraphQL mutations (`GhClient::set_file_viewed`), and bot author detection (`is_bot_author`, `PrReviewComment.author_is_bot`, `PrReviewThread::is_bot_thread`).
- `crates/quark-ui`: Per-file `"Viewed"` checkboxes & diff header toggle with `X/Y reviewed` progress bar, thread filters (`All / Unresolved / Humans / Bots`), `BOT` author badges, and native Markdown rendering in PR review comments via `gpui-kit` (`TextView::markdown`).
- `ROADMAP.md` & `AGENTS.md`: Added Milestone 13 (`v0.14.0` Test Coverage Audit & Desktop UI E2E Testing) and updated subsequent milestone numbers.

## [0.8.0] - 2026-12-09

### Added
- `crates/quark-ui`: **PR Threads Visible While Editing** — added `"Edit File"` button in the PR diff header, auto-loaded active feature-branch PR threads, added a `PR #N · K threads` toggle pill in the editor tab bar, and rendered a collapsible right-side PR Threads panel alongside the editor with jump-to-line, `[Reply]`, `[Resolve/Unresolve]`, and `[Copy for Agent]`.

## [0.7.0] - 2026-12-09

### Added
- `crates/quark-github`: Remote GitHub URL & shorthand parser (`parse_github_target` supporting `https://github.com/owner/repo`, `https://github.com/owner/repo/pull/123`, `owner/repo#123`) and `GhClient::for_remote` (`gh pr diff -R owner/repo`) for reviewing any repository's PRs without a local clone.
- `crates/quark` & `crates/quark-ui`: `quark pr <github-url>` CLI support and Remote PR Review workspace mode (skipping local Git/FileTree/Watcher initialization).

## [0.6.0] - 2026-12-09

### Changed
- **Rebrand to Quark:** Updated product name, tagline (*"The native code review surface for AI coding CLIs."*), CLI/UI strings, `Cargo.toml` metadata (`repository = "https://github.com/equationlabs/quark"`), `README.md`, `ROADMAP.md`, `AGENTS.md`, `CONTRIBUTING.md`, `Makefile`, `Dockerfile`, and `deny.toml`.

## [0.5.1] - 2026-12-09

### Changed
- Updated `ROADMAP.md`, `AGENTS.md`, and internal PRD v2 to align with Quark's positioning as a **Native Code Review Surface** and a 1-feature-per-milestone schedule (`v0.6.0` Rebrand → `v1.0.0` Packaging & Landing Page).
- Added `paths-ignore` (`**/*.md`, `LICENSE`, `.gitignore`, `assets/**`) to `.github/workflows/ci.yml` and `.github/workflows/security.yml` to skip CI on documentation/asset-only changes.

## [0.5.0] - 2026-12-09

### Added
- `crates/quark-github`: Native GitHub Pull Request client (`GhClient` via `gh` CLI / GraphQL API) with open PR listing, inline review thread fetching, `gh pr diff` unified diff parser (`parse_unified_diff`), and mutations (`reply_to_thread`, `set_thread_resolved`, `create_review_thread`).
- `crates/quark-core`: `"Copy for Agent"` Markdown serializer for GitHub PR review threads (`format_pr_threads_for_agent`) including PR `#`, comment URLs, diff hunk context, and full thread conversations.
- `crates/quark-ui`: **Pull Requests** sidebar with open PR list, unresolved thread badges, changed files list, shared Inline/Split Diff Viewer with inline PR thread cards (`[Reply]`, `[Resolve/Unresolve]`, `[Copy for Agent]`), inline new-comment composer, and `quark pr [number]` auto-selection.

## [0.4.1] - 2026-12-09

### Fixed
- `crates/quark-ui`: Added dedicated **Terminal** (`IconName::SquareTerminal`) and **Search** (`IconName::Search`) icons to the Activity Rail, added `Cmd+J` / `Ctrl+J` shortcut alongside `Ctrl+\`` for non-US keyboards, styled the status bar Terminal toggle button, fixed vertical Flexbox sizing (`min_h_0`) in `render_editor_area` and `render_diff_viewer`, added dynamic PTY column resizing on window/sidebar toggle with inline cursor positioning, and made File Tree folders collapsed by default.

## [0.4.0] - 2026-12-08

### Added
- `crates/quark-core`: Fast fuzzy file finder (`fuzzy_find_files` via `nucleo-matcher`) and `.gitignore`-aware project-wide full-text search (`search_project` via `grep-searcher` + `grep-regex` with case-sensitive, regex, and binary-skipping support).
- `crates/quark-terminal`: Native PTY terminal backend (`TerminalSession` powered by `alacritty_terminal`) with ANSI 16/24-bit color snapshot rendering, resize, and live output dirty-tracking.
- `crates/quark-ui`: Embedded **Terminal Drawer** (`Ctrl+\``), **Fuzzy Finder** (`Cmd+P` / `Ctrl+P`), **Project Search** (`Cmd+Shift+F` / `Ctrl+Shift+F`), `[profile.dev.package."*"] opt-level = 3` for snappy local `make dev` performance, and expanded native macOS menus.

## [0.3.0] - 2026-12-08

### Added
- `crates/quark-git`: Structured diff engine (`compute_diff`, `detect_base_branch`) supporting working tree + staged + untracked files and base-branch (`merge_base`) comparisons for both SHA-1 and SHA-256 repositories.
- `crates/quark-core`: Zero-pollution local review comment persistence (`ReviewStore` under `~/.local/share/quark/workspaces/<repo-hash>/comments.json`) and `"Copy for Agent"` Markdown prompt serializer (`format_comments_for_agent`).
- `crates/quark-ui`: Shared **Unified Diff + Inline Threads** viewer (`Inline` and `Split` side-by-side modes), inline comment composer (`+` gutter button, `Shift+Click` line ranges, `[Edit]`, `[Delete]`, `[Copy for Agent]`), **Changes** sidebar with `[Working Tree | vs <base>]`, pending comments summary + **Clear All**, and global **`Copy for Agent (N)`** clipboard button.

## [0.2.0] - 2026-12-08

### Added
- `crates/quark-ui`: Native GPUI desktop shell (`gpui-kit 0.13.0`) with `quark-dark` / `quark-light` themes and Electric Cyan (`#38BDF8` / `#0284C7`) accent.
- Right-side **Activity Rail** (`Files`, `Diff`, `PRs`, `Cfg`) + collapsible **Workspace Sidebar** (`Cmd+B`), configurable to left/right via `~/.config/quark/settings.json`.
- Interactive File Tree with Git status badges (`M`, `A`, `D`, `?`, `R`, `!`), **"Modified"** filter toggle, and live disk auto-reload for clean tabs.
- Multi-tab Tree-sitter code editor (`Cmd+S` save, `Cmd+W` close, `Cmd+,` open settings) with Nerd Font + ligatures and binary / `>5 MiB` file guardrails.
- `crates/quark`: Native CLI entrypoint (`quark .`, `quark diff`, `quark pr [number]`) and macOS CI job (`macos-15`).

## [0.1.0] - 2026-12-08

### Added
- Hybrid Docker + GNU Make orchestration (`Dockerfile`, `docker-compose.yml`, `docker-compose.dev.yml`, `Makefile` with `fmt`, `lint`, `audit`, `test-core`, and `check-core`).
- Cargo workspace (`0.1.0`, Rust edition `2024`, `Apache-2.0`) with `quark-core`, `quark-git`, `quark-github` (scaffold), and `quark-terminal` (scaffold).
- `quark-git`: repository inspection (`inspect_repo`) with branch detection and status badges supporting both SHA-1 and SHA-256 repositories.
- `quark-core`: `~/.config/quark/settings.json` loader + `SettingsWatcher` hot-reload, zero-pollution atomic workspace state persistence, `.gitignore`-aware `FileTree` + `filter_modified`, and debounced `WorkspaceWatcher`.
- GitHub Actions workflows: `ci.yml` (`fmt`, `clippy`, `test`) and `security.yml` (`cargo-deny` advisories + Apache-2.0/MIT license guardrail via `deny.toml`).

## [0.0.2] - 2026-12-08

### Added
- `LICENSE` (Apache License 2.0, Copyright 2026 Raul Castellanos / Equation Labs).
- `CONTRIBUTING.md` covering scope, hybrid Docker/Make setup, PR workflow, and license guardrails.
- `Contributing` and `License` sections in `README.md`.

## [0.0.1] - 2026-12-08

### Added
- Initial repository foundation (`README.md`, `ROADMAP.md`, `AGENTS.md`, `CHANGELOG.md`, and `.gitignore`).
- Vector brand logo & macOS app icon SVGs under `assets/`.
