# Contributing to Quark

Thanks for your interest in contributing to **Quark**!

## 1. Scope

Quark is intentionally focused on being a fast, native code review surface for external AI coding CLIs. Before opening a PR, please review [AGENTS.md](./AGENTS.md) and existing GitHub issues:
* **Core focus (`v1.0.0`):** macOS-first native desktop app (GPUI / Metal), code editor, unified diff + inline review threads, `"Copy for Agent"` handoff, embedded PTY terminal, fuzzy/project search, GitHub PR integration (`gh` CLI), and native macOS packaging.
* **Post-`v1.0.0`:** Features such as GitLab (`glab` CLI) integration, multi-language support (i18n), MCP/local handoff queue, lightweight LSP, multi-cursor/code folding, visual Settings UI, optional Vim mode, and Linux support are planned for post-`v1.0.0` milestones. Please open a **Feature Request** issue to discuss scope before implementing large changes.

---

## 2. Reporting Bugs & Requesting Features

We use structured GitHub Issue Forms to keep triage fast and actionable:
* **Bug Reports:** Open a [Bug Report](https://github.com/equationlabs/quark/issues/new?template=bug_report.yml) and include reproduction steps, affected area, Quark version, macOS version/architecture, and relevant `git`/`gh` CLI versions.
* **Feature Requests:** Open a [Feature Request](https://github.com/equationlabs/quark/issues/new?template=feature_request.yml) describing the workflow problem you are solving and your proposed solution.
* **Security Vulnerabilities:** Do **not** open a public issue. Report security vulnerabilities privately via [GitHub Security Advisories](https://github.com/equationlabs/quark/security/advisories/new).

---

## 3. Development Environment (Hybrid Docker + GNU Make)

* **Core Crates (`quark-core`, `quark-git`, `quark-github`, `quark-terminal`):** Run 100% inside Docker. You only need **Docker** and **GNU Make** installed on your machine.
* **macOS UI (`quark-ui` & `quark` binary):** Compiling and running the native GPUI/Metal desktop window requires the macOS Rust toolchain and Xcode Command Line Tools on the host.

---

## 4. Branching & Pull Request Workflow

1. Branch off `main` using a descriptive branch name (e.g., `feat/diff-inline-threads`, `fix/watcher-debounce`, `docs/contributing`).
2. Follow **Conventional Commits** (`feat:`, `fix:`, `docs:`, `chore:`, `refactor:`, `test:`).
3. Keep PRs focused and small. All changes to `main` go through Pull Requests and require `CODEOWNERS` approval.

---

## 5. Pre-PR Verification Checklist

Before requesting a review, run:

```bash
# Core crates (runs fmt, lint, audit, and tests inside Docker)
make check-core

# When touching quark-ui or the quark binary (on macOS host)
make check-mac
make test-ui
```

---

## 6. License & Dependency Guardrail

* **Permissive dependencies only:** New dependencies must use Apache-2.0, MIT, or compatible licenses (no GPL-licensed crates).
* By submitting a contribution to Quark, you agree that your contribution is licensed under the **Apache License, Version 2.0** ([LICENSE](./LICENSE)).
