# `quark-core` — Core Non-UI Services

## Purpose & Boundaries
`quark-core` owns all OS-agnostic, non-UI domain logic for Quark: user settings, zero-pollution workspace state persistence, local review comments & AI handoff formatting, `.gitignore`-aware file tree scanning, debounced filesystem watching, and fuzzy/full-text search.

**Must NOT depend on:** `gpui`, `gpui-kit`, `quark-ui`, or any macOS-specific frameworks. Must compile and pass all tests inside the Linux Docker container.

## Module Map & Public APIs
- `src/settings.rs`:
  - `Locale` (`En`, `Es`, `It`, `De`, `Fr`), `detect_system_locale()`, `Locale::from_system_tag`, `Locale::from_apple_languages_output` — supported UI locales with OS auto-detection on first launch via `Settings::load_or_detect`.
  - `Settings`, `EditorSettings`, `SidebarPosition`, `ThemeMode` — opaque internal settings persisted atomically via `Settings::save_to_path` (`~/Library/Application Support/Quark/settings.json` on macOS; `$XDG_CONFIG_HOME/quark/settings.json` on Linux).
  - Pure validation & normalization helpers: `normalize_hex_accent`, `clamp_font_size`, `clamp_line_height`, `clamp_tab_size`, `clamp_markdown_max_width`, `normalize_gitlab_host`.
  - `SettingsWatcher` & `SettingsEvent` — retained non-UI `notify` watcher API.
- `src/state.rs`:
  - `WorkspaceState`, `RecentWorkspacesStore`, `RecentWorkspaceEntry`, `RecentWorkspaceTarget`, `WindowGeometryStore`, `DisplayWindowBounds`, `SavedWindowBounds`, `WindowKind`, `WindowMode`, `clamp_window_bounds_to_display` — persisted open tabs, active file, sidebar visibility, `modified_only_filter`, recent repositories (`recent_workspaces.json`), and per-display window geometry (`window_geometry.json` with legacy `last_display_uuid` fallback).
  - `default_data_dir()`, `workspace_hash()`, `workspace_state_dir()` — stores per-workspace state under `<data_dir>/workspaces/<repo-hash>/state.json` via atomic temp-file + rename (`~/Library/Application Support/Quark/` on macOS; `$XDG_DATA_HOME/quark/` on Linux).
- `src/review.rs`:
  - `ReviewStore`, `ReviewComment`, `HandoffContext` — local inline review comments persisted per workspace.
  - `format_comments_for_agent()` — serializes local review comments into structured Markdown for AI CLIs.
  - `format_pr_threads_for_agent()`, `PrThreadHandoff`, `PrThreadComment` — serializes GitHub PR threads (with PR `#`, comment URLs, and diff hunk context) for AI CLIs.
  - `format_review_request_for_agent()`, `ReviewRequestContext`, `ReviewRequestFile`, `ReviewRequestCheck` — serializes a PR or local branch diff into a structured `"Ask My CLI to Review"` prompt.
- `src/tree.rs`:
  - `FileTree`, `FileNode` — `.gitignore`-aware directory scanner backed by `ignore::WalkBuilder`, supporting **"Modified Files Only"** filtering.
- `src/fs_ops.rs`:
  - `CreateEntryKind` (`File`, `Directory`), `MoveOutcome` — safe workspace-bounded file/folder creation and move primitives.
  - `validate_relative_entry_path()`, `create_workspace_entry()` — rejects traversal, absolute paths, `.git`, NUL/backslashes, symlink escapes, and overwrites (`OpenOptions::create_new(true)`).
  - `validate_move_entry()`, `move_workspace_entry()` — blocks moving a folder into itself/descendants, rejects symlinks and `.git`, detects same-parent no-ops, and refuses to overwrite existing destinations.
  - `validate_rename_entry()`, `rename_workspace_entry()` — single-segment rename within the current directory, supporting case-only renames on APFS while refusing collisions, traversal, `.git`, and symlinks.
  - `format_copy_name()`, `copy_workspace_entry()` — safe recursive copy with Finder-style copy suffixes, skipping `.git` and symlinks and blocking self-copies.
  - `validate_delete_entry()`, `delete_workspace_entry()` — rejects repository root, traversal, `.git`, and symlinks, deleting files or directories safely within `repo_root`.
- `src/watcher.rs`:
  - `WorkspaceWatcher`, `WorkspaceEvent` — debounced filesystem watcher for auto-reloading clean buffers and refreshing Git status.
- `src/search.rs`:
  - `fuzzy_find_files()` (`FuzzyMatch`) — `nucleo-matcher`-backed file finder (`Cmd+P`).
  - `search_project()` (`SearchOptions`, `SearchResults`, `SearchMatch`) — `grep-searcher` + `grep-regex` + `grep-matcher` project search (`Cmd+Shift+F`).
- `src/error.rs`:
  - `CoreError` — unified error enum for core operations.

## Key Conventions & Pitfalls
- **Zero Repo Pollution:** Never write untracked files (comments, state, temp files) into the target repository. All settings, recent repositories, and workspace/review state live under Quark's native OS storage directory (`~/Library/Application Support/Quark/` on macOS and XDG directories on Linux as of `v0.16.0`).
- **`ignore::WalkBuilder` in tests:** Temp directories without `.git` require `.require_git(false)` on `WalkBuilder` so `.gitignore` rules are still honored in unit tests.
- **`grep-matcher` trait:** Calling `RegexMatcher::find` requires `use grep_matcher::Matcher as _;` in scope.

## How to Verify
```bash
make fmt
make check-core
```
