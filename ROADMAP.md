# Quark IDE — Roadmap

Quark IDE follows **SemVer** strictly (`v0.1.0` for the macOS-first MVP, `v0.2.0` for deferred enhancements and cross-platform support).

---

## `v0.1.0` — MVP (macOS-first / Apple Silicon)

### Milestone 1 — App Shell, File Tree & Core Editor
- [ ] Cargo workspace (`quark-core`, `quark-git`, `quark-github`, `quark-terminal`, `quark-ui`, `quark`) + hybrid Docker/Make orchestration
- [ ] Native GPUI window (`gpui-kit`) with `quark-dark` / `quark-light` themes and Electric Cyan (`#38BDF8`) accent
- [ ] Right-side **Activity Rail** + **3-View Sidebar** (*Files*, *Changes*, *Pull Requests*), configurable in `settings.json`
- [ ] File Tree with Git status indicators (`M`, `A`, `D`, `?`) and **"Modified Files Only"** filter
- [ ] Live file watcher & auto-reload for clean buffers without losing scroll position
- [ ] Tree-sitter syntax highlighting + Nerd Font with ligatures enabled by default
- [ ] `~/.config/quark/settings.json` (`Cmd+,`) with immediate *hot-reload*

### Milestone 2 — Diff Viewer, Local Review & AI Handoff
- [ ] Shared **Unified Diff + Inline Threads** engine (side-by-side & inline modes)
- [ ] Working tree / staged diffs and comparisons against base branches (`main` / `develop`)
- [ ] Local inline review comments (single line or range) persisted in `~/.local/share/quark/workspaces/<repo-hash>/`
- [ ] Pending comments summary panel
- [ ] **"Copy for Agent"** structured clipboard handoff (single comment & batch)

### Milestone 3 — Embedded Terminal & Fast Navigation
- [ ] Native PTY terminal drawer (`Ctrl+\``) powered by `alacritty_terminal`
- [ ] Fuzzy Finder (`Cmd+P`) powered by `nucleo`
- [ ] Project-wide full-text search (`Cmd+Shift+F`) backed by `ripgrep` (`ignore` + `grep`)

### Milestone 4 — Native GitHub Pull Request Integration
- [ ] **Pull Requests** sidebar section listing open PRs with unresolved comment badges (`gh` CLI / GitHub GraphQL)
- [ ] Unified PR Diff + inline GitHub review comment threads rendered with native Markdown via `gpui-kit`
- [ ] Manual GitHub actions: reply to comments, resolve threads, and post new review comments
- [ ] **"Copy for Agent"** delegation on any human or bot PR comment (including PR `#` and comment ID/URL)

### Milestone 5 — macOS Packaging, Distribution & Landing Page
- [ ] Native macOS `.app` bundle (`.icns` generated from `assets/quark_app_icon.svg`)
- [ ] `.dmg` distribution via GitHub Releases
- [ ] `quark` CLI `PATH` installation (`quark .`, `quark diff`, `quark pr [number]`)
- [ ] Homebrew Cask & `curl` install script (`zed.dev/download` philosophy)
- [ ] Lightweight landing & download page (e.g., `quark.equationlabs.io`, domain TBD)

---

## `v0.2.0` — Post-MVP

- [ ] **Mechanism B Handoff:** Local handoff queue + `quark handoff` CLI / `quark mcp` server for external agents
- [ ] Lightweight **LSP** support (error diagnostics and *Go to Definition*)
- [ ] Multi-cursor editing and code folding
- [ ] Visual Settings UI and optional Vim mode
- [ ] Cross-platform support for Linux and Windows
