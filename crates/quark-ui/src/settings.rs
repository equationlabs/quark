//! Native Settings Window for Quark (`Cmd+,`).
//!
//! Replaces raw JSON file editing so all user preferences are viewed and modified
//! exclusively through this native Floating-Islands UI with immediate live updates.

mod controls;
mod sections;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SearchableVec, SelectEvent, SelectState};
use gpui_kit::component::{Icon, IndexPath};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext, Context, Entity, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement as _, Styled, Subscription,
    TestSupportExt as _, Window, div, px,
};
use quark_core::{Settings, normalize_hex_accent};

use crate::chrome::{self, ButtonTone, CONTROL_RADIUS, SHELL_GUTTER};
use crate::theme::{QuarkPalette, color, rgba_color, sync_gpui_theme};
use crate::{CloseActiveTab, CloseWindow, DismissOverlay};

/// Top-level navigation categories in the Settings Window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SettingsCategory {
    #[default]
    Appearance,
    Typography,
    Editor,
}

impl SettingsCategory {
    const ALL: [Self; 3] = [Self::Appearance, Self::Typography, Self::Editor];

    const fn id(self) -> &'static str {
        match self {
            Self::Appearance => "settings-cat-appearance",
            Self::Typography => "settings-cat-typography",
            Self::Editor => "settings-cat-editor",
        }
    }

    fn label(self, locale: quark_core::Locale) -> &'static str {
        let t = &crate::i18n::strings(locale).settings;
        match self {
            Self::Appearance => t.cat_appearance,
            Self::Typography => t.cat_typography,
            Self::Editor => t.cat_editor,
        }
    }

    fn subtitle(self, locale: quark_core::Locale) -> &'static str {
        let t = &crate::i18n::strings(locale).settings;
        match self {
            Self::Appearance => t.cat_appearance_sub,
            Self::Typography => t.cat_typography_sub,
            Self::Editor => t.cat_editor_sub,
        }
    }

    const fn icon(self) -> IconName {
        match self {
            Self::Appearance => IconName::Palette,
            Self::Typography => IconName::Type,
            Self::Editor => IconName::SquareCode,
        }
    }
}

/// Parses a `#RRGGBB` string into `0xRRGGBB`.
pub(super) fn parse_hex_rgb(raw: &str) -> Option<u32> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

/// Standalone native Settings Window view.
pub(crate) struct SettingsView {
    settings: Settings,
    palette: QuarkPalette,
    active_category: SettingsCategory,
    accent_input: Entity<InputState>,
    font_family_select: Entity<SelectState<SearchableVec<SharedString>>>,
    accent_error: Option<String>,
    status_message: Option<(String, bool)>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = crate::current_settings(cx);
        let palette = QuarkPalette::from_settings(&settings);
        sync_gpui_theme(&settings, Some(window), cx);

        let initial_accent = settings.accent.clone();
        let initial_font = settings.font_family.clone();

