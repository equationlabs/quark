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

Quark is not a heavyweight replacement for full-featured editors. It is a native, zero-latency code review surface built in **Rust**, engineered to sit alongside external terminal-based AI coding agents (Antigravity CLI, Claude Code, etc.).

While your CLI agent handles code generation and refactoring, Quark lets you inspect diffs instantaneously, review GitHub Pull Request and GitLab Merge Request threads inline, leave annotations, and hand structured feedback right back to your agent.

---

https://github.com/user-attachments/assets/5fe27a9d-1e33-4da2-97c0-b7f03ab0a0b1

---

## Core Features

* **3-View Right-Side Workspace:** One native window per repository with **Files**, **Changes**, and **Pull Requests / Merge Requests** in a configurable right-side sidebar.
* **Shared Diff + Inline Threads Engine:** Side-by-side and inline diff viewer powering local working-tree/base-branch reviews, GitHub Pull Requests, and GitLab Merge Requests.
* **Native & Remote GitHub PR / GitLab MR Review:** Browse open PRs/MRs, review inline threads via `gh` / `glab` CLIs (including self-hosted GitLab instances and nested subgroups), reply/resolve manually, or open any GitHub PR or GitLab MR directly by URL without a local clone.
* **"Copy for Agent" Handoff:** Zero-config structured clipboard prompts (repo, PR `#` / MR `!`, comment URL, file, line range, diff hunk, and full thread) ready to paste into your external AI CLI.
* **Review Triage & Closing Workflow:** Inline PR/MR comment cards directly inside the code editor, per-file `"Viewed"` progress, Humans vs. Bots filters (CodeRabbit, Qodo, Greptile, Copilot), native Markdown, CI checks / pipelines + `"Ask My CLI to Review"`, and `Approve` / `Request Changes` + Quick Commit.
* **Surgical Editing, Previews & Fast Navigation:** Tree-sitter syntax highlighting, Nerd Font with ligatures, live file watching & auto-reload, embedded 256-color PTY terminal (`Cmd+J` / `Ctrl+\``), Fuzzy Finder (`Cmd+P`), `ripgrep` search (`Cmd+Shift+F`), rich file previews (Markdown, SVG, images), and top-bar branch/worktree switcher.

---

## Desktop App & Launching

Quark is built as a native desktop application (`Quark.app`):

* **Desktop Launcher:** Open `Quark.app` directly to check `gh` / `glab` CLI availability, access Recent Repositories, pick a local repository via the native macOS folder dialog (`Cmd+O`), or paste any GitHub PR or GitLab MR URL to review remotely.
* **Optional Command-Line Launcher:** Install an optional `quark` shell launcher from the app so terminal users can still run `quark .` (or `quark /path/to/repo`) to open the current repository in `Quark.app`.

---

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](./CONTRIBUTING.md) for the development workflow, Docker/Make setup, and dependency guidelines.

---

## License

**Quark** is licensed under the **Apache License, Version 2.0** — see [LICENSE](./LICENSE) and [THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md) for details.

---

## Documentation

* [Contributing Guide](./CONTRIBUTING.md)
* [Agent Guidelines (AGENTS.md)](./AGENTS.md)
* [Threat Model (THREAT-MODEL.md)](./THREAT-MODEL.md)
* [Changelog](./CHANGELOG.md)
