//! Main Quark workspace window, right-side 3-view sidebar, and Tree-sitter editor.

mod actions;
mod changes;
mod editor;
mod editor_git_gutter;
mod editor_pr_overlay;
mod file_ops;
mod lsp;
mod overlays;
mod pull_requests;
mod shell;
mod terminal;

use changes::{ChangesState, status_color};
use editor::{EditorWorkspaceState, format_byte_size};
use file_ops::FileOpsState;
use lsp::LspWorkspaceState;
use overlays::OverlayState;
use pull_requests::{PrThreadFilter, PullRequestState};
use shell::ShellState;
use terminal::TerminalDrawerState;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{EditorState, InputEvent, InputState, TabSize, TextareaState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext, Context, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, Styled, Window, div, px,
};
use quark_core::{
    FileTree, ReviewStore, SearchOptions, SearchResults, Settings, SidebarPosition, WorkspaceEvent,
    WorkspaceState, WorkspaceWatcher, fuzzy_find_files, remote_gitlab_state_dir,
    workspace_state_dir,
};
use quark_forge::{ForgeKind, GitlabProjectSlug, detect_forge_from_remote_url};
use quark_git::{
    DiffTarget, RepoSnapshot, compute_diff, detect_base_branch, detect_remote_url, inspect_repo,
};
use quark_github::{PrReviewEvent, RepoSlug};
use quark_terminal::TerminalSession;

use crate::chrome::SHELL_GUTTER;
use crate::diff_view::DiffMode;
use crate::theme::{QuarkPalette, color, sync_gpui_theme};
use crate::{LaunchConfig, SidebarView};

/// Root GPUI view for a single Quark repository window.
pub struct WorkspaceView {
    repo_root: PathBuf,
    repo_name: String,
    remote_repo: Option<RepoSlug>,
    remote_gitlab: Option<GitlabProjectSlug>,
    detected_forge: Option<ForgeKind>,
    gh_runner: crate::SharedGhRunner,
    glab_runner: crate::SharedGlabRunner,
    settings: Settings,
    palette: QuarkPalette,
    state_dir: Option<PathBuf>,
    repo_snapshot: Option<RepoSnapshot>,
    file_tree: FileTree,
    shell: ShellState,
    editor: EditorWorkspaceState,
    changes: ChangesState,
    pull_requests: PullRequestState,
    overlays: OverlayState,
    file_ops: FileOpsState,
    terminal: TerminalDrawerState,
    lsp: LspWorkspaceState,
    _workspace_watcher: Option<WorkspaceWatcher>,
}

