# AGENTS.md — Quark

Instructions for AI coding agents working on **Quark** (`Quark.app`), the native code review desktop app for external AI coding CLIs.

## 1. Sources of Truth

Before making architectural or UI decisions, read:
* **Product Requirements & Roadmap:** `docs/internal/quark_ide_product_requirements_document.md`
* **Visual Design & Tokens:** `docs/internal/visual_design_spec.md` (assets in `docs/internal/assets/`)

Follow **SemVer** strictly (`v0.1.0`–`v1.0.0` for MVP milestones, `v1.1.0+` for post-1.0 & cross-platform features). See [ROADMAP.md](ROADMAP.md).

---

## 2. Tech Stack & Hard Constraints

* **Language & UI:** Rust + **GPUI** via **`gpui-kit`** (`longbridge/gpui-kit`, Apache-2.0). Zero Electron, zero WebView. Pin `gpui-kit` / `gpui` versions in `Cargo.toml`.
* **Platform (`v0.1.0`–`v1.0.0`):** **macOS-first** (Apple Silicon / Metal). Keep non-UI crates OS-agnostic so Linux/Windows support can be added in `v1.1.0+`.
* **Core Ecosystem Crates:** `ropey` (text buffer), `tree-sitter` (syntax highlighting), `alacritty_terminal` (PTY), `git2` (Git), `ignore` + `grep-searcher` + `grep-regex` + `grep-matcher` (ripgrep search), `nucleo-matcher` (fuzzy matching), `notify` (file watcher), `serde` / `serde_json` (settings & state).
* **License Guardrail:** Use Apache-2.0 / MIT dependencies only. **Never** copy GPL-licensed code.

---

## 3. Cargo Workspace & Per-Crate References (Progressive Disclosure)

Keep business logic decoupled from GPUI so core crates remain fast to compile and unit-test. **Before modifying any crate, read its dedicated reference doc** (load only the bounded context you need):

| Crate | Scope | Reference |
| :--- | :--- | :--- |
| `crates/quark-core` | Settings (`settings.json` + hot-reload), workspace state, file tree, watcher, search, agent handoff | [docs/references/quark-core.md](docs/references/quark-core.md) |
| `crates/quark-forge` | Shared pure Forge domain models, unified diff parser, remote target parsers, CLI path resolution | [docs/references/quark-forge.md](docs/references/quark-forge.md) |
| `crates/quark-git` | Git status, branch detection, working-tree/staged & base-branch diffs (SHA-1 & SHA-256) | [docs/references/quark-git.md](docs/references/quark-git.md) |
| `crates/quark-github` | `gh` CLI / GraphQL PR integration, remote PR review, `Viewed` state, bot detection | [docs/references/quark-github.md](docs/references/quark-github.md) |
| `crates/quark-gitlab` | `glab` CLI / GraphQL MR integration, remote MR review, self-hosted & subgroup support | [docs/references/quark-gitlab.md](docs/references/quark-gitlab.md) |
| `crates/quark-lsp` | Lightweight OS-agnostic LSP client, `Content-Length` codec, and built-in server registry | [docs/references/quark-lsp.md](docs/references/quark-lsp.md) |
| `crates/quark-terminal` | OS-agnostic PTY terminal backend (`alacritty_terminal`) | [docs/references/quark-terminal.md](docs/references/quark-terminal.md) |
| `crates/quark-ui` | GPUI / `gpui-kit` desktop window, themes, 3-view sidebar, Diff + Inline Threads, Markdown | [docs/references/quark-ui.md](docs/references/quark-ui.md) |
| `crates/quark` | Desktop app entrypoint (`Quark.app` with optional single-path launcher `quark [path]`) | [docs/references/quark.md](docs/references/quark.md) |

---

## 4. Core Engineering & Rust Coding Guidelines

Read [docs/rust-coding-guidelines.md](docs/rust-coding-guidelines.md) before writing or refactoring Rust/GPUI code (covers Zero Repo Pollution, layout/UX defaults, Clean Code, DDD & pragmatic Hexagonal Architecture, modularization guardrails, dead-code hygiene, panic-free error handling, and GPUI `window`/`cx` conventions).

---

## 5. Development Environment & Orchestration (Hybrid Docker + Make)

Follow the **`docker-and-orchestration`** workflow: expose all build, lint, test, and dev actions through a unified root `Makefile` so contributors only need **Docker + GNU Make** to work on all core crates.

* **100% Dockerized Core (Zero Host Dependencies):** All OS-agnostic core crates (`quark-core`, `quark-forge`, `quark-git`, `quark-github`, `quark-gitlab`, `quark-terminal`) must build, format, lint, and test inside Docker (`make fmt`, `make lint`, `make audit`, `make test-core`, `make check-core`). Never assume host-installed Rust/Cargo for core checks.
* **Native macOS Host (`quark-ui` & `quark` binary):** Because Docker on macOS runs a Linux VM without Apple Metal, CoreText, or AppKit, compiling and launching the native GPUI desktop window (`make dev`, `make build-mac`, `make test-ui`) runs via the host macOS Rust toolchain + Xcode Command Line Tools (invoked through the same `Makefile`). This same split naturally extends to Linux/Windows builds in `v1.1.0+`.

---

## 6. Verification & Milestones

Run these checks before finishing any Rust change:

```bash
# Core crates (runs fmt, lint, audit, and test-core inside Docker — no host Rust required)
make check-core

# When touching quark-ui or the quark binary (runs on macOS host)
make check-mac
make test-ui
```

Follow the milestone order in [ROADMAP.md](ROADMAP.md) (and internal specs in `docs/internal/quark_ide_product_requirements_document.md`).

---

## 7. Versioning, Commits & PR-Driven Releases

> [!CAUTION]
> **EXPLICIT USER CONSENT REQUIRED:** AI Agents **MUST NEVER** execute `git commit`, `git push`, `git tag`, `gh pr create`, `gh pr merge`, or `gh release create` without the user's explicit instruction. Follow the full 8-step protocol in [docs/pr-driven-releases.md](docs/pr-driven-releases.md).
