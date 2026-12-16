# `quark` — Desktop App Entrypoint

## Purpose & Boundaries
`quark` is the thin desktop application entrypoint (`crates/quark/src/main.rs`) that resolves the initial launch configuration and starts the native GPUI desktop shell via `quark_ui::run(...)`.

**Platform constraint:** Depends on `quark-ui`, so it builds and tests on the macOS host (`make check-mac`, `make test-ui`).

## Architecture & Launch Behavior
Quark is a classic native desktop app (`Quark.app`), not a subcommand CLI tool:
- Launching `Quark.app` (or `quark`) with no arguments opens the native Welcome Window (*Recent Repositories*, *Open Local Repository...*, *Open GitHub PR URL...*).
- An optional single repository path argument (`quark [path]`) launches directly into a local workspace window (`LaunchTarget::Workspace(LaunchConfig::local(path))`).
- `resolve_launch_target` ignores `argv[0]`, empty arguments, and macOS LaunchServices `-psn_*` flags.

## Key Conventions & Pitfalls
- Keep `crates/quark/src/main.rs` minimal: startup/launch resolution only. All UI and business logic belongs in `quark-ui` or the core crates.
- Ignore macOS LaunchServices arguments (such as `-psn_*`) when inspecting process arguments.

## How to Verify
```bash
make check-mac
make test-ui
```
