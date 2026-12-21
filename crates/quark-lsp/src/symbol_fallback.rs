//! Zero-dependency lexical fallback for *Go to Definition* when no LSP server is available.

use std::fs;
use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use lsp_types::{LocationLink, Position, Range};

use crate::registry::path_to_uri;

const MAX_SCANNED_FILES: usize = 2_000;
const MAX_FALLBACK_FILE_BYTES: u64 = 1024 * 1024;
const MAX_RESULTS: usize = 10;

const IGNORED_KEYWORDS: &[&str] = &[
    "fn", "let", "pub", "if", "else", "return", "for", "while", "match", "import", "from", "const",
    "var", "function", "class", "def", "func", "struct", "enum", "trait", "impl", "type", "use",
    "mod", "self", "this", "true", "false", "null", "None", "Some", "Ok", "Err",
];

const STRONG_DECL_KEYWORDS: &[&str] = &[
    "fn",
    "struct",
    "enum",
    "trait",
    "type",
    "mod",
    "func",
    "fun",
    "function",
    "class",
    "interface",
    "def",
    "protocol",
    "module",
];

const BINDING_DECL_KEYWORDS: &[&str] = &["const", "static", "let"];

/// Extracts the identifier under `position` (0-based line, UTF-16 column) and its LSP range.
#[must_use]
pub fn extract_identifier_at(text: &str, position: Position) -> Option<(String, Range)> {
    let line = text.lines().nth(position.line as usize)?;
    let byte_idx = utf16_col_to_byte(line, position.character)?;
    let bytes = line.as_bytes();
    if bytes.is_empty() {
        return None;
    }

    let pivot = if byte_idx < bytes.len() && is_ident_byte(bytes[byte_idx]) {
        byte_idx
    } else if byte_idx > 0 && is_ident_byte(bytes[byte_idx - 1]) {
        byte_idx - 1
    } else {
        return None;
    };

    let mut start = pivot;
    while start > 0 && is_ident_byte(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = pivot + 1;
    while end < bytes.len() && is_ident_byte(bytes[end]) {
        end += 1;
    }

    let ident = line.get(start..end)?;
    if ident.is_empty() || IGNORED_KEYWORDS.contains(&ident) {
        return None;
    }
    let start_col = byte_to_utf16_col(line, start);
    let end_col = byte_to_utf16_col(line, end);
    Some((
        ident.to_owned(),
        Range::new(
            Position::new(position.line, start_col),
            Position::new(position.line, end_col),
        ),
    ))
}

/// Returns file extensions belonging to the same language family as `path`.
#[must_use]
pub fn related_extensions(path: &Path) -> &'static [&'static str] {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("rs") => &["rs"],
        Some("ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs") => {
            &["ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs"]
        }
        Some("go") => &["go"],
        Some("py") => &["py"],
        Some("php" | "phtml") => &["php", "phtml"],
        Some("c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh") => {
            &["c", "h", "cc", "cpp", "cxx", "hpp", "hh"]
        }
        Some("swift") => &["swift"],
        Some("zig") => &["zig"],
        Some("rb") => &["rb"],
        Some("lua") => &["lua"],
        Some("java") => &["java"],
        Some("kt" | "kts") => &["kt", "kts"],
        _ => &[],
    }
}

