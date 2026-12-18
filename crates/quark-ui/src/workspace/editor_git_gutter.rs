//! Git diff gutter bars (3 px next to line numbers) and overview ruler (4 px right-edge strip)
//! for the active code editor buffer.

use std::collections::BTreeMap;
use std::path::Path;

use gpui_kit::{AnyElement, Context, IntoElement, ParentElement, Styled, div, px};
use quark_git::{DiffHunk, DiffLineKind, FileGitStatus};

use crate::theme::color;

use super::{WorkspaceView, status_color};

/// Visual change marker kind for a single 0-based line in the editor buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LineChangeKind {
    Added,
    Modified,
    DeletedAfter,
}

/// Computes 0-based editor line markers from structured Git diff hunks.
///
/// Contiguous deletion runs immediately followed by additions are paired as `Modified`;
/// excess additions are `Added`; pure deletion runs produce a `DeletedAfter` marker on
/// the nearest surviving boundary line.
pub(super) fn compute_line_changes(hunks: &[DiffHunk]) -> BTreeMap<usize, LineChangeKind> {
    let mut markers = BTreeMap::new();

    for hunk in hunks {
        let mut del_count: usize = 0;
        let mut add_lines: Vec<usize> = Vec::new();
        let mut last_new_line: Option<usize> = None;

        for line in &hunk.lines {
            match line.kind {
                DiffLineKind::Deletion => {
                    if !add_lines.is_empty() {
                        flush_change_run(del_count, &mut add_lines, last_new_line, &mut markers);
                        del_count = 0;
                    }
                    del_count += 1;
                }
                DiffLineKind::Addition => {
                    if let Some(new_no) = line.new_lineno {
                        let zero_based = new_no.saturating_sub(1) as usize;
                        add_lines.push(zero_based);
                        last_new_line = Some(zero_based);
                    }
                }
                DiffLineKind::Context => {
                    if del_count > 0 || !add_lines.is_empty() {
                        flush_change_run(del_count, &mut add_lines, last_new_line, &mut markers);
                        del_count = 0;
                    }
                    if let Some(new_no) = line.new_lineno {
                        last_new_line = Some(new_no.saturating_sub(1) as usize);
                    }
                }
            }
        }

        if del_count > 0 || !add_lines.is_empty() {
            flush_change_run(del_count, &mut add_lines, last_new_line, &mut markers);
        }
    }

    markers
}

fn flush_change_run(
    del_count: usize,
    add_lines: &mut Vec<usize>,
    last_new_line: Option<usize>,
    markers: &mut BTreeMap<usize, LineChangeKind>,
) {
    if add_lines.is_empty() {
        if del_count > 0 {
            let anchor = last_new_line.unwrap_or(0);
            markers
                .entry(anchor)
                .or_insert(LineChangeKind::DeletedAfter);
        }
        return;
    }

    let paired = del_count.min(add_lines.len());
    for (idx, line) in add_lines.drain(..).enumerate() {
        let kind = if idx < paired {
            LineChangeKind::Modified
        } else {
            LineChangeKind::Added
        };
        markers.insert(line, kind);
    }
}

