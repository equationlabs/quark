//! Markdown preview normalization and image source resolution.

use std::path::{Path, PathBuf};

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
}
