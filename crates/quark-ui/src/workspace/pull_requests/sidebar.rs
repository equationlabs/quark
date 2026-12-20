//! Pull Requests sidebar: open PRs list, PR detail header, changed files, and expandable thread previews.

use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, div, px,
};
use quark_github::{PrReviewThread, PullRequestDetail};

use crate::assets::forge_logo_path;
use crate::chrome;
use crate::theme::color;

use super::viewed_progress;
use crate::workspace::WorkspaceView;

impl WorkspaceView {
    pub(in crate::workspace) fn render_prs_sidebar(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        if let Some(detail) = &self.pull_requests.selected {
            self.render_pr_detail_sidebar(detail, cx)
        } else {
            self.render_open_prs_list(cx)
        }
    }

    fn render_pr_detail_sidebar(
        &self,
        detail: &PullRequestDetail,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let pr_num = detail.summary.number;
        let unresolved_count = detail.threads.iter().filter(|t| !t.is_resolved).count();

        let top_bar = div()
            .px_2()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .id("pr-back-btn")
                    .test_support()
                    .px_2()
                    .py(px(2.))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(color(p.bg_elevated))
                    .text_xs()
                    .text_color(color(p.text_primary))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.pull_requests.selected = None;
                        view.pull_requests.selected_file = None;
                        view.pull_requests.replying_thread_id = None;
                        view.pull_requests.new_comment = None;
                        view.pull_requests.review_composer_open = false;
                        view.pull_requests.review_submitting = false;
                        view.sync_editor_pr_spacers(cx);
                        cx.notify();
                    }))
                    .child(format!("← {}", self.active_forge().short_request_plural())),
            )
            .child(
                div()
                    .id("pr-refresh-detail-btn")
                    .px_2()
                    .py(px(2.))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(color(p.bg_elevated))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.load_pr_detail(pr_num, window, cx);
                    }))
                    .child(if self.pull_requests.loading {
                        "Loading..."
                    } else {
                        crate::i18n::strings(self.settings.locale).pr.refresh
                    }),
            );

        let prefix = self.active_forge().request_prefix();
        let (viewed_count, total_files, pct) = viewed_progress(detail);
        let pr_meta = div()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(color(p.border_subtle))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(color(p.text_primary))
                    .child(format!("{prefix}{pr_num} {}", detail.summary.title)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(format!(
                        "@{} · {} → {}",
                        detail.summary.author, detail.summary.head_ref, detail.summary.base_ref
                    )),
            )
            .child(
                div()
                    .mt_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(crate::i18n::reviewed_progress(
                                self.settings.locale,
                                viewed_count,
                                total_files,
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.))
                            .rounded_sm()
                            .bg(color(p.bg_elevated))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui_kit::relative(pct))
                                    .bg(color(p.status_success)),
                            ),
                    ),
            )
            .child(
                div()
                    .mt_1()
                    .child(self.render_pr_thread_filter_bar("pr-sidebar-filter", cx)),
            )
            .child(self.render_pr_checks_section(detail, cx))
            .when_some(detail.summary.review_decision.clone(), |el, decision| {
                let (label, fg) = match decision.as_str() {
                    "APPROVED" => ("Approved", p.status_success),
                    "CHANGES_REQUESTED" => ("Changes Requested", p.status_danger),
                    "REVIEW_REQUIRED" => ("Review Required", p.status_warning),
                    other => (other, p.text_muted),
                };
                el.child(
                    div().flex().items_center().child(
                        div()
                            .px_2()
                            .py(px(1.))
                            .rounded_sm()
                            .bg(color(p.bg_elevated))
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(fg))
                            .child(label.to_owned()),
                    ),
                )
            })
            .child(self.render_pr_action_bar(unresolved_count, cx))
            .when(self.pull_requests.review_composer_open, |el| {
                el.child(self.render_pr_review_composer(cx))
            });

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(top_bar)
            .child(pr_meta)
            .child(self.render_pr_changed_files_list(detail, cx))
            .into_any_element()
    }

    fn render_pr_action_bar(
        &self,
        unresolved_count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        div()
            .mt_1()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("pr-ask-cli-review")
                    .test_support()
                    .flex_1()
                    .px_2()
                    .py(px(4.))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(color(p.bg_elevated))
                    .border_1()
                    .border_color(color(p.border_subtle))
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(color(p.accent_brand))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.copy_pr_review_request_for_agent(cx);
                    }))
                    .child("Ask CLI to Review"),
            )
            .child(
                div()
                    .id("pr-toggle-review-composer")
                    .test_support()
                    .px_2()
                    .py(px(4.))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(if self.pull_requests.review_composer_open {
                        color(p.accent_brand)
                    } else {
                        color(p.bg_elevated)
                    })
                    .border_1()
                    .border_color(color(p.border_subtle))
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(if self.pull_requests.review_composer_open {
                        color(p.bg_canvas)
                    } else {
                        color(p.text_primary)
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.pull_requests.review_composer_open =
                            !view.pull_requests.review_composer_open;
                        cx.notify();
                    }))
                    .child(if self.pull_requests.review_composer_open {
                        "Review ▴"
                    } else {
                        "Review ▾"
                    }),
            )
            .when(unresolved_count > 0, |el| {
                el.child(
                    div()
                        .id("pr-copy-all-unresolved")
                        .test_support()
                        .px_2()
                        .py(px(4.))
                        .rounded_sm()
                        .cursor_pointer()
                        .bg(color(p.accent_brand))
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(color(p.bg_canvas))
                        .on_click(cx.listener(|view, _, _, cx| {
                            if let Some(d) = &view.pull_requests.selected {
                                let unresolved: Vec<PrReviewThread> = d
                                    .threads
                                    .iter()
                                    .filter(|t| !t.is_resolved)
                                    .cloned()
                                    .collect();
                                let refs: Vec<&PrReviewThread> = unresolved.iter().collect();
                                view.copy_pr_threads_for_agent(&refs, cx);
                            }
                        }))
                        .child(format!("Copy Unresolved ({unresolved_count})")),
                )
            })
    }

    fn render_pr_changed_files_list(
        &self,
        detail: &PullRequestDetail,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        div()
            .id("pr-files-scroll")
            .flex_1()
            .overflow_y_scroll()
            .py_1()
            .children(detail.files.iter().enumerate().map(|(idx, diff)| {
                let is_selected = self
                    .pull_requests
                    .selected_file
                    .as_ref()
                    .is_some_and(|sel| sel == &diff.path);
                let path = diff.path.clone();
                let label = diff.path.to_string_lossy().to_string();
                let file_threads: Vec<PrReviewThread> = detail
                    .threads
                    .iter()
                    .filter(|t| t.path == diff.path && self.pull_requests.thread_filter.matches(t))
                    .cloned()
                    .collect();
                let is_viewed = detail.viewed_files.contains(&diff.path);
                let viewed_path = diff.path.clone();
                let thread_count = file_threads.len();
                let unresolved_file_count = file_threads.iter().filter(|t| !t.is_resolved).count();
                let bubble_bg = if unresolved_file_count > 0 {
                    p.status_warning
                } else {
                    p.status_success
                };
                let bubble_label = if unresolved_file_count > 0 {
                    format!("{unresolved_file_count}")
                } else {
                    format!("✓{thread_count}")
                };
                let is_expanded = self.changes.expanded_comment_files.contains(&diff.path);
                let bubble_path = diff.path.clone();

                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id(("pr-file", idx))
                            .test_support()
                            .aria_label(SharedString::from(label.clone()))
                            .w_full()
                            .px_3()
                            .py(px(5.))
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
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.pull_requests.selected_file = Some(path.clone());
                                view.pull_requests.replying_thread_id = None;
                                view.pull_requests.new_comment = None;
                                view.sync_editor_pr_spacers(cx);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .id(("pr-file-viewed", idx))
                                            .test_support()
                                            .aria_label(SharedString::from(if is_viewed {
                                                "viewed"
                                            } else {
                                                "unviewed"
                                            }))
                                            .w(px(14.))
                                            .h(px(14.))
                                            .flex_shrink_0()
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(if is_viewed {
                                                color(p.status_success)
                                            } else {
                                                color(p.border_subtle)
                                            })
                                            .bg(if is_viewed {
                                                color(p.status_success)
                                            } else {
                                                color(p.bg_canvas)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .text_color(color(p.bg_canvas))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                view.toggle_pr_file_viewed(
                                                    viewed_path.clone(),
                                                    window,
                                                    cx,
                                                );
                                                cx.stop_propagation();
                                            }))
                                            .when(is_viewed, |el| el.child("✓")),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .text_color(if is_selected {
                                                color(p.text_primary)
                                            } else {
                                                color(p.text_muted)
                                            })
                                            .child(label),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_xs()
                                    .when(thread_count > 0, |el| {
                                        el.child(
                                            div()
                                                .id(("pr-file-bubble", idx))
                                                .px_1()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .bg(color(bubble_bg))
                                                .text_color(color(p.bg_canvas))
                                                .on_click(cx.listener(move |view, _, _, cx| {
                                                    if !view
                                                        .changes
                                                        .expanded_comment_files
                                                        .remove(&bubble_path)
                                                    {
                                                        view.changes
                                                            .expanded_comment_files
                                                            .insert(bubble_path.clone());
                                                    }
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                }))
                                                .child(bubble_label),
                                        )
                                    })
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
                            ),
                    )
                    .when(is_expanded && !file_threads.is_empty(), |el| {
                        el.children(file_threads.into_iter().enumerate().map(|(t_idx, t)| {
                            let t_id = t.id.clone();
                            let t_path = t.path.clone();
                            let t_line = t.line.max(1);
                            let author =
                                t.comments.first().map_or("comment", |c| c.author.as_str());
                            let snippet = t
                                .comments
                                .first()
                                .and_then(|c| c.body.lines().next())
                                .unwrap_or("")
                                .trim();
                            let preview = format!("L{t_line} · @{author}: {snippet}");

                            div()
                                .id(("pr-tree-comment", idx * 1000 + t_idx))
                                .w_full()
                                .pl_6()
                                .pr_3()
                                .py(px(3.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_2()
                                .bg(color(p.bg_canvas))
                                .on_click(cx.listener(move |view, _, _window, cx| {
                                    view.pull_requests.selected_file = Some(t_path.clone());
                                    view.pull_requests.pending_scroll_thread = Some(t_id.clone());
                                    view.pull_requests.replying_thread_id = None;
                                    view.pull_requests.new_comment = None;
                                    view.sync_editor_pr_spacers(cx);
                                    let req_short = match view.active_forge() {
                                        quark_forge::ForgeKind::GitHub => "PR",
                                        quark_forge::ForgeKind::GitLab => "MR",
                                    };
                                    view.shell.status_message = Some(format!(
                                        "{req_short} comment at {}:{}",
                                        t_path.display(),
                                        t_line
                                    ));
                                    cx.notify();
                                }))
                                .child(div().w(px(6.)).h(px(6.)).rounded_sm().flex_shrink_0().bg(
                                    if t.is_resolved {
                                        color(p.status_success)
                                    } else {
                                        color(p.status_warning)
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(color(p.text_muted))
                                        .child(preview),
                                )
                        }))
                    })
            }))
    }

    fn render_open_prs_list(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let forge = self.active_forge();
        let prefix = forge.request_prefix();
        let plural = forge.request_plural();
        let top_bar = div()
            .min_h(px(38.))
            .px_3()
            .py_2p5()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(
                        gpui_kit::img(forge_logo_path(forge, self.settings.theme))
                            .size(px(17.))
                            .flex_shrink_0(),
                    )
                    .child(format!("{} open", self.pull_requests.list.len())),
            )
            .child(
                div()
                    .id("prs-refresh-btn")
                    .test_support()
                    .px_2()
                    .py(px(2.))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(color(p.bg_elevated))
                    .text_xs()
                    .text_color(color(p.text_primary))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.refresh_prs(None, window, cx);
                    }))
                    .child(if self.pull_requests.loading {
                        "Loading..."
                    } else {
                        crate::i18n::strings(self.settings.locale).pr.refresh
                    }),
            );

        let list = if let Some(err) = &self.pull_requests.error {
            div()
                .p_3()
                .text_xs()
                .text_color(color(p.status_danger))
                .child(err.clone())
                .into_any_element()
        } else if self.pull_requests.list.is_empty() {
            div()
                .p_3()
                .text_xs()
                .text_color(color(p.text_muted))
                .child(if self.pull_requests.loading {
                    format!("Fetching {plural}...")
                } else {
                    format!("No open {plural} found.")
                })
                .into_any_element()
        } else {
            div()
                .id("pr-list-scroll")
                .flex_1()
                .overflow_y_scroll()
                .py_1()
                .children(self.pull_requests.list.iter().enumerate().map(|(idx, pr)| {
                    let num = pr.number;
                    div()
                        .id(("pr-item", idx))
                        .test_support()
                        .aria_label(SharedString::from(format!(
                            "{prefix}{} {}",
                            pr.number, pr.title
                        )))
                        .w_full()
                        .px_3()
                        .py(px(6.))
                        .border_b_1()
                        .border_color(color(p.border_subtle))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.load_pr_detail(num, window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(color(p.text_primary))
                                        .child(format!("{prefix}{num} {}", pr.title)),
                                )
                                .when(pr.unresolved_threads > 0, |el| {
                                    el.child(
                                        div()
                                            .px_1()
                                            .rounded_sm()
                                            .bg(color(p.accent_brand))
                                            .text_xs()
                                            .text_color(color(p.bg_canvas))
                                            .child(format!("{}", pr.unresolved_threads)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color(p.text_muted))
                                .child(format!(
                                    "@{} · {} → {}",
                                    pr.author, pr.head_ref, pr.base_ref
                                )),
                        )
                }))
                .into_any_element()
        };

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(top_bar)
            .child(list)
            .when(self.pull_requests.list_loading, |el| {
                el.child(chrome::loading_overlay(
                    "pr-sidebar-loading-overlay",
                    p,
                    format!("Fetching {plural}..."),
                ))
            })
            .into_any_element()
    }
}
