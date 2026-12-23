//! Editor workspace state, open tabs lifecycle, rich previews, and Tree-sitter editor area.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use gpui_kit::component::input::{Editor, EditorState, Position};
use gpui_kit::component::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext as _, ClickEvent, Context, Entity, HighlightStyle, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    StyleRefinement, Styled, TestSupportExt as _, Window, div, img, point, px, rems,
};
use quark_github::PrReviewThread;

use crate::chrome::{self, ButtonTone, CONTROL_RADIUS};
use crate::i18n;
use crate::language::{
    FileContent, IndentationInfo, PreviewKind, detect_indentation, detect_language,
    detect_preview_kind, read_file_for_editor,
};
use crate::markdown::{
    MarkdownLinkRejection, MarkdownLinkTarget, find_markdown_anchor_source_range,
    normalize_markdown_for_preview, resolve_markdown_image_source, resolve_markdown_link_target,
};
use crate::theme::{QuarkPalette, color, hsla_color, rgba_color};
use crate::{CloseActiveTab, MoveTabLeft, MoveTabRight, SaveActiveFile, SidebarView};

use super::WorkspaceView;
use super::actions::clamp_zoomed_font_size;
use super::lsp::NavigationLocation;

const MAX_NAV_BACK_STACK_LEN: usize = 50;

/// An open file tab in the editor.
#[derive(Debug, Clone)]
pub(super) struct OpenTab {
    /// Absolute path on disk within the repository.
    pub(super) abs_path: PathBuf,
    /// Display title in the tab bar.
    pub(super) title: String,
    /// Whether the buffer has unsaved edits.
    pub(super) dirty: bool,
    /// Non-editable notice when the file is binary, too large, or unreadable.
    pub(super) notice: Option<String>,
    /// Rich preview kind when the file is Markdown, SVG, or a raster image.
    pub(super) preview_kind: Option<PreviewKind>,
    /// Whether the tab is currently showing its rich preview instead of raw source.
    pub(super) preview_mode: bool,
    /// Detected indentation style for the file.
    pub(super) indentation: IndentationInfo,
    /// Byte size when displaying a raster image preview.
    pub(super) image_size_bytes: Option<u64>,
}

/// Open editor tabs, Tree-sitter buffer entity, zoom offset, and inline PR card overlays.
pub(super) struct EditorWorkspaceState {
    pub(super) tabs: Vec<OpenTab>,
    pub(super) active_tab: Option<usize>,
    pub(super) editor_state: Entity<EditorState>,
    pub(super) markdown_preview_state: Entity<TextViewState>,
    pub(super) markdown_preview_scroll: ScrollHandle,
    pub(super) pending_markdown_anchor: Option<String>,
    pub(super) zoom_offset: i16,
    pub(super) pr_threads_visible: bool,
    pub(super) inline_pr_cards_enabled: bool,
    pub(super) last_inline_spacer_map: BTreeMap<usize, usize>,
}

/// Formats a byte count into a human-readable size string (`B`, `KiB`, `MiB`).
pub(super) fn format_byte_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

/// Computes the next active tab index after removing `closed_idx` when `remaining_len` tabs remain.
pub(super) fn next_active_tab_after_close(
    remaining_len: usize,
    closed_idx: usize,
) -> Option<usize> {
    if remaining_len == 0 {
        None
    } else {
        Some(closed_idx.min(remaining_len - 1))
    }
}

/// Payload carried while dragging an open editor tab to reorder it.
#[derive(Clone, Debug)]
struct DraggedEditorTab {
    from_idx: usize,
    title: String,
    dirty: bool,
}

struct TabDragGhostView {
    title: String,
    dirty: bool,
    palette: QuarkPalette,
}

impl Render for TabDragGhostView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        div()
            .px_2p5()
            .py_1()
            .rounded(px(CONTROL_RADIUS))
            .bg(color(p.bg_elevated))
            .border_1()
            .border_color(rgba_color(p.accent_border))
            .shadow_md()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(color(p.text_primary))
            .when(self.dirty, |el| {
                el.child(
                    div()
                        .w(px(6.))
                        .h(px(6.))
                        .rounded_full()
                        .bg(color(p.status_warning)),
                )
            })
            .child(self.title.clone())
    }
}

