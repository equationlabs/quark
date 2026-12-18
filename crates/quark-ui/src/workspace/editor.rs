//! Editor workspace state, open tabs lifecycle, rich previews, and Tree-sitter editor area.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use gpui_kit::component::input::{Editor, EditorState, Position};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, Entity, HighlightStyle, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, TestSupportExt as _, Window, div, img, px,
    rems,
};
use quark_core::Settings;
use quark_github::PrReviewThread;

use crate::chrome::{self, ButtonTone, CONTROL_RADIUS};
use crate::language::{
    FileContent, IndentationInfo, PreviewKind, detect_indentation, detect_language,
    detect_preview_kind, read_file_for_editor,
};
use crate::markdown::{normalize_markdown_for_preview, resolve_markdown_image_source};
use crate::theme::{QuarkPalette, color, hsla_color, rgba_color, sync_gpui_theme};
use crate::{CloseActiveTab, SaveActiveFile, SidebarView};

use super::WorkspaceView;
use super::actions::clamp_zoomed_font_size;

/// An open file tab in the editor.
#[derive(Debug, Clone)]
pub(super) struct OpenTab {
    /// Absolute path on disk (allows opening native settings.json too).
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
                self.editor.editor_state.update(cx, |editor, cx| {
                    if let Some(lang_id) = lang {
                        editor.set_highlighter(lang_id, cx);
                    }
                    editor.set_value(text, window, cx);
                });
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

    /// Verifies that `candidate` resolves inside `self.repo_root` (or equals `self.settings_path`),
    /// blocking path traversal (`..`) and symlinks escaping the repository.
    pub(super) fn resolve_allowed_editor_path(&self, candidate: &Path) -> Option<PathBuf> {
        if candidate == self.settings_path {
            return Some(self.settings_path.clone());
        }
        if let (Ok(canon_cand), Ok(canon_settings)) = (
            fs::canonicalize(candidate),
            fs::canonicalize(&self.settings_path),
        ) && canon_cand == canon_settings
        {
            return Some(self.settings_path.clone());
        }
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
        self.editor.active_tab = Some(idx);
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
                self.editor.editor_state.update(cx, |editor, cx| {
                    editor.set_highlighter(lang, cx);
                    editor.set_value(text, window, cx);
                });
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
        self.editor.tabs.remove(idx);
        match next_active_tab_after_close(self.editor.tabs.len(), idx) {
            None => {
                self.editor.active_tab = None;
                self.editor.editor_state.update(cx, |editor, cx| {
                    editor.set_value("", window, cx);
                });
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
        window: &mut Window,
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
        match fs::write(&safe_path, content) {
            Ok(()) => {
                if let Some(tab) = self.editor.tabs.get_mut(idx) {
                    tab.dirty = false;
                }
                if safe_path == self.settings_path {
                    match Settings::load_from_path(&self.settings_path) {
                        Ok(new_settings) => {
                            self.settings = new_settings;
                            self.palette = QuarkPalette::from_settings(&self.settings);
                            sync_gpui_theme(&self.settings, Some(window), cx);
                            self.shell.status_message = Some("Settings saved & applied".to_owned());
                        }
                        Err(err) => {
                            self.shell.status_message =
                                Some(format!("Invalid settings.json: {err}"));
                        }
                    }
                } else {
                    self.shell.status_message = Some(format!("Saved {saved_title}"));
                }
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

        let tab_bar = div()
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
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .overflow_x_hidden()
                    .children(self.editor.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = self.editor.active_tab == Some(idx);
                        let is_dirty = tab.dirty;
                        let title = tab.title.clone();

                        div()
                            .id(("tab", idx))
                            .test_support()
                            .aria_label(SharedString::from(title.clone()))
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
            });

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
                    let tab_idx = self.editor.active_tab.unwrap_or(0);
                    let base_dir = tab
                        .abs_path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| self.repo_root.clone());
                    let base_font_size = f32::from(self.effective_font_size());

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
                                    TextView::markdown(
                                        SharedString::from(format!("editor-md-preview-{tab_idx}")),
                                        normalized_md,
                                    )
                                    .selectable(true)
                                    .style(md_style)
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
    use super::{format_byte_size, next_active_tab_after_close};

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
}
