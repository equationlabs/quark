//! Pull Request review thread filter bar and inline Markdown thread cards.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::text::TextView;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, StyledImage as _, TestSupportExt as _, div, px,
};
use quark_github::PrReviewThread;

use crate::chrome::{self, ButtonTone, ISLAND_RADIUS};
use crate::theme::{color, with_alpha};

use super::PrThreadFilter;
use crate::workspace::WorkspaceView;

impl WorkspaceView {
    pub(in crate::workspace) fn render_pr_thread_filter_bar(
        &self,
        id_prefix: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap_1()
            .children(
                PrThreadFilter::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(idx, filter)| {
                        let is_active = self.pull_requests.thread_filter == filter;
                        div()
                            .id((id_prefix, idx))
                            .test_support()
                            .aria_label(SharedString::from(filter.label()))
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if is_active {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if is_active {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.pull_requests.thread_filter = filter;
                                view.sync_editor_pr_spacers(cx);
                                cx.notify();
                            }))
                            .child(filter.label())
                    }),
            )
            .into_any_element()
    }

    pub(in crate::workspace) fn render_pr_inline_thread(
        &self,
        pr_number: u64,
        thread: &PrReviewThread,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        self.render_pr_thread_card(pr_number, thread, "panel", true, cx)
    }

    pub(in crate::workspace) fn render_pr_thread_card(
        &self,
        pr_number: u64,
        thread: &PrReviewThread,
        id_prefix: &str,
        jump_on_click: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let is_replying = self
            .pull_requests
            .replying_thread_id
            .as_ref()
            .is_some_and(|id| id == &thread.id);
        let thread_id_reply = thread.id.clone();
        let thread_id_resolve = thread.id.clone();
        let next_resolved = !thread.is_resolved;
        let thread_copy = thread.clone();

        let jump_path = thread.path.clone();
        let jump_line = thread.line.max(1);
        let is_remote = self.is_remote();

        let accent_hex = if thread.is_resolved {
            p.status_success
        } else {
            p.pr_unresolved
        };
        let status_label = if thread.is_resolved {
            "Resolved"
        } else {
            "Unresolved"
        };

        let card_body = div()
            .p_3()
            .font_family(SharedString::from(self.settings.font_family.clone()))
            .text_size(px(f32::from(
                self.settings.font_size.saturating_sub(1).max(10),
            )))
            .flex()
            .flex_col()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .child(
                        chrome::pill_badge(
                            accent_hex,
                            with_alpha(accent_hex, 0x20),
                            with_alpha(accent_hex, 0x4D),
                        )
                        .child(status_label),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .when(!thread.is_resolved, |el| {
                                el.child(
                                    chrome::button(
                                        SharedString::from(format!(
                                            "{id_prefix}-pr-thread-reply-{}",
                                            thread.id
                                        )),
                                        p,
                                        ButtonTone::Secondary,
                                    )
                                    .py(px(2.))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.pull_requests.replying_thread_id =
                                            Some(thread_id_reply.clone());
                                        view.pull_requests
                                            .input
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        view.pull_requests
                                            .input
                                            .update(cx, |s, cx| s.focus(window, cx));
                                        view.sync_editor_pr_spacers(cx);
                                        cx.stop_propagation();
                                        cx.notify();
                                    }))
                                    .child(crate::i18n::strings(self.settings.locale).pr.reply),
                                )
                            })
                            .child(
                                chrome::button(
                                    SharedString::from(format!(
                                        "{id_prefix}-pr-thread-resolve-{}",
                                        thread.id
                                    )),
                                    p,
                                    ButtonTone::Ghost,
                                )
                                .py(px(2.))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.toggle_pr_thread_resolved(
                                        thread_id_resolve.clone(),
                                        next_resolved,
                                        pr_number,
                                        window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }))
                                .child(if thread.is_resolved {
                                    crate::i18n::strings(self.settings.locale).pr.unresolve
                                } else {
                                    crate::i18n::strings(self.settings.locale).pr.resolve
                                }),
                            )
                            .child(
                                chrome::button(
                                    SharedString::from(format!(
                                        "{id_prefix}-pr-thread-copy-{}",
                                        thread.id
                                    )),
                                    p,
                                    ButtonTone::Primary,
                                )
                                .py(px(2.))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.copy_pr_threads_for_agent(&[&thread_copy], cx);
                                    cx.stop_propagation();
                                }))
                                .child(
                                    crate::i18n::strings(self.settings.locale).pr.copy_for_agent,
                                ),
                            ),
                    ),
            )
            .children(thread.comments.iter().map(|c| {
                let avatar_url = c.avatar_url.as_deref().filter(|u| {
                    let lower = u.trim().to_ascii_lowercase();
                    lower.starts_with("https://") || lower.starts_with("http://")
                });
                let initial = c
                    .author
                    .chars()
                    .next()
                    .map_or_else(|| "?".to_owned(), |ch| ch.to_uppercase().to_string());
                let avatar = div()
                    .w(px(22.))
                    .h(px(22.))
                    .rounded_full()
                    .overflow_hidden()
                    .flex_shrink_0()
                    .bg(color(p.bg_surface))
                    .border_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if let Some(url) = avatar_url {
                        gpui_kit::img(SharedString::from(url.to_owned()))
                            .size_full()
                            .rounded_full()
                            .object_fit(gpui_kit::ObjectFit::Cover)
                            .into_any_element()
                    } else if c.author_is_bot {
                        Icon::new(IconName::Bot)
                            .size(px(12.))
                            .text_color(color(p.accent_brand))
                            .into_any_element()
                    } else {
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_secondary))
                            .child(initial)
                            .into_any_element()
                    });

                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .pt_2()
                    .border_t_1()
                    .border_color(color(p.border_subtle))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(avatar)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.text_primary))
                                    .child(format!("@{}", c.author)),
                            )
                            .when(c.author_is_bot, |el| {
                                el.child(
                                    chrome::pill_badge(
                                        p.accent_brand,
                                        p.accent_tint,
                                        p.accent_border,
                                    )
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(Icon::new(IconName::Bot).size(px(11.)))
                                    .child("BOT"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child({
                                let repo_root = self.repo_root.clone();
                                let weak_view = cx.entity().downgrade();
                                TextView::markdown(
                                    SharedString::from(format!("{id_prefix}-pr-md-{}", c.id)),
                                    c.body.clone(),
                                )
                                .selectable(true)
                                .on_link_click(
                                    move |url, event, window, cx| {
                                        if !crate::workspace::editor::should_activate_markdown_link(
                                            event,
                                        ) {
                                            return;
                                        }
                                        let url_str = url.to_string();
                                        let dir = repo_root.clone();
                                        let weak = weak_view.clone();
                                        window.defer(cx, move |window, cx| {
                                            let _ = weak.update(cx, |view, cx| {
                                                view.open_markdown_link(
                                                    &dir, &url_str, true, window, cx,
                                                );
                                            });
                                        });
                                    },
                                )
                            }),
                    )
            }))
            .when(is_replying, |el| {
                let tid = thread.id.clone();
                el.child(
                    div()
                        .pt_2()
                        .flex()
                        .flex_col()
                        .gap_2()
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
                                    chrome::button(
                                        SharedString::from(format!(
                                            "{id_prefix}-pr-reply-send-{}",
                                            thread.id
                                        )),
                                        p,
                                        ButtonTone::Primary,
                                    )
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.submit_pr_reply(tid.clone(), pr_number, window, cx);
                                        cx.stop_propagation();
                                    }))
                                    .child("Send Reply"),
                                )
                                .child(
                                    chrome::button(
                                        SharedString::from(format!(
                                            "{id_prefix}-pr-reply-cancel-{}",
                                            thread.id
                                        )),
                                        p,
                                        ButtonTone::Ghost,
                                    )
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.pull_requests.replying_thread_id = None;
                                        view.sync_editor_pr_spacers(cx);
                                        cx.stop_propagation();
                                        cx.notify();
                                    }))
                                    .child("Cancel"),
                                ),
                        ),
                )
            });

        chrome::accent_card(
            SharedString::from(format!("{id_prefix}-pr-thread-card-{}", thread.id)),
            p,
            accent_hex,
            card_body,
        )
        .when(jump_on_click, |el| el.mx_4().my_2())
        .when(jump_on_click && !is_remote, |el| {
            el.cursor_pointer()
                .on_click(cx.listener(move |view, _, window, cx| {
                    if !view.editor.inline_pr_cards_enabled {
                        view.editor.pr_threads_visible = true;
                    }
                    view.open_file_at_line(&jump_path, jump_line, 1, window, cx);
                    cx.notify();
                }))
        })
        .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .into_any_element()
    }
}