/// Moves the tab at `from_idx` to `to_idx` and returns the remapped `(active_tab, changed)`.
pub(super) fn reorder_tabs<T>(
    tabs: &mut Vec<T>,
    active_tab: Option<usize>,
    from_idx: usize,
    to_idx: usize,
) -> (Option<usize>, bool) {
    if from_idx >= tabs.len() || to_idx >= tabs.len() || from_idx == to_idx {
        return (active_tab, false);
    }
    let moved = tabs.remove(from_idx);
    tabs.insert(to_idx, moved);
    let next_active = active_tab.map(|active| {
        if active == from_idx {
            to_idx
        } else if from_idx < to_idx && active > from_idx && active <= to_idx {
            active - 1
        } else if to_idx < from_idx && active >= to_idx && active < from_idx {
            active + 1
        } else {
            active
        }
    });
    (next_active, true)
}

/// Returns whether a click event should activate a link inside a Markdown preview.
pub(super) fn should_activate_markdown_link(event: &ClickEvent) -> bool {
    match event {
        ClickEvent::Mouse(click) => {
            matches!(click.up.button, MouseButton::Left | MouseButton::Middle)
        }
        ClickEvent::Keyboard(_) => true,
        ClickEvent::Touch(click) => !click.long_press,
    }
}

impl WorkspaceView {
    pub(super) fn reload_active_tab_from_disk(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.editor.active_tab else {
            return;
        };
        match read_file_for_editor(path) {
            FileContent::Text(text) => {
                if let Some(tab) = self.editor.tabs.get_mut(idx) {
                    tab.notice = None;
                }
                let lang = detect_language(path).map(|l| l.id);
                let text_for_lsp = text.clone();
                self.editor.editor_state.update(cx, |editor, cx| {
                    if let Some(lang_id) = lang {
                        editor.set_highlighter(lang_id, cx);
                    }
                    editor.set_value(text, window, cx);
                });
                if let Some(lang_id) = lang {
                    self.lsp_did_open(path, lang_id, &text_for_lsp, window, cx);
                }
                self.shell.status_message = Some("Reloaded from disk".to_owned());
            }
            FileContent::Image { size_bytes } => {
                if let Some(tab) = self.editor.tabs.get_mut(idx) {
                    tab.notice = None;
                    tab.preview_mode = true;
                    tab.image_size_bytes = Some(size_bytes);
                }
                self.shell.status_message = Some("Reloaded from disk".to_owned());
            }
            FileContent::Binary => {
                if let Some(tab) = self.editor.tabs.get_mut(idx) {
                    tab.notice = Some("Binary file — preview not supported.".to_owned());
                }
            }
            FileContent::TooLarge { size_bytes } => {
                if let Some(tab) = self.editor.tabs.get_mut(idx) {
                    tab.notice = Some(format!(
                        "File too large ({:.1} MiB) — limit is 5.0 MiB.",
                        size_bytes as f64 / (1024.0 * 1024.0)
                    ));
                }
            }
            FileContent::ReadError(err) => {
                if let Some(tab) = self.editor.tabs.get_mut(idx) {
                    tab.notice = Some(format!("Unable to read file: {err}"));
                }
            }
        }
    }

    /// Verifies that `candidate` resolves inside `self.repo_root`,
    /// blocking path traversal (`..`) and symlinks escaping the repository.
    pub(super) fn resolve_allowed_editor_path(&self, candidate: &Path) -> Option<PathBuf> {
        quark_core::resolve_safe_repo_path(&self.repo_root, candidate)
    }

    pub(super) fn open_file_path(
        &mut self,
        abs_path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(safe_path) = self.resolve_allowed_editor_path(abs_path) else {
            self.shell.status_message =
                Some("Blocked opening path outside repository root".to_owned());
            cx.notify();
            return;
        };
        let abs_path = safe_path.as_path();

        if let Some(existing) = self.editor.tabs.iter().position(|t| t.abs_path == abs_path) {
            self.select_tab(existing, window, cx);
            return;
        }

        let title = abs_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("untitled")
            .to_owned();

        let preview_kind = detect_preview_kind(abs_path);
        let preview_mode = matches!(preview_kind, Some(PreviewKind::RasterImage));

        self.editor.tabs.push(OpenTab {
            abs_path: abs_path.to_path_buf(),
            title,
            dirty: false,
            notice: None,
            preview_kind,
            preview_mode,
            indentation: IndentationInfo {
                use_tabs: self.settings.editor.use_tabs,
                width: self.settings.editor.tab_size,
            },
            image_size_bytes: None,
        });
        let idx = self.editor.tabs.len() - 1;
        self.select_tab(idx, window, cx);
        self.persist_state();
    }

