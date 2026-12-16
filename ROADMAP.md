# Quark — Roadmap

Quark follows **SemVer** strictly, releasing each milestone incrementally (`v0.1.0` through `v1.0.0`, one focused feature per milestone, with `v1.1.0+` for post-1.0 enhancements and cross-platform support).

---

## MVP Releases

### `v0.1.0` — Milestone 1-A: Core Crates, Docker/Make & CI
- [x] Cargo workspace (`quark-core`, `quark-git`, `quark-github`, `quark-terminal`) + hybrid Docker/Make orchestration (`make fmt`, `make lint`, `make audit`, `make test-core`, `make check-core`)
- [x] `quark-git` status & branch inspection supporting both SHA-1 and SHA-256 repositories
- [x] `~/.config/quark/settings.json` loader + `SettingsWatcher` hot-reload
- [x] Zero-pollution atomic workspace state persistence (`~/.local/share/quark/workspaces/<repo-hash>/`)
- [x] `.gitignore`-aware `FileTree` + **"Modified Files Only"** filter and debounced live `WorkspaceWatcher`
- [x] GitHub Actions CI + `cargo-deny` security & license guardrail

### `v0.2.0` — Milestone 1-B: App Shell & Core Editor (macOS)
- [x] Native GPUI window (`gpui-kit`) with `quark-dark` / `quark-light` themes and Electric Cyan (`#38BDF8`) accent
- [x] Right-side **Activity Rail** + **3-View Sidebar** (*Files*, *Changes*, *Pull Requests*), configurable in `settings.json`
- [x] File Tree with Git status indicators (`M`, `A`, `D`, `?`) and **"Modified Files Only"** filter
- [x] Live file watcher & auto-reload for clean buffers
- [x] Tree-sitter syntax highlighting + Nerd Font with ligatures enabled by default
- [x] `~/.config/quark/settings.json` (`Cmd+,`) with immediate *hot-reload*
- [x] CLI entrypoint (`quark .`, `quark diff`, `quark pr [number]`)

### `v0.3.0` — Milestone 2: Diff Viewer, Local Review & AI Handoff
- [x] Shared **Unified Diff + Inline Threads** engine (side-by-side & inline modes)
- [x] Working tree / staged diffs and comparisons against base branches (`main` / `develop`)
- [x] Local inline review comments (single line or range) persisted in `~/.local/share/quark/workspaces/<repo-hash>/`
- [x] Pending comments summary panel
- [x] **"Copy for Agent"** structured clipboard handoff (single comment & batch)

### `v0.4.0` — Milestone 3: Embedded Terminal & Fast Navigation
- [x] Native PTY terminal drawer (`Ctrl+\``) powered by `alacritty_terminal`
- [x] Fuzzy Finder (`Cmd+P`) powered by `nucleo`
- [x] Project-wide full-text search (`Cmd+Shift+F`) backed by `ripgrep` (`ignore` + `grep`)

### `v0.5.0` — Milestone 4: Native GitHub Pull Request Integration
- [x] **Pull Requests** sidebar section listing open PRs with unresolved comment badges (`gh` CLI / GitHub GraphQL)
- [x] Unified PR Diff + inline GitHub review comment threads rendered with native Markdown via `gpui-kit`
- [x] Manual GitHub actions: reply to comments, resolve threads, and post new review comments
- [x] **"Copy for Agent"** delegation on any human or bot PR comment (including PR `#` and comment ID/URL)

### `v0.5.1` — Docs & Roadmap v2 Alignment
- [x] Updated PRD v2, `ROADMAP.md`, and `AGENTS.md` defining Quark's positioning as a **Native Code Review Surface** and 1-feature-per-milestone roadmap (`v0.6.0` → `v1.0.0`)

### `v0.6.0` — Milestone 5: Rebrand to "Quark"
- [x] Brand & tagline update (`Quark`, `Quark.app`, *"The native code review surface for AI coding CLIs."*)
- [x] Update CLI/UI strings, `Cargo.toml`, `README.md`, `ROADMAP.md`, `AGENTS.md`, and `CONTRIBUTING.md` (preparing repo rename to `equationlabs/quark`)

### `v0.7.0` — Milestone 6: Remote PR Review (`quark pr <github-url>`)
- [x] Open and review any GitHub PR or repository by URL without cloning locally (diff, inline threads, reply, resolve, `"Copy for Agent"`)

### `v0.8.0` — Milestone 7: PR Threads Visible While Editing
- [x] Display active PR review threads for the open file alongside the editor with jump-to-line, reply, resolve, and `"Copy for Agent"`

### `v0.9.0` — Milestone 8: Review Triage (`Viewed`, Humans vs. Bots & Native Markdown)
- [x] Per-file `"Viewed"` progress tracking (`3/8 reviewed`)
- [x] Thread filters (`All / Unresolved / Humans / Bots`) with bot badges (CodeRabbit, Qodo, Greptile, Copilot)
- [x] Native Markdown rendering in PR review comments via `gpui-kit`

