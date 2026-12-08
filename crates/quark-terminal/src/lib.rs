//! Embedded PTY terminal backend for Quark IDE powered by `alacritty_terminal`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config as TermConfig, Term};
use alacritty_terminal::tty::{Options as TtyOptions, Shell};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use thiserror::Error;

/// Crate identifier for workspace wiring checks.
pub const CRATE_NAME: &str = "quark-terminal";

/// Errors returned by PTY terminal session creation or I/O.
#[derive(Debug, Error)]
pub enum TerminalError {
    /// Failed to spawn the underlying PTY or shell process.
    #[error("failed to spawn PTY: {0}")]
    Spawn(String),
}

/// Configuration for spawning a [`TerminalSession`].
#[derive(Debug, Clone)]
pub struct TerminalConfig {
    /// Initial working directory for the shell.
    pub working_dir: PathBuf,
    /// Initial terminal width in columns.
    pub cols: u16,
    /// Initial terminal height in rows.
    pub rows: u16,
    /// Optional explicit shell executable (defaults to `$SHELL` or `/bin/zsh`).
    pub shell: Option<String>,
}

impl TerminalConfig {
    /// Creates a default terminal configuration (`100x16`) rooted at `working_dir`.
    pub fn new(working_dir: PathBuf) -> Self {
        Self {
            working_dir,
            cols: 100,
            rows: 16,
            shell: None,
        }
    }
}

/// Foreground color representation decoupled from `alacritty_terminal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalColor {
    Default,
    /// Standard ANSI 16-color index (`0..=15`).
    Named(u8),
    /// 24-bit RGB color.
    Rgb(u8, u8, u8),
}

/// A styled run of characters on a terminal line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSpan {
    pub text: String,
    pub fg: TerminalColor,
    pub bold: bool,
    pub dim: bool,
    pub inverse: bool,
}

/// A single rendered row of the terminal viewport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalLine {
    pub spans: Vec<TerminalSpan>,
}

/// Point-in-time snapshot of the visible terminal grid and cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSnapshot {
    pub lines: Vec<TerminalLine>,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub cols: usize,
    pub rows: usize,
    pub exited: bool,
}

#[derive(Debug, Clone, Copy)]
struct TermSize {
    cols: usize,
    rows: usize,
}

impl Dimensions for TermSize {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Clone)]
struct EventProxy {
    dirty: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
}

impl EventListener for EventProxy {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => {
                self.dirty.store(true, Ordering::Release);
            }
            Event::Exit | Event::ChildExit(_) => {
                self.exited.store(true, Ordering::Release);
                self.dirty.store(true, Ordering::Release);
            }
            _ => {}
        }
    }
}

/// Live PTY-backed terminal session running an `alacritty_terminal` event loop.
pub struct TerminalSession {
    sender: EventLoopSender,
    term: Arc<FairMutex<Term<EventProxy>>>,
    dirty: Arc<AtomicBool>,
    exited: Arc<AtomicBool>,
    cols: u16,
    rows: u16,
    shell_name: String,
}

impl TerminalSession {
    /// Spawns a new PTY shell session with the given configuration.
    pub fn spawn(config: TerminalConfig) -> Result<Self, TerminalError> {
        let shell_program = config.shell.unwrap_or_else(default_shell);
        let shell_name = std::path::Path::new(&shell_program)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("sh")
            .to_owned();

        let cols = config.cols.max(20);
        let rows = config.rows.max(4);
        let size = TermSize {
            cols: usize::from(cols),
            rows: usize::from(rows),
        };

        let dirty = Arc::new(AtomicBool::new(true));
        let exited = Arc::new(AtomicBool::new(false));
        let proxy = EventProxy {
            dirty: Arc::clone(&dirty),
            exited: Arc::clone(&exited),
        };

        let term = Arc::new(FairMutex::new(Term::new(
            TermConfig::default(),
            &size,
            proxy.clone(),
        )));

        let mut env = HashMap::new();
        env.insert("TERM".to_owned(), "xterm-256color".to_owned());
        env.insert("COLORTERM".to_owned(), "truecolor".to_owned());

        let tty_options = TtyOptions {
            shell: Some(Shell::new(shell_program, Vec::new())),
            working_directory: Some(config.working_dir),
            env,
            ..TtyOptions::default()
        };

        let window_size = WindowSize {
            num_lines: rows,
            num_cols: cols,
            cell_width: 8,
            cell_height: 16,
        };

        let pty = alacritty_terminal::tty::new(&tty_options, window_size, 0)
            .map_err(|err| TerminalError::Spawn(err.to_string()))?;

        let event_loop = EventLoop::new(Arc::clone(&term), proxy, pty, false, false)
            .map_err(|err| TerminalError::Spawn(err.to_string()))?;
        let sender = event_loop.channel();
        let _handle = event_loop.spawn();

        Ok(Self {
            sender,
            term,
            dirty,
            exited,
            cols,
            rows,
            shell_name,
        })
    }

    /// Returns the short shell name (e.g. `zsh`, `bash`, `sh`).
    pub fn shell_name(&self) -> &str {
        &self.shell_name
    }

    /// Sends raw input bytes to the PTY.
    pub fn write_bytes(&self, bytes: &[u8]) {
        if !bytes.is_empty() {
            let _ = self.sender.send(Msg::Input(bytes.to_vec().into()));
        }
    }

    /// Sends UTF-8 text to the PTY.
    pub fn write_str(&self, text: &str) {
        self.write_bytes(text.as_bytes());
    }

