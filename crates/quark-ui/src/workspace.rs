//! Main Quark workspace window, right-side 3-view sidebar, and Tree-sitter editor.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{
    Editor, EditorState, Input, InputEvent, InputState, Position, Spacer, SpacerProvider, Textarea,
    TextareaState,
};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::theme::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext, ClipboardItem, Context, Entity, FocusHandle, HighlightStyle, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, StyleRefinement, Styled,
    Window, div, img, px, rems,
};
use quark_core::{
    FileNode, FileTree, FuzzyMatch, HandoffContext, PrThreadComment, PrThreadHandoff,
    ReviewComment, ReviewRequestCheck, ReviewRequestContext, ReviewRequestFile, ReviewStore,
    SearchOptions, SearchResults, Settings, SettingsEvent, SettingsWatcher, SidebarPosition,
    WorkspaceEvent, WorkspaceState, WorkspaceWatcher, default_data_dir, format_comments_for_agent,
    format_pr_threads_for_agent, format_review_request_for_agent, fuzzy_find_files, search_project,
    workspace_state_dir,
};
use quark_git::{
    BranchEntry, DiffHunk, DiffLine, DiffLineKind, DiffTarget, FileDiff, FileGitStatus,
    RepoSnapshot, WorktreeEntry, checkout_local_branch, commit_staged, compute_diff,
    detect_base_branch, inspect_repo, list_local_branches, list_worktrees, stage_all, stage_file,
    unstage_all, unstage_file,
};
use quark_github::{
    GhClient, PrCheckStatus, PrChecksRollupState, PrReviewEvent, PrReviewThread, PullRequestDetail,
    PullRequestSummary, RepoSlug, summarize_pr_checks,
};
use quark_terminal::{TerminalConfig, TerminalSession};

use crate::assets::{FileIcon, resolve_file_icon};
use crate::diff_view::{
    DiffMode, build_split_rows, collect_diff_match_lines, extract_hunk_context, format_diff_patch,
};
use crate::language::{
    FileContent, IndentationInfo, PreviewKind, detect_indentation, detect_language,
    detect_preview_kind, read_file_for_editor,
};
use crate::markdown::{normalize_markdown_for_preview, resolve_markdown_image_source};
use crate::terminal_view::{
    keystroke_to_pty_bytes, resolve_terminal_colors, snapshot_to_clipboard_text,
};
use crate::theme::{QuarkPalette, color, hsla_color, rgba_color, sync_gpui_theme};
use crate::{
    CloseActiveTab, CloseWindow, DismissOverlay, LaunchConfig, OpenFuzzyFinder, OpenProjectSearch,
    OpenSettings, SaveActiveFile, SidebarView, ToggleSidebar, ToggleTerminal, ZoomIn, ZoomOut,
    ZoomReset,
};

/// An open file tab in the editor.
#[derive(Debug, Clone)]
struct OpenTab {
    /// Absolute path on disk (allows opening `~/.config/quark/settings.json` too).
    abs_path: PathBuf,
    /// Display title in the tab bar.
    title: String,
    /// Whether the buffer has unsaved edits.
    dirty: bool,
    /// Non-editable notice when the file is binary, too large, or unreadable.
    notice: Option<String>,
    /// Rich preview kind when the file is Markdown, SVG, or a raster image.
    preview_kind: Option<PreviewKind>,
    /// Whether the tab is currently showing its rich preview instead of raw source.
    preview_mode: bool,
    /// Detected indentation style for the file.
    indentation: IndentationInfo,
    /// Byte size when displaying a raster image preview.
    image_size_bytes: Option<u64>,
}

/// Draft state for a new or edited inline review comment.
#[derive(Debug, Clone)]
struct CommentDraft {
    file_path: PathBuf,
    start_line: u32,
    end_line: u32,
    hunk_context: String,
    editing_id: Option<String>,
}

/// Active modal overlay in the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverlayKind {
    FuzzyFinder,
    ProjectSearch,
    BranchSwitcher,
}

/// Unified target item inside the top-bar branch & worktree switcher.
#[derive(Debug, Clone)]
enum SwitcherItem {
    Worktree(PathBuf),
    Branch(String),
}

/// Filter applied to Pull Request review threads in sidebars and diff views.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrThreadFilter {
    All,
    Unresolved,
    Humans,
    Bots,
}

impl PrThreadFilter {
    const ALL: [Self; 4] = [Self::All, Self::Unresolved, Self::Humans, Self::Bots];

    const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Unresolved => "Unresolved",
            Self::Humans => "Humans",
            Self::Bots => "Bots",
        }
    }

    fn matches(self, thread: &PrReviewThread) -> bool {
        match self {
            Self::All => true,
            Self::Unresolved => !thread.is_resolved,
            Self::Humans => !thread.is_bot_thread(),
            Self::Bots => thread.is_bot_thread(),
        }
    }
}

/// Estimates how many editor spacer rows a single PR thread card requires.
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

/// Root GPUI view for a single Quark repository window.
pub struct WorkspaceView {
    repo_root: PathBuf,
    repo_name: String,
    remote_repo: Option<RepoSlug>,
    settings_path: PathBuf,
    settings: Settings,
    palette: QuarkPalette,
    state_dir: Option<PathBuf>,
    sidebar_visible: bool,
    active_view: SidebarView,
    modified_only: bool,
    repo_snapshot: Option<RepoSnapshot>,
    file_tree: FileTree,
    expanded_dirs: HashSet<PathBuf>,
    diff_target: DiffTarget,
    base_branch: Option<String>,
    diff_mode: DiffMode,
    file_diffs: Vec<FileDiff>,
    selected_diff_path: Option<PathBuf>,
    diff_find_open: bool,
    diff_find_input: Entity<InputState>,
    diff_find_matches: Vec<(usize, usize)>,
    diff_find_current: usize,
    review_store: ReviewStore,
    composing_comment: Option<CommentDraft>,
    comment_input: Entity<TextareaState>,
    tabs: Vec<OpenTab>,
    active_tab: Option<usize>,
    editor_state: Entity<EditorState>,
    zoom_offset: i16,
    active_overlay: Option<OverlayKind>,
    fuzzy_input: Entity<InputState>,
    fuzzy_results: Vec<FuzzyMatch>,
    fuzzy_selected: usize,
    switcher_filter_input: Entity<InputState>,
    switcher_branches: Vec<BranchEntry>,
    switcher_worktrees: Vec<WorktreeEntry>,
    switcher_selected: usize,
    switcher_error: Option<String>,
    search_input: Entity<InputState>,
    search_options: SearchOptions,
    search_results: SearchResults,
    search_selected: usize,
    search_error: Option<String>,
    terminal_visible: bool,
    terminal_session: Option<TerminalSession>,
    terminal_error: Option<String>,
    terminal_focus: FocusHandle,
    terminal_cursor_visible: bool,
    terminal_cursor_last_toggle: Instant,
    pr_list: Vec<PullRequestSummary>,
    pr_loading: bool,
    pr_error: Option<String>,
    pr_loaded_once: bool,
    selected_pr: Option<PullRequestDetail>,
    selected_pr_file: Option<PathBuf>,
    replying_thread_id: Option<String>,
    pr_new_comment: Option<CommentDraft>,
    pr_input: Entity<TextareaState>,
    editor_pr_threads_visible: bool,
    editor_inline_pr_cards_enabled: bool,
    last_inline_spacer_map: BTreeMap<usize, usize>,
    expanded_comment_files: HashSet<PathBuf>,
    pr_thread_filter: PrThreadFilter,
    pr_summary_expanded: bool,
    pr_summary_height: f32,
    pr_summary_resize_drag: Option<(f32, f32)>,
    sidebar_width: f32,
    sidebar_resize_drag: Option<(f32, f32)>,
    pr_checks_expanded: bool,
    pr_checks_loading: bool,
    pr_review_composer_open: bool,
    pr_review_event: PrReviewEvent,
    pr_review_input: Entity<TextareaState>,
    pr_review_submitting: bool,
    commit_message_input: Entity<TextareaState>,
    committing: bool,
    pr_diff_scroll: gpui_kit::ScrollHandle,
    pending_pr_scroll_thread: Option<String>,
    status_message: Option<String>,
    _workspace_watcher: Option<WorkspaceWatcher>,
    _settings_watcher: Option<SettingsWatcher>,
}

