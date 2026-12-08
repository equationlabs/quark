# Contributing to Quark IDE

Thanks for your interest in contributing to **Quark IDE**!

## 1. Scope & Roadmap

Quark IDE is intentionally focused on being a fast, native diff/review companion for external AI coding CLIs. Before opening a PR, please check [ROADMAP.md](./ROADMAP.md) and [AGENTS.md](./AGENTS.md):
* **`v0.1.0` (MVP):** macOS-first, core editor, unified diff + inline threads, `"Copy for Agent"`, embedded PTY, fuzzy/project search, GitHub PR integration, and macOS packaging.
* **`v0.2.0` (Post-MVP):** Features such as LSP, multi-cursor, code folding, Vim mode, visual Settings UI, and Linux/Windows support are deferred unless explicitly planned.

---

## 2. Development Environment (Hybrid Docker + GNU Make)

* **Core Crates (`quark-core`, `quark-git`, `quark-github`, `quark-terminal`):** Run 100% inside Docker. You only need **Docker** and **GNU Make** installed on your machine.
* **macOS UI (`quark-ui` & `quark` binary):** Compiling and running the native GPUI/Metal desktop window requires the macOS Rust toolchain and Xcode Command Line Tools on the host.

---

## 3. Branching & Pull Request Workflow

1. Branch off `main` using a descriptive branch name (e.g., `feat/diff-inline-threads`, `fix/watcher-debounce`, `docs/contributing`).
2. Follow **Conventional Commits** (`feat:`, `fix:`, `docs:`, `chore:`, `refactor:`, `test:`).
3. Keep PRs focused and small. All changes to `main` go through Pull Requests and require `CODEOWNERS` approval.

---

## 4. Pre-PR Verification Checklist

Before requesting a review, run:

```bash
# Core crates (inside Docker)
make fmt
make lint
make test-core

# When touching quark-ui or the quark binary (on macOS host)
make check-mac
make test-ui
```

---

## 5. License & Dependency Guardrail

* **Apache-2.0 / MIT only:** Do not add GPL-licensed dependencies and **never** copy GPL-3.0 code from Zed's editor crates.
* By submitting a contribution to Quark IDE, you agree that your contribution is licensed under the **Apache License, Version 2.0** ([LICENSE](./LICENSE)).
