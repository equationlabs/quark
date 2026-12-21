//! Built-in language server registry, binary resolution, and pure URI helpers.

use std::env;
use std::path::{Path, PathBuf};

use lsp_types::Uri;

use crate::error::LspError;

/// Static descriptor for a locally installed stdio language server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspServerSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub group: &'static str,
    pub command: &'static str,
    pub args: &'static [&'static str],
    pub language_ids: &'static [&'static str],
}

const RUST_SERVERS: &[LspServerSpec] = &[LspServerSpec {
    id: "rust-analyzer",
    display_name: "rust-analyzer",
    group: "rust",
    command: "rust-analyzer",
    args: &[],
    language_ids: &["rust"],
}];

const GO_SERVERS: &[LspServerSpec] = &[LspServerSpec {
    id: "gopls",
    display_name: "gopls",
    group: "go",
    command: "gopls",
    args: &[],
    language_ids: &["go"],
}];

const TS_SERVERS: &[LspServerSpec] = &[LspServerSpec {
    id: "typescript-language-server",
    display_name: "tsserver",
    group: "typescript",
    command: "typescript-language-server",
    args: &["--stdio"],
    language_ids: &["typescript", "tsx", "javascript"],
}];

const PYTHON_SERVERS: &[LspServerSpec] = &[
    LspServerSpec {
        id: "pyright",
        display_name: "pyright",
        group: "python",
        command: "pyright-langserver",
        args: &["--stdio"],
        language_ids: &["python"],
    },
    LspServerSpec {
        id: "pylsp",
        display_name: "pylsp",
        group: "python",
        command: "pylsp",
        args: &[],
        language_ids: &["python"],
    },
];

const C_CPP_SERVERS: &[LspServerSpec] = &[LspServerSpec {
    id: "clangd",
    display_name: "clangd",
    group: "clangd",
    command: "clangd",
    args: &[],
    language_ids: &["c", "cpp"],
}];

const PHP_SERVERS: &[LspServerSpec] = &[
    LspServerSpec {
        id: "intelephense",
        display_name: "intelephense",
        group: "php",
        command: "intelephense",
        args: &["--stdio"],
        language_ids: &["php"],
    },
    LspServerSpec {
        id: "phpactor",
        display_name: "phpactor",
        group: "php",
        command: "phpactor",
        args: &["language-server"],
        language_ids: &["php"],
    },
];

const SWIFT_SERVERS: &[LspServerSpec] = &[LspServerSpec {
    id: "sourcekit-lsp",
    display_name: "sourcekit-lsp",
    group: "swift",
    command: "sourcekit-lsp",
    args: &[],
    language_ids: &["swift"],
}];

const ZIG_SERVERS: &[LspServerSpec] = &[LspServerSpec {
    id: "zls",
    display_name: "zls",
    group: "zig",
    command: "zls",
    args: &[],
    language_ids: &["zig"],
}];

const LUA_SERVERS: &[LspServerSpec] = &[LspServerSpec {
    id: "lua-language-server",
    display_name: "lua-ls",
    group: "lua",
    command: "lua-language-server",
    args: &[],
    language_ids: &["lua"],
}];

const RUBY_SERVERS: &[LspServerSpec] = &[LspServerSpec {
    id: "ruby-lsp",
    display_name: "ruby-lsp",
    group: "ruby",
    command: "ruby-lsp",
    args: &[],
    language_ids: &["ruby"],
}];

/// Returns candidate language server specs for a Tree-sitter language id, ordered by preference.
#[must_use]
pub fn specs_for_language(tree_sitter_lang_id: &str) -> &'static [LspServerSpec] {
    match tree_sitter_lang_id {
        "rust" => RUST_SERVERS,
        "go" => GO_SERVERS,
        "typescript" | "tsx" | "javascript" => TS_SERVERS,
        "python" => PYTHON_SERVERS,
        "c" | "cpp" => C_CPP_SERVERS,
        "php" => PHP_SERVERS,
        "swift" => SWIFT_SERVERS,
        "zig" => ZIG_SERVERS,
        "lua" => LUA_SERVERS,
        "ruby" => RUBY_SERVERS,
        _ => &[],
    }
}

