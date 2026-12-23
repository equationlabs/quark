//! Workspace shell layout: titlebar, collapsible sidebar chrome, resize handle, status bar, and empty canvas.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    AppContext as _, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, SharedString, StatefulInteractiveElement, Styled, TestSupportExt as _, div, px,
};
use quark_core::{FileNode, ReviewComment, SidebarPosition};
use quark_git::FileGitStatus;
use quark_github::PrReviewThread;

use crate::assets::{FileIcon, forge_logo_path, resolve_file_icon};
use crate::chrome::{self, ButtonTone, CONTROL_RADIUS, SHELL_GUTTER};
use crate::language::{PreviewKind, detect_language};
use crate::theme::{color, rgba_color, with_alpha};
use crate::{OpenProjectSearch, SidebarView, ToggleSidebar};

use super::file_ops::{
    DraggedTreeEntry, can_drop_entry, drag_ghost_for, resolve_context_target_dir,
};
use super::overlays::OverlayKind;
use super::{WorkspaceView, format_byte_size, status_color};

/// Shell layout, active sidebar view, file-tree expansion, and status feedback.
pub(super) struct ShellState {
    pub(super) focus: gpui_kit::FocusHandle,
    pub(super) sidebar_visible: bool,
    pub(super) active_view: SidebarView,
    pub(super) modified_only: bool,
    pub(super) expanded_dirs: HashSet<PathBuf>,
    pub(super) sidebar_width: f32,
    pub(super) sidebar_resize_drag: Option<(f32, f32)>,
    pub(super) status_message: Option<String>,
}