    pub(super) fn select_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.editor.tabs.len() {
            return;
        }
        let changed_tab = self.editor.active_tab != Some(idx);
        self.editor.active_tab = Some(idx);
        if changed_tab {
            self.editor
                .markdown_preview_scroll
                .set_offset(point(px(0.), px(0.)));
            self.editor.pending_markdown_anchor = None;
        }
        let path = self.editor.tabs[idx].abs_path.clone();
        match read_file_for_editor(&path) {
            FileContent::Text(text) => {
                self.editor.tabs[idx].notice = None;
                self.editor.tabs[idx].image_size_bytes = None;
                self.editor.tabs[idx].indentation = detect_indentation(
                    &text,
                    self.settings.editor.use_tabs,
                    self.settings.editor.tab_size,
                );
                let lang = detect_language(&path).map_or("plain", |l| l.id);
                let text_for_lsp = text.clone();
                self.editor.editor_state.update(cx, |editor, cx| {
                    editor.set_highlighter(lang, cx);
                    editor.set_value(text, window, cx);
                });
                self.lsp_did_open(&path, lang, &text_for_lsp, window, cx);
            }
            FileContent::Image { size_bytes } => {
                self.editor.tabs[idx].notice = None;
                self.editor.tabs[idx].preview_mode = true;
                self.editor.tabs[idx].image_size_bytes = Some(size_bytes);
            }
            FileContent::Binary => {
                self.editor.tabs[idx].image_size_bytes = None;
                self.editor.tabs[idx].notice =
                    Some("Binary file — preview not supported.".to_owned());
            }
            FileContent::TooLarge { size_bytes } => {
                self.editor.tabs[idx].image_size_bytes = None;
                self.editor.tabs[idx].notice = Some(format!(
                    "File too large ({:.1} MiB) — limit is 5.0 MiB.",
                    size_bytes as f64 / (1024.0 * 1024.0)
                ));
            }
            FileContent::ReadError(err) => {
                self.editor.tabs[idx].image_size_bytes = None;
                self.editor.tabs[idx].notice = Some(format!("Unable to read file: {err}"));
            }
        }
        self.sync_editor_pr_spacers(cx);
        self.persist_state();
        cx.notify();
    }

    pub(super) fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.editor.tabs.len() {
            return;
        }
        let closed_path = self.editor.tabs.remove(idx).abs_path;
        self.lsp_did_close(&closed_path, cx);
        match next_active_tab_after_close(self.editor.tabs.len(), idx) {
            None => {
                self.editor.active_tab = None;
                self.editor.editor_state.update(cx, |editor, cx| {
                    editor.set_value("", window, cx);
                });
                self.lsp_clear_active(cx);
                self.sync_editor_pr_spacers(cx);
            }
            Some(next) => {
                self.select_tab(next, window, cx);
            }
        }
        self.persist_state();
        cx.notify();
    }

    pub(super) fn on_save_active_file(
        &mut self,
        _: &SaveActiveFile,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.editor.active_tab else {
            return;
        };
        let Some(tab) = self.editor.tabs.get_mut(idx) else {
            return;
        };
        if tab.notice.is_some() {
            return;
        }
        let saved_path = tab.abs_path.clone();
        let saved_title = tab.title.clone();
        let Some(safe_path) = self.resolve_allowed_editor_path(&saved_path) else {
            self.shell.status_message =
                Some("Save blocked: path resolves outside repository root".to_owned());
            cx.notify();
            return;
        };
        let content = self.editor.editor_state.read(cx).value().to_string();
        match fs::write(&safe_path, &content) {
            Ok(()) => {
                if let Some(tab) = self.editor.tabs.get_mut(idx) {
                    tab.dirty = false;
                }
                self.lsp_did_save(&safe_path, &content, cx);
                self.shell.status_message = Some(format!("Saved {saved_title}"));
            }
            Err(err) => {
                self.shell.status_message = Some(format!("Save failed: {err}"));
            }
        }
        cx.notify();
    }

    pub(super) fn effective_font_size(&self) -> u16 {
        clamp_zoomed_font_size(self.settings.font_size, self.editor.zoom_offset)
    }

    pub(super) fn on_close_active_tab(
        &mut self,
        _: &CloseActiveTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(idx) = self.editor.active_tab {
            self.close_tab(idx, window, cx);
        } else {
            crate::schedule_welcome_if_no_windows(window.window_handle(), cx);
            window.remove_window();
        }
    }

    pub(super) fn open_file_at_line(
        &mut self,
        rel_path: &Path,
        line: u32,
        col: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(safe_abs) = quark_core::resolve_safe_repo_path(&self.repo_root, rel_path) else {
            self.shell.status_message =
                Some("Blocked opening path outside repository root".to_owned());
            cx.notify();
            return;
        };
        self.shell.active_view = SidebarView::Files;
        self.open_file_path(&safe_abs, window, cx);
        let target = Position::new(line.saturating_sub(1), col.saturating_sub(1));
        self.editor.editor_state.update(cx, |state, cx| {
            state.set_cursor_position(target, window, cx);
        });
    }

    pub(super) fn move_tab(&mut self, from_idx: usize, to_idx: usize, cx: &mut Context<Self>) {
        let (next_active, changed) = reorder_tabs(
            &mut self.editor.tabs,
            self.editor.active_tab,
            from_idx,
            to_idx,
        );
        if !changed {
            return;
        }
        self.editor.active_tab = next_active;
        self.persist_state();
        cx.notify();
    }

    pub(super) fn on_move_tab_left(
        &mut self,
        _: &MoveTabLeft,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(idx) = self.editor.active_tab
            && idx > 0
        {
            self.move_tab(idx, idx - 1, cx);
        }
    }

    pub(super) fn on_move_tab_right(
        &mut self,
        _: &MoveTabRight,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(idx) = self.editor.active_tab
            && idx + 1 < self.editor.tabs.len()
        {
            self.move_tab(idx, idx + 1, cx);
        }
    }

    fn scroll_to_markdown_anchor(&mut self, anchor: &str, cx: &mut Context<Self>) {
        self.editor.pending_markdown_anchor = Some(anchor.to_owned());
        self.try_apply_pending_markdown_anchor(cx);
    }

    pub(super) fn try_apply_pending_markdown_anchor(&mut self, cx: &mut Context<Self>) {
        let Some(anchor) = self.editor.pending_markdown_anchor.clone() else {
            return;
        };
        let is_md_preview = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .is_some_and(|tab| {
                tab.preview_mode && matches!(tab.preview_kind, Some(PreviewKind::Markdown))
            });
        if !is_md_preview {
            self.editor.pending_markdown_anchor = None;
            return;
        }

        let md_text = self.editor.editor_state.read(cx).value().to_string();
        let is_dark = matches!(self.settings.theme, quark_core::ThemeMode::QuarkDark);
        let normalized_md = normalize_markdown_for_preview(&md_text, is_dark);
        self.editor
            .markdown_preview_state
            .update(cx, |state, cx| state.set_text(&normalized_md, cx));

        let Some(source_range) = find_markdown_anchor_source_range(&normalized_md, &anchor) else {
            self.editor.pending_markdown_anchor = None;
            let label = i18n::strings(self.settings.locale)
                .shell
                .md_anchor_not_found;
            self.shell.status_message = Some(format!("{label}: #{anchor}"));
            cx.notify();
            return;
        };

        let revealed = self.editor.markdown_preview_state.update(cx, |state, cx| {
            let rendered_range = state.rendered_text().range_for_source(source_range)?;
            state
                .reveal_range(rendered_range.start..rendered_range.start, cx)
                .ok()
        });
        if revealed.is_some() {
            self.editor.pending_markdown_anchor = None;
            cx.notify();
        }
    }

    pub(super) fn open_markdown_link(
        &mut self,
        base_dir: &Path,
        uri: &str,
        prefer_preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = resolve_markdown_link_target(base_dir, &self.repo_root, uri);
        if self.is_remote() {
            match target {
                MarkdownLinkTarget::External(url) => cx.open_url(&url),
                MarkdownLinkTarget::Anchor(_) => {}
                MarkdownLinkTarget::Rejected(MarkdownLinkRejection::UnsupportedScheme) => {
                    self.shell.status_message = Some(
                        i18n::strings(self.settings.locale)
                            .shell
                            .md_link_unsupported_scheme
                            .to_owned(),
                    );
                    cx.notify();
                }
                _ => {
                    self.shell.status_message = Some(
                        i18n::strings(self.settings.locale)
                            .shell
                            .md_link_outside_repo
                            .to_owned(),
                    );
                    cx.notify();
                }
            }
            return;
        }

        match target {
            MarkdownLinkTarget::External(url) => {
                cx.open_url(&url);
            }
            MarkdownLinkTarget::Anchor(anchor) => {
                self.scroll_to_markdown_anchor(&anchor, cx);
            }
            MarkdownLinkTarget::LocalFile { path, line, anchor } => {
                let current_path = self
                    .editor
                    .active_tab
                    .and_then(|idx| self.editor.tabs.get(idx))
                    .map(|tab| tab.abs_path.clone());
                if let Some(current_path) = &current_path {
                    let cursor = self.editor.editor_state.read(cx).cursor_position();
                    self.lsp.back_stack.push(NavigationLocation {
                        path: current_path.clone(),
                        line: cursor.line,
                        character: cursor.character,
                    });
                    if self.lsp.back_stack.len() > MAX_NAV_BACK_STACK_LEN {
                        self.lsp.back_stack.remove(0);
                    }
                }
                self.shell.active_view = SidebarView::Files;
                self.open_file_path(&path, window, cx);
                if current_path.as_deref() != Some(path.as_path()) {
                    self.editor
                        .markdown_preview_scroll
                        .set_offset(point(px(0.), px(0.)));
                }
                if let Some(line_num) = line {
                    if let Some(idx) = self.editor.active_tab
                        && let Some(tab) = self.editor.tabs.get_mut(idx)
                    {
                        tab.preview_mode = false;
                    }
                    let pos = Position::new(line_num.saturating_sub(1), 0);
                    self.editor.editor_state.update(cx, |state, cx| {
                        state.set_cursor_position(pos, window, cx);
                    });
                    self.sync_editor_pr_spacers(cx);
                } else {
                    if prefer_preview
                        && let Some(idx) = self.editor.active_tab
                        && let Some(tab) = self.editor.tabs.get_mut(idx)
                        && matches!(
                            tab.preview_kind,
                            Some(PreviewKind::Markdown | PreviewKind::Svg)
                        )
                    {
                        tab.preview_mode = true;
                        self.sync_editor_pr_spacers(cx);
                    }
                    if let Some(anchor_id) = anchor {
                        self.scroll_to_markdown_anchor(&anchor_id, cx);
                    }
                }
                cx.notify();
            }
            MarkdownLinkTarget::LocalDirectory(dir) => {
                if let Ok(rel) = dir.strip_prefix(&self.repo_root) {
                    let rel_buf = rel.to_path_buf();
                    let mut cursor = rel_buf.as_path();
                    while !cursor.as_os_str().is_empty() {
                        self.shell.expanded_dirs.insert(cursor.to_path_buf());
                        match cursor.parent() {
                            Some(parent) => cursor = parent,
                            None => break,
                        }
                    }
                    self.file_ops.selected_entry = Some((rel_buf, true));
                    self.shell.active_view = SidebarView::Files;
                    self.shell.sidebar_visible = true;
                    cx.notify();
                }
            }
            MarkdownLinkTarget::Rejected(reason) => {
                let t = &i18n::strings(self.settings.locale).shell;
                self.shell.status_message = Some(match reason {
                    MarkdownLinkRejection::OutsideRepo => t.md_link_outside_repo.to_owned(),
                    MarkdownLinkRejection::NotFound => format!("{}: {uri}", t.md_link_not_found),
                    MarkdownLinkRejection::UnsupportedScheme => {
                        t.md_link_unsupported_scheme.to_owned()
                    }
                });
                cx.notify();
            }
        }
    }

    fn render_tab_bar(
        &self,
        active_preview_toggle: Option<bool>,
        file_pr_threads: &[PrReviewThread],
        pr_number_for_tab: Option<u64>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;

        div()
            .h(px(36.))
            .w_full()
            .px_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .overflow_x_hidden()
            .child(
                div()
                    .id("tab-bar-strip")
                    .test_support()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_x_scroll()
                    .on_drop(
                        cx.listener(|view, dragged: &DraggedEditorTab, _window, cx| {
                            let last_idx = view.editor.tabs.len().saturating_sub(1);
                            view.move_tab(dragged.from_idx, last_idx, cx);
                        }),
                    )
                    .children(self.editor.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = self.editor.active_tab == Some(idx);
                        let is_dirty = tab.dirty;
                        let title = tab.title.clone();
                        let drag_payload = DraggedEditorTab {
                            from_idx: idx,
                            title: title.clone(),
                            dirty: is_dirty,
                        };

                        div()
                            .id(("tab", idx))
                            .test_support()
                            .aria_label(SharedString::from(title.clone()))
                            .flex_shrink_0()
                            .h(px(26.))
                            .px_2p5()
                            .rounded(px(CONTROL_RADIUS))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .cursor_pointer()
                            .bg(if is_active {
                                color(p.bg_canvas)
                            } else {
                                rgba_color(0x0000_0000)
                            })
                            .border_1()
                            .border_color(if is_active {
                                color(p.border_subtle)
                            } else {
                                rgba_color(0x0000_0000)
                            })
                            .hover(move |s| {
                                if is_active {
                                    s
                                } else {
                                    s.bg(color(p.bg_hover)).text_color(color(p.text_primary))
                                }
                            })
                            .text_xs()
                            .font_weight(if is_active {
                                gpui_kit::FontWeight::MEDIUM
                            } else {
                                gpui_kit::FontWeight::NORMAL
                            })
                            .text_color(if is_active {
                                color(p.text_primary)
                            } else {
                                color(p.text_muted)
                            })
                            .on_drag(drag_payload, move |dragged, _offset, _window, cx| {
                                let ghost = TabDragGhostView {
                                    title: dragged.title.clone(),
                                    dirty: dragged.dirty,
                                    palette: p,
                                };
                                cx.new(move |_| ghost)
                            })
                            .drag_over::<DraggedEditorTab>(move |style, dragged, _, _| {
                                if dragged.from_idx == idx {
                                    return style;
                                }
                                if dragged.from_idx < idx {
                                    style.border_r_2().border_color(color(p.accent_brand))
                                } else {
                                    style.border_l_2().border_color(color(p.accent_brand))
                                }
                            })
                            .on_drop(cx.listener(
                                move |view, dragged: &DraggedEditorTab, _window, cx| {
                                    cx.stop_propagation();
                                    view.move_tab(dragged.from_idx, idx, cx);
                                },
                            ))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.select_tab(idx, window, cx);
                            }))
                            .when(is_active || is_dirty, |el| {
                                el.child(div().w(px(6.)).h(px(6.)).rounded_full().bg(if is_dirty {
                                    color(p.status_warning)
                                } else {
                                    color(p.accent_brand)
                                }))
                            })
                            .child(title)
                            .child(
                                div()
                                    .id(("tab-close", idx))
                                    .test_support()
                                    .w(px(16.))
                                    .h(px(16.))
                                    .rounded(px(4.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(color(p.text_muted))
                                    .hover(move |s| {
                                        s.bg(color(p.bg_hover)).text_color(color(p.text_primary))
                                    })
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        cx.stop_propagation();
                                        view.close_tab(idx, window, cx);
                                    }))
                                    .child("×"),
                            )
                    })),
            )
            .when_some(active_preview_toggle, |el, is_preview| {
                el.child(
                    chrome::button(
                        "editor-toggle-preview",
                        p,
                        if is_preview {
                            ButtonTone::Tinted
                        } else {
                            ButtonTone::Secondary
                        },
                    )
                    .flex_shrink_0()
                    .on_click(cx.listener(|view, _, _, cx| {
                        if let Some(idx) = view.editor.active_tab
                            && let Some(tab) = view.editor.tabs.get_mut(idx)
                        {
                            tab.preview_mode = !tab.preview_mode;
                            view.sync_editor_pr_spacers(cx);
                            cx.notify();
                        }
                    }))
                    .child(if is_preview { "Source" } else { "Preview" }),
                )
            })
            .when(!file_pr_threads.is_empty(), |el| {
                let pr_num = pr_number_for_tab.unwrap_or(0);
                let count = file_pr_threads.len();
                let inline_on = self.editor.inline_pr_cards_enabled;
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            chrome::button(
                                "editor-toggle-inline-pr-cards",
                                p,
                                if inline_on {
                                    ButtonTone::Tinted
                                } else {
                                    ButtonTone::Secondary
                                },
                            )
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.editor.inline_pr_cards_enabled =
                                    !view.editor.inline_pr_cards_enabled;
                                view.sync_editor_pr_spacers(cx);
                                cx.notify();
                            }))
                            .child("Inline"),
                        )
                        .child(
                            chrome::button(
                                "editor-toggle-pr-threads",
                                p,
                                if self.editor.pr_threads_visible {
                                    ButtonTone::Tinted
                                } else {
                                    ButtonTone::Secondary
                                },
                            )
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.editor.pr_threads_visible = !view.editor.pr_threads_visible;
                                cx.notify();
                            }))
                            .child(format!(
                                "{} {}{pr_num} · {count} threads",
                                match self.active_forge() {
                                    quark_forge::ForgeKind::GitHub => "PR",
                                    quark_forge::ForgeKind::GitLab => "MR",
                                },
                                self.active_forge().request_prefix(),
                            )),
                        ),
                )
            })
    }

    pub(super) fn render_editor_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let active_tab_ref = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx));
        let active_notice = active_tab_ref.and_then(|t| t.notice.clone());
        let active_preview_toggle = active_tab_ref.and_then(|t| match t.preview_kind {
            Some(PreviewKind::Markdown | PreviewKind::Svg) => Some(t.preview_mode),
            _ => None,
        });

        let active_rel_path = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .and_then(|t| t.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);

        let file_pr_threads: Vec<PrReviewThread> =
            match (&self.pull_requests.selected, &active_rel_path) {
                (Some(detail), Some(rel)) => detail
                    .threads
                    .iter()
                    .filter(|t| &t.path == rel)
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
        let pr_number_for_tab = self
            .pull_requests
            .selected
            .as_ref()
            .map(|d| d.summary.number);

        let tab_bar = self.render_tab_bar(
            active_preview_toggle,
            &file_pr_threads,
            pr_number_for_tab,
            cx,
        );

        let body = if self.editor.active_tab.is_none() {
            self.render_empty_canvas(None)
        } else if let Some(notice) = active_notice {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color(p.text_muted))
                .child(notice)
                .into_any_element()
        } else if let Some(tab) = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            && tab.preview_mode
            && let Some(kind) = tab.preview_kind
        {
            match kind {
                PreviewKind::Markdown => {
                    let md_text = self.editor.editor_state.read(cx).value().to_string();
                    let is_dark = matches!(self.settings.theme, quark_core::ThemeMode::QuarkDark);
                    let normalized_md = normalize_markdown_for_preview(&md_text, is_dark);
                    self.editor
                        .markdown_preview_state
                        .update(cx, |state, cx| state.set_text(&normalized_md, cx));
                    let base_dir = tab
                        .abs_path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| self.repo_root.clone());
                    let link_base_dir = base_dir.clone();
                    let weak_view = cx.entity().downgrade();
                    let base_font_size = f32::from(self.effective_font_size());
                    let preview_scroll = self.editor.markdown_preview_scroll.clone();

                    let code_block = StyleRefinement::default()
                        .bg(color(p.bg_surface))
                        .border_1()
                        .border_color(color(p.border_subtle))
                        .rounded_md()
                        .p_4()
                        .text_left();

                    let mut md_style = TextViewStyle::default()
                        .paragraph_gap(rems(0.9))
                        .code_block(code_block)
                        .inline_code(HighlightStyle {
                            background_color: Some(hsla_color(p.bg_elevated)),
                            ..Default::default()
                        })
                        .heading_font_size(move |level, base| match level {
                            1 => px((base_font_size * 1.65).round()),
                            2 => px((base_font_size * 1.30).round()),
                            3 => px((base_font_size * 1.15).round()),
                            4 => px((base_font_size * 1.05).round()),
                            _ => base,
                        });
                    md_style.heading_base_font_size = px(base_font_size);
                    md_style.highlight_theme = cx.theme().highlight_theme.clone();
                    md_style.is_dark = is_dark;

                    div()
                        .id("editor-markdown-preview")
                        .test_support()
                        .flex_1()
                        .min_h_0()
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.editor.markdown_preview_scroll)
                        .bg(color(p.bg_canvas))
                        .child(
                            div()
                                .w_full()
                                .when(self.settings.markdown_preview_max_width > 0, |el| {
                                    let width = f32::from(
                                        self.settings.markdown_preview_max_width.max(480),
                                    );
                                    el.max_w(px(width))
                                })
                                .mx_auto()
                                .px(px(40.))
                                .py(px(32.))
                                .font_family(SharedString::from(self.settings.font_family.clone()))
                                .text_size(px(base_font_size))
                                .text_color(color(p.text_primary))
                                .text_left()
                                .child(
                                    div()
                                        .id("editor-markdown-preview-body")
                                        .test_support()
                                        .w_full()
                                        .child(
                                            TextView::new(&self.editor.markdown_preview_state)
                                                .selectable(true)
                                                .style(md_style)
                                                .on_reveal(move |line, window, _cx| {
                                                    let viewport = preview_scroll.bounds();
                                                    let mut offset = preview_scroll.offset();
                                                    let desired_top = viewport.top() + px(24.);
                                                    let next_y =
                                                        offset.y + (desired_top - line.top());
                                                    let min_y =
                                                        -preview_scroll.max_offset().y.abs();
                                                    offset.y = next_y.clamp(min_y, px(0.));
                                                    preview_scroll.set_offset(offset);
                                                    window.refresh();
                                                })
                                                .on_link_click(move |url, event, window, cx| {
                                                    if !should_activate_markdown_link(event) {
                                                        return;
                                                    }
                                                    let url_str = url.to_string();
                                                    let dir = link_base_dir.clone();
                                                    let weak = weak_view.clone();
                                                    window.defer(cx, move |window, cx| {
                                                        let _ = weak.update(cx, |view, cx| {
                                                            view.open_markdown_link(
                                                                &dir, &url_str, true, window, cx,
                                                            );
                                                        });
                                                    });
                                                })
                                                .image_source({
                                                    let repo_root = self.repo_root.clone();
                                                    move |uri| {
                                                        resolve_markdown_image_source(
                                                            &base_dir,
                                                            &repo_root,
                                                            uri.as_ref(),
                                                        )
                                                    }
                                                }),
                                        ),
                                ),
                        )
                        .into_any_element()
                }
                PreviewKind::Svg | PreviewKind::RasterImage => {
                    let abs_path = tab.abs_path.clone();
                    let title = tab.title.clone();
                    let size_label = tab.image_size_bytes.map(format_byte_size);
                    div()
                        .flex_1()
                        .min_h_0()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .p_6()
                        .bg(color(p.bg_canvas))
                        .child(
                            div()
                                .p_4()
                                .rounded_md()
                                .bg(color(p.bg_elevated))
                                .border_1()
                                .border_color(color(p.border_subtle))
                                .child(img(abs_path).max_w(px(760.)).max_h(px(540.))),
                        )
                        .child(div().text_xs().text_color(color(p.text_muted)).child(
                            match size_label {
                                Some(size) => format!("{title} · {size}"),
                                None => title,
                            },
                        ))
                        .into_any_element()
                }
            }
        } else {
            let git_markers = self
                .editor
                .active_tab
                .and_then(|idx| self.editor.tabs.get(idx))
                .map(|tab| self.render_editor_git_gutter_and_ruler(&tab.abs_path, cx))
                .unwrap_or_default();
            let inline_overlays =
                if self.editor.inline_pr_cards_enabled && !file_pr_threads.is_empty() {
                    self.render_editor_inline_pr_overlay(
                        pr_number_for_tab.unwrap_or(0),
                        &file_pr_threads,
                        cx,
                    )
                } else {
                    Vec::new()
                };

            div()
                .relative()
                .overflow_hidden()
                .flex_1()
                .min_h_0()
                .size_full()
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(self.effective_font_size())))
                .child(
                    div()
                        .id("workspace-editor")
                        .test_support()
                        .size_full()
                        .child(
                            Editor::new(&self.editor.editor_state)
                                .size_full()
                                .appearance(false),
                        ),
                )
                .children(git_markers)
                .children(inline_overlays)
                .into_any_element()
        };

        let content_row = if !file_pr_threads.is_empty() && self.editor.pr_threads_visible {
            let pr_num = pr_number_for_tab.unwrap_or(0);
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(body)
                .child(self.render_editor_pr_threads_panel(pr_num, &file_pr_threads, cx))
                .into_any_element()
        } else {
            body
        };

        chrome::island(p, p.bg_canvas)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(tab_bar)
            .child(content_row)
    }
}

