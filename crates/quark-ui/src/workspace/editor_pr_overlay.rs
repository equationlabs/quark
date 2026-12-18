//! Inline Pull Request comment cards and side-panel threads rendered alongside the Tree-sitter editor.

use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::input::{Position, Spacer, SpacerProvider};
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};
use quark_github::PrReviewThread;

use crate::SidebarView;
use crate::theme::{color, hsla_color};

use super::WorkspaceView;

fn estimate_thread_spacer_rows(
    thread: &PrReviewThread,
    is_replying: bool,
    max_chars_per_line: usize,
) -> usize {
    let chars_per_line = max_chars_per_line.max(36);
    // Card header + vertical padding + borders.
    let mut rows: usize = 3;
    for comment in &thread.comments {
        // Author header + divider.
        rows += 2;
        let body_lines: usize = comment
            .body
            .lines()
            .map(|line| line.chars().count().div_ceil(chars_per_line).max(1))
            .sum();
        rows += body_lines.clamp(1, 16);
    }
    if is_replying {
        rows += 6;
    }
    rows.clamp(4, 24)
}

/// Aggregates spacer row counts per zero-based buffer line for inline PR cards.
fn build_inline_pr_spacer_map<'a>(
    threads: impl IntoIterator<Item = &'a PrReviewThread>,
    replying_thread_id: Option<&str>,
    max_chars_per_line: usize,
) -> BTreeMap<usize, usize> {
    let mut map: BTreeMap<usize, usize> = BTreeMap::new();
    for thread in threads {
        let zero_based_line = thread.line.max(1).saturating_sub(1) as usize;
        let is_replying = replying_thread_id.is_some_and(|id| id == thread.id);
        let card_rows = estimate_thread_spacer_rows(thread, is_replying, max_chars_per_line);
        let entry = map.entry(zero_based_line).or_insert(0);
        if *entry > 0 {
            *entry += 1;
        }
        *entry = (*entry + card_rows).min(30);
    }
    map
}

/// Supplies blank spacer rows below editor lines that host inline PR comment cards.
struct PrThreadSpacerProvider {
    rows_by_line: BTreeMap<usize, usize>,
    background: Option<gpui_kit::Hsla>,
}

impl SpacerProvider for PrThreadSpacerProvider {
    fn spacers(&self, lines: Range<usize>, _cx: &gpui_kit::App) -> Vec<Spacer> {
        self.rows_by_line
            .range(lines)
            .map(|(&line, &rows)| {
                let spacer = Spacer::below(line, rows);
                match self.background {
                    Some(bg) => spacer.with_background(bg),
                    None => spacer,
                }
            })
            .collect()
    }
}

impl WorkspaceView {
    pub(super) fn active_file_pr_threads(&self) -> Vec<PrReviewThread> {
        let Some(detail) = &self.pull_requests.selected else {
            return Vec::new();
        };
        let Some(active_rel_path) = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .and_then(|t| t.abs_path.strip_prefix(&self.repo_root).ok())
        else {
            return Vec::new();
        };
        detail
            .threads
            .iter()
            .filter(|t| t.path.as_path() == active_rel_path)
            .cloned()
            .collect()
    }

    pub(super) fn sync_editor_pr_spacers(&mut self, cx: &mut Context<Self>) {
        let is_preview_or_notice = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .is_some_and(|t| t.preview_mode || t.notice.is_some());

        let next_map = if !self.editor.inline_pr_cards_enabled || is_preview_or_notice {
            BTreeMap::new()
        } else {
            let threads = self.active_file_pr_threads();
            let filtered: Vec<&PrReviewThread> = threads
                .iter()
                .filter(|t| self.pull_requests.thread_filter.matches(t))
                .collect();
            let max_chars = {
                let editor = self.editor.editor_state.read(cx);
                let gutter = f32::from(editor.line_number_width());
                editor.text_bounds().map_or(72, |b| {
                    ((f32::from(b.size.width) - gutter - 64.0) / 8.0).max(36.0) as usize
                })
            };
            build_inline_pr_spacer_map(
                filtered,
                self.pull_requests.replying_thread_id.as_deref(),
                max_chars,
            )
        };

        if next_map == self.editor.last_inline_spacer_map {
            return;
        }
        self.editor.last_inline_spacer_map = next_map.clone();

        if next_map.is_empty() {
            self.editor.editor_state.update(cx, |editor, cx| {
                editor.set_spacer_provider(None, cx);
            });
        } else {
            let provider: Rc<dyn SpacerProvider> = Rc::new(PrThreadSpacerProvider {
                rows_by_line: next_map,
                background: Some(hsla_color(self.palette.bg_canvas)),
            });
            self.editor.editor_state.update(cx, |editor, cx| {
                editor.set_spacer_provider(Some(provider), cx);
            });
        }
    }

