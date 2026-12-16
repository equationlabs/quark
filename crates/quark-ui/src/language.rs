//! Language detection for Tree-sitter and safe file reading for the editor.

use std::fs;
use std::path::Path;

/// Maximum file size opened directly in the editor (5 MiB).
pub const MAX_EDITOR_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// Maximum image file size opened in the rich preview (20 MiB).
pub const MAX_IMAGE_FILE_BYTES: u64 = 20 * 1024 * 1024;

/// Supported rich preview kinds for workspace files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    Markdown,
    Svg,
    RasterImage,
}

/// Detected indentation style for an open text buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IndentationInfo {
    pub use_tabs: bool,
    pub width: usize,
}

impl IndentationInfo {
    /// Formats indentation for the status bar (e.g. `Spaces: 4` or `Tabs: 4`).
    #[must_use]
    pub fn label(self) -> String {
        if self.use_tabs {
            format!("Tabs: {}", self.width)
        } else {
            format!("Spaces: {}", self.width)
        }
    }
}

/// Detected language metadata for a file path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanguageInfo {
    /// `gpui-kit` / Tree-sitter language identifier.
    pub id: &'static str,
    /// Human-readable label shown in the status bar.
    pub display_name: &'static str,
}

/// Result of reading a workspace file for editor display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileContent {
    Text(String),
    Image { size_bytes: u64 },
    Binary,
    TooLarge { size_bytes: u64 },
    ReadError(String),
}

/// Detects whether `path` supports a rich preview mode.
#[must_use]
pub fn detect_preview_kind(path: &Path) -> Option<PreviewKind> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    match ext.as_deref() {
        Some("md" | "markdown") => Some(PreviewKind::Markdown),
        Some("svg") => Some(PreviewKind::Svg),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif") => Some(PreviewKind::RasterImage),
        _ => None,
    }
}

/// Detects the Tree-sitter language for `path` by filename or extension.
#[must_use]
pub fn detect_language(path: &Path) -> Option<LanguageInfo> {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_ascii_lowercase);

    if let Some(name) = file_name.as_deref() {
        if name == "dockerfile"
            || name == "containerfile"
            || name.starts_with("dockerfile.")
            || name.starts_with("containerfile.")
        {
            return Some(LanguageInfo {
                id: "bash",
                display_name: "Dockerfile",
            });
        }
        if matches!(name, "makefile" | "gnumakefile" | "justfile") {
            return Some(LanguageInfo {
                id: "make",
                display_name: "Makefile",
            });
        }
        if name == "cmakelists.txt" {
            return Some(LanguageInfo {
                id: "cmake",
                display_name: "CMake",
            });
        }
        if name == "cargo.lock" {
            return Some(LanguageInfo {
                id: "toml",
                display_name: "TOML",
            });
        }
        if matches!(name, "composer.lock" | ".eslintrc" | ".prettierrc") {
            return Some(LanguageInfo {
                id: "json",
                display_name: "JSON",
            });
        }
        if name == ".env" || name.starts_with(".env.") {
            return Some(LanguageInfo {
                id: "bash",
                display_name: "Env",
            });
        }
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    match ext.as_deref() {
        Some("rs") => Some(LanguageInfo {
            id: "rust",
            display_name: "Rust",
        }),
        Some("go") => Some(LanguageInfo {
            id: "go",
            display_name: "Go",
        }),
        Some("ts" | "mts" | "cts") => Some(LanguageInfo {
            id: "typescript",
            display_name: "TypeScript",
        }),
        Some("tsx") => Some(LanguageInfo {
            id: "tsx",
            display_name: "TSX",
        }),
        Some("js" | "mjs" | "cjs" | "jsx") => Some(LanguageInfo {
            id: "javascript",
            display_name: "JavaScript",
        }),
        Some("py") => Some(LanguageInfo {
            id: "python",
            display_name: "Python",
        }),
        Some("php" | "phtml") => Some(LanguageInfo {
            id: "php",
            display_name: "PHP",
        }),
        Some("sql") => Some(LanguageInfo {
            id: "sql",
            display_name: "SQL",
        }),
        Some("md" | "markdown") => Some(LanguageInfo {
            id: "markdown",
            display_name: "Markdown",
        }),
        Some("json" | "jsonc" | "json5") => Some(LanguageInfo {
            id: "json",
            display_name: "JSON",
        }),
        Some("yaml" | "yml") => Some(LanguageInfo {
            id: "yaml",
            display_name: "YAML",
        }),
        Some("toml") => Some(LanguageInfo {
            id: "toml",
            display_name: "TOML",
        }),
        Some("sh" | "bash" | "zsh") => Some(LanguageInfo {
            id: "bash",
            display_name: "Shell",
        }),
        Some("dockerfile") => Some(LanguageInfo {
            id: "bash",
            display_name: "Dockerfile",
        }),
        Some("html" | "htm" | "xml") => Some(LanguageInfo {
            id: "html",
            display_name: "HTML",
        }),
        Some("svg") => Some(LanguageInfo {
            id: "html",
            display_name: "SVG",
        }),
        Some("css" | "scss") => Some(LanguageInfo {
            id: "css",
            display_name: "CSS",
        }),
        Some("c" | "h") => Some(LanguageInfo {
            id: "c",
            display_name: "C",
        }),
        Some("cc" | "cpp" | "cxx" | "hpp" | "hh") => Some(LanguageInfo {
            id: "cpp",
            display_name: "C++",
        }),
        Some("rb" | "gemspec" | "rake") => Some(LanguageInfo {
            id: "ruby",
            display_name: "Ruby",
        }),
        Some("java") => Some(LanguageInfo {
            id: "java",
            display_name: "Java",
        }),
        Some("kt" | "kts") => Some(LanguageInfo {
            id: "kotlin",
            display_name: "Kotlin",
        }),
        Some("swift") => Some(LanguageInfo {
            id: "swift",
            display_name: "Swift",
        }),
        Some("graphql" | "gql") => Some(LanguageInfo {
            id: "graphql",
            display_name: "GraphQL",
        }),
        Some("proto") => Some(LanguageInfo {
            id: "proto",
            display_name: "Protobuf",
        }),
        Some("lua") => Some(LanguageInfo {
            id: "lua",
            display_name: "Lua",
        }),
        Some("zig") => Some(LanguageInfo {
            id: "zig",
            display_name: "Zig",
        }),
        Some("cmake") => Some(LanguageInfo {
            id: "cmake",
            display_name: "CMake",
        }),
        Some("mk") => Some(LanguageInfo {
            id: "make",
            display_name: "Makefile",
        }),
        Some("diff" | "patch") => Some(LanguageInfo {
            id: "diff",
            display_name: "Diff",
        }),
        Some("svelte") => Some(LanguageInfo {
            id: "svelte",
            display_name: "Svelte",
        }),
        Some("astro") => Some(LanguageInfo {
            id: "astro",
            display_name: "Astro",
        }),
        _ => None,
    }
}

