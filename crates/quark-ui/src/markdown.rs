//! Markdown preview normalization, image source resolution, and internal link resolution.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use gpui_kit::{ImageSource, SharedUri};

/// Normalizes Markdown for `gpui-base`'s `TextView::markdown` parser so it
/// renders with clean Zed-like alignment, theme-aware `<picture>` logos, and
/// inline badge rows.
///
/// Transformations (skipped inside fenced code blocks):
/// 1. Strips `<div ...>` / `</div>` alignment wrapper lines so the document
///    uses uniform left alignment.
/// 2. Collapses `<picture>...</picture>` blocks to the `<img ... />` matching
///    `is_dark` (`prefers-color-scheme: dark` vs `light`).
/// 3. Converts `<p>` blocks that contain only `<a><img .../></a>` and/or
///    `<img .../>` elements into a single inline Markdown row (`[![alt](src)](href)`).
#[must_use]
pub fn normalize_markdown_for_preview(raw: &str, is_dark: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut active_fence: Option<(char, usize)> = None;
    let mut non_fence_buf = String::new();

    for segment in raw.split_inclusive('\n') {
        let trimmed = segment.trim_start();
        if let Some((fence_ch, fence_len)) = active_fence {
            if is_closing_fence(trimmed, fence_ch, fence_len) {
                active_fence = None;
            }
            out.push_str(segment);
            continue;
        }

        if let Some(fence) = parse_opening_fence(trimmed) {
            if !non_fence_buf.is_empty() {
                out.push_str(&transform_non_fenced_markdown(&non_fence_buf, is_dark));
                non_fence_buf.clear();
            }
            active_fence = Some(fence);
            out.push_str(segment);
            continue;
        }

        non_fence_buf.push_str(segment);
    }

    if !non_fence_buf.is_empty() {
        out.push_str(&transform_non_fenced_markdown(&non_fence_buf, is_dark));
    }

    out
}

fn transform_non_fenced_markdown(input: &str, is_dark: bool) -> String {
    let with_pictures = collapse_picture_blocks(input, is_dark);
    let with_badges = convert_badge_paragraphs(&with_pictures);
    strip_div_wrappers(&with_badges)
}

fn strip_div_wrappers(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for segment in input.split_inclusive('\n') {
        let trimmed = segment.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower == "</div>" || (lower.starts_with("<div") && lower.ends_with('>')) {
            continue;
        }
        out.push_str(segment);
    }
    out
}

fn collapse_picture_blocks(input: &str, is_dark: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let mut pos = 0usize;
    let target_scheme = if is_dark { "dark" } else { "light" };

    while let Some(rel_start) = lower[pos..].find("<picture") {
        let start = pos + rel_start;
        out.push_str(&input[pos..start]);
        let Some(end_rel) = lower[start..].find("</picture>") else {
            out.push_str(&input[start..]);
            return out;
        };
        let end = start + end_rel + "</picture>".len();
        let block = &input[start..end];
        pos = end;

        if let Some(img_tag) = resolve_picture_block(block, target_scheme) {
            out.push_str(&img_tag);
        } else {
            out.push_str(block);
        }
    }

    out.push_str(&input[pos..]);
    out
}

fn resolve_picture_block(block: &str, target_scheme: &str) -> Option<String> {
    let mut chosen_src: Option<String> = None;
    let mut scan = block;
    while let Some(idx) = find_case_insensitive(scan, "<source") {
        let after = &scan[idx..];
        let end = after.find('>')?;
        let tag = &after[..=end];
        if let Some(media) = extract_attr(tag, "media")
            && media.to_ascii_lowercase().contains(target_scheme)
            && let Some(srcset) = extract_attr(tag, "srcset")
        {
            chosen_src = Some(decode_html_entities(&srcset));
            break;
        }
        scan = &after[end + 1..];
    }

    let img_idx = find_case_insensitive(block, "<img")?;
    let img_after = &block[img_idx..];
    let img_end = img_after.find('>')?;
    let img_tag = &img_after[..=img_end];

    let src =
        chosen_src.or_else(|| extract_attr(img_tag, "src").map(|s| decode_html_entities(&s)))?;
    let alt = extract_attr(img_tag, "alt").unwrap_or_default();
    let width = extract_attr(img_tag, "width");
    let height = extract_attr(img_tag, "height");

    let mut rebuilt = format!("<img src=\"{src}\" alt=\"{alt}\"");
    if let Some(w) = width {
        rebuilt.push_str(&format!(" width=\"{w}\""));
    }
    if let Some(h) = height {
        rebuilt.push_str(&format!(" height=\"{h}\""));
    }
    rebuilt.push_str(" />");
    Some(rebuilt)
}

