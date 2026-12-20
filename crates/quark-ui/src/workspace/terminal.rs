//! Embedded PTY terminal drawer state, grid sizing, lifecycle, and rendering.

use std::time::Instant;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    ClipboardItem, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, Window,
    div, px,
};
use quark_terminal::{TerminalConfig, TerminalSession};

use crate::ToggleTerminal;
use crate::chrome::{self, ButtonTone, SHELL_GUTTER};
use crate::terminal_view::{
    keystroke_to_pty_bytes, resolve_terminal_colors, snapshot_to_clipboard_text,
};
use crate::theme::color;

use super::WorkspaceView;

/// Embedded PTY terminal drawer session, focus, and cursor blink state.
pub(super) struct TerminalDrawerState {
    pub(super) visible: bool,
    pub(super) session: Option<TerminalSession>,
    pub(super) error: Option<String>,
    pub(super) focus: FocusHandle,
    pub(super) cursor_visible: bool,
    pub(super) cursor_last_toggle: Instant,
}

fn compute_terminal_cols(
    viewport_w: f32,
    sidebar_visible: bool,
    sidebar_width: f32,
    char_w: f32,
) -> u16 {
    let sidebar_deduction = if sidebar_visible {
        sidebar_width + SHELL_GUTTER
    } else {
        0.0
    };
    let avail_w = (viewport_w - (SHELL_GUTTER * 2.0) - sidebar_deduction - 20.0).max(160.0);
    ((avail_w / char_w).floor() as i32 - 2).clamp(20, 300) as u16
}

impl WorkspaceView {
    pub(super) fn resize_terminal_if_open(&mut self, window: &Window) {
        if self.terminal.visible {
            let (cols, rows) = self.compute_terminal_grid(window);
            if let Some(session) = &mut self.terminal.session {
                session.resize(cols, rows);
            }
        }
    }

    pub(super) fn on_toggle_terminal(
        &mut self,
        _: &ToggleTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_terminal(window, cx);
    }

    pub(super) fn compute_terminal_grid(&self, window: &Window) -> (u16, u16) {
        let viewport_w: f32 = window.viewport_size().width.into();
        let font_px = f32::from(self.effective_font_size().saturating_sub(1).max(11));
        let font = gpui_kit::Font {
            family: SharedString::from(self.settings.font_family.clone()),
            ..Default::default()
        };
        let font_id = window.text_system().resolve_font(&font);
        let measured: f32 = window
            .text_system()
            .layout_width(font_id, px(font_px), '0')
            .into();
        let char_w = if measured > 1.0 {
            measured
        } else {
            font_px * 0.65
        };
        let cols = compute_terminal_cols(
            viewport_w,
            self.shell.sidebar_visible,
            self.shell.sidebar_width,
            char_w,
        );
        (cols, 13)
    }