impl WorkspaceView {
    pub(super) fn render_titlebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let branch = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref())
            .unwrap_or("no-git");
        let modified_count = self.repo_snapshot.as_ref().map_or(0, |s| s.statuses.len());
        let comment_count = self.changes.review_store.comments.len();
        let unresolved_pr_count: usize = self
            .pull_requests
            .selected
            .as_ref()
            .map(|d| d.threads.iter().filter(|t| !t.is_resolved).count())
            .unwrap_or_else(|| {
                self.pull_requests
                    .list
                    .iter()
                    .map(|pr| pr.unresolved_threads)
                    .sum()
            });
        let pr_badge_count = if unresolved_pr_count > 0 {
            unresolved_pr_count
        } else {
            self.pull_requests.list.len()
        };
        let logo_path = match self.settings.theme {
            quark_core::ThemeMode::QuarkDark => "brand/quark_logo.svg",
            quark_core::ThemeMode::QuarkLight => "brand/quark_logo_light.svg",
        };
        let sidebar_icon = match self.settings.sidebar_position {
            SidebarPosition::Right => IconName::PanelRight,
            SidebarPosition::Left => IconName::PanelLeft,
        };

        let forge = self.active_forge();
        let t_shell = &crate::i18n::strings(self.settings.locale).shell;
        let mode_items = [
            (
                "mode-prs",
                IconName::GitPullRequest,
                forge.short_request_plural(),
                SidebarView::PullRequests,
                pr_badge_count,
                unresolved_pr_count > 0,
            ),
            (
                "mode-files",
                IconName::Folder,
                t_shell.files,
                SidebarView::Files,
                0usize,
                false,
            ),
            (
                "mode-changes",
                IconName::FileDiff,
                t_shell.changes,
                SidebarView::Changes,
                modified_count,
                false,
            ),
        ];

        let left_logo = if let Some(forge) = self.detected_forge {
            div()
                .id("titlebar-forge-icon")
                .test_support()
                .aria_label(SharedString::from(forge.label()))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .child(gpui_kit::img(forge_logo_path(forge, self.settings.theme)).size(px(22.)))
                .into_any_element()
        } else {
            gpui_kit::img(logo_path)
                .size(px(22.))
                .flex_shrink_0()
                .into_any_element()
        };

        let left_zone = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2p5()
            .child(left_logo)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(color(p.text_primary))
                    .child(self.repo_name.clone()),
            )
            .child(if self.is_remote() {
                let remote_forge = self.active_forge();
                chrome::pill_badge(p.accent_brand, p.accent_tint, p.accent_border)
                    .flex_shrink_0()
                    .child(remote_forge.remote_badge())
                    .into_any_element()
            } else {
                let switcher_open = self.overlays.active == Some(OverlayKind::BranchSwitcher);
                div()
                    .id("titlebar-branch-switcher")
                    .test_support()
                    .aria_label(SharedString::from(branch.to_owned()))
                    .px_2()
                    .py(px(3.))
                    .rounded(px(CONTROL_RADIUS))
                    .cursor_pointer()
                    .flex_shrink_0()
                    .max_w(px(240.))
                    .bg(if switcher_open {
                        rgba_color(p.accent_tint)
                    } else {
                        color(p.bg_surface)
                    })
                    .border_1()
                    .border_color(if switcher_open {
                        rgba_color(p.accent_border)
                    } else {
                        color(p.border_subtle)
                    })
                    .hover(move |s| s.bg(color(p.bg_hover)).border_color(color(p.border_strong)))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_xs()
                    .text_color(color(p.text_secondary))
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.open_branch_switcher(window, cx);
                    }))
                    .child(
                        Icon::new(IconName::GitBranch)
                            .size(px(12.))
                            .text_color(color(p.accent_brand)),
                    )
                    .child(div().min_w_0().truncate().child(branch.to_owned()))
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .size(px(12.))
                            .text_color(color(p.text_muted)),
                    )
                    .into_any_element()
            });

        let center_zone =
            chrome::segmented_track(p)
                .flex_shrink_0()
                .children(mode_items.into_iter().map(
                    |(id, icon_name, label, view_kind, count, is_warning)| {
                        let active = self.shell.active_view == view_kind;
                        chrome::segment_item(id, p, active)
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.file_ops.context_menu = None;
                                if view.shell.active_view == view_kind {
                                    view.shell.sidebar_visible = !view.shell.sidebar_visible;
                                } else {
                                    view.shell.active_view = view_kind;
                                    view.shell.sidebar_visible = true;
                                    if view_kind == SidebarView::PullRequests
                                        && !view.pull_requests.loaded_once
                                    {
                                        view.refresh_prs(None, window, cx);
                                    }
                                }
                                view.persist_state();
                                cx.notify();
                            }))
                            .child(Icon::new(icon_name).size(px(13.)).text_color(if active {
                                color(p.accent_brand)
                            } else {
                                color(p.text_muted)
                            }))
                            .child(label)
                            .when(count > 0, |el| {
                                let badge_fg = if is_warning {
                                    p.status_warning
                                } else if active {
                                    p.accent_brand
                                } else {
                                    p.text_secondary
                                };
                                let badge_bg = if is_warning {
                                    with_alpha(p.status_warning, 0x24)
                                } else if active {
                                    p.accent_tint
                                } else {
                                    with_alpha(p.border_strong, 0x55)
                                };
                                let badge_border = if is_warning {
                                    with_alpha(p.status_warning, 0x55)
                                } else if active {
                                    p.accent_border
                                } else {
                                    with_alpha(p.border_strong, 0x00)
                                };
                                el.child(
                                    chrome::pill_badge(badge_fg, badge_bg, badge_border)
                                        .child(format!("{count}")),
                                )
                            })
                    },
                ));

        let right_zone = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .gap_2()
            .when(comment_count > 0, |el| {
                el.child(
                    chrome::button("copy-for-agent-global", p, ButtonTone::Primary)
                        .flex_shrink_0()
                        .on_click(cx.listener(|view, _, _, cx| {
                            let cloned = view.changes.review_store.comments.clone();
                            let refs: Vec<&ReviewComment> = cloned.iter().collect();
                            view.copy_comments_to_clipboard(&refs, cx);
                        }))
                        .child(Icon::new(IconName::Copy).size(px(12.)))
                        .child(crate::i18n::copy_for_agent_count(
                            self.settings.locale,
                            comment_count,
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .child(
                        chrome::icon_button(
                            "titlebar-search",
                            p,
                            self.overlays.active == Some(OverlayKind::ProjectSearch),
                        )
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.on_open_project_search(&OpenProjectSearch, window, cx);
                        }))
                        .child(Icon::new(IconName::Search).size(px(15.))),
                    )
                    .child(
                        chrome::icon_button("titlebar-terminal", p, self.terminal.visible)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.toggle_terminal(window, cx);
                            }))
                            .child(Icon::new(IconName::SquareTerminal).size(px(15.))),
                    )
                    .child(
                        chrome::icon_button("titlebar-settings", p, false)
                            .on_click(cx.listener(|_view, _, _, cx| {
                                crate::open_settings_window(cx);
                            }))
                            .child(Icon::new(IconName::Settings).size(px(15.))),
                    )
                    .child(
                        chrome::icon_button(
                            "titlebar-toggle-sidebar",
                            p,
                            self.shell.sidebar_visible,
                        )
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.on_toggle_sidebar(&ToggleSidebar, window, cx);
                        }))
                        .child(Icon::new(sidebar_icon).size(px(15.))),
                    ),
            );

        div()
            .h(px(48.))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .bg(color(p.bg_shell))
            .child(left_zone)
            .child(center_zone)
            .child(right_zone)
    }

    pub(super) fn render_empty_canvas(&self, subtitle: Option<&str>) -> gpui_kit::AnyElement {
        let p = self.palette;
        let logo_path = match self.settings.theme {
            quark_core::ThemeMode::QuarkDark => "brand/quark_logo.svg",
            quark_core::ThemeMode::QuarkLight => "brand/quark_logo_light.svg",
        };
        let t_shell = &crate::i18n::strings(self.settings.locale).shell;
        let hints = [
            ("Cmd+P", t_shell.hint_quick_open),
            ("Cmd+Shift+F", t_shell.hint_search),
            ("Cmd+B", t_shell.hint_sidebar),
            ("Cmd+J", t_shell.hint_terminal),
            ("Cmd+,", t_shell.hint_settings),
        ];

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_4()
            .child(gpui_kit::img(logo_path).size(px(136.)).opacity(0.35))
            .when_some(subtitle, |el, text| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(color(p.text_muted))
                        .child(text.to_owned()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .children(hints.into_iter().map(|(key, label)| {
                        div()
                            .px_2p5()
                            .py_1()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(color(p.bg_surface))
                            .border_1()
                            .border_color(color(p.border_subtle))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_xs()
                            .child(
                                div()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(color(p.text_secondary))
                                    .child(key),
                            )
                            .child(div().text_color(color(p.text_muted)).child(label))
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;

        let t_shell = &crate::i18n::strings(self.settings.locale).shell;
        let header_title = match self.shell.active_view {
            SidebarView::Files => t_shell.files,
            SidebarView::Changes => t_shell.changes,
            SidebarView::PullRequests => "PULL REQUESTS",
        };

        let header = div()
            .h(px(36.))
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
                    .text_color(color(p.text_secondary))
                    .child(header_title),
            )
            .when(self.shell.active_view == SidebarView::Files, |el| {
                el.child(
                    chrome::button(
                        "modified-only-toggle",
                        p,
                        if self.shell.modified_only {
                            ButtonTone::Tinted
                        } else {
                            ButtonTone::Secondary
                        },
                    )
                    .py(px(2.))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.shell.modified_only = !view.shell.modified_only;
                        view.persist_state();
                        cx.notify();
                    }))
                    .child(t_shell.modified),
                )
            });

        let content = match self.shell.active_view {
            SidebarView::Files => {
                let dir_statuses = self
                    .repo_snapshot
                    .as_ref()
                    .map(|snap| compute_dir_statuses(&snap.statuses))
                    .unwrap_or_default();
                let visible_nodes: Vec<FileNode> = if self.shell.modified_only {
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
                                .all(|anc| self.shell.expanded_dirs.contains(anc))
                        })
                        .cloned()
                        .collect()
                };

                let drop_to_root_hint = crate::i18n::strings(self.settings.locale)
                    .file_ops
                    .drop_to_root_hint;
                div()
                    .id("file-tree-scroll")
                    .test_support()
                    .aria_label(SharedString::from(drop_to_root_hint))
                    .flex_1()
                    .overflow_y_scroll()
                    .py_1()
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|view, ev: &MouseDownEvent, _, cx| {
                            view.open_file_context_menu(PathBuf::new(), None, ev.position, cx);
                        }),
                    )
                    .drag_over::<DraggedTreeEntry>(move |style, dragged, _, _| {
                        if can_drop_entry(&dragged.rel_path, Path::new("")) {
                            style
                                .bg(rgba_color(with_alpha(p.accent_brand, 0x0C)))
                                .border_1()
                                .border_color(rgba_color(p.accent_border))
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(|view, dragged: &DraggedTreeEntry, window, cx| {
                        view.move_tree_entry(&dragged.rel_path, Path::new(""), window, cx);
                    }))
                    .children(visible_nodes.into_iter().enumerate().map(|(idx, node)| {
                        let indent = px((node.depth as f32) * 14.0 + 10.0);
                        let rel_path = node.path.clone();
                        let abs_path = self.repo_root.join(&node.path);
                        let node_for_ctx = node.clone();
                        let drag_payload = DraggedTreeEntry {
                            rel_path: node.path.clone(),
                            name: node.name.clone(),
                            is_dir: node.is_dir,
                        };
                        let is_dir_node = node.is_dir;
                        let drop_target_hover = node.path.clone();
                        let drop_target = node.path.clone();
                        let is_active = self
                            .editor
                            .active_tab
                            .and_then(|i| self.editor.tabs.get(i))
                            .is_some_and(|t| t.abs_path == abs_path);
                        let is_cut = self.file_ops.clipboard.as_ref().is_some_and(|clip| {
                            clip.mode == super::file_ops::FileClipboardMode::Cut
                                && clip.rel_path == node.path
                        });
                        let badge = node.git_status.map(|s| (s.badge(), status_color(p, s)));
                        let dir_badge_color = if node.is_dir {
                            dir_statuses.get(&node.path).map(|s| status_color(p, *s))
                        } else {
                            None
                        };
                        let is_collapsed =
                            node.is_dir && !self.shell.expanded_dirs.contains(&node.path);
                        let icon =
                            resolve_file_icon(&node.name, &node.path, node.is_dir, is_collapsed);
                        let icon_color = dir_badge_color.unwrap_or(p.text_muted);
                        let icon_el = match icon {
                            FileIcon::Custom(path) => gpui_kit::svg()
                                .path(path)
                                .size(px(14.))
                                .text_color(color(icon_color))
                                .into_any_element(),
                            FileIcon::Lucide(icon_name) => Icon::new(icon_name)
                                .size(px(14.))
                                .text_color(color(icon_color))
                                .into_any_element(),
                        };
                        let label = node.name.clone();

                        div()
                            .id(("tree-node", idx))
                            .test_support()
                            .aria_label(SharedString::from(node.path.display().to_string()))
                            .mx_1p5()
                            .h(px(26.))
                            .pl(indent)
                            .pr_2()
                            .rounded(px(CONTROL_RADIUS))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .bg(if is_active {
                                color(p.bg_active)
                            } else {
                                rgba_color(0x0000_0000)
                            })
                            .hover(move |s| {
                                if is_active {
                                    s
                                } else {
                                    s.bg(color(p.bg_hover))
                                }
                            })
                            .text_xs()
                            .when(is_cut, |el| el.opacity(0.5))
                            .text_color(if let Some((_, badge_color)) = badge {
                                color(badge_color)
                            } else if let Some(dir_color) = dir_badge_color {
                                color(dir_color)
                            } else if is_active {
                                color(p.text_primary)
                            } else if node.is_ignored {
                                color(p.text_muted)
                            } else if node.is_dir {
                                color(p.text_secondary)
                            } else {
                                color(p.text_primary)
                            })
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |view, ev: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let entry = (node_for_ctx.path.clone(), node_for_ctx.is_dir);
                                    view.file_ops.selected_entry = Some(entry.clone());
                                    let target = resolve_context_target_dir(Some(&node_for_ctx));
                                    view.open_file_context_menu(
                                        target,
                                        Some(entry),
                                        ev.position,
                                        cx,
                                    );
                                }),
                            )
                            .when(!self.is_remote(), |el| {
                                el.on_drag(drag_payload, move |dragged, _offset, _window, cx| {
                                    let ghost = drag_ghost_for(dragged, p);
                                    cx.new(move |_| ghost)
                                })
                            })
                            .when(is_dir_node && !self.is_remote(), |el| {
                                el.drag_over::<DraggedTreeEntry>(move |style, dragged, _, _| {
                                    if can_drop_entry(&dragged.rel_path, &drop_target_hover) {
                                        style
                                            .bg(rgba_color(p.accent_tint))
                                            .border_1()
                                            .border_color(rgba_color(p.accent_border))
                                    } else {
                                        style
                                    }
                                })
                                .on_drop(cx.listener(
                                    move |view, dragged: &DraggedTreeEntry, window, cx| {
                                        cx.stop_propagation();
                                        view.move_tree_entry(
                                            &dragged.rel_path,
                                            &drop_target,
                                            window,
                                            cx,
                                        );
                                    },
                                ))
                            })
                            .on_click(cx.listener(move |view, _, window, cx| {
                                view.file_ops.selected_entry =
                                    Some((rel_path.clone(), node.is_dir));
                                if node.is_dir {
                                    if !view.shell.expanded_dirs.remove(&rel_path) {
                                        view.shell.expanded_dirs.insert(rel_path.clone());
                                        if node.is_ignored {
                                            view.refresh_file_tree();
                                        }
                                    }
                                    view.shell.focus.focus(window, cx);
                                    cx.notify();
                                } else {
                                    view.open_file_path(&abs_path, window, cx);
                                    view.shell.focus.focus(window, cx);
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
                                    self.pull_requests
                                        .selected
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
                                let bubble_fg = if bubble_unresolved > 0 {
                                    p.status_warning
                                } else {
                                    p.status_success
                                };
                                let bubble_label = if bubble_unresolved > 0 {
                                    format!("{bubble_unresolved}")
                                } else {
                                    format!("✓{bubble_total}")
                                };
                                let bubble_path = node.path.clone();
                                let discard_path = node.path.clone();

                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .flex_shrink_0()
                                    .when(!node.is_dir && badge.is_some(), |el| {
                                        el.child(
                                            div()
                                                .id(("files-discard", idx))
                                                .test_support()
                                                .px_1()
                                                .rounded_sm()
                                                .cursor_pointer()
                                                .text_color(color(p.status_warning))
                                                .hover(|s| s.bg(color(p.bg_hover)))
                                                .on_click(cx.listener(
                                                    move |view, _, window, cx| {
                                                        cx.stop_propagation();
                                                        view.discard_file_changes(
                                                            discard_path.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child("↺"),
                                        )
                                    })
                                    .when(bubble_total > 0, |el| {
                                        el.child(
                                            chrome::pill_badge(
                                                bubble_fg,
                                                with_alpha(bubble_fg, 0x22),
                                                with_alpha(bubble_fg, 0x4D),
                                            )
                                            .id(("files-pr-bubble", idx))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                if !view
                                                    .changes
                                                    .expanded_comment_files
                                                    .remove(&bubble_path)
                                                {
                                                    view.changes
                                                        .expanded_comment_files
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

        chrome::island(p, p.bg_surface)
            .w(px(self.shell.sidebar_width))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(content)
    }

    pub(super) fn render_sidebar_resize_handle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let is_dragging = self.shell.sidebar_resize_drag.is_some();

        div()
            .id("sidebar-resize-handle")
            .w(px(SHELL_GUTTER))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_col_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, ev: &MouseDownEvent, _, cx| {
                    view.shell.sidebar_resize_drag =
                        Some((f32::from(ev.position.x), view.shell.sidebar_width));
                    cx.notify();
                }),
            )
            .child(
                div()
                    .w(px(2.))
                    .h(px(36.))
                    .rounded_full()
                    .bg(if is_dragging {
                        color(p.accent_brand)
                    } else {
                        rgba_color(0x0000_0000)
                    })
                    .hover(move |s| s.bg(color(p.border_strong))),
            )
    }

    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let branch = self
            .repo_snapshot
            .as_ref()
            .and_then(|s| s.branch.as_deref())
            .unwrap_or("no-git");
        let active_tab = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx));
        let active_lang = active_tab
            .and_then(|t| detect_language(&t.abs_path))
            .map_or("Plain Text", |l| l.display_name);
        let status_note = self.shell.status_message.as_deref().unwrap_or("");
        let pr_badge = self.pull_requests.selected.as_ref().map(|detail| {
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
                let pos = self.editor.editor_state.read(cx).cursor_position();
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
            .h(px(26.))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .bg(color(p.bg_shell))
            .text_xs()
            .text_color(color(p.text_muted))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_color(color(p.text_secondary))
                            .child(
                                div()
                                    .w(px(6.))
                                    .h(px(6.))
                                    .rounded_full()
                                    .bg(color(p.accent_brand)),
                            )
                            .child(branch.to_owned()),
                    )
                    .when_some(pr_badge, |el, (pr_num, unresolved)| {
                        let (fg, bg, border) = if unresolved > 0 {
                            (
                                p.status_warning,
                                with_alpha(p.status_warning, 0x20),
                                with_alpha(p.status_warning, 0x4D),
                            )
                        } else {
                            (
                                p.text_secondary,
                                with_alpha(p.bg_surface, 0xFF),
                                with_alpha(p.border_subtle, 0xFF),
                            )
                        };
                        el.child(
                            chrome::pill_badge(fg, bg, border)
                                .id("status-pr-badge")
                                .cursor_pointer()
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.shell.active_view = SidebarView::PullRequests;
                                    view.shell.sidebar_visible = true;
                                    cx.notify();
                                }))
                                .child(format!(
                                    "{} {}{pr_num} · {unresolved} open",
                                    match self.active_forge() {
                                        quark_forge::ForgeKind::GitHub => "PR",
                                        quark_forge::ForgeKind::GitLab => "MR",
                                    },
                                    self.active_forge().request_prefix(),
                                )),
                        )
                    })
                    .when(!status_note.is_empty(), |el| {
                        el.child(
                            div()
                                .id("status-bar-note")
                                .test_support()
                                .aria_label(SharedString::from(status_note.to_owned()))
                                .min_w_0()
                                .truncate()
                                .text_color(color(p.text_secondary))
                                .child(status_note.to_owned()),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_shrink_0()
                    .when(
                        self.lsp.active_server_name.is_some()
                            || self.lsp.error_count > 0
                            || self.lsp.warning_count > 0,
                        |el| {
                            let diag_label =
                                format!("✕ {}  ▲ {}", self.lsp.error_count, self.lsp.warning_count);
                            let diag_color = if self.lsp.error_count > 0 {
                                p.status_danger
                            } else if self.lsp.warning_count > 0 {
                                p.status_warning
                            } else {
                                p.text_muted
                            };
                            el.child(
                                div()
                                    .id("status-lsp-diagnostics")
                                    .test_support()
                                    .aria_label(SharedString::from(diag_label.clone()))
                                    .cursor_pointer()
                                    .text_color(color(diag_color))
                                    .on_click(cx.listener(|view, _, window, cx| {
                                        view.on_next_diagnostic(&crate::NextDiagnostic, window, cx);
                                    }))
                                    .child(diag_label),
                            )
                        },
                    )
                    .when_some(self.lsp.active_server_name.clone(), |el, server| {
                        let server_label = format!("LSP: {server}");
                        el.child(
                            div()
                                .id("status-lsp-server")
                                .test_support()
                                .aria_label(SharedString::from(server_label.clone()))
                                .text_color(color(p.text_muted))
                                .child(server_label),
                        )
                    })
                    .child(
                        div()
                            .id("status-bar-right")
                            .test_support()
                            .aria_label(SharedString::from(right_status.clone()))
                            .text_color(color(p.text_secondary))
                            .child(right_status),
                    )
                    .child(
                        div()
                            .text_color(color(p.text_muted))
                            .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                    ),
            )
    }
}

fn dir_status_priority(status: FileGitStatus) -> u8 {
    match status {
        FileGitStatus::Conflicted => 5,
        FileGitStatus::Modified => 4,
        FileGitStatus::Deleted => 3,
        FileGitStatus::Renamed => 2,
        FileGitStatus::Added => 1,
        FileGitStatus::Untracked => 0,
    }
}

fn compute_dir_statuses(
    statuses: &BTreeMap<PathBuf, FileGitStatus>,
) -> HashMap<PathBuf, FileGitStatus> {
    let mut dirs: HashMap<PathBuf, FileGitStatus> = HashMap::new();
    for (path, status) in statuses {
        let mut current = path.parent();
        while let Some(parent) = current {
            if parent.as_os_str().is_empty() {
                break;
            }
            dirs.entry(parent.to_path_buf())
                .and_modify(|existing| {
                    if dir_status_priority(*status) > dir_status_priority(*existing) {
                        *existing = *status;
                    }
                })
                .or_insert(*status);
            current = parent.parent();
        }
    }
    dirs
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use quark_git::FileGitStatus;

    use super::compute_dir_statuses;

    #[test]
    fn propagates_highest_priority_git_status_to_ancestor_dirs() {
        let mut statuses = BTreeMap::new();
        statuses.insert(
            PathBuf::from("crates/quark-ui/src/workspace.rs"),
            FileGitStatus::Modified,
        );
        statuses.insert(
            PathBuf::from("crates/quark-ui/src/new_file.rs"),
            FileGitStatus::Untracked,
        );
        statuses.insert(
            PathBuf::from("crates/quark-core/src/tree.rs"),
            FileGitStatus::Added,
        );
        statuses.insert(PathBuf::from("README.md"), FileGitStatus::Modified);

        let dirs = compute_dir_statuses(&statuses);

        assert_eq!(
            dirs.get(&PathBuf::from("crates/quark-ui/src")),
            Some(&FileGitStatus::Modified)
        );
        assert_eq!(
            dirs.get(&PathBuf::from("crates/quark-ui")),
            Some(&FileGitStatus::Modified)
        );
        assert_eq!(
            dirs.get(&PathBuf::from("crates/quark-core/src")),
            Some(&FileGitStatus::Added)
        );
        assert_eq!(
            dirs.get(&PathBuf::from("crates")),
            Some(&FileGitStatus::Modified)
        );
        assert!(!dirs.contains_key(&PathBuf::from("docs")));
    }
}