    pub(super) fn render_editor_inline_pr_overlay(
        &self,
        pr_number: u64,
        threads: &[PrReviewThread],
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let (left_offset, card_width, positioned_lines) = {
            let editor = self.editor.editor_state.read(cx);
            let input_bounds = editor.input_bounds();
            let Some(text_bounds) = editor.text_bounds() else {
                return Vec::new();
            };
            let gutter_width = f32::from(editor.line_number_width());
            let line_height_px = editor
                .line_height()
                .map(f32::from)
                .unwrap_or_else(|| {
                    f32::from(self.effective_font_size()) * self.settings.line_height
                })
                .max(14.0);

            let mut by_line: BTreeMap<usize, Vec<&PrReviewThread>> = BTreeMap::new();
            for thread in threads {
                if self.pull_requests.thread_filter.matches(thread) {
                    let zero_based = thread.line.max(1).saturating_sub(1) as usize;
                    by_line.entry(zero_based).or_default().push(thread);
                }
            }

            let mut items = Vec::new();
            for (line, line_threads) in by_line {
                let Some(row_bounds) = editor.row_bounds(line) else {
                    continue;
                };
                let Some(&spacer_rows) = self.editor.last_inline_spacer_map.get(&line) else {
                    continue;
                };
                if spacer_rows == 0 {
                    continue;
                }
                let top_offset = f32::from(row_bounds.origin.y) + f32::from(row_bounds.size.height)
                    - f32::from(input_bounds.origin.y)
                    + 4.0;
                let max_height = (spacer_rows as f32 * line_height_px - 8.0).max(line_height_px);
                items.push((line, top_offset, max_height, line_threads));
            }
            let left_offset = (f32::from(text_bounds.origin.x) - f32::from(input_bounds.origin.x)
                + gutter_width
                + 8.0)
                .max(0.0);
            let card_width = (f32::from(text_bounds.size.width) - gutter_width - 24.0).max(260.0);
            (left_offset, card_width, items)
        };

        let mut overlays = Vec::new();
        for (line, top_offset, max_height, line_threads) in positioned_lines {
            let cards: Vec<gpui_kit::AnyElement> = line_threads
                .into_iter()
                .map(|thread| self.render_pr_thread_card(pr_number, thread, "inline", false, cx))
                .collect();

            overlays.push(
                div()
                    .id(SharedString::from(format!("inline-pr-line-{line}")))
                    .absolute()
                    .top(px(top_offset))
                    .left(px(left_offset))
                    .w(px(card_width))
                    .max_h(px(max_height))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(cards)
                    .into_any_element(),
            );
        }

        overlays
    }

