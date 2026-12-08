//! Main Quark IDE workspace window, right-side 3-view sidebar, and Tree-sitter editor.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Editor, EditorState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext, ClipboardItem, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use quark_core::{
    FileNode, FileTree, HandoffContext, ReviewComment, ReviewStore, Settings, SettingsEvent,
    SettingsWatcher, SidebarPosition, WorkspaceEvent, WorkspaceState, WorkspaceWatcher,
    default_data_dir, format_comments_for_agent, workspace_state_dir,
};
use quark_git::{
    DiffHunk, DiffLine, DiffLineKind, DiffTarget, FileDiff, FileGitStatus, RepoSnapshot,
    compute_diff, detect_base_branch, inspect_repo,
};

use crate::diff_view::{DiffMode, build_split_rows, extract_hunk_context};
use crate::language::{FileContent, detect_language, read_file_for_editor};
use crate::theme::{QuarkPalette, color, rgba_color, sync_gpui_theme};
use crate::{
    CloseActiveTab, LaunchConfig, OpenSettings, SaveActiveFile, SidebarView, ToggleSidebar,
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

/// Root GPUI view for a single Quark IDE repository window.
pub struct WorkspaceView {
    repo_root: PathBuf,
    repo_name: String,
    settings_path: PathBuf,
    settings: Settings,
    palette: QuarkPalette,
    state_dir: Option<PathBuf>,
    sidebar_visible: bool,
    active_view: SidebarView,
    modified_only: bool,
    repo_snapshot: Option<RepoSnapshot>,
    file_tree: FileTree,
    collapsed_dirs: HashSet<PathBuf>,
    diff_target: DiffTarget,
    base_branch: Option<String>,
    diff_mode: DiffMode,
    file_diffs: Vec<FileDiff>,
    selected_diff_path: Option<PathBuf>,
    review_store: ReviewStore,
    composing_comment: Option<CommentDraft>,
    comment_input: Entity<TextareaState>,
    tabs: Vec<OpenTab>,
    active_tab: Option<usize>,
    editor_state: Entity<EditorState>,
    status_message: Option<String>,
    _workspace_watcher: Option<WorkspaceWatcher>,
    _settings_watcher: Option<SettingsWatcher>,
}

impl WorkspaceView {
    /// Initializes the workspace state, file tree, watchers, and Tree-sitter editor.
    pub fn new(config: LaunchConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let repo_root = fs::canonicalize(&config.repo_root).unwrap_or(config.repo_root);
        let repo_name = repo_root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("quark")
            .to_owned();

        let settings_path = Settings::default_path()
            .unwrap_or_else(|| PathBuf::from(".config/quark/settings.json"));
        let settings = Settings::load_from_path(&settings_path).unwrap_or_default();
        let palette = QuarkPalette::from_settings(&settings);
        sync_gpui_theme(&settings, Some(window), cx);

        let state_dir = default_data_dir().map(|dir| workspace_state_dir(&dir, &repo_root));
        let persisted = state_dir
            .as_deref()
            .and_then(|dir| WorkspaceState::load(dir).ok())
            .unwrap_or_default();

        let repo_snapshot = inspect_repo(&repo_root).ok().flatten();
        let empty_statuses = BTreeMap::new();
        let statuses = repo_snapshot
            .as_ref()
            .map_or(&empty_statuses, |s| &s.statuses);
        let file_tree = FileTree::scan(&repo_root, statuses).unwrap_or_else(|_| FileTree {
            root: repo_root.clone(),
            nodes: Vec::new(),
        });

        let workspace_watcher = WorkspaceWatcher::new(&repo_root, 75).ok();
        let settings_watcher = SettingsWatcher::new(&settings_path).ok();

        let diff_target = DiffTarget::WorkingTree;
        let base_branch = detect_base_branch(&repo_root);
        let file_diffs = compute_diff(&repo_root, &diff_target).unwrap_or_default();
        let selected_diff_path = file_diffs.first().map(|d| d.path.clone());
        let review_store = state_dir
            .as_deref()
            .and_then(|dir| ReviewStore::load(dir).ok())
            .unwrap_or_default();

        let editor_state = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(settings.editor.word_wrap)
        });
        let comment_input = cx.new(|cx| {
            TextareaState::new(window, cx).placeholder("Write review feedback for your AI agent...")
        });

        let mut view = Self {
            repo_root,
            repo_name,
            settings_path,
            settings,
            palette,
            state_dir,
            sidebar_visible: persisted.sidebar_visible,
            active_view: config.initial_view,
            modified_only: persisted.modified_only_filter,
            repo_snapshot,
            file_tree,
            collapsed_dirs: HashSet::new(),
            diff_target,
            base_branch,
            diff_mode: DiffMode::Inline,
            file_diffs,
            selected_diff_path,
            review_store,
            composing_comment: None,
            comment_input,
            tabs: Vec::new(),
            active_tab: None,
            editor_state,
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
        view
    }

    fn spawn_watcher_loop(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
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
            self.settings = new_settings;
            self.palette = QuarkPalette::from_settings(&self.settings);
            sync_gpui_theme(&self.settings, Some(window), cx);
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

        self.tabs.push(OpenTab {
            abs_path: abs_path.to_path_buf(),
            title,
            dirty: false,
            notice: None,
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
                let lang = detect_language(&path).map(|l| l.id);
                self.editor_state.update(cx, |editor, cx| {
                    if let Some(lang_id) = lang {
                        editor.set_highlighter(lang_id, cx);
                    }
                    editor.set_value(text, window, cx);
                });
            }
            FileContent::Binary => {
                self.tabs[idx].notice = Some("Binary file — preview not supported.".to_owned());
            }
            FileContent::TooLarge { size_bytes } => {
                self.tabs[idx].notice = Some(format!(
                    "File too large ({:.1} MiB) — limit is 5.0 MiB.",
                    size_bytes as f64 / (1024.0 * 1024.0)
                ));
            }
            FileContent::ReadError(err) => {
                self.tabs[idx].notice = Some(format!("Unable to read file: {err}"));
            }
        }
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
        } else {
            let next = idx.min(self.tabs.len() - 1);
            self.select_tab(next, window, cx);
        }
        self.persist_state();
        cx.notify();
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

    fn on_close_active_tab(
        &mut self,
        _: &CloseActiveTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(idx) = self.active_tab {
            self.close_tab(idx, window, cx);
        }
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
                    .child(
                        div()
                            .px_2()
                            .py(px(2.))
                            .rounded_sm()
                            .bg(color(p.bg_elevated))
                            .border_1()
                            .border_color(color(p.border_subtle))
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(format!("{branch} · {modified_count} changed")),
                    ),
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
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child("Quark IDE v0.3.0"),
                    ),
            )
    }

    fn render_editor_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let active_notice = self
            .active_tab
            .and_then(|idx| self.tabs.get(idx))
            .and_then(|t| t.notice.clone());

        let tab_bar = div()
            .h(px(32.))
            .w_full()
            .flex()
            .items_center()
            .bg(color(p.bg_surface))
            .border_b_1()
            .border_color(color(p.border_subtle))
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
            }));

        let body = if self.active_tab.is_none() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(color(p.text_muted))
                .child("Select a file from the sidebar · Cmd+B Sidebar · Cmd+, Settings")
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
        } else {
            div()
                .flex_1()
                .size_full()
                .font_family(SharedString::from(self.settings.font_family.clone()))
                .text_size(px(f32::from(self.settings.font_size)))
                .child(
                    Editor::new(&self.editor_state)
                        .size_full()
                        .appearance(false),
                )
                .into_any_element()
        };

        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_canvas))
            .child(tab_bar)
            .child(body)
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
                            !node
                                .path
                                .ancestors()
                                .skip(1)
                                .any(|anc| self.collapsed_dirs.contains(anc))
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
                        let is_collapsed = node.is_dir && self.collapsed_dirs.contains(&node.path);
                        let icon_name = file_node_icon(&node, is_collapsed);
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
                                    if !view.collapsed_dirs.remove(&rel_path) {
                                        view.collapsed_dirs.insert(rel_path.clone());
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
                                    .child(
                                        Icon::new(icon_name)
                                            .size(px(14.))
                                            .text_color(color(p.text_muted)),
                                    )
                                    .child(div().truncate().child(label)),
                            )
                            .when_some(badge, |el, (text, fg)| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(color(fg))
                                        .child(text),
                                )
                            })
                    }))
                    .into_any_element()
            }
            SidebarView::Changes => self.render_changes_sidebar(cx),
            SidebarView::PullRequests => div()
                .p_4()
                .text_xs()
                .text_color(color(p.text_muted))
                .child("GitHub Pull Requests & inline threads arrive in Milestone 4 (v0.5.0).")
                .into_any_element(),
        };

        div()
            .w(px(260.))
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
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if view.active_view == view_kind && view.sidebar_visible {
                                view.sidebar_visible = false;
                            } else {
                                view.active_view = view_kind;
                                view.sidebar_visible = true;
                            }
                            view.persist_state();
                            cx.notify();
                        }))
                        .child(Icon::new(icon_name).size(px(18.)))
                }),
            ))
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
            )
    }

    fn render_status_bar(&self) -> impl IntoElement {
        let p = self.palette;
        let branch = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref())
            .unwrap_or("no-git");
        let active_lang = self
            .active_tab
            .and_then(|idx| self.tabs.get(idx))
            .and_then(|t| detect_language(&t.abs_path))
            .map_or("Plain Text", |l| l.display_name);
        let status_note = self.status_message.as_deref().unwrap_or("");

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
            .child(format!("{branch}   {status_note}"))
            .child(format!("{active_lang} · UTF-8"))
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut body = div().flex_1().w_full().flex().flex_row().overflow_hidden();

        let center = if self.active_view == SidebarView::Changes {
            self.render_diff_viewer(cx).into_any_element()
        } else {
            self.render_editor_area(cx).into_any_element()
        };

        match self.settings.sidebar_position {
            SidebarPosition::Right => {
                body = body.child(center);
                if self.sidebar_visible {
                    body = body.child(self.render_sidebar(cx));
                }
                body = body.child(self.render_activity_rail(cx));
            }
            SidebarPosition::Left => {
                body = body.child(self.render_activity_rail(cx));
                if self.sidebar_visible {
                    body = body.child(self.render_sidebar(cx));
                }
                body = body.child(center);
            }
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(self.palette.bg_canvas))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_open_settings))
            .on_action(cx.listener(Self::on_save_active_file))
            .on_action(cx.listener(Self::on_close_active_tab))
            .child(self.render_titlebar(cx))
            .child(body)
            .child(self.render_status_bar())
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
            });

        let diff_list = div()
            .id("changes-file-list")
            .flex_1()
            .overflow_y_scroll()
            .py_1()
            .children(self.file_diffs.iter().enumerate().map(|(idx, diff)| {
                let is_selected = self
                    .selected_diff_path
                    .as_ref()
                    .is_some_and(|sel| sel == &diff.path);
                let path = diff.path.clone();
                let comment_count = self.review_store.count_for_file(&diff.path);
                let badge_fg = status_color(p, diff.status);

                div()
                    .id(("diff-file", idx))
                    .h(px(26.))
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
                            .flex()
                            .items_center()
                            .gap_2()
                            .overflow_hidden()
                            .child(
                                div()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(badge_fg))
                                    .child(diff.status.badge()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_color(color(p.text_primary))
                                    .child(diff.path.display().to_string()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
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
                            ),
                    )
            }));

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

        div()
            .flex_1()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(target_bar)
            .child(diff_list)
            .child(summary_panel)
            .into_any_element()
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
                .h_full()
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
                .text_size(px(f32::from(self.settings.font_size)))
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

        div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .h_full()
            .flex()
            .flex_col()
            .bg(color(p.bg_canvas))
            .child(header)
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
    ) -> impl IntoElement {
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

        div()
            .w_full()
            .min_h(px(22.))
            .flex()
            .items_center()
            .bg(bg)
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
    ) -> impl IntoElement {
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
                            .items_center()
                            .gap_2()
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

fn file_node_icon(node: &FileNode, is_collapsed: bool) -> IconName {
    if node.is_dir {
        return if is_collapsed {
            IconName::Folder
        } else {
            IconName::FolderOpen
        };
    }

    let name = node.name.as_str();
    if name.starts_with("Dockerfile") || name.starts_with("docker-compose") {
        return IconName::Container;
    }
    if name == "Cargo.lock" || name.ends_with(".lock") {
        return IconName::Lock;
    }
    if matches!(name, ".gitignore" | ".gitattributes" | ".gitmodules") {
        return IconName::GitBranch;
    }
    if name == "Makefile" {
        return IconName::FileTerminal;
    }
    if name == "LICENSE" {
        return IconName::FileText;
    }

    let ext = node
        .path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);

    match ext.as_deref() {
        Some("rs" | "go" | "ts" | "tsx" | "js" | "jsx" | "py" | "php") => IconName::FileCode,
        Some("json" | "jsonc" | "toml" | "yaml" | "yml") => IconName::FileBraces,
        Some("md" | "markdown") => IconName::BookOpen,
        Some("sql") => IconName::Database,
        Some("sh" | "bash" | "zsh") => IconName::FileTerminal,
        Some("svg" | "png" | "jpg" | "jpeg" | "gif" | "webp" | "icns") => IconName::FileImage,
        Some("txt" | "log") => IconName::FileText,
        _ => IconName::File,
    }
}
