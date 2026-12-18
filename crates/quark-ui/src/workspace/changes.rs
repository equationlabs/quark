//! Local Git changes domain: staging/commit actions, diff search, and local inline review comments.

pub(super) mod diff_view;
pub(super) mod sidebar;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::{ClipboardItem, Context, Entity, Window};
use quark_core::{
    HandoffContext, ReviewComment, ReviewRequestContext, ReviewRequestFile, ReviewStore,
    format_comments_for_agent, format_review_request_for_agent,
};
use quark_git::{
    DiffTarget, FileDiff, FileGitStatus, commit_staged, stage_all, stage_file, unstage_all,
    unstage_file,
};

use crate::diff_view::{DiffMode, collect_diff_match_lines};
use crate::theme::QuarkPalette;

use super::WorkspaceView;

/// Draft state for a new or edited inline review comment.
#[derive(Debug, Clone)]
pub(super) struct CommentDraft {
    pub(super) file_path: PathBuf,
    pub(super) start_line: u32,
    pub(super) end_line: u32,
    pub(super) hunk_context: String,
    pub(super) editing_id: Option<String>,
}

/// Local Git changes, diff viewer state, inline review comments, and quick-commit state.
pub(super) struct ChangesState {
    pub(super) diff_target: DiffTarget,
    pub(super) base_branch: Option<String>,
    pub(super) diff_mode: DiffMode,
    pub(super) file_diffs: Vec<FileDiff>,
    pub(super) selected_diff_path: Option<PathBuf>,
    pub(super) diff_find_open: bool,
    pub(super) diff_find_input: Entity<InputState>,
    pub(super) diff_find_matches: Vec<(usize, usize)>,
    pub(super) diff_find_current: usize,
    pub(super) review_store: ReviewStore,
    pub(super) composing_comment: Option<CommentDraft>,
    pub(super) comment_input: Entity<TextareaState>,
    pub(super) expanded_comment_files: HashSet<PathBuf>,
    pub(super) commit_message_input: Entity<TextareaState>,
    pub(super) committing: bool,
}

/// Maps a [`FileGitStatus`] to its theme palette foreground color.
pub(super) const fn status_color(p: QuarkPalette, status: FileGitStatus) -> u32 {
    match status {
        FileGitStatus::Added | FileGitStatus::Untracked => p.diff_add_fg,
        FileGitStatus::Deleted => p.diff_del_fg,
        FileGitStatus::Modified | FileGitStatus::Renamed => p.accent_brand,
        FileGitStatus::Conflicted => p.pr_unresolved,
    }
}

/// Pure wrap-around navigation over diff find matches.
pub(super) fn step_match_index(current: usize, len: usize, forward: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(if forward {
        (current + 1) % len
    } else if current == 0 {
        len - 1
    } else {
        current - 1
    })
}

impl WorkspaceView {
    pub(super) fn persist_comments(&mut self) {
        if let Some(state_dir) = &self.state_dir
            && let Err(err) = self.changes.review_store.save(state_dir)
        {
            self.shell.status_message = Some(format!("Failed to save review comments: {err}"));
        }
    }

