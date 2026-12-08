//! Shared Unified Diff + Inline Threads data model and split-row builder.
//!
//! Designed to power both local `Changes` (Milestone 2) and GitHub `Pull Requests` (Milestone 4).

use std::fmt::Write as _;

use quark_git::{DiffHunk, DiffLine, DiffLineKind};

/// Diff rendering mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffMode {
    #[default]
    Inline,
    Split,
}

/// Origin of an inline review thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineThreadKind {
    Local { comment_id: String },
    GitHubPr { resolved: bool, url: Option<String> },
}

/// Shared inline review thread model rendered beneath a target diff line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineThread {
    pub id: String,
    pub kind: InlineThreadKind,
    pub author: String,
    pub start_line: u32,
    pub end_line: u32,
    pub body: String,
    pub hunk_context: String,
}

/// A paired row for side-by-side (`Split`) diff rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitRow {
    pub left: Option<DiffLine>,
    pub right: Option<DiffLine>,
}

/// Pairs deletions and additions within a [`DiffHunk`] for side-by-side rendering.
#[must_use]
pub fn build_split_rows(hunk: &DiffHunk) -> Vec<SplitRow> {
    let mut rows = Vec::new();
    let mut dels: Vec<DiffLine> = Vec::new();
    let mut adds: Vec<DiffLine> = Vec::new();

    let flush_changes =
        |rows: &mut Vec<SplitRow>, dels: &mut Vec<DiffLine>, adds: &mut Vec<DiffLine>| {
            let max_len = dels.len().max(adds.len());
            for i in 0..max_len {
                rows.push(SplitRow {
                    left: dels.get(i).cloned(),
                    right: adds.get(i).cloned(),
                });
            }
            dels.clear();
            adds.clear();
        };

    for line in &hunk.lines {
        match line.kind {
            DiffLineKind::Context => {
                flush_changes(&mut rows, &mut dels, &mut adds);
                rows.push(SplitRow {
                    left: Some(line.clone()),
                    right: Some(line.clone()),
                });
            }
            DiffLineKind::Deletion => dels.push(line.clone()),
            DiffLineKind::Addition => adds.push(line.clone()),
        }
    }
    flush_changes(&mut rows, &mut dels, &mut adds);
    rows
}

/// Extracts a concise diff snippet around `start_line..=end_line` for `"Copy for Agent"`.
#[must_use]
pub fn extract_hunk_context(hunk: &DiffHunk, start_line: u32, end_line: u32) -> String {
    let lo = start_line.saturating_sub(2);
    let hi = end_line.saturating_add(2);
    let mut out = String::new();
    let _ = writeln!(out, "{}", hunk.header);

    for line in &hunk.lines {
        let lineno = line.new_lineno.or(line.old_lineno).unwrap_or(0);
        if lineno >= lo && lineno <= hi {
            let prefix = match line.kind {
                DiffLineKind::Addition => '+',
                DiffLineKind::Deletion => '-',
                DiffLineKind::Context => ' ',
            };
            let _ = writeln!(out, "{prefix}{}", line.content);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use quark_git::{DiffHunk, DiffLine, DiffLineKind};

    use super::{build_split_rows, extract_hunk_context};

    #[test]
    fn split_rows_zip_deletions_and_additions_side_by_side() {
        let hunk = DiffHunk {
            header: "@@ -1,3 +1,3 @@".to_owned(),
            old_start: 1,
            old_lines: 3,
            new_start: 1,
            new_lines: 3,
            lines: vec![
                DiffLine {
                    kind: DiffLineKind::Context,
                    old_lineno: Some(1),
                    new_lineno: Some(1),
                    content: "fn main() {".to_owned(),
                },
                DiffLine {
                    kind: DiffLineKind::Deletion,
                    old_lineno: Some(2),
                    new_lineno: None,
                    content: "    old();".to_owned(),
                },
                DiffLine {
                    kind: DiffLineKind::Addition,
                    old_lineno: None,
                    new_lineno: Some(2),
                    content: "    new();".to_owned(),
                },
                DiffLine {
                    kind: DiffLineKind::Context,
                    old_lineno: Some(3),
                    new_lineno: Some(3),
                    content: "}".to_owned(),
                },
            ],
        };

        let rows = build_split_rows(&hunk);
        assert_eq!(rows.len(), 3);
        assert_eq!(
            rows[1].left.as_ref().map(|l| l.content.as_str()),
            Some("    old();")
        );
        assert_eq!(
            rows[1].right.as_ref().map(|l| l.content.as_str()),
            Some("    new();")
        );

        let ctx = extract_hunk_context(&hunk, 2, 2);
        assert!(ctx.contains("-    old();"));
        assert!(ctx.contains("+    new();"));
    }
}
