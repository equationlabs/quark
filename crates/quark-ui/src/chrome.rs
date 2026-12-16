//! Stateless GPUI visual primitives for Quark's Floating Islands design system (`v0.18.0`).

use gpui_kit::base::ObservedElement;
use gpui_kit::{
    Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement as _, Styled, TestSupportExt as _, div, px,
};

use crate::theme::{QuarkPalette, color, rgba_color, with_alpha};

/// Corner radius for top-level Floating Island panels (Editor/Diff, Sidebar, Terminal).
pub const ISLAND_RADIUS: f32 = 8.0;
/// Corner radius for buttons, pill tabs, inputs, and segmented controls.
pub const CONTROL_RADIUS: f32 = 6.0;
/// Corner radius for modal overlays and prominent hero cards.
pub const OVERLAY_RADIUS: f32 = 10.0;
/// Outer shell padding and inter-island breathing gutter in pixels.
pub const SHELL_GUTTER: f32 = 6.0;

/// Semantic visual variants for interactive Quark buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    /// Brand accent CTA (`accent_brand` fill with WCAG-contrasting `accent_fg` text).
    Primary,
    /// Elevated secondary button (`bg_elevated` fill + hairline border).
    Secondary,
    /// Low-noise ghost button (`transparent` fill, reveals `bg_hover` on hover).
    Ghost,
    /// Subtle brand-tinted button for active toggles and highlighted actions.
    Tinted,
    /// Semantic danger button (e.g. Request Changes, Delete).
    Danger,
}

/// Floating Island panel container (`8px` radius, hairline `1px` perimeter, `overflow_hidden`).
#[must_use]
pub fn island(p: QuarkPalette, bg_hex: u32) -> Div {
    div()
        .rounded(px(ISLAND_RADIUS))
        .bg(color(bg_hex))
        .border_1()
        .border_color(color(p.border_subtle))
        .overflow_hidden()
}

/// Interactive button shell with consistent radius, borders, typography, and hover feedback.
#[must_use]
pub fn button(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    tone: ButtonTone,
) -> ObservedElement<Stateful<Div>> {
    let base = div()
        .id(id)
        .test_support()
        .px_2p5()
        .py(px(4.))
        .rounded(px(CONTROL_RADIUS))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .gap_1p5()
        .text_xs()
        .font_weight(FontWeight::MEDIUM);

    match tone {
        ButtonTone::Primary => base
            .bg(color(p.accent_brand))
            .text_color(color(p.accent_fg))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |s| s.opacity(0.92)),
        ButtonTone::Secondary => base
            .bg(color(p.bg_elevated))
            .border_1()
            .border_color(color(p.border_subtle))
            .text_color(color(p.text_primary))
            .hover(move |s| s.bg(color(p.bg_hover)).border_color(color(p.border_strong))),
        ButtonTone::Ghost => base
            .text_color(color(p.text_muted))
            .hover(move |s| s.bg(color(p.bg_hover)).text_color(color(p.text_primary))),
        ButtonTone::Tinted => base
            .bg(rgba_color(p.accent_tint))
            .border_1()
            .border_color(rgba_color(p.accent_border))
            .text_color(color(p.accent_brand))
            .hover(move |s| s.bg(rgba_color(with_alpha(p.accent_brand, 0x33)))),
        ButtonTone::Danger => base
            .bg(rgba_color(with_alpha(p.status_danger, 0x1E)))
            .border_1()
            .border_color(rgba_color(with_alpha(p.status_danger, 0x4D)))
            .text_color(color(p.status_danger))
            .hover(move |s| s.bg(rgba_color(with_alpha(p.status_danger, 0x30)))),
    }
}

pub fn loading_overlay(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    label: impl Into<gpui_kit::SharedString>,
) -> gpui_kit::AnyElement {
    use gpui_kit::component::Icon;
    use gpui_kit::component::spinner::Spinner;
    use gpui_kit::component::{Sizable as _, Size};

    let label: gpui_kit::SharedString = label.into();
    div()
        .id(id)
        .test_support()
        .aria_label(label.clone())
        .absolute()
        .inset_0()
        .bg(rgba_color(with_alpha(p.bg_canvas, 0xCC)))
        .flex()
        .items_center()
        .justify_center()
        .occlude()
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_4()
                .child(
                    Spinner::new()
                        .icon(Icon::default().path("brand/quark_logo.svg"))
                        .with_size(Size::Size(px(128.)))
                        .color(color(p.accent_brand).into()),
                )
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(color(p.text_primary))
                        .child(label),
                ),
        )
        .into_any_element()
}