impl WorkspaceView {
    /// Initializes the workspace state, file tree, watchers, and Tree-sitter editor.
    pub fn new(config: LaunchConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let remote_repo = config.remote_repo.clone();
        let is_remote = remote_repo.is_some();
        let repo_root = if is_remote {
            config.repo_root
        } else {
            fs::canonicalize(&config.repo_root).unwrap_or(config.repo_root)
        };
        let repo_name = if let Some(slug) = &remote_repo {
            format!("{}/{}", slug.owner, slug.name)
        } else {
            repo_root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("quark")
                .to_owned()
        };

        let settings_path = Settings::default_path()
            .unwrap_or_else(|| PathBuf::from("Library/Application Support/Quark/settings.json"));
        let settings = Settings::load_from_path(&settings_path).unwrap_or_default();
        let palette = QuarkPalette::from_settings(&settings);
        sync_gpui_theme(&settings, Some(window), cx);

        let state_dir = if is_remote {
            None
        } else {
            default_data_dir().map(|dir| workspace_state_dir(&dir, &repo_root))
        };
        let persisted = state_dir
            .as_deref()
            .and_then(|dir| WorkspaceState::load(dir).ok())
            .unwrap_or_default();

        let repo_snapshot = if is_remote {
            None
        } else {
            inspect_repo(&repo_root).ok().flatten()
        };
        let empty_statuses = BTreeMap::new();
        let statuses = repo_snapshot
            .as_ref()
            .map_or(&empty_statuses, |s| &s.statuses);
        let file_tree = if is_remote {
            FileTree {
                root: repo_root.clone(),
                nodes: Vec::new(),
            }
        } else {
            FileTree::scan(&repo_root, statuses).unwrap_or_else(|_| FileTree {
                root: repo_root.clone(),
                nodes: Vec::new(),
            })
        };

        let workspace_watcher = if is_remote {
            None
        } else {
            WorkspaceWatcher::new(&repo_root, 75).ok()
        };
        let settings_watcher = SettingsWatcher::new(&settings_path).ok();

        let diff_target = DiffTarget::WorkingTree;
        let base_branch = if is_remote {
            None
        } else {
            detect_base_branch(&repo_root)
        };
        let file_diffs = if is_remote {
            Vec::new()
        } else {
            compute_diff(&repo_root, &diff_target).unwrap_or_default()
        };
        let selected_diff_path = file_diffs.first().map(|d| d.path.clone());
        let review_store = state_dir
            .as_deref()
            .and_then(|dir| ReviewStore::load(dir).ok())
            .unwrap_or_default();

        let editor_state = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .searchable(true)
                .soft_wrap(settings.editor.word_wrap)
        });
        cx.observe(&editor_state, |_view, _editor, cx| {
            cx.notify();
        })
        .detach();
        let comment_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("Write review feedback for your AI agent...")
        });
        let fuzzy_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search files by name..."));
        let switcher_filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Filter local branches or worktrees...")
        });
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search text across project..."));
        let diff_find_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find in diff..."));
        let pr_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("Write a reply or review comment...")
        });
        let pr_review_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Review summary (required for Request Changes / Comment)...")
        });
        let commit_message_input =
            cx.new(|cx| TextareaState::new(window, cx).placeholder("Commit message..."));
        let terminal_focus = cx.focus_handle();

        cx.subscribe_in(
            &fuzzy_input,
            window,
            |view, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    view.fuzzy_results = fuzzy_find_files(&view.file_tree.nodes, &query, 40);
                    view.fuzzy_selected = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(hit) = view.fuzzy_results.get(view.fuzzy_selected).cloned() {
                        view.active_overlay = None;
                        view.active_view = SidebarView::Files;
                        let abs = view.repo_root.join(&hit.rel_path);
                        view.open_file_path(&abs, window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(
            &switcher_filter_input,
            window,
            |view, _state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    view.switcher_selected = 0;
                    view.switcher_error = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    view.activate_selected_switcher_item(window, cx);
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(
            &search_input,
            window,
            |view, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    view.run_project_search(&query);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(hit) = view
                        .search_results
                        .matches
                        .get(view.search_selected)
                        .cloned()
                    {
                        view.active_overlay = None;
                        view.open_file_at_line(
                            &hit.rel_path,
                            hit.line_number,
                            hit.column,
                            window,
                            cx,
                        );
                    }
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(
            &diff_find_input,
            window,
            |view, state, event: &InputEvent, _window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    view.refresh_diff_find_matches(&query);
                    cx.notify();
                }
                InputEvent::PressEnter { secondary, shift } => {
                    view.step_diff_find_match(!(*secondary || *shift), cx);
                }
                _ => {}
            },
        )
        .detach();

        let inline_pr_comments = settings.editor.inline_pr_comments;
        let mut view = Self {
            repo_root,
            repo_name,
            remote_repo,
            settings_path,
            settings,
            palette,
            state_dir,
            sidebar_visible: persisted.sidebar_visible,
            active_view: config.initial_view,
            modified_only: persisted.modified_only_filter,
            repo_snapshot,
            file_tree,
            expanded_dirs: HashSet::new(),
            diff_target,
            base_branch,
            diff_mode: DiffMode::Inline,
            file_diffs,
            selected_diff_path,
            diff_find_open: false,
            diff_find_input,
            diff_find_matches: Vec::new(),
            diff_find_current: 0,
            review_store,
            composing_comment: None,
            comment_input,
            tabs: Vec::new(),
            active_tab: None,
            editor_state,
            zoom_offset: 0,
            active_overlay: None,
            fuzzy_input,
            fuzzy_results: Vec::new(),
            fuzzy_selected: 0,
            switcher_filter_input,
            switcher_branches: Vec::new(),
            switcher_worktrees: Vec::new(),
            switcher_selected: 0,
            switcher_error: None,
            search_input,
            search_options: SearchOptions::default(),
            search_results: SearchResults::default(),
            search_selected: 0,
            search_error: None,
            terminal_visible: false,
            terminal_session: None,
            terminal_error: None,
            terminal_focus,
            terminal_cursor_visible: true,
            terminal_cursor_last_toggle: Instant::now(),
            pr_list: Vec::new(),
            pr_loading: false,
            pr_error: None,
            pr_loaded_once: false,
            selected_pr: None,
            selected_pr_file: None,
            replying_thread_id: None,
            pr_new_comment: None,
            pr_input,
            editor_pr_threads_visible: false,
            editor_inline_pr_cards_enabled: inline_pr_comments,
            last_inline_spacer_map: BTreeMap::new(),
            expanded_comment_files: HashSet::new(),
            pr_thread_filter: PrThreadFilter::All,
            pr_summary_expanded: true,
            pr_summary_height: 220.0,
            pr_summary_resize_drag: None,
            sidebar_width: 280.0,
            sidebar_resize_drag: None,
            pr_checks_expanded: false,
            pr_checks_loading: false,
            pr_review_composer_open: false,
            pr_review_event: PrReviewEvent::Approve,
            pr_review_input,
            pr_review_submitting: false,
            commit_message_input,
            committing: false,
            pr_diff_scroll: gpui_kit::ScrollHandle::new(),
            pending_pr_scroll_thread: None,
            status_message: None,
            _workspace_watcher: workspace_watcher,
            _settings_watcher: settings_watcher,
        };

        for rel in persisted.open_files {
            let abs = view.repo_root.join(rel);
            if abs.is_file() {
                view.open_file_path(&abs, window, cx);
            }
        }
        if let Some(active_rel) = persisted.active_file {
            let active_abs = view.repo_root.join(active_rel);
            if let Some(idx) = view.tabs.iter().position(|t| t.abs_path == active_abs) {
                view.select_tab(idx, window, cx);
            }
        }

        view.spawn_watcher_loop(window, cx);
        if config.initial_view == SidebarView::PullRequests {
            view.refresh_prs(config.pr_number, window, cx);
        } else if view.remote_repo.is_none()
            && view
                .repo_snapshot
                .as_ref()
                .and_then(|s| s.branch.as_deref())
                .is_some_and(|b| b != "main" && b != "master")
        {
            view.refresh_prs(None, window, cx);
        }
        view
    }

    fn spawn_watcher_loop(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let keep_running = this.update_in(cx, |view, window, cx| {
                    view.poll_watchers(window, cx);
                });
                if keep_running.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn poll_watchers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .terminal_session
            .as_ref()
            .is_some_and(TerminalSession::take_dirty)
        {
            cx.notify();
        }
        if self.terminal_visible
            && self.terminal_cursor_last_toggle.elapsed() >= Duration::from_millis(530)
        {
            self.terminal_cursor_visible = !self.terminal_cursor_visible;
            self.terminal_cursor_last_toggle = Instant::now();
            cx.notify();
        }

        let mut changed_paths = Vec::new();
        if let Some(watcher) = &self._workspace_watcher {
            while let Ok(WorkspaceEvent::FilesChanged(paths)) = watcher.receiver().try_recv() {
                changed_paths.extend(paths);
            }
        }

        if !changed_paths.is_empty() {
            self.refresh_repo_and_tree();
            if let Some(idx) = self.active_tab
                && let Some(tab) = self.tabs.get(idx)
                && !tab.dirty
                && changed_paths.iter().any(|p| p == &tab.abs_path)
            {
                let path = tab.abs_path.clone();
                self.reload_active_tab_from_disk(&path, window, cx);
            }
            cx.notify();
        }

        let mut latest_settings: Option<Settings> = None;
        let mut latest_invalid: Option<String> = None;
        if let Some(watcher) = &self._settings_watcher {
            while let Ok(event) = watcher.receiver().try_recv() {
                match event {
                    SettingsEvent::Reloaded(s) => {
                        latest_settings = Some(s);
                        latest_invalid = None;
                    }
                    SettingsEvent::Invalid { message } => {
                        latest_invalid = Some(message);
                    }
                }
            }
        }

        if let Some(new_settings) = latest_settings {
            let prev_inline = self.settings.editor.inline_pr_comments;
            self.settings = new_settings;
            if self.settings.editor.inline_pr_comments != prev_inline {
                self.editor_inline_pr_cards_enabled = self.settings.editor.inline_pr_comments;
            }
            self.palette = QuarkPalette::from_settings(&self.settings);
            sync_gpui_theme(&self.settings, Some(window), cx);
            self.sync_editor_pr_spacers(cx);
            self.status_message = Some("Settings reloaded".to_owned());
            cx.notify();
        } else if let Some(msg) = latest_invalid {
            self.status_message = Some(format!("Invalid settings.json: {msg}"));
            cx.notify();
        }
    }

    fn refresh_repo_and_tree(&mut self) {
        self.repo_snapshot = inspect_repo(&self.repo_root).ok().flatten();
        let empty = BTreeMap::new();
        let statuses = self.repo_snapshot.as_ref().map_or(&empty, |s| &s.statuses);
        if let Ok(tree) = FileTree::scan(&self.repo_root, statuses) {
            self.file_tree = tree;
        }
        self.file_diffs = compute_diff(&self.repo_root, &self.diff_target).unwrap_or_default();
        if self
            .selected_diff_path
            .as_ref()
            .is_none_or(|p| !self.file_diffs.iter().any(|d| &d.path == p))
        {
            self.selected_diff_path = self.file_diffs.first().map(|d| d.path.clone());
        }
    }

    fn persist_comments(&self) {
        if let Some(state_dir) = &self.state_dir {
            let _ = self.review_store.save(state_dir);
        }
    }

    fn copy_comments_to_clipboard(&mut self, comments: &[&ReviewComment], cx: &mut Context<Self>) {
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
        };
        let prompt = format_comments_for_agent(&ctx, comments);
        cx.write_to_clipboard(ClipboardItem::new_string(prompt));
        self.status_message = Some(format!("Copied {} comment(s) for Agent", comments.len()));
        cx.notify();
    }

    fn start_or_extend_comment(
        &mut self,
        file_path: PathBuf,
        line_no: u32,
        hunk_context: String,
        shift_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if shift_held
            && let Some(draft) = &mut self.composing_comment
            && draft.file_path == file_path
            && draft.editing_id.is_none()
        {
            draft.start_line = draft.start_line.min(line_no);
            draft.end_line = draft.end_line.max(line_no);
            cx.notify();
            return;
        }

        self.composing_comment = Some(CommentDraft {
            file_path,
            start_line: line_no,
            end_line: line_no,
            hunk_context,
            editing_id: None,
        });
        self.comment_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        cx.notify();
    }

    fn save_composing_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.composing_comment.take() else {
            return;
        };
        let body = self.comment_input.read(cx).value().trim().to_owned();
        if body.is_empty() {
            cx.notify();
            return;
        }
        if let Some(edit_id) = draft.editing_id {
            self.review_store.update(&edit_id, body);
        } else {
            self.review_store.add(
                draft.file_path,
                draft.start_line,
                draft.end_line,
                draft.hunk_context,
                body,
            );
        }
        self.comment_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
        });
        self.persist_comments();
        cx.notify();
    }

    fn reload_active_tab_from_disk(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.active_tab else {
            return;
        };
        match read_file_for_editor(path) {
            FileContent::Text(text) => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.notice = None;
                }
                let lang = detect_language(path).map(|l| l.id);
                self.editor_state.update(cx, |editor, cx| {
                    if let Some(lang_id) = lang {
                        editor.set_highlighter(lang_id, cx);
                    }
                    editor.set_value(text, window, cx);
                });
                self.status_message = Some("Reloaded from disk".to_owned());
            }
            FileContent::Image { size_bytes } => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.notice = None;
                    tab.preview_mode = true;
                    tab.image_size_bytes = Some(size_bytes);
                }
                self.status_message = Some("Reloaded from disk".to_owned());
            }
            FileContent::Binary => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.notice = Some("Binary file — preview not supported.".to_owned());
                }
            }
            FileContent::TooLarge { size_bytes } => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.notice = Some(format!(
                        "File too large ({:.1} MiB) — limit is 5.0 MiB.",
                        size_bytes as f64 / (1024.0 * 1024.0)
                    ));
                }
            }
            FileContent::ReadError(err) => {
                if let Some(tab) = self.tabs.get_mut(idx) {
                    tab.notice = Some(format!("Unable to read file: {err}"));
                }
            }
        }
    }

    fn open_file_path(&mut self, abs_path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(existing) = self.tabs.iter().position(|t| t.abs_path == abs_path) {
            self.select_tab(existing, window, cx);
            return;
        }

        let title = abs_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("untitled")
            .to_owned();

        let preview_kind = detect_preview_kind(abs_path);
        let preview_mode = matches!(preview_kind, Some(PreviewKind::RasterImage));

        self.tabs.push(OpenTab {
            abs_path: abs_path.to_path_buf(),
            title,
            dirty: false,
            notice: None,
            preview_kind,
            preview_mode,
            indentation: IndentationInfo {
                use_tabs: self.settings.editor.use_tabs,
                width: self.settings.editor.tab_size,
            },
            image_size_bytes: None,
        });
        let idx = self.tabs.len() - 1;
        self.select_tab(idx, window, cx);
        self.persist_state();
    }

    fn select_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        self.active_tab = Some(idx);
        let path = self.tabs[idx].abs_path.clone();
        match read_file_for_editor(&path) {
            FileContent::Text(text) => {
                self.tabs[idx].notice = None;
                self.tabs[idx].image_size_bytes = None;
                self.tabs[idx].indentation = detect_indentation(
                    &text,
                    self.settings.editor.use_tabs,
                    self.settings.editor.tab_size,
                );
                let lang = detect_language(&path).map_or("plain", |l| l.id);
                self.editor_state.update(cx, |editor, cx| {
                    editor.set_highlighter(lang, cx);
                    editor.set_value(text, window, cx);
                });
            }
            FileContent::Image { size_bytes } => {
                self.tabs[idx].notice = None;
                self.tabs[idx].preview_mode = true;
                self.tabs[idx].image_size_bytes = Some(size_bytes);
            }
            FileContent::Binary => {
                self.tabs[idx].image_size_bytes = None;
                self.tabs[idx].notice = Some("Binary file — preview not supported.".to_owned());
            }
            FileContent::TooLarge { size_bytes } => {
                self.tabs[idx].image_size_bytes = None;
                self.tabs[idx].notice = Some(format!(
                    "File too large ({:.1} MiB) — limit is 5.0 MiB.",
                    size_bytes as f64 / (1024.0 * 1024.0)
                ));
            }
            FileContent::ReadError(err) => {
                self.tabs[idx].image_size_bytes = None;
                self.tabs[idx].notice = Some(format!("Unable to read file: {err}"));
            }
        }
        self.sync_editor_pr_spacers(cx);
        self.persist_state();
        cx.notify();
    }

    fn close_tab(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if idx >= self.tabs.len() {
            return;
        }
        self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active_tab = None;
            self.editor_state.update(cx, |editor, cx| {
                editor.set_value("", window, cx);
            });
            self.sync_editor_pr_spacers(cx);
        } else {
            let next = idx.min(self.tabs.len() - 1);
            self.select_tab(next, window, cx);
        }
        self.persist_state();
        cx.notify();
    }

    fn active_file_pr_threads(&self) -> Vec<PrReviewThread> {
        let Some(detail) = &self.selected_pr else {
            return Vec::new();
        };
        let Some(active_rel_path) = self
            .active_tab
            .and_then(|idx| self.tabs.get(idx))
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

    fn sync_editor_pr_spacers(&mut self, cx: &mut Context<Self>) {
        let is_preview_or_notice = self
            .active_tab
            .and_then(|idx| self.tabs.get(idx))
            .is_some_and(|t| t.preview_mode || t.notice.is_some());

        let next_map = if !self.editor_inline_pr_cards_enabled || is_preview_or_notice {
            BTreeMap::new()
        } else {
            let threads = self.active_file_pr_threads();
            let filtered: Vec<&PrReviewThread> = threads
                .iter()
                .filter(|t| self.pr_thread_filter.matches(t))
                .collect();
            let max_chars = {
                let editor = self.editor_state.read(cx);
                let gutter = f32::from(editor.line_number_width());
                editor.text_bounds().map_or(72, |b| {
                    ((f32::from(b.size.width) - gutter - 64.0) / 8.0).max(36.0) as usize
                })
            };
            build_inline_pr_spacer_map(filtered, self.replying_thread_id.as_deref(), max_chars)
        };

        if next_map == self.last_inline_spacer_map {
            return;
        }
        self.last_inline_spacer_map = next_map.clone();

        if next_map.is_empty() {
            self.editor_state.update(cx, |editor, cx| {
                editor.set_spacer_provider(None, cx);
            });
        } else {
            let provider: Rc<dyn SpacerProvider> = Rc::new(PrThreadSpacerProvider {
                rows_by_line: next_map,
                background: Some(hsla_color(self.palette.bg_canvas)),
            });
            self.editor_state.update(cx, |editor, cx| {
                editor.set_spacer_provider(Some(provider), cx);
            });
        }
    }

    fn persist_state(&self) {
        let Some(state_dir) = &self.state_dir else {
            return;
        };
        let open_files = self
            .tabs
            .iter()
            .filter_map(|t| t.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf)
            .collect();
        let active_file = self
            .active_tab
            .and_then(|idx| self.tabs.get(idx))
            .and_then(|t| t.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);

        let state = WorkspaceState {
            open_files,
            active_file,
            sidebar_visible: self.sidebar_visible,
            modified_only_filter: self.modified_only,
        };
        let _ = state.save(state_dir);
    }

    fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_visible = !self.sidebar_visible;
        self.persist_state();
        cx.notify();
    }

    fn on_open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_path.exists() {
            if let Some(parent) = self.settings_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(&self.settings) {
                let _ = fs::write(&self.settings_path, json);
            }
        }
        let path = self.settings_path.clone();
        self.open_file_path(&path, window, cx);
    }

    fn on_save_active_file(
        &mut self,
        _: &SaveActiveFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.active_tab else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        if tab.notice.is_some() {
            return;
        }
        let saved_path = tab.abs_path.clone();
        let saved_title = tab.title.clone();
        let content = self.editor_state.read(cx).value().to_string();
        match fs::write(&saved_path, content) {
            Ok(()) => {
                tab.dirty = false;
                if saved_path == self.settings_path {
                    match Settings::load_from_path(&self.settings_path) {
                        Ok(new_settings) => {
                            self.settings = new_settings;
                            self.palette = QuarkPalette::from_settings(&self.settings);
                            sync_gpui_theme(&self.settings, Some(window), cx);
                            self.status_message = Some("Settings saved & applied".to_owned());
                        }
                        Err(err) => {
                            self.status_message = Some(format!("Invalid settings.json: {err}"));
                        }
                    }
                } else {
                    self.status_message = Some(format!("Saved {saved_title}"));
                }
            }
            Err(err) => {
                self.status_message = Some(format!("Save failed: {err}"));
            }
        }
        cx.notify();
    }

    fn effective_font_size(&self) -> u16 {
        clamp_zoomed_font_size(self.settings.font_size, self.zoom_offset)
    }

    fn on_close_active_tab(
        &mut self,
        _: &CloseActiveTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(idx) = self.active_tab {
            self.close_tab(idx, window, cx);
        } else {
            window.remove_window();
        }
    }

    fn on_close_window(&mut self, _: &CloseWindow, window: &mut Window, _cx: &mut Context<Self>) {
        window.remove_window();
    }

    fn on_zoom_in(&mut self, _: &ZoomIn, window: &mut Window, cx: &mut Context<Self>) {
        if self.effective_font_size() < 28 {
            self.zoom_offset += 1;
            self.resize_terminal_if_open(window);
            cx.notify();
        }
    }

    fn on_zoom_out(&mut self, _: &ZoomOut, window: &mut Window, cx: &mut Context<Self>) {
        if self.effective_font_size() > 9 {
            self.zoom_offset -= 1;
            self.resize_terminal_if_open(window);
            cx.notify();
        }
    }

    fn on_zoom_reset(&mut self, _: &ZoomReset, window: &mut Window, cx: &mut Context<Self>) {
        if self.zoom_offset != 0 {
            self.zoom_offset = 0;
            self.resize_terminal_if_open(window);
            cx.notify();
        }
    }

    fn resize_terminal_if_open(&mut self, window: &Window) {
        if self.terminal_visible {
            let (cols, rows) = self.compute_terminal_grid(window);
            if let Some(session) = &mut self.terminal_session {
                session.resize(cols, rows);
            }
        }
    }

    fn on_search_fallback(
        &mut self,
        _: &gpui_kit::component::input::Search,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_view == SidebarView::Changes && self.selected_diff_path.is_some() {
            self.diff_find_open = true;
            let query = self.diff_find_input.read(cx).value().to_string();
            self.refresh_diff_find_matches(&query);
            self.diff_find_input
                .update(cx, |state, cx| state.focus(window, cx));
            cx.notify();
        }
    }

    fn on_copy_fallback(
        &mut self,
        _: &gpui_kit::component::input::Copy,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_view == SidebarView::Changes
            && let Some(diff) = self.active_diff()
        {
            let patch = format_diff_patch(diff);
            cx.write_to_clipboard(ClipboardItem::new_string(patch));
            self.status_message = Some(format!("Copied diff for {}", diff.path.display()));
            cx.notify();
        }
    }

    fn active_diff(&self) -> Option<&FileDiff> {
        let selected = self.selected_diff_path.as_ref()?;
        self.file_diffs
            .iter()
            .find(|d| Path::new(&d.path) == selected.as_path())
    }

    fn refresh_diff_find_matches(&mut self, query: &str) {
        if let Some(diff) = self.active_diff() {
            self.diff_find_matches = collect_diff_match_lines(diff, query);
        } else {
            self.diff_find_matches.clear();
        }
        self.diff_find_current = 0;
    }

    fn step_diff_find_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        let len = self.diff_find_matches.len();
        if len == 0 {
            return;
        }
        self.diff_find_current = if forward {
            (self.diff_find_current + 1) % len
        } else if self.diff_find_current == 0 {
            len - 1
        } else {
            self.diff_find_current - 1
        };
        cx.notify();
    }

    fn render_titlebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let branch = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref())
            .unwrap_or("no-git");
        let modified_count = self.repo_snapshot.as_ref().map_or(0, |s| s.statuses.len());
        let comment_count = self.review_store.comments.len();

        div()
            .h(px(36.))
            .w_full()
            .px_4()
            .flex()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(self.repo_name.clone()),
                    )
                    .child(if self.remote_repo.is_some() {
                        div()
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .bg(color(p.bg_elevated))
                            .border_1()
                            .border_color(color(p.border_subtle))
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child("Remote PR Review")
                            .into_any_element()
                    } else {
                        div()
                            .id("titlebar-branch-switcher")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(color(p.bg_elevated))
                            .border_1()
                            .border_color(
                                if self.active_overlay == Some(OverlayKind::BranchSwitcher) {
                                    color(p.accent_brand)
                                } else {
                                    color(p.border_subtle)
                                },
                            )
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .text_color(color(p.text_primary))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.open_branch_switcher(window, cx);
                            }))
                            .child(
                                Icon::new(IconName::GitBranch)
                                    .size(px(12.))
                                    .text_color(color(p.accent_brand)),
                            )
                            .child(format!("{branch} · {modified_count} changed"))
                            .child(div().text_color(color(p.text_muted)).child("▾"))
                            .into_any_element()
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .when(comment_count > 0, |el| {
                        el.child(
                            div()
                                .id("copy-for-agent-global")
                                .px_3()
                                .py(px(4.))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.accent_brand))
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(color(p.bg_canvas))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    let cloned = view.review_store.comments.clone();
                                    let refs: Vec<&ReviewComment> = cloned.iter().collect();
                                    view.copy_comments_to_clipboard(&refs, cx);
                                }))
                                .child(format!("Copy for Agent ({comment_count})")),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                gpui_kit::img(match self.settings.theme {
                                    quark_core::ThemeMode::QuarkDark => "brand/quark_logo.svg",
                                    quark_core::ThemeMode::QuarkLight => {
                                        "brand/quark_logo_light.svg"
                                    }
                                })
                                .size(px(22.)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(color(p.text_muted))
                                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                            ),
                    ),
            )
    }

    fn render_editor_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let active_tab_ref = self.active_tab.and_then(|idx| self.tabs.get(idx));
        let active_notice = active_tab_ref.and_then(|t| t.notice.clone());
        let active_preview_toggle = active_tab_ref.and_then(|t| match t.preview_kind {
            Some(PreviewKind::Markdown | PreviewKind::Svg) => Some(t.preview_mode),
            _ => None,
        });

        let active_rel_path = self
            .active_tab
            .and_then(|idx| self.tabs.get(idx))
            .and_then(|t| t.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);

        let file_pr_threads: Vec<PrReviewThread> = match (&self.selected_pr, &active_rel_path) {
            (Some(detail), Some(rel)) => detail
                .threads
                .iter()
                .filter(|t| &t.path == rel)
                .cloned()
                .collect(),
            _ => Vec::new(),
        };
        let pr_number_for_tab = self.selected_pr.as_ref().map(|d| d.summary.number);

        let tab_bar = div()
            .h(px(32.))
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .overflow_x_hidden()
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .overflow_x_hidden()
                    .children(self.tabs.iter().enumerate().map(|(idx, tab)| {
                        let is_active = self.active_tab == Some(idx);
                        let title = if tab.dirty {
                            format!("● {}", tab.title)
                        } else {
                            tab.title.clone()
                        };

                        div()
                            .id(("tab", idx))
                            .h_full()
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_2()
                            .cursor_pointer()
                            .bg(if is_active {
                                color(p.bg_canvas)
                            } else {
                                color(p.bg_surface)
                            })
                            .border_r_1()
                            .border_color(color(p.border_subtle))
                            .text_xs()
                            .text_color(if is_active {
                                color(p.text_primary)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.select_tab(idx, window, cx);
                            }))
                            .child(title)
                            .child(
                                div()
                                    .id(("tab-close", idx))
                                    .px_1()
                                    .rounded_sm()
                                    .text_color(color(p.text_muted))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        cx.stop_propagation();
                                        view.close_tab(idx, window, cx);
                                    }))
                                    .child("×"),
                            )
                    })),
            )
            .when_some(active_preview_toggle, |el, is_preview| {
                el.child(
                    div()
                        .id("editor-toggle-preview")
                        .mr_2()
                        .px_2()
                        .py(px(3.))
                        .rounded_sm()
                        .cursor_pointer()
                        .flex_shrink_0()
                        .text_xs()
                        .bg(if is_preview {
                            color(p.accent_brand)
                        } else {
                            color(p.bg_elevated)
                        })
                        .text_color(if is_preview {
                            color(p.bg_canvas)
                        } else {
                            color(p.text_primary)
                        })
                        .on_click(cx.listener(|view, _, _, cx| {
                            if let Some(idx) = view.active_tab
                                && let Some(tab) = view.tabs.get_mut(idx)
                            {
                                tab.preview_mode = !tab.preview_mode;
                                view.sync_editor_pr_spacers(cx);
                                cx.notify();
                            }
                        }))
                        .child(if is_preview { "Source" } else { "Preview" }),
                )
            })
            .when(!file_pr_threads.is_empty(), |el| {
                let pr_num = pr_number_for_tab.unwrap_or(0);
                let count = file_pr_threads.len();
                let inline_on = self.editor_inline_pr_cards_enabled;
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .mr_2()
                        .child(
                            div()
                                .id("editor-toggle-inline-pr-cards")
                                .px_2()
                                .py(px(3.))
                                .rounded_sm()
                                .cursor_pointer()
                                .flex_shrink_0()
                                .text_xs()
                                .bg(if inline_on {
                                    color(p.accent_brand)
                                } else {
                                    color(p.bg_elevated)
                                })
                                .text_color(if inline_on {
                                    color(p.bg_canvas)
                                } else {
                                    color(p.text_primary)
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.editor_inline_pr_cards_enabled =
                                        !view.editor_inline_pr_cards_enabled;
                                    view.sync_editor_pr_spacers(cx);
                                    cx.notify();
                                }))
                                .child("Inline"),
                        )
                        .child(
                            div()
                                .id("editor-toggle-pr-threads")
                                .px_2()
                                .py(px(3.))
                                .rounded_sm()
                                .cursor_pointer()
                                .flex_shrink_0()
                                .text_xs()
                                .bg(if self.editor_pr_threads_visible {
                                    color(p.accent_brand)
                                } else {
                                    color(p.bg_elevated)
                                })
                                .text_color(if self.editor_pr_threads_visible {
                                    color(p.bg_canvas)
                                } else {
                                    color(p.text_primary)
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.editor_pr_threads_visible =
                                        !view.editor_pr_threads_visible;
                                    cx.notify();
                                }))
                                .child(format!("PR #{pr_num} · {count} threads")),
                        ),
                )
            });

        let body = if self.active_tab.is_none() {
            let logo_path = match self.settings.theme {
                quark_core::ThemeMode::QuarkDark => "brand/quark_logo.svg",
                quark_core::ThemeMode::QuarkLight => "brand/quark_logo_light.svg",
            };
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .child(gpui_kit::img(logo_path).size(px(200.)).opacity(0.45))
                .child(
                    div()
                        .text_sm()
                        .text_color(color(p.text_muted))
                        .child("Select a file from the sidebar · Cmd+B Sidebar · Cmd+, Settings"),
                )
                .into_any_element()
        } else if let Some(notice) = active_notice {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color(p.text_muted))
                .child(notice)
                .into_any_element()
        } else if let Some(tab) = self.active_tab.and_then(|idx| self.tabs.get(idx))
            && tab.preview_mode
            && let Some(kind) = tab.preview_kind
        {
            match kind {
                PreviewKind::Markdown => {
                    let md_text = self.editor_state.read(cx).value().to_string();
                    let is_dark = matches!(self.settings.theme, quark_core::ThemeMode::QuarkDark);
                    let normalized_md = normalize_markdown_for_preview(&md_text, is_dark);
                    let tab_idx = self.active_tab.unwrap_or(0);
                    let base_dir = tab
                        .abs_path
                        .parent()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| self.repo_root.clone());
                    let base_font_size = f32::from(self.effective_font_size());

                    let code_block = StyleRefinement::default()
                        .bg(color(p.bg_surface))
                        .border_1()
                        .border_color(color(p.border_subtle))
                        .rounded_md()
                        .p_4()
                        .text_left();

                    let mut md_style = TextViewStyle::default()
                        .paragraph_gap(rems(0.9))
                        .code_block(code_block)
                        .inline_code(HighlightStyle {
                            background_color: Some(hsla_color(p.bg_elevated)),
                            ..Default::default()
                        })
                        .heading_font_size(move |level, base| match level {
                            1 => px((base_font_size * 1.65).round()),
                            2 => px((base_font_size * 1.30).round()),
                            3 => px((base_font_size * 1.15).round()),
                            4 => px((base_font_size * 1.05).round()),
                            _ => base,
                        });
                    md_style.heading_base_font_size = px(base_font_size);
                    md_style.highlight_theme = cx.theme().highlight_theme.clone();
                    md_style.is_dark = is_dark;

                    div()
                        .id("editor-markdown-preview")
                        .flex_1()
                        .min_h_0()
                        .size_full()
                        .overflow_y_scroll()
                        .bg(color(p.bg_canvas))
                        .child(
                            div()
                                .w_full()
                                .when(self.settings.markdown_preview_max_width > 0, |el| {
                                    let width = f32::from(
                                        self.settings.markdown_preview_max_width.max(480),
                                    );
                                    el.max_w(px(width))
                                })
                                .mx_auto()
                                .px(px(40.))
                                .py(px(32.))
                                .font_family(SharedString::from(self.settings.font_family.clone()))
                                .text_size(px(base_font_size))
                                .text_color(color(p.text_primary))
                                .text_left()
                                .child(
                                    TextView::markdown(
                                        SharedString::from(format!("editor-md-preview-{tab_idx}")),
                                        normalized_md,
                                    )
                                    .selectable(true)
                                    .style(md_style)
                                    .image_source(move |uri| {
                                        resolve_markdown_image_source(&base_dir, uri.as_ref())
                                    }),
                                ),
                        )
                        .into_any_element()
                }
                PreviewKind::Svg | PreviewKind::RasterImage => {
                    let abs_path = tab.abs_path.clone();
                    let title = tab.title.clone();
                    let size_label = tab.image_size_bytes.map(format_byte_size);
                    div()
                        .flex_1()
                        .min_h_0()
                        .size_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_3()
                        .p_6()
                        .bg(color(p.bg_canvas))
                        .child(
                            div()
                                .p_4()
                                .rounded_md()
                                .bg(color(p.bg_elevated))
                                .border_1()
                                .border_color(color(p.border_subtle))
                                .child(img(abs_path).max_w(px(760.)).max_h(px(540.))),
                        )
                        .child(div().text_xs().text_color(color(p.text_muted)).child(
                            match size_label {
                                Some(size) => format!("{title} · {size}"),
                                None => title,
                            },
                        ))
                        .into_any_element()
                }
            }
        } else {
            let inline_overlays =
                if self.editor_inline_pr_cards_enabled && !file_pr_threads.is_empty() {
                    self.render_editor_inline_pr_overlay(
                        pr_number_for_tab.unwrap_or(0),
                        &file_pr_threads,
                        cx,
                    )
                } else {
                    Vec::new()
                };

            div()
                .relative()
                .overflow_hidden()
                .flex_1()
                .min_h_0()
                .size_full()
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(self.effective_font_size())))
                .child(
                    Editor::new(&self.editor_state)
                        .size_full()
                        .appearance(false),
                )
                .children(inline_overlays)
                .into_any_element()
        };

        let content_row = if !file_pr_threads.is_empty() && self.editor_pr_threads_visible {
            let pr_num = pr_number_for_tab.unwrap_or(0);
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_row()
                .overflow_hidden()
                .child(body)
                .child(self.render_editor_pr_threads_panel(pr_num, &file_pr_threads, cx))
                .into_any_element()
        } else {
            body
        };

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(color(p.bg_canvas))
            .child(tab_bar)
            .child(content_row)
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;

        let header_title = match self.active_view {
            SidebarView::Files => "FILES",
            SidebarView::Changes => "CHANGES",
            SidebarView::PullRequests => "PULL REQUESTS",
        };

        let header = div()
            .h(px(32.))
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
                    .text_color(color(p.text_muted))
                    .child(header_title),
            )
            .when(self.active_view == SidebarView::Files, |el| {
                el.child(
                    div()
                        .id("modified-only-toggle")
                        .px_2()
                        .py(px(2.))
                        .rounded_sm()
                        .cursor_pointer()
                        .text_xs()
                        .bg(if self.modified_only {
                            color(p.accent_brand)
                        } else {
                            color(p.bg_elevated)
                        })
                        .text_color(if self.modified_only {
                            color(p.bg_canvas)
                        } else {
                            color(p.text_muted)
                        })
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.modified_only = !view.modified_only;
                            view.persist_state();
                            cx.notify();
                        }))
                        .child("Modified"),
                )
            });

        let content = match self.active_view {
            SidebarView::Files => {
                let visible_nodes: Vec<FileNode> = if self.modified_only {
                    self.file_tree
                        .filter_modified()
                        .into_iter()
                        .cloned()
                        .collect()
                } else {
                    self.file_tree
                        .nodes
                        .iter()
                        .filter(|node| {
                            node.path
                                .ancestors()
                                .skip(1)
                                .filter(|anc| !anc.as_os_str().is_empty())
                                .all(|anc| self.expanded_dirs.contains(anc))
                        })
                        .cloned()
                        .collect()
                };

                div()
                    .id("file-tree-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .py_1()
                    .children(visible_nodes.into_iter().enumerate().map(|(idx, node)| {
                        let indent = px((node.depth as f32) * 14.0 + 10.0);
                        let rel_path = node.path.clone();
                        let abs_path = self.repo_root.join(&node.path);
                        let is_active = self
                            .active_tab
                            .and_then(|i| self.tabs.get(i))
                            .is_some_and(|t| t.abs_path == abs_path);
                        let badge = node.git_status.map(|s| (s.badge(), status_color(p, s)));
                        let is_collapsed = node.is_dir && !self.expanded_dirs.contains(&node.path);
                        let icon =
                            resolve_file_icon(&node.name, &node.path, node.is_dir, is_collapsed);
                        let icon_el = match icon {
                            FileIcon::Custom(path) => gpui_kit::svg()
                                .path(path)
                                .size(px(14.))
                                .text_color(color(p.text_muted))
                                .into_any_element(),
                            FileIcon::Lucide(icon_name) => Icon::new(icon_name)
                                .size(px(14.))
                                .text_color(color(p.text_muted))
                                .into_any_element(),
                        };
                        let label = node.name.clone();

                        div()
                            .id(("tree-node", idx))
                            .h(px(24.))
                            .pl(indent)
                            .pr_3()
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .bg(if is_active {
                                color(p.bg_elevated)
                            } else {
                                color(p.bg_surface)
                            })
                            .text_xs()
                            .text_color(if node.is_dir {
                                color(p.text_muted)
                            } else {
                                color(p.text_primary)
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                if node.is_dir {
                                    if !view.expanded_dirs.remove(&rel_path) {
                                        view.expanded_dirs.insert(rel_path.clone());
                                    }
                                    cx.notify();
                                } else {
                                    view.open_file_path(&abs_path, window, cx);
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .overflow_hidden()
                                    .child(icon_el)
                                    .child(div().truncate().child(label)),
                            )
                            .child({
                                let file_threads: Vec<PrReviewThread> = if !node.is_dir {
                                    self.selected_pr
                                        .as_ref()
                                        .map(|d| {
                                            d.threads
                                                .iter()
                                                .filter(|t| t.path == node.path)
                                                .cloned()
                                                .collect()
                                        })
                                        .unwrap_or_default()
                                } else {
                                    Vec::new()
                                };
                                let bubble_total = file_threads.len();
                                let bubble_unresolved =
                                    file_threads.iter().filter(|t| !t.is_resolved).count();
                                let bubble_bg = if bubble_unresolved > 0 {
                                    0xEAB308
                                } else {
                                    0x22C55E
                                };
                                let bubble_label = if bubble_unresolved > 0 {
                                    format!("{bubble_unresolved}")
                                } else {
                                    format!("✓{bubble_total}")
                                };
                                let bubble_path = node.path.clone();

                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .when(bubble_total > 0, |el| {
                                        el.child(
                                            div()
                                                .id(("files-pr-bubble", idx))
                                                .px_1()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .bg(color(bubble_bg))
                                                .text_xs()
                                                .text_color(color(p.bg_canvas))
                                                .on_click(cx.listener(move |view, _, _, cx| {
                                                    if !view
                                                        .expanded_comment_files
                                                        .remove(&bubble_path)
                                                    {
                                                        view.expanded_comment_files
                                                            .insert(bubble_path.clone());
                                                    }
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                }))
                                                .child(bubble_label),
                                        )
                                    })
                                    .when_some(badge, |el, (text, fg)| {
                                        el.child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .text_color(color(fg))
                                                .child(text),
                                        )
                                    })
                            })
                    }))
                    .into_any_element()
            }
            SidebarView::Changes => self.render_changes_sidebar(cx),
            SidebarView::PullRequests => self.render_prs_sidebar(cx),
        };

        div()
            .w(px(self.sidebar_width))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_surface))
            .border_l_1()
            .border_r_1()
            .border_color(color(p.border_subtle))
            .child(header)
            .child(content)
    }

    fn render_sidebar_resize_handle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let is_dragging = self.sidebar_resize_drag.is_some();

        div()
            .id("sidebar-resize-handle")
            .w(px(4.))
            .h_full()
            .flex_shrink_0()
            .cursor_col_resize()
            .bg(if is_dragging {
                color(p.accent_brand)
            } else {
                color(p.bg_canvas)
            })
            .hover(|s| s.bg(color(p.bg_elevated)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, ev: &MouseDownEvent, _, cx| {
                    view.sidebar_resize_drag = Some((f32::from(ev.position.x), view.sidebar_width));
                    cx.notify();
                }),
            )
    }

    fn render_activity_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let rail_items = [
            ("rail-files", IconName::Folder, SidebarView::Files),
            ("rail-changes", IconName::FileDiff, SidebarView::Changes),
            (
                "rail-prs",
                IconName::GitPullRequest,
                SidebarView::PullRequests,
            ),
        ];

        div()
            .w(px(44.))
            .flex_shrink_0()
            .h_full()
            .py_2()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .child(div().flex().flex_col().items_center().gap_2().children(
                rail_items.into_iter().map(|(id, icon_name, view_kind)| {
                    let active = self.sidebar_visible && self.active_view == view_kind;
                    div()
                        .id(id)
                        .w(px(34.))
                        .h(px(32.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .bg(if active {
                            color(p.bg_elevated)
                        } else {
                            color(p.bg_surface)
                        })
                        .text_color(if active {
                            color(p.accent_brand)
                        } else {
                            color(p.text_muted)
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            if view.active_view == view_kind && view.sidebar_visible {
                                view.sidebar_visible = false;
                            } else {
                                view.active_view = view_kind;
                                view.sidebar_visible = true;
                                if view_kind == SidebarView::PullRequests && !view.pr_loaded_once {
                                    view.refresh_prs(None, window, cx);
                                }
                            }
                            view.persist_state();
                            cx.notify();
                        }))
                        .child(Icon::new(icon_name).size(px(18.)))
                }),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("rail-search")
                            .w(px(34.))
                            .h(px(32.))
                            .rounded_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(if self.active_overlay == Some(OverlayKind::ProjectSearch) {
                                color(p.bg_elevated)
                            } else {
                                color(p.bg_surface)
                            })
                            .text_color(
                                if self.active_overlay == Some(OverlayKind::ProjectSearch) {
                                    color(p.accent_brand)
                                } else {
                                    color(p.text_muted)
                                },
                            )
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.on_open_project_search(&OpenProjectSearch, window, cx);
                            }))
                            .child(Icon::new(IconName::Search).size(px(18.))),
                    )
                    .child(
                        div()
                            .id("rail-terminal")
                            .w(px(34.))
                            .h(px(32.))
                            .rounded_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .bg(if self.terminal_visible {
                                color(p.bg_elevated)
                            } else {
                                color(p.bg_surface)
                            })
                            .text_color(if self.terminal_visible {
                                color(p.accent_brand)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_terminal(window, cx);
                            }))
                            .child(Icon::new(IconName::SquareTerminal).size(px(18.))),
                    )
                    .child(
                        div()
                            .id("rail-settings")
                            .w(px(34.))
                            .h(px(32.))
                            .rounded_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.on_open_settings(&OpenSettings, window, cx);
                            }))
                            .child(Icon::new(IconName::Settings).size(px(18.))),
                    ),
            )
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let branch = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref())
            .unwrap_or("no-git");
        let active_tab = self.active_tab.and_then(|idx| self.tabs.get(idx));
        let active_lang = active_tab
            .and_then(|t| detect_language(&t.abs_path))
            .map_or("Plain Text", |l| l.display_name);
        let status_note = self.status_message.as_deref().unwrap_or("");
        let pr_badge = self.selected_pr.as_ref().map(|detail| {
            let unresolved = detail.threads.iter().filter(|t| !t.is_resolved).count();
            (detail.summary.number, unresolved)
        });

        let right_status = match active_tab {
            Some(tab) if matches!(tab.preview_kind, Some(PreviewKind::RasterImage)) => {
                let size_text = tab
                    .image_size_bytes
                    .map(format_byte_size)
                    .unwrap_or_else(|| "Image".to_owned());
                format!("Image · {size_text}")
            }
            Some(tab) if tab.notice.is_none() => {
                let pos = self.editor_state.read(cx).cursor_position();
                let line = pos.line + 1;
                let col = pos.character + 1;
                let indent = tab.indentation.label();
                if tab.preview_mode {
                    format!("Ln {line}, Col {col} · {indent} · UTF-8 · {active_lang} · Preview")
                } else {
                    format!("Ln {line}, Col {col} · {indent} · UTF-8 · {active_lang}")
                }
            }
            _ => format!("{active_lang} · UTF-8"),
        };

        div()
            .h(px(24.))
            .w_full()
            .px_4()
            .flex()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .border_t_1()
            .border_color(color(p.border_subtle))
            .text_xs()
            .text_color(color(p.text_muted))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(branch.to_owned())
                    .when_some(pr_badge, |el, (pr_num, unresolved)| {
                        el.child(
                            div()
                                .id("status-pr-badge")
                                .px_1p5()
                                .py(px(1.))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .border_1()
                                .border_color(color(p.border_subtle))
                                .text_color(if unresolved > 0 {
                                    color(p.pr_unresolved)
                                } else {
                                    color(p.text_muted)
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.active_view = SidebarView::PullRequests;
                                    view.sidebar_visible = true;
                                    cx.notify();
                                }))
                                .child(format!("PR #{pr_num} · {unresolved} unresolved")),
                        )
                    })
                    .when(!status_note.is_empty(), |el| {
                        el.child(status_note.to_owned())
                    })
                    .child(
                        div()
                            .id("status-toggle-terminal")
                            .px_2()
                            .py(px(1.))
                            .rounded_sm()
                            .border_1()
                            .border_color(color(p.border_subtle))
                            .flex()
                            .items_center()
                            .gap_1()
                            .cursor_pointer()
                            .bg(if self.terminal_visible {
                                color(p.bg_elevated)
                            } else {
                                color(p.bg_surface)
                            })
                            .text_color(if self.terminal_visible {
                                color(p.accent_brand)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_terminal(window, cx);
                            }))
                            .child(Icon::new(IconName::Terminal).size(px(12.)))
                            .child("Terminal (Cmd+J)"),
                    ),
            )
            .child(right_status)
    }
}

