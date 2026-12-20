//! Declarative JSON settings (`settings.json`) and hot-reload watcher.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// Supported UI languages for Quark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    #[default]
    En,
    Es,
    It,
    De,
    Fr,
}

impl Locale {
    /// All supported locales in display order.
    pub const ALL: [Self; 5] = [Self::En, Self::Es, Self::It, Self::De, Self::Fr];

    /// ISO 639-1 lowercase language code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Es => "es",
            Self::It => "it",
            Self::De => "de",
            Self::Fr => "fr",
        }
    }

    /// Native display name shown in the Settings language picker.
    #[must_use]
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Es => "Español",
            Self::It => "Italiano",
            Self::De => "Deutsch",
            Self::Fr => "Français",
        }
    }

    /// Maps a POSIX/BCP-47 locale tag (e.g. `"es_ES.UTF-8"`, `"fr-CA"`) to a supported [`Locale`].
    #[must_use]
    pub fn from_system_tag(tag: &str) -> Option<Self> {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            return None;
        }
        let primary = trimmed
            .split(['_', '-', '.', '@'])
            .next()?
            .to_ascii_lowercase();
        match primary.as_str() {
            "en" => Some(Self::En),
            "es" => Some(Self::Es),
            "it" => Some(Self::It),
            "de" => Some(Self::De),
            "fr" => Some(Self::Fr),
            _ => None,
        }
    }

    /// Parses the output of macOS `defaults read -g AppleLanguages`.
    #[must_use]
    pub fn from_apple_languages_output(output: &str) -> Option<Self> {
        for raw in output.split([',', '\n', '(', ')']) {
            let token = raw.trim().trim_matches('"').trim_matches('\'');
            if let Some(locale) = Self::from_system_tag(token) {
                return Some(locale);
            }
        }
        None
    }
}

/// Detects the user's preferred supported [`Locale`] from the OS environment.
/// Falls back to [`Locale::En`] when no supported language is detected.
#[must_use]
pub fn detect_system_locale() -> Locale {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var)
            && let Some(locale) = Locale::from_system_tag(&val)
        {
            return locale;
        }
    }

    #[cfg(target_os = "macos")]
    if let Ok(output) = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        && output.status.success()
        && let Ok(stdout) = std::str::from_utf8(&output.stdout)
        && let Some(locale) = Locale::from_apple_languages_output(stdout)
    {
        return locale;
    }

    Locale::En
}

/// Visual theme mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    /// Deep charcoal dark theme (`#13151A`).
    #[default]
    QuarkDark,
    /// Clean light theme (`#FAFAFB`).
    QuarkLight,
}

/// Position of the 3-view workspace sidebar and activity rail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SidebarPosition {
    /// Right side (Quark default).
    #[default]
    Right,
    /// Left side.
    Left,
}

/// Editor-specific configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    /// Number of spaces per tab stop.
    pub tab_size: usize,
    /// Insert literal tab characters instead of spaces.
    pub use_tabs: bool,
    /// Soft-wrap long lines.
    pub word_wrap: bool,
    /// Show relative line numbers instead of absolute.
    pub relative_line_numbers: bool,
    /// Render vertical indentation guides.
    pub indent_guides: bool,
    /// Show inline PR comment cards between lines in the code editor.
    pub inline_pr_comments: bool,
}

impl Default for EditorSettings {
    fn default() -> Self {
        Self {
            tab_size: 4,
            use_tabs: false,
            word_wrap: false,
            relative_line_numbers: false,
            indent_guides: true,
            inline_pr_comments: true,
        }
    }
}

/// Root user configuration loaded from the native OS config directory (`settings.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Active UI language.
    pub locale: Locale,
    /// Active UI theme.
    pub theme: ThemeMode,
    /// Brand accent hex color (default Electric Cyan `#38BDF8`).
    pub accent: String,
    /// Sidebar + activity rail side.
    pub sidebar_position: SidebarPosition,
    /// Monospace Nerd Font family for code, diff, and terminal.
    pub font_family: String,
    /// Enable programming font ligatures.
    pub font_ligatures: bool,
    /// Base code font size in points.
    pub font_size: u16,
    /// Line-height multiplier for code and diffs.
    pub line_height: f32,
    /// Maximum width in pixels for Markdown preview content (`0` = full width).
    pub markdown_preview_max_width: u16,
    /// Additional self-hosted GitLab hostnames (e.g. `["git.company.internal"]`).
    pub gitlab_hosts: Vec<String>,
    /// Editor behavior settings.
    pub editor: EditorSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            locale: Locale::En,
            theme: ThemeMode::QuarkDark,
            accent: String::from("#38BDF8"),
            sidebar_position: SidebarPosition::Right,
            font_family: String::from("FiraCode Nerd Font"),
            font_ligatures: true,
            font_size: 13,
            line_height: 1.5,
            markdown_preview_max_width: 1000,
            gitlab_hosts: Vec::new(),
            editor: EditorSettings::default(),
        }
    }
}

