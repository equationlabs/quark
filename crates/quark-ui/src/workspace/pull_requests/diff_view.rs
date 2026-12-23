//! Pull Request diff viewer: file header, inline/split hunks, and inline new-comment composer.

use std::path::Path;

use gpui_kit::component::input::Textarea;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, div, px,
};
use quark_git::{DiffHunk, DiffLine, DiffLineKind};
use quark_github::PrReviewThread;

use crate::SidebarView;
use crate::chrome::{self, CONTROL_RADIUS, ISLAND_RADIUS, OVERLAY_RADIUS};
use crate::diff_view::{DiffMode, build_split_rows, extract_hunk_context};
use crate::theme::{color, rgba_color};

use crate::workspace::WorkspaceView;
use crate::workspace::changes::CommentDraft;

impl WorkspaceView {
    pub(in crate::workspace) fn render_pr_diff_viewer(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let forge = self.active_forge();
        let req_singular = forge.request_singular();
        let prefix = forge.request_prefix();
        let Some(detail) = &self.pull_requests.selected else {
            return chrome::island(p, p.bg_canvas)
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(self.render_empty_canvas(Some(&format!(
                    "Select a {req_singular} from the sidebar to review its diff and threads.",
                ))))
                .when(self.pull_requests.detail_loading, |el| {
                    el.child(chrome::loading_overlay(
                        "pr-detail-loading-overlay",
                        p,
                        format!("Loading {req_singular}..."),
                    ))
                })
                .into_any_element();
        };

        let selected = self
            .pull_requests
            .selected_file
            .as_ref()
            .and_then(|path| detail.files.iter().find(|d| &d.path == path));

        let Some(diff) = selected else {
            return chrome::island(p, p.bg_canvas)
                .flex_1()
                .min_w_0()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .child(self.render_empty_canvas(Some(&format!(
                    "Select a changed file in the {req_singular} sidebar.",
                ))))
                .into_any_element();
        };

        let pr_summary_bar = div()
            .w_full()
            .px_4()
            .py(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .text_xs()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.accent_brand))
                            .child(format!("{prefix}{}", detail.summary.number)),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(detail.summary.title.clone()),
                    )
                    .when(detail.summary.is_draft, |el| {
                        el.child(
                            div()
                                .px_1()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(color(p.bg_elevated))
                                .text_color(color(p.text_muted))
                                .child("Draft"),
                        )
                    })
                    .child(div().text_color(color(p.text_muted)).child(format!(
                        "@{} · {} → {}",
                        detail.summary.author, detail.summary.head_ref, detail.summary.base_ref
                    ))),
            )
            .child(
                div()
                    .id("pr-summary-toggle")
                    .px_2()
                    .py(px(2.))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(color(p.bg_elevated))
                    .text_xs()
                    .text_color(color(p.text_primary))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.pull_requests.summary_expanded = !view.pull_requests.summary_expanded;
                        cx.notify();
                    }))
                    .child(if self.pull_requests.summary_expanded {
                        "Summary ▴"
                    } else {
                        "Summary ▾"
                    }),
            );

        let pr_summary_panel = self.pull_requests.summary_expanded.then(|| {
            let body_empty = detail.body.trim().is_empty();
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("pr-summary-body-scroll")
                        .w_full()
                        .h(px(self.pull_requests.summary_height))
                        .overflow_scroll()
                        .px_4()
                        .py_3()
                        .bg(color(p.bg_canvas))
                        .child(if body_empty {
                            div()
                                .text_xs()
                                .text_color(color(p.text_muted))
                                .child("No description provided.")
                                .into_any_element()
                        } else {
                            let repo_root = self.repo_root.clone();
                            let weak_view = cx.entity().downgrade();
                            TextView::markdown(
                                SharedString::from(format!("pr-body-md-{}", detail.summary.number)),
                                detail.body.clone(),
                            )
                            .on_link_click(move |url, event, window, cx| {
                                if !crate::workspace::editor::should_activate_markdown_link(event) {
                                    return;
                                }
                                let url_str = url.to_string();
                                let dir = repo_root.clone();
                                let weak = weak_view.clone();
                                window.defer(cx, move |window, cx| {
                                    let _ = weak.update(cx, |view, cx| {
                                        view.open_markdown_link(&dir, &url_str, true, window, cx);
                                    });
                                });
                            })
                            .into_any_element()
                        }),
                )
                .child(
                    div()
                        .id("pr-summary-resize-handle")
                        .w_full()
                        .h(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(color(p.bg_surface))
                        .border_b_1()
                        .border_color(color(p.border_subtle))
                        .cursor_row_resize()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|view, ev: &MouseDownEvent, _, cx| {
                                view.pull_requests.summary_resize_drag = Some((
                                    f32::from(ev.position.y),
                                    view.pull_requests.summary_height,
                                ));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(div().w(px(36.)).h(px(2.)).rounded_full().bg(color(
                            if self.pull_requests.summary_resize_drag.is_some() {
                                p.accent_brand
                            } else {
                                p.border_subtle
                            },
                        ))),
                )
        });

        let is_split = self.changes.diff_mode == DiffMode::Split;
        let header = div()
            .h(px(34.))
            .w_full()
            .px_4()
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
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(diff.path.to_string_lossy().to_string()),
                    )
                    .child(
                        div()
                            .text_color(color(p.status_success))
                            .child(format!("+{}", diff.additions)),
                    )
                    .child(
                        div()
                            .text_color(color(p.status_danger))
                            .child(format!("-{}", diff.deletions)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("pr-diff-mode-inline")
                            .test_support()
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if !is_split {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if !is_split {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.changes.diff_mode = DiffMode::Inline;
                                cx.notify();
                            }))
                            .child("Inline"),
                    )
                    .child(
                        div()
                            .id("pr-diff-mode-split")
                            .test_support()
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if is_split {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if is_split {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.changes.diff_mode = DiffMode::Split;
                                cx.notify();
                            }))
                            .child("Split"),
                    )
                    .when(!self.is_remote(), |el| {
                        let rel_path = diff.path.clone();
                        el.child(
                            div()
                                .id("pr-diff-edit-file")
                                .test_support()
                                .px_2()
                                .py(px(2.))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .text_xs()
                                .text_color(color(p.text_primary))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    let Some(safe_path) = quark_core::resolve_safe_repo_path(
                                        &view.repo_root,
                                        &rel_path,
                                    ) else {
                                        view.shell.status_message = Some(
                                            "Blocked opening path outside repository root"
                                                .to_owned(),
                                        );
                                        cx.notify();
                                        return;
                                    };
                                    view.shell.active_view = SidebarView::Files;
                                    if !view.editor.inline_pr_cards_enabled {
                                        view.editor.pr_threads_visible = true;
                                    }
                                    view.open_file_path(&safe_path, window, cx);
                                }))
                                .child("Edit File"),
                        )
                    })
                    .child({
                        let is_viewed = detail.viewed_files.contains(&diff.path);
                        let viewed_path = diff.path.clone();
                        div()
                            .id("pr-diff-toggle-viewed")
                            .test_support()
                            .aria_label(SharedString::from(if is_viewed {
                                "Viewed"
                            } else {
                                "Mark Viewed"
                            }))
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .border_1()
                            .border_color(if is_viewed {
                                color(p.status_success)
                            } else {
                                color(p.border_subtle)
                            })
                            .bg(if is_viewed {
                                color(p.status_success)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_xs()
                            .text_color(if is_viewed {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_primary)
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.toggle_pr_file_viewed(viewed_path.clone(), window, cx);
                            }))
                            .child(if is_viewed { "✓ Viewed" } else { "Viewed" })
                    }),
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
            let file_threads: Vec<PrReviewThread> = detail
                .threads
                .iter()
                .filter(|t| t.path == diff.path && self.pull_requests.thread_filter.matches(t))
                .cloned()
                .collect();
            let pr_number = detail.summary.number;
            let pr_node_id = detail.summary.node_id.clone();
            let diff_path = diff.path.clone();
            let hunks = diff.hunks.clone();

            let mut items: Vec<(Option<String>, gpui_kit::AnyElement)> = Vec::new();
            for (h_idx, hunk) in hunks.iter().enumerate() {
                items.extend(self.render_pr_hunk(
                    pr_number,
                    &pr_node_id,
                    &diff_path,
                    h_idx,
                    hunk,
                    &file_threads,
                    cx,
                ));
            }
            if let Some(target_tid) = self.pull_requests.pending_scroll_thread.take()
                && let Some(idx) = items
                    .iter()
                    .position(|(tid, _)| tid.as_deref() == Some(target_tid.as_str()))
            {
                self.pull_requests.diff_scroll.scroll_to_item(idx);
            }

            div()
                .id("pr-diff-scroll-area")
                .flex_1()
                .w_full()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.pull_requests.diff_scroll)
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(self.settings.font_size)))
                .children(items.into_iter().map(|(_, el)| el))
                .into_any_element()
        };

        chrome::island(p, p.bg_canvas)
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(pr_summary_bar)
            .when_some(pr_summary_panel, |el, panel| el.child(panel))
            .child(header)
            .child(body)
            .when(self.pull_requests.detail_loading, |el| {
                el.child(chrome::loading_overlay(
                    "pr-detail-loading-overlay",
                    p,
                    format!("Loading {req_singular}..."),
                ))
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pr_hunk(
        &self,
        pr_number: u64,
        pr_node_id: &str,
        file_path: &Path,
        h_idx: usize,
        hunk: &DiffHunk,
        file_threads: &[PrReviewThread],
        cx: &mut Context<Self>,
    ) -> Vec<(Option<String>, gpui_kit::AnyElement)> {
        let p = self.palette;
        let mut items: Vec<(Option<String>, gpui_kit::AnyElement)> = Vec::new();
        items.push((
            None,
            div()
                .w_full()
                .px_3()
                .py(px(4.))
                .bg(color(p.bg_surface))
                .border_y_1()
                .border_color(color(p.border_subtle))
                .text_xs()
                .text_color(color(p.text_muted))
                .child(hunk.header.clone())
                .into_any_element(),
        ));

        if self.changes.diff_mode == DiffMode::Split {
            let mut left_cells: Vec<gpui_kit::AnyElement> = Vec::new();
            let mut right_cells: Vec<gpui_kit::AnyElement> = Vec::new();
            let flush_segment =
                |items: &mut Vec<(Option<String>, gpui_kit::AnyElement)>,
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
                    items.push((None, seg.into_any_element()));
                };

            for (r_idx, row) in build_split_rows(hunk).into_iter().enumerate() {
                let right_new_line = row.right.as_ref().and_then(|l| l.new_lineno);
                left_cells.push(self.render_pr_split_cell(
                    file_path,
                    hunk,
                    row.left.as_ref(),
                    (h_idx * 10_000) + r_idx * 2,
                    false,
                    cx,
                ));
                right_cells.push(self.render_pr_split_cell(
                    file_path,
                    hunk,
                    row.right.as_ref(),
                    (h_idx * 10_000) + r_idx * 2 + 1,
                    true,
                    cx,
                ));

                if let Some(new_line) = right_new_line {
                    let has_threads = file_threads.iter().any(|t| t.line == new_line);
                    let has_draft = self
                        .pull_requests
                        .new_comment
                        .as_ref()
                        .is_some_and(|d| d.file_path == file_path && d.end_line == new_line);
                    if has_threads || has_draft {
                        flush_segment(&mut items, &mut left_cells, &mut right_cells);
                    }
                    for thread in file_threads.iter().filter(|t| t.line == new_line) {
                        items.push((
                            Some(thread.id.clone()),
                            self.render_pr_inline_thread(pr_number, thread, cx),
                        ));
                    }

                    if let Some(draft) = &self.pull_requests.new_comment
                        && draft.file_path == file_path
                        && draft.end_line == new_line
                    {
                        items.push((
                            None,
                            self.render_pr_new_comment_composer(
                                pr_node_id,
                                pr_number,
                                &draft.file_path,
                                draft.end_line,
                                cx,
                            ),
                        ));
                    }
                }
            }
            flush_segment(&mut items, &mut left_cells, &mut right_cells);
            return items;
        }

        for (l_idx, line) in hunk.lines.iter().enumerate() {
            let target_line = line.new_lineno.or(line.old_lineno).unwrap_or(0);
            let bg = match line.kind {
                DiffLineKind::Addition => Some(rgba_color(p.diff_add_bg)),
                DiffLineKind::Deletion => Some(rgba_color(p.diff_del_bg)),
                DiffLineKind::Context => None,
            };
            let prefix = match line.kind {
                DiffLineKind::Addition => "+",
                DiffLineKind::Deletion => "-",
                DiffLineKind::Context => " ",
            };
            let path_clone = file_path.to_path_buf();
            let hunk_ctx = extract_hunk_context(hunk, target_line, target_line);

            let row = div()
                .w_full()
                .min_h(px(20.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .when_some(bg, |el, c| el.bg(c))
                .child(
                    div()
                        .id(("pr-add-comment", h_idx * 10_000 + l_idx))
                        .test_support()
                        .w(px(16.))
                        .h(px(16.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(color(p.accent_brand))
                        .when(line.new_lineno.is_some() && target_line > 0, |el| {
                            el.on_click(cx.listener(move |view, _, window, cx| {
                                view.pull_requests.new_comment = Some(CommentDraft {
                                    file_path: path_clone.clone(),
                                    start_line: target_line,
                                    end_line: target_line,
                                    hunk_context: hunk_ctx.clone(),
                                    editing_id: None,
                                });
                                view.pull_requests
                                    .input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                view.pull_requests
                                    .input
                                    .update(cx, |s, cx| s.focus(window, cx));
                                cx.notify();
                            }))
                            .child("+")
                        }),
                )
                .child(
                    div()
                        .w(px(36.))
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .child(
                            line.new_lineno
                                .or(line.old_lineno)
                                .map_or_else(String::new, |n| n.to_string()),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_color(color(p.text_primary))
                        .child(format!("{prefix}{}", line.content)),
                );

            items.push((None, row.into_any_element()));

            for thread in file_threads
                .iter()
                .filter(|t| line.new_lineno == Some(t.line))
            {
                items.push((
                    Some(thread.id.clone()),
                    self.render_pr_inline_thread(pr_number, thread, cx),
                ));
            }

            if let Some(draft) = &self.pull_requests.new_comment
                && draft.file_path == file_path
                && draft.end_line == target_line
            {
                items.push((
                    None,
                    self.render_pr_new_comment_composer(
                        pr_node_id,
                        pr_number,
                        &draft.file_path,
                        draft.end_line,
                        cx,
                    ),
                ));
            }
        }

        items
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pr_split_cell(
        &self,
        file_path: &Path,
        hunk: &DiffHunk,
        line: Option<&DiffLine>,
        elem_id: usize,
        allow_comment: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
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

        let target_line = line.new_lineno.or(line.old_lineno).unwrap_or(0);
        let num_str = format!("{target_line:>4}");
        let (bg, prefix, prefix_fg) = match line.kind {
            DiffLineKind::Addition => (rgba_color(p.diff_add_bg), "+", color(p.diff_add_fg)),
            DiffLineKind::Deletion => (rgba_color(p.diff_del_bg), "-", color(p.diff_del_fg)),
            DiffLineKind::Context => (color(p.bg_canvas), " ", color(p.text_muted)),
        };

        let path_clone = file_path.to_path_buf();
        let hunk_ctx = extract_hunk_context(hunk, target_line, target_line);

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
                    .id(("pr-split-add-comment", elem_id))
                    .w(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(color(p.accent_brand))
                    .when(
                        allow_comment && line.new_lineno.is_some() && target_line > 0,
                        |el| {
                            el.on_click(cx.listener(move |view, _, window, cx| {
                                view.pull_requests.new_comment = Some(CommentDraft {
                                    file_path: path_clone.clone(),
                                    start_line: target_line,
                                    end_line: target_line,
                                    hunk_context: hunk_ctx.clone(),
                                    editing_id: None,
                                });
                                view.pull_requests
                                    .input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                view.pull_requests
                                    .input
                                    .update(cx, |s, cx| s.focus(window, cx));
                                cx.notify();
                            }))
                            .child("+")
                        },
                    ),
            )
            .child(
                div()
                    .w(px(36.))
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

    fn render_pr_new_comment_composer(
        &self,
        pr_node_id: &str,
        pr_number: u64,
        draft_path: &Path,
        draft_line: u32,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let node_id = pr_node_id.to_owned();
        let draft_path = draft_path.to_path_buf();
        div()
            .mx_4()
            .my_2()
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
                        "New {} review comment on line {draft_line}",
                        match self.active_forge() {
                            quark_forge::ForgeKind::GitHub => "PR",
                            quark_forge::ForgeKind::GitLab => "MR",
                        }
                    )),
            )
            .child(
                div()
                    .rounded(px(ISLAND_RADIUS))
                    .overflow_hidden()
                    .border_1()
                    .border_color(color(p.border_subtle))
                    .bg(color(p.bg_canvas))
                    .child(Textarea::new(&self.pull_requests.input)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("pr-new-submit")
                            .test_support()
                            .px_3()
                            .py(px(4.))
                            .rounded(px(CONTROL_RADIUS))
                            .cursor_pointer()
                            .bg(color(p.accent_brand))
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.bg_canvas))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.submit_new_pr_thread(
                                    node_id.clone(),
                                    pr_number,
                                    draft_path.clone(),
                                    draft_line,
                                    window,
                                    cx,
                                );
                            }))
                            .child("Post Comment"),
                    )
                    .child(
                        div()
                            .id("pr-new-cancel")
                            .px_2()
                            .py(px(4.))
                            .rounded(px(CONTROL_RADIUS))
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.pull_requests.new_comment = None;
                                cx.notify();
                            }))
                            .child("Cancel"),
                    ),
            )
            .into_any_element()
    }
}
