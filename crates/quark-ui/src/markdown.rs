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
    let mut rest = input;
    let target_scheme = if is_dark { "dark" } else { "light" };

    while let Some(start) = find_case_insensitive(rest, "<picture") {
        out.push_str(&rest[..start]);
        let after_start = &rest[start..];
        let Some(end_rel) = find_case_insensitive(after_start, "</picture>") else {
            out.push_str(after_start);
            return out;
        };
        let block = &after_start[..end_rel + "</picture>".len()];
        rest = &after_start[end_rel + "</picture>".len()..];

        if let Some(img_tag) = resolve_picture_block(block, target_scheme) {
            out.push_str(&img_tag);
        } else {
            out.push_str(block);
        }
    }

    out.push_str(rest);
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
    let mut rest = input;

    while let Some(start) = find_case_insensitive(rest, "<p>") {
        out.push_str(&rest[..start]);
        let after_p = &rest[start + "<p>".len()..];
        let Some(end_rel) = find_case_insensitive(after_p, "</p>") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = &after_p[..end_rel];
        if let Some(inline_row) = try_parse_badge_row(inner) {
            out.push_str(&inline_row);
            rest = &after_p[end_rel + "</p>".len()..];
        } else {
            out.push_str(&rest[start..start + "<p>".len() + end_rel + "</p>".len()]);
            rest = &after_p[end_rel + "</p>".len()..];
        }
    }

    out.push_str(rest);
    out
}

fn try_parse_badge_row(inner: &str) -> Option<String> {
    let mut items = Vec::new();
    let mut scan = inner.trim();

    while !scan.is_empty() {
        let lower = scan.to_ascii_lowercase();
        if lower.starts_with("<a ") || lower.starts_with("<a>") {
            let open_end = scan.find('>')?;
            let open_tag = &scan[..=open_end];
            let href = decode_html_entities(&extract_attr(open_tag, "href")?);
            let after_open = &scan[open_end + 1..];
            let close_rel = find_case_insensitive(after_open, "</a>")?;
            let link_body = after_open[..close_rel].trim();
            let (alt, src) = parse_single_img_tag(link_body)?;
            items.push(format!("[![{alt}]({src})]({href})"));
            scan = after_open[close_rel + "</a>".len()..].trim_start();
        } else if lower.starts_with("<img") {
            let end = scan.find('>')?;
            let img_tag = &scan[..=end];
            let (alt, src) = parse_single_img_tag(img_tag)?;
            items.push(format!("![{alt}]({src})"));
            scan = scan[end + 1..].trim_start();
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
}

/// Resolves a Markdown image URI into a remote URI or local filesystem path.
#[must_use]
pub fn resolve_markdown_image_target(base_dir: &Path, uri: &str) -> ImageTarget {
    let trimmed = uri.trim();
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("data:")
    {
        return ImageTarget::Remote(trimmed.to_string());
    }

    let path = Path::new(trimmed);
    if path.is_absolute() {
        return ImageTarget::Local(PathBuf::from(trimmed));
    }

    let rel = trimmed
        .strip_prefix("./")
        .or_else(|| trimmed.strip_prefix(".\\"))
        .unwrap_or(trimmed);
    ImageTarget::Local(base_dir.join(rel))
}

/// Resolves a Markdown image URI relative to `base_dir` (the Markdown file's parent directory).
#[must_use]
pub fn resolve_markdown_image_source(base_dir: &Path, uri: &str) -> ImageSource {
    match resolve_markdown_image_target(base_dir, uri) {
        ImageTarget::Remote(u) => ImageSource::from(SharedUri::from(u)),
        ImageTarget::Local(p) => ImageSource::from(p),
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
        let base = Path::new("/tmp/repo");
        assert_eq!(
            resolve_markdown_image_target(base, "https://example.com/a.svg"),
            ImageTarget::Remote("https://example.com/a.svg".to_string())
        );
        assert_eq!(
            resolve_markdown_image_target(base, "data:image/png;base64,AAAA"),
            ImageTarget::Remote("data:image/png;base64,AAAA".to_string())
        );
        assert_eq!(
            resolve_markdown_image_target(base, "./assets/logo.svg"),
            ImageTarget::Local(PathBuf::from("/tmp/repo/assets/logo.svg"))
        );
    }
}
