# AGENTS.md — Quark

Instructions for AI coding agents working on **Quark** (`quark`), the native code review surface for external AI coding CLIs.

## 1. Sources of Truth

Before making architectural or UI decisions, read:
* **Product Requirements & Roadmap:** `docs/quark_ide_product_requirements_document.md`
* **Visual Design & Tokens:** `docs/visual_design_spec.md` (assets in `docs/assets/`)

Follow **SemVer** strictly (`v0.1.0` for MVP, `v0.2.0` for deferred features).

---

## 2. Tech Stack & Hard Constraints

* **Language & UI:** Rust + **GPUI** via **`gpui-kit`** (`longbridge/gpui-kit`, Apache-2.0). Zero Electron, zero WebView. Pin `gpui-kit` / `gpui` versions in `Cargo.toml`.
* **Platform (`v0.1.0`):** **macOS-first** (Apple Silicon / Metal). Keep non-UI crates OS-agnostic so Linux/Windows support can be added in `v0.2.0`.
* **Core Ecosystem Crates:** `ropey` (text buffer), `tree-sitter` (syntax highlighting), `imara-diff` / `similar` (diff engine), `alacritty_terminal` (PTY), `gix` / `git2` (Git), `ignore` + `grep` (ripgrep search), `nucleo` (fuzzy matching), `notify` (file watcher), `serde` / `serde_json` (settings & state).
* **License Guardrail:** Use Apache-2.0 / MIT dependencies only. **Never** copy GPL-3.0 code from Zed's editor crates.

---

## 3. Target Cargo Workspace Layout

Keep business logic decoupled from GPUI so core crates remain fast to compile and unit-test:

* `crates/quark-core` — Settings (`settings.json` + hot-reload), local state persistence, file watcher, search (`grep`/`nucleo`), and `"Copy for Agent"` prompt serialization.
* `crates/quark-git` — Git status, branch detection, working-tree/staged & base-branch diffs.
* `crates/quark-github` — `gh` CLI / GitHub GraphQL integration (open PRs, inline review threads, manual reply/resolve).
* `crates/quark-terminal` — Native PTY drawer (`alacritty_terminal`).
* `crates/quark-ui` — GPUI / `gpui-kit` views, themes (`quark-dark` / `quark-light`, Electric Cyan `#38BDF8`), 3-view right-side sidebar, and shared **Unified Diff + Inline Threads** component.
* `crates/quark` (binary) — CLI entrypoint (`quark .`, `quark diff`, `quark pr [number]`).

---

## 4. Core Engineering & UX Rules

* **Strict MVP Scope (`v0.1.0`):** Do **not** implement `v0.2.0` features (LSP, multi-cursor, code folding, visual Settings UI, Vim mode, Mechanism B `quark handoff` / `quark mcp`) unless explicitly asked.
* **Zero Repo Pollution:**
  * User config lives in `~/.config/quark/settings.json` (JSON, hot-reload).
  * Draft local review comments and workspace UI state live in `~/.local/share/quark/workspaces/<repo-hash>/`. Never write untracked files into the target repository.
* **Layout & Visual Defaults:**
  * One native window per repository/workspace (Zed-style).
  * **3-View Sidebar** (*Files*, *Changes*, *Pull Requests*) + **Activity Rail** default to the **right** side (configurable).
  * **Nerd Font with ligatures** enabled by default (`FiraCode Nerd Font`, `CaskaydiaCove Nerd Font`, or `Google Sans Code`).
* **Shared Diff + Inline Threads Engine:** Reuse the exact same diff + inline-card component for both local *Changes* and GitHub *Pull Requests*.
* **Live Reload:** External disk edits from the user's CLI agent must auto-reload clean buffers and refresh Git status/diffs without losing scroll position or pending comments.

---

## 5. Development Environment & Orchestration (Hybrid Docker + Make)

Follow the **`docker-and-orchestration`** workflow: expose all build, lint, test, and dev actions through a unified root `Makefile` so contributors only need **Docker + GNU Make** to work on all core crates.

* **100% Dockerized Core (Zero Host Dependencies):** All OS-agnostic core crates (`quark-core`, `quark-git`, `quark-github`, `quark-terminal`) must build, format, lint, and test inside Docker (`make fmt`, `make lint`, `make test-core`, `make check-core`). Never assume host-installed Rust/Cargo for core checks.
* **Native macOS Host (`quark-ui` & `quark` binary):** Because Docker on macOS runs a Linux VM without Apple Metal, CoreText, or AppKit, compiling and launching the native GPUI desktop window (`make dev`, `make build-mac`, `make test-ui`) runs via the host macOS Rust toolchain + Xcode Command Line Tools (invoked through the same `Makefile`). This same split naturally extends to Linux/Windows builds in `v0.2.0`.

---

## 6. Verification & Milestones

Run these checks before finishing any Rust change:

```bash
# Core crates (runs inside Docker — no host Rust required)
make fmt
make lint
make test-core

# When touching quark-ui or the quark binary (runs on macOS host)
make check-mac
make test-ui
```