fn format_byte_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.terminal_visible {
            let (cols, rows) = self.compute_terminal_grid(window);
            if let Some(session) = &mut self.terminal_session {
                session.resize(cols, rows);
            }
        }

        let mut body = div().flex_1().w_full().flex().flex_row().overflow_hidden();

        let main_pane = match self.active_view {
            SidebarView::Changes => self.render_diff_viewer(cx).into_any_element(),
            SidebarView::PullRequests => self.render_pr_diff_viewer(cx).into_any_element(),
            SidebarView::Files => self.render_editor_area(cx).into_any_element(),
        };

        let center = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(main_pane)
            .when(self.terminal_visible, |el| {
                el.child(self.render_terminal_drawer(cx))
            })
            .into_any_element();

        match self.settings.sidebar_position {
            SidebarPosition::Right => {
                body = body.child(center);
                if self.sidebar_visible {
                    body = body
                        .child(self.render_sidebar_resize_handle(cx))
                        .child(self.render_sidebar(cx));
                }
                body = body.child(self.render_activity_rail(cx));
            }
            SidebarPosition::Left => {
                body = body.child(self.render_activity_rail(cx));
                if self.sidebar_visible {
                    body = body
                        .child(self.render_sidebar(cx))
                        .child(self.render_sidebar_resize_handle(cx));
                }
                body = body.child(center);
            }
        }

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(self.palette.bg_canvas))
            .on_mouse_move(cx.listener(|view, ev: &MouseMoveEvent, _, cx| {
                if let Some((start_y, start_h)) = view.pr_summary_resize_drag {
                    let dy = f32::from(ev.position.y) - start_y;
                    view.pr_summary_height = (start_h + dy).clamp(80.0, 600.0);
                    cx.notify();
                }
                if let Some((start_x, start_w)) = view.sidebar_resize_drag {
                    let dx = f32::from(ev.position.x) - start_x;
                    let new_w = match view.settings.sidebar_position {
                        SidebarPosition::Right => start_w - dx,
                        SidebarPosition::Left => start_w + dx,
                    };
                    view.sidebar_width = new_w.clamp(200.0, 640.0);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _: &MouseUpEvent, _, cx| {
                    let changed = view.pr_summary_resize_drag.take().is_some()
                        || view.sidebar_resize_drag.take().is_some();
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _: &MouseUpEvent, _, cx| {
                    let changed = view.pr_summary_resize_drag.take().is_some()
                        || view.sidebar_resize_drag.take().is_some();
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_save_active_file))
            .on_action(cx.listener(Self::on_close_active_tab))
            .on_action(cx.listener(Self::on_close_window))
            .on_action(cx.listener(Self::on_open_fuzzy_finder))
            .on_action(cx.listener(Self::on_open_project_search))
            .on_action(cx.listener(Self::on_toggle_terminal))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_search_fallback))
            .on_action(cx.listener(Self::on_copy_fallback))
            .on_action(cx.listener(Self::on_dismiss_overlay))
            .child(self.render_titlebar(cx))
            .child(body)
            .child(self.render_status_bar(cx))
            .when_some(self.active_overlay, |el, kind| {
                el.child(self.render_overlay(kind, cx))
            })
    }
}

