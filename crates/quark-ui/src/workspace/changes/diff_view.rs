//! Local Git diff viewer: inline/split hunks, diff search bar, and local inline comment threads.

use std::path::Path;

use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, div, px,
};
use quark_core::ReviewComment;
use quark_git::{DiffHunk, DiffLine, DiffLineKind, FileDiff};

use crate::SidebarView;
use crate::chrome::{self, ButtonTone, CONTROL_RADIUS, ISLAND_RADIUS, OVERLAY_RADIUS};
use crate::diff_view::{DiffMode, build_split_rows, extract_hunk_context};
use crate::theme::{color, rgba_color, with_alpha};

use super::CommentDraft;
use crate::workspace::WorkspaceView;

impl WorkspaceView {
    pub(in crate::workspace) fn render_diff_viewer(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let selected = self
            .changes
            .selected_diff_path
            .as_ref()
            .and_then(|path| self.changes.file_diffs.iter().find(|d| &d.path == path));

        let Some(diff) = selected else {
            return chrome::island(p, p.bg_canvas)
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(
                    self.render_empty_canvas(Some("No uncommitted changes in this workspace.")),
                );
        };

        let is_split = self.changes.diff_mode == DiffMode::Split;
        let open_path = self.repo_root.join(&diff.path);

        let header = div()
            .h(px(36.))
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
                    .gap_2p5()
                    .min_w_0()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(diff.path.display().to_string()),
                    )
                    .child(
                        chrome::pill_badge(
                            p.diff_add_fg,
                            with_alpha(p.diff_add_fg, 0x1E),
                            with_alpha(p.diff_add_fg, 0x40),
                        )
                        .child(format!("+{}", diff.additions)),
                    )
                    .child(
                        chrome::pill_badge(
                            p.diff_del_fg,
                            with_alpha(p.diff_del_fg, 0x1E),
                            with_alpha(p.diff_del_fg, 0x40),
                        )
                        .child(format!("-{}", diff.deletions)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .child(
                        chrome::segmented_track(p)
                            .bg(color(p.bg_canvas))
                            .child(
                                chrome::segment_item("diff-mode-inline", p, !is_split)
                                    .py(px(2.))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.changes.diff_mode = DiffMode::Inline;
                                        cx.notify();
                                    }))
                                    .child("Inline"),
                            )
                            .child(
                                chrome::segment_item("diff-mode-split", p, is_split)
                                    .py(px(2.))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.changes.diff_mode = DiffMode::Split;
                                        cx.notify();
                                    }))
                                    .child("Split"),
                            ),
                    )
                    .child(
                        chrome::button("diff-open-in-editor", p, ButtonTone::Secondary)
                            .py(px(3.))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.shell.active_view = SidebarView::Files;
                                view.open_file_path(&open_path, window, cx);
                            }))
                            .child("Open File"),
                    ),
            );

        let body = if diff.is_binary {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color(p.text_muted))
                .child("Binary file — diff preview not supported.")
                .into_any_element()
        } else {
            let file_comments: Vec<ReviewComment> = self
                .changes
                .review_store
                .for_file(&diff.path)
                .into_iter()
                .cloned()
                .collect();

            div()
                .id("diff-scroll-area")
                .flex_1()
                .w_full()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(self.effective_font_size())))
                .when(diff.truncated, |el| {
                    el.child(
                        div()
                            .px_4()
                            .py_2()
                            .bg(color(p.bg_elevated))
                            .text_xs()
                            .text_color(color(p.pr_unresolved))
                            .child("Diff truncated at 2,000 lines for performance."),
                    )
                })
                .children({
                    let mut rendered_hunks = Vec::with_capacity(diff.hunks.len());
                    for (h_idx, hunk) in diff.hunks.iter().enumerate() {
                        rendered_hunks.push(self.render_hunk(
                            diff,
                            hunk,
                            h_idx,
                            &file_comments,
                            cx,
                        ));
                    }
                    rendered_hunks
                })
                .into_any_element()
        };

        let find_bar = if self.changes.diff_find_open {
            let total = self.changes.diff_find_matches.len();
            let counter = if total == 0 {
                "0 / 0".to_owned()
            } else {
                format!("{} / {total}", self.changes.diff_find_current + 1)
            };
            Some(
                div()
                    .h(px(36.))
                    .px_3()
                    .bg(color(p.bg_surface))
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(260.))
                            .child(Input::new(&self.changes.diff_find_input)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(counter),
                    )
                    .child(
                        div()
                            .id("diff-find-prev")
                            .px_1p5()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .hover(|s| s.bg(color(p.bg_elevated)).text_color(color(p.text_primary)))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.step_diff_find_match(false, cx);
                            }))
                            .child("↑"),
                    )
                    .child(
                        div()
                            .id("diff-find-next")
                            .px_1p5()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .hover(|s| s.bg(color(p.bg_elevated)).text_color(color(p.text_primary)))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.step_diff_find_match(true, cx);
                            }))
                            .child("↓"),
                    )
                    .child(
                        div()
                            .id("diff-find-close")
                            .px_1p5()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .hover(|s| s.bg(color(p.bg_elevated)).text_color(color(p.text_primary)))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.changes.diff_find_open = false;
                                cx.notify();
                            }))
                            .child("×"),
                    ),
            )
        } else {
            None
        };

        chrome::island(p, p.bg_canvas)
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .children(find_bar)
            .child(body)
    }

    fn render_hunk(
        &self,
        diff: &FileDiff,
        hunk: &DiffHunk,
        h_idx: usize,
        file_comments: &[ReviewComment],
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let hunk_header = div()
            .px_4()
            .py_1()
            .bg(color(p.bg_surface))
            .border_y_1()
            .border_color(color(p.border_subtle))
            .text_xs()
            .text_color(color(p.text_muted))
            .child(hunk.header.clone());

        let mut container = div().w_full().flex().flex_col().child(hunk_header);

        if self.changes.diff_mode == DiffMode::Split {
            let rows = build_split_rows(hunk);
            let mut segments: Vec<gpui_kit::AnyElement> = Vec::new();
            let mut left_cells: Vec<gpui_kit::AnyElement> = Vec::new();
            let mut right_cells: Vec<gpui_kit::AnyElement> = Vec::new();
            let flush_segment =
                |segments: &mut Vec<gpui_kit::AnyElement>,
                 left: &mut Vec<gpui_kit::AnyElement>,
                 right: &mut Vec<gpui_kit::AnyElement>| {
                    if left.is_empty() && right.is_empty() {
                        return;
                    }
                    let seg = div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .child(
                            div().flex_1().min_w_0().overflow_x_scrollbar().child(
                                div()
                                    .min_w_full()
                                    .flex()
                                    .flex_col()
                                    .children(std::mem::take(left)),
                            ),
                        )
                        .child(
                            div().flex_1().min_w_0().overflow_x_scrollbar().child(
                                div()
                                    .min_w_full()
                                    .flex()
                                    .flex_col()
                                    .children(std::mem::take(right)),
                            ),
                        );
                    segments.push(seg.into_any_element());
                };

            for (r_idx, row) in rows.into_iter().enumerate() {
                let target_line = row
                    .right
                    .as_ref()
                    .and_then(|l| l.new_lineno)
                    .or_else(|| row.left.as_ref().and_then(|l| l.old_lineno))
                    .unwrap_or(0);
                left_cells.push(
                    self.render_split_cell(
                        diff,
                        hunk,
                        row.left.as_ref(),
                        (h_idx * 10_000) + r_idx * 2,
                        cx,
                    )
                    .into_any_element(),
                );
                right_cells.push(
                    self.render_split_cell(
                        diff,
                        hunk,
                        row.right.as_ref(),
                        (h_idx * 10_000) + r_idx * 2 + 1,
                        cx,
                    )
                    .into_any_element(),
                );

                let has_comments = file_comments.iter().any(|c| c.end_line == target_line);
                let has_composer = self
                    .changes
                    .composing_comment
                    .as_ref()
                    .is_some_and(|d| d.file_path == diff.path && d.end_line == target_line);
                if has_comments || has_composer {
                    flush_segment(&mut segments, &mut left_cells, &mut right_cells);
                    segments.push(self.attach_inline_threads(
                        div().into_any_element(),
                        &diff.path,
                        target_line,
                        file_comments,
                        cx,
                    ));
                }
            }
            flush_segment(&mut segments, &mut left_cells, &mut right_cells);
            container = container.children(segments);
        } else {
            container = container.children(hunk.lines.iter().enumerate().map(|(l_idx, line)| {
                let target_line = line.new_lineno.or(line.old_lineno).unwrap_or(0);
                let line_el =
                    self.render_inline_line(diff, hunk, line, (h_idx * 10_000) + l_idx, cx);
                self.attach_inline_threads(
                    line_el.into_any_element(),
                    &diff.path,
                    target_line,
                    file_comments,
                    cx,
                )
            }));
        }

        container.into_any_element()
    }

    fn render_inline_line(
        &self,
        diff: &FileDiff,
        _hunk: &DiffHunk,
        line: &DiffLine,
        elem_id: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let line_no = line.new_lineno.or(line.old_lineno).unwrap_or(0);
        let old_str = line
            .old_lineno
            .map_or_else(|| "    ".to_owned(), |n| format!("{n:>4}"));
        let new_str = line
            .new_lineno
            .map_or_else(|| "    ".to_owned(), |n| format!("{n:>4}"));
        let (bg, prefix, prefix_fg) = match line.kind {
            DiffLineKind::Addition => (rgba_color(p.diff_add_bg), "+", color(p.diff_add_fg)),
            DiffLineKind::Deletion => (rgba_color(p.diff_del_bg), "-", color(p.diff_del_fg)),
            DiffLineKind::Context => (color(p.bg_canvas), " ", color(p.text_muted)),
        };

        let file_path = diff.path.clone();
        let h_idx = elem_id / 10_000;
        let pos = (h_idx, elem_id % 10_000);
        let is_active_match = self.changes.diff_find_open
            && self
                .changes
                .diff_find_matches
                .get(self.changes.diff_find_current)
                == Some(&pos);
        let is_match = self.changes.diff_find_open && self.changes.diff_find_matches.contains(&pos);

        div()
            .w_full()
            .min_h(px(22.))
            .flex()
            .items_center()
            .bg(if is_active_match {
                color(p.bg_elevated)
            } else {
                bg
            })
            .when(is_match, |el| {
                el.border_l_2().border_color(color(p.accent_brand))
            })
            .child(
                div()
                    .id(("add-comment", elem_id))
                    .test_support()
                    .w(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(color(p.accent_brand))
                    .on_click(
                        cx.listener(move |view, ev: &gpui_kit::ClickEvent, window, cx| {
                            let hunk_ctx = view
                                .changes
                                .file_diffs
                                .iter()
                                .find(|d| d.path == file_path)
                                .and_then(|d| d.hunks.get(h_idx))
                                .map(|h| extract_hunk_context(h, line_no, line_no))
                                .unwrap_or_default();
                            view.start_or_extend_comment(
                                file_path.clone(),
                                line_no,
                                hunk_ctx,
                                ev.modifiers().shift,
                                window,
                                cx,
                            );
                        }),
                    )
                    .child("+"),
            )
            .child(
                div()
                    .w(px(88.))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(format!("{old_str} {new_str}")),
            )
            .child(
                div()
                    .w(px(18.))
                    .text_xs()
                    .text_color(prefix_fg)
                    .child(prefix),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .pr_4()
                    .text_color(color(p.text_primary))
                    .child(line.content.clone()),
            )
    }

    fn render_split_cell(
        &self,
        diff: &FileDiff,
        _hunk: &DiffHunk,
        line: Option<&DiffLine>,
        elem_id: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let Some(line) = line else {
            return div()
                .min_w_full()
                .min_h(px(22.))
                .bg(color(p.bg_surface))
                .border_r_1()
                .border_color(color(p.border_subtle))
                .into_any_element();
        };

        let line_no = line.new_lineno.or(line.old_lineno).unwrap_or(0);
        let num_str = format!("{line_no:>4}");
        let (bg, prefix, prefix_fg) = match line.kind {
            DiffLineKind::Addition => (rgba_color(p.diff_add_bg), "+", color(p.diff_add_fg)),
            DiffLineKind::Deletion => (rgba_color(p.diff_del_bg), "-", color(p.diff_del_fg)),
            DiffLineKind::Context => (color(p.bg_canvas), " ", color(p.text_muted)),
        };

        let file_path = diff.path.clone();
        let h_idx = elem_id / 10_000;

        div()
            .min_w_full()
            .min_h(px(22.))
            .flex()
            .items_center()
            .bg(bg)
            .border_r_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .id(("split-add-comment", elem_id))
                    .w(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(color(p.accent_brand))
                    .on_click(
                        cx.listener(move |view, ev: &gpui_kit::ClickEvent, window, cx| {
                            let hunk_ctx = view
                                .changes
                                .file_diffs
                                .iter()
                                .find(|d| d.path == file_path)
                                .and_then(|d| d.hunks.get(h_idx))
                                .map(|h| extract_hunk_context(h, line_no, line_no))
                                .unwrap_or_default();
                            view.start_or_extend_comment(
                                file_path.clone(),
                                line_no,
                                hunk_ctx,
                                ev.modifiers().shift,
                                window,
                                cx,
                            );
                        }),
                    )
                    .child("+"),
            )
            .child(
                div()
                    .w(px(42.))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(num_str),
            )
            .child(
                div()
                    .w(px(16.))
                    .text_xs()
                    .text_color(prefix_fg)
                    .child(prefix),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .pr_4()
                    .text_color(color(p.text_primary))
                    .child(line.content.clone()),
            )
            .into_any_element()
    }

    fn attach_inline_threads(
        &self,
        line_el: gpui_kit::AnyElement,
        file_path: &Path,
        target_line: u32,
        file_comments: &[ReviewComment],
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let matching: Vec<&ReviewComment> = file_comments
            .iter()
            .filter(|c| c.end_line == target_line)
            .collect();
        let show_composer = self
            .changes
            .composing_comment
            .as_ref()
            .is_some_and(|d| d.file_path == file_path && d.end_line == target_line);

        if matching.is_empty() && !show_composer {
            return line_el;
        }

        let mut wrapper = div().w_full().flex().flex_col().child(line_el);

        for comment in matching {
            let range_label = if comment.start_line == comment.end_line {
                format!("Line {}", comment.start_line)
            } else {
                format!("Lines {}-{}", comment.start_line, comment.end_line)
            };
            let comment_for_copy = comment.clone();
            let comment_for_edit = comment.clone();
            let delete_id = comment.id.clone();

            let card_body = div()
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .child(
                            chrome::pill_badge(p.accent_brand, p.accent_tint, p.accent_border)
                                .child(format!("Local Review · {range_label}")),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    chrome::button(
                                        SharedString::from(format!("edit-{}", comment.id)),
                                        p,
                                        ButtonTone::Ghost,
                                    )
                                    .py(px(2.))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.changes.composing_comment = Some(CommentDraft {
                                            file_path: comment_for_edit.file_path.clone(),
                                            start_line: comment_for_edit.start_line,
                                            end_line: comment_for_edit.end_line,
                                            hunk_context: comment_for_edit.hunk_context.clone(),
                                            editing_id: Some(comment_for_edit.id.clone()),
                                        });
                                        let body = comment_for_edit.body.clone();
                                        view.changes.comment_input.update(cx, |input, cx| {
                                            input.set_value(body, window, cx);
                                        });
                                        cx.notify();
                                    }))
                                    .child("Edit"),
                                )
                                .child(
                                    chrome::button(
                                        SharedString::from(format!("del-{}", comment.id)),
                                        p,
                                        ButtonTone::Danger,
                                    )
                                    .py(px(2.))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.changes.review_store.delete(&delete_id);
                                        view.persist_comments();
                                        cx.notify();
                                    }))
                                    .child("Delete"),
                                )
                                .child(
                                    chrome::button(
                                        SharedString::from(format!("copy-{}", comment.id)),
                                        p,
                                        ButtonTone::Primary,
                                    )
                                    .py(px(2.))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.copy_comments_to_clipboard(&[&comment_for_copy], cx);
                                    }))
                                    .child("Copy for Agent"),
                                ),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(color(p.text_primary))
                        .child(comment.body.clone()),
                );

            wrapper = wrapper.child(
                chrome::accent_card(
                    SharedString::from(format!("local-comment-card-{}", comment.id)),
                    p,
                    p.accent_brand,
                    card_body,
                )
                .mx_6()
                .my_1p5(),
            );
        }

        if show_composer && let Some(draft) = &self.changes.composing_comment {
            let range_label = if draft.start_line == draft.end_line {
                format!("Line {}", draft.start_line)
            } else {
                format!("Lines {}-{}", draft.start_line, draft.end_line)
            };
            wrapper = wrapper.child(
                div()
                    .mx_6()
                    .my_1p5()
                    .p_3()
                    .rounded(px(OVERLAY_RADIUS))
                    .bg(color(p.bg_elevated))
                    .border_1()
                    .border_color(color(p.border_strong))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(format!(
                                "New comment on {range_label} (Shift+Click another line for range)"
                            )),
                    )
                    .child(
                        div()
                            .id("inline-comment-input")
                            .test_support()
                            .h(px(72.))
                            .w_full()
                            .rounded(px(ISLAND_RADIUS))
                            .overflow_hidden()
                            .border_1()
                            .border_color(color(p.border_subtle))
                            .bg(color(p.bg_canvas))
                            .child(Textarea::new(&self.changes.comment_input).h_full()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .child(
                                div()
                                    .id("save-inline-comment")
                                    .test_support()
                                    .px_3()
                                    .py(px(4.))
                                    .rounded(px(CONTROL_RADIUS))
                                    .cursor_pointer()
                                    .bg(color(p.accent_brand))
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.bg_canvas))
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.save_composing_comment(window, cx);
                                    }))
                                    .child("Save Comment"),
                            )
                            .child(
                                div()
                                    .id("cancel-inline-comment")
                                    .test_support()
                                    .px_3()
                                    .py(px(4.))
                                    .rounded(px(CONTROL_RADIUS))
                                    .cursor_pointer()
                                    .bg(color(p.bg_surface))
                                    .text_xs()
                                    .text_color(color(p.text_muted))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.changes.composing_comment = None;
                                        cx.notify();
                                    }))
                                    .child("Cancel"),
                            ),
                    ),
            );
        }

        wrapper.into_any_element()
    }
}
