//! Quark visual design tokens (`quark-dark` / `quark-light`) and `gpui-kit` theme sync.

use std::sync::Arc;

use gpui_kit::component::highlighter::{HighlightTheme, HighlightThemeStyle};
use gpui_kit::component::theme::{Theme, ThemeMode as GpuiThemeMode};
use gpui_kit::{App, Hsla, Rgba, SharedString, Window, px, rgb, rgba};
use quark_core::{Settings, ThemeMode};

/// Semantic color tokens from `docs/visual_design_spec.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuarkPalette {
    pub bg_canvas: u32,
    pub bg_surface: u32,
    pub bg_elevated: u32,
    pub border_subtle: u32,
    pub text_primary: u32,
    pub text_muted: u32,
    pub accent_brand: u32,
    pub diff_add_bg: u32,
    pub diff_add_fg: u32,
    pub diff_del_bg: u32,
    pub diff_del_fg: u32,
    pub pr_unresolved: u32,
}

impl QuarkPalette {
    /// Default dark palette (`quark-dark`).
    #[must_use]
    pub const fn dark() -> Self {
        Self {
            bg_canvas: 0x13151A,
            bg_surface: 0x181B22,
            bg_elevated: 0x1E222B,
            border_subtle: 0x272C36,
            text_primary: 0xE6EAF2,
            text_muted: 0x8B94A6,
            accent_brand: 0x38BDF8,
            diff_add_bg: 0x3FB95024,
            diff_add_fg: 0x3FB950,
            diff_del_bg: 0xF8514924,
            diff_del_fg: 0xF85149,
            pr_unresolved: 0xE3B341,
        }
    }

    /// Light palette (`quark-light`).
    #[must_use]
    pub const fn light() -> Self {
        Self {
            bg_canvas: 0xFAFAFB,
            bg_surface: 0xF2F4F7,
            bg_elevated: 0xFFFFFF,
            border_subtle: 0xE2E6EE,
            text_primary: 0x1A1D24,
            text_muted: 0x5B6475,
            accent_brand: 0x0284C7,
            diff_add_bg: 0xDAFBE1FF,
            diff_add_fg: 0x1A7F37,
            diff_del_bg: 0xFFEBE9FF,
            diff_del_fg: 0xCF222E,
            pr_unresolved: 0xBF8700,
        }
    }