fn convert_badge_paragraphs(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let lower = input.to_ascii_lowercase();
    let mut pos = 0usize;

    while let Some(rel_start) = lower[pos..].find("<p>") {
        let start = pos + rel_start;
        out.push_str(&input[pos..start]);
        let inner_start = start + "<p>".len();
        let Some(end_rel) = lower[inner_start..].find("</p>") else {
            out.push_str(&input[start..]);
            return out;
        };
        let inner_end = inner_start + end_rel;
        let end = inner_end + "</p>".len();
        let inner = &input[inner_start..inner_end];
        if let Some(inline_row) = try_parse_badge_row(inner) {
            out.push_str(&inline_row);
        } else {
            out.push_str(&input[start..end]);
        }
        pos = end;
    }

    out.push_str(&input[pos..]);
    out
}

fn try_parse_badge_row(inner: &str) -> Option<String> {
    let mut items = Vec::new();
    let trimmed = inner.trim();
    let lower = trimmed.to_ascii_lowercase();
    let mut pos = 0usize;

    while pos < trimmed.len() {
        let ws = trimmed[pos..].len() - trimmed[pos..].trim_start().len();
        pos += ws;
        if pos >= trimmed.len() {
            break;
        }
        if lower[pos..].starts_with("<a ") || lower[pos..].starts_with("<a>") {
            let open_end = trimmed[pos..].find('>')?;
            let open_tag = &trimmed[pos..=pos + open_end];
            let href = decode_html_entities(&extract_attr(open_tag, "href")?);
            let after_open = pos + open_end + 1;
            let close_rel = lower[after_open..].find("</a>")?;
            let link_body = trimmed[after_open..after_open + close_rel].trim();
            let (alt, src) = parse_single_img_tag(link_body)?;
            items.push(format!("[![{alt}]({src})]({href})"));
            pos = after_open + close_rel + "</a>".len();
        } else if lower[pos..].starts_with("<img") {
            let end = trimmed[pos..].find('>')?;
            let img_tag = &trimmed[pos..=pos + end];
            let (alt, src) = parse_single_img_tag(img_tag)?;
            items.push(format!("![{alt}]({src})"));
            pos += end + 1;
        } else {
            return None;
        }
    }

    if items.is_empty() {
        None
    } else {
        Some(items.join(" "))
    }
}

fn parse_single_img_tag(tag: &str) -> Option<(String, String)> {
    let trimmed = tag.trim();
    if !trimmed.to_ascii_lowercase().starts_with("<img") {
        return None;
    }
    let end = trimmed.find('>')?;
    if end + 1 != trimmed.len() {
        return None;
    }
    let src = decode_html_entities(&extract_attr(trimmed, "src")?);
    let alt = extract_attr(trimmed, "alt").unwrap_or_default();
    Some((alt, src))
}

fn extract_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{name}=");
    let mut offset = 0;
    while let Some(pos) = lower[offset..].find(&needle) {
        let abs = offset + pos;
        let prev_ok = abs == 0 || tag.as_bytes()[abs - 1].is_ascii_whitespace();
        if prev_ok {
            let after_eq = tag[abs + needle.len()..].trim_start();
            if let Some(quote) = after_eq.chars().next().filter(|&c| c == '"' || c == '\'') {
                let inner = &after_eq[1..];
                if let Some(end_q) = inner.find(quote) {
                    return Some(inner[..end_q].to_string());
                }
            }
        }
        offset = abs + needle.len();
    }
    None
}

fn find_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .to_ascii_lowercase()
        .find(&needle.to_ascii_lowercase())
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
}

fn parse_opening_fence(trimmed: &str) -> Option<(char, usize)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let len = trimmed.chars().take_while(|&c| c == first).count();
    if len >= 3 {
        if first == '`' && trimmed[len..].contains('`') {
            return None;
        }
        Some((first, len))
    } else {
        None
    }
}

fn is_closing_fence(trimmed: &str, fence_ch: char, fence_len: usize) -> bool {
    let len = trimmed.chars().take_while(|&c| c == fence_ch).count();
    len >= fence_len && trimmed[len..].trim().is_empty()
}

/// Resolved target for a Markdown image URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageTarget {
    Remote(String),
    Local(PathBuf),
    Rejected,
}

/// Resolves a Markdown image URI into a remote URI or a repo-contained local regular file path.
///
/// Rejects absolute local paths, `..` traversal or symlinks escaping `repo_root`,
/// non-regular files (such as FIFOs or `/dev/zero`), and files larger than `MAX_IMAGE_FILE_BYTES`.
#[must_use]
pub fn resolve_markdown_image_target(base_dir: &Path, repo_root: &Path, uri: &str) -> ImageTarget {
    let trimmed = uri.trim();
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
    {
        return ImageTarget::Remote(trimmed.to_string());
    }

    let path = Path::new(trimmed);
    if path.is_absolute() {
        return ImageTarget::Rejected;
    }

    let rel = trimmed
        .strip_prefix("./")
        .or_else(|| trimmed.strip_prefix(".\\"))
        .unwrap_or(trimmed);
    let candidate = base_dir.join(rel);
    let Ok(canonical_root) = std::fs::canonicalize(repo_root) else {
        return ImageTarget::Rejected;
    };
    let Ok(canonical_target) = std::fs::canonicalize(&candidate) else {
        return ImageTarget::Rejected;
    };
    if !canonical_target.starts_with(&canonical_root) {
        return ImageTarget::Rejected;
    }
    let Ok(meta) = std::fs::metadata(&canonical_target) else {
        return ImageTarget::Rejected;
    };
    if !meta.is_file() || meta.len() > crate::language::MAX_IMAGE_FILE_BYTES {
        return ImageTarget::Rejected;
    }
    ImageTarget::Local(canonical_target)
}

