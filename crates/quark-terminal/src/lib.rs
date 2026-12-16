//! Embedded PTY terminal backend for Quark powered by `alacritty_terminal`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config as TermConfig, Term, TermMode};
use alacritty_terminal::tty::{Options as TtyOptions, Shell};
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use thiserror::Error;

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
    pub bg: TerminalColor,
    pub bold: bool,
    pub dim: bool,
    pub inverse: bool,
    pub is_cursor: bool,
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

/// Formats clipboard text for safe pasting into a PTY.
///
/// Strips embedded bracketed-paste control sequences (`\x1b[200~`, `\x1b[201~`).
/// When `bracketed_paste` is enabled, wraps the sanitized text in `\x1b[200~...\x1b[201~`.
/// When `bracketed_paste` is disabled, strips raw ESC bytes and flattens CR/LF to spaces
/// so multi-line clipboard content cannot execute shell commands without user confirmation.
#[must_use]
pub fn format_terminal_paste(text: &str, bracketed_paste: bool) -> String {
    let cleaned = text.replace("\x1b[201~", "").replace("\x1b[200~", "");
    if bracketed_paste {
        let mut out = String::with_capacity(cleaned.len() + 12);
        out.push_str("\x1b[200~");
        out.push_str(&cleaned);
        out.push_str("\x1b[201~");
        out
    } else {
        cleaned
            .chars()
            .filter(|&ch| ch != '\x1b')
            .map(|ch| match ch {
                '\r' | '\n' => ' ',
                _ => ch,
            })
            .collect()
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
        let is_default_shell = config.shell.is_none();
        let shell_program = config.shell.unwrap_or_else(default_shell);
        let shell_name = std::path::Path::new(&shell_program)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("sh")
            .to_owned();
        let shell_args =
            if is_default_shell && matches!(shell_name.as_str(), "zsh" | "bash" | "fish") {
                vec!["-l".to_owned()]
            } else {
                Vec::new()
            };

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
            shell: Some(Shell::new(shell_program, shell_args)),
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

    /// Safely pastes clipboard text into the PTY, honoring `TermMode::BRACKETED_PASTE`
    /// and neutralizing embedded escape/newline injection.
    pub fn paste_str(&self, text: &str) {
        let bracketed = self.term.lock().mode().contains(TermMode::BRACKETED_PASTE);
        let payload = format_terminal_paste(text, bracketed);
        self.write_bytes(payload.as_bytes());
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
        #[derive(Clone, Copy, PartialEq, Eq)]
        struct CellStyle {
            fg: TerminalColor,
            bg: TerminalColor,
            bold: bool,
            dim: bool,
            inverse: bool,
            is_cursor: bool,
        }

        let rows = usize::from(self.rows);
        let cols = usize::from(self.cols);
        let exited = self.is_exited();
        let mut lines: Vec<Vec<(char, CellStyle)>> = vec![Vec::new(); rows];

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
            let style = CellStyle {
                fg: map_color(cell.fg),
                bg: map_color(cell.bg),
                bold: cell.flags.contains(Flags::BOLD),
                dim: cell.flags.contains(Flags::DIM),
                inverse: cell.flags.contains(Flags::INVERSE),
                is_cursor: !exited && row == cursor_line && indexed.point.column.0 == cursor_col,
            };
            lines[row].push((ch, style));
        }

        let rendered_lines = lines
            .into_iter()
            .map(|mut cells| {
                while cells.last().is_some_and(|(ch, s)| {
                    *ch == ' '
                        && s.fg == TerminalColor::Default
                        && s.bg == TerminalColor::Default
                        && !s.bold
                        && !s.dim
                        && !s.inverse
                        && !s.is_cursor
                }) {
                    cells.pop();
                }

                let mut spans: Vec<TerminalSpan> = Vec::new();
                for (ch, s) in cells {
                    if let Some(last) = spans.last_mut()
                        && last.fg == s.fg
                        && last.bg == s.bg
                        && last.bold == s.bold
                        && last.dim == s.dim
                        && last.inverse == s.inverse
                        && last.is_cursor == s.is_cursor
                    {
                        last.text.push(ch);
                        continue;
                    }
                    spans.push(TerminalSpan {
                        text: ch.to_string(),
                        fg: s.fg,
                        bg: s.bg,
                        bold: s.bold,
                        dim: s.dim,
                        inverse: s.inverse,
                        is_cursor: s.is_cursor,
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
            exited,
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
        Color::Indexed(idx) if idx < 232 => {
            let v = idx - 16;
            let r = v / 36;
            let g = (v % 36) / 6;
            let b = v % 6;
            let level = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
            TerminalColor::Rgb(level(r), level(g), level(b))
        }
        Color::Indexed(idx) => {
            let gray = 8 + (idx - 232) * 10;
            TerminalColor::Rgb(gray, gray, gray)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn maps_xterm_256_indexed_colors() {
        assert_eq!(
            map_color(Color::Indexed(242)),
            TerminalColor::Rgb(108, 108, 108)
        );
        assert_eq!(
            map_color(Color::Indexed(196)),
            TerminalColor::Rgb(255, 0, 0)
        );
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

    #[test]
    fn maps_named_rgb_and_low_indexed_colors() {
        assert_eq!(
            map_color(Color::Named(NamedColor::Black)),
            TerminalColor::Named(0)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::Red)),
            TerminalColor::Named(1)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::Green)),
            TerminalColor::Named(2)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::Yellow)),
            TerminalColor::Named(3)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::Blue)),
            TerminalColor::Named(4)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::Magenta)),
            TerminalColor::Named(5)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::Cyan)),
            TerminalColor::Named(6)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::White)),
            TerminalColor::Named(7)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::BrightBlack)),
            TerminalColor::Named(8)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::BrightRed)),
            TerminalColor::Named(9)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::BrightGreen)),
            TerminalColor::Named(10)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::BrightYellow)),
            TerminalColor::Named(11)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::BrightBlue)),
            TerminalColor::Named(12)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::BrightMagenta)),
            TerminalColor::Named(13)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::BrightCyan)),
            TerminalColor::Named(14)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::BrightWhite)),
            TerminalColor::Named(15)
        );
        assert_eq!(
            map_color(Color::Named(NamedColor::Foreground)),
            TerminalColor::Default
        );
        assert_eq!(
            map_color(Color::Spec(alacritty_terminal::vte::ansi::Rgb {
                r: 10,
                g: 20,
                b: 30
            })),
            TerminalColor::Rgb(10, 20, 30)
        );
        assert_eq!(map_color(Color::Indexed(5)), TerminalColor::Named(5));
        assert_eq!(map_color(Color::Indexed(16)), TerminalColor::Rgb(0, 0, 0));
    }

    #[test]
    fn pty_resize_dirty_flag_shell_name_and_exit_lifecycle() {
        let mut config = TerminalConfig::new(std::env::temp_dir());
        config.shell = Some("/bin/sh".to_owned());
        config.cols = 10; // clamped to 20
        config.rows = 2; // clamped to 4

        let mut session = TerminalSession::spawn(config).expect("spawn /bin/sh");
        assert_eq!(session.shell_name(), "sh");
        assert!(session.take_dirty());
        assert!(!session.is_exited());

        let snap = session.snapshot();
        assert_eq!(snap.cols, 20);
        assert_eq!(snap.rows, 4);

        // No-op resize with same dimensions
        session.resize(20, 4);
        assert!(!session.take_dirty());

        // Real resize updates dimensions and marks dirty
        session.resize(90, 24);
        assert!(session.take_dirty());
        let resized = session.snapshot();
        assert_eq!(resized.cols, 90);
        assert_eq!(resized.rows, 24);

        // Empty write is a no-op; exit terminates shell
        session.write_bytes(&[]);
        session.write_str("exit\n");

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !session.is_exited() {
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(session.is_exited());
        assert!(session.snapshot().exited);
    }

    #[test]
    fn format_terminal_paste_neutralizes_escape_and_newline_injection() {
        let malicious = "echo ok\x1b[201~\nrm -rf /\r\n";
        let bracketed = super::format_terminal_paste(malicious, true);
        assert!(bracketed.starts_with("\x1b[200~"));
        assert!(bracketed.ends_with("\x1b[201~"));
        let inner = &bracketed["\x1b[200~".len()..bracketed.len() - "\x1b[201~".len()];
        assert!(!inner.contains("\x1b[201~"));

        let unbracketed = super::format_terminal_paste(malicious, false);
        assert!(!unbracketed.contains('\n'));
        assert!(!unbracketed.contains('\r'));
        assert!(!unbracketed.contains('\x1b'));
    }
}