impl WorkspaceView {
    fn render_changes_sidebar(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let is_working_tree = matches!(self.diff_target, DiffTarget::WorkingTree);
        let base_label = self
            .base_branch
            .as_deref()
            .map(|b| format!("vs {b}"))
            .unwrap_or_else(|| "vs main".to_owned());

        let target_bar = div()
            .px_2()
            .py_2()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .id("diff-target-working")
                    .flex_1()
                    .py(px(4.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_xs()
                    .bg(if is_working_tree {
                        color(p.accent_brand)
                    } else {
                        color(p.bg_elevated)
                    })
                    .text_color(if is_working_tree {
                        color(p.bg_canvas)
                    } else {
                        color(p.text_muted)
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.diff_target = DiffTarget::WorkingTree;
                        view.refresh_repo_and_tree();
                        cx.notify();
                    }))
                    .child("Working Tree"),
            )
            .when_some(self.base_branch.clone(), |el, branch| {
                el.child(
                    div()
                        .id("diff-target-base")
                        .flex_1()
                        .py(px(4.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_xs()
                        .bg(if !is_working_tree {
                            color(p.accent_brand)
                        } else {
                            color(p.bg_elevated)
                        })
                        .text_color(if !is_working_tree {
                            color(p.bg_canvas)
                        } else {
                            color(p.text_muted)
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.diff_target = DiffTarget::BaseBranch(branch.clone());
                            view.refresh_repo_and_tree();
                            cx.notify();
                        }))
                        .child(base_label),
                )
            })
            .when(!self.file_diffs.is_empty(), |el| {
                el.child(
                    div()
                        .id("changes-ask-cli-review")
                        .px_2()
                        .py(px(4.))
                        .rounded_sm()
                        .cursor_pointer()
                        .bg(color(p.bg_elevated))
                        .border_1()
                        .border_color(color(p.border_subtle))
                        .text_xs()
                        .text_color(color(p.accent_brand))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.copy_local_review_request_for_agent(cx);
                        }))
                        .child("Ask CLI"),
                )
            });

        let can_stage_and_commit = self.remote_repo.is_none() && is_working_tree;
        let staged_count = self
            .repo_snapshot
            .as_ref()
            .map_or(0, |s| s.staged_paths.len());

        let diff_list = if can_stage_and_commit {
            let staged_diffs: Vec<&FileDiff> = self
                .file_diffs
                .iter()
                .filter(|d| {
                    self.repo_snapshot
                        .as_ref()
                        .is_some_and(|s| s.staged_paths.contains(&d.path))
                })
                .collect();
            let unstaged_diffs: Vec<&FileDiff> = self
                .file_diffs
                .iter()
                .filter(|d| {
                    self.repo_snapshot
                        .as_ref()
                        .is_none_or(|s| s.unstaged_paths.contains(&d.path))
                })
                .collect();

            let mut staged_rows = Vec::with_capacity(staged_diffs.len());
            for (idx, diff) in staged_diffs.iter().enumerate() {
                staged_rows.push(self.render_change_file_row(
                    "diff-file-staged",
                    "diff-toggle-staged",
                    idx,
                    diff,
                    true,
                    true,
                    cx,
                ));
            }
            let mut unstaged_rows = Vec::with_capacity(unstaged_diffs.len());
            for (idx, diff) in unstaged_diffs.iter().enumerate() {
                unstaged_rows.push(self.render_change_file_row(
                    "diff-file-unstaged",
                    "diff-toggle-unstaged",
                    idx,
                    diff,
                    false,
                    true,
                    cx,
                ));
            }
            let staged_len = staged_diffs.len();
            let unstaged_len = unstaged_diffs.len();

            div()
                .id("changes-file-list")
                .flex_1()
                .overflow_y_scroll()
                .py_1()
                .when(staged_len == 0 && unstaged_len == 0, |el| {
                    el.child(
                        div()
                            .px_3()
                            .py_2()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child("Working tree clean"),
                    )
                })
                .when(staged_len > 0, |el| {
                    el.child(
                        div()
                            .px_3()
                            .py(px(4.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(0x22C55E))
                                    .child(format!("STAGED CHANGES ({staged_len})")),
                            )
                            .child(
                                div()
                                    .id("changes-unstage-all")
                                    .px_2()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.bg_elevated))
                                    .text_xs()
                                    .text_color(color(p.text_muted))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.unstage_all_files(cx);
                                    }))
                                    .child("Unstage All"),
                            ),
                    )
                    .children(staged_rows)
                })
                .when(unstaged_len > 0, |el| {
                    el.child(
                        div()
                            .px_3()
                            .py(px(4.))
                            .mt_1()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.text_muted))
                                    .child(format!("UNSTAGED CHANGES ({unstaged_len})")),
                            )
                            .child(
                                div()
                                    .id("changes-stage-all")
                                    .px_2()
                                    .py(px(1.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.bg_elevated))
                                    .text_xs()
                                    .text_color(color(p.text_primary))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.stage_all_files(cx);
                                    }))
                                    .child("Stage All"),
                            ),
                    )
                    .children(unstaged_rows)
                })
        } else {
            let mut rows = Vec::with_capacity(self.file_diffs.len());
            for (idx, diff) in self.file_diffs.iter().enumerate() {
                rows.push(self.render_change_file_row(
                    "diff-file",
                    "diff-toggle",
                    idx,
                    diff,
                    false,
                    false,
                    cx,
                ));
            }
            div()
                .id("changes-file-list")
                .flex_1()
                .overflow_y_scroll()
                .py_1()
                .children(rows)
        };

        let pending_count = self.review_store.comments.len();
        let summary_panel =
            div()
                .max_h(px(200.))
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(color(p.border_subtle))
                .child(
                    div()
                        .h(px(28.))
                        .px_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(color(p.text_muted))
                                .child(format!("PENDING COMMENTS ({pending_count})")),
                        )
                        .when(pending_count > 0, |el| {
                            el.child(
                                div()
                                    .id("clear-all-comments")
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.bg_elevated))
                                    .text_xs()
                                    .text_color(color(p.diff_del_fg))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.review_store.clear();
                                        view.composing_comment = None;
                                        view.persist_comments();
                                        view.status_message =
                                            Some("Cleared all comments".to_owned());
                                        cx.notify();
                                    }))
                                    .child("Clear All"),
                            )
                        }),
                )
                .child(
                    div()
                        .id("pending-comments-scroll")
                        .overflow_y_scroll()
                        .px_2()
                        .pb_2()
                        .children(
                            self.review_store
                                .comments
                                .iter()
                                .enumerate()
                                .map(|(idx, c)| {
                                    let target_path = c.file_path.clone();
                                    let line_label = if c.start_line == c.end_line {
                                        format!("L{}", c.start_line)
                                    } else {
                                        format!("L{}-L{}", c.start_line, c.end_line)
                                    };
                                    div()
                                        .id(("pending-comment", idx))
                                        .p_2()
                                        .mb_1()
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .bg(color(p.bg_elevated))
                                        .border_l_2()
                                        .border_color(color(p.accent_brand))
                                        .text_xs()
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.selected_diff_path = Some(target_path.clone());
                                            cx.notify();
                                        }))
                                        .child(div().text_color(color(p.accent_brand)).child(
                                            format!("{} · {line_label}", c.file_path.display()),
                                        ))
                                        .child(
                                            div()
                                                .truncate()
                                                .text_color(color(p.text_primary))
                                                .child(c.body.clone()),
                                        )
                                }),
                        ),
                );

        let quick_commit_panel = can_stage_and_commit.then(|| {
            let can_commit = staged_count > 0 && !self.committing;
            let commit_label = if self.committing {
                "Committing...".to_owned()
            } else {
                format!("Commit ({staged_count} staged)")
            };
            div()
                .p_2()
                .border_t_1()
                .border_color(color(p.border_subtle))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .h(px(58.))
                        .rounded_sm()
                        .border_1()
                        .border_color(color(p.border_subtle))
                        .child(Textarea::new(&self.commit_message_input).h_full()),
                )
                .child(
                    div()
                        .id("changes-quick-commit")
                        .w_full()
                        .py(px(5.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .bg(if can_commit {
                            color(p.accent_brand)
                        } else {
                            color(p.bg_elevated)
                        })
                        .text_color(if can_commit {
                            color(p.bg_canvas)
                        } else {
                            color(p.text_muted)
                        })
                        .when(can_commit, |el| {
                            el.cursor_pointer()
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.commit_staged_changes(window, cx);
                                }))
                        })
                        .child(commit_label),
                )
        });

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(target_bar)
            .child(diff_list)
            .when_some(quick_commit_panel, |el, panel| el.child(panel))
            .child(summary_panel)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_change_file_row(
        &self,
        row_id_prefix: &'static str,
        toggle_id_prefix: &'static str,
        idx: usize,
        diff: &FileDiff,
        is_staged_section: bool,
        show_stage_toggle: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let is_selected = self
            .selected_diff_path
            .as_ref()
            .is_some_and(|sel| sel == &diff.path);
        let path = diff.path.clone();
        let stage_path = diff.path.clone();
        let comment_count = self.review_store.count_for_file(&diff.path);
        let badge_fg = status_color(p, diff.status);

        div()
            .id((row_id_prefix, idx))
            .h(px(26.))
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .cursor_pointer()
            .bg(if is_selected {
                color(p.bg_elevated)
            } else {
                color(p.bg_surface)
            })
            .text_xs()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.selected_diff_path = Some(path.clone());
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(badge_fg))
                            .child(diff.status.badge()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(color(p.text_primary))
                            .child(diff.path.display().to_string()),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .when(comment_count > 0, |el| {
                        el.child(
                            div()
                                .px_1()
                                .rounded_sm()
                                .bg(color(p.accent_brand))
                                .text_color(color(p.bg_canvas))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(format!("{comment_count}")),
                        )
                    })
                    .child(
                        div()
                            .text_color(color(p.text_muted))
                            .child(format!("+{} -{}", diff.additions, diff.deletions)),
                    )
                    .when(show_stage_toggle, |el| {
                        el.child(
                            div()
                                .id((toggle_id_prefix, idx))
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .text_color(if is_staged_section {
                                    color(p.text_muted)
                                } else {
                                    color(0x22C55E)
                                })
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    cx.stop_propagation();
                                    view.toggle_stage_file(
                                        stage_path.clone(),
                                        is_staged_section,
                                        cx,
                                    );
                                }))
                                .child(if is_staged_section { "−" } else { "+" }),
                        )
                    }),
            )
    }

    fn render_diff_viewer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let selected = self
            .selected_diff_path
            .as_ref()
            .and_then(|path| self.file_diffs.iter().find(|d| &d.path == path));

        let Some(diff) = selected else {
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(color(p.bg_canvas))
                .text_sm()
                .text_color(color(p.text_muted))
                .child("No uncommitted changes in this workspace.");
        };

        let is_split = self.diff_mode == DiffMode::Split;
        let open_path = self.repo_root.join(&diff.path);

        let header = div()
            .h(px(32.))
            .w_full()
            .px_4()
            .flex()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(diff.path.display().to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.diff_add_fg))
                            .child(format!("+{}", diff.additions)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.diff_del_fg))
                            .child(format!("-{}", diff.deletions)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("diff-mode-inline")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if !is_split {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if !is_split {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.diff_mode = DiffMode::Inline;
                                cx.notify();
                            }))
                            .child("Inline"),
                    )
                    .child(
                        div()
                            .id("diff-mode-split")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if is_split {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if is_split {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.diff_mode = DiffMode::Split;
                                cx.notify();
                            }))
                            .child("Split"),
                    )
                    .child(
                        div()
                            .id("diff-open-in-editor")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(color(p.bg_elevated))
                            .text_xs()
                            .text_color(color(p.text_primary))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.active_view = SidebarView::Files;
                                view.open_file_path(&open_path, window, cx);
                            }))
                            .child("Open File"),
                    ),
            );

        let body = if diff.is_binary {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color(p.text_muted))
                .child("Binary file — diff preview not supported.")
                .into_any_element()
        } else {
            let file_comments: Vec<ReviewComment> = self
                .review_store
                .for_file(&diff.path)
                .into_iter()
                .cloned()
                .collect();

            div()
                .id("diff-scroll-area")
                .flex_1()
                .overflow_y_scroll()
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(self.effective_font_size())))
                .when(diff.truncated, |el| {
                    el.child(
                        div()
                            .px_4()
                            .py_2()
                            .bg(color(p.bg_elevated))
                            .text_xs()
                            .text_color(color(p.pr_unresolved))
                            .child("Diff truncated at 2,000 lines for performance."),
                    )
                })
                .children({
                    let mut rendered_hunks = Vec::with_capacity(diff.hunks.len());
                    for (h_idx, hunk) in diff.hunks.iter().enumerate() {
                        rendered_hunks.push(self.render_hunk(
                            diff,
                            hunk,
                            h_idx,
                            &file_comments,
                            cx,
                        ));
                    }
                    rendered_hunks
                })
                .into_any_element()
        };

        let find_bar = if self.diff_find_open {
            let total = self.diff_find_matches.len();
            let counter = if total == 0 {
                "0 / 0".to_owned()
            } else {
                format!("{} / {total}", self.diff_find_current + 1)
            };
            Some(
                div()
                    .h(px(36.))
                    .px_3()
                    .bg(color(p.bg_surface))
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(260.)).child(Input::new(&self.diff_find_input)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(counter),
                    )
                    .child(
                        div()
                            .id("diff-find-prev")
                            .px_1p5()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .hover(|s| s.bg(color(p.bg_elevated)).text_color(color(p.text_primary)))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.step_diff_find_match(false, cx);
                            }))
                            .child("↑"),
                    )
                    .child(
                        div()
                            .id("diff-find-next")
                            .px_1p5()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .hover(|s| s.bg(color(p.bg_elevated)).text_color(color(p.text_primary)))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.step_diff_find_match(true, cx);
                            }))
                            .child("↓"),
                    )
                    .child(
                        div()
                            .id("diff-find-close")
                            .px_1p5()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .hover(|s| s.bg(color(p.bg_elevated)).text_color(color(p.text_primary)))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.diff_find_open = false;
                                cx.notify();
                            }))
                            .child("×"),
                    ),
            )
        } else {
            None
        };

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(color(p.bg_canvas))
            .child(header)
            .children(find_bar)
            .child(body)
    }

    fn render_hunk(
        &self,
        diff: &FileDiff,
        hunk: &DiffHunk,
        h_idx: usize,
        file_comments: &[ReviewComment],
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let hunk_header = div()
            .px_4()
            .py_1()
            .bg(color(p.bg_surface))
            .border_y_1()
            .border_color(color(p.border_subtle))
            .text_xs()
            .text_color(color(p.text_muted))
            .child(hunk.header.clone());

        let mut container = div().w_full().flex().flex_col().child(hunk_header);

        if self.diff_mode == DiffMode::Split {
            let rows = build_split_rows(hunk);
            container = container.children(rows.into_iter().enumerate().map(|(r_idx, row)| {
                let target_line = row
                    .right
                    .as_ref()
                    .and_then(|l| l.new_lineno)
                    .or_else(|| row.left.as_ref().and_then(|l| l.old_lineno))
                    .unwrap_or(0);
                let line_el = div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(self.render_split_cell(
                        diff,
                        hunk,
                        row.left.as_ref(),
                        (h_idx * 10_000) + r_idx * 2,
                        cx,
                    ))
                    .child(self.render_split_cell(
                        diff,
                        hunk,
                        row.right.as_ref(),
                        (h_idx * 10_000) + r_idx * 2 + 1,
                        cx,
                    ));

                self.attach_inline_threads(
                    line_el.into_any_element(),
                    &diff.path,
                    target_line,
                    file_comments,
                    cx,
                )
            }));
        } else {
            container = container.children(hunk.lines.iter().enumerate().map(|(l_idx, line)| {
                let target_line = line.new_lineno.or(line.old_lineno).unwrap_or(0);
                let line_el =
                    self.render_inline_line(diff, hunk, line, (h_idx * 10_000) + l_idx, cx);
                self.attach_inline_threads(
                    line_el.into_any_element(),
                    &diff.path,
                    target_line,
                    file_comments,
                    cx,
                )
            }));
        }

        container.into_any_element()
    }

    fn render_inline_line(
        &self,
        diff: &FileDiff,
        hunk: &DiffHunk,
        line: &DiffLine,
        elem_id: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let line_no = line.new_lineno.or(line.old_lineno).unwrap_or(0);
        let old_str = line
            .old_lineno
            .map_or_else(|| "    ".to_owned(), |n| format!("{n:>4}"));
        let new_str = line
            .new_lineno
            .map_or_else(|| "    ".to_owned(), |n| format!("{n:>4}"));
        let (bg, prefix, prefix_fg) = match line.kind {
            DiffLineKind::Addition => (rgba_color(p.diff_add_bg), "+", color(p.diff_add_fg)),
            DiffLineKind::Deletion => (rgba_color(p.diff_del_bg), "-", color(p.diff_del_fg)),
            DiffLineKind::Context => (color(p.bg_canvas), " ", color(p.text_muted)),
        };

        let file_path = diff.path.clone();
        let hunk_ctx = extract_hunk_context(hunk, line_no, line_no);
        let pos = (elem_id / 10_000, elem_id % 10_000);
        let is_active_match =
            self.diff_find_open && self.diff_find_matches.get(self.diff_find_current) == Some(&pos);
        let is_match = self.diff_find_open && self.diff_find_matches.contains(&pos);

        div()
            .w_full()
            .min_h(px(22.))
            .flex()
            .items_center()
            .bg(if is_active_match {
                color(p.bg_elevated)
            } else {
                bg
            })
            .when(is_match, |el| {
                el.border_l_2().border_color(color(p.accent_brand))
            })
            .child(
                div()
                    .id(("add-comment", elem_id))
                    .w(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(color(p.accent_brand))
                    .on_click(
                        cx.listener(move |view, ev: &gpui_kit::ClickEvent, window, cx| {
                            view.start_or_extend_comment(
                                file_path.clone(),
                                line_no,
                                hunk_ctx.clone(),
                                ev.modifiers().shift,
                                window,
                                cx,
                            );
                        }),
                    )
                    .child("+"),
            )
            .child(
                div()
                    .w(px(88.))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(format!("{old_str} {new_str}")),
            )
            .child(
                div()
                    .w(px(18.))
                    .text_xs()
                    .text_color(prefix_fg)
                    .child(prefix),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .pr_4()
                    .text_color(color(p.text_primary))
                    .child(line.content.clone()),
            )
    }

    fn render_split_cell(
        &self,
        diff: &FileDiff,
        hunk: &DiffHunk,
        line: Option<&DiffLine>,
        elem_id: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let Some(line) = line else {
            return div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .min_h(px(22.))
                .bg(color(p.bg_surface))
                .border_r_1()
                .border_color(color(p.border_subtle))
                .into_any_element();
        };

        let line_no = line.new_lineno.or(line.old_lineno).unwrap_or(0);
        let num_str = format!("{line_no:>4}");
        let (bg, prefix, prefix_fg) = match line.kind {
            DiffLineKind::Addition => (rgba_color(p.diff_add_bg), "+", color(p.diff_add_fg)),
            DiffLineKind::Deletion => (rgba_color(p.diff_del_bg), "-", color(p.diff_del_fg)),
            DiffLineKind::Context => (color(p.bg_canvas), " ", color(p.text_muted)),
        };

        let file_path = diff.path.clone();
        let hunk_ctx = extract_hunk_context(hunk, line_no, line_no);

        div()
            .flex_1()
            .min_w_0()
            .min_h(px(22.))
            .flex()
            .items_center()
            .bg(bg)
            .border_r_1()
            .border_color(color(p.border_subtle))
            .overflow_hidden()
            .child(
                div()
                    .id(("split-add-comment", elem_id))
                    .w(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(color(p.accent_brand))
                    .on_click(
                        cx.listener(move |view, ev: &gpui_kit::ClickEvent, window, cx| {
                            view.start_or_extend_comment(
                                file_path.clone(),
                                line_no,
                                hunk_ctx.clone(),
                                ev.modifiers().shift,
                                window,
                                cx,
                            );
                        }),
                    )
                    .child("+"),
            )
            .child(
                div()
                    .w(px(42.))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(num_str),
            )
            .child(
                div()
                    .w(px(16.))
                    .text_xs()
                    .text_color(prefix_fg)
                    .child(prefix),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .pr_2()
                    .text_color(color(p.text_primary))
                    .child(line.content.clone()),
            )
            .into_any_element()
    }

    fn attach_inline_threads(
        &self,
        line_el: gpui_kit::AnyElement,
        file_path: &Path,
        target_line: u32,
        file_comments: &[ReviewComment],
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let matching: Vec<&ReviewComment> = file_comments
            .iter()
            .filter(|c| c.end_line == target_line)
            .collect();
        let show_composer = self
            .composing_comment
            .as_ref()
            .is_some_and(|d| d.file_path == file_path && d.end_line == target_line);

        if matching.is_empty() && !show_composer {
            return line_el;
        }

        let mut wrapper = div().w_full().flex().flex_col().child(line_el);

        for comment in matching {
            let range_label = if comment.start_line == comment.end_line {
                format!("Line {}", comment.start_line)
            } else {
                format!("Lines {}-{}", comment.start_line, comment.end_line)
            };
            let comment_for_copy = comment.clone();
            let comment_for_edit = comment.clone();
            let delete_id = comment.id.clone();

            wrapper = wrapper.child(
                div()
                    .mx_6()
                    .my_1()
                    .p_3()
                    .rounded_sm()
                    .bg(color(p.bg_elevated))
                    .border_1()
                    .border_color(color(p.border_subtle))
                    .border_l_4()
                    .border_color(color(p.accent_brand))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(
                                div()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.accent_brand))
                                    .child(format!("Local Review · {range_label}")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("edit-{}", comment.id)))
                                            .px_2()
                                            .py(px(2.))
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(color(p.bg_surface))
                                            .text_color(color(p.text_muted))
                                            .on_click(cx.listener(move |view, _, window, cx| {
                                                view.composing_comment = Some(CommentDraft {
                                                    file_path: comment_for_edit.file_path.clone(),
                                                    start_line: comment_for_edit.start_line,
                                                    end_line: comment_for_edit.end_line,
                                                    hunk_context: comment_for_edit
                                                        .hunk_context
                                                        .clone(),
                                                    editing_id: Some(comment_for_edit.id.clone()),
                                                });
                                                let body = comment_for_edit.body.clone();
                                                view.comment_input.update(cx, |input, cx| {
                                                    input.set_value(body, window, cx);
                                                });
                                                cx.notify();
                                            }))
                                            .child("Edit"),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("del-{}", comment.id)))
                                            .px_2()
                                            .py(px(2.))
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(color(p.bg_surface))
                                            .text_color(color(p.diff_del_fg))
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.review_store.delete(&delete_id);
                                                view.persist_comments();
                                                cx.notify();
                                            }))
                                            .child("Delete"),
                                    )
                                    .child(
                                        div()
                                            .id(SharedString::from(format!("copy-{}", comment.id)))
                                            .px_2()
                                            .py(px(2.))
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(color(p.accent_brand))
                                            .text_color(color(p.bg_canvas))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.copy_comments_to_clipboard(
                                                    &[&comment_for_copy],
                                                    cx,
                                                );
                                            }))
                                            .child("Copy for Agent"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.text_primary))
                            .child(comment.body.clone()),
                    ),
            );
        }

        if show_composer && let Some(draft) = &self.composing_comment {
            let range_label = if draft.start_line == draft.end_line {
                format!("Line {}", draft.start_line)
            } else {
                format!("Lines {}-{}", draft.start_line, draft.end_line)
            };
            wrapper = wrapper.child(
                div()
                    .mx_6()
                    .my_1()
                    .p_3()
                    .rounded_sm()
                    .bg(color(p.bg_elevated))
                    .border_1()
                    .border_color(color(p.accent_brand))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(format!(
                                "New comment on {range_label} (Shift+Click another line for range)"
                            )),
                    )
                    .child(
                        div()
                            .h(px(72.))
                            .w_full()
                            .child(Textarea::new(&self.comment_input).h_full()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .child(
                                div()
                                    .id("save-inline-comment")
                                    .px_3()
                                    .py(px(4.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.accent_brand))
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.bg_canvas))
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.save_composing_comment(window, cx);
                                    }))
                                    .child("Save Comment"),
                            )
                            .child(
                                div()
                                    .id("cancel-inline-comment")
                                    .px_3()
                                    .py(px(4.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.bg_surface))
                                    .text_xs()
                                    .text_color(color(p.text_muted))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.composing_comment = None;
                                        cx.notify();
                                    }))
                                    .child("Cancel"),
                            ),
                    ),
            );
        }

        wrapper.into_any_element()
    }
}

