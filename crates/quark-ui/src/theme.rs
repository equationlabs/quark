//! Quark visual design tokens (`quark-dark` / `quark-light`) and `gpui-kit` theme sync.

use std::sync::Arc;

use gpui_kit::component::highlighter::{HighlightTheme, HighlightThemeStyle};
use gpui_kit::component::theme::{Theme, ThemeMode as GpuiThemeMode};
use gpui_kit::{App, Hsla, Rgba, SharedString, Window, px, rgb, rgba};
use quark_core::{Settings, ThemeMode};

const DARK_INK: u32 = 0x0C0C0E;
const LIGHT_INK: u32 = 0xFCFAF6;

/// Semantic color tokens from `docs/internal/visual_design_spec.md` (`v0.18.0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuarkPalette {
    /// Outer shell frame behind Floating Islands, Titlebar, and Status Bar.
    pub bg_shell: u32,
    /// Primary reading canvas for Editor, Diff Viewer, and Terminal islands.
    pub bg_canvas: u32,
    /// Secondary chrome surface for Sidebar island, tab bars, and panel headers.
    pub bg_surface: u32,
    /// Elevated surface for inline comment cards, overlays, inputs, and active pills.
    pub bg_elevated: u32,
    /// Unified hover background for interactive rows, tabs, and ghost controls.
    pub bg_hover: u32,
    /// Active/selected row and pressed surface background.
    pub bg_active: u32,
    /// Hairline `1px` perimeter around islands, cards, and internal dividers.
    pub border_subtle: u32,
    /// Emphasized border for hovered controls, segmented tracks, and modal frames.
    pub border_strong: u32,
    /// Primary code and UI text.
    pub text_primary: u32,
    /// Secondary UI labels, branch names, and file paths.
    pub text_secondary: u32,
    /// Line numbers, metadata, shortcut hints, and inactive icons.
    pub text_muted: u32,
    /// Brand accent (`0xRRGGBB`, overridable via `settings.json`).
    pub accent_brand: u32,
    /// Contrasting foreground ink for text/icons placed on `accent_brand`.
    pub accent_fg: u32,
    /// Translucent tint derived from `accent_brand` (`0xRRGGBBAA`).
    pub accent_tint: u32,
    /// Translucent border derived from `accent_brand` (`0xRRGGBBAA`).
    pub accent_border: u32,
    /// Added diff line background (`0xRRGGBBAA`).
    pub diff_add_bg: u32,
    /// Added diff indicator & gutter foreground.
    pub diff_add_fg: u32,
    /// Removed diff line background (`0xRRGGBBAA`).
    pub diff_del_bg: u32,
    /// Removed diff indicator & gutter foreground.
    pub diff_del_fg: u32,
    /// Unresolved GitHub PR thread accent & badge color.
    pub pr_unresolved: u32,
    /// Semantic success foreground (resolved threads, passing CI, Approve).
    pub status_success: u32,
    /// Semantic warning foreground (pending checks, unresolved counts).
    pub status_warning: u32,
    /// Semantic danger foreground (failing CI, Request Changes, errors).
    pub status_danger: u32,
    /// Backdrop scrim behind modal overlays (`0xRRGGBBAA`).
    pub overlay_scrim: u32,
}

impl QuarkPalette {
    /// Default dark palette (`quark-dark`, Warm Carbon + Electric Cyan).
    #[must_use]
    pub const fn dark() -> Self {
        let accent = 0x38BDF8;
        Self {
            bg_shell: 0x0C0C0E,
            bg_canvas: 0x141416,
            bg_surface: 0x19191C,
            bg_elevated: 0x212125,
            bg_hover: 0x28282E,
            bg_active: 0x2F2F37,
            border_subtle: 0x28282E,
            border_strong: 0x3A3A43,
            text_primary: 0xEDEBE6,
            text_secondary: 0xB4B1A9,
            text_muted: 0x7E7B74,
            accent_brand: accent,
            accent_fg: DARK_INK,
            accent_tint: with_alpha(accent, 0x24),
            accent_border: with_alpha(accent, 0x59),
            diff_add_bg: 0x2EA04322,
            diff_add_fg: 0x4ADE80,
            diff_del_bg: 0xF8514922,
            diff_del_fg: 0xFB7185,
            pr_unresolved: 0xF59E0B,
            status_success: 0x34D399,
            status_warning: 0xF59E0B,
            status_danger: 0xF87171,
            overlay_scrim: 0x08080AA6,
        }
    }

