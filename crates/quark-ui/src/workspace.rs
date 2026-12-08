//! Main Quark IDE workspace window, right-side 3-view sidebar, and Tree-sitter editor.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use quark_core::{
    FileNode, FileTree, Settings, SettingsEvent, SettingsWatcher, SidebarPosition, WorkspaceEvent,
    WorkspaceState, WorkspaceWatcher, default_data_dir, workspace_state_dir,
};
use quark_git::{FileGitStatus, RepoSnapshot, inspect_repo};

use crate::language::{FileContent, detect_language, read_file_for_editor};
use crate::theme::{QuarkPalette, color, sync_gpui_theme};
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

        let editor_state = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(settings.editor.word_wrap)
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
        _window: &mut Window,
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
        let content = self.editor_state.read(cx).value().to_string();
        match fs::write(&tab.abs_path, content) {
            Ok(()) => {
                tab.dirty = false;
                self.status_message = Some(format!("Saved {}", tab.title));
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

    fn render_titlebar(&self) -> impl IntoElement {
        let p = self.palette;
        let branch = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref())
            .unwrap_or("no-git");
        let modified_count = self.repo_snapshot.as_ref().map_or(0, |s| s.statuses.len());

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
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child("Quark IDE v0.2.0"),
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
                    self.file_tree.nodes.clone()
                };

                div()
                    .id("file-tree-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .py_1()
                    .children(visible_nodes.into_iter().enumerate().map(|(idx, node)| {
                        let indent = px((node.depth as f32) * 14.0 + 10.0);
                        let abs_path = self.repo_root.join(&node.path);
                        let is_active = self
                            .active_tab
                            .and_then(|i| self.tabs.get(i))
                            .is_some_and(|t| t.abs_path == abs_path);
                        let badge = node.git_status.map(|s| (s.badge(), status_color(p, s)));
                        let label = if node.is_dir {
                            format!("▸ {}", node.name)
                        } else {
                            node.name.clone()
                        };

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
                            .when(!node.is_dir, |el| {
                                el.on_click(cx.listener(move |view, _, window, cx| {
                                    view.open_file_path(&abs_path, window, cx);
                                }))
                            })
                            .child(div().truncate().child(label))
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
            SidebarView::Changes => {
                let count = self.repo_snapshot.as_ref().map_or(0, |s| s.statuses.len());
                div()
                    .p_4()
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child(format!(
                        "{count} changed file(s). Diff Viewer & local review comments arrive in Milestone 2 (v0.3.0)."
                    ))
                    .into_any_element()
            }
            SidebarView::PullRequests => div()
                .p_4()
                .text_xs()
                .text_color(color(p.text_muted))
                .child("GitHub Pull Requests & inline threads arrive in Milestone 4 (v0.5.0).")
                .into_any_element(),
        };

        div()
            .w(px(260.))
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
            ("rail-files", "Files", SidebarView::Files),
            ("rail-changes", "Diff", SidebarView::Changes),
            ("rail-prs", "PRs", SidebarView::PullRequests),
        ];

        div()
            .w(px(44.))
            .h_full()
            .py_2()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .bg(color(p.bg_surface))
            .child(div().flex().flex_col().items_center().gap_2().children(
                rail_items.into_iter().map(|(id, label, view_kind)| {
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
                        .text_xs()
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
                        .child(label)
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
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.on_open_settings(&OpenSettings, window, cx);
                    }))
                    .child("Cfg"),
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

        match self.settings.sidebar_position {
            SidebarPosition::Right => {
                body = body.child(self.render_editor_area(cx));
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
                body = body.child(self.render_editor_area(cx));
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
            .child(self.render_titlebar())
            .child(body)
            .child(self.render_status_bar())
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