/// Compact `28×28` icon-only chrome trigger with active tinting and hover feedback.
#[must_use]
pub fn icon_button(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    active: bool,
) -> ObservedElement<Stateful<Div>> {
    let base = div()
        .id(id)
        .test_support()
        .w(px(28.))
        .h(px(28.))
        .rounded(px(CONTROL_RADIUS))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer();

    if active {
        base.bg(rgba_color(p.accent_tint))
            .border_1()
            .border_color(rgba_color(p.accent_border))
            .text_color(color(p.accent_brand))
            .hover(move |s| s.bg(rgba_color(with_alpha(p.accent_brand, 0x33))))
    } else {
        base.border_1()
            .border_color(rgba_color(0x0000_0000))
            .text_color(color(p.text_muted))
            .hover(move |s| s.bg(color(p.bg_hover)).text_color(color(p.text_primary)))
    }
}

/// Recessed track for segmented mode and toggle controls.
#[must_use]
pub fn segmented_track(p: QuarkPalette) -> Div {
    div()
        .p(px(2.))
        .rounded(px(ISLAND_RADIUS))
        .bg(color(p.bg_surface))
        .border_1()
        .border_color(color(p.border_subtle))
        .flex()
        .items_center()
        .gap(px(2.))
}

/// Individual capsule segment inside a [`segmented_track`].
#[must_use]
pub fn segment_item(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    active: bool,
) -> ObservedElement<Stateful<Div>> {
    let base = div()
        .id(id)
        .test_support()
        .px_2p5()
        .py(px(3.))
        .rounded(px(CONTROL_RADIUS))
        .flex()
        .items_center()
        .justify_center()
        .gap_1p5()
        .cursor_pointer()
        .text_xs();

    if active {
        base.bg(color(p.bg_elevated))
            .border_1()
            .border_color(color(p.border_strong))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(p.text_primary))
    } else {
        base.border_1()
            .border_color(rgba_color(0x0000_0000))
            .text_color(color(p.text_muted))
            .hover(move |s| s.bg(color(p.bg_hover)).text_color(color(p.text_primary)))
    }
}

/// Compact pill badge for counts, statuses, and metadata labels.
#[must_use]
pub fn pill_badge(fg_hex: u32, bg_rgba: u32, border_rgba: u32) -> Div {
    div()
        .px_1p5()
        .py(px(1.))
        .rounded_full()
        .bg(rgba_color(bg_rgba))
        .border_1()
        .border_color(rgba_color(border_rgba))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(fg_hex))
}

/// Elevated inline card with a subtle `1px` perimeter and a dedicated `3px` left accent strip.
///
/// Uses an inner strip instead of GPUI's `border_l_4().border_color(...)` so the perimeter
/// retains `border_subtle` while only the left bar carries the semantic accent color.
#[must_use]
pub fn accent_card(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    accent_hex: u32,
    body: impl IntoElement,
) -> ObservedElement<Stateful<Div>> {
    div()
        .id(id)
        .test_support()
        .rounded(px(ISLAND_RADIUS))
        .bg(color(p.bg_elevated))
        .border_1()
        .border_color(color(p.border_subtle))
        .overflow_hidden()
        .flex()
        .flex_row()
        .child(div().w(px(3.)).flex_shrink_0().bg(color(accent_hex)))
        .child(div().flex_1().min_w_0().child(body))
}

/// Elevated floating command/modal overlay card.
#[must_use]
pub fn overlay_card(
    id: impl Into<ElementId>,
    p: QuarkPalette,
    width: f32,
) -> ObservedElement<Stateful<Div>> {
    div()
        .id(id)
        .test_support()
        .w(px(width))
        .rounded(px(OVERLAY_RADIUS))
        .bg(color(p.bg_elevated))
        .border_1()
        .border_color(color(p.border_strong))
        .shadow_lg()
        .flex()
        .flex_col()
        .overflow_hidden()
}