/// Returns the native OS configuration directory for Quark:
/// - macOS: `~/Library/Application Support/Quark`
/// - Windows: `%LOCALAPPDATA%\Quark`
/// - Linux/other Unix: `$XDG_CONFIG_HOME/quark` or `~/.config/quark`
#[must_use]
pub fn default_config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        resolve_macos_app_dir(std::env::var_os("HOME").map(PathBuf::from))
    }
    #[cfg(target_os = "windows")]
    {
        resolve_windows_app_dir(std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        resolve_xdg_dir(
            std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
            std::env::var_os("HOME").map(PathBuf::from),
            ".config",
        )
    }
}

#[cfg(any(target_os = "macos", test))]
fn resolve_macos_app_dir(home: Option<PathBuf>) -> Option<PathBuf> {
    home.filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("Library/Application Support/Quark"))
}

#[cfg(any(target_os = "windows", test))]
fn resolve_windows_app_dir(local_app_data: Option<PathBuf>) -> Option<PathBuf> {
    local_app_data
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join("Quark"))
}

#[cfg(any(not(any(target_os = "macos", target_os = "windows")), test))]
fn resolve_xdg_dir(
    xdg_home: Option<PathBuf>,
    home: Option<PathBuf>,
    fallback_dir: &str,
) -> Option<PathBuf> {
    if let Some(xdg) = xdg_home.filter(|p| !p.as_os_str().is_empty()) {
        return Some(xdg.join("quark"));
    }
    home.filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.join(fallback_dir).join("quark"))
}

impl Settings {
    /// Returns `<default_config_dir>/settings.json` when the OS config directory is available.
    #[must_use]
    pub fn default_path() -> Option<PathBuf> {
        default_config_dir().map(|dir| dir.join("settings.json"))
    }

    /// Loads settings from `path`, returning `Settings::default()` if the file does not exist.
    pub fn load_from_path(path: &Path) -> Result<Self, CoreError> {
        Self::load_or_detect(path, Locale::En)
    }

    /// Loads settings from `path`, using `fallback_locale` only when the settings file does not exist yet (first launch).
    pub fn load_or_detect(path: &Path, fallback_locale: Locale) -> Result<Self, CoreError> {
        match fs::read_to_string(path) {
            Ok(raw) => Ok(serde_json::from_str(&raw)?),
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(Self {
                locale: fallback_locale,
                ..Self::default()
            }),
            Err(err) => Err(CoreError::Io(err)),
        }
    }

    /// Atomically persists settings to `path` via a temporary sibling file and rename.
    pub fn save_to_path(&self, path: &Path) -> Result<(), CoreError> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.json");
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let tmp = parent.join(format!("{file_name}.tmp.{}.{nanos}", std::process::id()));
        let json = serde_json::to_string_pretty(self)?;
        if let Err(err) = fs::write(&tmp, json) {
            let _ = fs::remove_file(&tmp);
            return Err(CoreError::Io(err));
        }
        if let Err(err) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(CoreError::Io(err));
        }
        Ok(())
    }
}

/// Validates and normalizes a `#RRGGBB` or `RRGGBB` hex accent color to uppercase `#RRGGBB`.
#[must_use]
pub fn normalize_hex_accent(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{}", hex.to_ascii_uppercase()))
}

/// Clamps code/diff/terminal base font size to the supported range (`9..=28` pt).
#[must_use]
pub const fn clamp_font_size(size: u16) -> u16 {
    if size < 9 {
        9
    } else if size > 28 {
        28
    } else {
        size
    }
}

/// Clamps line-height multiplier to `1.1..=2.2`, rounded to one decimal place.
/// Non-finite values fall back to `1.5`.
#[must_use]
pub fn clamp_line_height(lh: f32) -> f32 {
    if !lh.is_finite() {
        return 1.5;
    }
    (lh.clamp(1.1, 2.2) * 10.0).round() / 10.0
}

/// Clamps editor tab size to `1..=8`.
#[must_use]
pub const fn clamp_tab_size(size: usize) -> usize {
    if size < 1 {
        1
    } else if size > 8 {
        8
    } else {
        size
    }
}

