//! Pull Request CI checks rollup panel and Approve / Request Changes / Comment review composer.

use gpui_kit::component::input::Textarea;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, div, px,
};
use quark_github::{
    PrCheckStatus, PrChecksRollupState, PrReviewEvent, PullRequestDetail, summarize_pr_checks,
};

use crate::chrome::{ISLAND_RADIUS, OVERLAY_RADIUS};
use crate::theme::color;
use crate::workspace::WorkspaceView;

impl WorkspaceView {
    pub(super) fn render_pr_checks_section(
        &self,
        detail: &PullRequestDetail,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.palette;
        let checks_summary = summarize_pr_checks(&detail.checks);
        let empty_checks_label = format!("No {}", self.active_forge().checks_label());
        let (checks_label, checks_color) = match checks_summary.state {
            PrChecksRollupState::Passing => (
                format!(
                    "✓ {}/{} checks",
                    checks_summary.passed, checks_summary.total
                ),
                p.status_success,
            ),
            PrChecksRollupState::Failing => (
                format!(
                    "✕ {} failing · {}/{}",
                    checks_summary.failed, checks_summary.passed, checks_summary.total
                ),
                p.status_danger,
            ),
            PrChecksRollupState::Pending => (
                format!(
                    "● {} pending · {}/{}",
                    checks_summary.pending, checks_summary.passed, checks_summary.total
                ),
                p.status_warning,
            ),
            PrChecksRollupState::Empty => (empty_checks_label, p.text_muted),
        };
        let pr_num_for_checks = detail.summary.number;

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
                    .gap_1()
                    .child(
                        div()
                            .id("pr-checks-toggle")
                            .test_support()
                            .flex_1()
                            .px_2()
                            .py(px(3.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(color(p.bg_elevated))
                            .text_xs()
                            .text_color(color(checks_color))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.pull_requests.checks_expanded =
                                    !view.pull_requests.checks_expanded;
                                cx.notify();
                            }))
                            .child(format!(
                                "{} {}",
                                checks_label,
                                if self.pull_requests.checks_expanded {
                                    "▴"
                                } else {
                                    "▾"
                                }
                            )),
                    )
                    .child(
                        div()
                            .id("pr-checks-refresh")
                            .px_2()
                            .py(px(3.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(color(p.bg_elevated))
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                view.refresh_pr_checks(pr_num_for_checks, window, cx);
                            }))
                            .child(if self.pull_requests.checks_loading {
                                "…"
                            } else {
                                "↻"
                            }),
                    ),
            )
            .when(
                self.pull_requests.checks_expanded && !detail.checks.is_empty(),
                |el| {
                    el.child(
                        div()
                            .id("pr-checks-list")
                            .max_h(px(180.))
                            .overflow_y_scroll()
                            .p_1()
                            .rounded_sm()
                            .bg(color(p.bg_elevated))
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .children(detail.checks.iter().enumerate().map(|(c_idx, check)| {
                                let (icon, icon_color) = match check.status {
                                    PrCheckStatus::Pass => ("✓", p.status_success),
                                    PrCheckStatus::Fail | PrCheckStatus::Cancel => {
                                        ("✕", p.status_danger)
                                    }
                                    PrCheckStatus::Pending => ("●", p.status_warning),
                                    PrCheckStatus::Skipping | PrCheckStatus::Unknown => {
                                        ("–", p.text_muted)
                                    }
                                };
                                let link = check.link.clone().filter(|u| {
                                    let lower = u.trim().to_ascii_lowercase();
                                    lower.starts_with("https://") || lower.starts_with("http://")
                                });
                                div()
                                    .id(("pr-check-row", c_idx))
                                    .px_1()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_xs()
                                    .when(link.is_some(), |row| {
                                        let url = link.clone().unwrap_or_default();
                                        row.cursor_pointer().on_click(cx.listener(
                                            move |_view, _, _, cx| {
                                                cx.open_url(&url);
                                            },
                                        ))
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .min_w_0()
                                            .child(div().text_color(color(icon_color)).child(icon))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_color(color(p.text_primary))
                                                    .child(check.name.clone()),
                                            ),
                                    )
                                    .when_some(check.workflow.clone(), |row, wf| {
                                        row.child(div().text_color(color(p.text_muted)).child(wf))
                                    })
                            })),
                    )
                },
            )
    }

    pub(super) fn render_pr_review_composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let submit_label = if self.pull_requests.review_submitting {
            "Submitting..."
        } else {
            match self.pull_requests.review_event {
                PrReviewEvent::Approve => match self.active_forge() {
                    quark_forge::ForgeKind::GitHub => "Approve PR",
                    quark_forge::ForgeKind::GitLab => "Approve MR",
                },
                PrReviewEvent::RequestChanges => "Request Changes",
                PrReviewEvent::Comment => "Post Comment",
            }
        };
        let submit_bg = match self.pull_requests.review_event {
            PrReviewEvent::Approve => p.status_success,
            PrReviewEvent::RequestChanges => p.status_danger,
            PrReviewEvent::Comment => p.accent_brand,
        };

        div()
            .mt_1()
            .p_2()
            .rounded(px(OVERLAY_RADIUS))
            .bg(color(p.bg_elevated))
            .border_1()
            .border_color(color(p.border_strong))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div().flex().items_center().gap_1().children(
                    [
                        (PrReviewEvent::Approve, "Approve", p.status_success),
                        (
                            PrReviewEvent::RequestChanges,
                            "Request Changes",
                            p.status_danger,
                        ),
                        (PrReviewEvent::Comment, "Comment", p.accent_brand),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(idx, (event, label, active_bg))| {
                        let is_active = self.pull_requests.review_event == event;
                        div()
                            .id(("pr-review-event", idx))
                            .test_support()
                            .aria_label(SharedString::from(label))
                            .flex_1()
                            .py(px(3.))
                            .rounded_sm()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .bg(if is_active {
                                color(active_bg)
                            } else {
                                color(p.bg_surface)
                            })
                            .text_color(if is_active {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.pull_requests.review_event = event;
                                cx.notify();
                            }))
                            .child(label)
                    }),
                ),
            )
            .child(
                div()
                    .id("pr-review-input")
                    .test_support()
                    .h(px(72.))
                    .rounded(px(ISLAND_RADIUS))
                    .overflow_hidden()
                    .border_1()
                    .border_color(color(p.border_subtle))
                    .bg(color(p.bg_canvas))
                    .child(Textarea::new(&self.pull_requests.review_input).h_full()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .child(
                        div()
                            .id("pr-review-cancel")
                            .test_support()
                            .px_2()
                            .py(px(3.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(color(p.bg_surface))
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.pull_requests.review_composer_open = false;
                                cx.notify();
                            }))
                            .child("Cancel"),
                    )
                    .child(
                        div()
                            .id("pr-review-submit")
                            .test_support()
                            .px_2()
                            .py(px(3.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(color(submit_bg))
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.bg_canvas))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.submit_pr_review(window, cx);
                            }))
                            .child(submit_label),
                    ),
            )
    }
}