impl WorkspaceView {
    /// Initializes the workspace state, file tree, watchers, and Tree-sitter editor.
    pub fn new(config: LaunchConfig, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let remote_repo = config.remote_repo.clone();
        let remote_gitlab = config.remote_gitlab.clone();
        let is_remote = remote_repo.is_some() || remote_gitlab.is_some();
        let repo_root = if is_remote {
            config.repo_root
        } else {
            fs::canonicalize(&config.repo_root).unwrap_or(config.repo_root)
        };
        let repo_name = if let Some(slug) = &remote_repo {
            format!("{}/{}", slug.owner, slug.name)
        } else if let Some(slug) = &remote_gitlab {
            slug.display_name()
        } else {
            repo_root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("quark")
                .to_owned()
        };

        let gh_runner = crate::resolve_gh_runner(cx);
        let glab_runner = crate::resolve_glab_runner(cx);
        let lsp_launcher = crate::resolve_lsp_launcher(cx);
        let settings = crate::current_settings(cx);
        let detected_forge = if remote_repo.is_some() {
            Some(ForgeKind::GitHub)
        } else if remote_gitlab.is_some() {
            Some(ForgeKind::GitLab)
        } else {
            detect_remote_url(&repo_root)
                .ok()
                .flatten()
                .and_then(|url| detect_forge_from_remote_url(&url, &settings.gitlab_hosts))
        };
        let palette = QuarkPalette::from_settings(&settings);
        sync_gpui_theme(&settings, Some(window), cx);

        let state_dir = if is_remote {
            None
        } else {
            crate::resolve_data_dir(cx).map(|dir| workspace_state_dir(&dir, &repo_root))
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
        let create_input = cx
            .new(|cx| InputState::new(window, cx).placeholder("e.g. helper.rs or utils/helper.rs"));
        let rename_input = cx.new(|cx| InputState::new(window, cx));
        let workspace_focus = cx.focus_handle();
        let delete_confirm_focus = cx.focus_handle();
        let terminal_focus = cx.focus_handle();

        let inline_pr_comments = settings.editor.inline_pr_comments;
        let lsp = LspWorkspaceState::new(&repo_root, is_remote, lsp_launcher);
        let mut view = Self {
            repo_root,
            repo_name,
            remote_repo,
            remote_gitlab,
            detected_forge,
            gh_runner,
            glab_runner,
            settings,
            palette,
            state_dir,
            repo_snapshot,
            file_tree,
            shell: ShellState {
                focus: workspace_focus,
                sidebar_visible: persisted.sidebar_visible,
                active_view: config.initial_view,
                modified_only: persisted.modified_only_filter,
                expanded_dirs: HashSet::new(),
                sidebar_width: 280.0,
                sidebar_resize_drag: None,
                status_message: None,
            },
            editor: EditorWorkspaceState {
                tabs: Vec::new(),
                active_tab: None,
                editor_state,
                markdown_preview_state: cx
                    .new(|cx| gpui_kit::component::text::TextViewState::markdown("", cx)),
                markdown_preview_scroll: gpui_kit::ScrollHandle::new(),
                pending_markdown_anchor: None,
                zoom_offset: 0,
                pr_threads_visible: false,
                inline_pr_cards_enabled: inline_pr_comments,
                last_inline_spacer_map: BTreeMap::new(),
            },
            changes: ChangesState {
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
                expanded_comment_files: HashSet::new(),
                commit_message_input,
                committing: false,
            },
            pull_requests: PullRequestState {
                list: Vec::new(),
                loading: false,
                list_loading: false,
                detail_loading: false,
                error: None,
                loaded_once: false,
                selected: None,
                selected_file: None,
                replying_thread_id: None,
                new_comment: None,
                input: pr_input,
                thread_filter: PrThreadFilter::All,
                summary_expanded: true,
                summary_height: 220.0,
                summary_resize_drag: None,
                checks_expanded: false,
                checks_loading: false,
                review_composer_open: false,
                review_event: PrReviewEvent::Approve,
                review_input: pr_review_input,
                review_submitting: false,
                diff_scroll: gpui_kit::ScrollHandle::new(),
                pending_scroll_thread: None,
            },
            overlays: OverlayState {
                active: None,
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
            },
            file_ops: FileOpsState {
                context_menu: None,
                selected_entry: None,
                clipboard: None,
                create_draft: None,
                create_input,
                rename_draft: None,
                rename_input,
                delete_draft: None,
                delete_confirm_focus,
            },
            terminal: TerminalDrawerState {
                visible: false,
                session: None,
                error: None,
                focus: terminal_focus,
                cursor_visible: true,
                cursor_last_toggle: Instant::now(),
            },
            lsp,
            _workspace_watcher: workspace_watcher,
        };

        view.attach_lsp_providers(cx);
        view.wire_input_subscriptions(window, cx);
        view.restore_persisted_tabs(persisted.open_files, persisted.active_file, window, cx);
        view.shell.focus.focus(window, cx);
        view.spawn_watcher_loop(window, cx);
        view.trigger_initial_pr_refresh(config.initial_view, config.pr_number, window, cx);
        view
    }

    fn wire_input_subscriptions(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.on_window_should_close(cx, |window, cx| {
            crate::schedule_welcome_if_no_windows(window.window_handle(), cx);
            true
        });
        cx.observe_window_bounds(window, |_, window, cx| {
            crate::save_window_geometry(quark_core::WindowKind::Workspace, window, cx);
        })
        .detach();
        let settings_entity = crate::app_settings_entity(cx);
        cx.observe_in(&settings_entity, window, |view, entity, window, cx| {
            let next = entity.read(cx).clone();
            view.apply_settings(next, window, cx);
        })
        .detach();
        cx.observe(&self.editor.editor_state, |_view, _editor, cx| {
            cx.notify();
        })
        .detach();
        cx.observe(&self.editor.markdown_preview_state, |view, _state, cx| {
            if view.editor.pending_markdown_anchor.is_some() {
                view.try_apply_pending_markdown_anchor(cx);
            }
        })
        .detach();
        cx.subscribe_in(
            &self.editor.editor_state,
            window,
            |view, _state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    view.lsp_schedule_did_change(cx);
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &self.overlays.fuzzy_input,
            window,
            |view, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    view.overlays.fuzzy_results =
                        fuzzy_find_files(&view.file_tree.nodes, &query, 40);
                    view.overlays.fuzzy_selected = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(hit) = view
                        .overlays
                        .fuzzy_results
                        .get(view.overlays.fuzzy_selected)
                        .cloned()
                    {
                        view.overlays.active = None;
                        view.shell.active_view = SidebarView::Files;
                        let abs = view.repo_root.join(&hit.rel_path);
                        view.open_file_path(&abs, window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(
            &self.overlays.switcher_filter_input,
            window,
            |view, _state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    view.overlays.switcher_selected = 0;
                    view.overlays.switcher_error = None;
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
            &self.overlays.search_input,
            window,
            |view, state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    view.run_project_search(&query);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    if let Some(hit) = view
                        .overlays
                        .search_results
                        .matches
                        .get(view.overlays.search_selected)
                        .cloned()
                    {
                        view.overlays.active = None;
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
            &self.changes.diff_find_input,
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

        cx.subscribe_in(
            &self.file_ops.create_input,
            window,
            |view, _state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if let Some(draft) = &mut view.file_ops.create_draft
                        && draft.error.take().is_some()
                    {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    view.confirm_create_entry(window, cx);
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(
            &self.file_ops.rename_input,
            window,
            |view, _state, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    if let Some(draft) = &mut view.file_ops.rename_draft
                        && draft.error.take().is_some()
                    {
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    view.confirm_rename_entry(window, cx);
                }
                _ => {}
            },
        )
        .detach();
    }

    fn restore_persisted_tabs(
        &mut self,
        open_files: Vec<PathBuf>,
        active_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for rel in open_files {
            if let Some(safe_abs) = quark_core::resolve_safe_repo_path(&self.repo_root, &rel)
                && safe_abs.is_file()
            {
                self.open_file_path(&safe_abs, window, cx);
            }
        }
        if let Some(active_rel) = active_file
            && let Some(active_abs) =
                quark_core::resolve_safe_repo_path(&self.repo_root, &active_rel)
            && let Some(idx) = self
                .editor
                .tabs
                .iter()
                .position(|t| t.abs_path == active_abs)
        {
            self.select_tab(idx, window, cx);
        }
    }

    pub(super) fn is_remote(&self) -> bool {
        self.remote_repo.is_some() || self.remote_gitlab.is_some()
    }

    pub(super) fn active_forge(&self) -> ForgeKind {
        self.detected_forge.unwrap_or(ForgeKind::GitHub)
    }

    pub(super) fn viewed_state_dir(&self, cx: &gpui_kit::App) -> Option<PathBuf> {
        if let Some(dir) = &self.state_dir {
            return Some(dir.clone());
        }
        let slug = self.remote_gitlab.as_ref()?;
        crate::resolve_data_dir(cx)
            .map(|dir| remote_gitlab_state_dir(&dir, &slug.host, &slug.project_path))
    }

    fn trigger_initial_pr_refresh(
        &mut self,
        initial_view: SidebarView,
        pr_number: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if initial_view == SidebarView::PullRequests {
            self.refresh_prs(pr_number, window, cx);
        } else if !self.is_remote()
            && self
                .repo_snapshot
                .as_ref()
                .and_then(|s| s.branch.as_deref())
                .is_some_and(|b| b != "main" && b != "master")
        {
            self.refresh_prs(None, window, cx);
        }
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
            .terminal
            .session
            .as_ref()
            .is_some_and(TerminalSession::take_dirty)
        {
            cx.notify();
        }
        if self.terminal.visible
            && self.terminal.cursor_last_toggle.elapsed() >= Duration::from_millis(530)
        {
            self.terminal.cursor_visible = !self.terminal.cursor_visible;
            self.terminal.cursor_last_toggle = Instant::now();
            cx.notify();
        }
        self.poll_lsp(cx);

        let mut changed_paths = Vec::new();
        if let Some(watcher) = &self._workspace_watcher {
            while let Ok(WorkspaceEvent::FilesChanged(paths)) = watcher.receiver().try_recv() {
                changed_paths.extend(paths);
            }
        }

        if !changed_paths.is_empty() {
            self.refresh_repo_and_tree();
            if let Some(idx) = self.editor.active_tab
                && let Some(tab) = self.editor.tabs.get(idx)
                && !tab.dirty
                && changed_paths.iter().any(|p| p == &tab.abs_path)
            {
                let path = tab.abs_path.clone();
                if let Some(safe_path) = self.resolve_allowed_editor_path(&path) {
                    self.reload_active_tab_from_disk(&safe_path, window, cx);
                }
            }
            cx.notify();
        }
    }

    fn apply_settings(
        &mut self,
        new_settings: Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prev_locale = self.settings.locale;
        let prev_inline = self.settings.editor.inline_pr_comments;
        let prev_wrap = self.settings.editor.word_wrap;
        let prev_tab_size = self.settings.editor.tab_size;
        let prev_use_tabs = self.settings.editor.use_tabs;
        let prev_indent_guides = self.settings.editor.indent_guides;

        self.settings = new_settings;
        if self.settings.locale != prev_locale {
            let t = crate::i18n::strings(self.settings.locale);
            self.overlays.fuzzy_input.update(cx, |input, cx| {
                input.set_placeholder(t.overlays.fuzzy_placeholder, window, cx);
            });
            self.overlays.search_input.update(cx, |input, cx| {
                input.set_placeholder(t.overlays.search_placeholder, window, cx);
            });
            self.overlays.switcher_filter_input.update(cx, |input, cx| {
                input.set_placeholder(t.overlays.switcher_placeholder, window, cx);
            });
            self.changes.comment_input.update(cx, |input, cx| {
                input.set_placeholder(t.changes.comment_placeholder, window, cx);
            });
            self.changes.commit_message_input.update(cx, |input, cx| {
                input.set_placeholder(t.changes.commit_placeholder, window, cx);
            });
            self.pull_requests.input.update(cx, |input, cx| {
                input.set_placeholder(t.pr.reply_placeholder, window, cx);
            });
            self.pull_requests.review_input.update(cx, |input, cx| {
                input.set_placeholder(t.pr.review_placeholder, window, cx);
            });
        }
        if !self.is_remote() {
            self.detected_forge = detect_remote_url(&self.repo_root)
                .ok()
                .flatten()
                .and_then(|url| detect_forge_from_remote_url(&url, &self.settings.gitlab_hosts));
        }
        if self.settings.editor.inline_pr_comments != prev_inline {
            self.editor.inline_pr_cards_enabled = self.settings.editor.inline_pr_comments;
        }
        if self.settings.editor.word_wrap != prev_wrap {
            let wrap = self.settings.editor.word_wrap;
            self.editor.editor_state.update(cx, |editor, cx| {
                editor.set_soft_wrap(wrap, window, cx);
            });
        }
        if self.settings.editor.tab_size != prev_tab_size
            || self.settings.editor.use_tabs != prev_use_tabs
        {
            let tab = TabSize {
                tab_size: self.settings.editor.tab_size,
                hard_tabs: self.settings.editor.use_tabs,
            };
            self.editor.editor_state.update(cx, |editor, cx| {
                editor.set_tab_size(tab, cx);
            });
        }
        if self.settings.editor.indent_guides != prev_indent_guides {
            let guides = self.settings.editor.indent_guides;
            self.editor.editor_state.update(cx, |editor, cx| {
                editor.set_indent_guides(guides, window, cx);
            });
        }
        self.palette = QuarkPalette::from_settings(&self.settings);
        sync_gpui_theme(&self.settings, Some(window), cx);
        self.sync_editor_pr_spacers(cx);
        self.resize_terminal_if_open(window);
        cx.notify();
    }

    pub(super) fn refresh_file_tree(&mut self) {
        let empty = BTreeMap::new();
        let statuses = self.repo_snapshot.as_ref().map_or(&empty, |s| &s.statuses);
        if let Ok(tree) =
            FileTree::scan_with_expanded(&self.repo_root, statuses, &self.shell.expanded_dirs)
        {
            self.file_tree = tree;
        }
    }

    pub(super) fn refresh_repo_and_tree(&mut self) {
        self.repo_snapshot = inspect_repo(&self.repo_root).ok().flatten();
        self.refresh_file_tree();
        self.changes.file_diffs =
            compute_diff(&self.repo_root, &self.changes.diff_target).unwrap_or_default();
        if self
            .changes
            .selected_diff_path
            .as_ref()
            .is_none_or(|p| !self.changes.file_diffs.iter().any(|d| &d.path == p))
        {
            self.changes.selected_diff_path =
                self.changes.file_diffs.first().map(|d| d.path.clone());
        }
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.terminal.visible {
            let (cols, rows) = self.compute_terminal_grid(window);
            if let Some(session) = &mut self.terminal.session {
                session.resize(cols, rows);
            }
        }

        let mut body = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .px(px(SHELL_GUTTER))
            .flex()
            .flex_row()
            .overflow_hidden();

        let main_pane = match self.shell.active_view {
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
            .gap(px(SHELL_GUTTER))
            .overflow_hidden()
            .child(main_pane)
            .when(self.terminal.visible, |el| {
                el.child(self.render_terminal_drawer(cx))
            })
            .into_any_element();

        match self.settings.sidebar_position {
            SidebarPosition::Right => {
                body = body.child(center);
                if self.shell.sidebar_visible {
                    body = body
                        .child(self.render_sidebar_resize_handle(cx))
                        .child(self.render_sidebar(cx));
                }
            }
            SidebarPosition::Left => {
                if self.shell.sidebar_visible {
                    body = body
                        .child(self.render_sidebar(cx))
                        .child(self.render_sidebar_resize_handle(cx));
                }
                body = body.child(center);
            }
        }

        div()
            .key_context("Workspace")
            .track_focus(&self.shell.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(self.palette.bg_shell))
            .on_mouse_move(cx.listener(|view, ev: &MouseMoveEvent, _, cx| {
                if let Some((start_y, start_h)) = view.pull_requests.summary_resize_drag {
                    let dy = f32::from(ev.position.y) - start_y;
                    view.pull_requests.summary_height = (start_h + dy).clamp(80.0, 600.0);
                    cx.notify();
                }
                if let Some((start_x, start_w)) = view.shell.sidebar_resize_drag {
                    let dx = f32::from(ev.position.x) - start_x;
                    let new_w = match view.settings.sidebar_position {
                        SidebarPosition::Right => start_w - dx,
                        SidebarPosition::Left => start_w + dx,
                    };
                    view.shell.sidebar_width = new_w.clamp(200.0, 640.0);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _: &MouseUpEvent, _, cx| {
                    let changed = view.pull_requests.summary_resize_drag.take().is_some()
                        || view.shell.sidebar_resize_drag.take().is_some();
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|view, _: &MouseUpEvent, _, cx| {
                    let changed = view.pull_requests.summary_resize_drag.take().is_some()
                        || view.shell.sidebar_resize_drag.take().is_some();
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_new_file))
            .on_action(cx.listener(Self::on_new_folder))
            .on_action(cx.listener(Self::on_rename_entry))
            .on_action(cx.listener(Self::on_delete_entry))
            .on_action(cx.listener(Self::on_copy_relative_path))
            .on_action(cx.listener(Self::on_reveal_in_finder))
            .on_action(cx.listener(Self::on_save_active_file))
            .on_action(cx.listener(Self::on_close_active_tab))
            .on_action(cx.listener(Self::on_close_window))
            .on_action(cx.listener(Self::on_open_fuzzy_finder))
            .on_action(cx.listener(Self::on_open_project_search))
            .on_action(cx.listener(Self::on_toggle_terminal))
            .on_action(cx.listener(Self::on_move_tab_left))
            .on_action(cx.listener(Self::on_move_tab_right))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_zoom_reset))
            .on_action(cx.listener(Self::on_search_fallback))
            .on_action(cx.listener(Self::on_copy_fallback))
            .on_action(cx.listener(Self::on_cut_fallback))
            .on_action(cx.listener(Self::on_paste_fallback))
            .on_action(cx.listener(Self::on_dismiss_overlay))
            .on_action(cx.listener(Self::on_navigate_back))
            .on_action(cx.listener(Self::on_next_diagnostic))
            .on_action(cx.listener(Self::on_prev_diagnostic))
            .child(self.render_titlebar(cx))
            .child(body)
            .child(self.render_status_bar(cx))
            .when_some(self.overlays.active, |el, kind| {
                el.child(self.render_overlay(kind, cx))
            })
            .when(self.file_ops.context_menu.is_some(), |el| {
                el.child(self.render_file_context_menu(window, cx))
            })
    }
}

impl Drop for WorkspaceView {
    fn drop(&mut self) {
        self.shutdown_lsp();
    }
}
