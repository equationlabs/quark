# `quark` — CLI Binary Entrypoint

## Purpose & Boundaries
`quark` is the thin CLI entrypoint (`crates/quark/src/main.rs`) that parses command-line arguments with `clap`, constructs a `quark_ui::LaunchConfig`, and launches the native GPUI desktop window via `quark_ui::run(config)`.

**Platform constraint:** Depends on `quark-ui`, so it builds and tests on the macOS host (`make check-mac`, `make test-ui`).

## Module Map & Public APIs
- `src/main.rs`:
  - `Cli` & `Command` (`clap` derive) — defines:
    - `quark [PATH]` -> `SidebarView::Files`
    - `quark diff [PATH]` -> `SidebarView::Changes`
    - `quark pr [TARGET] [--path PATH]` -> `SidebarView::PullRequests`, where `TARGET` can be a PR number (`42`), a GitHub URL (`https://github.com/owner/repo/pull/42` or `https://github.com/owner/repo`), or `owner/repo#42`.
  - `resolve_launch_config(cli: Cli) -> anyhow::Result<LaunchConfig>` — pure resolver unit-tested in `mod tests`.

## Key Conventions & Pitfalls
- Keep `crates/quark/src/main.rs` minimal: argument parsing and `LaunchConfig` resolution only. All UI/business logic belongs in `quark-ui` or the core crates.

## How to Verify
```bash
make check-mac
make test-ui
```
