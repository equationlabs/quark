//! Terminal keystroke translation and ANSI color helpers for `quark-ui`.

use gpui_kit::Keystroke;
use quark_terminal::{TerminalColor, TerminalSnapshot};

use crate::theme::QuarkPalette;

/// Translates a GPUI [`Keystroke`] into raw PTY bytes, returning `None` for
/// platform (`Cmd`) shortcuts so they are handled by the IDE instead.
pub fn keystroke_to_pty_bytes(ks: &Keystroke) -> Option<Vec<u8>> {
    if ks.modifiers.platform {
        return None;
    }

    if ks.modifiers.control && !ks.modifiers.alt {
        let key = ks.key.as_str();
        if key.len() == 1 {
            let b = key.as_bytes()[0];
            if b.is_ascii_lowercase() {
                return Some(vec![b - b'a' + 1]);
            }
            if b.is_ascii_uppercase() {
                return Some(vec![b - b'A' + 1]);
            }
        }
    }

    match ks.key.as_str() {
        "enter" => Some(vec![b'\r']),
        "backspace" => Some(vec![0x7f]),
        "tab" => Some(vec![b'\t']),
        "escape" => Some(vec![0x1b]),
        "up" => Some(b"\x1b[A".to_vec()),
        "down" => Some(b"\x1b[B".to_vec()),
        "right" => Some(b"\x1b[C".to_vec()),
        "left" => Some(b"\x1b[D".to_vec()),
        "home" => Some(b"\x1b[H".to_vec()),
        "end" => Some(b"\x1b[F".to_vec()),
        "delete" => Some(b"\x1b[3~".to_vec()),
        "pageup" => Some(b"\x1b[5~".to_vec()),
        "pagedown" => Some(b"\x1b[6~".to_vec()),
        _ => {
            if let Some(ch) = ks.key_char.as_deref()
                && !ch.is_empty()
            {
                return Some(ch.as_bytes().to_vec());
            }
            if ks.key.chars().count() == 1 {
                Some(ks.key.as_bytes().to_vec())
            } else {
                None
            }
        }
    }
}

/// Resolves foreground and optional background hex colors for a [`quark_terminal::TerminalSpan`].
pub fn resolve_terminal_colors(
    span: &quark_terminal::TerminalSpan,
    palette: &QuarkPalette,
    show_cursor: bool,
) -> (u32, Option<u32>) {
    if span.is_cursor && show_cursor {
        return (palette.accent_fg, Some(palette.accent_brand));
    }

    let fg = if span.dim && span.fg == TerminalColor::Default {
        palette.text_muted
    } else {
        resolve_terminal_fg(span.fg, palette)
    };
    let bg = if span.bg == TerminalColor::Default {
        None
    } else {
        Some(resolve_terminal_fg(span.bg, palette))
    };

    if span.inverse {
        (bg.unwrap_or(palette.bg_canvas), Some(fg))
    } else {
        (fg, bg)
    }
}

/// Resolves a [`TerminalColor`] into a hex RGB color suitable for the active [`QuarkPalette`].
pub fn resolve_terminal_fg(color: TerminalColor, palette: &QuarkPalette) -> u32 {
    match color {
        TerminalColor::Default => palette.text_primary,
        TerminalColor::Rgb(r, g, b) => (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b),
        TerminalColor::Named(idx) => match idx {
            0 => palette.bg_elevated,
            1 => palette.status_danger,
            2 => palette.status_success,
            3 => palette.status_warning,
            4 => 0x60A5FA,
            5 => 0xD89CF6,
            6 => palette.accent_brand,
            7 => palette.text_primary,
            8 => palette.text_muted,
            9 => 0xF87171,
            10 => 0x4ADE80,
            11 => 0xFACC15,
            12 => 0x60A5FA,
            13 => 0xE879F9,
            14 => 0x67E8F9,
            15 => 0xFFFFFF,
            _ => palette.text_primary,
        },
    }
}

/// Collects visible terminal lines into plain text for clipboard copy,
/// trimming trailing whitespace per line and trailing empty lines.
#[must_use]
pub fn snapshot_to_clipboard_text(snap: &TerminalSnapshot) -> String {
    let mut lines: Vec<String> = snap
        .lines
        .iter()
        .map(|line| {
            let mut row = String::new();
            for span in &line.spans {
                row.push_str(&span.text);
            }
            row.trim_end().to_owned()
        })
        .collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(key: &'static str) -> Keystroke {
        Keystroke::parse(key).expect("valid keystroke")
    }

    #[test]
    fn translates_navigation_control_and_printable_keys() {
        assert_eq!(keystroke_to_pty_bytes(&stroke("enter")), Some(vec![b'\r']));
        assert_eq!(
            keystroke_to_pty_bytes(&stroke("backspace")),
            Some(vec![0x7f])
        );
        assert_eq!(
            keystroke_to_pty_bytes(&stroke("up")),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(keystroke_to_pty_bytes(&stroke("ctrl-c")), Some(vec![0x03]));
        assert_eq!(keystroke_to_pty_bytes(&stroke("a")), Some(b"a".to_vec()));
        assert_eq!(keystroke_to_pty_bytes(&stroke("cmd-p")), None);
    }

    #[test]
    fn snapshot_to_clipboard_text_trims_trailing_blank_lines() {
        use quark_terminal::{TerminalLine, TerminalSpan};
        let span = |text: &str| TerminalSpan {
            text: text.to_owned(),
            fg: TerminalColor::Default,
            bg: TerminalColor::Default,
            bold: false,
            dim: false,
            inverse: false,
            is_cursor: false,
        };
        let snap = TerminalSnapshot {
            lines: vec![
                TerminalLine {
                    spans: vec![span("$ ls   ")],
                },
                TerminalLine {
                    spans: vec![span("src  "), span("Cargo.toml  ")],
                },
                TerminalLine { spans: vec![] },
            ],
            cursor_line: 2,
            cursor_col: 0,
            cols: 80,
            rows: 24,
            exited: false,
        };
        assert_eq!(snapshot_to_clipboard_text(&snap), "$ ls\nsrc  Cargo.toml");
    }
}