const fn status_color(p: QuarkPalette, status: FileGitStatus) -> u32 {
    match status {
        FileGitStatus::Added | FileGitStatus::Untracked => p.diff_add_fg,
        FileGitStatus::Deleted => p.diff_del_fg,
        FileGitStatus::Modified | FileGitStatus::Renamed => p.accent_brand,
        FileGitStatus::Conflicted => p.pr_unresolved,
    }
}

impl WorkspaceView {
    fn on_open_fuzzy_finder(
        &mut self,
        _: &OpenFuzzyFinder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_overlay = Some(OverlayKind::FuzzyFinder);
        self.fuzzy_input
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.fuzzy_results = fuzzy_find_files(&self.file_tree.nodes, "", 40);
        self.fuzzy_selected = 0;
        self.fuzzy_input
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn on_open_project_search(
        &mut self,
        _: &OpenProjectSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_overlay = Some(OverlayKind::ProjectSearch);
        self.search_input
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn open_branch_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.remote_repo.is_some() {
            return;
        }
        self.switcher_error = None;
        self.switcher_selected = 0;
        self.switcher_branches = match list_local_branches(&self.repo_root) {
            Ok(branches) => branches,
            Err(err) => {
                self.switcher_error = Some(err.to_string());
                Vec::new()
            }
        };
        self.switcher_worktrees = match list_worktrees(&self.repo_root) {
            Ok(worktrees) => worktrees,
            Err(err) => {
                if self.switcher_error.is_none() {
                    self.switcher_error = Some(err.to_string());
                }
                Vec::new()
            }
        };
        self.active_overlay = Some(OverlayKind::BranchSwitcher);
        self.switcher_filter_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    fn filtered_switcher_entries(
        &self,
        cx: &Context<Self>,
    ) -> (Vec<WorktreeEntry>, Vec<BranchEntry>) {
        let query = self
            .switcher_filter_input
            .read(cx)
            .value()
            .trim()
            .to_lowercase();
        let worktrees = self
            .switcher_worktrees
            .iter()
            .filter(|wt| {
                query.is_empty()
                    || wt.name.to_lowercase().contains(&query)
                    || wt
                        .branch
                        .as_deref()
                        .is_some_and(|b| b.to_lowercase().contains(&query))
                    || wt.path.to_string_lossy().to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        let branches = self
            .switcher_branches
            .iter()
            .filter(|b| query.is_empty() || b.name.to_lowercase().contains(&query))
            .cloned()
            .collect();
        (worktrees, branches)
    }

    fn switcher_items(&self, cx: &Context<Self>) -> Vec<SwitcherItem> {
        let (worktrees, branches) = self.filtered_switcher_entries(cx);
        let mut items = Vec::with_capacity(worktrees.len() + branches.len());
        for wt in worktrees {
            items.push(SwitcherItem::Worktree(wt.path));
        }
        for branch in branches {
            items.push(SwitcherItem::Branch(branch.name));
        }
        items
    }

    fn activate_selected_switcher_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.switcher_items(cx);
        let Some(item) = items.get(self.switcher_selected).cloned() else {
            return;
        };
        match item {
            SwitcherItem::Worktree(path) => self.switch_worktree(&path, window, cx),
            SwitcherItem::Branch(branch) => self.checkout_branch(&branch, window, cx),
        }
    }

    fn checkout_branch(&mut self, branch_name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref());
        if current == Some(branch_name) {
            self.active_overlay = None;
            self.switcher_error = None;
            cx.notify();
            return;
        }

        if let Err(err) = checkout_local_branch(&self.repo_root, branch_name) {
            self.switcher_error = Some(err.to_string());
            self.status_message = Some(format!("Branch checkout failed: {err}"));
            cx.notify();
            return;
        }

        self.active_overlay = None;
        self.switcher_error = None;
        self.base_branch = detect_base_branch(&self.repo_root);
        self.refresh_repo_and_tree();
        if let Some(idx) = self.active_tab
            && let Some(tab) = self.tabs.get(idx)
            && !tab.dirty
        {
            let path = tab.abs_path.clone();
            if path.is_file() {
                self.reload_active_tab_from_disk(&path, window, cx);
            }
        }
        self.pr_loaded_once = false;
        self.status_message = Some(format!("Switched to branch '{branch_name}'"));
        cx.notify();
    }

    fn switch_worktree(&mut self, target_path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let canonical = fs::canonicalize(target_path).unwrap_or_else(|_| target_path.to_path_buf());
        if canonical == self.repo_root {
            self.active_overlay = None;
            self.switcher_error = None;
            cx.notify();
            return;
        }
        if self.tabs.iter().any(|t| t.dirty) {
            self.switcher_error =
                Some("Save or discard unsaved file edits before switching worktrees.".to_owned());
            cx.notify();
            return;
        }

        self.persist_state();
        self.persist_comments();

        self.active_overlay = None;
        self.switcher_error = None;
        self.repo_root = canonical.clone();
        self.repo_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("quark")
            .to_owned();
        self.state_dir = default_data_dir().map(|dir| workspace_state_dir(&dir, &canonical));
        crate::record_local_recent_and_refresh_menus(&canonical, cx);
        let persisted = self
            .state_dir
            .as_deref()
            .and_then(|dir| WorkspaceState::load(dir).ok())
            .unwrap_or_default();
        self.sidebar_visible = persisted.sidebar_visible;
        self.modified_only = persisted.modified_only_filter;
        self.review_store = self
            .state_dir
            .as_deref()
            .and_then(|dir| ReviewStore::load(dir).ok())
            .unwrap_or_default();
        self.expanded_dirs.clear();
        self.composing_comment = None;
        self.tabs.clear();
        self.active_tab = None;
        self.editor_state.update(cx, |editor, cx| {
            editor.set_value("", window, cx);
        });
        self.terminal_session = None;
        self.terminal_error = None;
        self.pr_list.clear();
        self.selected_pr = None;
        self.selected_pr_file = None;
        self.sync_editor_pr_spacers(cx);
        self.pr_loaded_once = false;
        self.pr_error = None;
        self.diff_target = DiffTarget::WorkingTree;
        self.base_branch = detect_base_branch(&canonical);
        self._workspace_watcher = WorkspaceWatcher::new(&canonical, 75).ok();

        self.refresh_repo_and_tree();
        for rel in persisted.open_files {
            let abs = self.repo_root.join(rel);
            if abs.is_file() {
                self.open_file_path(&abs, window, cx);
            }
        }
        if let Some(active_rel) = persisted.active_file {
            let active_abs = self.repo_root.join(active_rel);
            if let Some(idx) = self.tabs.iter().position(|t| t.abs_path == active_abs) {
                self.select_tab(idx, window, cx);
            }
        }
        self.status_message = Some(format!("Switched worktree to {}", self.repo_name));
        cx.notify();
    }

    fn on_toggle_terminal(
        &mut self,
        _: &ToggleTerminal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_terminal(window, cx);
    }

    fn on_dismiss_overlay(
        &mut self,
        _: &DismissOverlay,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_overlay.is_some() {
            self.active_overlay = None;
            cx.notify();
        } else if self.diff_find_open {
            self.diff_find_open = false;
            cx.notify();
        }
    }

    fn compute_terminal_grid(&self, window: &Window) -> (u16, u16) {
        let viewport_w: f32 = window.viewport_size().width.into();
        let sidebar_w = if self.sidebar_visible { 260.0 } else { 0.0 };
        let avail_w = (viewport_w - 44.0 - sidebar_w - 20.0).max(160.0);
        let font_px = f32::from(self.effective_font_size().saturating_sub(1).max(11));
        let font = gpui_kit::Font {
            family: SharedString::from(self.settings.font_family.clone()),
            ..Default::default()
        };
        let font_id = window.text_system().resolve_font(&font);
        let measured: f32 = window
            .text_system()
            .layout_width(font_id, px(font_px), '0')
            .into();
        let char_w = if measured > 1.0 {
            measured
        } else {
            font_px * 0.65
        };
        let cols = ((avail_w / char_w).floor() as i32 - 2).clamp(20, 300) as u16;
        (cols, 13)
    }

    fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_visible = !self.terminal_visible;
        if self.terminal_visible {
            if self.terminal_session.is_none() {
                let (cols, rows) = self.compute_terminal_grid(window);
                let mut config = TerminalConfig::new(self.repo_root.clone());
                config.cols = cols;
                config.rows = rows;
                match TerminalSession::spawn(config) {
                    Ok(session) => {
                        self.terminal_session = Some(session);
                        self.terminal_error = None;
                    }
                    Err(err) => {
                        self.terminal_error = Some(err.to_string());
                    }
                }
            }
            self.terminal_cursor_visible = true;
            self.terminal_cursor_last_toggle = Instant::now();
            self.terminal_focus.focus(window, cx);
        }
        cx.notify();
    }

    fn restart_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_session = None;
        let (cols, rows) = self.compute_terminal_grid(window);
        let mut config = TerminalConfig::new(self.repo_root.clone());
        config.cols = cols;
        config.rows = rows;
        match TerminalSession::spawn(config) {
            Ok(session) => {
                self.terminal_session = Some(session);
                self.terminal_error = None;
            }
            Err(err) => {
                self.terminal_error = Some(err.to_string());
            }
        }
        self.terminal_focus.focus(window, cx);
        cx.notify();
    }

    fn run_project_search(&mut self, query: &str) {
        match search_project(&self.repo_root, query, &self.search_options) {
            Ok(results) => {
                self.search_results = results;
                self.search_selected = 0;
                self.search_error = None;
            }
            Err(err) => {
                self.search_results = SearchResults::default();
                self.search_error = Some(err.to_string());
            }
        }
    }

    fn open_file_at_line(
        &mut self,
        rel_path: &Path,
        line: u32,
        col: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_view = SidebarView::Files;
        let abs = self.repo_root.join(rel_path);
        self.open_file_path(&abs, window, cx);
        let target = Position::new(line.saturating_sub(1), col.saturating_sub(1));
        self.editor_state.update(cx, |state, cx| {
            state.set_cursor_position(target, window, cx);
        });
    }