/// Clamps Markdown preview max width (`0` = full width, otherwise `480..=2400` px).
#[must_use]
pub const fn clamp_markdown_max_width(width: u16) -> u16 {
    if width == 0 {
        0
    } else if width < 480 {
        480
    } else if width > 2400 {
        2400
    } else {
        width
    }
}

/// Validates and normalizes a self-hosted GitLab hostname (e.g. `https://git.company.internal/` -> `git.company.internal`).
#[must_use]
pub fn normalize_gitlab_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let host = without_scheme.trim_end_matches('/').to_ascii_lowercase();
    if host.is_empty()
        || host.contains('/')
        || host.contains('@')
        || host.contains('?')
        || host.contains('#')
        || host.chars().any(char::is_whitespace)
    {
        return None;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'))
    {
        return None;
    }
    let host_part = host.split(':').next().unwrap_or(&host);
    if host_part.is_empty()
        || host_part.starts_with('.')
        || host_part.ends_with('.')
        || host_part.starts_with('-')
        || host_part.ends_with('-')
        || (!host_part.contains('.') && host_part != "localhost")
    {
        return None;
    }
    Some(host)
}

/// Events emitted by [`SettingsWatcher`] on disk changes.
#[derive(Debug, Clone, PartialEq)]
pub enum SettingsEvent {
    /// Settings file changed and parsed cleanly.
    Reloaded(Settings),
    /// Settings file changed but contained invalid JSON; previous valid settings are kept.
    Invalid {
        /// Human-readable parse error message.
        message: String,
    },
}

/// Watches `settings.json` (via its parent directory to survive atomic renames) and emits hot-reload events.
pub struct SettingsWatcher {
    _watcher: RecommendedWatcher,
    receiver: Receiver<SettingsEvent>,
}

impl SettingsWatcher {
    /// Starts watching `settings_path` for changes, creating its parent directory if missing.
    pub fn new(settings_path: &Path) -> Result<Self, CoreError> {
        let parent = settings_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)?;

        let target_name = settings_path.file_name().map(ToOwned::to_owned);
        let watched_path = settings_path.to_path_buf();
        let (tx, rx) = mpsc::channel();

        let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            let Ok(event) = res else {
                return;
            };

            let touches_target = event.paths.iter().any(|p| {
                p == &watched_path
                    || target_name
                        .as_ref()
                        .is_some_and(|name| p.file_name() == Some(name.as_os_str()))
            });

            if !touches_target {
                return;
            }