/// Matches a likely declaration of `symbol` inside `line`, returning `(tier, start_col, end_col)`.
///
/// Tier `1` is a strong declaration (`fn`, `struct`, `class`, `func`, `def`, ...);
/// Tier `2` is a `const` / `static` / `let` binding.
#[must_use]
pub fn match_definition_in_line(line: &str, symbol: &str) -> Option<(u8, u32, u32)> {
    let trimmed = line.trim_start();
    if trimmed.is_empty()
        || trimmed.starts_with("//")
        || trimmed.starts_with('#')
        || trimmed.starts_with("/*")
        || trimmed.starts_with('*')
        || trimmed.starts_with("--")
    {
        return None;
    }

    // Handle Go receiver methods: `func (r *Server) Handle(...)`
    if let Some(after_func) = trimmed.strip_prefix("func ") {
        let after_ws = after_func.trim_start();
        if after_ws.starts_with('(')
            && let Some(close_paren) = after_ws.find(')')
        {
            let rest = &after_ws[close_paren + 1..];
            let offset_in_line = (line.len() - rest.len()) + (rest.len() - rest.trim_start().len());
            if let Some(matched) = match_whole_word_at(line, offset_in_line, symbol) {
                return Some((1, matched.0, matched.1));
            }
        }
    }

    let bytes = line.as_bytes();
    let mut idx = 0usize;
    while idx < bytes.len() {
        if !is_ident_byte(bytes[idx]) {
            idx += 1;
            continue;
        }
        let kw_start = idx;
        while idx < bytes.len() && is_ident_byte(bytes[idx]) {
            idx += 1;
        }
        let kw_end = idx;
        let Ok(token) = std::str::from_utf8(&bytes[kw_start..kw_end]) else {
            continue;
        };

        let tier = if STRONG_DECL_KEYWORDS.contains(&token) {
            1
        } else if token == "macro_rules" && bytes.get(kw_end) == Some(&b'!') {
            idx += 1;
            1
        } else if BINDING_DECL_KEYWORDS.contains(&token) {
            2
        } else {
            continue;
        };

        // Skip whitespace after the declaration keyword.
        let mut sym_start = idx;
        while sym_start < bytes.len() && bytes[sym_start].is_ascii_whitespace() {
            sym_start += 1;
        }
        if let Some((start_col, end_col)) = match_whole_word_at(line, sym_start, symbol) {
            if tier == 2 && token == "let" {
                // Only treat `let name = ...` as a declaration (avoid matching patterns).
                let after = line.get(sym_start + symbol.len()..)?.trim_start();
                if !after.starts_with('=') && !after.starts_with(':') {
                    continue;
                }
            }
            return Some((tier, start_col, end_col));
        }
    }

    None
}

/// Searches `current_text` and repository files for likely declarations of the symbol at `position`.
#[must_use]
pub fn find_symbol_definitions(
    repo_root: &Path,
    current_file: &Path,
    current_text: &str,
    position: Position,
) -> Vec<LocationLink> {
    let Some((symbol, origin_range)) = extract_identifier_at(current_text, position) else {
        return Vec::new();
    };

    let mut candidates: Vec<(u8, u8, u8, PathBuf, u32, u32, u32)> = Vec::new();
    let current_dir = current_file.parent();

    // 1. Scan the live in-memory buffer of `current_file`.
    for (line_idx, line) in current_text.lines().enumerate() {
        let line_u32 = line_idx as u32;
        if let Some((tier, start_col, end_col)) = match_definition_in_line(line, &symbol) {
            let overlaps_origin = line_u32 == position.line
                && start_col <= origin_range.end.character
                && end_col >= origin_range.start.character;
            if !overlaps_origin {
                candidates.push((
                    0,
                    0,
                    tier,
                    current_file.to_path_buf(),
                    line_u32,
                    start_col,
                    end_col,
                ));
            }
        }
    }

    // 2. Scan repository files sharing the same language family (respecting .gitignore).
    let related_exts = related_extensions(current_file);
    let fallback_ext = current_file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    let walker = WalkBuilder::new(repo_root)
        .hidden(true)
        .git_ignore(true)
        .max_filesize(Some(MAX_FALLBACK_FILE_BYTES))
        .build();

    let mut scanned = 0usize;
    for entry in walker.flatten() {
        if scanned >= MAX_SCANNED_FILES {
            break;
        }
        let path = entry.path();
        if !path.is_file() || path == current_file {
            continue;
        }
        let matches_ext = if !related_exts.is_empty() {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| related_exts.iter().any(|r| r.eq_ignore_ascii_case(ext)))
        } else {
            fallback_ext.as_deref().is_some_and(|want| {
                path.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case(want))
            })
        };
        if !matches_ext {
            continue;
        }

        scanned += 1;
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        let same_dir_rank = if path.parent() == current_dir { 0 } else { 1 };
        for (line_idx, line) in content.lines().enumerate() {
            if let Some((tier, start_col, end_col)) = match_definition_in_line(line, &symbol) {
                candidates.push((
                    1,
                    same_dir_rank,
                    tier,
                    path.to_path_buf(),
                    line_idx as u32,
                    start_col,
                    end_col,
                ));
            }
        }
    }

    candidates.sort_by(|a, b| (a.0, a.1, a.2, &a.3, a.4).cmp(&(b.0, b.1, b.2, &b.3, b.4)));
    candidates.truncate(MAX_RESULTS);

    candidates
        .into_iter()
        .filter_map(|(_, _, _, path, line, start_col, end_col)| {
            let target_uri = path_to_uri(&path).ok()?;
            let target_range =
                Range::new(Position::new(line, start_col), Position::new(line, end_col));
            Some(LocationLink {
                origin_selection_range: Some(origin_range),
                target_uri,
                target_range,
                target_selection_range: target_range,
            })
        })
        .collect()
}

const fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn match_whole_word_at(line: &str, start: usize, symbol: &str) -> Option<(u32, u32)> {
    let end = start.checked_add(symbol.len())?;
    let slice = line.get(start..end)?;
    if slice != symbol {
        return None;
    }
    if end < line.len() && is_ident_byte(line.as_bytes()[end]) {
        return None;
    }
    Some((byte_to_utf16_col(line, start), byte_to_utf16_col(line, end)))
}

fn utf16_col_to_byte(line: &str, target_col: u32) -> Option<usize> {
    let mut utf16 = 0u32;
    for (byte_idx, ch) in line.char_indices() {
        if utf16 >= target_col {
            return Some(byte_idx);
        }
        utf16 += ch.len_utf16() as u32;
    }
    Some(line.len())
}

fn byte_to_utf16_col(line: &str, byte_idx: usize) -> u32 {
    line.get(..byte_idx)
        .map_or(0, |prefix| prefix.encode_utf16().count() as u32)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use lsp_types::Position;
    use tempfile::tempdir;

    use super::{extract_identifier_at, find_symbol_definitions, match_definition_in_line};

    #[test]
    fn extracts_identifier_and_skips_keywords() {
        let line = "fn main() { helper_fn(); }";
        let (ident, range) = extract_identifier_at(line, Position::new(0, 14)).expect("ident");
        assert_eq!(ident, "helper_fn");
        assert_eq!(range.start.character, 12);
        assert_eq!(range.end.character, 21);

        assert!(extract_identifier_at(line, Position::new(0, 1)).is_none());
    }

    #[test]
    fn matches_declarations_across_languages_and_ignores_comments() {
        assert_eq!(
            match_definition_in_line("pub fn helper() {}", "helper").map(|m| m.0),
            Some(1)
        );
        assert_eq!(
            match_definition_in_line("export function renderCard() {}", "renderCard").map(|m| m.0),
            Some(1)
        );
        assert_eq!(
            match_definition_in_line("func (s *Server) Handle(w int) {}", "Handle").map(|m| m.0),
            Some(1)
        );
        assert_eq!(
            match_definition_in_line("def parse_token(raw):", "parse_token").map(|m| m.0),
            Some(1)
        );
        assert_eq!(
            match_definition_in_line("// fn helper() {}", "helper"),
            None
        );
        assert_eq!(
            match_definition_in_line("pub fn helper_extended() {}", "helper"),
            None
        );
    }

    #[test]
    fn finds_cross_file_definition_and_prefers_same_file() {
        let dir = tempdir().expect("tempdir");
        let main_rs = dir.path().join("main.rs");
        let helper_rs = dir.path().join("helper.rs");
        let main_text = "fn main() { helper(); }\n";
        fs::write(&main_rs, main_text).expect("write main");
        fs::write(&helper_rs, "// comment\npub fn helper() {}\n").expect("write helper");

        let links = find_symbol_definitions(dir.path(), &main_rs, main_text, Position::new(0, 14));
        assert_eq!(links.len(), 1);
        assert!(links[0].target_uri.as_str().ends_with("/helper.rs"));
        assert_eq!(links[0].target_selection_range.start.line, 1);

        // Standing directly on the definition should not self-match.
        let helper_text = "pub fn helper() {}\n";
        let self_links =
            find_symbol_definitions(dir.path(), &helper_rs, helper_text, Position::new(0, 8));
        assert!(self_links.is_empty());
    }
}
