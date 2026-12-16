# Quark — Rust Coding Guidelines, DDD & Hexagonal Architecture Rules

These guidelines define Quark's engineering standards for **idiomatic Rust**, **Domain-Driven Design (DDD)**, **pragmatic Hexagonal Architecture (Ports & Adapters)**, **Clean Code**, and **GPUI desktop modularization**.

---

## 1. Core Product & Engineering Invariants

* **Strict MVP Scope (`v0.1.0`–`v1.0.0`):** Do **not** implement deferred `v1.1.0+` features (LSP, multi-cursor, code folding, visual Settings UI, Vim mode, Mechanism B local handoff queue / MCP server) unless explicitly asked.
* **Zero Repo Pollution (Native OS Storage):**
  * Never write untracked files (comments, state, temp files) into the target repository.
  * Store settings, recent repositories, and per-workspace state in native OS locations:
    * **macOS:** `~/Library/Application Support/Quark/` (`settings.json`, `recent_workspaces.json`, `workspaces/<repo-hash>/`).
    * **Linux (`v1.1.0+` / Docker):** `$XDG_CONFIG_HOME/quark/` (`~/.config/quark/`) and `$XDG_DATA_HOME/quark/` (`~/.local/share/quark/`).
    * **Windows (`v1.1.0+`):** `%LOCALAPPDATA%\Quark\`.
* **Layout & Visual Defaults:**
  * One native window per repository/workspace, plus the Welcome / Launcher window when opening `Quark.app` without arguments.
  * **Floating Islands** shell with a top **Segmented Mode Switcher** (*Files*, *Changes*, *Pull Requests*) and a collapsible **3-View Sidebar Island** (defaults to the **right** side, configurable in `settings.json`).
  * **Nerd Font with ligatures** enabled by default (`FiraCode Nerd Font`, `CaskaydiaCove Nerd Font`, or `Google Sans Code`).
* **Shared Diff + Inline Threads Engine:** Reuse the shared diff data model (`quark_git::FileDiff`) and helper engine (`diff_view`) across both local *Changes* and GitHub *Pull Requests*.
* **Live Reload:** External disk edits from the user's CLI agent must auto-reload clean buffers and refresh Git status/diffs without losing scroll position or pending comments.
* **License Guardrail:** Use Apache-2.0 / MIT / CC0-compatible dependencies only (verified by `deny.toml`). **Never** copy GPL-licensed code or assets.

---

## 2. Architecture: Bounded Contexts & Pragmatic Hexagonal (Ports & Adapters)

Quark applies **Hexagonal Architecture** the **idiomatic Rust way** — leveraging Cargo crates, ownership, and static traits instead of Java/PHP-style OOP ceremony.

### 2.1 Cargo Crates = Bounded Contexts (Inward Dependency Rule)
Dependencies must always flow **inward** toward pure domain crates. Core crates **must never** depend on `gpui`, `gpui-kit`, `quark-ui`, or macOS-only APIs:

```text
quark (Composition Root / Entrypoint)
  └── quark-ui (Primary / Driving Desktop Adapter — GPUI)
        ├── quark-core (Settings, Workspace State, Review Handoff, FileTree, Search, Watchers)
        │     └── quark-git (Git Inspection, Diff, Branch, Worktree, Staging & Commit)
        ├── quark-github (GitHub PR Domain + `gh` CLI / GraphQL Adapter)
        │     └── quark-git
        └── quark-terminal (PTY Terminal Domain + `alacritty_terminal` Adapter)
