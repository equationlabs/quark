//! Category content builders for Quark's native Settings Window.

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{Context, Div, ParentElement, StatefulInteractiveElement as _, Styled, div, px};
use quark_core::{
    SidebarPosition, ThemeMode, clamp_font_size, clamp_line_height, clamp_markdown_max_width,
};

use crate::chrome::{self, ButtonTone};
use crate::theme::color;

use super::controls::{
    accent_swatch, section_card, setting_row, stepper, stepper_button, toggle_switch,
};
use super::{SettingsView, parse_hex_rgb};

pub(super) const ACCENT_PRESETS: [(&str, &str); 6] = [
    ("#38BDF8", "Electric Cyan"),
    ("#0284C7", "Ocean Blue"),
    ("#34D399", "Emerald"),
    ("#F59E0B", "Amber"),
    ("#A78BFA", "Violet"),
    ("#FB7185", "Rose"),
];

pub(super) const FONT_PRESETS: [&str; 4] = [
    "FiraCode Nerd Font",
    "JetBrainsMono Nerd Font",
    "CaskaydiaCove Nerd Font",
    "Menlo",
];

impl SettingsView {
    pub(super) fn render_appearance_section(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let is_dark = self.settings.theme == ThemeMode::QuarkDark;
        let is_right = self.settings.sidebar_position == SidebarPosition::Right;
        let current_accent = self.settings.accent.to_ascii_uppercase();

        let theme_control = chrome::segmented_track(p)
            .child(
                chrome::segment_item("settings-theme-dark", p, is_dark)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.theme = ThemeMode::QuarkDark);
                    }))
                    .child(Icon::new(IconName::Moon).size(px(12.)))
                    .child("Quark Dark"),
            )
            .child(
                chrome::segment_item("settings-theme-light", p, !is_dark)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.theme = ThemeMode::QuarkLight);
                    }))
                    .child(Icon::new(IconName::Sun).size(px(12.)))
                    .child("Quark Light"),
            );

        let sidebar_control = chrome::segmented_track(p)
            .child(
                chrome::segment_item("settings-sidebar-left", p, !is_right)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.sidebar_position = SidebarPosition::Left);
                    }))
                    .child("Left"),
            )
            .child(
                chrome::segment_item("settings-sidebar-right", p, is_right)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.sidebar_position = SidebarPosition::Right);
                    }))
                    .child("Right"),
            );

        let swatches = div().flex().items_center().gap_1p5().children(
            ACCENT_PRESETS
                .into_iter()
                .enumerate()
                .map(|(idx, (hex, name))| {
                    let hex_u32 = parse_hex_rgb(hex).unwrap_or(0x38BDF8);
                    let selected = current_accent == hex;
                    accent_swatch(("settings-accent-preset", idx), p, hex_u32, name, selected)
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let next = hex.to_owned();
                            view.accent_error = None;
                            view.accent_input.update(cx, |input, cx| {
                                input.set_value(next.clone(), window, cx);
                            });
                            view.mutate_settings(cx, |s| s.accent = next);
                        }))
                }),
        );

        let custom_accent_row = div()
            .w_full()
            .px_3p5()
            .py_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(color(p.text_primary))
                                    .child("Custom Hex Color"),
                            )
                            .child(div().text_xs().text_color(color(p.text_muted)).child(
                                "Enter any #RRGGBB color. Contrast is adjusted automatically.",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(120.))
                                    .child(Input::new(&self.accent_input).cleanable(false)),
                            )
                            .child(
                                chrome::button("settings-accent-apply", p, ButtonTone::Secondary)
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.apply_custom_accent(window, cx);
                                    }))
                                    .child("Apply"),
                            ),
                    ),
            )
            .when_some(self.accent_error.clone(), |el, err| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(color(p.status_danger))
                        .child(err),
                )
            });

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_card(
                p,
                "Theme & Brand",
                vec![
                    setting_row(
                        p,
                        "Color Theme",
                        "Choose between Warm Carbon (dark) and Warm Paper (light).",
                        theme_control,
                    ),
                    setting_row(
                        p,
                        "Accent Color",
                        "Highlight color used for primary actions and active indicators.",
                        swatches,
                    ),
                    custom_accent_row,
                ],
            ))
            .child(section_card(
                p,
                "Workspace Layout",
                vec![setting_row(
                    p,
                    "Sidebar Position",
                    "Dock the Files, Changes, and PRs sidebar on the left or right edge.",
                    sidebar_control,
                )],
            ))
    }

    pub(super) fn render_typography_section(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let font_size = self.settings.font_size;
        let line_height = self.settings.line_height;
        let md_width = self.settings.markdown_preview_max_width;
        let md_full_width = md_width == 0;
        let current_family = self.settings.font_family.clone();

        let family_row = div()
            .w_full()
            .px_3p5()
            .py_3()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(color(p.text_primary))
                                    .child("Font Family"),
                            )
                            .child(div().text_xs().text_color(color(p.text_muted)).child(
                                "Monospace Nerd Font used in the editor, diffs, and terminal.",
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(210.))
                                    .child(Input::new(&self.font_family_input).cleanable(false)),
                            )
                            .child(
                                chrome::button(
                                    "settings-font-family-apply",
                                    p,
                                    ButtonTone::Secondary,
                                )
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.apply_font_family(window, cx);
                                }))
                                .child("Apply"),
                            ),
                    ),
            )
            .child(div().flex().flex_wrap().gap_1p5().children(
                FONT_PRESETS.into_iter().enumerate().map(|(idx, preset)| {
                    let active = current_family == preset;
                    chrome::button(
                        ("settings-font-preset", idx),
                        p,
                        if active {
                            ButtonTone::Tinted
                        } else {
                            ButtonTone::Secondary
                        },
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        let next = preset.to_owned();
                        view.font_family_input.update(cx, |input, cx| {
                            input.set_value(next.clone(), window, cx);
                        });
                        view.mutate_settings(cx, |s| s.font_family = next);
                    }))
                    .child(preset)
                }),
            ));

        let font_size_control = stepper(
            p,
            "settings-font-size-value",
            format!("{font_size} pt"),
            stepper_button("settings-font-size-dec", p, "−", font_size > 9).on_click(cx.listener(
                |view, _, _, cx| {
                    let next = clamp_font_size(view.settings.font_size.saturating_sub(1));
                    if next != view.settings.font_size {
                        view.mutate_settings(cx, |s| s.font_size = next);
                    }
                },
            )),
            stepper_button("settings-font-size-inc", p, "+", font_size < 28).on_click(cx.listener(
                |view, _, _, cx| {
                    let next = clamp_font_size(view.settings.font_size.saturating_add(1));
                    if next != view.settings.font_size {
                        view.mutate_settings(cx, |s| s.font_size = next);
                    }
                },
            )),
        );

        let line_height_control = stepper(
            p,
            "settings-line-height-value",
            format!("{line_height:.1}"),
            stepper_button("settings-line-height-dec", p, "−", line_height > 1.15).on_click(
                cx.listener(|view, _, _, cx| {
                    let next = clamp_line_height(view.settings.line_height - 0.1);
                    view.mutate_settings(cx, |s| s.line_height = next);
                }),
            ),
            stepper_button("settings-line-height-inc", p, "+", line_height < 2.15).on_click(
                cx.listener(|view, _, _, cx| {
                    let next = clamp_line_height(view.settings.line_height + 0.1);
                    view.mutate_settings(cx, |s| s.line_height = next);
                }),
            ),
        );

        let md_width_control = stepper(
            p,
            "settings-md-width-value",
            format!("{md_width} px"),
            stepper_button("settings-md-width-dec", p, "−", md_width > 480).on_click(cx.listener(
                |view, _, _, cx| {
                    let cur = if view.settings.markdown_preview_max_width == 0 {
                        1000
                    } else {
                        view.settings.markdown_preview_max_width
                    };
                    let next = clamp_markdown_max_width(cur.saturating_sub(50));
                    view.mutate_settings(cx, |s| s.markdown_preview_max_width = next);
                },
            )),
            stepper_button("settings-md-width-inc", p, "+", md_width < 2400).on_click(cx.listener(
                |view, _, _, cx| {
                    let cur = if view.settings.markdown_preview_max_width == 0 {
                        1000
                    } else {
                        view.settings.markdown_preview_max_width
                    };
                    let next = clamp_markdown_max_width(cur.saturating_add(50));
                    view.mutate_settings(cx, |s| s.markdown_preview_max_width = next);
                },
            )),
        );

        let mut preview_rows = vec![setting_row(
            p,
            "Full-Width Markdown Preview",
            "Expand rendered Markdown files across the entire editor pane.",
            toggle_switch(
                "settings-md-full-width",
                p,
                md_full_width,
                "Toggle full-width Markdown preview",
            )
            .on_click(cx.listener(|view, _, _, cx| {
                view.mutate_settings(cx, |s| {
                    s.markdown_preview_max_width = if s.markdown_preview_max_width == 0 {
                        1000
                    } else {
                        0
                    };
                });
            })),
        )];
        if !md_full_width {
            preview_rows.push(setting_row(
                p,
                "Markdown Max Width",
                "Maximum reading column width for rendered Markdown documents.",
                md_width_control,
            ));
        }

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_card(
                p,
                "Code Typography",
                vec![
                    family_row,
                    setting_row(
                        p,
                        "Font Size",
                        "Base size for code, diffs, and the embedded terminal (9–28 pt).",
                        font_size_control,
                    ),
                    setting_row(
                        p,
                        "Font Ligatures",
                        "Enable programming ligatures when supported by your font.",
                        toggle_switch(
                            "settings-font-ligatures",
                            p,
                            self.settings.font_ligatures,
                            "Toggle font ligatures",
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.mutate_settings(cx, |s| s.font_ligatures = !s.font_ligatures);
                        })),
                    ),
                    setting_row(
                        p,
                        "Line Height",
                        "Vertical line spacing multiplier for code and diffs (1.1–2.2).",
                        line_height_control,
                    ),
                ],
            ))
            .child(section_card(p, "Markdown Preview", preview_rows))
    }

    pub(super) fn render_editor_section(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let ed = &self.settings.editor;

        let tab_size_control = chrome::segmented_track(p)
            .child(
                chrome::segment_item("settings-tab-size-2", p, ed.tab_size == 2)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.editor.tab_size = 2);
                    }))
                    .child("2"),
            )
            .child(
                chrome::segment_item("settings-tab-size-4", p, ed.tab_size == 4)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.editor.tab_size = 4);
                    }))
                    .child("4"),
            )
            .child(
                chrome::segment_item("settings-tab-size-8", p, ed.tab_size == 8)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.editor.tab_size = 8);
                    }))
                    .child("8"),
            );

        let indent_style_control = chrome::segmented_track(p)
            .child(
                chrome::segment_item("settings-indent-spaces", p, !ed.use_tabs)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.editor.use_tabs = false);
                    }))
                    .child("Spaces"),
            )
            .child(
                chrome::segment_item("settings-indent-tabs", p, ed.use_tabs)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.mutate_settings(cx, |s| s.editor.use_tabs = true);
                    }))
                    .child("Tabs"),
            );

        div()
            .flex()
            .flex_col()
            .gap_5()
            .child(section_card(
                p,
                "Indentation & Wrapping",
                vec![
                    setting_row(
                        p,
                        "Tab Size",
                        "Number of spaces represented by a single tab stop.",
                        tab_size_control,
                    ),
                    setting_row(
                        p,
                        "Indentation Mode",
                        "Insert spaces or literal tab characters when indenting.",
                        indent_style_control,
                    ),
                    setting_row(
                        p,
                        "Word Wrap",
                        "Soft-wrap long lines to fit inside the editor viewport.",
                        toggle_switch("settings-word-wrap", p, ed.word_wrap, "Toggle word wrap")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.mutate_settings(cx, |s| {
                                    s.editor.word_wrap = !s.editor.word_wrap;
                                });
                            })),
                    ),
                ],
            ))
            .child(section_card(
                p,
                "Display & Review Overlays",
                vec![
                    setting_row(
                        p,
                        "Relative Line Numbers",
                        "Display line numbers relative to the current cursor line.",
                        toggle_switch(
                            "settings-relative-line-numbers",
                            p,
                            ed.relative_line_numbers,
                            "Toggle relative line numbers",
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.mutate_settings(cx, |s| {
                                s.editor.relative_line_numbers = !s.editor.relative_line_numbers;
                            });
                        })),
                    ),
                    setting_row(
                        p,
                        "Indent Guides",
                        "Render subtle vertical guides aligned with indentation levels.",
                        toggle_switch(
                            "settings-indent-guides",
                            p,
                            ed.indent_guides,
                            "Toggle indent guides",
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.mutate_settings(cx, |s| {
                                s.editor.indent_guides = !s.editor.indent_guides;
                            });
                        })),
                    ),
                    setting_row(
                        p,
                        "Inline PR/MR Comments",
                        "Show active review comment cards directly between lines in the editor.",
                        toggle_switch(
                            "settings-inline-pr-comments",
                            p,
                            ed.inline_pr_comments,
                            "Toggle inline PR/MR comments",
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.mutate_settings(cx, |s| {
                                s.editor.inline_pr_comments = !s.editor.inline_pr_comments;
                            });
                        })),
                    ),
                ],
            ))
    }
}