            let msg = match Settings::load_from_path(&watched_path) {
                Ok(settings) => SettingsEvent::Reloaded(settings),
                Err(err) => SettingsEvent::Invalid {
                    message: err.to_string(),
                },
            };
            let _ = tx.send(msg);
        })?;

        watcher.watch(parent, RecursiveMode::NonRecursive)?;

        Ok(Self {
            _watcher: watcher,
            receiver: rx,
        })
    }

    /// Returns a reference to the underlying event receiver.
    #[must_use]
    pub const fn receiver(&self) -> &Receiver<SettingsEvent> {
        &self.receiver
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use tempfile::tempdir;

    use super::{Settings, SettingsEvent, SettingsWatcher, SidebarPosition, ThemeMode};

    #[test]
    fn missing_settings_file_returns_defaults() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");

        let loaded = Settings::load_from_path(&path).expect("load missing settings");
        assert_eq!(loaded, Settings::default());
        assert_eq!(loaded.theme, ThemeMode::QuarkDark);
        assert_eq!(loaded.sidebar_position, SidebarPosition::Right);
        assert!(loaded.font_ligatures);
    }

    #[test]
    fn partial_json_fills_missing_fields_with_defaults() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{
                "theme": "quark-light",
                "sidebar_position": "left",
                "editor": { "tab_size": 2 }
            }"#,
        )
        .expect("write partial json");

        let loaded = Settings::load_from_path(&path).expect("load partial settings");
        assert_eq!(loaded.theme, ThemeMode::QuarkLight);
        assert_eq!(loaded.sidebar_position, SidebarPosition::Left);
        assert_eq!(loaded.accent, "#38BDF8");
        assert_eq!(loaded.editor.tab_size, 2);
        assert!(loaded.editor.indent_guides);
    }

    #[test]
    fn invalid_json_returns_error() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        fs::write(&path, "{ not valid json").expect("write invalid json");

        assert!(Settings::load_from_path(&path).is_err());
    }

    #[test]
    fn watcher_emits_reloaded_and_invalid_events() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"font_size": 13}"#).expect("write initial settings");

        let watcher = SettingsWatcher::new(&path).expect("start settings watcher");

        fs::write(&path, r#"{"font_size": 15}"#).expect("update valid settings");
        let mut got_reloaded = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            if let Ok(SettingsEvent::Reloaded(s)) =
                watcher.receiver().recv_timeout(Duration::from_millis(200))
                && s.font_size == 15
            {
                got_reloaded = true;
                break;
            }
        }
        assert!(
            got_reloaded,
            "expected SettingsEvent::Reloaded with font_size 15"
        );

        fs::write(&path, "{ broken").expect("write malformed settings");
        let mut got_invalid = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while std::time::Instant::now() < deadline {
            if let Ok(SettingsEvent::Invalid { .. }) =
                watcher.receiver().recv_timeout(Duration::from_millis(200))
            {
                got_invalid = true;
                break;
            }
        }
        assert!(
            got_invalid,
            "expected SettingsEvent::Invalid on malformed JSON"
        );
    }

    #[test]
    fn markdown_preview_max_width_defaults_and_overrides() {
        let defaults = Settings::default();
        assert_eq!(defaults.markdown_preview_max_width, 1000);

        let custom: Settings =
            serde_json::from_str(r#"{"markdown_preview_max_width": 1200}"#).expect("parse 1200");
        assert_eq!(custom.markdown_preview_max_width, 1200);

        let full_width: Settings =
            serde_json::from_str(r#"{"markdown_preview_max_width": 0}"#).expect("parse 0");
        assert_eq!(full_width.markdown_preview_max_width, 0);
    }

    #[test]
    fn inline_pr_comments_defaults_and_overrides() {
        let defaults = Settings::default();
        assert!(defaults.editor.inline_pr_comments);

        let disabled: Settings =
            serde_json::from_str(r#"{"editor": {"inline_pr_comments": false}}"#)
                .expect("parse inline_pr_comments false");
        assert!(!disabled.editor.inline_pr_comments);
    }

    #[test]
    fn native_config_dir_resolvers_follow_os_conventions() {
        use std::path::PathBuf;

        assert_eq!(
            super::resolve_macos_app_dir(Some(PathBuf::from("/Users/alice"))),
            Some(PathBuf::from(
                "/Users/alice/Library/Application Support/Quark"
            ))
        );
        assert_eq!(super::resolve_macos_app_dir(None), None);

        assert_eq!(
            super::resolve_windows_app_dir(Some(PathBuf::from("C:/Users/alice/AppData/Local"))),
            Some(PathBuf::from("C:/Users/alice/AppData/Local/Quark"))
        );
        assert_eq!(
            super::resolve_xdg_dir(
                Some(PathBuf::from("/custom/config")),
                Some(PathBuf::from("/home/alice")),
                ".config"
            ),
            Some(PathBuf::from("/custom/config/quark"))
        );
        assert_eq!(
            super::resolve_xdg_dir(
                Some(PathBuf::from("")),
                Some(PathBuf::from("/home/alice")),
                ".config"
            ),
            Some(PathBuf::from("/home/alice/.config/quark"))
        );
    }

    #[test]
    fn gitlab_hosts_defaults_empty_and_deserializes() {
        let defaults = Settings::default();
        assert!(defaults.gitlab_hosts.is_empty());

        let parsed: Settings =
            serde_json::from_str(r#"{"gitlab_hosts": ["git.company.internal"]}"#)
                .expect("parse gitlab_hosts");
        assert_eq!(
            parsed.gitlab_hosts,
            vec![String::from("git.company.internal")]
        );
    }

    #[test]
    fn save_to_path_creates_dirs_round_trips_and_overwrites() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("dir").join("settings.json");

        let mut settings = Settings {
            theme: ThemeMode::QuarkLight,
            accent: String::from("#0284C7"),
            sidebar_position: SidebarPosition::Left,
            font_family: String::from("JetBrainsMono Nerd Font"),
            font_ligatures: false,
            font_size: 16,
            line_height: 1.7,
            markdown_preview_max_width: 0,
            gitlab_hosts: vec![String::from("git.company.internal")],
            ..Settings::default()
        };
        settings.editor.tab_size = 2;
        settings.editor.use_tabs = true;
        settings.editor.word_wrap = true;
        settings.editor.relative_line_numbers = true;
        settings.editor.indent_guides = false;
        settings.editor.inline_pr_comments = false;

        settings.save_to_path(&path).expect("save settings");
        let loaded = Settings::load_from_path(&path).expect("reload settings");
        assert_eq!(loaded, settings);

        let defaults = Settings::default();
        defaults.save_to_path(&path).expect("overwrite defaults");
        let reloaded = Settings::load_from_path(&path).expect("reload defaults");
        assert_eq!(reloaded, defaults);
    }

    #[test]
    fn normalization_and_clamping_helpers_handle_edge_cases() {
        assert_eq!(
            super::normalize_hex_accent(" #38bdf8 "),
            Some(String::from("#38BDF8"))
        );
        assert_eq!(
            super::normalize_hex_accent("0284c7"),
            Some(String::from("#0284C7"))
        );
        assert_eq!(super::normalize_hex_accent("#38B"), None);
        assert_eq!(super::normalize_hex_accent("not-hex"), None);
        assert_eq!(super::normalize_hex_accent("#GGGGGG"), None);

        assert_eq!(super::clamp_font_size(2), 9);
        assert_eq!(super::clamp_font_size(14), 14);
        assert_eq!(super::clamp_font_size(64), 28);

        assert_eq!(super::clamp_line_height(f32::NAN), 1.5);
        assert_eq!(super::clamp_line_height(f32::INFINITY), 1.5);
        assert_eq!(super::clamp_line_height(0.8), 1.1);
        assert_eq!(super::clamp_line_height(1.56), 1.6);
        assert_eq!(super::clamp_line_height(3.0), 2.2);

        assert_eq!(super::clamp_tab_size(0), 1);
        assert_eq!(super::clamp_tab_size(4), 4);
        assert_eq!(super::clamp_tab_size(12), 8);

        assert_eq!(super::clamp_markdown_max_width(0), 0);
        assert_eq!(super::clamp_markdown_max_width(200), 480);
        assert_eq!(super::clamp_markdown_max_width(1000), 1000);
        assert_eq!(super::clamp_markdown_max_width(5000), 2400);

        assert_eq!(
            super::normalize_gitlab_host("  https://GIT.Company.Internal/ "),
            Some(String::from("git.company.internal"))
        );
        assert_eq!(
            super::normalize_gitlab_host("http://localhost:8080/"),
            Some(String::from("localhost:8080"))
        );
        assert_eq!(super::normalize_gitlab_host(""), None);
        assert_eq!(super::normalize_gitlab_host("git.co/group"), None);
        assert_eq!(super::normalize_gitlab_host("user@git.company.com"), None);
        assert_eq!(super::normalize_gitlab_host("notahost"), None);
        assert_eq!(super::normalize_gitlab_host("git company.com"), None);
        assert_eq!(super::normalize_gitlab_host("git.company.com?foo=1"), None);
    }

    #[test]
    fn locale_parsing_serde_and_first_launch_detection() {
        use super::Locale;

        for locale in Locale::ALL {
            let json = serde_json::to_string(&locale).expect("serialize locale");
            let parsed: Locale = serde_json::from_str(&json).expect("deserialize locale");
            assert_eq!(parsed, locale);
        }

        assert_eq!(Locale::from_system_tag("es_ES.UTF-8"), Some(Locale::Es));
        assert_eq!(Locale::from_system_tag("fr-CA"), Some(Locale::Fr));
        assert_eq!(Locale::from_system_tag("de_DE@euro"), Some(Locale::De));
        assert_eq!(Locale::from_system_tag("it"), Some(Locale::It));
        assert_eq!(Locale::from_system_tag("en-US"), Some(Locale::En));
        assert_eq!(Locale::from_system_tag("C"), None);
        assert_eq!(Locale::from_system_tag("POSIX"), None);
        assert_eq!(Locale::from_system_tag("ja_JP.UTF-8"), None);
        assert_eq!(Locale::from_system_tag(""), None);

        let apple_output = "(\n    \"ja-JP\",\n    \"es-ES\",\n    \"en-US\"\n)";
        assert_eq!(
            Locale::from_apple_languages_output(apple_output),
            Some(Locale::Es)
        );
        assert_eq!(
            Locale::from_apple_languages_output("(\n    \"ko-KR\"\n)"),
            None
        );

        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");

        let first_launch = Settings::load_or_detect(&path, Locale::Fr).expect("first launch");
        assert_eq!(first_launch.locale, Locale::Fr);

        let saved = Settings {
            locale: Locale::De,
            ..Settings::default()
        };
        saved.save_to_path(&path).expect("save locale");

        let subsequent = Settings::load_or_detect(&path, Locale::Es).expect("subsequent launch");
        assert_eq!(subsequent.locale, Locale::De);
    }
}