/// Resolves a Markdown image URI relative to `base_dir`, constrained within `repo_root`.
#[must_use]
pub fn resolve_markdown_image_source(base_dir: &Path, repo_root: &Path, uri: &str) -> ImageSource {
    match resolve_markdown_image_target(base_dir, repo_root, uri) {
        ImageTarget::Remote(u) => ImageSource::from(SharedUri::from(u)),
        ImageTarget::Local(p) => ImageSource::from(p),
        ImageTarget::Rejected => ImageSource::from(SharedUri::from("")),
    }
}

/// Reason a Markdown link target could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownLinkRejection {
    OutsideRepo,
    NotFound,
    UnsupportedScheme,
}

/// Resolved destination for a link clicked inside a rendered Markdown document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownLinkTarget {
    External(String),
    Anchor(String),
    LocalFile {
        path: PathBuf,
        line: Option<u32>,
        anchor: Option<String>,
    },
    LocalDirectory(PathBuf),
    Rejected(MarkdownLinkRejection),
}

fn extract_uri_scheme(uri: &str) -> Option<&str> {
    let bytes = uri.as_bytes();
    let first = *bytes.first()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    for (idx, &b) in bytes.iter().enumerate().skip(1) {
        if b == b':' {
            return Some(&uri[..idx]);
        }
        if matches!(b, b'/' | b'?' | b'#') {
            return None;
        }
        if !(b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')) {
            return None;
        }
    }
    None
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_value(bytes[i + 1]), hex_value(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_line_fragment(fragment: &str) -> Option<u32> {
    let rest = fragment
        .strip_prefix('L')
        .or_else(|| fragment.strip_prefix('l'))?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    let line = digits.parse::<u32>().ok()?;
    (line >= 1).then_some(line)
}

fn normalize_lexical_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    out
}

fn strip_query_and_fragment(uri: &str) -> (&str, Option<&str>) {
    let (before_hash, fragment) = match uri.split_once('#') {
        Some((before, frag)) => (before, Some(frag)),
        None => (uri, None),
    };
    let path_part = match before_hash.split_once('?') {
        Some((path, _query)) => path,
        None => before_hash,
    };
    (path_part, fragment)
}

fn resolve_existing_repo_target(
    candidate: &Path,
    canonical_root: &Path,
    line: Option<u32>,
    anchor: Option<&str>,
) -> Option<MarkdownLinkTarget> {
    let canonical_target = std::fs::canonicalize(candidate).ok()?;
    if !canonical_target.starts_with(canonical_root) {
        return Some(MarkdownLinkTarget::Rejected(
            MarkdownLinkRejection::OutsideRepo,
        ));
    }
    if canonical_target.is_file() {
        return Some(MarkdownLinkTarget::LocalFile {
            path: canonical_target,
            line,
            anchor: anchor.map(str::to_owned),
        });
    }
    if canonical_target.is_dir() {
        for readme_name in ["README.md", "readme.md"] {
            let readme = canonical_target.join(readme_name);
            if let Ok(readme_canon) = std::fs::canonicalize(&readme)
                && readme_canon.starts_with(canonical_root)
                && readme_canon.is_file()
            {
                return Some(MarkdownLinkTarget::LocalFile {
                    path: readme_canon,
                    line,
                    anchor: anchor.map(str::to_owned),
                });
            }
        }
        return Some(MarkdownLinkTarget::LocalDirectory(canonical_target));
    }
    None
}

fn resolve_file_scheme_link(
    uri: &str,
    repo_root: &Path,
    canonical_root: &Path,
) -> MarkdownLinkTarget {
    let after_scheme = uri.get("file:".len()..).unwrap_or("");
    let rest = after_scheme
        .strip_prefix("//localhost")
        .or_else(|| after_scheme.strip_prefix("//"))
        .unwrap_or(after_scheme);
    let (raw_path, fragment) = strip_query_and_fragment(rest);
    if raw_path.is_empty() {
        return MarkdownLinkTarget::Rejected(MarkdownLinkRejection::NotFound);
    }
    let line = fragment.and_then(parse_line_fragment);
    let anchor = if line.is_some() {
        None
    } else {
        fragment.filter(|f| !f.is_empty())
    };
    let decoded = percent_decode_utf8(raw_path);
    let mut candidates = vec![PathBuf::from(&decoded)];
    if decoded != raw_path {
        candidates.push(PathBuf::from(raw_path));
    }
    for candidate in &candidates {
        if let Some(resolved) =
            resolve_existing_repo_target(candidate, canonical_root, line, anchor)
        {
            return resolved;
        }
    }
    let lexical_root = normalize_lexical_path(repo_root);
    let escapes = candidates.iter().any(|c| {
        let norm = normalize_lexical_path(c);
        !norm.starts_with(&lexical_root) && !norm.starts_with(canonical_root)
    });
    if escapes {
        MarkdownLinkTarget::Rejected(MarkdownLinkRejection::OutsideRepo)
    } else {
        MarkdownLinkTarget::Rejected(MarkdownLinkRejection::NotFound)
    }
}

/// Resolves a Markdown link URI relative to `base_dir`, constrained within `repo_root`.
///
/// Allows `http://`, `https://`, and `mailto:` external URLs, same-document `#anchors`,
/// and repository-contained local files (with optional `#L<line>` fragments) or directories.
/// Blocks path traversal, symlinks escaping `repo_root`, out-of-repo `file://` URLs,
/// and unsupported schemes such as `javascript:` or `data:`.
#[must_use]
pub fn resolve_markdown_link_target(
    base_dir: &Path,
    repo_root: &Path,
    uri: &str,
) -> MarkdownLinkTarget {
    let trimmed = uri.trim();
    if trimmed.is_empty() {
        return MarkdownLinkTarget::Rejected(MarkdownLinkRejection::NotFound);
    }
    if let Some(anchor) = trimmed.strip_prefix('#') {
        return MarkdownLinkTarget::Anchor(anchor.to_owned());
    }

    if let Some(scheme) = extract_uri_scheme(trimmed) {
        if scheme.eq_ignore_ascii_case("http")
            || scheme.eq_ignore_ascii_case("https")
            || scheme.eq_ignore_ascii_case("mailto")
        {
            return MarkdownLinkTarget::External(trimmed.to_owned());
        }
        if scheme.eq_ignore_ascii_case("file") {
            let Ok(canonical_root) = std::fs::canonicalize(repo_root) else {
                return MarkdownLinkTarget::Rejected(MarkdownLinkRejection::OutsideRepo);
            };
            return resolve_file_scheme_link(trimmed, repo_root, &canonical_root);
        }
        return MarkdownLinkTarget::Rejected(MarkdownLinkRejection::UnsupportedScheme);
    }

    let (raw_path, fragment) = strip_query_and_fragment(trimmed);
    if raw_path.is_empty() {
        return MarkdownLinkTarget::Rejected(MarkdownLinkRejection::NotFound);
    }
    let line = fragment.and_then(parse_line_fragment);
    let anchor = if line.is_some() {
        None
    } else {
        fragment.filter(|f| !f.is_empty())
    };
    let Ok(canonical_root) = std::fs::canonicalize(repo_root) else {
        return MarkdownLinkTarget::Rejected(MarkdownLinkRejection::OutsideRepo);
    };

    let decoded = percent_decode_utf8(raw_path);
    let mut raw_variants = vec![decoded.as_str()];
    if decoded != raw_path {
        raw_variants.push(raw_path);
    }

    let mut candidates = Vec::with_capacity(raw_variants.len());
    for variant in raw_variants {
        let candidate = if variant.starts_with('/') {
            let stripped = variant.trim_start_matches('/');
            repo_root.join(stripped)
        } else {
            let rel = variant
                .strip_prefix("./")
                .or_else(|| variant.strip_prefix(".\\"))
                .unwrap_or(variant);
            base_dir.join(rel)
        };
        candidates.push(candidate);
    }

    for candidate in &candidates {
        if let Some(resolved) =
            resolve_existing_repo_target(candidate, &canonical_root, line, anchor)
        {
            return resolved;
        }
    }

    let lexical_root = normalize_lexical_path(repo_root);
    let escapes = candidates.iter().any(|candidate| {
        let norm = normalize_lexical_path(candidate);
        !norm.starts_with(&lexical_root) && !norm.starts_with(&canonical_root)
    });
    if escapes {
        MarkdownLinkTarget::Rejected(MarkdownLinkRejection::OutsideRepo)
    } else {
        MarkdownLinkTarget::Rejected(MarkdownLinkRejection::NotFound)
    }
}

fn strip_heading_markdown(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        // Inline HTML tags: skip `<...>`.
        if ch == '<'
            && let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '>')
        {
            i += rel_end + 2;
            continue;
        }
        // Images `![alt](url)` and links `[label](url)`: keep visible text.
        if (ch == '!' && chars.get(i + 1) == Some(&'[')) || ch == '[' {
            let label_start = if ch == '!' { i + 2 } else { i + 1 };
            if let Some(rel_close) = chars[label_start..].iter().position(|&c| c == ']') {
                let close_idx = label_start + rel_close;
                if chars.get(close_idx + 1) == Some(&'(')
                    && let Some(rel_paren) = chars[close_idx + 2..].iter().position(|&c| c == ')')
                {
                    let label: String = chars[label_start..close_idx].iter().collect();
                    out.push_str(&strip_heading_markdown(&label));
                    i = close_idx + 2 + rel_paren + 1;
                    continue;
                }
            }
        }
        // Strip inline formatting markers while preserving underscores inside identifiers.
        if matches!(ch, '`' | '*' | '~') {
            i += 1;
            continue;
        }
        out.push(ch);
        i += 1;
    }

    out
}