### `v0.10.0` — Milestone 9: Modular Agent Context & Per-Crate References (`docs/references/`)
- [x] Move internal PRD, visual design spec, and assets into `docs/internal/` and narrow `.gitignore` from `docs/` to `docs/internal/` so `docs/references/` is tracked in Git
- [x] Create `docs/references/` with one focused Markdown reference per crate / Bounded Context (`quark-core.md`, `quark-git.md`, `quark-github.md`, `quark-terminal.md`, `quark-ui.md`, `quark.md`) documenting responsibilities, architecture, public APIs, pitfalls, and testing
- [x] Refactor root `AGENTS.md` into a lean index linking to each crate reference (*progressive disclosure*)

### `v0.11.0` — Milestone 10: PR Summary, CI Checks & `"Ask My CLI to Review"`
- [x] PR description/summary header & CI checks status (`gh pr checks`)
- [x] One-click structured review prompt handoff to the user's local AI CLI

### `v0.12.0` — Milestone 11: Closing Actions (`Approve` / `Request Changes` & Quick Commit)
- [x] Submit `Approve` / `Request Changes` reviews to GitHub from Quark
- [x] Stage & commit quick surgical edits without leaving the app

### `v0.13.0` — Milestone 12: Editor Polish, Rich Previews & Status Bar
- [x] Toggleable rich preview for Markdown (`.md`), SVG, and image files (`.png`, `.jpg`, `.webp`, `.gif`)
- [x] Richer Tree-sitter syntax highlighting & theme token coverage for TOML, Dockerfile, YAML, JSON, PHP, and more
- [x] Enriched status bar (cursor line/col, encoding, indentation, branch/PR status)

### `v0.14.0` — Milestone 13: Top-Bar Git Branch & Worktree Switcher
- [x] Top-bar Git branch / worktree switcher with local branch checkout and worktree switching

### `v0.15.0` — Milestone 14: Inline PR Comment Cards in Editor
- [x] Optional inline PR comment cards directly between lines of the Tree-sitter editor (via `gpui-base` `SpacerProvider`)

### `v0.15.1` — Docs & Roadmap Alignment: Desktop-First App & Native OS Storage
- [x] Align product docs, guidelines, and roadmap to a classic native desktop app (`Quark.app`) with an optional single-path command-line launcher (`quark [path]`) instead of a subcommand CLI
- [x] Standardize settings and workspace persistence to native OS storage (`~/Library/Application Support/Quark/` on macOS; XDG on Linux / `%LOCALAPPDATA%` on Windows in `v1.1.0+`)

### `v0.16.0` — Milestone 15: Welcome Window, Native OS Storage & Desktop-First Launcher
- [x] Native Welcome / Launcher window when opening `Quark.app` without arguments
- [x] Migrate settings (`settings.json`) and workspace state/review persistence to native OS storage (`~/Library/Application Support/Quark/` on macOS; XDG on Linux) and persist Recent Repositories (`recent_workspaces.json`) for one-click reopen
- [x] Native macOS **Open Local Repository...** (`Cmd+O`) picker, **File → Open Recent / Open GitHub PR...** menu items, and quick **Open GitHub PR URL...** input in Welcome Window
- [x] Simplify `crates/quark` entrypoint: deprecate `clap` CLI subcommands (`quark diff`, `quark pr`), keeping an optional single-path argument (`quark [path]`) for command-line launching
- [x] Theme-aware Quark brand logo embedded across Welcome Window, empty-editor splash state, and workspace top titlebar

### `v0.17.0` — Milestone 16: Standard Keyboard Shortcuts & App Ergonomics
- [x] Standard macOS/editor shortcuts across Editor, Inputs/Textareas, Diff, and Terminal: Undo (`Cmd+Z`), Redo (`Cmd+Shift+Z`), Cut (`Cmd+X`), Copy (`Cmd+C`), Paste (`Cmd+V`), Select All (`Cmd+A`), Find in File (`Cmd+F`), Zoom (`Cmd+=` / `Cmd+-` / `Cmd+0`), Close Window (`Cmd+W`), and Quit (`Cmd+Q`)
- [x] Wired into the native macOS menu bar (*Edit*, *Selection*, *View*) so shortcuts and menu items stay in sync

### `v0.18.0` — Milestone 17: Quark Visual Identity & UI Polish
- [x] Audit and evolve Quark's visual language (`docs/internal/visual_design_spec.md` + `quark-ui`) so the desktop UI has a distinct, unmistakable Quark identity (evolutionary refinement, not a full rewrite)
- [x] Refine chrome, surfaces, panel borders, button borders/variants, hover/active states, badges/pills, typography hierarchy, and spacing across Editor, Diff, Pull Requests, Sidebar, and Welcome Window