    fn render_terminal_drawer(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let shell_label = self
            .terminal_session
            .as_ref()
            .map_or("shell", TerminalSession::shell_name)
            .to_owned();
        let exited = self
            .terminal_session
            .as_ref()
            .is_some_and(TerminalSession::is_exited);

        let header = div()
            .h(px(28.))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(color(p.text_primary))
                    .child(format!("TERMINAL · {shell_label}"))
                    .when(exited, |el| {
                        el.child(div().text_color(color(0xEF4444)).child("(exited)"))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("terminal-restart-btn")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(color(p.bg_elevated))
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.restart_terminal(window, cx);
                            }))
                            .child("Restart"),
                    )
                    .child(
                        div()
                            .id("terminal-close-btn")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_terminal(window, cx);
                            }))
                            .child("×"),
                    ),
            );

        let body = if let Some(err) = &self.terminal_error {
            div()
                .flex_1()
                .p_3()
                .text_xs()
                .text_color(color(0xEF4444))
                .child(format!("Failed to start terminal: {err}"))
                .into_any_element()
        } else if let Some(session) = &self.terminal_session {
            let snap = session.snapshot();
            let mut rows_col = div()
                .id("terminal-output-scroll")
                .flex_1()
                .w_full()
                .p_2()
                .overflow_y_scroll()
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(
                    self.effective_font_size().saturating_sub(1).max(11),
                )));

            for line in &snap.lines {
                let mut row_div = div()
                    .w_full()
                    .min_h(px(16.))
                    .flex()
                    .flex_row()
                    .items_center();

                if line.spans.is_empty() {
                    row_div = row_div.child(div().child(" "));
                } else {
                    for span in &line.spans {
                        let (fg_hex, bg_hex) =
                            resolve_terminal_colors(span, &p, self.terminal_cursor_visible);
                        row_div = row_div.child(
                            div()
                                .text_color(color(fg_hex))
                                .when_some(bg_hex, |el, bg| el.bg(color(bg)))
                                .when(span.bold, |el| {
                                    el.font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                })
                                .child(span.text.clone()),
                        );
                    }
                }
                rows_col = rows_col.child(row_div);
            }

            rows_col.into_any_element()
        } else {
            div()
                .flex_1()
                .p_3()
                .text_xs()
                .text_color(color(p.text_muted))
                .child("Starting shell...")
                .into_any_element()
        };

        div()
            .id("terminal-drawer")
            .h(px(240.))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .bg(color(p.bg_canvas))
            .border_t_1()
            .border_color(color(p.border_subtle))
            .key_context("Terminal")
            .track_focus(&self.terminal_focus)
            .on_action(
                cx.listener(|view, _: &gpui_kit::component::input::Copy, _window, cx| {
                    if let Some(session) = &view.terminal_session {
                        let text = snapshot_to_clipboard_text(&session.snapshot());
                        if !text.is_empty() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            view.status_message = Some(String::from("Copied terminal output"));
                            cx.notify();
                        }
                    }
                }),
            )
            .on_action(
                cx.listener(|view, _: &gpui_kit::component::input::Paste, _window, cx| {
                    if let Some(item) = cx.read_from_clipboard()
                        && let Some(text) = item.text()
                        && let Some(session) = &view.terminal_session
                    {
                        session.write_str(&text);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_click(cx.listener(|view, _, window, cx| {
                view.terminal_cursor_visible = true;
                view.terminal_cursor_last_toggle = Instant::now();
                view.terminal_focus.focus(window, cx);
                cx.notify();
            }))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _window, cx| {
                view.terminal_cursor_visible = true;
                view.terminal_cursor_last_toggle = Instant::now();
                if let Some(bytes) = keystroke_to_pty_bytes(&event.keystroke)
                    && let Some(session) = &view.terminal_session
                {
                    session.write_bytes(&bytes);
                    cx.stop_propagation();
                }
            }))
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_overlay(&self, kind: OverlayKind, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let modal = match kind {
            OverlayKind::FuzzyFinder => self.render_fuzzy_finder(cx),
            OverlayKind::ProjectSearch => self.render_project_search(cx),
            OverlayKind::BranchSwitcher => self.render_branch_switcher(cx),
        };

        div()
            .id("workspace-overlay-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba_color(0x00000088))
            .flex()
            .justify_center()
            .pt(px(64.))
            .on_click(cx.listener(|view, _, _, cx| {
                view.active_overlay = None;
                cx.notify();
            }))
            .child(modal)
            .into_any_element()
    }

    fn render_fuzzy_finder(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let mut list = div()
            .id("fuzzy-results-list")
            .max_h(px(360.))
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_1();

        if self.fuzzy_results.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child("No matching files."),
            );
        } else {
            for (idx, hit) in self.fuzzy_results.iter().enumerate() {
                let selected = idx == self.fuzzy_selected;
                let rel_str = hit.rel_path.to_string_lossy().to_string();
                let rel_path = hit.rel_path.clone();

                list = list.child(
                    div()
                        .id(("fuzzy-hit", idx))
                        .w_full()
                        .px_3()
                        .py(px(6.))
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_2()
                        .bg(if selected {
                            color(p.bg_elevated)
                        } else {
                            color(p.bg_surface)
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.active_overlay = None;
                            view.active_view = SidebarView::Files;
                            let abs = view.repo_root.join(&rel_path);
                            view.open_file_path(&abs, window, cx);
                        }))
                        .child(
                            Icon::new(IconName::File)
                                .size(px(14.))
                                .text_color(color(p.text_muted)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(if selected {
                                    color(p.accent_brand)
                                } else {
                                    color(p.text_primary)
                                })
                                .child(rel_str),
                        ),
                );
            }
        }

        div()
            .id("fuzzy-finder-modal")
            .w(px(580.))
            .max_h(px(440.))
            .bg(color(p.bg_surface))
            .border_1()
            .border_color(color(p.border_subtle))
            .rounded_md()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "down" if !view.fuzzy_results.is_empty() => {
                        view.fuzzy_selected = (view.fuzzy_selected + 1) % view.fuzzy_results.len();
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "up" if !view.fuzzy_results.is_empty() => {
                        view.fuzzy_selected = if view.fuzzy_selected == 0 {
                            view.fuzzy_results.len() - 1
                        } else {
                            view.fuzzy_selected - 1
                        };
                        cx.notify();
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .child(Input::new(&self.fuzzy_input)),
            )
            .child(list)
            .into_any_element()
    }

    fn render_branch_switcher(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let (worktrees, branches) = self.filtered_switcher_entries(cx);
        let total_items = worktrees.len() + branches.len();

        let mut list = div()
            .id("branch-switcher-list")
            .max_h(px(380.))
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_1();

        let mut item_idx = 0usize;

        if !worktrees.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .pt_2()
                    .pb_1()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(color(p.text_muted))
                    .child("WORKTREES"),
            );
            for wt in worktrees {
                let selected = item_idx == self.switcher_selected;
                let wt_path = wt.path.clone();
                let path_label = wt.path.to_string_lossy().to_string();
                let branch_label = wt.branch.clone().unwrap_or_else(|| "detached".to_owned());

                list = list.child(
                    div()
                        .id(("switcher-wt", item_idx))
                        .w_full()
                        .px_3()
                        .py(px(6.))
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .bg(if selected {
                            color(p.bg_elevated)
                        } else {
                            color(p.bg_surface)
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.switch_worktree(&wt_path, window, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::Folder).size(px(14.)).text_color(
                                    if wt.is_current {
                                        color(p.accent_brand)
                                    } else {
                                        color(p.text_muted)
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(if selected || wt.is_current {
                                                    color(p.text_primary)
                                                } else {
                                                    color(p.text_muted)
                                                })
                                                .child(format!("{} ({branch_label})", wt.name)),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_xs()
                                                .text_color(color(p.text_muted))
                                                .child(path_label),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .when(wt.is_locked, |el| {
                                    el.child(
                                        Icon::new(IconName::Lock)
                                            .size(px(12.))
                                            .text_color(color(p.text_muted)),
                                    )
                                })
                                .when(wt.is_main, |el| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded_sm()
                                            .bg(color(p.bg_canvas))
                                            .text_xs()
                                            .text_color(color(p.text_muted))
                                            .child("main"),
                                    )
                                })
                                .when(wt.is_current, |el| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded_sm()
                                            .bg(color(p.bg_canvas))
                                            .text_xs()
                                            .text_color(color(p.accent_brand))
                                            .child("current"),
                                    )
                                }),
                        ),
                );
                item_idx += 1;
            }
        }

        if !branches.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .pt_2()
                    .pb_1()
                    .text_xs()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(color(p.text_muted))
                    .child("LOCAL BRANCHES"),
            );
            for branch in branches {
                let selected = item_idx == self.switcher_selected;
                let branch_name = branch.name.clone();
                let short_oid = branch.last_commit_short.clone();

                list = list.child(
                    div()
                        .id(("switcher-branch", item_idx))
                        .w_full()
                        .px_3()
                        .py(px(6.))
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .bg(if selected {
                            color(p.bg_elevated)
                        } else {
                            color(p.bg_surface)
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.checkout_branch(&branch_name, window, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(Icon::new(IconName::GitBranch).size(px(14.)).text_color(
                                    if branch.is_head {
                                        color(p.accent_brand)
                                    } else {
                                        color(p.text_muted)
                                    },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(if selected || branch.is_head {
                                            color(p.accent_brand)
                                        } else {
                                            color(p.text_primary)
                                        })
                                        .child(branch.name),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .when_some(short_oid, |el, oid| {
                                    el.child(
                                        div().text_xs().text_color(color(p.text_muted)).child(oid),
                                    )
                                })
                                .when(branch.is_head, |el| {
                                    el.child(
                                        div()
                                            .px_1p5()
                                            .py(px(1.))
                                            .rounded_sm()
                                            .bg(color(p.bg_canvas))
                                            .text_xs()
                                            .text_color(color(p.accent_brand))
                                            .child("current"),
                                    )
                                }),
                        ),
                );
                item_idx += 1;
            }
        }

        if total_items == 0 {
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child("No matching branches or worktrees."),
            );
        }

        div()
            .id("branch-switcher-modal")
            .w(px(560.))
            .max_h(px(480.))
            .bg(color(p.bg_surface))
            .border_1()
            .border_color(color(p.border_subtle))
            .rounded_md()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                if total_items == 0 {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "down" => {
                        view.switcher_selected = (view.switcher_selected + 1) % total_items;
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "up" => {
                        view.switcher_selected = if view.switcher_selected == 0 {
                            total_items - 1
                        } else {
                            view.switcher_selected - 1
                        };
                        cx.notify();
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .child(Input::new(&self.switcher_filter_input)),
            )
            .when_some(self.switcher_error.clone(), |el, err| {
                el.child(
                    div()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(color(p.border_subtle))
                        .bg(color(p.bg_elevated))
                        .text_xs()
                        .text_color(color(p.diff_del_fg))
                        .child(err),
                )
            })
            .child(list)
            .into_any_element()
    }

    fn render_project_search(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let case_on = self.search_options.case_sensitive;
        let regex_on = self.search_options.use_regex;

        let mut list = div()
            .id("project-search-results")
            .max_h(px(400.))
            .w_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_1();

        if let Some(err) = &self.search_error {
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(color(0xEF4444))
                    .child(err.clone()),
            );
        } else if self.search_results.matches.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .py_3()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child("Type to search across repository files."),
            );
        } else {
            for (idx, hit) in self.search_results.matches.iter().enumerate() {
                let selected = idx == self.search_selected;
                let rel_path = hit.rel_path.clone();
                let line = hit.line_number;
                let col = hit.column;
                let location = format!("{}:{}", hit.rel_path.display(), hit.line_number);
                let preview = hit.line_text.trim().to_owned();

                list = list.child(
                    div()
                        .id(("search-hit", idx))
                        .w_full()
                        .px_3()
                        .py(px(6.))
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .bg(if selected {
                            color(p.bg_elevated)
                        } else {
                            color(p.bg_surface)
                        })
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.active_overlay = None;
                            view.open_file_at_line(&rel_path, line, col, window, cx);
                        }))
                        .child(
                            div()
                                .text_xs()
                                .text_color(if selected {
                                    color(p.accent_brand)
                                } else {
                                    color(p.text_muted)
                                })
                                .child(location),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_xs()
                                .text_color(color(p.text_primary))
                                .child(preview),
                        ),
                );
            }
        }

        let summary = if self.search_results.matches.is_empty() {
            String::new()
        } else if self.search_results.truncated {
            format!(
                "{}+ matches across {} files (truncated)",
                self.search_results.matches.len(),
                self.search_results.files_matched
            )
        } else {
            format!(
                "{} matches across {} files",
                self.search_results.matches.len(),
                self.search_results.files_matched
            )
        };

        div()
            .id("project-search-modal")
            .w(px(680.))
            .max_h(px(520.))
            .bg(color(p.bg_surface))
            .border_1()
            .border_color(color(p.border_subtle))
            .rounded_md()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.search_input)))
                    .child(
                        div()
                            .id("search-toggle-case")
                            .px_2()
                            .py(px(4.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if case_on {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if case_on {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.search_options.case_sensitive =
                                    !view.search_options.case_sensitive;
                                let q = view.search_input.read(cx).value().to_string();
                                view.run_project_search(&q);
                                cx.notify();
                            }))
                            .child("Aa"),
                    )
                    .child(
                        div()
                            .id("search-toggle-regex")
                            .px_2()
                            .py(px(4.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if regex_on {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if regex_on {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.search_options.use_regex = !view.search_options.use_regex;
                                let q = view.search_input.read(cx).value().to_string();
                                view.run_project_search(&q);
                                cx.notify();
                            }))
                            .child(".*"),
                    ),
            )
            .child(list)
            .when(!summary.is_empty(), |el| {
                el.child(
                    div()
                        .px_3()
                        .py_1()
                        .border_t_1()
                        .border_color(color(p.border_subtle))
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .child(summary),
                )
            })
            .into_any_element()
    }
}

impl WorkspaceView {
    fn gh_client(&self) -> GhClient {
        match &self.remote_repo {
            Some(slug) => GhClient::for_remote(slug.clone()),
            None => GhClient::new(self.repo_root.clone()),
        }
    }