        let accent_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("#38BDF8");
            state.set_value(initial_accent, window, cx);
            state
        });
        let mut font_items: Vec<SharedString> = sections::FONT_PRESETS
            .iter()
            .map(|&f| SharedString::from(f))
            .collect();
        if !font_items.iter().any(|f| f.as_ref() == initial_font) {
            font_items.insert(0, SharedString::from(initial_font.clone()));
        }
        let initial_font_idx = font_items
            .iter()
            .position(|f| f.as_ref() == initial_font)
            .map(|row| IndexPath::default().row(row));
        let font_family_select = cx.new(|cx| {
            SelectState::new(SearchableVec::new(font_items), initial_font_idx, window, cx)
                .searchable(true)
        });

        let settings_entity = crate::app_settings_entity(cx);
        let mut subscriptions = Vec::new();

        subscriptions.push(
            cx.observe_in(&settings_entity, window, |view, entity, window, cx| {
                let next = entity.read(cx).clone();
                view.settings = next;
                view.palette = QuarkPalette::from_settings(&view.settings);
                sync_gpui_theme(&view.settings, Some(window), cx);
                cx.notify();
            }),
        );

        subscriptions.push(cx.subscribe_in(
            &accent_input,
            window,
            |view, _state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if view.accent_error.is_some() {
                        view.accent_error = None;
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    view.apply_custom_accent(window, cx);
                }
                _ => {}
            },
        ));

        subscriptions.push(cx.subscribe(
            &font_family_select,
            |view, _state, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                if let SelectEvent::Confirm(Some(selected)) = event {
                    let next = selected.to_string();
                    view.mutate_settings(cx, |s| s.font_family = next);
                }
            },
        ));

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);

        window.on_window_should_close(cx, |window, cx| {
            crate::clear_settings_window_handle(window.window_handle(), cx);
            true
        });
        subscriptions.push(cx.observe_window_bounds(window, |_, window, cx| {
            crate::save_window_geometry(quark_core::WindowKind::Settings, window, cx);
        }));

        Self {
            settings,
            palette,
            active_category: SettingsCategory::Appearance,
            accent_input,
            font_family_select,
            accent_error: None,
            status_message: None,
            focus_handle,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn mutate_settings(
        &mut self,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut Settings),
    ) {
        match crate::update_app_settings(cx, mutate) {
            Ok(updated) => {
                self.settings = updated;
                self.palette = QuarkPalette::from_settings(&self.settings);
                self.status_message = None;
            }
            Err(err) => {
                self.status_message = Some((err, true));
            }
        }
        cx.notify();
    }

    pub(super) fn apply_custom_accent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.accent_input.read(cx).value().to_string();
        match normalize_hex_accent(&raw) {
            Some(normalized) => {
                self.accent_error = None;
                self.accent_input.update(cx, |input, cx| {
                    input.set_value(normalized.clone(), window, cx);
                });
                self.mutate_settings(cx, |s| s.accent = normalized);
            }
            None => {
                let msg = crate::i18n::strings(self.settings.locale)
                    .settings
                    .invalid_hex_error;
                self.accent_error = Some(String::from(msg));
                cx.notify();
            }
        }
    }

    fn reset_to_defaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = Settings::default();
        self.accent_error = None;
        let default_accent = defaults.accent.clone();
        let default_font = SharedString::from(defaults.font_family.clone());
        self.accent_input.update(cx, |input, cx| {
            input.set_value(default_accent, window, cx);
        });
        self.font_family_select.update(cx, |select, cx| {
            select.set_selected_value(&default_font, window, cx);
        });

        match crate::update_app_settings(cx, |s| *s = defaults) {
            Ok(updated) => {
                let msg = crate::i18n::strings(updated.locale)
                    .settings
                    .defaults_restored;
                self.settings = updated;
                self.palette = QuarkPalette::from_settings(&self.settings);
                self.status_message = Some((String::from(msg), false));
            }
            Err(err) => {
                self.status_message = Some((err, true));
            }
        }
        cx.notify();
    }

    fn close_self(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::clear_settings_window_handle(window.window_handle(), cx);
        window.remove_window();
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let locale = self.settings.locale;
        let t = &crate::i18n::strings(locale).settings;
        let active = self.active_category;

        let sidebar = chrome::island(p, p.bg_surface)
            .w(px(204.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .p_3()
            .gap_3()
            .child(
                div()
                    .px_1p5()
                    .pb_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Settings)
                            .size(px(15.))
                            .text_color(color(p.accent_brand)),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(t.header),
                    ),
            )
            .child(div().flex_1().flex().flex_col().gap_1().children(
                SettingsCategory::ALL.into_iter().map(|cat| {
                    let is_active = cat == active;
                    div()
                        .id(cat.id())
                        .test_support()
                        .aria_label(cat.label(locale))
                        .w_full()
                        .px_2p5()
                        .py_2()
                        .rounded(px(CONTROL_RADIUS))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .font_weight(if is_active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .border_1()
                        .bg(if is_active {
                            rgba_color(p.accent_tint)
                        } else {
                            rgba_color(0x0000_0000)
                        })
                        .border_color(if is_active {
                            rgba_color(p.accent_border)
                        } else {
                            rgba_color(0x0000_0000)
                        })
                        .text_color(if is_active {
                            color(p.accent_brand)
                        } else {
                            color(p.text_secondary)
                        })
                        .hover(move |s| {
                            if is_active {
                                s
                            } else {
                                s.bg(color(p.bg_hover)).text_color(color(p.text_primary))
                            }
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.active_category = cat;
                            view.status_message = None;
                            cx.notify();
                        }))
                        .child(Icon::new(cat.icon()).size(px(14.)))
                        .child(cat.label(locale))
                }),
            ))
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(color(p.border_subtle))
                    .child(
                        chrome::button("settings-reset-defaults", p, ButtonTone::Ghost)
                            .w_full()
                            .aria_label(t.reset_defaults)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.reset_to_defaults(window, cx);
                            }))
                            .child(Icon::new(IconName::Undo).size(px(12.)))
                            .child(t.reset_defaults),
                    ),
            );

        let body = match active {
            SettingsCategory::Appearance => self.render_appearance_section(cx),
            SettingsCategory::Typography => self.render_typography_section(cx),
            SettingsCategory::Editor => self.render_editor_section(cx),
        };

        let content = chrome::island(p, p.bg_canvas)
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .px_6()
                    .pt_5()
                    .pb_3p5()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(active.label(locale)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(active.subtitle(locale)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px_6()
                    .py_5()
                    .child(body),
            )
            .when_some(self.status_message.clone(), |el, (msg, is_error)| {
                let text_col = if is_error {
                    p.status_danger
                } else {
                    p.status_success
                };
                el.child(
                    div()
                        .px_6()
                        .py_2()
                        .border_t_1()
                        .border_color(color(p.border_subtle))
                        .bg(color(p.bg_surface))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(text_col))
                        .child(SharedString::from(msg)),
                )
            });

        div()
            .track_focus(&self.focus_handle)
            .size_full()
            .p(px(SHELL_GUTTER))
            .gap(px(SHELL_GUTTER))
            .flex()
            .flex_row()
            .bg(color(p.bg_shell))
            .on_action(cx.listener(|view, _: &CloseWindow, window, cx| {
                view.close_self(window, cx);
            }))
            .on_action(cx.listener(|view, _: &CloseActiveTab, window, cx| {
                view.close_self(window, cx);
            }))
            .on_action(cx.listener(|view, _: &DismissOverlay, window, cx| {
                view.close_self(window, cx);
            }))
            .child(sidebar)
            .child(content)
    }
}