fn collapse_consecutive_hyphens(slug: &str) -> String {
    let mut out = String::with_capacity(slug.len());
    let mut prev_hyphen = false;
    for ch in slug.chars() {
        if ch == '-' {
            if !prev_hyphen {
                out.push('-');
            }
            prev_hyphen = true;
        } else {
            out.push(ch);
            prev_hyphen = false;
        }
    }
    out
}

/// Converts a Markdown heading title into a GFM-compatible anchor slug.
#[must_use]
pub fn slugify_markdown_heading(heading_text: &str) -> String {
    let plain = strip_heading_markdown(heading_text);
    let mut slug = String::with_capacity(plain.len());
    for ch in plain.trim().chars() {
        for lower in ch.to_lowercase() {
            if lower.is_alphanumeric() || matches!(lower, ' ' | '-' | '_') {
                slug.push(lower);
            }
        }
    }
    slug.trim().replace(' ', "-")
}

fn parse_atx_heading_line(line: &str) -> Option<(usize, usize, Option<&str>)> {
    let no_nl = line.trim_end_matches(['\r', '\n']);
    let leading_spaces = no_nl.bytes().take_while(|&b| b == b' ').count();
    if leading_spaces > 3 {
        return None;
    }
    let after_spaces = &no_nl[leading_spaces..];
    let hashes = after_spaces.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let after_hashes = &after_spaces[hashes..];
    if !after_hashes.is_empty() && !after_hashes.starts_with([' ', '\t']) {
        return None;
    }

    let trimmed_start_len = after_hashes.len() - after_hashes.trim_start().len();
    let content_start = leading_spaces + hashes + trimmed_start_len;
    let mut content = after_hashes[trimmed_start_len..].trim_end();

    // Strip optional closing ` ###` sequence.
    let without_trailing_hashes = content.trim_end_matches('#');
    if without_trailing_hashes.len() < content.len()
        && (without_trailing_hashes.is_empty() || without_trailing_hashes.ends_with([' ', '\t']))
    {
        content = without_trailing_hashes.trim_end();
    }

    // Extract optional `{#custom-id}` suffix.
    let mut custom_id = None;
    if let Some(open_rel) = content.rfind("{#")
        && let Some(stripped_end) = content.strip_suffix('}')
    {
        let id_candidate = stripped_end.get(open_rel + 2..).map(str::trim);
        if let Some(id) = id_candidate
            && !id.is_empty()
            && !id.contains(char::is_whitespace)
        {
            custom_id = Some(id);
            content = content[..open_rel].trim_end();
        }
    }

    let content_end = content_start + content.len();
    Some((content_start, content_end, custom_id))
}