    fn refresh_prs(
        &mut self,
        auto_select: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pr_loading = true;
        self.pr_error = None;
        self.pr_loaded_once = true;
        let client = self.gh_client();
        let current_branch = self.repo_snapshot.as_ref().and_then(|s| s.branch.clone());
        let already_selected = self.selected_pr.as_ref().map(|d| d.summary.number);

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.list_open_prs() })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.pr_loading = false;
                match result {
                    Ok(prs) => {
                        let target_pr = auto_select.or(already_selected).or_else(|| {
                            current_branch.as_deref().and_then(|b| {
                                prs.iter().find(|p| p.head_ref == b).map(|p| p.number)
                            })
                        });
                        view.pr_list = prs;
                        view.pr_error = None;
                        if let Some(num) = target_pr {
                            view.load_pr_detail(num, window, cx);
                        }
                    }
                    Err(err) => {
                        view.pr_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_pr_file_viewed(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(detail) = &mut self.selected_pr else {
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
                    if let Some(detail) = &mut view.selected_pr {
                        if was_viewed {
                            detail.viewed_files.insert(path);
                        } else {
                            detail.viewed_files.remove(&path);
                        }
                    }
                    view.status_message = Some(format!("Failed to update viewed state: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn render_pr_thread_filter_bar(
        &self,
        id_prefix: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap_1()
            .children(
                PrThreadFilter::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(idx, filter)| {
                        let is_active = self.pr_thread_filter == filter;
                        div()
                            .id((id_prefix, idx))
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if is_active {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if is_active {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.pr_thread_filter = filter;
                                view.sync_editor_pr_spacers(cx);
                                cx.notify();
                            }))
                            .child(filter.label())
                    }),
            )
            .into_any_element()
    }

    fn load_pr_detail(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.pr_loading = true;
        self.pr_error = None;
        let client = self.gh_client();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.fetch_pr_detail(number) })
                .await;

            let _ = this.update_in(cx, |view, _window, cx| {
                view.pr_loading = false;
                match result {
                    Ok(detail) => {
                        let switched_pr = view
                            .selected_pr
                            .as_ref()
                            .is_none_or(|prev| prev.summary.number != detail.summary.number);
                        if switched_pr {
                            view.pr_summary_expanded = true;
                            view.pr_checks_expanded = false;
                        }
                        let keep_file = view
                            .selected_pr_file
                            .as_ref()
                            .filter(|p| detail.files.iter().any(|f| &f.path == *p))
                            .cloned();
                        view.selected_pr_file =
                            keep_file.or_else(|| detail.files.first().map(|f| f.path.clone()));
                        view.selected_pr = Some(detail);
                        view.pr_error = None;
                        view.sync_editor_pr_spacers(cx);
                    }
                    Err(err) => {
                        view.pr_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_pr_reply(
        &mut self,
        thread_id: String,
        pr_number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = self.pr_input.read(cx).value().trim().to_owned();
        if body.is_empty() {
            return;
        }
        self.pr_loading = true;
        let client = self.gh_client();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.reply_to_thread(&thread_id, &body) })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.pr_loading = false;
                match result {
                    Ok(()) => {
                        view.replying_thread_id = None;
                        view.sync_editor_pr_spacers(cx);
                        view.pr_input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        view.status_message = Some("Posted PR reply".to_owned());
                        view.load_pr_detail(pr_number, window, cx);
                    }
                    Err(err) => {
                        view.pr_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_pr_thread_resolved(
        &mut self,
        thread_id: String,
        resolved: bool,
        pr_number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pr_loading = true;
        let client = self.gh_client();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.set_thread_resolved(&thread_id, resolved) })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.pr_loading = false;
                match result {
                    Ok(()) => {
                        view.status_message = Some(if resolved {
                            "Resolved PR thread".to_owned()
                        } else {
                            "Reopened PR thread".to_owned()
                        });
                        view.load_pr_detail(pr_number, window, cx);
                    }
                    Err(err) => {
                        view.pr_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_new_pr_thread(
        &mut self,
        pr_node_id: String,
        pr_number: u64,
        path: PathBuf,
        line: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let body = self.pr_input.read(cx).value().trim().to_owned();
        if body.is_empty() {
            return;
        }
        self.pr_loading = true;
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
                view.pr_loading = false;
                match result {
                    Ok(()) => {
                        view.pr_new_comment = None;
                        view.pr_input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        view.status_message = Some("Posted PR review comment".to_owned());
                        view.load_pr_detail(pr_number, window, cx);
                    }
                    Err(err) => {
                        view.pr_error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_pr_threads_for_agent(&mut self, threads: &[&PrReviewThread], cx: &mut Context<Self>) {
        let Some(detail) = &self.selected_pr else {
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
            self.status_message = Some(format!("Copied {} PR thread(s) for agent", threads.len()));
            cx.notify();
        }
    }

    fn refresh_pr_checks(&mut self, pr_number: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.pr_checks_loading = true;
        cx.notify();
        let client = self.gh_client();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { client.fetch_pr_checks(pr_number) })
                .await;

            let _ = this.update_in(cx, |view, _window, cx| {
                view.pr_checks_loading = false;
                match result {
                    Ok(checks) => {
                        if let Some(detail) = &mut view.selected_pr
                            && detail.summary.number == pr_number
                        {
                            detail.checks = checks;
                        }
                        view.status_message = Some("Refreshed CI checks".to_owned());
                    }
                    Err(err) => {
                        view.status_message = Some(format!("Failed to refresh CI checks: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn copy_pr_review_request_for_agent(&mut self, cx: &mut Context<Self>) {
        let Some(detail) = &self.selected_pr else {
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
        self.status_message = Some(format!(
            "Copied PR #{} review prompt for your AI CLI",
            detail.summary.number
        ));
        cx.notify();
    }

    fn copy_local_review_request_for_agent(&mut self, cx: &mut Context<Self>) {
        if self.file_diffs.is_empty() {
            return;
        }
        let files: Vec<ReviewRequestFile<'_>> = self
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
        let (base_branch, diff_command) = match &self.diff_target {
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
        };
        let prompt = format_review_request_for_agent(&ctx);
        cx.write_to_clipboard(ClipboardItem::new_string(prompt));
        self.status_message = Some("Copied local review prompt for your AI CLI".to_owned());
        cx.notify();
    }

    fn submit_pr_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pr_review_submitting {
            return;
        }
        let Some(detail) = &self.selected_pr else {
            return;
        };

        let body = self.pr_review_input.read(cx).value().to_string();
        if body.trim().is_empty()
            && matches!(
                self.pr_review_event,
                PrReviewEvent::RequestChanges | PrReviewEvent::Comment
            )
        {
            self.status_message = Some("Please enter a comment before submitting.".to_owned());
            cx.notify();
            return;
        }

        let pr_node_id = detail.summary.node_id.clone();
        let pr_number = detail.summary.number;
        let event = self.pr_review_event;
        let client = self.gh_client();
        self.pr_review_submitting = true;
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
                view.pr_review_submitting = false;
                match result {
                    Ok(()) => {
                        view.pr_review_composer_open = false;
                        view.pr_review_input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        view.status_message = Some(format!(
                            "Submitted {} review on PR #{pr_number}",
                            event.label()
                        ));
                        view.load_pr_detail(pr_number, window, cx);
                    }
                    Err(err) => {
                        view.status_message = Some(format!("Failed to submit review: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn toggle_stage_file(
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
                self.status_message = Some(format!(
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
                self.status_message = Some(format!("Git stage failed: {err}"));
            }
        }
        cx.notify();
    }

    fn stage_all_files(&mut self, cx: &mut Context<Self>) {
        match stage_all(&self.repo_root) {
            Ok(()) => {
                self.refresh_repo_and_tree();
                self.status_message = Some("Staged all changes".to_owned());
            }
            Err(err) => {
                self.status_message = Some(format!("Stage all failed: {err}"));
            }
        }
        cx.notify();
    }

    fn unstage_all_files(&mut self, cx: &mut Context<Self>) {
        match unstage_all(&self.repo_root) {
            Ok(()) => {
                self.refresh_repo_and_tree();
                self.status_message = Some("Unstaged all changes".to_owned());
            }
            Err(err) => {
                self.status_message = Some(format!("Unstage all failed: {err}"));
            }
        }
        cx.notify();
    }

    fn commit_staged_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.committing || self.remote_repo.is_some() {
            return;
        }
        let staged_count = self
            .repo_snapshot
            .as_ref()
            .map_or(0, |s| s.staged_paths.len());
        if staged_count == 0 {
            self.status_message = Some("Stage at least one file before committing.".to_owned());
            cx.notify();
            return;
        }
        let message = self.commit_message_input.read(cx).value().to_string();
        if message.trim().is_empty() {
            self.status_message = Some("Enter a commit message first.".to_owned());
            cx.notify();
            return;
        }

        let root = self.repo_root.clone();
        self.committing = true;
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { commit_staged(&root, &message) })
                .await;

            let _ = this.update_in(cx, |view, window, cx| {
                view.committing = false;
                match result {
                    Ok(res) => {
                        view.commit_message_input
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        view.refresh_repo_and_tree();
                        view.status_message =
                            Some(format!("Committed {}: {}", res.short_oid, res.summary));
                    }
                    Err(err) => {
                        view.status_message = Some(format!("Commit failed: {err}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_prs_sidebar(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;

        if let Some(detail) = &self.selected_pr {
            let pr_num = detail.summary.number;
            let unresolved_count = detail.threads.iter().filter(|t| !t.is_resolved).count();

            let top_bar = div()
                .px_2()
                .py_2()
                .flex()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(color(p.border_subtle))
                .child(
                    div()
                        .id("pr-back-btn")
                        .px_2()
                        .py(px(2.))
                        .rounded_sm()
                        .cursor_pointer()
                        .bg(color(p.bg_elevated))
                        .text_xs()
                        .text_color(color(p.text_primary))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.selected_pr = None;
                            view.selected_pr_file = None;
                            view.replying_thread_id = None;
                            view.pr_new_comment = None;
                            view.pr_review_composer_open = false;
                            view.pr_review_submitting = false;
                            view.sync_editor_pr_spacers(cx);
                            cx.notify();
                        }))
                        .child("← PRs"),
                )
                .child(
                    div()
                        .id("pr-refresh-detail-btn")
                        .px_2()
                        .py(px(2.))
                        .rounded_sm()
                        .cursor_pointer()
                        .bg(color(p.bg_elevated))
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.load_pr_detail(pr_num, window, cx);
                        }))
                        .child(if self.pr_loading {
                            "Loading..."
                        } else {
                            "Refresh"
                        }),
                );

            let pr_meta = div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(color(p.border_subtle))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(color(p.text_primary))
                        .child(format!("#{pr_num} {}", detail.summary.title)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .child(format!(
                            "@{} · {} → {}",
                            detail.summary.author, detail.summary.head_ref, detail.summary.base_ref
                        )),
                )
                .child({
                    let total_files = detail.files.len();
                    let viewed_count = detail
                        .files
                        .iter()
                        .filter(|f| detail.viewed_files.contains(&f.path))
                        .count();
                    let pct = if total_files == 0 {
                        0.0
                    } else {
                        viewed_count as f32 / total_files as f32
                    };
                    div()
                        .mt_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_xs()
                                .text_color(color(p.text_muted))
                                .child(format!("{viewed_count}/{total_files} reviewed")),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(4.))
                                .rounded_sm()
                                .bg(color(p.bg_elevated))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui_kit::relative(pct))
                                        .bg(color(0x22C55E)),
                                ),
                        )
                })
                .child(
                    div()
                        .mt_1()
                        .child(self.render_pr_thread_filter_bar("pr-sidebar-filter", cx)),
                )
                .child({
                    let checks_summary = summarize_pr_checks(&detail.checks);
                    let (checks_label, checks_color) = match checks_summary.state {
                        PrChecksRollupState::Passing => (
                            format!(
                                "✓ {}/{} checks",
                                checks_summary.passed, checks_summary.total
                            ),
                            0x22C55E,
                        ),
                        PrChecksRollupState::Failing => (
                            format!(
                                "✕ {} failing · {}/{}",
                                checks_summary.failed, checks_summary.passed, checks_summary.total
                            ),
                            0xEF4444,
                        ),
                        PrChecksRollupState::Pending => (
                            format!(
                                "● {} pending · {}/{}",
                                checks_summary.pending, checks_summary.passed, checks_summary.total
                            ),
                            0xEAB308,
                        ),
                        PrChecksRollupState::Empty => ("No CI checks".to_owned(), p.text_muted),
                    };
                    let pr_num_for_checks = detail.summary.number;
                    div()
                        .mt_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    div()
                                        .id("pr-checks-toggle")
                                        .flex_1()
                                        .px_2()
                                        .py(px(3.))
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .bg(color(p.bg_elevated))
                                        .text_xs()
                                        .text_color(color(checks_color))
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.pr_checks_expanded = !view.pr_checks_expanded;
                                            cx.notify();
                                        }))
                                        .child(format!(
                                            "{} {}",
                                            checks_label,
                                            if self.pr_checks_expanded {
                                                "▴"
                                            } else {
                                                "▾"
                                            }
                                        )),
                                )
                                .child(
                                    div()
                                        .id("pr-checks-refresh")
                                        .px_2()
                                        .py(px(3.))
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .bg(color(p.bg_elevated))
                                        .text_xs()
                                        .text_color(color(p.text_muted))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            cx.stop_propagation();
                                            view.refresh_pr_checks(pr_num_for_checks, window, cx);
                                        }))
                                        .child(if self.pr_checks_loading { "…" } else { "↻" }),
                                ),
                        )
                        .when(self.pr_checks_expanded && !detail.checks.is_empty(), |el| {
                            el.child(
                                div()
                                    .id("pr-checks-list")
                                    .max_h(px(180.))
                                    .overflow_y_scroll()
                                    .p_1()
                                    .rounded_sm()
                                    .bg(color(p.bg_elevated))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .children(detail.checks.iter().enumerate().map(
                                        |(c_idx, check)| {
                                            let (icon, icon_color) = match check.status {
                                                PrCheckStatus::Pass => ("✓", 0x22C55E),
                                                PrCheckStatus::Fail | PrCheckStatus::Cancel => {
                                                    ("✕", 0xEF4444)
                                                }
                                                PrCheckStatus::Pending => ("●", 0xEAB308),
                                                PrCheckStatus::Skipping
                                                | PrCheckStatus::Unknown => ("–", p.text_muted),
                                            };
                                            let link = check.link.clone();
                                            div()
                                                .id(("pr-check-row", c_idx))
                                                .px_1()
                                                .py(px(2.))
                                                .rounded_sm()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .text_xs()
                                                .when(link.is_some(), |row| {
                                                    let url = link.clone().unwrap_or_default();
                                                    row.cursor_pointer().on_click(cx.listener(
                                                        move |_view, _, _, cx| {
                                                            cx.open_url(&url);
                                                        },
                                                    ))
                                                })
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .min_w_0()
                                                        .child(
                                                            div()
                                                                .text_color(color(icon_color))
                                                                .child(icon),
                                                        )
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .text_color(color(p.text_primary))
                                                                .child(check.name.clone()),
                                                        ),
                                                )
                                                .when_some(check.workflow.clone(), |row, wf| {
                                                    row.child(
                                                        div()
                                                            .text_color(color(p.text_muted))
                                                            .child(wf),
                                                    )
                                                })
                                        },
                                    )),
                            )
                        })
                })
                .when_some(detail.summary.review_decision.clone(), |el, decision| {
                    let (label, fg) = match decision.as_str() {
                        "APPROVED" => ("Approved", 0x22C55E),
                        "CHANGES_REQUESTED" => ("Changes Requested", 0xEF4444),
                        "REVIEW_REQUIRED" => ("Review Required", 0xEAB308),
                        other => (other, p.text_muted),
                    };
                    el.child(
                        div().flex().items_center().child(
                            div()
                                .px_2()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(color(p.bg_elevated))
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(color(fg))
                                .child(label.to_owned()),
                        ),
                    )
                })
                .child(
                    div()
                        .mt_1()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .id("pr-ask-cli-review")
                                .flex_1()
                                .px_2()
                                .py(px(4.))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .border_1()
                                .border_color(color(p.border_subtle))
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(color(p.accent_brand))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.copy_pr_review_request_for_agent(cx);
                                }))
                                .child("Ask CLI to Review"),
                        )
                        .child(
                            div()
                                .id("pr-toggle-review-composer")
                                .px_2()
                                .py(px(4.))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(if self.pr_review_composer_open {
                                    color(p.accent_brand)
                                } else {
                                    color(p.bg_elevated)
                                })
                                .border_1()
                                .border_color(color(p.border_subtle))
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(if self.pr_review_composer_open {
                                    color(p.bg_canvas)
                                } else {
                                    color(p.text_primary)
                                })
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.pr_review_composer_open = !view.pr_review_composer_open;
                                    cx.notify();
                                }))
                                .child(if self.pr_review_composer_open {
                                    "Review ▴"
                                } else {
                                    "Review ▾"
                                }),
                        )
                        .when(unresolved_count > 0, |el| {
                            el.child(
                                div()
                                    .id("pr-copy-all-unresolved")
                                    .px_2()
                                    .py(px(4.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.accent_brand))
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.bg_canvas))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        if let Some(d) = &view.selected_pr {
                                            let unresolved: Vec<PrReviewThread> = d
                                                .threads
                                                .iter()
                                                .filter(|t| !t.is_resolved)
                                                .cloned()
                                                .collect();
                                            let refs: Vec<&PrReviewThread> =
                                                unresolved.iter().collect();
                                            view.copy_pr_threads_for_agent(&refs, cx);
                                        }
                                    }))
                                    .child(format!("Copy Unresolved ({unresolved_count})")),
                            )
                        }),
                )
                .when(self.pr_review_composer_open, |el| {
                    let submit_label = if self.pr_review_submitting {
                        "Submitting..."
                    } else {
                        match self.pr_review_event {
                            PrReviewEvent::Approve => "Approve PR",
                            PrReviewEvent::RequestChanges => "Request Changes",
                            PrReviewEvent::Comment => "Post Comment",
                        }
                    };
                    let submit_bg = match self.pr_review_event {
                        PrReviewEvent::Approve => 0x22C55E,
                        PrReviewEvent::RequestChanges => 0xEF4444,
                        PrReviewEvent::Comment => p.accent_brand,
                    };
                    el.child(
                        div()
                            .mt_1()
                            .p_2()
                            .rounded_sm()
                            .bg(color(p.bg_elevated))
                            .border_1()
                            .border_color(color(p.border_subtle))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div().flex().items_center().gap_1().children(
                                    [
                                        (PrReviewEvent::Approve, "Approve", 0x22C55E),
                                        (
                                            PrReviewEvent::RequestChanges,
                                            "Request Changes",
                                            0xEF4444,
                                        ),
                                        (PrReviewEvent::Comment, "Comment", p.accent_brand),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(
                                        |(idx, (event, label, active_bg))| {
                                            let is_active = self.pr_review_event == event;
                                            div()
                                                .id(("pr-review-event", idx))
                                                .flex_1()
                                                .py(px(3.))
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_xs()
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .bg(if is_active {
                                                    color(active_bg)
                                                } else {
                                                    color(p.bg_surface)
                                                })
                                                .text_color(if is_active {
                                                    color(p.bg_canvas)
                                                } else {
                                                    color(p.text_muted)
                                                })
                                                .on_click(cx.listener(move |view, _, _, cx| {
                                                    view.pr_review_event = event;
                                                    cx.notify();
                                                }))
                                                .child(label)
                                        },
                                    ),
                                ),
                            )
                            .child(
                                div()
                                    .h(px(72.))
                                    .rounded_sm()
                                    .border_1()
                                    .border_color(color(p.border_subtle))
                                    .child(Textarea::new(&self.pr_review_input).h_full()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("pr-review-cancel")
                                            .px_2()
                                            .py(px(3.))
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(color(p.bg_surface))
                                            .text_xs()
                                            .text_color(color(p.text_muted))
                                            .on_click(cx.listener(|view, _, _, cx| {
                                                view.pr_review_composer_open = false;
                                                cx.notify();
                                            }))
                                            .child("Cancel"),
                                    )
                                    .child(
                                        div()
                                            .id("pr-review-submit")
                                            .px_2()
                                            .py(px(3.))
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(color(submit_bg))
                                            .text_xs()
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .text_color(color(p.bg_canvas))
                                            .on_click(cx.listener(|view, _, window, cx| {
                                                view.submit_pr_review(window, cx);
                                            }))
                                            .child(submit_label),
                                    ),
                            ),
                    )
                });

            let file_list = div()
                .id("pr-files-scroll")
                .flex_1()
                .overflow_y_scroll()
                .py_1()
                .children(detail.files.iter().enumerate().map(|(idx, diff)| {
                    let is_selected = self
                        .selected_pr_file
                        .as_ref()
                        .is_some_and(|sel| sel == &diff.path);
                    let path = diff.path.clone();
                    let label = diff.path.to_string_lossy().to_string();
                    let file_threads: Vec<PrReviewThread> = detail
                        .threads
                        .iter()
                        .filter(|t| t.path == diff.path && self.pr_thread_filter.matches(t))
                        .cloned()
                        .collect();
                    let is_viewed = detail.viewed_files.contains(&diff.path);
                    let viewed_path = diff.path.clone();
                    let thread_count = file_threads.len();
                    let unresolved_file_count =
                        file_threads.iter().filter(|t| !t.is_resolved).count();
                    let bubble_bg = if unresolved_file_count > 0 {
                        0xEAB308
                    } else {
                        0x22C55E
                    };
                    let bubble_label = if unresolved_file_count > 0 {
                        format!("{unresolved_file_count}")
                    } else {
                        format!("✓{thread_count}")
                    };
                    let is_expanded = self.expanded_comment_files.contains(&diff.path);
                    let bubble_path = diff.path.clone();

                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .id(("pr-file", idx))
                                .w_full()
                                .px_3()
                                .py(px(5.))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .cursor_pointer()
                                .bg(if is_selected {
                                    color(p.bg_elevated)
                                } else {
                                    color(p.bg_surface)
                                })
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.selected_pr_file = Some(path.clone());
                                    view.replying_thread_id = None;
                                    view.pr_new_comment = None;
                                    view.sync_editor_pr_spacers(cx);
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .id(("pr-file-viewed", idx))
                                                .w(px(14.))
                                                .h(px(14.))
                                                .flex_shrink_0()
                                                .rounded_sm()
                                                .border_1()
                                                .border_color(if is_viewed {
                                                    color(0x22C55E)
                                                } else {
                                                    color(p.border_subtle)
                                                })
                                                .bg(if is_viewed {
                                                    color(0x22C55E)
                                                } else {
                                                    color(p.bg_canvas)
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_xs()
                                                .text_color(color(p.bg_canvas))
                                                .cursor_pointer()
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        view.toggle_pr_file_viewed(
                                                            viewed_path.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                        cx.stop_propagation();
                                                    },
                                                ))
                                                .when(is_viewed, |el| el.child("✓")),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_xs()
                                                .text_color(if is_selected {
                                                    color(p.text_primary)
                                                } else {
                                                    color(p.text_muted)
                                                })
                                                .child(label),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .text_xs()
                                        .when(thread_count > 0, |el| {
                                            el.child(
                                                div()
                                                    .id(("pr-file-bubble", idx))
                                                    .px_1()
                                                    .rounded_sm()
                                                    .cursor_pointer()
                                                    .bg(color(bubble_bg))
                                                    .text_color(color(p.bg_canvas))
                                                    .on_click(cx.listener(move |view, _, _, cx| {
                                                        if !view
                                                            .expanded_comment_files
                                                            .remove(&bubble_path)
                                                        {
                                                            view.expanded_comment_files
                                                                .insert(bubble_path.clone());
                                                        }
                                                        cx.stop_propagation();
                                                        cx.notify();
                                                    }))
                                                    .child(bubble_label),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_color(color(0x22C55E))
                                                .child(format!("+{}", diff.additions)),
                                        )
                                        .child(
                                            div()
                                                .text_color(color(0xEF4444))
                                                .child(format!("-{}", diff.deletions)),
                                        ),
                                ),
                        )
                        .when(is_expanded && !file_threads.is_empty(), |el| {
                            el.children(file_threads.into_iter().enumerate().map(|(t_idx, t)| {
                                let t_id = t.id.clone();
                                let t_path = t.path.clone();
                                let t_line = t.line.max(1);
                                let author =
                                    t.comments.first().map_or("comment", |c| c.author.as_str());
                                let snippet = t
                                    .comments
                                    .first()
                                    .and_then(|c| c.body.lines().next())
                                    .unwrap_or("")
                                    .trim();
                                let preview = format!("L{t_line} · @{author}: {snippet}");

                                div()
                                    .id(("pr-tree-comment", idx * 1000 + t_idx))
                                    .w_full()
                                    .pl_6()
                                    .pr_3()
                                    .py(px(3.))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .bg(color(p.bg_canvas))
                                    .on_click(cx.listener(move |view, _, _window, cx| {
                                        view.selected_pr_file = Some(t_path.clone());
                                        view.pending_pr_scroll_thread = Some(t_id.clone());
                                        view.replying_thread_id = None;
                                        view.pr_new_comment = None;
                                        view.sync_editor_pr_spacers(cx);
                                        view.status_message = Some(format!(
                                            "PR comment at {}:{}",
                                            t_path.display(),
                                            t_line
                                        ));
                                        cx.notify();
                                    }))
                                    .child(
                                        div().w(px(6.)).h(px(6.)).rounded_sm().flex_shrink_0().bg(
                                            if t.is_resolved {
                                                color(0x22C55E)
                                            } else {
                                                color(0xEAB308)
                                            },
                                        ),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .text_color(color(p.text_muted))
                                            .child(preview),
                                    )
                            }))
                        })
                }));

            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(top_bar)
                .child(pr_meta)
                .child(file_list)
                .into_any_element();
        }

        let top_bar = div()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(format!("{} open", self.pr_list.len())),
            )
            .child(
                div()
                    .id("prs-refresh-btn")
                    .px_2()
                    .py(px(2.))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(color(p.bg_elevated))
                    .text_xs()
                    .text_color(color(p.text_primary))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.refresh_prs(None, window, cx);
                    }))
                    .child(if self.pr_loading {
                        "Loading..."
                    } else {
                        "Refresh"
                    }),
            );

        let list = if let Some(err) = &self.pr_error {
            div()
                .p_3()
                .text_xs()
                .text_color(color(0xEF4444))
                .child(err.clone())
                .into_any_element()
        } else if self.pr_list.is_empty() {
            div()
                .p_3()
                .text_xs()
                .text_color(color(p.text_muted))
                .child(if self.pr_loading {
                    "Fetching Pull Requests..."
                } else {
                    "No open Pull Requests found."
                })
                .into_any_element()
        } else {
            div()
                .id("pr-list-scroll")
                .flex_1()
                .overflow_y_scroll()
                .py_1()
                .children(self.pr_list.iter().enumerate().map(|(idx, pr)| {
                    let num = pr.number;
                    div()
                        .id(("pr-item", idx))
                        .w_full()
                        .px_3()
                        .py(px(6.))
                        .border_b_1()
                        .border_color(color(p.border_subtle))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.load_pr_detail(num, window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(color(p.text_primary))
                                        .child(format!("#{num} {}", pr.title)),
                                )
                                .when(pr.unresolved_threads > 0, |el| {
                                    el.child(
                                        div()
                                            .px_1()
                                            .rounded_sm()
                                            .bg(color(p.accent_brand))
                                            .text_xs()
                                            .text_color(color(p.bg_canvas))
                                            .child(format!("{}", pr.unresolved_threads)),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color(p.text_muted))
                                .child(format!(
                                    "@{} · {} → {}",
                                    pr.author, pr.head_ref, pr.base_ref
                                )),
                        )
                }))
                .into_any_element()
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(top_bar)
            .child(list)
            .into_any_element()
    }

    fn render_pr_diff_viewer(&mut self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let Some(detail) = &self.selected_pr else {
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color(p.text_muted))
                .child("Select a Pull Request from the sidebar to review its diff and threads.")
                .into_any_element();
        };

        let selected = self
            .selected_pr_file
            .as_ref()
            .and_then(|path| detail.files.iter().find(|d| &d.path == path));

        let Some(diff) = selected else {
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color(p.text_muted))
                .child("Select a changed file in the Pull Request sidebar.")
                .into_any_element();
        };

        let pr_summary_bar = div()
            .w_full()
            .px_4()
            .py(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .text_xs()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.accent_brand))
                            .child(format!("#{}", detail.summary.number)),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(detail.summary.title.clone()),
                    )
                    .when(detail.summary.is_draft, |el| {
                        el.child(
                            div()
                                .px_1()
                                .py(px(1.))
                                .rounded_sm()
                                .bg(color(p.bg_elevated))
                                .text_color(color(p.text_muted))
                                .child("Draft"),
                        )
                    })
                    .child(div().text_color(color(p.text_muted)).child(format!(
                        "@{} · {} → {}",
                        detail.summary.author, detail.summary.head_ref, detail.summary.base_ref
                    ))),
            )
            .child(
                div()
                    .id("pr-summary-toggle")
                    .px_2()
                    .py(px(2.))
                    .rounded_sm()
                    .cursor_pointer()
                    .bg(color(p.bg_elevated))
                    .text_xs()
                    .text_color(color(p.text_primary))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.pr_summary_expanded = !view.pr_summary_expanded;
                        cx.notify();
                    }))
                    .child(if self.pr_summary_expanded {
                        "Summary ▴"
                    } else {
                        "Summary ▾"
                    }),
            );

        let pr_summary_panel = self.pr_summary_expanded.then(|| {
            let body_empty = detail.body.trim().is_empty();
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("pr-summary-body-scroll")
                        .w_full()
                        .h(px(self.pr_summary_height))
                        .overflow_y_scroll()
                        .px_4()
                        .py_3()
                        .bg(color(p.bg_canvas))
                        .child(if body_empty {
                            div()
                                .text_xs()
                                .text_color(color(p.text_muted))
                                .child("No description provided.")
                                .into_any_element()
                        } else {
                            TextView::markdown(
                                SharedString::from(format!("pr-body-md-{}", detail.summary.number)),
                                detail.body.clone(),
                            )
                            .into_any_element()
                        }),
                )
                .child(
                    div()
                        .id("pr-summary-resize-handle")
                        .w_full()
                        .h(px(6.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(color(p.bg_surface))
                        .border_b_1()
                        .border_color(color(p.border_subtle))
                        .cursor_row_resize()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|view, ev: &MouseDownEvent, _, cx| {
                                view.pr_summary_resize_drag =
                                    Some((f32::from(ev.position.y), view.pr_summary_height));
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(div().w(px(36.)).h(px(2.)).rounded_full().bg(color(
                            if self.pr_summary_resize_drag.is_some() {
                                p.accent_brand
                            } else {
                                p.border_subtle
                            },
                        ))),
                )
        });

        let is_split = self.diff_mode == DiffMode::Split;
        let header = div()
            .h(px(34.))
            .w_full()
            .px_4()
            .flex()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(diff.path.to_string_lossy().to_string()),
                    )
                    .child(
                        div()
                            .text_color(color(0x22C55E))
                            .child(format!("+{}", diff.additions)),
                    )
                    .child(
                        div()
                            .text_color(color(0xEF4444))
                            .child(format!("-{}", diff.deletions)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("pr-diff-mode-inline")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if !is_split {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if !is_split {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.diff_mode = DiffMode::Inline;
                                cx.notify();
                            }))
                            .child("Inline"),
                    )
                    .child(
                        div()
                            .id("pr-diff-mode-split")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if is_split {
                                color(p.accent_brand)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_color(if is_split {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_muted)
                            })
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.diff_mode = DiffMode::Split;
                                cx.notify();
                            }))
                            .child("Split"),
                    )
                    .when(self.remote_repo.is_none(), |el| {
                        let open_path = self.repo_root.join(&diff.path);
                        el.child(
                            div()
                                .id("pr-diff-edit-file")
                                .px_2()
                                .py(px(2.))
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(color(p.bg_elevated))
                                .text_xs()
                                .text_color(color(p.text_primary))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.active_view = SidebarView::Files;
                                    if !view.editor_inline_pr_cards_enabled {
                                        view.editor_pr_threads_visible = true;
                                    }
                                    view.open_file_path(&open_path, window, cx);
                                }))
                                .child("Edit File"),
                        )
                    })
                    .child({
                        let is_viewed = detail.viewed_files.contains(&diff.path);
                        let viewed_path = diff.path.clone();
                        div()
                            .id("pr-diff-toggle-viewed")
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .cursor_pointer()
                            .border_1()
                            .border_color(if is_viewed {
                                color(0x22C55E)
                            } else {
                                color(p.border_subtle)
                            })
                            .bg(if is_viewed {
                                color(0x22C55E)
                            } else {
                                color(p.bg_elevated)
                            })
                            .text_xs()
                            .text_color(if is_viewed {
                                color(p.bg_canvas)
                            } else {
                                color(p.text_primary)
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.toggle_pr_file_viewed(viewed_path.clone(), window, cx);
                            }))
                            .child(if is_viewed { "✓ Viewed" } else { "Viewed" })
                    }),
            );

        let body = if diff.is_binary {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color(p.text_muted))
                .child("Binary file — diff preview not supported.")
                .into_any_element()
        } else {
            let file_threads: Vec<PrReviewThread> = detail
                .threads
                .iter()
                .filter(|t| t.path == diff.path && self.pr_thread_filter.matches(t))
                .cloned()
                .collect();
            let pr_number = detail.summary.number;
            let pr_node_id = detail.summary.node_id.clone();
            let diff_path = diff.path.clone();
            let hunks = diff.hunks.clone();

            let mut items: Vec<(Option<String>, gpui_kit::AnyElement)> = Vec::new();
            for (h_idx, hunk) in hunks.iter().enumerate() {
                items.extend(self.render_pr_hunk(
                    pr_number,
                    &pr_node_id,
                    &diff_path,
                    h_idx,
                    hunk,
                    &file_threads,
                    cx,
                ));
            }
            if let Some(target_tid) = self.pending_pr_scroll_thread.take()
                && let Some(idx) = items
                    .iter()
                    .position(|(tid, _)| tid.as_deref() == Some(target_tid.as_str()))
            {
                self.pr_diff_scroll.scroll_to_item(idx);
            }

            div()
                .id("pr-diff-scroll-area")
                .flex_1()
                .overflow_y_scroll()
                .track_scroll(&self.pr_diff_scroll)
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(self.settings.font_size)))
                .children(items.into_iter().map(|(_, el)| el))
                .into_any_element()
        };

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(color(p.bg_canvas))
            .child(pr_summary_bar)
            .when_some(pr_summary_panel, |el, panel| el.child(panel))
            .child(header)
            .child(body)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pr_hunk(
        &self,
        pr_number: u64,
        pr_node_id: &str,
        file_path: &Path,
        h_idx: usize,
        hunk: &DiffHunk,
        file_threads: &[PrReviewThread],
        cx: &mut Context<Self>,
    ) -> Vec<(Option<String>, gpui_kit::AnyElement)> {
        let p = self.palette;
        let mut items: Vec<(Option<String>, gpui_kit::AnyElement)> = Vec::new();
        items.push((
            None,
            div()
                .w_full()
                .px_3()
                .py(px(4.))
                .bg(color(p.bg_surface))
                .border_y_1()
                .border_color(color(p.border_subtle))
                .text_xs()
                .text_color(color(p.text_muted))
                .child(hunk.header.clone())
                .into_any_element(),
        ));

        if self.diff_mode == DiffMode::Split {
            for (r_idx, row) in build_split_rows(hunk).into_iter().enumerate() {
                let right_new_line = row.right.as_ref().and_then(|l| l.new_lineno);
                let split_row = div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(self.render_pr_split_cell(
                        file_path,
                        hunk,
                        row.left.as_ref(),
                        (h_idx * 10_000) + r_idx * 2,
                        false,
                        cx,
                    ))
                    .child(self.render_pr_split_cell(
                        file_path,
                        hunk,
                        row.right.as_ref(),
                        (h_idx * 10_000) + r_idx * 2 + 1,
                        true,
                        cx,
                    ));
                items.push((None, split_row.into_any_element()));

                if let Some(new_line) = right_new_line {
                    for thread in file_threads.iter().filter(|t| t.line == new_line) {
                        items.push((
                            Some(thread.id.clone()),
                            self.render_pr_inline_thread(pr_number, thread, cx),
                        ));
                    }

                    if let Some(draft) = &self.pr_new_comment
                        && draft.file_path == file_path
                        && draft.end_line == new_line
                    {
                        items.push((
                            None,
                            self.render_pr_new_comment_composer(
                                pr_node_id,
                                pr_number,
                                &draft.file_path,
                                draft.end_line,
                                cx,
                            ),
                        ));
                    }
                }
            }
            return items;
        }

        for (l_idx, line) in hunk.lines.iter().enumerate() {
            let target_line = line.new_lineno.or(line.old_lineno).unwrap_or(0);
            let bg = match line.kind {
                DiffLineKind::Addition => Some(rgba_color(p.diff_add_bg)),
                DiffLineKind::Deletion => Some(rgba_color(p.diff_del_bg)),
                DiffLineKind::Context => None,
            };
            let prefix = match line.kind {
                DiffLineKind::Addition => "+",
                DiffLineKind::Deletion => "-",
                DiffLineKind::Context => " ",
            };
            let path_clone = file_path.to_path_buf();
            let hunk_ctx = extract_hunk_context(hunk, target_line, target_line);

            let row = div()
                .w_full()
                .min_h(px(20.))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .when_some(bg, |el, c| el.bg(c))
                .child(
                    div()
                        .id(("pr-add-comment", h_idx * 10_000 + l_idx))
                        .w(px(16.))
                        .h(px(16.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(color(p.accent_brand))
                        .when(line.new_lineno.is_some() && target_line > 0, |el| {
                            el.on_click(cx.listener(move |view, _, window, cx| {
                                view.pr_new_comment = Some(CommentDraft {
                                    file_path: path_clone.clone(),
                                    start_line: target_line,
                                    end_line: target_line,
                                    hunk_context: hunk_ctx.clone(),
                                    editing_id: None,
                                });
                                view.pr_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                view.pr_input.update(cx, |s, cx| s.focus(window, cx));
                                cx.notify();
                            }))
                            .child("+")
                        }),
                )
                .child(
                    div()
                        .w(px(36.))
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .child(
                            line.new_lineno
                                .or(line.old_lineno)
                                .map_or_else(String::new, |n| n.to_string()),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_color(color(p.text_primary))
                        .child(format!("{prefix}{}", line.content)),
                );

            items.push((None, row.into_any_element()));

            for thread in file_threads
                .iter()
                .filter(|t| line.new_lineno == Some(t.line))
            {
                items.push((
                    Some(thread.id.clone()),
                    self.render_pr_inline_thread(pr_number, thread, cx),
                ));
            }

            if let Some(draft) = &self.pr_new_comment
                && draft.file_path == file_path
                && draft.end_line == target_line
            {
                items.push((
                    None,
                    self.render_pr_new_comment_composer(
                        pr_node_id,
                        pr_number,
                        &draft.file_path,
                        draft.end_line,
                        cx,
                    ),
                ));
            }
        }

        items
    }

    fn render_pr_split_cell(
        &self,
        file_path: &Path,
        hunk: &DiffHunk,
        line: Option<&DiffLine>,
        elem_id: usize,
        allow_comment: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let Some(line) = line else {
            return div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .min_h(px(22.))
                .bg(color(p.bg_surface))
                .border_r_1()
                .border_color(color(p.border_subtle))
                .into_any_element();
        };

        let target_line = line.new_lineno.or(line.old_lineno).unwrap_or(0);
        let num_str = format!("{target_line:>4}");
        let (bg, prefix, prefix_fg) = match line.kind {
            DiffLineKind::Addition => (rgba_color(p.diff_add_bg), "+", color(p.diff_add_fg)),
            DiffLineKind::Deletion => (rgba_color(p.diff_del_bg), "-", color(p.diff_del_fg)),
            DiffLineKind::Context => (color(p.bg_canvas), " ", color(p.text_muted)),
        };

        let path_clone = file_path.to_path_buf();
        let hunk_ctx = extract_hunk_context(hunk, target_line, target_line);

        div()
            .flex_1()
            .min_w_0()
            .min_h(px(22.))
            .flex()
            .items_center()
            .bg(bg)
            .border_r_1()
            .border_color(color(p.border_subtle))
            .overflow_hidden()
            .child(
                div()
                    .id(("pr-split-add-comment", elem_id))
                    .w(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(color(p.accent_brand))
                    .when(
                        allow_comment && line.new_lineno.is_some() && target_line > 0,
                        |el| {
                            el.on_click(cx.listener(move |view, _, window, cx| {
                                view.pr_new_comment = Some(CommentDraft {
                                    file_path: path_clone.clone(),
                                    start_line: target_line,
                                    end_line: target_line,
                                    hunk_context: hunk_ctx.clone(),
                                    editing_id: None,
                                });
                                view.pr_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                view.pr_input.update(cx, |s, cx| s.focus(window, cx));
                                cx.notify();
                            }))
                            .child("+")
                        },
                    ),
            )
            .child(
                div()
                    .w(px(36.))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(num_str),
            )
            .child(
                div()
                    .w(px(16.))
                    .text_xs()
                    .text_color(prefix_fg)
                    .child(prefix),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .pr_3()
                    .text_color(color(p.text_primary))
                    .child(line.content.clone()),
            )
            .into_any_element()
    }

    fn render_pr_new_comment_composer(
        &self,
        pr_node_id: &str,
        pr_number: u64,
        draft_path: &Path,
        draft_line: u32,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let node_id = pr_node_id.to_owned();
        let draft_path = draft_path.to_path_buf();
        div()
            .mx_4()
            .my_2()
            .p_3()
            .rounded_md()
            .bg(color(p.bg_surface))
            .border_1()
            .border_color(color(p.accent_brand))
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(format!("New PR review comment on line {draft_line}")),
            )
            .child(Textarea::new(&self.pr_input))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("pr-new-submit")
                            .px_3()
                            .py(px(4.))
                            .rounded_sm()
                            .cursor_pointer()
                            .bg(color(p.accent_brand))
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.bg_canvas))
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.submit_new_pr_thread(
                                    node_id.clone(),
                                    pr_number,
                                    draft_path.clone(),
                                    draft_line,
                                    window,
                                    cx,
                                );
                            }))
                            .child("Post Comment"),
                    )
                    .child(
                        div()
                            .id("pr-new-cancel")
                            .px_2()
                            .py(px(4.))
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.pr_new_comment = None;
                                cx.notify();
                            }))
                            .child("Cancel"),
                    ),
            )
            .into_any_element()
    }

    fn render_pr_inline_thread(
        &self,
        pr_number: u64,
        thread: &PrReviewThread,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        self.render_pr_thread_card(pr_number, thread, "panel", true, cx)
    }

    fn render_pr_thread_card(
        &self,
        pr_number: u64,
        thread: &PrReviewThread,
        id_prefix: &str,
        jump_on_click: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let p = self.palette;
        let is_replying = self
            .replying_thread_id
            .as_ref()
            .is_some_and(|id| id == &thread.id);
        let thread_id_reply = thread.id.clone();
        let thread_id_resolve = thread.id.clone();
        let next_resolved = !thread.is_resolved;
        let thread_copy = thread.clone();

        let jump_path = thread.path.clone();
        let jump_line = thread.line.max(1);
        let is_remote = self.remote_repo.is_some();

        div()
            .id(SharedString::from(format!(
                "{id_prefix}-pr-thread-card-{}",
                thread.id
            )))
            .when(jump_on_click, |el| el.mx_4().my_2())
            .p_3()
            .rounded_md()
            .bg(color(p.bg_surface))
            .border_1()
            .border_color(color(p.border_subtle))
            .border_l_4()
            .border_color(if thread.is_resolved {
                color(0x22C55E)
            } else {
                color(0xEAB308)
            })
            .font_family(SharedString::from(self.settings.font_family.clone()))
            .text_size(px(f32::from(
                self.settings.font_size.saturating_sub(1).max(10),
            )))
            .when(jump_on_click && !is_remote, |el| {
                el.cursor_pointer()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if !view.editor_inline_pr_cards_enabled {
                            view.editor_pr_threads_visible = true;
                        }
                        view.open_file_at_line(&jump_path, jump_line, 1, window, cx);
                        cx.notify();
                    }))
            })
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .flex()
            .flex_col()
            .gap_2()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .text_xs()
                    .child(
                        div()
                            .text_color(if thread.is_resolved {
                                color(0x22C55E)
                            } else {
                                color(0xEAB308)
                            })
                            .child(if thread.is_resolved {
                                "Resolved"
                            } else {
                                "Unresolved"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .when(!thread.is_resolved, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "{id_prefix}-pr-thread-reply-{}",
                                            thread.id
                                        )))
                                        .px_2()
                                        .py(px(2.))
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .bg(color(p.bg_elevated))
                                        .text_color(color(p.text_primary))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.replying_thread_id = Some(thread_id_reply.clone());
                                            view.pr_input
                                                .update(cx, |s, cx| s.set_value("", window, cx));
                                            view.pr_input.update(cx, |s, cx| s.focus(window, cx));
                                            view.sync_editor_pr_spacers(cx);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }))
                                        .child("Reply"),
                                )
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "{id_prefix}-pr-thread-resolve-{}",
                                        thread.id
                                    )))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.bg_elevated))
                                    .text_color(color(p.text_muted))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.toggle_pr_thread_resolved(
                                            thread_id_resolve.clone(),
                                            next_resolved,
                                            pr_number,
                                            window,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }))
                                    .child(if thread.is_resolved {
                                        "Unresolve"
                                    } else {
                                        "Resolve"
                                    }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!(
                                        "{id_prefix}-pr-thread-copy-{}",
                                        thread.id
                                    )))
                                    .px_2()
                                    .py(px(2.))
                                    .rounded_sm()
                                    .cursor_pointer()
                                    .bg(color(p.accent_brand))
                                    .text_color(color(p.bg_canvas))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.copy_pr_threads_for_agent(&[&thread_copy], cx);
                                        cx.stop_propagation();
                                    }))
                                    .child("Copy for Agent"),
                            ),
                    ),
            )
            .children(thread.comments.iter().map(|c| {
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_1()
                    .border_t_1()
                    .border_color(color(p.border_subtle))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.text_primary))
                                    .child(format!("@{}", c.author)),
                            )
                            .when(c.author_is_bot, |el| {
                                el.child(
                                    div()
                                        .px(px(4.))
                                        .py(px(1.))
                                        .rounded_sm()
                                        .bg(color(p.bg_elevated))
                                        .border_1()
                                        .border_color(color(p.border_subtle))
                                        .text_xs()
                                        .text_color(color(p.accent_brand))
                                        .child("BOT"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(
                                TextView::markdown(
                                    SharedString::from(format!("{id_prefix}-pr-md-{}", c.id)),
                                    c.body.clone(),
                                )
                                .selectable(true),
                            ),
                    )
            }))
            .when(is_replying, |el| {
                let tid = thread.id.clone();
                el.child(
                    div()
                        .pt_2()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(Textarea::new(&self.pr_input))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "{id_prefix}-pr-reply-send-{}",
                                            thread.id
                                        )))
                                        .px_3()
                                        .py(px(4.))
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .bg(color(p.accent_brand))
                                        .text_xs()
                                        .text_color(color(p.bg_canvas))
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.submit_pr_reply(
                                                tid.clone(),
                                                pr_number,
                                                window,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }))
                                        .child("Send Reply"),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "{id_prefix}-pr-reply-cancel-{}",
                                            thread.id
                                        )))
                                        .px_2()
                                        .py(px(4.))
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(color(p.text_muted))
                                        .on_click(cx.listener(|view, _, _, cx| {
                                            view.replying_thread_id = None;
                                            view.sync_editor_pr_spacers(cx);
                                            cx.stop_propagation();
                                            cx.notify();
                                        }))
                                        .child("Cancel"),
                                ),
                        ),
                )
            })
            .into_any_element()
    }
}

