# Quark — Rust Coding Guidelines & Core Engineering Rules

## 1. Core Engineering & UX Rules

* **Strict MVP Scope (`v0.1.0`–`v1.0.0`):** Do **not** implement deferred `v1.1.0+` features (LSP, multi-cursor, code folding, visual Settings UI, Vim mode, Mechanism B `quark handoff` / `quark mcp`) unless explicitly asked.
* **Zero Repo Pollution:**
  * User config lives in `~/.config/quark/settings.json` (JSON, hot-reload).
  * Draft local review comments and workspace UI state live in `~/.local/share/quark/workspaces/<repo-hash>/`. Never write untracked files into the target repository.
* **Layout & Visual Defaults:**
  * One native window per repository/workspace (Zed-style).
  * **3-View Sidebar** (*Files*, *Changes*, *Pull Requests*) + **Activity Rail** default to the **right** side (configurable).
  * **Nerd Font with ligatures** enabled by default (`FiraCode Nerd Font`, `CaskaydiaCove Nerd Font`, or `Google Sans Code`).
* **Shared Diff + Inline Threads Engine:** Reuse the exact same diff + inline-card component for both local *Changes* and GitHub *Pull Requests*.
* **Live Reload:** External disk edits from the user's CLI agent must auto-reload clean buffers and refresh Git status/diffs without losing scroll position or pending comments.
* **License Guardrail:** Use Apache-2.0 / MIT / CC0 dependencies only. **Never** copy GPL-3.0 code or assets from Zed.

---

## 2. Rust & GPUI Coding Guidelines

1. **Prioritize Correctness and Clarity:** Code correctness and readability take precedence over premature micro-optimizations.
2. **Zero Panics in Production Paths:** Avoid `.unwrap()` and direct indexing (`slice[i]`) outside `#[cfg(test)]`. Propagate errors with `?` or handle variants explicitly with `match`, `if let`, `.get()`, or `.unwrap_or_default()`.
3. **Never Silently Discard Errors:** Do not silence `Result` values with `let _ = ...` on I/O, Git, PTY, or GraphQL operations. Propagate the error or surface it in the UI (`status_message`).
4. **Use Full Descriptive Words:** Prefer full words over cryptic abbreviations in variable, struct, enum, and function names.
5. **Comment *Why*, Not *What*:** Avoid comments that summarize what the code already expresses. Use comments only to explain non-obvious invariants, workarounds, or design constraints.
6. **Modern Module Structure & Locality:** Use `foo.rs` + `foo/` instead of legacy `foo/mod.rs`, and add new functionality to existing logical modules rather than proliferating tiny files.
7. **GPUI Conventions (`window` before `cx`):** In `quark-ui` methods, always order `window: &mut Window` before `cx: &mut Context<Self>`, and call `cx.notify()` explicitly after mutating observable view state.
