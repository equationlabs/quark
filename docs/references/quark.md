# `quark` — Desktop App Entrypoint

## Purpose & Boundaries
`quark` is the thin desktop application entrypoint (`crates/quark/src/main.rs`) that resolves the initial launch configuration and starts the native GPUI desktop shell via `quark_ui::run(...)`.

**Platform constraint:** Depends on `quark-ui`, so it builds and tests on the macOS host (`make check-mac`, `make test-ui`).

## Architecture Direction (`v0.16.0+`)
Quark is a classic native desktop app (`Quark.app`), not a subcommand CLI tool:
- **Current (`v0.15.x`):** Still parses legacy `clap` subcommands (`quark [PATH]`, `quark diff`, `quark pr [TARGET]`) until `v0.16.0`.
- **Target (`v0.16.0+`):** Deprecate `clap` and CLI subcommands (`diff`, `pr`). Launching `Quark.app` with no arguments opens the native Welcome Window (*Recent Repositories*, *Open Local Repository...*, *Open GitHub PR URL...*). An optional single repository path argument (`quark [path]`) is retained so terminal users can launch the app via an optional shell launcher (`v1.0.0`).

## Key Conventions & Pitfalls
- Keep `crates/quark/src/main.rs` minimal: startup/launch resolution only. All UI and business logic belongs in `quark-ui` or the core crates.
- Ignore macOS LaunchServices arguments (such as `-psn_*`) when inspecting process arguments.

## How to Verify
```bash
make check-mac
make test-ui
```