Follow the milestone order in `ROADMAP.md` and `docs/quark_ide_product_requirements_document.md`:
1. **Milestone 1 (`v0.1.0`–`v0.2.0`):** App Shell, Right-Side File Tree, Live Watcher, Tree-sitter Editor, `settings.json`.
2. **Milestone 2 (`v0.3.0`):** Unified Diff Viewer, Local Review Comments, `"Copy for Agent"` Handoff.
3. **Milestone 3 (`v0.4.0`–`v0.4.1`):** Embedded PTY Terminal, Fuzzy Finder (`Cmd+P`), Project Search (`Cmd+Shift+F`).
4. **Milestone 4 (`v0.5.0`):** Pull Requests Sidebar, Inline GitHub PR Threads, Manual Reply/Resolve & Delegation.
5. **Docs Alignment (`v0.5.1`):** Updated PRD v2, `ROADMAP.md`, and `AGENTS.md`.
6. **Milestone 5 (`v0.6.0`):** Rebrand to **Quark** (`Quark.app`, `equationlabs/quark`).
7. **Milestone 6 (`v0.7.0`):** Remote PR Review (`quark pr <github-url>`) without local clone.
8. **Milestone 7 (`v0.8.0`):** PR Threads Visible While Editing.
9. **Milestone 8 (`v0.9.0`):** Review Triage (`Viewed`, Humans vs. Bots & Native Markdown).
10. **Milestone 9 (`v0.10.0`):** Modular Agent Context & Per-Crate References (`docs/references/`).
11. **Milestone 10 (`v0.11.0`):** PR Summary, CI Checks & `"Ask My CLI to Review"`.
12. **Milestone 11 (`v0.12.0`):** Closing Actions (`Approve` / `Request Changes` & Quick Commit).
13. **Milestone 12 (`v0.13.0`):** Editor Polish, Rich Previews (MD/SVG/Images), Richer Syntax Highlighting, Enriched Status Bar & Top-Bar Branch/Worktree Switcher.
14. **Milestone 13 (`v0.14.0`):** Welcome Window & Recent Workspaces (native launcher, recent repos, Open Local Repository, quick GitHub PR URL input).
15. **Milestone 14 (`v0.15.0`):** Standard Keyboard Shortcuts & App Ergonomics (Undo/Redo, Cut/Copy/Paste, Select All, Find, Zoom, Close/Quit synced with macOS menu bar).
16. **Milestone 15 (`v0.16.0`):** Test Coverage Audit (`cargo-llvm-cov`) & Desktop UI E2E Regression Testing (GPUI headless `TestAppContext` + CI).
17. **Milestone 16 (`v0.17.0`):** Lightweight landing & download page (`quark.equationlabs.io`), Cloudflare Pages publishing pipeline, and Homebrew Cask / `curl` installer.
18. **Milestone 17 (`v1.0.0`):** Native macOS `.app` (`Quark.app`) & `.dmg` packaging via GitHub Releases, plus `quark` CLI `PATH` installation.

---

## 7. Versioning, Commits & PR-Driven Releases

> [!CAUTION]
> **EXPLICIT USER CONSENT REQUIRED FOR COMMITS & RELEASES**
> AI Agents **MUST NEVER** execute `git commit`, `git push`, `git tag`, `gh pr create`, `gh pr merge`, or `gh release create` without the user's **explicit instruction**. Keep changes in the local working directory until an explicit command is given.

Every release follows the **PR-Driven Release Lifecycle (Trunk-Based with Pull Requests)**. Direct pushes to `main` for releases are prohibited.

### Mandatory 8-Step Release Protocol
1. **Branch Creation:** `git checkout -b chore/release-vX.Y.Z`
2. **Pre-flight, Version Bump & Changelog:** Run `make fmt`, `make lint`, and `make test-core` (plus `make check-mac` / `make test-ui` when touching UI), bump the SemVer workspace version in `Cargo.toml`, sync `README.md` / `ROADMAP.md` / `AGENTS.md`, and update `CHANGELOG.md` following [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
3. **Commit & Push Branch:**
   ```bash
   git add .
   git commit -m "chore(release): prepare release vX.Y.Z"
   git push -u origin chore/release-vX.Y.Z
   ```
4. **Create Pull Request:**
   ```bash
   gh pr create --base main --head chore/release-vX.Y.Z --title "chore(release): vX.Y.Z - <Title>" --body "<Summary>"
   ```
5. **User PR Review & Approval Gate (Mandatory Pause):** Output the PR link and **STOP execution**. Wait for explicit user review and approval before merging.
6. **Merge PR:**
   ```bash
   gh pr merge --squash --delete-branch
   ```
7. **Sync Local Main & Create Tag:**
   ```bash
   git checkout main && git pull origin main
   git tag -a vX.Y.Z -m "vX.Y.Z - <Description>"
   git push origin vX.Y.Z
   ```
8. **Publish GitHub Release:**
   ```bash
   gh release create vX.Y.Z --title "vX.Y.Z - <Title>" --notes "<Release Notes>"
   ```
   *(Attach `.dmg` artifacts once Milestone 5 packaging is active.)*