    /// Light palette (`quark-light`, Warm Paper + Electric Cyan).
    #[must_use]
    pub const fn light() -> Self {
        let accent = 0x0284C7;
        Self {
            bg_shell: 0xEAE7E0,
            bg_canvas: 0xFCFAF6,
            bg_surface: 0xF4F1EB,
            bg_elevated: 0xFFFFFF,
            bg_hover: 0xEAE6DD,
            bg_active: 0xE1DCD1,
            border_subtle: 0xDFDBD1,
            border_strong: 0xC7C1B4,
            text_primary: 0x1C1B18,
            text_secondary: 0x4A473F,
            text_muted: 0x757065,
            accent_brand: accent,
            accent_fg: LIGHT_INK,
            accent_tint: with_alpha(accent, 0x1A),
            accent_border: with_alpha(accent, 0x4D),
            diff_add_bg: 0xDCFCE7CC,
            diff_add_fg: 0x15803D,
            diff_del_bg: 0xFFE4E6CC,
            diff_del_fg: 0xBE123C,
            pr_unresolved: 0xB45309,
            status_success: 0x15803D,
            status_warning: 0xB45309,
            status_danger: 0xBE123C,
            overlay_scrim: 0x1C1B1859,
        }
    }

    /// Builds a palette from user `Settings`, applying custom `#RRGGBB` accent if valid.
    #[must_use]
    pub fn from_settings(settings: &Settings) -> Self {
        let is_dark = matches!(settings.theme, ThemeMode::QuarkDark);
        let mut palette = if is_dark { Self::dark() } else { Self::light() };
        if let Some(custom_accent) = parse_hex_rgb(&settings.accent) {
            palette.accent_brand = custom_accent;
            palette.accent_fg = contrasting_foreground(custom_accent);
            palette.accent_tint = with_alpha(custom_accent, if is_dark { 0x24 } else { 0x1A });
            palette.accent_border = with_alpha(custom_accent, if is_dark { 0x59 } else { 0x4D });
        }
        palette
    }
}

/// Combines a `0xRRGGBB` color and an 8-bit alpha channel into `0xRRGGBBAA`.
#[must_use]
pub const fn with_alpha(hex: u32, alpha: u8) -> u32 {
    ((hex & 0x00FF_FFFF) << 8) | (alpha as u32)
}

/// Computes a high-contrast foreground (`DARK_INK` vs `LIGHT_INK`) for any `0xRRGGBB` fill
/// using WCAG 2.1 relative luminance.
#[must_use]
pub fn contrasting_foreground(hex: u32) -> u32 {
    let r = linearize_channel(((hex >> 16) & 0xFF) as f64 / 255.0);
    let g = linearize_channel(((hex >> 8) & 0xFF) as f64 / 255.0);
    let b = linearize_channel((hex & 0xFF) as f64 / 255.0);
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    if luminance > 0.32 {
        DARK_INK
    } else {
        LIGHT_INK
    }
}