### `v0.19.0` — Milestone 18: Clean Code Guidelines, DDD/Hexagonal Rules & Modularization
- [x] Update `docs/rust-coding-guidelines.md` (and crate references) with explicit **Clean Code**, **Domain-Driven Design (DDD)**, and **Hexagonal Architecture (Ports & Adapters)** rules tailored to Quark's Rust/GPUI workspace
- [x] Audit oversized modules/structs across the workspace (such as `crates/quark-ui/src/workspace.rs`) and establish clear modularization boundaries and refactoring guidelines to prevent monolithic files

### `v0.20.0` — Milestone 19: UX Refining
- [x] Iterative user-experience refinement pass across Editor, Diff, Pull Requests, Sidebar, Overlays, and Welcome Window based on real-world usage feedback and micro-interaction polish (PRs as default primary view, 50/50 split diff with independent horizontal scrollbars, local file rollback in Files & Changes, modified filename status coloring, PR list/detail loading overlays without auto-selection)

### `v0.21.0` — Milestone 20: Test Coverage Audit & Desktop UI E2E Testing
- [x] Audit unit & integration test coverage across all crates (`cargo-llvm-cov`) and close critical coverage gaps
- [x] Automated Desktop UI E2E / regression test suite (GPUI headless `TestAppContext` / `#[gpui::test]` flows + macOS smoke tests) integrated into CI and locally with the Makefile when possible

### `v0.22.0` — Milestone 21: Brand, Trademark & Asset Verification
- [x] Verify the **Quark** name, brand marks, and app/logo SVGs (`assets/quark_logo*.svg`, `assets/quark_app_icon.svg`) against existing trademarks and developer/code-review tools to avoid conflicts
- [x] Audit embedded images, icons, and third-party visual assets for license compliance and attribution

### `v0.23.0` — Milestone 22: Security Audit & Hardening
> **Note:** Execute this audit by explicitly triggering the installed `/security-audit` skill (`security-audit`).
- [ ] Run a comprehensive security audit across all crates (`quark-core`, `quark-git`, `quark-github`, `quark-terminal`, `quark-ui`, `quark`) covering command/argument injection (`gh`, `git`, PTY), path traversal, symlink/file-watcher handling, clipboard/URL parsing, and dependency advisories
- [ ] Remediate any critical/high findings and document security invariants and regression tests

### `v0.24.0` — Milestone 23: Landing Page, Publishing Pipeline & Release Distribution Security
- [ ] Lightweight landing & download page (`quark.equationlabs.io`, domain TBD) showcasing Quark features and GitHub Release downloads
- [ ] Automated build and publishing pipeline (e.g., Cloudflare Pages)
- [ ] Validate end-to-end native macOS desktop app distribution workflow (Apple Developer Program enrollment, Gatekeeper requirements, `.app`/`.dmg` release lifecycle, and update/delivery best practices)
- [ ] Harden distributable artifact security: Apple Developer ID code signing (Hardened Runtime + timestamp), Apple notarization & stapling (`notarytool` / `stapler`), and published SHA-256 checksums / provenance attestations
- [ ] Protect official artifacts against malicious forks and impersonation (canonical Bundle ID & Apple Team ID verification, GitHub Artifact Attestations / Sigstore provenance bound to the official repository, and clear download verification instructions for users)
- [ ] Run final live USPTO TSDR / EUIPO eSearch Plus sanity check for `QUARK` (Class 9 — developer tools / code review), lock in canonical Bundle ID (`io.equationlabs.quark`), and complete repository rename to `equationlabs/quark`

### `v0.25.0` — Milestone 24: Homebrew Distribution
- [ ] Homebrew Cask (`brew install --cask quark`) tap/formula structure, live-check, and SHA-256 verification pointing to GitHub Releases
- [ ] Automate or document Cask bump workflow as part of the PR-driven release process

### `v1.0.0` — Milestone 25: Native macOS Packaging & Distribution
- [ ] Sync `assets/quark_app_icon.svg` squircle tile colors (`#181B22`/`#272C36` -> Warm Carbon `#141416`/`#28282E`) before generating `.icns`
- [ ] Native macOS `.app` bundle (`Quark.app`, `.icns` generated from `assets/quark_app_icon.svg`) bundling `LICENSE` and `THIRD_PARTY_NOTICES.md` inside `Quark.app/Contents/Resources/` for ISC/Apache-2.0 binary compliance
- [ ] `.dmg` distribution via GitHub Releases
- [ ] Optional command-line launcher (*Install Command-Line Launcher...* -> `quark [path]` opening `Quark.app`)

---

## `v1.1.0+` — Post-v1.0

- [ ] **Mechanism B Handoff:** Local handoff queue / MCP server for external agents
- [ ] Lightweight **LSP** support (error diagnostics and *Go to Definition*)
- [ ] Multi-cursor editing and code folding
- [ ] Visual Settings UI and optional Vim mode
- [ ] Cross-platform support for Linux and Windows