    /// Resizes the terminal grid and PTY window.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let cols = cols.max(20);
        let rows = rows.max(4);
        if cols == self.cols && rows == self.rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;

        let size = TermSize {
            cols: usize::from(cols),
            rows: usize::from(rows),
        };
        self.term.lock().resize(size);
        let _ = self.sender.send(Msg::Resize(WindowSize {
            num_lines: rows,
            num_cols: cols,
            cell_width: 8,
            cell_height: 16,
        }));
        self.dirty.store(true, Ordering::Release);
    }

    /// Returns `true` if new output arrived since the last check, resetting the flag.
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }

    /// Returns `true` if the child shell process has exited.
    pub fn is_exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    /// Captures a snapshot of the visible terminal rows and cursor position.
    pub fn snapshot(&self) -> TerminalSnapshot {
        let rows = usize::from(self.rows);
        let cols = usize::from(self.cols);
        type CellTuple = (char, TerminalColor, bool, bool, bool);
        let mut lines: Vec<Vec<CellTuple>> = vec![Vec::new(); rows];

        let term = self.term.lock();
        let content = term.renderable_content();
        let cursor_line = usize::try_from(content.cursor.point.line.0.max(0)).unwrap_or(0);
        let cursor_col = content.cursor.point.column.0;

        for indexed in content.display_iter {
            let line_idx = indexed.point.line.0;
            if line_idx < 0 {
                continue;
            }
            let Ok(row) = usize::try_from(line_idx) else {
                continue;
            };
            if row >= rows {
                continue;
            }
            let cell = indexed.cell;
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let ch = if cell.c == '\0' { ' ' } else { cell.c };
            let fg = map_color(cell.fg);
            let bold = cell.flags.contains(Flags::BOLD);
            let dim = cell.flags.contains(Flags::DIM);
            let inverse = cell.flags.contains(Flags::INVERSE);
            lines[row].push((ch, fg, bold, dim, inverse));
        }

        let rendered_lines = lines
            .into_iter()
            .map(|mut cells| {
                while cells.last().is_some_and(|(ch, fg, bold, dim, inv)| {
                    *ch == ' ' && *fg == TerminalColor::Default && !*bold && !*dim && !*inv
                }) {
                    cells.pop();
                }

                let mut spans: Vec<TerminalSpan> = Vec::new();
                for (ch, fg, bold, dim, inverse) in cells {
                    if let Some(last) = spans.last_mut()
                        && last.fg == fg
                        && last.bold == bold
                        && last.dim == dim
                        && last.inverse == inverse
                    {
                        last.text.push(ch);
                        continue;
                    }
                    spans.push(TerminalSpan {
                        text: ch.to_string(),
                        fg,
                        bold,
                        dim,
                        inverse,
                    });
                }
                TerminalLine { spans }
            })
            .collect();

        TerminalSnapshot {
            lines: rendered_lines,
            cursor_line: cursor_line.min(rows.saturating_sub(1)),
            cursor_col: cursor_col.min(cols.saturating_sub(1)),
            cols,
            rows,
            exited: self.is_exited(),
        }
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = self.sender.send(Msg::Shutdown);
    }
}

fn default_shell() -> String {
    if let Ok(shell) = std::env::var("SHELL")
        && !shell.trim().is_empty()
    {
        return shell;
    }
    if cfg!(target_os = "macos") {
        "/bin/zsh".to_owned()
    } else {
        "/bin/sh".to_owned()
    }
}

fn map_color(color: Color) -> TerminalColor {
    match color {
        Color::Named(named) => match named {
            NamedColor::Black => TerminalColor::Named(0),
            NamedColor::Red => TerminalColor::Named(1),
            NamedColor::Green => TerminalColor::Named(2),
            NamedColor::Yellow => TerminalColor::Named(3),
            NamedColor::Blue => TerminalColor::Named(4),
            NamedColor::Magenta => TerminalColor::Named(5),
            NamedColor::Cyan => TerminalColor::Named(6),
            NamedColor::White => TerminalColor::Named(7),
            NamedColor::BrightBlack => TerminalColor::Named(8),
            NamedColor::BrightRed => TerminalColor::Named(9),
            NamedColor::BrightGreen => TerminalColor::Named(10),
            NamedColor::BrightYellow => TerminalColor::Named(11),
            NamedColor::BrightBlue => TerminalColor::Named(12),
            NamedColor::BrightMagenta => TerminalColor::Named(13),
            NamedColor::BrightCyan => TerminalColor::Named(14),
            NamedColor::BrightWhite => TerminalColor::Named(15),
            _ => TerminalColor::Default,
        },
        Color::Spec(rgb) => TerminalColor::Rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(idx) if idx < 16 => TerminalColor::Named(idx),
        Color::Indexed(_) => TerminalColor::Default,
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn crate_name_is_set() {
        assert_eq!(CRATE_NAME, "quark-terminal");
    }

    #[test]
    fn pty_runs_command_and_captures_output() {
        let mut config = TerminalConfig::new(std::env::temp_dir());
        config.shell = Some("/bin/sh".to_owned());

        let session = TerminalSession::spawn(config).expect("spawn /bin/sh PTY");
        session.write_str("echo QUARK_PTY_OK\n");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut found = false;
        while Instant::now() < deadline {
            let snap = session.snapshot();
            let full_text: String = snap
                .lines
                .iter()
                .map(|line| {
                    line.spans
                        .iter()
                        .map(|s| s.text.as_str())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n");
            if full_text.contains("QUARK_PTY_OK") {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        assert!(found, "expected QUARK_PTY_OK in PTY snapshot output");
    }
}