#[cfg(test)]
mod tests {
    use super::{format_byte_size, next_active_tab_after_close, reorder_tabs};

    #[test]
    fn formats_byte_sizes_across_units() {
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(2048), "2.0 KiB");
        assert_eq!(format_byte_size(3 * 1024 * 1024), "3.0 MiB");
    }

    #[test]
    fn computes_next_active_tab_after_close() {
        assert_eq!(next_active_tab_after_close(0, 0), None);
        assert_eq!(next_active_tab_after_close(2, 0), Some(0));
        assert_eq!(next_active_tab_after_close(2, 1), Some(1));
        assert_eq!(next_active_tab_after_close(2, 2), Some(1));
    }

    #[test]
    fn reorders_tabs_and_remaps_active_index() {
        let mut tabs = vec!["a", "b", "c", "d"];
        // Move active tab right (1 -> 3).
        let (active, changed) = reorder_tabs(&mut tabs, Some(1), 1, 3);
        assert!(changed);
        assert_eq!(tabs, vec!["a", "c", "d", "b"]);
        assert_eq!(active, Some(3));

        // Move active tab left (3 -> 0).
        let (active, changed) = reorder_tabs(&mut tabs, active, 3, 0);
        assert!(changed);
        assert_eq!(tabs, vec!["b", "a", "c", "d"]);
        assert_eq!(active, Some(0));

        // Move inactive tab right across active tab.
        let (active, changed) = reorder_tabs(&mut tabs, Some(1), 0, 2);
        assert!(changed);
        assert_eq!(tabs, vec!["a", "c", "b", "d"]);
        assert_eq!(active, Some(0));

        // Move inactive tab left across active tab.
        let (active, changed) = reorder_tabs(&mut tabs, Some(1), 3, 0);
        assert!(changed);
        assert_eq!(tabs, vec!["d", "a", "c", "b"]);
        assert_eq!(active, Some(2));

        // No-op and out-of-bounds leave state unchanged.
        assert_eq!(reorder_tabs(&mut tabs, active, 2, 2), (Some(2), false));
        assert_eq!(reorder_tabs(&mut tabs, active, 0, 9), (Some(2), false));
        assert_eq!(reorder_tabs(&mut tabs, active, 9, 0), (Some(2), false));
    }
}