```

### 2.2 Functional Core, Imperative Shell
Inside every crate and major module, separate:
1. **Functional Core (Pure Domain):** Types, invariants, parsers, filters, layout/grid calculations, state transitions, and formatters. **Zero** disk I/O, **zero** subprocess spawning, **zero** network calls, and **zero** GPUI `Window`/`Context` dependencies. Unit-tested directly in milliseconds.
2. **Imperative Shell (Adapters & Orchestration):** Thin boundary modules that talk to `git2`, `gh` CLI, `std::fs`, `notify`, `alacritty_terminal`, or GPUI rendering/async tasks, translating external wire formats and OS errors into domain types.

### 2.3 Pragmatic Port Rule (When to Use a `trait` Port — and When NOT to)
* **Introduce a `trait` Port** only at genuine external boundaries (subprocess, network, filesystem, OS service, or multiple real adapters) where deterministic unit/E2E testing requires substituting a fake implementation (e.g., `quark_github::GhCommandRunner`).
* **Prefer Static Dispatch with a Default Type Parameter:** Define `pub struct GhClient<R = ProcessGhRunner>` so production callers pay zero dynamic-dispatch overhead and keep ergonomic constructors (`GhClient::new`), while tests inject an in-memory fake (`GhClient::with_runner`). Use `Arc<dyn Trait>` only when runtime polymorphism is genuinely needed.
* **Do NOT Introduce Speculative Traits:** Never create 1-to-1 `FooService` / `FooServiceImpl` pairs, `Repository` traits for in-memory structs, or traits for pure internal helpers with a single implementation.

### 2.4 Explicit Anti-Patterns (Excluded from Quark)
* **No Ceremonial Layer Directories in Small Crates:** Do not force `domain/`, `application/`, `infrastructure/`, `interfaces/` subdirectories inside 200–500 LOC crates. Use cohesive, flat domain modules (`error.rs`, `model.rs`, `codec.rs`, `client.rs`).
* **No OOP Boilerplate:** Avoid anemic getters/setters on plain data structs, unnecessary internal DTO copies where no wire/persistence boundary exists, Abstract Factories, or speculative CQRS / Event Sourcing buses.

---

## 3. Domain-Driven Design (DDD) in Idiomatic Rust

1. **Make Illegal States Unrepresentable:** Replace clusters of loosely coupled `Option<T>` and `bool` flags with algebraic `enum`s or cohesive domain sub-state structs so invalid combinations cannot compile.
2. **Parse, Don't Validate:** Parse and normalize untrusted external inputs at the boundary (`parse_github_target`, `parse_unified_diff`, `validate_pr_review_input`) so internal logic operates on trusted domain types.
3. **Typed Domain Errors (`thiserror`):** Every core crate exposes a semantic `thiserror` error enum (`CoreError`, `GitError`, `GithubError`, `TerminalError`). Never leak raw adapter errors (`serde_json::Error`, `git2::Error`, `std::io::Error`) unwrapped across public APIs. Reserve `anyhow` strictly for external trait boundaries that require it (such as `gpui_kit::http_client::HttpClient`).
4. **Ubiquitous Language:** Use full, descriptive domain words in types, fields, and functions (`PullRequestDetail`, `ReviewComment`, `FileDiff`, `WorkspaceState`) — never cryptic abbreviations (`pr_d`, `cmt`, `ctx_buf`).

---

## 4. Clean Code, Modularization & Dead Code Hygiene

### 4.1 Safety & Error Discipline (Compiler-Enforced)
1. **Zero `unsafe` & Zero Production Panics:** Root `Cargo.toml` enforces `unsafe_code = "forbid"`, `clippy::unwrap_used = "warn"`, and `clippy::expect_used = "warn"` (with `allow-unwrap-in-tests = true` and `allow-expect-in-tests = true` in `clippy.toml`), treated as errors via `-D warnings`. Avoid direct slice indexing (`slice[i]`) in production paths; use `.get()`, iterators, or `match`.
2. **Never Silently Discard I/O or Domain Errors:** Do not silence `Result` values with `let _ = ...` on disk, Git, PTY, or GraphQL operations. Propagate with `?`, surface in the UI (`status_message`), or log when no view exists (e.g., app-level menu actions).
   * *Valid exceptions:* infallible `fmt::Write` into a `String` (`writeln!`), and GPUI `WeakEntity::update_in(...)` inside async background tasks where `Err` only means the window was closed while the task was in flight (the inner domain `Result` must still be handled explicitly).
3. **Prioritize Correctness and Clarity:** Readability and explicit invariants always take precedence over premature micro-optimizations.
4. **Comment *Why*, Not *What*:** Use comments only to explain non-obvious invariants, workarounds, or design constraints — never to narrate what the code already states.

### 4.2 Modularization & Soft Size Guardrails
1. **Modern Rust Module Layout:** Use `foo.rs` + `foo/` submodules instead of legacy `foo/mod.rs`.
2. **Vertical Feature Slicing:** Organize complex crates by **domain capability** (`editor`, `changes`, `pull_requests`, `overlays`, `terminal`), not horizontal technical layers (`views/`, `models/`, `controllers/`).
3. **Soft Size Guardrails** (signals to decompose before a monolith forms — pragmatic guidance, not rigid dogma):
   * **Module file:** soft ceiling **~500–600 LOC** (excluding `#[cfg(test)]`).
   * **Non-render function:** soft ceiling **~60–80 LOC**.
   * **GPUI render builder:** soft ceiling **~120–150 LOC** (split complex sidebars/panels into focused section builders such as `render_pr_checks_section` or `render_pr_review_composer`).
   * **Root structs:** avoid God Structs (>15–20 flat fields). Group cohesive domain fields into dedicated sub-state structs.