fn is_setext_underline(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    let first = trimmed.as_bytes()[0];
    if first != b'=' && first != b'-' {
        return false;
    }
    trimmed.bytes().all(|b| b == first)
}

fn extract_html_anchor_id(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    for tag in [
        "<a ", "<h1", "<h2", "<h3", "<h4", "<h5", "<h6", "<span", "<section", "<p ",
    ] {
        let mut offset = 0;
        while let Some(rel) = lower[offset..].find(tag) {
            let start = offset + rel;
            let after = &line[start..];
            if let Some(end) = after.find('>') {
                let open_tag = &after[..=end];
                if let Some(id) =
                    extract_attr(open_tag, "id").or_else(|| extract_attr(open_tag, "name"))
                {
                    let trimmed = id.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_lowercase());
                    }
                }
                offset = start + end + 1;
            } else {
                break;
            }
        }
    }
    None
}

fn is_html_only_line(line: &str) -> bool {
    let mut rest = line.trim();
    if rest.is_empty() {
        return false;
    }
    while let Some(after_lt) = rest.strip_prefix('<') {
        let Some(end) = after_lt.find('>') else {
            return false;
        };
        rest = after_lt[end + 1..].trim_start();
    }
    rest.is_empty()
}

fn register_slug_and_check_match(
    base_slug: &str,
    range: Range<usize>,
    counts: &mut HashMap<String, usize>,
    target_slug: &str,
    collapsed_target: &str,
    exact_match: &mut Option<Range<usize>>,
    collapsed_match: &mut Option<Range<usize>>,
) {
    let count = counts.entry(base_slug.to_owned()).or_insert(0);
    let candidate = if *count == 0 {
        base_slug.to_owned()
    } else {
        format!("{base_slug}-{count}")
    };
    *count += 1;

    if exact_match.is_none() && candidate == target_slug {
        *exact_match = Some(range.clone());
    } else if collapsed_match.is_none()
        && collapse_consecutive_hyphens(&candidate) == collapsed_target
    {
        *collapsed_match = Some(range);
    }
}