    /// Builds a palette from user `Settings`, applying custom `#RRGGBB` accent if valid.
    #[must_use]
    pub fn from_settings(settings: &Settings) -> Self {
        let mut palette = match settings.theme {
            ThemeMode::QuarkDark => Self::dark(),
            ThemeMode::QuarkLight => Self::light(),
        };
        if let Some(custom_accent) = parse_hex_rgb(&settings.accent) {
            palette.accent_brand = custom_accent;
        }
        palette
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

/// Synchronizes `gpui-kit`'s global dark/light mode with Quark `Settings`.
pub fn sync_gpui_theme(settings: &Settings, window: Option<&mut Window>, cx: &mut App) {
    let mode = match settings.theme {
        ThemeMode::QuarkDark => GpuiThemeMode::Dark,
        ThemeMode::QuarkLight => GpuiThemeMode::Light,
    };
    Theme::change(mode, window, cx);
    let highlight_theme = build_highlight_theme(settings.theme);
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = SharedString::from(settings.font_family.clone());
    theme.mono_font_size = px(f32::from(settings.font_size));
    theme.highlight_theme = highlight_theme;
}

const DARK_SYNTAX_JSON: &str = r##"{
  "editor.background": "#13151a",
  "editor.foreground": "#e6eaf2",
  "editor.active_line.background": "#1e222b",
  "editor.line_number": "#5c6475",
  "editor.active_line_number": "#e6eaf2",
  "syntax": {
    "attribute": { "color": "#e3b341" },
    "boolean": { "color": "#f78166" },
    "comment": { "color": "#6e778a", "font_style": "italic" },
    "comment.doc": { "color": "#8b94a6", "font_style": "italic" },
    "constant": { "color": "#79c0ff" },
    "constructor": { "color": "#ffa657" },
    "embedded": { "color": "#e6eaf2" },
    "emphasis": { "color": "#e6eaf2", "font_style": "italic" },
    "emphasis.strong": { "color": "#e6eaf2", "font_weight": 700 },
    "enum": { "color": "#ffa657" },
    "function": { "color": "#d2a8ff" },
    "hint": { "color": "#8b94a6", "font_style": "italic" },
    "keyword": { "color": "#ff7b72" },
    "label": { "color": "#79c0ff" },
    "link_text": { "color": "#38bdf8" },
    "link_uri": { "color": "#79c0ff", "font_style": "italic" },
    "number": { "color": "#79c0ff" },
    "operator": { "color": "#8b94a6" },
    "predictive": { "color": "#6e778a", "font_style": "italic" },
    "preproc": { "color": "#ff7b72" },
    "primary": { "color": "#e6eaf2" },
    "property": { "color": "#79c0ff" },
    "punctuation": { "color": "#8b94a6" },
    "punctuation.bracket": { "color": "#a5b0c2" },
    "punctuation.delimiter": { "color": "#8b94a6" },
    "punctuation.list_marker": { "color": "#38bdf8" },
    "punctuation.special": { "color": "#ff7b72" },
    "string": { "color": "#a5d6ff" },
    "string.escape": { "color": "#7ee787" },
    "string.regex": { "color": "#7ee787" },
    "string.special": { "color": "#79c0ff" },
    "string.special.symbol": { "color": "#ffa657" },
    "tag": { "color": "#7ee787" },
    "tag.doctype": { "color": "#8b94a6" },
    "text.code.span": { "color": "#7ee787" },
    "text.literal": { "color": "#a5d6ff" },
    "title": { "color": "#38bdf8", "font_weight": 700 },
    "type": { "color": "#ffa657" },
    "variable": { "color": "#e6eaf2" },
    "variable.special": { "color": "#79c0ff" },
    "variant": { "color": "#ffa657" }
  }
}"##;

const LIGHT_SYNTAX_JSON: &str = r##"{
  "editor.background": "#fafafb",
  "editor.foreground": "#1a1d24",
  "editor.active_line.background": "#f2f4f7",
  "editor.line_number": "#8b94a6",
  "editor.active_line_number": "#1a1d24",
  "syntax": {
    "attribute": { "color": "#9a6700" },
    "boolean": { "color": "#cf222e" },
    "comment": { "color": "#6e7781", "font_style": "italic" },
    "comment.doc": { "color": "#57606a", "font_style": "italic" },
    "constant": { "color": "#0550ae" },
    "constructor": { "color": "#953800" },
    "embedded": { "color": "#1a1d24" },
    "emphasis": { "color": "#1a1d24", "font_style": "italic" },
    "emphasis.strong": { "color": "#1a1d24", "font_weight": 700 },
    "enum": { "color": "#953800" },
    "function": { "color": "#8250df" },
    "hint": { "color": "#5b6475", "font_style": "italic" },
    "keyword": { "color": "#cf222e" },
    "label": { "color": "#0550ae" },
    "link_text": { "color": "#0284c7" },
    "link_uri": { "color": "#0969da", "font_style": "italic" },
    "number": { "color": "#0550ae" },
    "operator": { "color": "#5b6475" },
    "predictive": { "color": "#8b94a6", "font_style": "italic" },
    "preproc": { "color": "#cf222e" },
    "primary": { "color": "#1a1d24" },
    "property": { "color": "#0550ae" },
    "punctuation": { "color": "#5b6475" },
    "punctuation.bracket": { "color": "#424a53" },
    "punctuation.delimiter": { "color": "#5b6475" },
    "punctuation.list_marker": { "color": "#0284c7" },
    "punctuation.special": { "color": "#cf222e" },
    "string": { "color": "#0a3069" },
    "string.escape": { "color": "#116329" },
    "string.regex": { "color": "#116329" },
    "string.special": { "color": "#0550ae" },
    "string.special.symbol": { "color": "#953800" },
    "tag": { "color": "#116329" },
    "tag.doctype": { "color": "#5b6475" },
    "text.code.span": { "color": "#116329" },
    "text.literal": { "color": "#0a3069" },
    "title": { "color": "#0284c7", "font_weight": 700 },
    "type": { "color": "#953800" },
    "variable": { "color": "#1a1d24" },
    "variable.special": { "color": "#0550ae" },
    "variant": { "color": "#953800" }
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

    use super::{QuarkPalette, build_highlight_theme, parse_hex_rgb};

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
    fn dark_and_light_palettes_match_design_spec() {
        let dark = QuarkPalette::dark();
        assert_eq!(dark.bg_canvas, 0x13151A);
        assert_eq!(dark.accent_brand, 0x38BDF8);

        let light = QuarkPalette::light();
        assert_eq!(light.bg_canvas, 0xFAFAFB);
        assert_eq!(light.accent_brand, 0x0284C7);
    }

    #[test]
    fn custom_accent_overrides_default_when_valid() {
        let settings = Settings {
            theme: ThemeMode::QuarkLight,
            accent: "#FF5500".to_owned(),
            ..Default::default()
        };
        let palette = QuarkPalette::from_settings(&settings);
        assert_eq!(palette.bg_canvas, 0xFAFAFB);
        assert_eq!(palette.accent_brand, 0xFF5500);

        assert_eq!(parse_hex_rgb("invalid"), None);
        assert_eq!(parse_hex_rgb("#123"), None);
    }
}