    pub(super) fn copy_comments_to_clipboard(
        &mut self,
        comments: &[&ReviewComment],
        cx: &mut Context<Self>,
    ) {
        if comments.is_empty() {
            return;
        }
        let branch = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref());
        let ctx = HandoffContext {
            repo_name: &self.repo_name,
            branch,
            pr_number: None,
            pr_url: None,
            is_merge_request: false,
        };
        let prompt = format_comments_for_agent(&ctx, comments);
        cx.write_to_clipboard(ClipboardItem::new_string(prompt));
        self.shell.status_message = Some(format!("Copied {} comment(s) for Agent", comments.len()));
        cx.notify();
    }

    pub(super) fn start_or_extend_comment(
        &mut self,
        file_path: PathBuf,
        line_no: u32,
        hunk_context: String,
        shift_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if shift_held
            && let Some(draft) = &mut self.changes.composing_comment
            && draft.file_path == file_path
            && draft.editing_id.is_none()
        {
            draft.start_line = draft.start_line.min(line_no);
            draft.end_line = draft.end_line.max(line_no);
            cx.notify();
            return;
        }

        self.changes.composing_comment = Some(CommentDraft {
            file_path,
            start_line: line_no,
            end_line: line_no,
            hunk_context,
            editing_id: None,
        });
        self.changes.comment_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.notify();
    }

    pub(super) fn save_composing_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.changes.composing_comment.take() else {
            return;
        };
        let body = self
            .changes
            .comment_input
            .read(cx)
            .value()
            .trim()
            .to_owned();
        if body.is_empty() {
            cx.notify();
            return;
        }
        if let Some(edit_id) = draft.editing_id {
            self.changes.review_store.update(&edit_id, body);
        } else {
            self.changes.review_store.add(
                draft.file_path,
                draft.start_line,
                draft.end_line,
                draft.hunk_context,
                body,
            );
        }
        self.changes.comment_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.persist_comments();
        cx.notify();
    }

    pub(super) fn active_diff(&self) -> Option<&FileDiff> {
        let selected = self.changes.selected_diff_path.as_ref()?;
        self.changes
            .file_diffs
            .iter()
            .find(|d| Path::new(&d.path) == selected.as_path())
    }

    pub(super) fn refresh_diff_find_matches(&mut self, query: &str) {
        if let Some(diff) = self.active_diff() {
            self.changes.diff_find_matches = collect_diff_match_lines(diff, query);
        } else {
            self.changes.diff_find_matches.clear();
        }
        self.changes.diff_find_current = 0;
    }

    pub(super) fn step_diff_find_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(next) = step_match_index(
            self.changes.diff_find_current,
            self.changes.diff_find_matches.len(),
            forward,
        ) else {
            return;
        };
        self.changes.diff_find_current = next;
        cx.notify();
    }

    pub(super) fn copy_local_review_request_for_agent(&mut self, cx: &mut Context<Self>) {
        if self.changes.file_diffs.is_empty() {
            return;
        }
        let files: Vec<ReviewRequestFile<'_>> = self
            .changes
            .file_diffs
            .iter()
            .map(|f| ReviewRequestFile {
                path: &f.path,
                additions: f.additions,
                deletions: f.deletions,
            })
            .collect();
        let branch = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref());
        let (base_branch, diff_command) = match &self.changes.diff_target {
            DiffTarget::WorkingTree => (None, "git diff".to_owned()),
            DiffTarget::BaseBranch(base) => {
                (Some(base.as_str()), format!("git diff {base}...HEAD"))
            }
        };
        let ctx = ReviewRequestContext {
            repo_name: &self.repo_name,
            branch,
            base_branch,
            pr_number: None,
            pr_title: None,
            pr_url: None,
            pr_body: None,
            files: &files,
            failing_checks: &[],
            unresolved_thread_count: 0,
            diff_command: Some(&diff_command),
            is_merge_request: false,
        };
        let prompt = format_review_request_for_agent(&ctx);
        cx.write_to_clipboard(ClipboardItem::new_string(prompt));
        self.shell.status_message = Some("Copied local review prompt for your AI CLI".to_owned());
        cx.notify();
    }

    pub(super) fn toggle_stage_file(
        &mut self,
        rel_path: PathBuf,
        currently_staged: bool,
        cx: &mut Context<Self>,
    ) {
        let result = if currently_staged {
            unstage_file(&self.repo_root, &rel_path)
        } else {
            stage_file(&self.repo_root, &rel_path)
        };

        match result {
            Ok(()) => {
                self.refresh_repo_and_tree();
                self.shell.status_message = Some(format!(
                    "{} {}",
                    if currently_staged {
                        "Unstaged"
                    } else {
                        "Staged"
                    },
                    rel_path.display()
                ));
            }
            Err(err) => {
                self.shell.status_message = Some(format!("Git stage failed: {err}"));
            }
        }
        cx.notify();
    }

    pub(super) fn discard_file_changes(
        &mut self,
        rel_path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match quark_git::discard_file_changes(&self.repo_root, &rel_path) {
            Ok(()) => {
                let abs_path = self.repo_root.join(&rel_path);
                self.reload_active_tab_from_disk(&abs_path, window, cx);
                self.refresh_repo_and_tree();
                self.shell.status_message =
                    Some(format!("Discarded changes in {}", rel_path.display()));
            }
            Err(err) => {
                self.shell.status_message = Some(format!("Rollback failed: {err}"));
            }
        }
        cx.notify();
    }

    pub(super) fn stage_all_files(&mut self, cx: &mut Context<Self>) {
        match stage_all(&self.repo_root) {
            Ok(()) => {
                self.refresh_repo_and_tree();
                self.shell.status_message = Some("Staged all changes".to_owned());
            }
            Err(err) => {
                self.shell.status_message = Some(format!("Stage all failed: {err}"));
            }
        }
        cx.notify();
    }

    pub(super) fn unstage_all_files(&mut self, cx: &mut Context<Self>) {
        match unstage_all(&self.repo_root) {
            Ok(()) => {
                self.refresh_repo_and_tree();
                self.shell.status_message = Some("Unstaged all changes".to_owned());
            }
            Err(err) => {
                self.shell.status_message = Some(format!("Unstage all failed: {err}"));
            }
        }
        cx.notify();
    }

    pub(super) fn commit_staged_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.changes.committing || self.is_remote() {
            return;
        }
        let staged_count = self
            .repo_snapshot
            .as_ref()
            .map_or(0, |s| s.staged_paths.len());
        if staged_count == 0 {
            self.shell.status_message =
                Some("Stage at least one file before committing.".to_owned());
            cx.notify();
            return;
        }
        let message = self
            .changes
            .commit_message_input
            .read(cx)
            .value()
            .to_string();
        if message.trim().is_empty() {
            self.shell.status_message = Some("Enter a commit message first.".to_owned());
            cx.notify();
            return;
        }

        let root = self.repo_root.clone();
        self.changes.committing = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { commit_staged(&root, &message) })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.changes.committing = false;
                match result {
                    Ok(res) => {
                        view.changes
                            .commit_message_input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        view.refresh_repo_and_tree();
                        view.shell.status_message =
                            Some(format!("Committed {}: {}", res.short_oid, res.summary));
                    }
                    Err(err) => {
                        view.shell.status_message = Some(format!("Commit failed: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::step_match_index;

    #[test]
    fn steps_diff_matches_with_wrap_around() {
        assert_eq!(step_match_index(0, 0, true), None);
        assert_eq!(step_match_index(0, 3, true), Some(1));
        assert_eq!(step_match_index(2, 3, true), Some(0));
        assert_eq!(step_match_index(0, 3, false), Some(2));
        assert_eq!(step_match_index(2, 3, false), Some(1));
    }
}
