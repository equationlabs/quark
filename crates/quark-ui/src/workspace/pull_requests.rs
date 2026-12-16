//! GitHub Pull Requests domain: state, thread filtering, async `GhClient` orchestration, and agent handoff.

pub(super) mod diff_view;
pub(super) mod review_panel;
pub(super) mod sidebar;
pub(super) mod thread_card;

use std::path::PathBuf;

use gpui_kit::component::input::TextareaState;
use gpui_kit::{ClipboardItem, Context, Entity, Window};
use quark_core::{
    HandoffContext, PrThreadComment, PrThreadHandoff, ReviewRequestCheck, ReviewRequestContext,
    ReviewRequestFile, format_pr_threads_for_agent, format_review_request_for_agent,
};
use quark_github::{
    GhClient, PrCheckStatus, PrReviewEvent, PrReviewThread, PullRequestDetail, PullRequestSummary,
};

use crate::diff_view::extract_hunk_context;

use super::WorkspaceView;
use super::changes::CommentDraft;

/// Filter applied to Pull Request review threads in sidebars and diff views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrThreadFilter {
    All,
    Unresolved,
    Humans,
    Bots,
}

impl PrThreadFilter {
    pub(super) const ALL: [Self; 4] = [Self::All, Self::Unresolved, Self::Humans, Self::Bots];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Unresolved => "Unresolved",
            Self::Humans => "Humans",
            Self::Bots => "Bots",
        }
    }

    pub(super) fn matches(self, thread: &PrReviewThread) -> bool {
        match self {
            Self::All => true,
            Self::Unresolved => !thread.is_resolved,
            Self::Humans => !thread.is_bot_thread(),
            Self::Bots => thread.is_bot_thread(),
        }
    }
}

/// GitHub Pull Requests list, active PR detail, thread triage, checks, and review composer.
pub(super) struct PullRequestState {
    pub(super) list: Vec<PullRequestSummary>,
    pub(super) loading: bool,
    pub(super) list_loading: bool,
    pub(super) detail_loading: bool,
    pub(super) error: Option<String>,
    pub(super) loaded_once: bool,
    pub(super) selected: Option<PullRequestDetail>,
    pub(super) selected_file: Option<PathBuf>,
    pub(super) replying_thread_id: Option<String>,
    pub(super) new_comment: Option<CommentDraft>,
    pub(super) input: Entity<TextareaState>,
    pub(super) thread_filter: PrThreadFilter,
    pub(super) summary_expanded: bool,
    pub(super) summary_height: f32,
    pub(super) summary_resize_drag: Option<(f32, f32)>,
    pub(super) checks_expanded: bool,
    pub(super) checks_loading: bool,
    pub(super) review_composer_open: bool,
    pub(super) review_event: PrReviewEvent,
    pub(super) review_input: Entity<TextareaState>,
    pub(super) review_submitting: bool,
    pub(super) diff_scroll: gpui_kit::ScrollHandle,
    pub(super) pending_scroll_thread: Option<String>,
}

#[cfg(test)]
/// Pure selection heuristic: explicit `auto_select` > currently open PR > PR matching active Git branch.
pub(super) fn select_target_pr_number(
    auto_select: Option<u64>,
    already_selected: Option<u64>,
    current_branch: Option<&str>,
    prs: &[PullRequestSummary],
) -> Option<u64> {
    auto_select.or(already_selected).or_else(|| {
        current_branch.and_then(|branch| {
            prs.iter()
                .find(|pr| pr.head_ref == branch)
                .map(|pr| pr.number)
        })
    })
}

/// Computes `(viewed_count, total_files, ratio)` for the PR review progress bar.
pub(super) fn viewed_progress(detail: &PullRequestDetail) -> (usize, usize, f32) {
    let total = detail.files.len();
    let viewed = detail
        .files
        .iter()
        .filter(|f| detail.viewed_files.contains(&f.path))
        .count();
    let ratio = if total == 0 {
        0.0
    } else {
        viewed as f32 / total as f32
    };
    (viewed, total, ratio)
}