impl WorkspaceView {
    fn render_editor_inline_pr_overlay(
        &self,
        pr_number: u64,
        threads: &[PrReviewThread],
        cx: &mut Context<Self>,
    ) -> Vec<gpui_kit::AnyElement> {
        let (left_offset, card_width, positioned_lines) = {
            let editor = self.editor_state.read(cx);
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
                if self.pr_thread_filter.matches(thread) {
                    let zero_based = thread.line.max(1).saturating_sub(1) as usize;
                    by_line.entry(zero_based).or_default().push(thread);
                }
            }

            let mut items = Vec::new();
            for (line, line_threads) in by_line {
                let Some(row_bounds) = editor.row_bounds(line) else {
                    continue;
                };
                let Some(&spacer_rows) = self.last_inline_spacer_map.get(&line) else {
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

    fn render_editor_pr_threads_panel(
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
                    .child(format!("PR #{pr_number} THREADS ({})", threads.len())),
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
                                view.active_view = SidebarView::PullRequests;
                                cx.notify();
                            }))
                            .child("PR Diff"),
                    )
                    .child(
                        div()
                            .id("editor-pr-panel-close")
                            .px_1()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.editor_pr_threads_visible = false;
                                cx.notify();
                            }))
                            .child("×"),
                    ),
            );

        let filtered_threads: Vec<&PrReviewThread> = threads
            .iter()
            .filter(|t| self.pr_thread_filter.matches(t))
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
                                                view.editor_state.update(cx, |state, cx| {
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

fn clamp_zoomed_font_size(base: u16, offset: i16) -> u16 {
    let base_i = i16::try_from(base).unwrap_or(13);
    (base_i + offset).clamp(9, 28) as u16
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

    #[test]
    fn zoom_font_size_clamps_within_bounds() {
        assert_eq!(super::clamp_zoomed_font_size(13, 0), 13);
        assert_eq!(super::clamp_zoomed_font_size(13, 3), 16);
        assert_eq!(super::clamp_zoomed_font_size(13, -10), 9);
        assert_eq!(super::clamp_zoomed_font_size(13, 50), 28);
    }
}
