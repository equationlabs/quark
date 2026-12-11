# `quark-terminal` — Embedded PTY Terminal Backend

## Purpose & Boundaries
`quark-terminal` wraps `alacritty_terminal` (`0.25`) to spawn an interactive login shell PTY and expose an OS-agnostic grid snapshot (`TerminalSnapshot`) for `quark-ui` to render.

**Must NOT depend on:** `gpui`, `gpui-kit`, or `quark-ui`. Must compile and pass tests inside Linux Docker.

## Module Map & Public APIs
- `src/lib.rs`:
  - `TerminalConfig::new(working_dir)` — configures `cols`, `rows`, `working_dir`, and optional `shell`.
  - `TerminalSession::spawn(config)` — spawns the PTY and background `EventLoop`.
  - `TerminalSession::write_bytes(&[u8])` / `resize(cols, rows)` / `snapshot() -> TerminalSnapshot`.
  - `TerminalSnapshot`, `TerminalLine`, `TerminalSpan`, `TerminalColor` (`Default`, `Named(u8)`, `Rgb(u8, u8, u8)`), `TerminalError`.

## Key Conventions & Pitfalls
- **`alacritty_terminal 0.25` `EventLoop::new`:** The 5th argument is `bool` (`drain_on_exit`), not `Option`.
- **Login shell (`-l`):** Default shells (`$SHELL` / `/bin/zsh`) are launched with `-l` so user PATH, Homebrew, Starship/Oh-My-Zsh prompts, and `zsh-autosuggestions` behave identically to the user's native terminal.
- **Color & cursor fidelity:** Full xterm 256-color palette (`Indexed(16..255)`), `bg`, `dim` (`zsh-autosuggestions`), `inverse` (`Tab` completion), and `is_cursor` are mapped onto `TerminalSpan` so the UI renders exact grid cells.

## How to Verify
```bash
make fmt
make check-core
```