fn linearize_channel(channel: f64) -> f64 {
    if channel <= 0.03928 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts a `0xRRGGBB` integer into a GPUI `Rgba`.
#[must_use]
pub fn color(hex: u32) -> Rgba {
    rgb(hex)
}

/// Converts a `0xRRGGBBAA` integer into a GPUI `Rgba`.
#[must_use]
pub fn rgba_color(hex: u32) -> Rgba {
    rgba(hex)
}

/// Converts a `0xRRGGBB` integer into a GPUI `Hsla`.
#[must_use]
pub fn hsla_color(hex: u32) -> Hsla {
    rgb(hex).into()
}

/// Converts a `0xRRGGBBAA` integer into a GPUI `Hsla`.
#[must_use]
pub fn hsla_rgba(hex: u32) -> Hsla {
    rgba(hex).into()
}

/// Synchronizes `gpui-kit`'s global dark/light mode, colors, radii, fonts, and syntax theme
/// with Quark `Settings` via the drift-free `Theme::update` write path.
pub fn sync_gpui_theme(settings: &Settings, window: Option<&mut Window>, cx: &mut App) {
    let mode = match settings.theme {
        ThemeMode::QuarkDark => GpuiThemeMode::Dark,
        ThemeMode::QuarkLight => GpuiThemeMode::Light,
    };
    let palette = QuarkPalette::from_settings(settings);
    let highlight_theme = build_highlight_theme(settings.theme);

    Theme::change(mode, window, cx);
    Theme::update(cx, |theme| {
        theme.mono_font_family = SharedString::from(settings.font_family.clone());
        theme.mono_font_size = px(f32::from(settings.font_size));
        theme.highlight_theme = highlight_theme;
        theme.radius = px(6.);
        theme.radius_lg = px(10.);
        theme.focus_ring = false;

        let c = &mut theme.colors;
        c.background = hsla_color(palette.bg_canvas);
        c.foreground = hsla_color(palette.text_primary);
        c.muted = hsla_color(palette.bg_surface);
        c.muted_foreground = hsla_color(palette.text_muted);
        c.border = hsla_color(palette.border_subtle);
        c.input = hsla_color(palette.border_strong);
        c.ring = hsla_color(palette.accent_brand);
        c.caret = hsla_color(palette.accent_brand);
        c.selection = hsla_rgba(palette.accent_tint);

        c.accent = hsla_color(palette.bg_hover);
        c.accent_foreground = hsla_color(palette.text_primary);

        c.primary = hsla_color(palette.accent_brand);
        c.primary_foreground = hsla_color(palette.accent_fg);
        c.primary_hover = hsla_color(palette.accent_brand);
        c.primary_active = hsla_color(palette.accent_brand);

        c.secondary = hsla_color(palette.bg_elevated);
        c.secondary_foreground = hsla_color(palette.text_primary);
        c.secondary_hover = hsla_color(palette.bg_hover);
        c.secondary_active = hsla_color(palette.bg_active);

        c.popover = hsla_color(palette.bg_elevated);
        c.popover_foreground = hsla_color(palette.text_primary);

        c.link = hsla_color(palette.accent_brand);
        c.link_hover = hsla_color(palette.accent_brand);
        c.link_active = hsla_color(palette.accent_brand);

        c.list = hsla_color(palette.bg_surface);
        c.list_hover = hsla_color(palette.bg_hover);
        c.list_active = hsla_color(palette.bg_active);
        c.list_active_border = hsla_color(palette.accent_brand);
        c.list_head = hsla_color(palette.bg_surface);

        c.sidebar = hsla_color(palette.bg_surface);
        c.sidebar_foreground = hsla_color(palette.text_primary);
        c.sidebar_border = hsla_color(palette.border_subtle);
        c.sidebar_accent = hsla_color(palette.bg_hover);
        c.sidebar_accent_foreground = hsla_color(palette.text_primary);
        c.sidebar_primary = hsla_color(palette.accent_brand);
        c.sidebar_primary_foreground = hsla_color(palette.accent_fg);

        c.title_bar = hsla_color(palette.bg_shell);
        c.title_bar_border = hsla_color(palette.border_subtle);
        c.status_bar = hsla_color(palette.bg_shell);
        c.status_bar_border = hsla_color(palette.border_subtle);

        c.scrollbar = hsla_rgba(with_alpha(palette.bg_surface, 0x00));
        c.scrollbar_thumb = hsla_rgba(with_alpha(palette.text_muted, 0x4D));
        c.scrollbar_thumb_hover = hsla_rgba(with_alpha(palette.text_muted, 0x80));

        c.danger = hsla_color(palette.status_danger);
        c.warning = hsla_color(palette.status_warning);
        c.success = hsla_color(palette.status_success);
        c.overlay = hsla_rgba(palette.overlay_scrim);
    });
}

const DARK_SYNTAX_JSON: &str = r##"{
  "editor.background": "#141416",
  "editor.foreground": "#edebe6",
  "editor.active_line.background": "#1e1e22",
  "editor.line_number": "#5c5953",
  "editor.active_line_number": "#edebe6",
  "syntax": {
    "attribute": { "color": "#e5b567" },
    "boolean": { "color": "#d89cf6" },
    "comment": { "color": "#6e6b64", "font_style": "italic" },
    "comment.doc": { "color": "#8a867d", "font_style": "italic" },
    "constant": { "color": "#d89cf6" },
    "constructor": { "color": "#e5b567" },
    "embedded": { "color": "#edebe6" },
    "emphasis": { "color": "#edebe6", "font_style": "italic" },
    "emphasis.strong": { "color": "#edebe6", "font_weight": 700 },
    "enum": { "color": "#e5b567" },
    "function": { "color": "#67c6f4" },
    "hint": { "color": "#8a867d", "font_style": "italic" },
    "keyword": { "color": "#f08a6c" },
    "label": { "color": "#80cbc4" },
    "link_text": { "color": "#38bdf8" },
    "link_uri": { "color": "#67c6f4", "font_style": "italic" },
    "number": { "color": "#d89cf6" },
    "operator": { "color": "#9a968e" },
    "predictive": { "color": "#6e6b64", "font_style": "italic" },
    "preproc": { "color": "#f08a6c" },
    "primary": { "color": "#edebe6" },
    "property": { "color": "#80cbc4" },
    "punctuation": { "color": "#9a968e" },
    "punctuation.bracket": { "color": "#b4b1a9" },
    "punctuation.delimiter": { "color": "#9a968e" },
    "punctuation.list_marker": { "color": "#38bdf8" },
    "punctuation.special": { "color": "#f08a6c" },
    "string": { "color": "#95c78a" },
    "string.escape": { "color": "#e5b567" },
    "string.regex": { "color": "#80cbc4" },
    "string.special": { "color": "#80cbc4" },
    "string.special.symbol": { "color": "#e5b567" },
    "tag": { "color": "#f08a6c" },
    "tag.doctype": { "color": "#8a867d" },
    "text.code.span": { "color": "#95c78a" },
    "text.literal": { "color": "#95c78a" },
    "title": { "color": "#38bdf8", "font_weight": 700 },
    "type": { "color": "#e5b567" },
    "variable": { "color": "#edebe6" },
    "variable.special": { "color": "#80cbc4" },
    "variant": { "color": "#e5b567" }
  }
}"##;

