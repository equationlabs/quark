//! Quark IDE visual design tokens (`quark-dark` / `quark-light`) and `gpui-kit` theme sync.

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
    let theme = Theme::global_mut(cx);
    theme.mono_font_family = SharedString::from(settings.font_family.clone());
    theme.mono_font_size = px(f32::from(settings.font_size));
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

    use super::{QuarkPalette, parse_hex_rgb};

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
