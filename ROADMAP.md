# Quark IDE — Roadmap

Quark IDE follows **SemVer** strictly, releasing each milestone incrementally (`v0.1.0` through `v0.6.0` for the macOS-first MVP, `v1.0.0+` for post-MVP enhancements and cross-platform support).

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
- [ ] Shared **Unified Diff + Inline Threads** engine (side-by-side & inline modes)
- [ ] Working tree / staged diffs and comparisons against base branches (`main` / `develop`)
- [ ] Local inline review comments (single line or range) persisted in `~/.local/share/quark/workspaces/<repo-hash>/`
- [ ] Pending comments summary panel
- [ ] **"Copy for Agent"** structured clipboard handoff (single comment & batch)

### `v0.4.0` — Milestone 3: Embedded Terminal & Fast Navigation
- [ ] Native PTY terminal drawer (`Ctrl+\``) powered by `alacritty_terminal`
- [ ] Fuzzy Finder (`Cmd+P`) powered by `nucleo`
- [ ] Project-wide full-text search (`Cmd+Shift+F`) backed by `ripgrep` (`ignore` + `grep`)

### `v0.5.0` — Milestone 4: Native GitHub Pull Request Integration
- [ ] **Pull Requests** sidebar section listing open PRs with unresolved comment badges (`gh` CLI / GitHub GraphQL)
- [ ] Unified PR Diff + inline GitHub review comment threads rendered with native Markdown via `gpui-kit`
- [ ] Manual GitHub actions: reply to comments, resolve threads, and post new review comments
- [ ] **"Copy for Agent"** delegation on any human or bot PR comment (including PR `#` and comment ID/URL)

### `v0.6.0` — Milestone 5: macOS Packaging, Distribution & Landing Page
- [ ] Native macOS `.app` bundle (`.icns` generated from `assets/quark_app_icon.svg`)
- [ ] `.dmg` distribution via GitHub Releases
- [ ] `quark` CLI `PATH` installation (`quark .`, `quark diff`, `quark pr [number]`)
- [ ] Homebrew Cask & `curl` install script (`zed.dev/download` philosophy)
- [ ] Lightweight landing & download page (e.g., `quark.equationlabs.io`, domain TBD)

---

## `v1.0.0+` — Post-MVP

- [ ] **Mechanism B Handoff:** Local handoff queue + `quark handoff` CLI / `quark mcp` server for external agents
- [ ] Lightweight **LSP** support (error diagnostics and *Go to Definition*)
- [ ] Multi-cursor editing and code folding
- [ ] Visual Settings UI and optional Vim mode
- [ ] Cross-platform support for Linux and Windows