const LIGHT_SYNTAX_JSON: &str = r##"{
  "editor.background": "#fcfaf6",
  "editor.foreground": "#1c1b18",
  "editor.active_line.background": "#f2efe8",
  "editor.line_number": "#9a958a",
  "editor.active_line_number": "#1c1b18",
  "syntax": {
    "attribute": { "color": "#9a6310" },
    "boolean": { "color": "#7c3aed" },
    "comment": { "color": "#827d73", "font_style": "italic" },
    "comment.doc": { "color": "#645f56", "font_style": "italic" },
    "constant": { "color": "#7c3aed" },
    "constructor": { "color": "#9a6310" },
    "embedded": { "color": "#1c1b18" },
    "emphasis": { "color": "#1c1b18", "font_style": "italic" },
    "emphasis.strong": { "color": "#1c1b18", "font_weight": 700 },
    "enum": { "color": "#9a6310" },
    "function": { "color": "#0369a1" },
    "hint": { "color": "#757065", "font_style": "italic" },
    "keyword": { "color": "#b8432a" },
    "label": { "color": "#0f766e" },
    "link_text": { "color": "#0284c7" },
    "link_uri": { "color": "#0369a1", "font_style": "italic" },
    "number": { "color": "#7c3aed" },
    "operator": { "color": "#645f56" },
    "predictive": { "color": "#827d73", "font_style": "italic" },
    "preproc": { "color": "#b8432a" },
    "primary": { "color": "#1c1b18" },
    "property": { "color": "#0f766e" },
    "punctuation": { "color": "#645f56" },
    "punctuation.bracket": { "color": "#4a473f" },
    "punctuation.delimiter": { "color": "#645f56" },
    "punctuation.list_marker": { "color": "#0284c7" },
    "punctuation.special": { "color": "#b8432a" },
    "string": { "color": "#2d6a3e" },
    "string.escape": { "color": "#9a6310" },
    "string.regex": { "color": "#0f766e" },
    "string.special": { "color": "#0f766e" },
    "string.special.symbol": { "color": "#9a6310" },
    "tag": { "color": "#b8432a" },
    "tag.doctype": { "color": "#757065" },
    "text.code.span": { "color": "#2d6a3e" },
    "text.literal": { "color": "#2d6a3e" },
    "title": { "color": "#0284c7", "font_weight": 700 },
    "type": { "color": "#9a6310" },
    "variable": { "color": "#1c1b18" },
    "variable.special": { "color": "#0f766e" },
    "variant": { "color": "#9a6310" }
  }
}"##;

