//! Stateless UI primitives for Quark's native Settings Window.

use gpui_kit::base::ObservedElement;
use gpui_kit::{
    Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled, TestSupportExt as _, div, px,
};

use crate::chrome::{self, ButtonTone, CONTROL_RADIUS, ISLAND_RADIUS};
use crate::theme::{QuarkPalette, color, rgba_color};

/// Grouped Floating-Island surface card holding related setting rows separated by hairline dividers.
#[must_use]
pub(super) fn section_card(p: QuarkPalette, title: impl Into<SharedString>, rows: Vec<Div>) -> Div {
    let mut card = div()
        .w_full()
        .rounded(px(ISLAND_RADIUS))
        .bg(color(p.bg_surface))
        .border_1()
        .border_color(color(p.border_subtle))
        .overflow_hidden()
        .flex()
        .flex_col();

    let count = rows.len();
    for (idx, row) in rows.into_iter().enumerate() {
        card = card.child(row);
        if idx + 1 < count {
            card = card.child(div().h(px(1.)).w_full().bg(color(p.border_subtle)));
        }
    }

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .px_1()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(p.text_muted))
                .child(title.into()),
        )
        .child(card)
}

/// Standard two-column setting row with title, description, and right-aligned control.
#[must_use]
pub(super) fn setting_row(
    p: QuarkPalette,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    div()
        .w_full()
        .px_3p5()
        .py_2p5()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(p.text_primary))
                        .child(title.into()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .child(description.into()),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

/// Pill-shaped boolean toggle switch aligned with Quark's Electric Cyan accent.
#[must_use]
pub(super) fn toggle_switch(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    checked: bool,
    aria_label: impl Into<SharedString>,
) -> ObservedElement<Stateful<Div>> {
    let track = div()
        .id(id)
        .test_support()
        .aria_label(aria_label.into())
        .w(px(36.))
        .h(px(20.))
        .px(px(2.))
        .rounded_full()
        .cursor_pointer()
        .flex()
        .items_center()
        .border_1();

    let track = if checked {
        track
            .justify_end()
            .bg(color(p.accent_brand))
            .border_color(color(p.accent_brand))
            .hover(move |s| s.opacity(0.9))
    } else {
        track
            .justify_start()
            .bg(color(p.bg_elevated))
            .border_color(color(p.border_strong))
            .hover(move |s| s.bg(color(p.bg_hover)))
    };

    let thumb_color = if checked { p.accent_fg } else { p.text_muted };
    track.child(
        div()
            .w(px(14.))
            .h(px(14.))
            .rounded_full()
            .bg(color(thumb_color)),
    )
}

/// Compact numeric stepper (`-`, value display, `+`) returning `(container, dec_id, inc_id)` bindings via closures.
#[must_use]
pub(super) fn stepper(
    p: QuarkPalette,
    value_id: impl Into<ElementId>,
    value_label: impl Into<SharedString>,
    dec_btn: impl IntoElement,
    inc_btn: impl IntoElement,
) -> Div {
    let label: SharedString = value_label.into();
    div()
        .flex()
        .items_center()
        .gap_1()
        .p(px(2.))
        .rounded(px(CONTROL_RADIUS))
        .bg(color(p.bg_elevated))
        .border_1()
        .border_color(color(p.border_subtle))
        .child(dec_btn)
        .child(
            div()
                .id(value_id)
                .test_support()
                .aria_label(label.clone())
                .min_w(px(58.))
                .px_2()
                .text_center()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(p.text_primary))
                .child(label),
        )
        .child(inc_btn)
}

/// Compact `-` / `+` button used inside [`stepper`].
#[must_use]
pub(super) fn stepper_button(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    symbol: &'static str,
    enabled: bool,
) -> ObservedElement<Stateful<Div>> {
    let mut btn = chrome::button(id, p, ButtonTone::Ghost)
        .w(px(22.))
        .h(px(22.))
        .px_0()
        .py_0()
        .child(symbol);
    if !enabled {
        btn = btn.opacity(0.35);
    }
    btn
}

/// Circular accent color swatch with an outer focus ring when selected.
#[must_use]
pub(super) fn accent_swatch(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    hex_u32: u32,
    name: &'static str,
    selected: bool,
) -> ObservedElement<Stateful<Div>> {
    div()
        .id(id)
        .test_support()
        .aria_label(name)
        .w(px(24.))
        .h(px(24.))
        .rounded_full()
        .p(px(2.))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .border_2()
        .border_color(if selected {
            color(hex_u32)
        } else {
            rgba_color(0x0000_0000)
        })
        .hover(move |s| s.border_color(color(p.border_strong)))
        .child(div().size_full().rounded_full().bg(color(hex_u32)))
}