/// Detects indentation style from the first 200 non-empty lines, falling back to `default_*`.
#[must_use]
pub fn detect_indentation(
    content: &str,
    default_use_tabs: bool,
    default_tab_size: usize,
) -> IndentationInfo {
    let mut tab_lines = 0usize;
    let mut space_lines = 0usize;
    let mut min_spaces: Option<usize> = None;

    for line in content.lines().filter(|l| !l.trim().is_empty()).take(200) {
        if line.starts_with('\t') {
            tab_lines += 1;
        } else {
            let spaces = line.bytes().take_while(|b| *b == b' ').count();
            if spaces >= 2 {
                space_lines += 1;
                min_spaces = Some(min_spaces.map_or(spaces, |cur| cur.min(spaces)));
            }
        }
    }

    if tab_lines == 0 && space_lines == 0 {
        return IndentationInfo {
            use_tabs: default_use_tabs,
            width: default_tab_size.max(1),
        };
    }

    if tab_lines > space_lines {
        IndentationInfo {
            use_tabs: true,
            width: default_tab_size.max(1),
        }
    } else {
        let width = min_spaces.unwrap_or(default_tab_size).clamp(2, 8);
        IndentationInfo {
            use_tabs: false,
            width,
        }
    }
}

/// Safely reads `path` for the editor, rejecting non-regular files, binary files, and oversized files.
#[must_use]
pub fn read_file_for_editor(path: &Path) -> FileContent {
    use std::io::Read as _;

    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(err) => return FileContent::ReadError(err.to_string()),
    };
    let meta = match file.metadata() {
        Ok(m) => m,
        Err(err) => return FileContent::ReadError(err.to_string()),
    };
    if !meta.is_file() {
        return FileContent::ReadError("not a regular file".to_owned());
    }

    if detect_preview_kind(path) == Some(PreviewKind::RasterImage) {
        if meta.len() > MAX_IMAGE_FILE_BYTES {
            return FileContent::TooLarge {
                size_bytes: meta.len(),
            };
        }
        return FileContent::Image {
            size_bytes: meta.len(),
        };
    }

    if meta.len() > MAX_EDITOR_FILE_BYTES {
        return FileContent::TooLarge {
            size_bytes: meta.len(),
        };
    }

    let mut bytes = Vec::with_capacity((meta.len() as usize).min(MAX_EDITOR_FILE_BYTES as usize));
    if let Err(err) = file.take(MAX_EDITOR_FILE_BYTES + 1).read_to_end(&mut bytes) {
        return FileContent::ReadError(err.to_string());
    }
    if bytes.len() as u64 > MAX_EDITOR_FILE_BYTES {
        return FileContent::TooLarge {
            size_bytes: bytes.len() as u64,
        };
    }

    let sample_len = bytes.len().min(8192);
    if bytes[..sample_len].contains(&0) {
        return FileContent::Binary;
    }

    match String::from_utf8(bytes) {
        Ok(text) => FileContent::Text(text),
        Err(_) => FileContent::Binary,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use tempfile::tempdir;

    use super::{
        FileContent, IndentationInfo, PreviewKind, detect_indentation, detect_language,
        detect_preview_kind, read_file_for_editor,
    };

    #[test]
    fn detects_core_and_extended_languages() {
        assert_eq!(
            detect_language(Path::new("main.rs")).map(|l| l.id),
            Some("rust")
        );
        assert_eq!(
            detect_language(Path::new("app.tsx")).map(|l| l.id),
            Some("tsx")
        );
        assert_eq!(
            detect_language(Path::new("Cargo.toml")).map(|l| l.id),
            Some("toml")
        );
        assert_eq!(
            detect_language(Path::new("README.md")).map(|l| l.id),
            Some("markdown")
        );
        assert_eq!(
            detect_language(Path::new("Dockerfile")).map(|l| (l.id, l.display_name)),
            Some(("bash", "Dockerfile"))
        );
        assert_eq!(
            detect_language(Path::new("Dockerfile.dev")).map(|l| (l.id, l.display_name)),
            Some(("bash", "Dockerfile"))
        );
        assert_eq!(
            detect_language(Path::new("Makefile")).map(|l| (l.id, l.display_name)),
            Some(("make", "Makefile"))
        );
        assert_eq!(
            detect_language(Path::new("Cargo.lock")).map(|l| l.id),
            Some("toml")
        );
        assert_eq!(
            detect_language(Path::new("logo.svg")).map(|l| (l.id, l.display_name)),
            Some(("html", "SVG"))
        );
        assert_eq!(
            detect_language(Path::new("index.php")).map(|l| l.id),
            Some("php")
        );
        assert_eq!(detect_language(Path::new("unknown.xyz")), None);
    }

    #[test]
    fn detects_preview_kinds_and_reads_images() {
        assert_eq!(
            detect_preview_kind(Path::new("README.md")),
            Some(PreviewKind::Markdown)
        );
        assert_eq!(
            detect_preview_kind(Path::new("icon.svg")),
            Some(PreviewKind::Svg)
        );
        assert_eq!(
            detect_preview_kind(Path::new("shot.PNG")),
            Some(PreviewKind::RasterImage)
        );
        assert_eq!(
            detect_preview_kind(Path::new("photo.webp")),
            Some(PreviewKind::RasterImage)
        );
        assert_eq!(detect_preview_kind(Path::new("main.rs")), None);

        let dir = tempdir().expect("tempdir");
        let png_path = dir.path().join("logo.png");
        fs::write(&png_path, [0x89, 0x50, 0x4E, 0x47, 0x00, 0x0D]).expect("write png");
        assert_eq!(
            read_file_for_editor(&png_path),
            FileContent::Image { size_bytes: 6 }
        );
    }

    #[test]
    fn detects_indentation_styles() {
        assert_eq!(
            detect_indentation("fn main() {\n    let x = 1;\n}\n", false, 4),
            IndentationInfo {
                use_tabs: false,
                width: 4
            }
        );
        assert_eq!(
            detect_indentation("{\n  \"a\": 1\n}\n", false, 4),
            IndentationInfo {
                use_tabs: false,
                width: 2
            }
        );
        assert_eq!(
            detect_indentation("all:\n\techo hi\n", false, 4),
            IndentationInfo {
                use_tabs: true,
                width: 4
            }
        );
        assert_eq!(
            detect_indentation("plain line\n", false, 4).label(),
            "Spaces: 4"
        );
    }

    #[test]
    fn reads_text_and_rejects_binary_files() {
        let dir = tempdir().expect("tempdir");
        let text_path = dir.path().join("hello.rs");
        fs::write(&text_path, "fn main() {}\n").expect("write text");
        assert_eq!(
            read_file_for_editor(&text_path),
            FileContent::Text("fn main() {}\n".to_owned())
        );

        let bin_path = dir.path().join("image.bin");
        fs::write(&bin_path, [0x89, 0x50, 0x4E, 0x47, 0x00, 0x0D]).expect("write binary");
        assert_eq!(read_file_for_editor(&bin_path), FileContent::Binary);
    }
}