/// Builds the Quark syntax highlighting theme for `mode`.
#[must_use]
pub fn build_highlight_theme(mode: ThemeMode) -> Arc<HighlightTheme> {
    let (name, raw_json, fallback) = match mode {
        ThemeMode::QuarkDark => (
            "quark-dark",
            DARK_SYNTAX_JSON,
            HighlightTheme::default_dark(),
        ),
        ThemeMode::QuarkLight => (
            "quark-light",
            LIGHT_SYNTAX_JSON,
            HighlightTheme::default_light(),
        ),
    };

    match serde_json::from_str::<HighlightThemeStyle>(raw_json) {
        Ok(style) => {
            let mut theme = (*fallback).clone();
            theme.name = name.to_owned();
            theme.appearance = match mode {
                ThemeMode::QuarkDark => GpuiThemeMode::Dark,
                ThemeMode::QuarkLight => GpuiThemeMode::Light,
            };
            theme.style = style;
            Arc::new(theme)
        }
        Err(_) => fallback,
    }
}

fn parse_hex_rgb(raw: &str) -> Option<u32> {
    let hex = raw.trim().strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

#[cfg(test)]
mod tests {
    use quark_core::{Settings, ThemeMode};

    use super::{
        DARK_INK, LIGHT_INK, QuarkPalette, build_highlight_theme, contrasting_foreground,
        parse_hex_rgb, with_alpha,
    };

    #[test]
    fn highlight_themes_cover_key_syntax_scopes() {
        for mode in [ThemeMode::QuarkDark, ThemeMode::QuarkLight] {
            let theme = build_highlight_theme(mode);
            for scope in [
                "keyword",
                "property",
                "attribute",
                "string",
                "number",
                "boolean",
                "type",
                "function",
                "variable",
                "tag",
                "title",
                "comment",
                "operator",
                "punctuation.bracket",
            ] {
                assert!(
                    theme.style.syntax.style(scope).is_some(),
                    "missing syntax style for {scope} in {mode:?}"
                );
            }
        }
    }

    #[test]
    fn dark_and_light_palettes_match_warm_carbon_design_spec() {
        let dark = QuarkPalette::dark();
        assert_eq!(dark.bg_shell, 0x0C0C0E);
        assert_eq!(dark.bg_canvas, 0x141416);
        assert_eq!(dark.accent_brand, 0x38BDF8);
        assert_eq!(dark.accent_fg, DARK_INK);

        let light = QuarkPalette::light();
        assert_eq!(light.bg_shell, 0xEAE7E0);
        assert_eq!(light.bg_canvas, 0xFCFAF6);
        assert_eq!(light.accent_brand, 0x0284C7);
        assert_eq!(light.accent_fg, LIGHT_INK);
    }

    #[test]
    fn custom_accent_recomputes_contrast_tint_and_border() {
        let bright_settings = Settings {
            theme: ThemeMode::QuarkDark,
            accent: "#38BDF8".to_owned(),
            ..Default::default()
        };
        let bright_palette = QuarkPalette::from_settings(&bright_settings);
        assert_eq!(bright_palette.accent_fg, DARK_INK);
        assert_eq!(bright_palette.accent_tint, with_alpha(0x38BDF8, 0x24));

        let dark_accent_settings = Settings {
            theme: ThemeMode::QuarkLight,
            accent: "#1E1B4B".to_owned(),
            ..Default::default()
        };
        let dark_accent_palette = QuarkPalette::from_settings(&dark_accent_settings);
        assert_eq!(dark_accent_palette.bg_canvas, 0xFCFAF6);
        assert_eq!(dark_accent_palette.accent_brand, 0x1E1B4B);
        assert_eq!(dark_accent_palette.accent_fg, LIGHT_INK);
        assert_eq!(dark_accent_palette.accent_tint, with_alpha(0x1E1B4B, 0x1A));

        assert_eq!(contrasting_foreground(0xFFFFFF), DARK_INK);
        assert_eq!(contrasting_foreground(0x000000), LIGHT_INK);
        assert_eq!(parse_hex_rgb("invalid"), None);
        assert_eq!(parse_hex_rgb("#123"), None);
    }
}