/// Finds the source byte range of a heading or explicit HTML anchor matching `anchor`
/// within `markdown`, skipping fenced code blocks.
#[must_use]
pub fn find_markdown_anchor_source_range(markdown: &str, anchor: &str) -> Option<Range<usize>> {
    let raw_anchor = anchor.trim().trim_start_matches('#');
    if raw_anchor.is_empty() {
        return None;
    }
    let target_slug = percent_decode_utf8(raw_anchor).trim().to_lowercase();
    if target_slug.is_empty() {
        return None;
    }
    let collapsed_target = collapse_consecutive_hyphens(&target_slug);

    let segments: Vec<&str> = markdown.split_inclusive('\n').collect();
    let mut offsets = Vec::with_capacity(segments.len());
    let mut cursor = 0usize;
    for seg in &segments {
        offsets.push(cursor);
        cursor += seg.len();
    }

    let mut active_fence: Option<(char, usize)> = None;
    let mut slug_counts: HashMap<String, usize> = HashMap::new();
    let mut exact_match: Option<Range<usize>> = None;
    let mut collapsed_match: Option<Range<usize>> = None;

    for (idx, seg) in segments.iter().enumerate() {
        let line_start = offsets[idx];
        let trimmed_start = seg.trim_start();
        if let Some((fence_ch, fence_len)) = active_fence {
            if is_closing_fence(trimmed_start, fence_ch, fence_len) {
                active_fence = None;
            }
            continue;
        }
        if let Some(fence) = parse_opening_fence(trimmed_start) {
            active_fence = Some(fence);
            continue;
        }

        // Explicit HTML anchor (`<a id="...">`, `<h2 id="...">`, etc.).
        if let Some(html_id) = extract_html_anchor_id(seg)
            && html_id == target_slug
        {
            let mut end = line_start + seg.trim_end_matches(['\r', '\n']).len();
            if is_html_only_line(seg) {
                for next_idx in (idx + 1)..segments.len() {
                    let next_trimmed = segments[next_idx].trim();
                    if !next_trimmed.is_empty() && !is_html_only_line(next_trimmed) {
                        end = offsets[next_idx]
                            + segments[next_idx].trim_end_matches(['\r', '\n']).len();
                        break;
                    }
                }
            }
            return Some(line_start..end);
        }

        // ATX headings (`#` .. `######`).
        if let Some((rel_start, rel_end, custom_id)) = parse_atx_heading_line(seg) {
            let heading_range = if rel_end > rel_start {
                (line_start + rel_start)..(line_start + rel_end)
            } else {
                line_start..(line_start + seg.trim_end_matches(['\r', '\n']).len())
            };
            if let Some(cid) = custom_id
                && cid.to_lowercase() == target_slug
            {
                return Some(heading_range);
            }
            let title = &seg[rel_start..rel_end];
            let slug = slugify_markdown_heading(title);
            if !slug.is_empty() {
                register_slug_and_check_match(
                    &slug,
                    heading_range,
                    &mut slug_counts,
                    &target_slug,
                    &collapsed_target,
                    &mut exact_match,
                    &mut collapsed_match,
                );
            }
            continue;
        }

        // Setext headings (`Title\n===` or `Title\n---`).
        if idx + 1 < segments.len() && is_setext_underline(segments[idx + 1]) {
            let no_nl = seg.trim_end_matches(['\r', '\n']);
            let trimmed = no_nl.trim();
            if !trimmed.is_empty() && !trimmed.starts_with(['>', '-', '*', '+', '#']) {
                let title_start = line_start + (no_nl.len() - no_nl.trim_start().len());
                let title_end = title_start + trimmed.len();
                let slug = slugify_markdown_heading(trimmed);
                if !slug.is_empty() {
                    register_slug_and_check_match(
                        &slug,
                        title_start..title_end,
                        &mut slug_counts,
                        &target_slug,
                        &collapsed_target,
                        &mut exact_match,
                        &mut collapsed_match,
                    );
                }
            }
        }
    }

    exact_match.or(collapsed_match)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_div_align_center_for_uniform_left_alignment() {
        let input = "<div align=\"center\">\n  <h1>Quark</h1>\n</div>\n\n## Next\n";
        let normalized = normalize_markdown_for_preview(input, true);
        assert!(!normalized.contains("<div"));
        assert!(!normalized.contains("</div>"));
        assert!(normalized.contains("<h1>Quark</h1>"));
        assert!(normalized.ends_with("## Next\n"));
    }

    #[test]
    fn resolves_picture_tag_for_dark_and_light_modes() {
        let input = "<picture>\n  <source media=\"(prefers-color-scheme: dark)\" srcset=\"./dark.svg\" />\n  <source media=\"(prefers-color-scheme: light)\" srcset=\"./light.svg\" />\n  <img src=\"./dark.svg\" alt=\"Logo\" width=\"88\" />\n</picture>";
        let dark = normalize_markdown_for_preview(input, true);
        let light = normalize_markdown_for_preview(input, false);
        assert_eq!(dark, "<img src=\"./dark.svg\" alt=\"Logo\" width=\"88\" />");
        assert_eq!(
            light,
            "<img src=\"./light.svg\" alt=\"Logo\" width=\"88\" />"
        );
    }

    #[test]
    fn converts_html_badge_paragraph_to_inline_markdown_row() {
        let input = "<p>\n  <a href=\"./LICENSE\"><img src=\"https://img.shields.io/badge/a?x=1&amp;y=2\" alt=\"License\" /></a>\n  <img src=\"https://img.shields.io/badge/b\" alt=\"Rust\" />\n</p>";
        let normalized = normalize_markdown_for_preview(input, true);
        assert_eq!(
            normalized,
            "[![License](https://img.shields.io/badge/a?x=1&y=2)](./LICENSE) ![Rust](https://img.shields.io/badge/b)"
        );
    }

    #[test]
    fn leaves_fenced_code_blocks_untouched() {
        let input = "```html\n<div align=\"center\">\n<p>Hello</p>\n</div>\n```\n";
        assert_eq!(normalize_markdown_for_preview(input, true), input);
    }

    #[test]
    fn resolves_remote_data_and_relative_image_sources() {
        let repo = tempfile::tempdir().expect("tempdir");
        let assets = repo.path().join("assets");
        std::fs::create_dir_all(&assets).expect("mkdir");
        let logo = assets.join("logo.svg");
        std::fs::write(&logo, "<svg/>").expect("write");

        let outside = tempfile::tempdir().expect("outside");
        let secret = outside.path().join("secret.png");
        std::fs::write(&secret, b"secret").expect("write secret");

        assert_eq!(
            resolve_markdown_image_target(repo.path(), repo.path(), "https://example.com/a.svg"),
            ImageTarget::Remote("https://example.com/a.svg".to_string())
        );
        assert_eq!(
            resolve_markdown_image_target(repo.path(), repo.path(), "data:image/png;base64,AAAA"),
            ImageTarget::Remote("data:image/png;base64,AAAA".to_string())
        );
        assert_eq!(
            resolve_markdown_image_target(repo.path(), repo.path(), "./assets/logo.svg"),
            ImageTarget::Local(std::fs::canonicalize(&logo).expect("canon"))
        );
        // Reject absolute paths and parent traversal escaping repo_root.
        assert_eq!(
            resolve_markdown_image_target(repo.path(), repo.path(), &secret.to_string_lossy()),
            ImageTarget::Rejected
        );
        assert_eq!(
            resolve_markdown_image_target(repo.path(), repo.path(), "../../../etc/passwd"),
            ImageTarget::Rejected
        );
    }

    #[test]
    fn resolves_external_and_anchor_markdown_links() {
        let repo = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "https://example.com/docs"),
            MarkdownLinkTarget::External("https://example.com/docs".to_owned())
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "http://example.com"),
            MarkdownLinkTarget::External("http://example.com".to_owned())
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "mailto:team@example.com"),
            MarkdownLinkTarget::External("mailto:team@example.com".to_owned())
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "#getting-started"),
            MarkdownLinkTarget::Anchor("getting-started".to_owned())
        );
    }

    #[test]
    fn resolves_internal_relative_root_encoded_line_and_directory_links() {
        let repo = tempfile::tempdir().expect("tempdir");
        let docs = repo.path().join("docs");
        let empty_dir = repo.path().join("empty_dir");
        let src = repo.path().join("src");
        std::fs::create_dir_all(&docs).expect("mkdir docs");
        std::fs::create_dir_all(&empty_dir).expect("mkdir empty");
        std::fs::create_dir_all(&src).expect("mkdir src");

        let root_readme = repo.path().join("README.md");
        let guide = docs.join("guide.md");
        let docs_readme = docs.join("README.md");
        let spaced = docs.join("My Doc.md");
        let accented = docs.join("guía.md");
        let main_rs = src.join("main.rs");

        for file in [
            &root_readme,
            &guide,
            &docs_readme,
            &spaced,
            &accented,
            &main_rs,
        ] {
            std::fs::write(file, "content").expect("write");
        }

        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "docs/guide.md"),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&guide).expect("canon"),
                line: None,
                anchor: None,
            }
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "./docs/guide.md#section"),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&guide).expect("canon"),
                line: None,
                anchor: Some("section".to_owned()),
            }
        );
        assert_eq!(
            resolve_markdown_link_target(&docs, repo.path(), "../README.md?plain=1"),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&root_readme).expect("canon"),
                line: None,
                anchor: None,
            }
        );
        assert_eq!(
            resolve_markdown_link_target(&docs, repo.path(), "/src/main.rs#L42"),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&main_rs).expect("canon"),
                line: Some(42),
                anchor: None,
            }
        );
        assert_eq!(
            resolve_markdown_link_target(&docs, repo.path(), "/src/main.rs#L42-L60"),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&main_rs).expect("canon"),
                line: Some(42),
                anchor: None,
            }
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "./docs/My%20Doc.md"),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&spaced).expect("canon"),
                line: None,
                anchor: None,
            }
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "./docs/gu%C3%ADa.md"),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&accented).expect("canon"),
                line: None,
                anchor: None,
            }
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "./docs"),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&docs_readme).expect("canon"),
                line: None,
                anchor: None,
            }
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "./empty_dir"),
            MarkdownLinkTarget::LocalDirectory(std::fs::canonicalize(&empty_dir).expect("canon"))
        );
    }

    #[test]
    fn blocks_traversal_symlinks_unsupported_schemes_and_reports_missing() {
        let repo = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside");
        let secret = outside.path().join("secret.md");
        std::fs::write(&secret, "secret").expect("write secret");
        let inside = repo.path().join("inside.md");
        std::fs::write(&inside, "inside").expect("write inside");

        #[cfg(unix)]
        {
            let escaping_link = repo.path().join("escape.md");
            std::os::unix::fs::symlink(&secret, &escaping_link).expect("symlink");
            assert_eq!(
                resolve_markdown_link_target(repo.path(), repo.path(), "./escape.md"),
                MarkdownLinkTarget::Rejected(MarkdownLinkRejection::OutsideRepo)
            );
        }

        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "../../etc/passwd"),
            MarkdownLinkTarget::Rejected(MarkdownLinkRejection::OutsideRepo)
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "/../../etc/passwd"),
            MarkdownLinkTarget::Rejected(MarkdownLinkRejection::OutsideRepo)
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "javascript:alert(1)"),
            MarkdownLinkTarget::Rejected(MarkdownLinkRejection::UnsupportedScheme)
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "data:text/html,hi"),
            MarkdownLinkTarget::Rejected(MarkdownLinkRejection::UnsupportedScheme)
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "file:///etc/passwd"),
            MarkdownLinkTarget::Rejected(MarkdownLinkRejection::OutsideRepo)
        );
        let inside_url = format!(
            "file://{}",
            std::fs::canonicalize(&inside).expect("canon").display()
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), &inside_url),
            MarkdownLinkTarget::LocalFile {
                path: std::fs::canonicalize(&inside).expect("canon"),
                line: None,
                anchor: None,
            }
        );
        assert_eq!(
            resolve_markdown_link_target(repo.path(), repo.path(), "./does-not-exist.md"),
            MarkdownLinkTarget::Rejected(MarkdownLinkRejection::NotFound)
        );
    }

    #[test]
    fn slugifies_headings_with_inline_markdown_unicode_and_identifiers() {
        assert_eq!(
            slugify_markdown_heading("Getting Started"),
            "getting-started"
        );
        assert_eq!(
            slugify_markdown_heading("API & `foo_bar` [Guide](https://example.com)"),
            "api--foo_bar-guide"
        );
        assert_eq!(
            slugify_markdown_heading("Instalación Rápida"),
            "instalación-rápida"
        );
        assert_eq!(slugify_markdown_heading("Hello, **World**!"), "hello-world");
    }

    #[test]
    fn finds_atx_setext_duplicate_custom_html_and_ignores_fenced_anchors() {
        let doc = "\
# Intro

```md
# Fake Heading
```

## Notes
First notes.

## Notes
Second notes.

## Instalaci\u{00f3}n & Uso

### Custom Title {#my-custom}

<a id=\"legacy-anchor\"></a>
Target paragraph.

Setext Section
==============
";
        let first_notes = find_markdown_anchor_source_range(doc, "notes").expect("first notes");
        assert_eq!(&doc[first_notes.clone()], "Notes");
        assert!(doc[first_notes.end..].starts_with("\nFirst notes."));

        let second_notes = find_markdown_anchor_source_range(doc, "notes-1").expect("second notes");
        assert_eq!(&doc[second_notes.clone()], "Notes");
        assert!(doc[second_notes.end..].starts_with("\nSecond notes."));

        // Unicode percent-encoded anchor and collapsed-hyphen fallback.
        let unicode_range =
            find_markdown_anchor_source_range(doc, "instalaci%C3%B3n--uso").expect("unicode");
        assert_eq!(&doc[unicode_range], "Instalación & Uso");
        let collapsed =
            find_markdown_anchor_source_range(doc, "instalación-uso").expect("collapsed");
        assert_eq!(&doc[collapsed], "Instalación & Uso");

        // Custom {#id} suffix.
        let custom = find_markdown_anchor_source_range(doc, "my-custom").expect("custom");
        assert_eq!(&doc[custom], "Custom Title");

        // Explicit HTML anchor extends to the following paragraph line so text is revealed.
        let html = find_markdown_anchor_source_range(doc, "legacy-anchor").expect("html");
        assert!(doc[html].contains("Target paragraph."));

        // Setext heading.
        let setext = find_markdown_anchor_source_range(doc, "setext-section").expect("setext");
        assert_eq!(&doc[setext], "Setext Section");

        // Headings inside fenced code blocks and missing anchors return None.
        assert_eq!(find_markdown_anchor_source_range(doc, "fake-heading"), None);
        assert_eq!(
            find_markdown_anchor_source_range(doc, "does-not-exist"),
            None
        );
    }
}