impl WorkspaceView {
    fn gh_client(&self) -> GhClient<crate::SharedGhRunner> {
        let root = if self.remote_repo.is_some() {
            std::env::temp_dir()
        } else {
            self.repo_root.clone()
        };
        GhClient::with_runner(root, self.remote_repo.clone(), self.gh_runner.clone())
    }

    pub(super) fn refresh_prs(
        &mut self,
        auto_select: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pull_requests.loading = true;
        self.pull_requests.list_loading = true;
        self.pull_requests.error = None;
        self.pull_requests.loaded_once = true;
        let client = self.gh_client();
        let _current_branch = self.repo_snapshot.as_ref().and_then(|s| s.branch.clone());
        let already_selected = self
            .pull_requests
            .selected
            .as_ref()
            .map(|d| d.summary.number);

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.list_open_prs() })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.pull_requests.loading = false;
                view.pull_requests.list_loading = false;
                match result {
                    Ok(prs) => {
                        let target_pr = auto_select.or(already_selected);
                        view.pull_requests.list = prs;
                        view.pull_requests.error = None;
                        if let Some(num) = target_pr {
                            view.load_pr_detail(num, window, cx);
                        }
                    }
                    Err(err) => {
                        view.pull_requests.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_pr_file_viewed(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(detail) = &mut self.pull_requests.selected else {
            return;
        };
        let was_viewed = detail.viewed_files.contains(&path);
        let next_viewed = !was_viewed;
        let pr_node_id = detail.summary.node_id.clone();

        if next_viewed {
            detail.viewed_files.insert(path.clone());
        } else {
            detail.viewed_files.remove(&path);
        }
        cx.notify();

        let client = self.gh_client();
        let path_str = path.to_string_lossy().to_string();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.set_file_viewed(&pr_node_id, &path_str, next_viewed) })
                .await;

            let _ = this.update_in(cx, |view, _, cx| {
                if let Err(err) = result {
                    if let Some(detail) = &mut view.pull_requests.selected {
                        if was_viewed {
                            detail.viewed_files.insert(path);
                        } else {
                            detail.viewed_files.remove(&path);
                        }
                    }
                    view.shell.status_message =
                        Some(format!("Failed to update viewed state: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn load_pr_detail(
        &mut self,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pull_requests.loading = true;
        self.pull_requests.detail_loading = true;
        self.pull_requests.error = None;
        let client = self.gh_client();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.fetch_pr_detail(number) })
                .await;

            let _ = this.update_in(cx, |view, _window, cx| {
                view.pull_requests.loading = false;
                view.pull_requests.detail_loading = false;
                match result {
                    Ok(detail) => {
                        let switched_pr = view
                            .pull_requests
                            .selected
                            .as_ref()
                            .is_none_or(|prev| prev.summary.number != detail.summary.number);
                        if switched_pr {
                            view.pull_requests.summary_expanded = true;
                            view.pull_requests.checks_expanded = false;
                        }
                        let keep_file = view
                            .pull_requests
                            .selected_file
                            .as_ref()
                            .filter(|p| detail.files.iter().any(|f| &f.path == *p))
                            .cloned();
                        view.pull_requests.selected_file =
                            keep_file.or_else(|| detail.files.first().map(|f| f.path.clone()));
                        view.pull_requests.selected = Some(detail);
                        view.pull_requests.error = None;
                        view.sync_editor_pr_spacers(cx);
                    }
                    Err(err) => {
                        view.pull_requests.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn submit_pr_reply(
        &mut self,
        thread_id: String,
        pr_number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = self.pull_requests.input.read(cx).value().trim().to_owned();
        if body.is_empty() {
            return;
        }
        self.pull_requests.loading = true;
        let client = self.gh_client();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.reply_to_thread(&thread_id, &body) })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.pull_requests.loading = false;
                view.pull_requests.list_loading = false;
                match result {
                    Ok(()) => {
                        view.pull_requests.replying_thread_id = None;
                        view.sync_editor_pr_spacers(cx);
                        view.pull_requests
                            .input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        view.shell.status_message = Some("Posted PR reply".to_owned());
                        view.load_pr_detail(pr_number, window, cx);
                    }
                    Err(err) => {
                        view.pull_requests.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn toggle_pr_thread_resolved(
        &mut self,
        thread_id: String,
        resolved: bool,
        pr_number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pull_requests.loading = true;
        let client = self.gh_client();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.set_thread_resolved(&thread_id, resolved) })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.pull_requests.loading = false;
                view.pull_requests.list_loading = false;
                match result {
                    Ok(()) => {
                        view.shell.status_message = Some(if resolved {
                            "Resolved PR thread".to_owned()
                        } else {
                            "Reopened PR thread".to_owned()
                        });
                        view.load_pr_detail(pr_number, window, cx);
                    }
                    Err(err) => {
                        view.pull_requests.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn submit_new_pr_thread(
        &mut self,
        pr_node_id: String,
        pr_number: u64,
        path: PathBuf,
        line: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = self.pull_requests.input.read(cx).value().trim().to_owned();
        if body.is_empty() {
            return;
        }
        self.pull_requests.loading = true;
        let client = self.gh_client();
        let path_str = path.to_string_lossy().replace('\\', "/");

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { client.create_review_thread(&pr_node_id, &path_str, line, &body) },
                )
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.pull_requests.loading = false;
                view.pull_requests.list_loading = false;
                match result {
                    Ok(()) => {
                        view.pull_requests.new_comment = None;
                        view.pull_requests
                            .input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        view.shell.status_message = Some("Posted PR review comment".to_owned());
                        view.load_pr_detail(pr_number, window, cx);
                    }
                    Err(err) => {
                        view.pull_requests.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn copy_pr_threads_for_agent(
        &mut self,
        threads: &[&PrReviewThread],
        cx: &mut Context<Self>,
    ) {
        let Some(detail) = &self.pull_requests.selected else {
            return;
        };
        if threads.is_empty() {
            return;
        }

        let hunks: Vec<String> = threads
            .iter()
            .map(|t| {
                detail
                    .files
                    .iter()
                    .find(|f| f.path == t.path)
                    .and_then(|f| {
                        f.hunks.iter().find(|h| {
                            h.lines.iter().any(|l| {
                                let ln = l.new_lineno.or(l.old_lineno).unwrap_or(0);
                                ln >= t.start_line && ln <= t.line
                            })
                        })
                    })
                    .map(|h| extract_hunk_context(h, t.start_line, t.line))
                    .unwrap_or_default()
            })
            .collect();

        let comment_groups: Vec<Vec<PrThreadComment<'_>>> = threads
            .iter()
            .map(|t| {
                t.comments
                    .iter()
                    .map(|c| PrThreadComment {
                        author: &c.author,
                        body: &c.body,
                        url: Some(&c.url),
                    })
                    .collect()
            })
            .collect();

        let handoffs: Vec<PrThreadHandoff<'_>> = threads
            .iter()
            .enumerate()
            .map(|(idx, t)| PrThreadHandoff {
                file_path: &t.path,
                start_line: t.start_line,
                end_line: t.line,
                resolved: t.is_resolved,
                hunk_context: &hunks[idx],
                comments: &comment_groups[idx],
            })
            .collect();

        let ctx = HandoffContext {
            repo_name: &self.repo_name,
            branch: Some(&detail.summary.head_ref),
            pr_number: Some(detail.summary.number),
            pr_url: Some(&detail.summary.url),
        };
        let prompt = format_pr_threads_for_agent(&ctx, &handoffs);
        if !prompt.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(prompt));
            self.shell.status_message =
                Some(format!("Copied {} PR thread(s) for agent", threads.len()));
            cx.notify();
        }
    }

    pub(super) fn refresh_pr_checks(
        &mut self,
        pr_number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pull_requests.checks_loading = true;
        cx.notify();
        let client = self.gh_client();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.fetch_pr_checks(pr_number) })
                .await;

            let _ = this.update_in(cx, |view, _window, cx| {
                view.pull_requests.checks_loading = false;
                match result {
                    Ok(checks) => {
                        if let Some(detail) = &mut view.pull_requests.selected
                            && detail.summary.number == pr_number
                        {
                            detail.checks = checks;
                        }
                        view.shell.status_message = Some("Refreshed CI checks".to_owned());
                    }
                    Err(err) => {
                        view.shell.status_message =
                            Some(format!("Failed to refresh CI checks: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn copy_pr_review_request_for_agent(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = &self.pull_requests.selected else {
            return;
        };
        let files: Vec<ReviewRequestFile<'_>> = detail
            .files
            .iter()
            .map(|f| ReviewRequestFile {
                path: &f.path,
                additions: f.additions,
                deletions: f.deletions,
            })
            .collect();
        let failing_checks: Vec<ReviewRequestCheck<'_>> = detail
            .checks
            .iter()
            .filter(|c| matches!(c.status, PrCheckStatus::Fail | PrCheckStatus::Cancel))
            .map(|c| ReviewRequestCheck {
                name: &c.name,
                status_label: &c.state_label,
                link: c.link.as_deref(),
            })
            .collect();
        let diff_command = match &self.remote_repo {
            Some(slug) => format!(
                "gh pr diff {} -R {}/{}",
                detail.summary.number, slug.owner, slug.name
            ),
            None => format!("gh pr diff {}", detail.summary.number),
        };
        let ctx = ReviewRequestContext {
            repo_name: &self.repo_name,
            branch: Some(&detail.summary.head_ref),
            base_branch: Some(&detail.summary.base_ref),
            pr_number: Some(detail.summary.number),
            pr_title: Some(&detail.summary.title),
            pr_url: Some(&detail.summary.url),
            pr_body: Some(&detail.body),
            files: &files,
            failing_checks: &failing_checks,
            unresolved_thread_count: detail.summary.unresolved_threads,
            diff_command: Some(&diff_command),
        };
        let prompt = format_review_request_for_agent(&ctx);
        cx.write_to_clipboard(ClipboardItem::new_string(prompt));
        self.shell.status_message = Some(format!(
            "Copied PR #{} review prompt for your AI CLI",
            detail.summary.number
        ));
        cx.notify();
    }

    pub(super) fn submit_pr_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pull_requests.review_submitting {
            return;
        }
        let Some(detail) = &self.pull_requests.selected else {
            return;
        };

        let body = self.pull_requests.review_input.read(cx).value().to_string();
        if body.trim().is_empty()
            && matches!(
                self.pull_requests.review_event,
                PrReviewEvent::RequestChanges | PrReviewEvent::Comment
            )
        {
            self.shell.status_message =
                Some("Please enter a comment before submitting.".to_owned());
            cx.notify();
            return;
        }

        let pr_node_id = detail.summary.node_id.clone();
        let pr_number = detail.summary.number;
        let event = self.pull_requests.review_event;
        let client = self.gh_client();
        self.pull_requests.review_submitting = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let body_opt = (!body.trim().is_empty()).then_some(body.as_str());
                    client.submit_pr_review(&pr_node_id, event, body_opt)
                })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.pull_requests.review_submitting = false;
                match result {
                    Ok(()) => {
                        view.pull_requests.review_composer_open = false;
                        view.pull_requests
                            .review_input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        view.shell.status_message = Some(format!(
                            "Submitted {} review on PR #{pr_number}",
                            event.label()
                        ));
                        view.load_pr_detail(pr_number, window, cx);
                    }
                    Err(err) => {
                        view.shell.status_message = Some(format!("Failed to submit review: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::PathBuf;

    use quark_git::{FileDiff, FileGitStatus};
    use quark_github::{PrReviewComment, PrReviewThread, PullRequestDetail, PullRequestSummary};

    use super::{PrThreadFilter, select_target_pr_number, viewed_progress};

    fn sample_pr(number: u64, head_ref: &str) -> PullRequestSummary {
        PullRequestSummary {
            number,
            node_id: format!("PR_{number}"),
            title: format!("PR #{number}"),
            author: "alice".to_owned(),
            url: format!("https://github.com/org/repo/pull/{number}"),
            head_ref: head_ref.to_owned(),
            base_ref: "main".to_owned(),
            is_draft: false,
            additions: 10,
            deletions: 2,
            changed_files: 1,
            unresolved_threads: 0,
            review_decision: None,
        }
    }

    fn sample_thread(is_resolved: bool, author_is_bot: bool) -> PrReviewThread {
        PrReviewThread {
            id: "T_1".to_owned(),
            path: PathBuf::from("src/lib.rs"),
            line: 10,
            start_line: 10,
            is_resolved,
            comments: vec![PrReviewComment {
                id: "C_1".to_owned(),
                author: if author_is_bot {
                    "coderabbitai".to_owned()
                } else {
                    "alice".to_owned()
                },
                author_is_bot,
                body: "comment".to_owned(),
                url: "https://github.com/org/repo/pull/1#r1".to_owned(),
                created_at: "2026-12-16T00:00:00Z".to_owned(),
            }],
        }
    }

    #[test]
    fn thread_filter_matches_expected_buckets() {
        let human_open = sample_thread(false, false);
        let bot_resolved = sample_thread(true, true);

        assert!(PrThreadFilter::All.matches(&human_open));
        assert!(PrThreadFilter::All.matches(&bot_resolved));
        assert!(PrThreadFilter::Unresolved.matches(&human_open));
        assert!(!PrThreadFilter::Unresolved.matches(&bot_resolved));
        assert!(PrThreadFilter::Humans.matches(&human_open));
        assert!(!PrThreadFilter::Humans.matches(&bot_resolved));
        assert!(!PrThreadFilter::Bots.matches(&human_open));
        assert!(PrThreadFilter::Bots.matches(&bot_resolved));
    }

    #[test]
    fn selects_target_pr_by_priority() {
        let prs = vec![sample_pr(10, "feat/a"), sample_pr(20, "feat/b")];
        assert_eq!(
            select_target_pr_number(Some(10), Some(20), Some("feat/b"), &prs),
            Some(10)
        );
        assert_eq!(
            select_target_pr_number(None, Some(20), Some("feat/a"), &prs),
            Some(20)
        );
        assert_eq!(
            select_target_pr_number(None, None, Some("feat/b"), &prs),
            Some(20)
        );
        assert_eq!(
            select_target_pr_number(None, None, Some("main"), &prs),
            None
        );
    }

    #[test]
    fn computes_viewed_progress_ratio() {
        let detail = PullRequestDetail {
            summary: sample_pr(1, "feat/a"),
            body: String::new(),
            checks: Vec::new(),
            files: vec![
                FileDiff {
                    path: PathBuf::from("a.rs"),
                    status: FileGitStatus::Modified,
                    additions: 1,
                    deletions: 0,
                    is_binary: false,
                    truncated: false,
                    hunks: Vec::new(),
                },
                FileDiff {
                    path: PathBuf::from("b.rs"),
                    status: FileGitStatus::Modified,
                    additions: 1,
                    deletions: 0,
                    is_binary: false,
                    truncated: false,
                    hunks: Vec::new(),
                },
            ],
            threads: Vec::new(),
            viewed_files: HashSet::from([PathBuf::from("a.rs")]),
        };
        let (viewed, total, ratio) = viewed_progress(&detail);
        assert_eq!((viewed, total), (1, 2));
        assert!((ratio - 0.5).abs() < f32::EPSILON);
    }
}
