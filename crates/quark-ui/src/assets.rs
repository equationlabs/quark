//! Embedded monochrome language SVG icons and composite GPUI `AssetSource`.

use std::borrow::Cow;
use std::path::Path;

use gpui_kit::assets::{AllAssets, IconName};
use gpui_kit::{AssetSource, Result, SharedString};
use quark_core::ThemeMode;
use quark_forge::ForgeKind;

const ICON_RUST: (&str, &[u8]) = (
    "file_icons/rust.svg",
    include_bytes!("../assets/file_icons/rust.svg"),
);
const ICON_DOCKER: (&str, &[u8]) = (
    "file_icons/docker.svg",
    include_bytes!("../assets/file_icons/docker.svg"),
);
const ICON_TOML: (&str, &[u8]) = (
    "file_icons/toml.svg",
    include_bytes!("../assets/file_icons/toml.svg"),
);
const ICON_YAML: (&str, &[u8]) = (
    "file_icons/yaml.svg",
    include_bytes!("../assets/file_icons/yaml.svg"),
);
const ICON_JSON: (&str, &[u8]) = (
    "file_icons/json.svg",
    include_bytes!("../assets/file_icons/json.svg"),
);
const ICON_TYPESCRIPT: (&str, &[u8]) = (
    "file_icons/typescript.svg",
    include_bytes!("../assets/file_icons/typescript.svg"),
);
const ICON_JAVASCRIPT: (&str, &[u8]) = (
    "file_icons/javascript.svg",
    include_bytes!("../assets/file_icons/javascript.svg"),
);
const ICON_GO: (&str, &[u8]) = (
    "file_icons/go.svg",
    include_bytes!("../assets/file_icons/go.svg"),
);
const ICON_PYTHON: (&str, &[u8]) = (
    "file_icons/python.svg",
    include_bytes!("../assets/file_icons/python.svg"),
);
const ICON_PHP: (&str, &[u8]) = (
    "file_icons/php.svg",
    include_bytes!("../assets/file_icons/php.svg"),
);
const ICON_MARKDOWN: (&str, &[u8]) = (
    "file_icons/markdown.svg",
    include_bytes!("../assets/file_icons/markdown.svg"),
);
const ICON_SHELL: (&str, &[u8]) = (
    "file_icons/shell.svg",
    include_bytes!("../assets/file_icons/shell.svg"),
);

const BRAND_LOGO_DARK: (&str, &[u8]) = (
    "brand/quark_logo.svg",
    include_bytes!("../../../assets/quark_logo.svg"),
);
const BRAND_LOGO_LIGHT: (&str, &[u8]) = (
    "brand/quark_logo_light.svg",
    include_bytes!("../../../assets/quark_logo_light.svg"),
);
const FORGE_GITHUB_DARK: (&str, &[u8]) = (
    "forge/github-dark.svg",
    include_bytes!("../assets/forge/github-dark.svg"),
);
const FORGE_GITHUB_LIGHT: (&str, &[u8]) = (
    "forge/github-light.svg",
    include_bytes!("../assets/forge/github-light.svg"),
);
const FORGE_GITLAB: (&str, &[u8]) = (
    "forge/gitlab.svg",
    include_bytes!("../assets/forge/gitlab.svg"),
);

const CUSTOM_ICONS: &[(&str, &[u8])] = &[
    BRAND_LOGO_DARK,
    BRAND_LOGO_LIGHT,
    FORGE_GITHUB_DARK,
    FORGE_GITHUB_LIGHT,
    FORGE_GITLAB,
    ICON_RUST,
    ICON_DOCKER,
    ICON_TOML,
    ICON_YAML,
    ICON_JSON,
    ICON_TYPESCRIPT,
    ICON_JAVASCRIPT,
    ICON_GO,
    ICON_PYTHON,
    ICON_PHP,
    ICON_MARKDOWN,
    ICON_SHELL,
];

/// Composite asset source serving Quark's custom language icons and `gpui-kit`'s `AllAssets`.
#[derive(Clone, Copy, Debug, Default)]
pub struct QuarkAssets;

/// Returns the embedded SVG asset path for a hosting forge in the active theme.
#[must_use]
pub const fn forge_logo_path(forge: ForgeKind, theme: ThemeMode) -> &'static str {
    match forge {
        ForgeKind::GitHub => match theme {
            ThemeMode::QuarkDark => "forge/github-dark.svg",
            ThemeMode::QuarkLight => "forge/github-light.svg",
        },
        ForgeKind::GitLab => "forge/gitlab.svg",
    }
}

