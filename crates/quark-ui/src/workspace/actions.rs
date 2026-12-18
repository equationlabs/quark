//! Global workspace keyboard/menu actions, zoom controls, and state persistence.

use std::fs;
use std::path::Path;

use gpui_kit::{ClipboardItem, Context, Window};
use quark_core::WorkspaceState;

use crate::diff_view::format_diff_patch;
use crate::{CloseWindow, OpenSettings, SidebarView, ToggleSidebar, ZoomIn, ZoomOut, ZoomReset};

use super::WorkspaceView;

/// Clamps the effective font size after applying zoom offset.
pub(super) fn clamp_zoomed_font_size(base: u16, offset: i16) -> u16 {
    (i32::from(base) + i32::from(offset)).clamp(9, 28) as u16
}

impl WorkspaceView {
    pub(super) fn persist_state(&mut self) {
        let Some(state_dir) = &self.state_dir else {
            return;
        };
        let open_files = self
            .editor
            .tabs
            .iter()
            .filter_map(|t| t.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf)
            .collect();
        let active_file = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .and_then(|t| t.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);

        let state = WorkspaceState {
            open_files,
            active_file,
            sidebar_visible: self.shell.sidebar_visible,
            modified_only_filter: self.shell.modified_only,
        };
        if let Err(err) = state.save(state_dir) {
            self.shell.status_message = Some(format!("Failed to save workspace state: {err}"));
        }
    }

    pub(super) fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shell.sidebar_visible = !self.shell.sidebar_visible;
        self.persist_state();
        cx.notify();
    }

    pub(super) fn on_open_settings(
        &mut self,
        _: &OpenSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.settings_path.exists() {
            if let Some(parent) = self.settings_path.parent()
                && let Err(err) = fs::create_dir_all(parent)
            {
                self.shell.status_message =
                    Some(format!("Failed to create settings directory: {err}"));
                cx.notify();
                return;
            }
            match serde_json::to_string_pretty(&self.settings) {
                Ok(json) => {
                    if let Err(err) = fs::write(&self.settings_path, json) {
                        self.shell.status_message =
                            Some(format!("Failed to create settings.json: {err}"));
                        cx.notify();
                        return;
                    }
                }
                Err(err) => {
                    self.shell.status_message =
                        Some(format!("Failed to serialize settings.json: {err}"));
                    cx.notify();
                    return;
                }
            }
        }
        let path = self.settings_path.clone();
        self.open_file_path(&path, window, cx);
    }

    pub(super) fn on_close_window(
        &mut self,
        _: &CloseWindow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::schedule_welcome_if_no_windows(window.window_handle(), cx);
        window.remove_window();
    }

    pub(super) fn on_zoom_in(&mut self, _: &ZoomIn, window: &mut Window, cx: &mut Context<Self>) {
        if self.effective_font_size() < 28 {
            self.editor.zoom_offset += 1;
            self.resize_terminal_if_open(window);
            cx.notify();
        }
    }

    pub(super) fn on_zoom_out(&mut self, _: &ZoomOut, window: &mut Window, cx: &mut Context<Self>) {
        if self.effective_font_size() > 9 {
            self.editor.zoom_offset -= 1;
            self.resize_terminal_if_open(window);
            cx.notify();
        }
    }

    pub(super) fn on_zoom_reset(
        &mut self,
        _: &ZoomReset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.zoom_offset != 0 {
            self.editor.zoom_offset = 0;
            self.resize_terminal_if_open(window);
            cx.notify();
        }
    }

    pub(super) fn on_search_fallback(
        &mut self,
        _: &gpui_kit::component::input::Search,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell.active_view == SidebarView::Changes
            && self.changes.selected_diff_path.is_some()
        {
            self.changes.diff_find_open = true;
            let query = self.changes.diff_find_input.read(cx).value().to_string();
            self.refresh_diff_find_matches(&query);
            self.changes
                .diff_find_input
                .update(cx, |state, cx| state.focus(window, cx));
            cx.notify();
        }
    }

    pub(super) fn on_copy_fallback(
        &mut self,
        _: &gpui_kit::component::input::Copy,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shell.active_view == SidebarView::Changes
            && let Some(diff) = self.active_diff()
        {
            let patch = format_diff_patch(diff);
            cx.write_to_clipboard(ClipboardItem::new_string(patch));
            self.shell.status_message = Some(format!("Copied diff for {}", diff.path.display()));
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::clamp_zoomed_font_size;

    #[test]
    fn zoom_font_size_clamps_within_bounds() {
        assert_eq!(clamp_zoomed_font_size(14, 0), 14);
        assert_eq!(clamp_zoomed_font_size(14, 3), 17);
        assert_eq!(clamp_zoomed_font_size(14, -3), 11);
        assert_eq!(clamp_zoomed_font_size(14, 50), 28);
        assert_eq!(clamp_zoomed_font_size(14, -50), 9);
    }
}
