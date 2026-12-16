//! Top-bar Git branch and worktree switcher overlay.

use std::fs;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, Window, div, px,
};
use quark_core::{ReviewStore, WorkspaceState, WorkspaceWatcher, workspace_state_dir};
use quark_git::{
    BranchEntry, DiffTarget, WorktreeEntry, checkout_local_branch, detect_base_branch,
    list_local_branches, list_worktrees,
};

use crate::chrome;
use crate::theme::color;

use super::OverlayKind;
use crate::workspace::WorkspaceView;

/// Unified target item inside the top-bar branch & worktree switcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SwitcherItem {
    Worktree(PathBuf),
    Branch(String),
}

/// Pure case-insensitive filter over worktrees and local branches.
pub(super) fn filter_switcher_entries(
    raw_query: &str,
    worktrees: &[WorktreeEntry],
    branches: &[BranchEntry],
) -> (Vec<WorktreeEntry>, Vec<BranchEntry>) {
    let query = raw_query.trim().to_lowercase();
    let matched_worktrees = worktrees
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
    let matched_branches = branches
        .iter()
        .filter(|b| query.is_empty() || b.name.to_lowercase().contains(&query))
        .cloned()
        .collect();
    (matched_worktrees, matched_branches)
}

/// Orders worktrees ahead of local branches to match switcher keyboard navigation.
pub(super) fn build_switcher_items(
    worktrees: Vec<WorktreeEntry>,
    branches: Vec<BranchEntry>,
) -> Vec<SwitcherItem> {
    let mut items = Vec::with_capacity(worktrees.len() + branches.len());
    for wt in worktrees {
        items.push(SwitcherItem::Worktree(wt.path));
    }
    for branch in branches {
        items.push(SwitcherItem::Branch(branch.name));
    }
    items
}

