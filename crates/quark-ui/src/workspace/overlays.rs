//! Modal workspace overlays: Fuzzy Finder (`Cmd+P`) and Project Search (`Cmd+Shift+F`).

pub(super) mod branch_switcher;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, Entity, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, Window, div, px,
};
use quark_core::{FuzzyMatch, SearchOptions, SearchResults, fuzzy_find_files, search_project};
use quark_git::{BranchEntry, WorktreeEntry};

use crate::chrome::{self, ButtonTone};
use crate::theme::{color, rgba_color};
use crate::{DismissOverlay, OpenFuzzyFinder, OpenProjectSearch, SidebarView};

use super::WorkspaceView;

/// Active modal overlay in the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OverlayKind {
    FuzzyFinder,
    ProjectSearch,
    BranchSwitcher,
    CreateEntry,
    RenameEntry,
    ConfirmDelete,
}

/// Modal navigation overlays: fuzzy finder, branch/worktree switcher, and project search.
pub(super) struct OverlayState {
    pub(super) active: Option<OverlayKind>,
    pub(super) fuzzy_input: Entity<InputState>,
    pub(super) fuzzy_results: Vec<FuzzyMatch>,
    pub(super) fuzzy_selected: usize,
    pub(super) switcher_filter_input: Entity<InputState>,
    pub(super) switcher_branches: Vec<BranchEntry>,
    pub(super) switcher_worktrees: Vec<WorktreeEntry>,
    pub(super) switcher_selected: usize,
    pub(super) switcher_error: Option<String>,
    pub(super) search_input: Entity<InputState>,
    pub(super) search_options: SearchOptions,
    pub(super) search_results: SearchResults,
    pub(super) search_selected: usize,
    pub(super) search_error: Option<String>,
}