    pub(super) fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal.visible = !self.terminal.visible;
        if self.terminal.visible {
            if self.terminal.session.is_none() {
                let (cols, rows) = self.compute_terminal_grid(window);
                let mut config = TerminalConfig::new(self.repo_root.clone());
                config.cols = cols;
                config.rows = rows;
                match TerminalSession::spawn(config) {
                    Ok(session) => {
                        self.terminal.session = Some(session);
                        self.terminal.error = None;
                    }
                    Err(err) => {
                        self.terminal.error = Some(err.to_string());
                    }
                }
            }
            self.terminal.cursor_visible = true;
            self.terminal.cursor_last_toggle = Instant::now();
            self.terminal.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn restart_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal.session = None;
        let (cols, rows) = self.compute_terminal_grid(window);
        let mut config = TerminalConfig::new(self.repo_root.clone());
        config.cols = cols;
        config.rows = rows;
        match TerminalSession::spawn(config) {
            Ok(session) => {
                self.terminal.session = Some(session);
                self.terminal.error = None;
            }
            Err(err) => {
                self.terminal.error = Some(err.to_string());
            }
        }
        self.terminal.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn render_terminal_drawer(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let shell_label = self
            .terminal
            .session
            .as_ref()
            .map_or("shell", TerminalSession::shell_name)
            .to_owned();
        let exited = self
            .terminal
            .session
            .as_ref()
            .is_some_and(TerminalSession::is_exited);

        let header = div()
            .h(px(32.))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(color(p.text_secondary))
                    .child(
                        Icon::new(IconName::SquareTerminal)
                            .size(px(13.))
                            .text_color(color(p.accent_brand)),
                    )
                    .child(format!(
                        "{} · {shell_label}",
                        crate::i18n::strings(self.settings.locale).terminal.title
                    ))
                    .when(exited, |el| {
                        el.child(div().text_color(color(p.status_danger)).child("(exited)"))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        chrome::button("terminal-restart-btn", p, ButtonTone::Secondary)
                            .py(px(2.))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.restart_terminal(window, cx);
                            }))
                            .child(crate::i18n::strings(self.settings.locale).terminal.restart),
                    )
                    .child(
                        chrome::button("terminal-close-btn", p, ButtonTone::Ghost)
                            .px_1p5()
                            .py(px(2.))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_terminal(window, cx);
                            }))
                            .child("×"),
                    ),
            );

        let body = if let Some(err) = &self.terminal.error {
            div()
                .flex_1()
                .p_3()
                .text_xs()
                .text_color(color(p.status_danger))
                .child(format!("Failed to start terminal: {err}"))
                .into_any_element()
        } else if let Some(session) = &self.terminal.session {
            let snap = session.snapshot();
            let mut rows_col = div()
                .id("terminal-output-scroll")
                .test_support()
                .aria_label(SharedString::from(snapshot_to_clipboard_text(&snap)))
                .flex_1()
                .w_full()
                .p_2()
                .overflow_y_scroll()
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(
                    self.effective_font_size().saturating_sub(1).max(11),
                )));

            for line in &snap.lines {
                let mut row_div = div()
                    .w_full()
                    .min_h(px(16.))
                    .flex()
                    .flex_row()
                    .items_center();

                if line.spans.is_empty() {
                    row_div = row_div.child(div().child(" "));
                } else {
                    for span in &line.spans {
                        let (fg_hex, bg_hex) =
                            resolve_terminal_colors(span, &p, self.terminal.cursor_visible);
                        row_div = row_div.child(
                            div()
                                .text_color(color(fg_hex))
                                .when_some(bg_hex, |el, bg| el.bg(color(bg)))
                                .when(span.bold, |el| {
                                    el.font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                })
                                .child(span.text.clone()),
                        );
                    }
                }
                rows_col = rows_col.child(row_div);
            }

            rows_col.into_any_element()
        } else {
            div()
                .flex_1()
                .p_3()
                .text_xs()
                .text_color(color(p.text_muted))
                .child("Starting shell...")
                .into_any_element()
        };

        chrome::island(p, p.bg_canvas)
            .id("terminal-drawer")
            .test_support()
            .h(px(240.))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .key_context("Terminal")
            .track_focus(&self.terminal.focus)
            .on_action(
                cx.listener(|view, _: &gpui_kit::component::input::Copy, _window, cx| {
                    if let Some(session) = &view.terminal.session {
                        let text = snapshot_to_clipboard_text(&session.snapshot());
                        if !text.is_empty() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            view.shell.status_message =
                                Some(String::from("Copied terminal output"));
                            cx.notify();
                        }
                    }
                }),
            )
            .on_action(
                cx.listener(|view, _: &gpui_kit::component::input::Paste, _window, cx| {
                    if let Some(item) = cx.read_from_clipboard()
                        && let Some(text) = item.text()
                        && let Some(session) = &view.terminal.session
                    {
                        session.paste_str(&text);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_click(cx.listener(|view, _, window, cx| {
                view.terminal.cursor_visible = true;
                view.terminal.cursor_last_toggle = Instant::now();
                view.terminal.focus.focus(window, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _window, cx| {
                view.terminal.cursor_visible = true;
                view.terminal.cursor_last_toggle = Instant::now();
                if let Some(bytes) = keystroke_to_pty_bytes(&event.keystroke)
                    && let Some(session) = &view.terminal.session
                {
                    session.write_bytes(&bytes);
                    cx.stop_propagation();
                }
            }))
            .child(header)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::compute_terminal_cols;

    #[test]
    fn terminal_cols_accounts_for_island_gutters_and_dynamic_sidebar_width() {
        let wide_no_sidebar = compute_terminal_cols(1280.0, false, 280.0, 8.4);
        let with_default_sidebar = compute_terminal_cols(1280.0, true, 280.0, 8.4);
        let with_wider_sidebar = compute_terminal_cols(1280.0, true, 420.0, 8.4);
        assert!(wide_no_sidebar > with_default_sidebar);
        assert!(with_default_sidebar > with_wider_sidebar);
        assert!(compute_terminal_cols(300.0, true, 420.0, 8.4) >= 20);
    }
}
