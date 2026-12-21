# `quark-lsp` — Lightweight OS-Agnostic LSP Client & Server Registry

## Purpose & Boundaries
`quark-lsp` provides zero-config, lightweight **Language Server Protocol (LSP 3.17)** support for Quark's editor (`publishDiagnostics`, `textDocument/definition`, `textDocument/hover`, and document lifecycle notifications).

**Platform constraint:** Pure OS-agnostic Rust (`std::thread` + `std::sync::mpsc` + `std::process::Command`). Zero `gpui` / macOS dependencies, zero heavy async runtimes, and zero automatic binary downloads. Uses `lsp-types = "0.97"` (Apache-2.0 / MIT).

---

## Module Map
- `src/lib.rs` — Public bounded-context exports (`LspManager`, `LspClient`, `LspServerLauncher`, `ProcessLspLauncher`, `LspConnection`, `LspServerSpec`, `DiagnosticsUpdate`, `LspError`, URI/codec/protocol helpers, and `lsp_types` re-export).
- `src/error.rs` — Typed domain error enum (`LspError` via `thiserror`).
- `src/codec.rs` — Pure JSON-RPC 2.0 `Content-Length` framing (`encode_message`, `read_message`, 16 MiB frame limit).
- `src/registry.rs` — Built-in server catalog (`specs_for_language`, `lsp_language_id`), local binary discovery (`resolve_server_binary` scanning `PATH` plus Homebrew/Cargo/Go/local/Volta bins), and pure `file://` URI conversion (`path_to_uri`, `uri_to_path`).
- `src/protocol.rs` — Pure JSON-RPC request/notification builders and response parsers (`parse_definition_response` handling `Location`, `Vec<Location>`, and `Vec<LocationLink>`; `parse_hover_response`; `parse_publish_diagnostics`).
- `src/transport.rs` — `LspServerLauncher` port, `LspConnection`, and default `ProcessLspLauncher` stdio adapter with RAII child termination on drop.
- `src/client.rs` — Thread-safe `LspClient` with background dispatcher thread, request-ID correlation, timeouts, monotonic document versions, and benign responses to incoming server requests.
- `src/manager.rs` — Per-workspace `LspManager<L = ProcessLspLauncher>` with lazy one-server-per-language-group startup, unavailable-group caching, diagnostics cache, and `drain_updates()`.
- `src/symbol_fallback.rs` — Zero-dependency lexical fallback (`find_symbol_definitions`, `extract_identifier_at`, `match_definition_in_line`, `related_extensions`) powered by `ignore::WalkBuilder`, providing *Go to Definition* inside `repo_root` even when no host LSP server is installed.

---

## Built-In Language Server Registry
Detected automatically when installed locally (no Settings toggles):
- **Rust:** `rust-analyzer`
- **Go:** `gopls`
- **TypeScript / TSX / JavaScript:** `typescript-language-server --stdio`
- **Python:** `pyright-langserver --stdio` (fallback: `pylsp`)
- **C / C++:** `clangd`
- **PHP:** `intelephense --stdio` (fallback: `phpactor language-server`)
- **Swift:** `sourcekit-lsp`
- **Zig:** `zls`
- **Lua:** `lua-language-server`
- **Ruby:** `ruby-lsp`

---

## How to Verify
```bash
# Inside Docker (or via host cargo when Docker is unavailable)
cargo clippy -p quark-lsp --all-targets -- -D warnings
cargo test -p quark-lsp
```