impl WorkspaceView {
    pub(super) fn on_open_fuzzy_finder(
        &mut self,
        _: &OpenFuzzyFinder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlays.active = Some(OverlayKind::FuzzyFinder);
        self.overlays
            .fuzzy_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.overlays.fuzzy_results = fuzzy_find_files(&self.file_tree.nodes, "", 40);
        self.overlays.fuzzy_selected = 0;
        self.overlays
            .fuzzy_input
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    pub(super) fn on_open_project_search(
        &mut self,
        _: &OpenProjectSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.overlays.active = Some(OverlayKind::ProjectSearch);
        self.overlays
            .search_input
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    pub(super) fn on_dismiss_overlay(
        &mut self,
        _: &DismissOverlay,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.file_ops.context_menu.take().is_some() {
            cx.notify();
        } else if self.overlays.active.is_some() {
            self.overlays.active = None;
            self.file_ops.create_draft = None;
            self.file_ops.rename_draft = None;
            self.file_ops.delete_draft = None;
            cx.notify();
        } else if self.changes.diff_find_open {
            self.changes.diff_find_open = false;
            cx.notify();
        } else if self
            .file_ops
            .clipboard
            .as_ref()
            .is_some_and(|c| c.mode == super::file_ops::FileClipboardMode::Cut)
        {
            self.file_ops.clipboard = None;
            cx.notify();
        }
    }

    pub(super) fn run_project_search(&mut self, query: &str) {
        match search_project(&self.repo_root, query, &self.overlays.search_options) {
            Ok(results) => {
                self.overlays.search_results = results;
                self.overlays.search_selected = 0;
                self.overlays.search_error = None;
            }
            Err(err) => {
                self.overlays.search_results = SearchResults::default();
                self.overlays.search_error = Some(err.to_string());
            }
        }
    }

    pub(super) fn render_overlay(
        &self,
        kind: OverlayKind,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let modal = match kind {
            OverlayKind::FuzzyFinder => self.render_fuzzy_finder(cx),
            OverlayKind::ProjectSearch => self.render_project_search(cx),
            OverlayKind::BranchSwitcher => self.render_branch_switcher(cx),
            OverlayKind::CreateEntry => self.render_create_entry_modal(cx),
            OverlayKind::RenameEntry => self.render_rename_entry_modal(cx),
            OverlayKind::ConfirmDelete => self.render_delete_confirm_modal(cx),
        };

        div()
            .id("workspace-overlay-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba_color(p.overlay_scrim))
            .flex()
            .items_start()
            .justify_center()
            .pt(px(64.))
            .on_click(cx.listener(|view, _, _, cx| {
                view.overlays.active = None;
                view.file_ops.create_draft = None;
                view.file_ops.rename_draft = None;
                view.file_ops.delete_draft = None;
                cx.notify();
            }))
            .child(modal)
            .into_any_element()
    }

    fn render_fuzzy_finder(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let mut list = div()
            .id("fuzzy-results-list")
            .max_h(px(360.))
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_1();

        if self.overlays.fuzzy_results.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child("No matching files."),
            );
        } else {
            for (idx, hit) in self.overlays.fuzzy_results.iter().enumerate() {
                let selected = idx == self.overlays.fuzzy_selected;
                let rel_str = hit.rel_path.to_string_lossy().to_string();
                let rel_path = hit.rel_path.clone();

                list = list.child(
                    div()
                        .id(("fuzzy-hit", idx))
                        .test_support()
                        .aria_label(SharedString::from(rel_str.clone()))
                        .w_full()
                        .px_3()
                        .py(px(6.))
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_2()
                        .bg(if selected {
                            color(p.bg_elevated)
                        } else {
                            color(p.bg_surface)
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.overlays.active = None;
                            view.shell.active_view = SidebarView::Files;
                            let abs = view.repo_root.join(&rel_path);
                            view.open_file_path(&abs, window, cx);
                        }))
                        .child(
                            Icon::new(IconName::File)
                                .size(px(14.))
                                .text_color(color(p.text_muted)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(if selected {
                                    color(p.accent_brand)
                                } else {
                                    color(p.text_primary)
                                })
                                .child(rel_str),
                        ),
                );
            }
        }

        chrome::overlay_card("fuzzy-finder-modal", p, 580.)
            .max_h(px(460.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "down" if !view.overlays.fuzzy_results.is_empty() => {
                        view.overlays.fuzzy_selected =
                            (view.overlays.fuzzy_selected + 1) % view.overlays.fuzzy_results.len();
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "up" if !view.overlays.fuzzy_results.is_empty() => {
                        view.overlays.fuzzy_selected = if view.overlays.fuzzy_selected == 0 {
                            view.overlays.fuzzy_results.len() - 1
                        } else {
                            view.overlays.fuzzy_selected - 1
                        };
                        cx.notify();
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .p_2p5()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .child(Input::new(&self.overlays.fuzzy_input).id("fuzzy-input")),
            )
            .child(list)
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .bg(color(p.bg_surface))
                    .border_t_1()
                    .border_color(color(p.border_subtle))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child("↑↓ Navigate · ↵ Open · Esc Close"),
            )
            .into_any_element()
    }

    fn render_project_search(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let case_on = self.overlays.search_options.case_sensitive;
        let regex_on = self.overlays.search_options.use_regex;

        let mut list = div()
            .id("project-search-results")
            .max_h(px(400.))
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_1();

        if let Some(err) = &self.overlays.search_error {
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(color(p.status_danger))
                    .child(err.clone()),
            );
        } else if self.overlays.search_results.matches.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child("Type to search across repository files."),
            );
        } else {
            for (idx, hit) in self.overlays.search_results.matches.iter().enumerate() {
                let selected = idx == self.overlays.search_selected;
                let rel_path = hit.rel_path.clone();
                let line = hit.line_number;
                let col = hit.column;
                let location = format!("{}:{}", hit.rel_path.display(), hit.line_number);
                let preview = hit.line_text.trim().to_owned();

                list = list.child(
                    div()
                        .id(("search-hit", idx))
                        .test_support()
                        .aria_label(SharedString::from(location.clone()))
                        .w_full()
                        .px_3()
                        .py(px(6.))
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .bg(if selected {
                            color(p.bg_elevated)
                        } else {
                            color(p.bg_surface)
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.overlays.active = None;
                            view.open_file_at_line(&rel_path, line, col, window, cx);
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if selected {
                                    color(p.accent_brand)
                                } else {
                                    color(p.text_muted)
                                })
                                .child(location),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_xs()
                                .text_color(color(p.text_primary))
                                .child(preview),
                        ),
                );
            }
        }

        let summary = if self.overlays.search_results.matches.is_empty() {
            String::new()
        } else if self.overlays.search_results.truncated {
            format!(
                "{}+ matches across {} files (truncated)",
                self.overlays.search_results.matches.len(),
                self.overlays.search_results.files_matched
            )
        } else {
            format!(
                "{} matches across {} files",
                self.overlays.search_results.matches.len(),
                self.overlays.search_results.files_matched
            )
        };

        chrome::overlay_card("project-search-modal", p, 680.)
            .max_h(px(520.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .p_2p5()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            Input::new(&self.overlays.search_input).id("project-search-input"),
                        ),
                    )
                    .child(
                        chrome::button(
                            "search-toggle-case",
                            p,
                            if case_on {
                                ButtonTone::Tinted
                            } else {
                                ButtonTone::Secondary
                            },
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.overlays.search_options.case_sensitive =
                                !view.overlays.search_options.case_sensitive;
                            let q = view.overlays.search_input.read(cx).value().to_string();
                            view.run_project_search(&q);
                            cx.notify();
                        }))
                        .child("Aa"),
                    )
                    .child(
                        chrome::button(
                            "search-toggle-regex",
                            p,
                            if regex_on {
                                ButtonTone::Tinted
                            } else {
                                ButtonTone::Secondary
                            },
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.overlays.search_options.use_regex =
                                !view.overlays.search_options.use_regex;
                            let q = view.overlays.search_input.read(cx).value().to_string();
                            view.run_project_search(&q);
                            cx.notify();
                        }))
                        .child(".*"),
                    ),
            )
            .child(list)
            .when(!summary.is_empty(), |el| {
                el.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .bg(color(p.bg_surface))
                        .border_t_1()
                        .border_color(color(p.border_subtle))
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .child(summary),
                )
            })
            .into_any_element()
    }
}