impl WorkspaceView {
    pub(in crate::workspace) fn open_branch_switcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.remote_repo.is_some() {
            return;
        }
        self.overlays.switcher_error = None;
        self.overlays.switcher_selected = 0;
        self.overlays.switcher_branches = match list_local_branches(&self.repo_root) {
            Ok(branches) => branches,
            Err(err) => {
                self.overlays.switcher_error = Some(err.to_string());
                Vec::new()
            }
        };
        self.overlays.switcher_worktrees = match list_worktrees(&self.repo_root) {
            Ok(worktrees) => worktrees,
            Err(err) => {
                if self.overlays.switcher_error.is_none() {
                    self.overlays.switcher_error = Some(err.to_string());
                }
                Vec::new()
            }
        };
        self.overlays.active = Some(OverlayKind::BranchSwitcher);
        self.overlays.switcher_filter_input.update(cx, |state, cx| {
            state.set_value("", window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    fn filtered_switcher_entries(
        &self,
        cx: &Context<Self>,
    ) -> (Vec<WorktreeEntry>, Vec<BranchEntry>) {
        let query = self.overlays.switcher_filter_input.read(cx).value();
        filter_switcher_entries(
            query.as_ref(),
            &self.overlays.switcher_worktrees,
            &self.overlays.switcher_branches,
        )
    }

    fn switcher_items(&self, cx: &Context<Self>) -> Vec<SwitcherItem> {
        let (worktrees, branches) = self.filtered_switcher_entries(cx);
        build_switcher_items(worktrees, branches)
    }

    pub(in crate::workspace) fn activate_selected_switcher_item(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items = self.switcher_items(cx);
        let Some(item) = items.get(self.overlays.switcher_selected).cloned() else {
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
            self.overlays.active = None;
            self.overlays.switcher_error = None;
            cx.notify();
            return;
        }

        if let Err(err) = checkout_local_branch(&self.repo_root, branch_name) {
            self.overlays.switcher_error = Some(err.to_string());
            self.shell.status_message = Some(format!("Branch checkout failed: {err}"));
            cx.notify();
            return;
        }

        self.overlays.active = None;
        self.overlays.switcher_error = None;
        self.changes.base_branch = detect_base_branch(&self.repo_root);
        self.refresh_repo_and_tree();
        if let Some(idx) = self.editor.active_tab
            && let Some(tab) = self.editor.tabs.get(idx)
            && !tab.dirty
        {
            let path = tab.abs_path.clone();
            if let Some(safe_path) = self.resolve_allowed_editor_path(&path)
                && safe_path.is_file()
            {
                self.reload_active_tab_from_disk(&safe_path, window, cx);
            }
        }
        self.pull_requests.loaded_once = false;
        self.shell.status_message = Some(format!("Switched to branch '{branch_name}'"));
        cx.notify();
    }

    fn switch_worktree(&mut self, target_path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(canonical) = fs::canonicalize(target_path) else {
            self.overlays.switcher_error =
                Some("Selected worktree path does not exist.".to_owned());
            cx.notify();
            return;
        };
        let is_valid_worktree = list_worktrees(&self.repo_root)
            .ok()
            .is_some_and(|wts| wts.iter().any(|wt| wt.path == canonical));
        if !canonical.is_dir() || !is_valid_worktree {
            self.overlays.switcher_error =
                Some("Selected path is not a valid linked worktree of this repository.".to_owned());
            cx.notify();
            return;
        }
        if canonical == self.repo_root {
            self.overlays.active = None;
            self.overlays.switcher_error = None;
            cx.notify();
            return;
        }
        if self.editor.tabs.iter().any(|t| t.dirty) {
            self.overlays.switcher_error =
                Some("Save or discard unsaved file edits before switching worktrees.".to_owned());
            cx.notify();
            return;
        }

        self.persist_state();
        self.persist_comments();

        self.overlays.active = None;
        self.overlays.switcher_error = None;
        self.repo_root = canonical.clone();
        self.repo_name = canonical
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("quark")
            .to_owned();
        self.state_dir =
            crate::resolve_data_dir(cx).map(|dir| workspace_state_dir(&dir, &canonical));
        crate::record_local_recent_and_refresh_menus(&canonical, cx);
        let persisted = self
            .state_dir
            .as_deref()
            .and_then(|dir| WorkspaceState::load(dir).ok())
            .unwrap_or_default();
        self.shell.sidebar_visible = persisted.sidebar_visible;
        self.shell.modified_only = persisted.modified_only_filter;
        self.changes.review_store = self
            .state_dir
            .as_deref()
            .and_then(|dir| ReviewStore::load(dir).ok())
            .unwrap_or_default();
        self.shell.expanded_dirs.clear();
        self.changes.composing_comment = None;
        self.editor.tabs.clear();
        self.editor.active_tab = None;
        self.editor.editor_state.update(cx, |editor, cx| {
            editor.set_value("", window, cx);
        });
        self.terminal.session = None;
        self.terminal.error = None;
        self.pull_requests.list.clear();
        self.pull_requests.selected = None;
        self.pull_requests.selected_file = None;
        self.sync_editor_pr_spacers(cx);
        self.pull_requests.loaded_once = false;
        self.pull_requests.error = None;
        self.changes.diff_target = DiffTarget::WorkingTree;
        self.changes.base_branch = detect_base_branch(&canonical);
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
            if let Some(idx) = self
                .editor
                .tabs
                .iter()
                .position(|t| t.abs_path == active_abs)
            {
                self.select_tab(idx, window, cx);
            }
        }
        self.shell.status_message = Some(format!("Switched worktree to {}", self.repo_name));
        cx.notify();
    }

    pub(in crate::workspace) fn render_branch_switcher(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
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
                let selected = item_idx == self.overlays.switcher_selected;
                let wt_path = wt.path.clone();
                let path_label = wt.path.to_string_lossy().to_string();
                let branch_label = wt.branch.clone().unwrap_or_else(|| "detached".to_owned());

                list = list.child(
                    div()
                        .id(("switcher-wt", item_idx))
                        .test_support()
                        .aria_label(SharedString::from(wt.name.clone()))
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
                let selected = item_idx == self.overlays.switcher_selected;
                let branch_name = branch.name.clone();
                let short_oid = branch.last_commit_short.clone();

                list = list.child(
                    div()
                        .id(("switcher-branch", item_idx))
                        .test_support()
                        .aria_label(SharedString::from(branch_name.clone()))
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

        chrome::overlay_card("branch-switcher-modal", p, 560.)
            .max_h(px(490.))
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, _, cx| {
                if total_items == 0 {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "down" => {
                        view.overlays.switcher_selected =
                            (view.overlays.switcher_selected + 1) % total_items;
                        cx.notify();
                        cx.stop_propagation();
                    }
                    "up" => {
                        view.overlays.switcher_selected = if view.overlays.switcher_selected == 0 {
                            total_items - 1
                        } else {
                            view.overlays.switcher_selected - 1
                        };
                        cx.notify();
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(
                div()
                    .p_2p5()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .child(
                        Input::new(&self.overlays.switcher_filter_input)
                            .id("switcher-filter-input"),
                    ),
            )
            .when_some(self.overlays.switcher_error.clone(), |el, err| {
                el.child(
                    div()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(color(p.border_subtle))
                        .bg(color(p.bg_surface))
                        .text_xs()
                        .text_color(color(p.status_danger))
                        .child(err),
                )
            })
            .child(list)
            .child(
                div()
                    .px_3()
                    .py_1p5()
                    .bg(color(p.bg_surface))
                    .border_t_1()
                    .border_color(color(p.border_subtle))
                    .text_xs()
                    .text_color(color(p.text_muted))
                    .child("↑↓ Select · ↵ Checkout / Switch · Esc Close"),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use quark_git::{BranchEntry, WorktreeEntry};

    use super::{SwitcherItem, build_switcher_items, filter_switcher_entries};

    #[test]
    fn filters_worktrees_and_branches_case_insensitively_and_orders_worktrees_first() {
        let worktrees = vec![
            WorktreeEntry {
                name: "main-wt".to_owned(),
                path: PathBuf::from("/repos/quark"),
                branch: Some("main".to_owned()),
                is_current: true,
                is_main: true,
                is_locked: false,
            },
            WorktreeEntry {
                name: "review-pr".to_owned(),
                path: PathBuf::from("/repos/quark-review"),
                branch: Some("feat/hexagonal".to_owned()),
                is_current: false,
                is_main: false,
                is_locked: false,
            },
        ];
        let branches = vec![
            BranchEntry {
                name: "main".to_owned(),
                is_head: true,
                last_commit_short: Some("abc1234".to_owned()),
            },
            BranchEntry {
                name: "feat/hexagonal".to_owned(),
                is_head: false,
                last_commit_short: Some("def5678".to_owned()),
            },
        ];

        let (wt, br) = filter_switcher_entries("HEX", &worktrees, &branches);
        assert_eq!(wt.len(), 1);
        assert_eq!(wt[0].name, "review-pr");
        assert_eq!(br.len(), 1);
        assert_eq!(br[0].name, "feat/hexagonal");

        let items = build_switcher_items(wt, br);
        assert_eq!(
            items,
            vec![
                SwitcherItem::Worktree(PathBuf::from("/repos/quark-review")),
                SwitcherItem::Branch("feat/hexagonal".to_owned()),
            ]
        );
    }
}
