//! Language detection for Tree-sitter and safe file reading for the editor.

use std::fs;
use std::path::Path;

/// Maximum file size opened directly in the editor (5 MiB).
pub const MAX_EDITOR_FILE_BYTES: u64 = 5 * 1024 * 1024;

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
    Binary,
    TooLarge { size_bytes: u64 },
    ReadError(String),
}

/// Detects the Tree-sitter language for `path` by extension or filename.
#[must_use]
pub fn detect_language(path: &Path) -> Option<LanguageInfo> {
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
        Some("php") => Some(LanguageInfo {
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
        Some("json" | "jsonc") => Some(LanguageInfo {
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
        _ => None,
    }
}

/// Safely reads `path` for the editor, rejecting binary files and files above [`MAX_EDITOR_FILE_BYTES`].
#[must_use]
pub fn read_file_for_editor(path: &Path) -> FileContent {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(err) => return FileContent::ReadError(err.to_string()),
    };

    if meta.len() > MAX_EDITOR_FILE_BYTES {
        return FileContent::TooLarge {
            size_bytes: meta.len(),
        };
    }

    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(err) => return FileContent::ReadError(err.to_string()),
    };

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

    use super::{FileContent, detect_language, read_file_for_editor};

    #[test]
    fn detects_core_languages() {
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
        assert_eq!(detect_language(Path::new("unknown.xyz")), None);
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
