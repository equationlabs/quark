//! Local Changes sidebar: diff target toggle, quick commit box, staged/unstaged files, and pending comments.

use gpui_kit::component::input::Textarea;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, div, px,
};
use quark_git::{DiffTarget, FileDiff};

use crate::chrome::{self, ButtonTone};
use crate::theme::color;

use super::status_color;
use crate::workspace::WorkspaceView;

impl WorkspaceView {
    pub(in crate::workspace) fn render_changes_sidebar(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let is_working_tree = matches!(self.changes.diff_target, DiffTarget::WorkingTree);
        let base_label = self
            .changes
            .base_branch
            .as_deref()
            .map(|b| format!("vs {b}"))
            .unwrap_or_else(|| "vs main".to_owned());

        let target_bar = div()
            .px_2()
            .py_2()
            .flex()
            .items_center()
            .gap_1p5()
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                chrome::segmented_track(p)
                    .flex_1()
                    .bg(color(p.bg_canvas))
                    .child(
                        chrome::segment_item("diff-target-working", p, is_working_tree)
                            .flex_1()
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.changes.diff_target = DiffTarget::WorkingTree;
                                view.refresh_repo_and_tree();
                                cx.notify();
                            }))
                            .child("Working Tree"),
                    )
                    .when_some(self.changes.base_branch.clone(), |el, branch| {
                        el.child(
                            chrome::segment_item("diff-target-base", p, !is_working_tree)
                                .flex_1()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.changes.diff_target =
                                        DiffTarget::BaseBranch(branch.clone());
                                    view.refresh_repo_and_tree();
                                    cx.notify();
                                }))
                                .child(base_label),
                        )
                    }),
            )
            .when(!self.changes.file_diffs.is_empty(), |el| {
                el.child(
                    chrome::button("changes-ask-cli-review", p, ButtonTone::Tinted)
                        .flex_shrink_0()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.copy_local_review_request_for_agent(cx);
                        }))
                        .child("Ask CLI"),
                )
            });

        let can_stage_and_commit = self.remote_repo.is_none() && is_working_tree;
        let staged_count = self
            .repo_snapshot
            .as_ref()
            .map_or(0, |s| s.staged_paths.len());

        let diff_list = if can_stage_and_commit {
            let staged_diffs: Vec<&FileDiff> = self
                .changes
                .file_diffs
                .iter()
                .filter(|d| {
                    self.repo_snapshot
                        .as_ref()
                        .is_some_and(|s| s.staged_paths.contains(&d.path))
                })
                .collect();
            let unstaged_diffs: Vec<&FileDiff> = self
                .changes
                .file_diffs
                .iter()
                .filter(|d| {
                    self.repo_snapshot
                        .as_ref()
                        .is_none_or(|s| s.unstaged_paths.contains(&d.path))
                })
                .collect();

            let mut staged_rows = Vec::with_capacity(staged_diffs.len());
            for (idx, diff) in staged_diffs.iter().enumerate() {
                staged_rows.push(self.render_change_file_row(
                    "diff-file-staged",
                    "diff-toggle-staged",
                    idx,
                    diff,
                    true,
                    true,
                    cx,
                ));
            }
            let mut unstaged_rows = Vec::with_capacity(unstaged_diffs.len());
            for (idx, diff) in unstaged_diffs.iter().enumerate() {
                unstaged_rows.push(self.render_change_file_row(
                    "diff-file-unstaged",
                    "diff-toggle-unstaged",
                    idx,
                    diff,
                    false,
                    true,
                    cx,
                ));
            }
            let staged_len = staged_diffs.len();
            let unstaged_len = unstaged_diffs.len();

            div()
                .id("changes-file-list")
                .flex_1()
                .overflow_y_scroll()
                .py_1()
                .when(staged_len == 0 && unstaged_len == 0, |el| {
                    el.child(
                        div()
                            .px_3()
                            .py_2()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child("Working tree clean"),
                    )
                })
                .when(staged_len > 0, |el| {
                    el.child(
                        div()
                            .px_3()
                            .py(px(4.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.status_success))
                                    .child(format!("STAGED CHANGES ({staged_len})")),
                            )
                            .child(
                                div()
                                    .id("changes-unstage-all")
                                    .test_support()
                                    .px_2()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.bg_elevated))
                                    .text_xs()
                                    .text_color(color(p.text_muted))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.unstage_all_files(cx);
                                    }))
                                    .child("Unstage All"),
                            ),
                    )
                    .children(staged_rows)
                })
                .when(unstaged_len > 0, |el| {
                    el.child(
                        div()
                            .px_3()
                            .py(px(4.))
                            .mt_1()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.text_muted))
                                    .child(format!("UNSTAGED CHANGES ({unstaged_len})")),
                            )
                            .child(
                                div()
                                    .id("changes-stage-all")
                                    .test_support()
                                    .px_2()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.bg_elevated))
                                    .text_xs()
                                    .text_color(color(p.text_primary))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.stage_all_files(cx);
                                    }))
                                    .child("Stage All"),
                            ),
                    )
                    .children(unstaged_rows)
                })
        } else {
            let mut rows = Vec::with_capacity(self.changes.file_diffs.len());
            for (idx, diff) in self.changes.file_diffs.iter().enumerate() {
                rows.push(self.render_change_file_row(
                    "diff-file",
                    "diff-toggle",
                    idx,
                    diff,
                    false,
                    false,
                    cx,
                ));
            }
            div()
                .id("changes-file-list")
                .flex_1()
                .overflow_y_scroll()
                .py_1()
                .children(rows)
        };

        let pending_count = self.changes.review_store.comments.len();
        let summary_panel = div()
            .max_h(px(200.))
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .h(px(28.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_muted))
                            .child(format!("PENDING COMMENTS ({pending_count})")),
                    )
                    .when(pending_count > 0, |el| {
                        el.child(
                            div()
                                .id("clear-all-comments")
                                .test_support()
                                .px_2()
                                .py(px(2.))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .text_xs()
                                .text_color(color(p.diff_del_fg))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.changes.review_store.clear();
                                    view.changes.composing_comment = None;
                                    view.persist_comments();
                                    view.shell.status_message =
                                        Some("Cleared all comments".to_owned());
                                    cx.notify();
                                }))
                                .child("Clear All"),
                        )
                    }),
            )
            .child(
                div()
                    .id("pending-comments-scroll")
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .children(self.changes.review_store.comments.iter().enumerate().map(
                        |(idx, c)| {
                            let target_path = c.file_path.clone();
                            let line_label = if c.start_line == c.end_line {
                                format!("L{}", c.start_line)
                            } else {
                                format!("L{}-L{}", c.start_line, c.end_line)
                            };
                            div()
                                .id(("pending-comment", idx))
                                .test_support()
                                .aria_label(SharedString::from(c.body.clone()))
                                .p_2()
                                .mb_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .border_l_2()
                                .border_color(color(p.accent_brand))
                                .text_xs()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.changes.selected_diff_path = Some(target_path.clone());
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .text_color(color(p.accent_brand))
                                        .child(format!("{} · {line_label}", c.file_path.display())),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(color(p.text_primary))
                                        .child(c.body.clone()),
                                )
                        },
                    )),
            );

        let quick_commit_panel = can_stage_and_commit.then(|| {
            let can_commit = staged_count > 0 && !self.changes.committing;
            let commit_label = if self.changes.committing {
                "Committing...".to_owned()
            } else {
                format!("Commit ({staged_count} staged)")
            };
            div()
                .p_2()
                .border_t_1()
                .border_color(color(p.border_subtle))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .id("changes-commit-input")
                        .test_support()
                        .h(px(58.))
                        .rounded_sm()
                        .border_1()
                        .border_color(color(p.border_subtle))
                        .child(Textarea::new(&self.changes.commit_message_input).h_full()),
                )
                .child(
                    div()
                        .id("changes-quick-commit")
                        .test_support()
                        .aria_label(SharedString::from(commit_label.clone()))
                        .w_full()
                        .py(px(5.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .bg(if can_commit {
                            color(p.accent_brand)
                        } else {
                            color(p.bg_elevated)
                        })
                        .text_color(if can_commit {
                            color(p.bg_canvas)
                        } else {
                            color(p.text_muted)
                        })
                        .when(can_commit, |el| {
                            el.cursor_pointer()
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.commit_staged_changes(window, cx);
                                }))
                        })
                        .child(commit_label),
                )
        });

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(target_bar)
            .child(diff_list)
            .when_some(quick_commit_panel, |el, panel| el.child(panel))
            .child(summary_panel)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_change_file_row(
        &self,
        row_id_prefix: &'static str,
        toggle_id_prefix: &'static str,
        idx: usize,
        diff: &FileDiff,
        is_staged_section: bool,
        show_stage_toggle: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let is_selected = self
            .changes
            .selected_diff_path
            .as_ref()
            .is_some_and(|sel| sel == &diff.path);
        let path = diff.path.clone();
        let stage_path = diff.path.clone();
        let comment_count = self.changes.review_store.count_for_file(&diff.path);
        let badge_fg = status_color(p, diff.status);

        div()
            .id((row_id_prefix, idx))
            .test_support()
            .aria_label(SharedString::from(diff.path.display().to_string()))
            .h(px(26.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .cursor_pointer()
            .bg(if is_selected {
                color(p.bg_elevated)
            } else {
                color(p.bg_surface)
            })
            .text_xs()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.changes.selected_diff_path = Some(path.clone());
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(badge_fg))
                            .child(diff.status.badge()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(color(p.text_primary))
                            .child(diff.path.display().to_string()),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .when(comment_count > 0, |el| {
                        el.child(
                            div()
                                .px_1()
                                .rounded_sm()
                                .bg(color(p.accent_brand))
                                .text_color(color(p.bg_canvas))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(format!("{comment_count}")),
                        )
                    })
                    .child(
                        div()
                            .text_color(color(p.text_muted))
                            .child(format!("+{} -{}", diff.additions, diff.deletions)),
                    )
                    .when(show_stage_toggle, |el| {
                        let discard_path = stage_path.clone();
                        el.child(
                            div()
                                .id(("discard-change", idx))
                                .test_support()
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .text_color(color(p.status_warning))
                                .hover(|s| s.bg(color(p.bg_hover)))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    cx.stop_propagation();
                                    view.discard_file_changes(discard_path.clone(), window, cx);
                                }))
                                .child("↺"),
                        )
                        .child(
                            div()
                                .id((toggle_id_prefix, idx))
                                .test_support()
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .text_color(if is_staged_section {
                                    color(p.text_muted)
                                } else {
                                    color(p.status_success)
                                })
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    cx.stop_propagation();
                                    view.toggle_stage_file(
                                        stage_path.clone(),
                                        is_staged_section,
                                        cx,
                                    );
                                }))
                                .child(if is_staged_section { "−" } else { "+" }),
                        )
                    }),
            )
    }
}
