<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="./assets/quark_logo.svg" />
    <source media="(prefers-color-scheme: light)" srcset="./assets/quark_logo_light.svg" />
    <img src="./assets/quark_logo.svg" alt="Quark Logo" width="88" />
  </picture>

  <h1>Quark</h1>
  <p><em>The native code review surface for AI coding CLIs.</em></p>

  <p>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/License-Apache--2.0-38BDF8?style=flat-square&amp;labelColor=181B22" alt="License: Apache-2.0" /></a>
    <a href="https://github.com/equationlabs/quark/releases"><img src="https://img.shields.io/github/v/release/equationlabs/quark?style=flat-square&amp;labelColor=181B22&amp;color=38BDF8" alt="Release" /></a>
    <img src="https://img.shields.io/badge/Built_with-Rust_%2B_GPUI-DEA584?style=flat-square&amp;labelColor=181B22&amp;logo=rust&amp;logoColor=white" alt="Built with Rust + GPUI" />
    <img src="https://img.shields.io/badge/Platform-macOS_(Apple_Silicon)-E6EAF2?style=flat-square&amp;labelColor=181B22&amp;logo=apple&amp;logoColor=white" alt="Platform: macOS Apple Silicon" />
  </p>

  <p>
    <strong>Status:</strong> Active Development (macOS-first · Apple Silicon)
  </p>
</div>

---

## Why Quark?

Quark is not a heavyweight replacement for full-featured editors. It is a native, zero-latency code review surface built in **Rust + GPUI** (`gpui-kit`)—with zero Electron and zero WebView—engineered to sit alongside external terminal-based AI coding agents (Antigravity CLI, Claude Code, etc.).

While your CLI agent handles code generation and refactoring, Quark lets you inspect diffs instantaneously, review GitHub Pull Request threads inline, leave annotations, and hand structured feedback right back to your agent.

---

## Core Features

* **3-View Right-Side Workspace:** One native window per repository (Zed-style) with **Files**, **Changes**, and **Pull Requests** in a configurable right-side sidebar.
* **Shared Diff + Inline Threads Engine:** Side-by-side and inline diff viewer powering both local working-tree/base-branch reviews and GitHub Pull Requests.
* **Native & Remote GitHub PR Review:** Browse open PRs, review inline threads via `gh` CLI, reply/resolve manually, or open any GitHub PR/repository directly by URL (`quark pr <github-url>`) without a local clone.
* **"Copy for Agent" Handoff:** Zero-config structured clipboard prompts (repo, PR `#`, comment URL, file, line range, diff hunk, and full thread) ready to paste into your external AI CLI.
* **Review Triage & Closing Workflow *(Roadmap)*:** PR threads visible while editing, per-file `"Viewed"` progress, Humans vs. Bots filters (CodeRabbit, Qodo, Greptile, Copilot), native Markdown, CI checks + `"Ask My CLI to Review"`, and `Approve` / `Request Changes` + Quick Commit.
* **Surgical Editing, Previews & Fast Navigation:** Tree-sitter syntax highlighting, Nerd Font with ligatures, live file watching & auto-reload, embedded 256-color PTY terminal (`Cmd+J` / `Ctrl+\``), Fuzzy Finder (`Cmd+P`), `ripgrep` search (`Cmd+Shift+F`), rich file previews (MD/SVG/images), and top-bar branch/worktree switcher *(Roadmap)*.
* **Zero Repo Pollution:** Declarative settings in `~/.config/quark/settings.json` (hot-reload) and local draft state in `~/.local/share/quark/workspaces/`.

---

## CLI Usage

```bash
quark .                 # Open repository workspace
quark diff              # Open directly in Changes view
quark pr [number]       # Open directly in Pull Requests view
quark pr <github-url>   # Review any GitHub repo/PR remotely without cloning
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
make dev        # Run Quark on macOS
make build-mac  # Build release binary for macOS
```

---

## Roadmap

See [ROADMAP.md](./ROADMAP.md) for the full `v0.1.0`–`v1.0.0` release roadmap and `v1.1.0+` plans.

---

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](./CONTRIBUTING.md) for the development workflow, Docker/Make setup, and dependency guidelines.

---

## License

**Quark** is licensed under the **Apache License, Version 2.0** — see [LICENSE](./LICENSE) for details.
Copyright 2026 Raul Castellanos / Equation Labs.

---

## Documentation

* [Roadmap](./ROADMAP.md)
* [Contributing Guide](./CONTRIBUTING.md)
* [Agent Guidelines (AGENTS.md)](./AGENTS.md)
* [Changelog](./CHANGELOG.md)