4. **Locality over Micro-Fragmentation:** Keep closely related types and helpers together; do not split a 150-line file into five 30-line files.

### 4.3 Dead Code Audit & Minimal Visibility
1. **Minimal Visibility (`private` → `pub(crate)` → `pub`):** Expose only a crate's intentional Bounded Context API as `pub`. Keep internal implementation modules and helpers private or `pub(crate)` so `rustc`'s `dead_code` lint automatically detects unused structs, enums, methods, fields, and constants.
2. **Zero `#[allow(dead_code)]` Accumulation:** Never silence `dead_code` or `unused_*` warnings to work around leftover code. Delete confirmed dead code immediately (the only expected `_field` exceptions are RAII drop guards that keep background resources alive, such as `_workspace_watcher` and `_settings_watcher`).
3. **Mandatory Dead-Code Sweep on Refactors:** Whenever refactoring a crate or module, explicitly audit the touched scope for unreferenced `pub` types, legacy scaffold constants, unused imports, and orphaned helpers, remove confirmed dead code, and verify with `make check-core` and `make check-mac`.

---

## 5. GPUI & `quark-ui` Conventions

1. **Parameter Order (`window` before `cx`):** Always order `window: &mut Window` before `cx: &mut Context<Self>`, and call `cx.notify()` explicitly after mutating observable view state.
2. **Pure View-Model Logic Separated from `Render`:** Extract non-trivial calculations (diff split rows, spacer row estimation, terminal grid sizing, PR auto-selection, branch/worktree filtering, zoom clamping, tab-close index transitions) into pure functions or methods on sub-state structs so they can be unit-tested without a GPUI window.
3. **Sub-State Structs vs. `Entity<T>` Heuristic:**
   * Default to **cohesive sub-state structs** owned by `WorkspaceView` (e.g., `ShellState`, `EditorWorkspaceState`, `ChangesState`, `PullRequestState`, `OverlayState`, `TerminalDrawerState`) when features coordinate tightly across tabs, focus, and the status bar.
   * Promote a component to a standalone GPUI `Entity<T>` when it needs independent render invalidation, isolated focus/subscription lifecycle, or reuse across windows (such as `WelcomeView`).
4. **Keep `Render` Pure:** Never perform synchronous disk I/O, Git queries, or subprocess execution inside `Render::render`. Offload blocking work to `cx.background_executor().spawn(...)` inside action handlers and apply results via `this.update_in(cx, ...)`.