/// Maps a Tree-sitter language id to the canonical LSP `languageId`.
#[must_use]
pub fn lsp_language_id(tree_sitter_lang_id: &str) -> &'static str {
    match tree_sitter_lang_id {
        "rust" => "rust",
        "go" => "go",
        "typescript" => "typescript",
        "tsx" => "typescriptreact",
        "javascript" => "javascript",
        "python" => "python",
        "c" => "c",
        "cpp" => "cpp",
        "php" => "php",
        "swift" => "swift",
        "zig" => "zig",
        "lua" => "lua",
        "ruby" => "ruby",
        _ => "plaintext",
    }
}

/// Resolves a language server executable on `PATH` and standard macOS/Linux user bin directories.
#[must_use]
pub fn resolve_server_binary(command: &str) -> Option<PathBuf> {
    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(command);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let mut extra_dirs = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        extra_dirs.push(home.join(".cargo/bin"));
        extra_dirs.push(home.join("go/bin"));
        extra_dirs.push(home.join(".local/bin"));
        extra_dirs.push(home.join(".volta/bin"));
    }

    for dir in extra_dirs {
        let candidate = dir.join(command);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

/// Converts a local filesystem path into a percent-encoded `file://` [`Uri`].
pub fn path_to_uri(path: &Path) -> Result<Uri, LspError> {
    let raw = path
        .to_str()
        .ok_or_else(|| LspError::InvalidUri(format!("non-UTF-8 path: {}", path.display())))?;
    let normalized = raw.replace('\\', "/");
    let prefix = if normalized.starts_with('/') {
        "file://"
    } else {
        "file:///"
    };
    let mut encoded = String::with_capacity(prefix.len() + normalized.len() + 16);
    encoded.push_str(prefix);
    for byte in normalized.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                encoded.push(byte as char);
            }
            b':' if encoded.len() == prefix.len() + 1 => {
                encoded.push(':');
            }
            _ => {
                encoded.push('%');
                let hi = (byte >> 4) & 0x0f;
                let lo = byte & 0x0f;
                encoded.push(nibble_to_hex(hi));
                encoded.push(nibble_to_hex(lo));
            }
        }
    }
    encoded
        .parse::<Uri>()
        .map_err(|err| LspError::InvalidUri(format!("{encoded}: {err}")))
}

/// Converts a `file://` [`Uri`] back into a local [`PathBuf`], returning `None` for other schemes.
#[must_use]
pub fn uri_to_path(uri: &Uri) -> Option<PathBuf> {
    let raw = uri.as_str();
    let rest = raw.strip_prefix("file://")?;
    let path_part = if let Some(after_local) = rest.strip_prefix("localhost") {
        after_local
    } else {
        rest
    };
    let decoded = percent_decode(path_part)?;
    Some(PathBuf::from(decoded))
}

const fn nibble_to_hex(nibble: u8) -> char {
    match nibble {
        0..=9 => (b'0' + nibble) as char,
        10..=15 => (b'A' + (nibble - 10)) as char,
        _ => '0',
    }
}

fn hex_to_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%' {
            let hi = hex_to_nibble(*bytes.get(idx + 1)?)?;
            let lo = hex_to_nibble(*bytes.get(idx + 2)?)?;
            out.push((hi << 4) | lo);
            idx += 3;
        } else {
            out.push(bytes[idx]);
            idx += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{lsp_language_id, path_to_uri, specs_for_language, uri_to_path};

    #[test]
    fn maps_languages_to_expected_servers_and_ids() {
        assert_eq!(specs_for_language("rust")[0].id, "rust-analyzer");
        assert_eq!(specs_for_language("tsx")[0].group, "typescript");
        assert_eq!(lsp_language_id("tsx"), "typescriptreact");
        assert_eq!(specs_for_language("python").len(), 2);
        assert!(specs_for_language("unknown").is_empty());
    }

    #[test]
    fn uri_round_trips_spaces_and_unicode() {
        let path = Path::new("/Users/dev/my repo/café.rs");
        let uri = path_to_uri(path).expect("encode uri");
        assert!(uri.as_str().starts_with("file:///Users/dev/my%20repo/"));
        assert_eq!(uri_to_path(&uri).as_deref(), Some(path));
    }

    #[test]
    fn uri_to_path_rejects_non_file_schemes() {
        let uri: lsp_types::Uri = "https://example.com/file.rs".parse().expect("parse uri");
        assert_eq!(uri_to_path(&uri), None);
    }
}
