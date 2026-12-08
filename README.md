<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/quark_logo.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./assets/quark_logo_light.svg" />
    <img src="./assets/quark_logo.svg" alt="Quark IDE Logo" width="88" />
  </picture>

  <h1>Quark IDE</h1>
  <p><em>The lightweight native IDE &amp; Reviewer built to sit alongside your AI coding CLI.</em></p>

  <p>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-38BDF8?style=flat-square&amp;labelColor=181B22" alt="License: Apache-2.0" /></a>
    <a href="https://github.com/equationlabs/quark-ide/releases"><img src="https://img.shields.io/github/v/release/equationlabs/quark-ide?style=flat-square&amp;labelColor=181B22&amp;color=38BDF8" alt="Release" /></a>
    <img src="https://img.shields.io/badge/Built_with-Rust_%2B_GPUI-DEA584?style=flat-square&amp;labelColor=181B22&amp;logo=rust&amp;logoColor=white" alt="Built with Rust + GPUI" />
    <img src="https://img.shields.io/badge/Platform-macOS_(Apple_Silicon)-E6EAF2?style=flat-square&amp;labelColor=181B22&amp;logo=apple&amp;logoColor=white" alt="Platform: macOS Apple Silicon" />
  </p>

  <p>
    <strong>Status:</strong> Early Development (<code>v0.1.0</code> MVP · macOS-first / Apple Silicon)
  </p>
</div>

---

## Why Quark IDE?

Quark IDE is not a heavyweight replacement for full-featured editors. It is a native, zero-latency visual control surface built in **Rust + GPUI** (`gpui-kit`)—with zero Electron and zero WebView—engineered to sit alongside external terminal-based AI coding agents (Antigravity CLI, Claude Code, etc.).

While your CLI agent handles code generation and refactoring, Quark lets you inspect diffs instantaneously, review GitHub Pull Request threads inline, leave annotations, and hand structured feedback right back to your agent.

---

## Core MVP Features (`v0.1.0`)

* **3-View Right-Side Workspace:** One native window per repository (Zed-style) with **Files**, **Changes**, and **Pull Requests** in a right-side sidebar (configurable).
* **Shared Diff + Inline Threads Engine:** Side-by-side and inline diff viewer powering both local working-tree/branch reviews and GitHub PR reviews.
* **"Copy for Agent" Handoff:** Zero-config structured clipboard prompts (repo, PR `#`, comment ID/URL, file, line range, diff hunk, and your note) ready to paste into your external AI CLI.
* **Native GitHub PR Integration:** List open PRs, view inline Markdown threads via `gh` CLI, reply/resolve manually, or delegate fixes to your agent.
* **Fast Native Editing & Navigation:** Tree-sitter syntax highlighting, Nerd Font with ligatures by default, live file watching & auto-reload, embedded PTY terminal (`Ctrl+\``), Fuzzy Finder (`Cmd+P`), and `ripgrep` search (`Cmd+Shift+F`).
* **Zero Repo Pollution:** Settings in `~/.config/quark/settings.json` (hot-reload) and local draft state in `~/.local/share/quark/workspaces/`.

---

## Planned CLI Usage

```bash
quark .           # Open repository workspace
quark diff        # Open directly in Changes view
quark pr [number] # Open directly in Pull Requests view
```

---

## Development (Hybrid Docker + GNU Make)

Core crates (`quark-core`, `quark-git`, `quark-github`, `quark-terminal`) run 100% inside Docker—no host Rust installation required:

```bash
make fmt         # Format check inside Docker
make lint        # Clippy lints inside Docker
make audit       # Security & license audit (cargo-deny) inside Docker
make test-core   # Run core crate tests inside Docker
make check-core  # Run full core pipeline (fmt + lint + audit + test-core)
```

Native macOS UI targets (`quark-ui` and the `quark` binary) run on the macOS host via Metal/AppKit:

```bash
make dev        # Run Quark IDE on macOS
make build-mac  # Build release binary for macOS
```

---

## Roadmap

See [ROADMAP.md](./ROADMAP.md) for the full `v0.1.0` (MVP Milestones 1–5) and `v0.2.0` (Post-MVP) plan.

---

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](./CONTRIBUTING.md) for the development workflow, Docker/Make setup, and dependency guidelines.

---

## License

**Quark IDE** is licensed under the **Apache License, Version 2.0** — see [LICENSE](./LICENSE) for details.
Copyright 2026 Raul Castellanos / Equation Labs.

---

## Documentation

* [Roadmap](./ROADMAP.md)
* [Contributing Guide](./CONTRIBUTING.md)
* [Agent Guidelines (AGENTS.md)](./AGENTS.md)
* [Changelog](./CHANGELOG.md)
