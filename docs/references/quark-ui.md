# `quark-ui` — Native GPUI Desktop Shell & Code Review Surface

## Purpose & Boundaries
`quark-ui` is Quark's **Primary / Driving Desktop Adapter** built on **GPUI** via **`gpui-kit`**. It owns the Welcome / Launcher window, Workspace window, Floating Islands visual chrome, themes, Tree-sitter editor, diff/PR surfaces, overlays, and embedded terminal drawer.

**Platform constraint:** Depends on macOS Apple Metal / CoreText / AppKit via `gpui-kit`, so it builds and tests on the macOS host (`make check-mac`, `make test-ui`).

**Minimal Visibility Boundary:** Only the application launch surface (`SidebarView`, `LaunchConfig`, `LaunchTarget`, `SharedGhRunner`, `SharedGlabRunner`, `SharedLspLauncher`, `QuarkEnv`, `init_app`, `run`, `refresh_app_menus`, `open_welcome_window`, `open_settings_window`, `open_workspace_window`, `open_repository_picker`, `record_local_recent_and_refresh_menus`) is `pub`. Internal UI modules (`WelcomeView`, `SettingsView`, `WorkspaceView`) remain crate-private (`mod`) so `rustc` automatically detects dead code and integration E2E tests are enforced to be strictly black-box.

---

## Module Map

### Shell, Visual System & Supporting Services
- `src/lib.rs` — GPUI actions, keybindings, native macOS menus (*Quark*, *File*, *Edit*, *Selection*, *View*), and window launchers.
- `src/welcome.rs` — Standalone `WelcomeView` (`Entity`) for launching recent repos, opening local folders (`NSOpenPanel`), opening GitHub PR / GitLab MR URLs, and displaying `gh` / `glab` CLI availability status.
- `src/settings.rs` (+ `src/settings/controls.rs`, `src/settings/sections.rs`) — Singleton native `SettingsView` (`Cmd+,`) with categorized preferences (*Appearance*, *Typography*, *Editor*), atomic persistence via global `AppSettings`, live updates across all windows, and zero user-facing JSON editing.
- `src/i18n.rs` (+ `src/i18n/{en,es,it,de,fr}.rs`) — Compile-time-exhaustive static translation catalog for English, Spanish, Italian, German, and French with live updates across windows and native menus (language selectable exclusively in Settings, auto-detected from OS on first launch).
- `src/theme.rs` — `QuarkPalette` (`quark-dark` / `quark-light`, Warm Carbon + Electric Cyan accent), `sync_gpui_theme`, and `build_highlight_theme`.
- `src/chrome.rs` — Reusable Floating Islands UI primitives (`island`, `button`, `icon_button`, `segmented_track`, `segment_item`, `pill_badge`, `accent_card`, `overlay_card`).
- `src/assets.rs` — Embedded SVG brand logos, GitHub/GitLab forge logos (`forge_logo_path`), Lucide icons, and language/file icon resolver (`QuarkAssets`, `resolve_file_icon`).
- `src/language.rs` — Tree-sitter language detection, indentation detection, preview kind detection (`Markdown`, `Svg`, `RasterImage`), and safe file reader.
- `src/markdown.rs` — Markdown normalization for native `TextView` preview, local/remote image URI resolution, and safe internal repository link resolution (`resolve_markdown_link_target`).
- `src/diff_view.rs` — Shared pure diff helpers (`DiffMode`, `build_split_rows`, `extract_hunk_context`, `collect_diff_match_lines`, `format_diff_patch`).
- `src/terminal_view.rs` — Pure PTY keystroke encoder (`keystroke_to_pty_bytes`), palette resolver, and clipboard snapshot formatter.
- `src/http_client.rs` — `QuarkHttpClient` (`gpui_kit::http_client::HttpClient` adapter for remote images inside Markdown previews).

### Modular Workspace Architecture (`src/workspace.rs` + `src/workspace/`)
`WorkspaceView` composes **6 cohesive domain sub-state structs** instead of flat fields and slices features vertically:

- `src/workspace.rs` — Root `WorkspaceView`, decomposed `new()` (`wire_input_subscriptions`, `restore_persisted_tabs`, `trigger_initial_pr_refresh`), watcher polling (`WorkspaceWatcher` / `SettingsWatcher`), and top-level `Render::render`.
- `src/workspace/shell.rs` — `ShellState`, titlebar with top Segmented Mode Switcher, collapsible file-tree sidebar (with right-click context menu & drag-and-drop move wiring), resize handle, status bar, and empty canvas.
- `src/workspace/file_ops.rs` — `FileOpsState`, `FileClipboardMode`/`FileClipboardEntry`, `DraggedTreeEntry`, pure helpers (`resolve_context_target_dir`, `default_create_parent_dir`, `resolve_delete_target`, `resolve_paste_target_dir`, `format_relative_posix_path`, `estimated_context_menu_height`, `tab_affected_by_delete`, `prune_expanded_dirs`, `clamp_context_menu_position`, `can_drop_entry`, `remap_moved_path`, `remap_expanded_dirs`), right-click context menu (New, Cut/Copy/Paste, Copy Relative Path, Reveal in Finder, Rename, Delete), modals, and safe move/copy/rename/delete orchestration with open-tab, highlighter & LSP path sync.
- `src/workspace/actions.rs` — Global workspace actions, zoom (`clamp_zoomed_font_size`), `persist_state`, and search/copy fallbacks.
- `src/workspace/editor.rs` — `EditorWorkspaceState`, `OpenTab`, `DraggedEditorTab`, tab/file lifecycle, pure `format_byte_size` / `next_active_tab_after_close` / `reorder_tabs` / `should_activate_markdown_link`, keyboard/menu tab reordering (`MoveTabLeft` / `MoveTabRight`), internal Markdown link navigation (`open_markdown_link`), `render_tab_bar`, and `render_editor_area`.
- `src/workspace/editor_pr_overlay.rs` — `PrThreadSpacerProvider`, pure spacer-row estimation, inline PR comment cards in the editor, and editor PR threads side panel.
- `src/workspace/lsp.rs` — `LspWorkspaceState`, `DefinitionProvider` / `HoverProvider` adapters, deferred `ShowDocumentHandler` (strict repo-root boundary), debounced `didChange` sync, diagnostics counter & jump actions (`F12`, `Ctrl+-`, `F8`, `Shift+F8`), and graceful shutdown on drop.
- `src/workspace/changes.rs` — `ChangesState`, `CommentDraft`, local review comments, Git staging/commit actions, diff find (`step_match_index`), and local `"Ask CLI to Review"` handoff.
  - `src/workspace/changes/sidebar.rs` — Changes sidebar, quick commit box, staged/unstaged file rows, and pending comments panel.
  - `src/workspace/changes/diff_view.rs` — Local inline/split diff viewer and local inline comment threads.
- `src/workspace/pull_requests.rs` — `PullRequestState`, `PrThreadFilter`, pure `select_target_pr_number` / `viewed_progress`, async multi-forge (`GhClient` / `GlabClient`) orchestration, and PR/MR agent handoff.
  - `src/workspace/pull_requests/sidebar.rs` — Open PRs list and PR detail sidebar (header, viewed progress, action bar, changed files with inline comment bubbles).
  - `src/workspace/pull_requests/review_panel.rs` — Expandable CI checks rollup panel and `Approve` / `Request Changes` / `Comment` review composer.
  - `src/workspace/pull_requests/diff_view.rs` — PR diff viewer, hunks, split cells, and inline new-comment composer.
  - `src/workspace/pull_requests/thread_card.rs` — PR thread filter bar (`All / Unresolved / Humans / Bots`) and native Markdown PR thread cards.
- `src/workspace/overlays.rs` — `OverlayState`, `OverlayKind` (including `CreateEntry`), Fuzzy Finder (`Cmd+P`), and Project Search (`Cmd+Shift+F`).
  - `src/workspace/overlays/branch_switcher.rs` — `SwitcherItem`, pure `filter_switcher_entries` / `build_switcher_items`, branch checkout, worktree switching, and switcher modal.
- `src/workspace/terminal.rs` — `TerminalDrawerState`, pure `compute_terminal_cols`, PTY spawn/resize/restart, and terminal drawer rendering.

---

## Key Conventions & Pitfalls
- **Parameter order:** Always put `window: &mut Window` before `cx: &mut Context<Self>`, and call `cx.notify()` explicitly after mutating view state.
- **No blocking I/O in `Render`:** Offload `gh` CLI, Git commits, and network work to `cx.background_executor().spawn(...)` and update state via `this.update_in(cx, ...)`.
- **Error surfacing:** Surface disk/Git/GitHub errors in `self.shell.status_message` (never silence I/O errors with `let _ =`).
- **Pure unit testing:** Keep calculations (spacer math, grid sizing, filters, diff split rows, tab transitions) in pure functions tested directly via `make test-ui` without requiring a GPUI window.
- **Black-box UI E2E testing (`crates/quark-ui/tests/e2e_*.rs`):** Use `#[gpui_kit::test]` with `gpui_kit::test::TestWindowExt` (`click`, `input`, `press`, `find`, `render_frame`) and `QuarkEnv::isolated(...)` (isolated `TempDir` storage + scripted `GhCommandRunner`, zero `unsafe` env mutation). Always assert externally observable UI (`ElementSnapshot` visibility/labels) and real side effects (files on disk, real temporary Git repo commits/branches, clipboard contents, outbound `gh` arguments) — never private view fields.

## How to Verify
```bash
make check-mac
make test-ui
make test-e2e
```