impl WorkspaceView {
    /// Renders Git change gutter bars (left, next to line numbers) and a thin overview ruler
    /// (right edge) for the active file if it has uncommitted changes in `self.changes.file_diffs`.
    pub(super) fn render_editor_git_gutter_and_ruler(
        &self,
        abs_path: &Path,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let Ok(rel_path) = abs_path.strip_prefix(&self.repo_root) else {
            return Vec::new();
        };
        let Some(diff) = self.changes.file_diffs.iter().find(|d| d.path == rel_path) else {
            return Vec::new();
        };
        if diff.is_binary || diff.hunks.is_empty() {
            return Vec::new();
        }

        let changes = compute_line_changes(&diff.hunks);
        if changes.is_empty() {
            return Vec::new();
        }

        let p = self.palette;
        let (left_x, viewport_h, total_lines, gutter_items) = {
            let editor = self.editor.editor_state.read(cx);
            let input_bounds = editor.input_bounds();
            let Some(text_bounds) = editor.text_bounds() else {
                return Vec::new();
            };
            let gutter_width = f32::from(editor.line_number_width());
            let left_x = (f32::from(text_bounds.origin.x) - f32::from(input_bounds.origin.x)
                + gutter_width
                - 3.0)
                .max(0.0);
            let viewport_h = f32::from(input_bounds.size.height).max(1.0);
            let total_lines = (editor.value().bytes().filter(|b| *b == b'\n').count() + 1).max(1);

            let mut visible = Vec::new();
            for (&line, &kind) in &changes {
                let Some(row_bounds) = editor.row_bounds(line) else {
                    continue;
                };
                let top = f32::from(row_bounds.origin.y) - f32::from(input_bounds.origin.y);
                let height = f32::from(row_bounds.size.height).max(1.0);
                if top + height < 0.0 || top > viewport_h {
                    continue;
                }
                visible.push((top, height, kind));
            }
            (left_x, viewport_h, total_lines, visible)
        };

        let mut elements: Vec<AnyElement> = Vec::with_capacity(gutter_items.len() + 1);

        // 1. Gutter bars (3 px wide, aligned right next to line numbers).
        for (top, height, kind) in gutter_items {
            match kind {
                LineChangeKind::Added => {
                    elements.push(
                        div()
                            .absolute()
                            .top(px(top))
                            .left(px(left_x))
                            .w(px(3.0))
                            .h(px(height))
                            .bg(color(status_color(p, FileGitStatus::Added)))
                            .into_any_element(),
                    );
                }
                LineChangeKind::Modified => {
                    elements.push(
                        div()
                            .absolute()
                            .top(px(top))
                            .left(px(left_x))
                            .w(px(3.0))
                            .h(px(height))
                            .bg(color(status_color(p, FileGitStatus::Modified)))
                            .into_any_element(),
                    );
                }
                LineChangeKind::DeletedAfter => {
                    elements.push(
                        div()
                            .absolute()
                            .top(px((top + height - 1.0).max(0.0)))
                            .left(px((left_x - 1.5).max(0.0)))
                            .w(px(6.0))
                            .h(px(2.0))
                            .bg(color(status_color(p, FileGitStatus::Deleted)))
                            .into_any_element(),
                    );
                }
            }
        }

        // 2. Overview ruler (4 px strip on the right edge showing relative hunk positions).
        let ruler_ticks: Vec<AnyElement> = changes
            .iter()
            .map(|(&line, &kind)| {
                let ratio = (line as f32 / total_lines as f32).clamp(0.0, 0.99);
                let tick_y = (ratio * viewport_h).round();
                let tick_color = match kind {
                    LineChangeKind::Added => status_color(p, FileGitStatus::Added),
                    LineChangeKind::Modified => status_color(p, FileGitStatus::Modified),
                    LineChangeKind::DeletedAfter => status_color(p, FileGitStatus::Deleted),
                };
                div()
                    .absolute()
                    .top(px(tick_y))
                    .left(px(0.0))
                    .w(px(4.0))
                    .h(px(3.0))
                    .bg(color(tick_color))
                    .into_any_element()
            })
            .collect();

        elements.push(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(px(4.0))
                .children(ruler_ticks)
                .into_any_element(),
        );

        elements
    }
}

#[cfg(test)]
mod tests {
    use quark_git::{DiffHunk, DiffLine, DiffLineKind};

    use super::{LineChangeKind, compute_line_changes};

    fn line(kind: DiffLineKind, old_lineno: Option<u32>, new_lineno: Option<u32>) -> DiffLine {
        DiffLine {
            kind,
            old_lineno,
            new_lineno,
            content: String::new(),
        }
    }

    #[test]
    fn classifies_modifications_additions_and_pure_deletions() {
        let hunks = vec![
            DiffHunk {
                header: "@@ -1,4 +1,5 @@".to_owned(),
                old_start: 1,
                old_lines: 4,
                new_start: 1,
                new_lines: 5,
                lines: vec![
                    line(DiffLineKind::Context, Some(1), Some(1)),
                    // 1 deletion + 2 additions -> line 2 Modified, line 3 Added
                    line(DiffLineKind::Deletion, Some(2), None),
                    line(DiffLineKind::Addition, None, Some(2)),
                    line(DiffLineKind::Addition, None, Some(3)),
                    line(DiffLineKind::Context, Some(3), Some(4)),
                    // Pure deletion after line 4 -> DeletedAfter at 0-based line 3
                    line(DiffLineKind::Deletion, Some(4), None),
                ],
            },
            DiffHunk {
                header: "@@ -10,1 +11,0 @@".to_owned(),
                old_start: 10,
                old_lines: 1,
                new_start: 11,
                new_lines: 0,
                lines: vec![line(DiffLineKind::Deletion, Some(10), None)],
            },
        ];

        let changes = compute_line_changes(&hunks);
        assert_eq!(changes.get(&1), Some(&LineChangeKind::Modified));
        assert_eq!(changes.get(&2), Some(&LineChangeKind::Added));
        assert_eq!(changes.get(&3), Some(&LineChangeKind::DeletedAfter));
        // Pure deletion at hunk with no context/new line falls back to line 0.
        assert_eq!(changes.get(&0), Some(&LineChangeKind::DeletedAfter));
        assert_eq!(changes.len(), 4);
    }
}