impl AssetSource for QuarkAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        for (icon_path, bytes) in CUSTOM_ICONS {
            if path == *icon_path {
                return Ok(Some(Cow::Borrowed(bytes)));
            }
        }
        AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items: Vec<SharedString> = CUSTOM_ICONS
            .iter()
            .filter(|(icon_path, _)| icon_path.starts_with(path))
            .map(|(icon_path, _)| SharedString::from(*icon_path))
            .collect();
        items.extend(AllAssets.list(path)?);
        Ok(items)
    }
}

/// Resolved icon source for a file-tree entry.
#[derive(Clone, Copy)]
pub enum FileIcon {
    Custom(&'static str),
    Lucide(IconName),
}

/// Maps a file or folder entry to a custom language SVG or Lucide icon.
#[must_use]
pub fn resolve_file_icon(name: &str, path: &Path, is_dir: bool, is_collapsed: bool) -> FileIcon {
    if is_dir {
        return FileIcon::Lucide(if is_collapsed {
            IconName::Folder
        } else {
            IconName::FolderOpen
        });
    }

    if name.starts_with("Dockerfile") || name.starts_with("docker-compose") {
        return FileIcon::Custom(ICON_DOCKER.0);
    }
    if name == "Cargo.lock" || name.ends_with(".lock") {
        return FileIcon::Lucide(IconName::Lock);
    }
    if matches!(name, ".gitignore" | ".gitattributes" | ".gitmodules") {
        return FileIcon::Lucide(IconName::GitBranch);
    }
    if name == "Makefile" {
        return FileIcon::Custom(ICON_SHELL.0);
    }
    if name == "LICENSE" {
        return FileIcon::Lucide(IconName::FileText);
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    match ext.as_deref() {
        Some("rs") => FileIcon::Custom(ICON_RUST.0),
        Some("toml") => FileIcon::Custom(ICON_TOML.0),
        Some("yaml" | "yml") => FileIcon::Custom(ICON_YAML.0),
        Some("json" | "jsonc") => FileIcon::Custom(ICON_JSON.0),
        Some("ts" | "tsx" | "mts" | "cts") => FileIcon::Custom(ICON_TYPESCRIPT.0),
        Some("js" | "jsx" | "mjs" | "cjs") => FileIcon::Custom(ICON_JAVASCRIPT.0),
        Some("go") => FileIcon::Custom(ICON_GO.0),
        Some("py") => FileIcon::Custom(ICON_PYTHON.0),
        Some("php") => FileIcon::Custom(ICON_PHP.0),
        Some("md" | "markdown") => FileIcon::Custom(ICON_MARKDOWN.0),
        Some("sh" | "bash" | "zsh") => FileIcon::Custom(ICON_SHELL.0),
        Some("sql") => FileIcon::Lucide(IconName::Database),
        Some("svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "icns") => {
            FileIcon::Lucide(IconName::FileImage)
        }
        Some("txt" | "log") => FileIcon::Lucide(IconName::FileText),
        _ => FileIcon::Lucide(IconName::File),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{FileIcon, resolve_file_icon};

    #[test]
    fn resolves_custom_language_and_lucide_icons() {
        assert!(matches!(
            resolve_file_icon("lib.rs", Path::new("src/lib.rs"), false, false),
            FileIcon::Custom("file_icons/rust.svg")
        ));
        assert!(matches!(
            resolve_file_icon("Dockerfile", Path::new("Dockerfile"), false, false),
            FileIcon::Custom("file_icons/docker.svg")
        ));
        assert!(matches!(
            resolve_file_icon(
                "docker-compose.yml",
                Path::new("docker-compose.yml"),
                false,
                false
            ),
            FileIcon::Custom("file_icons/docker.svg")
        ));
        assert!(matches!(
            resolve_file_icon("Cargo.toml", Path::new("Cargo.toml"), false, false),
            FileIcon::Custom("file_icons/toml.svg")
        ));
        assert!(matches!(
            resolve_file_icon("Cargo.lock", Path::new("Cargo.lock"), false, false),
            FileIcon::Lucide(_)
        ));
        assert!(matches!(
            resolve_file_icon("src", Path::new("src"), true, true),
            FileIcon::Lucide(_)
        ));
    }

    #[test]
    fn loads_embedded_brand_logos() {
        use gpui_kit::AssetSource as _;

        assert!(
            super::QuarkAssets
                .load("brand/quark_logo.svg")
                .expect("load dark logo")
                .is_some()
        );
        assert!(
            super::QuarkAssets
                .load("brand/quark_logo_light.svg")
                .expect("load light logo")
                .is_some()
        );
    }
}