    pub(super) fn render_editor_pr_threads_panel(
        &self,
        pr_number: u64,
        threads: &[PrReviewThread],
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;

        let header = div()
            .h(px(32.))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(color(p.text_primary))
                    .child(format!(
                        "{} {}{pr_number} THREADS ({})",
                        match self.active_forge() {
                            quark_forge::ForgeKind::GitHub => "PR",
                            quark_forge::ForgeKind::GitLab => "MR",
                        },
                        self.active_forge().request_prefix(),
                        threads.len()
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("editor-pr-back-to-diff")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(color(p.bg_elevated))
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.shell.active_view = SidebarView::PullRequests;
                                cx.notify();
                            }))
                            .child(match self.active_forge() {
                                quark_forge::ForgeKind::GitHub => "PR Diff",
                                quark_forge::ForgeKind::GitLab => "MR Diff",
                            }),
                    )
                    .child(
                        div()
                            .id("editor-pr-panel-close")
                            .px_1()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.editor.pr_threads_visible = false;
                                cx.notify();
                            }))
                            .child("×"),
                    ),
            );

        let filtered_threads: Vec<&PrReviewThread> = threads
            .iter()
            .filter(|t| self.pull_requests.thread_filter.matches(t))
            .collect();

        let filter_bar = div()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(self.render_pr_thread_filter_bar("editor-pr-filter", cx));

        let body = if filtered_threads.is_empty() {
            div()
                .flex_1()
                .p_4()
                .text_xs()
                .text_color(color(p.text_muted))
                .child("No threads match this filter.")
                .into_any_element()
        } else {
            div()
                .id("editor-pr-threads-scroll")
                .flex_1()
                .overflow_y_scroll()
                .py_2()
                .flex()
                .flex_col()
                .gap_2()
                .children(
                    filtered_threads
                        .into_iter()
                        .enumerate()
                        .map(|(idx, thread)| {
                            let target_line = thread.line.max(1);
                            let line_label = if thread.start_line == thread.line {
                                format!("Line {}", thread.line)
                            } else {
                                format!("Lines {}-{}", thread.start_line, thread.line)
                            };

                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div().px_4().flex().items_center().justify_between().child(
                                        div()
                                            .id(("editor-pr-jump-line", idx))
                                            .px_2()
                                            .py(px(2.))
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(color(p.bg_elevated))
                                            .text_xs()
                                            .text_color(color(p.accent_brand))
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                let pos =
                                                    Position::new(target_line.saturating_sub(1), 0);
                                                view.editor.editor_state.update(cx, |state, cx| {
                                                    state.set_cursor_position(pos, window, cx);
                                                });
                                            }))
                                            .child(line_label),
                                    ),
                                )
                                .child(self.render_pr_inline_thread(pr_number, thread, cx))
                        }),
                )
                .into_any_element()
        };

        div()
            .w(px(340.))
            .flex_shrink_0()
            .h_full()
            .bg(color(p.bg_canvas))
            .border_l_1()
            .border_color(color(p.border_subtle))
            .flex()
            .flex_col()
            .child(header)
            .child(filter_bar)
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use quark_github::{PrReviewComment, PrReviewThread};

    use super::{build_inline_pr_spacer_map, estimate_thread_spacer_rows};

    fn sample_thread(id: &str, line: u32, body: &str) -> PrReviewThread {
        PrReviewThread {
            id: id.to_owned(),
            path: PathBuf::from("src/lib.rs"),
            line,
            start_line: line,
            is_resolved: false,
            comments: vec![PrReviewComment {
                id: "1".to_owned(),
                author: "alice".to_owned(),
                author_is_bot: false,
                avatar_url: None,
                body: body.to_owned(),
                created_at: String::new(),
                url: String::new(),
            }],
        }
    }

    #[test]
    fn spacer_map_converts_one_based_lines_and_merges_same_line() {
        let t1 = sample_thread("t1", 10, "First comment");
        let t2 = sample_thread("t2", 10, "Second comment");
        let t3 = sample_thread("t3", 25, "Another line");

        let map = build_inline_pr_spacer_map([&t1, &t2, &t3], None, 80);
        assert_eq!(map.len(), 2);
        assert!(map.contains_key(&9));
        assert!(map.contains_key(&24));

        let single_rows = estimate_thread_spacer_rows(&t1, false, 80);
        assert!(map[&9] > single_rows);
    }

    #[test]
    fn replying_increases_estimated_spacer_rows() {
        let t1 = sample_thread("t1", 5, "Needs a fix");
        let normal = estimate_thread_spacer_rows(&t1, false, 80);
        let replying = estimate_thread_spacer_rows(&t1, true, 80);
        assert!(replying > normal);
    }
}
