//! File and folder creation, context menu, and drag-and-drop move support in the Files sidebar.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    ClipboardItem, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt as _, Window, div, px,
};
use quark_core::{
    CoreError, CreateEntryKind, FileNode, copy_workspace_entry, create_workspace_entry,
    delete_workspace_entry, move_workspace_entry, rename_workspace_entry, resolve_safe_repo_path,
    validate_move_entry,
};

use crate::chrome::{self, ButtonTone, CONTROL_RADIUS, OVERLAY_RADIUS};
use crate::i18n;
use crate::language::{detect_language, detect_preview_kind};
use crate::theme::{QuarkPalette, color, rgba_color};
use crate::{
    CopyRelativePath, DeleteEntry, NewFile, NewFolder, RenameEntry, RevealInFinder, SidebarView,
};

use super::WorkspaceView;
use super::overlays::OverlayKind;

const CONTEXT_MENU_WIDTH: f32 = 240.0;
const CONTEXT_MENU_MARGIN: f32 = 8.0;

/// Operation staged in the internal file-tree clipboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FileClipboardMode {
    Copy,
    Cut,
}

/// Entry staged by Copy (`Cmd+C`) or Cut (`Cmd+X`) inside the Files tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FileClipboardEntry {
    pub(super) rel_path: PathBuf,
    pub(super) is_dir: bool,
    pub(super) mode: FileClipboardMode,
}

/// Open right-click context menu state in the Files sidebar.
#[derive(Debug, Clone)]
pub(super) struct FileTreeContextMenu {
    pub(super) target_dir: PathBuf,
    pub(super) clicked_entry: Option<(PathBuf, bool)>,
    pub(super) position: Point<Pixels>,
}

/// Active draft for the New File / New Folder modal.
#[derive(Debug, Clone)]
pub(super) struct CreateEntryDraft {
    pub(super) kind: CreateEntryKind,
    pub(super) parent_dir: PathBuf,
    pub(super) error: Option<String>,
}

/// Active draft for the Rename modal.
#[derive(Debug, Clone)]
pub(super) struct RenameEntryDraft {
    pub(super) rel_path: PathBuf,
    pub(super) is_dir: bool,
    pub(super) error: Option<String>,
}

/// Active draft for the Delete confirmation modal.
#[derive(Debug, Clone)]
pub(super) struct DeleteEntryDraft {
    pub(super) rel_path: PathBuf,
    pub(super) is_dir: bool,
    pub(super) error: Option<String>,
}

/// Sub-state owned by [`WorkspaceView`] for file/folder creation, rename, deletion, clipboard, and context menus.
pub(super) struct FileOpsState {
    pub(super) context_menu: Option<FileTreeContextMenu>,
    pub(super) selected_entry: Option<(PathBuf, bool)>,
    pub(super) clipboard: Option<FileClipboardEntry>,
    pub(super) create_draft: Option<CreateEntryDraft>,
    pub(super) create_input: Entity<InputState>,
    pub(super) rename_draft: Option<RenameEntryDraft>,
    pub(super) rename_input: Entity<InputState>,
    pub(super) delete_draft: Option<DeleteEntryDraft>,
    pub(super) delete_confirm_focus: FocusHandle,
}

/// Payload carried while dragging a file or folder inside the Files tree.
#[derive(Clone, Debug)]
pub(super) struct DraggedTreeEntry {
    pub(super) rel_path: PathBuf,
    pub(super) name: String,
    pub(super) is_dir: bool,
}

pub(super) struct DragGhostView {
    name: String,
    is_dir: bool,
    palette: QuarkPalette,
}

impl Render for DragGhostView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let icon = if self.is_dir {
            IconName::Folder
        } else {
            IconName::File
        };
        div()
            .px_2p5()
            .py_1()
            .rounded(px(CONTROL_RADIUS))
            .bg(color(p.bg_elevated))
            .border_1()
            .border_color(rgba_color(p.accent_border))
            .shadow_md()
            .flex()
            .items_center()
            .gap_1p5()
            .text_xs()
            .text_color(color(p.text_primary))
            .child(
                Icon::new(icon)
                    .size(px(13.))
                    .text_color(color(p.accent_brand)),
            )
            .child(self.name.clone())
    }
}

/// Resolves the target directory for a right-click context menu in the Files tree.
///
/// - Right-clicking a directory targets that directory.
/// - Right-clicking a file targets its parent directory (creating a sibling).
/// - Right-clicking empty space targets the repository root (`""`).
pub(super) fn resolve_context_target_dir(node: Option<&FileNode>) -> PathBuf {
    match node {
        Some(n) if n.is_dir => n.path.clone(),
        Some(n) => n
            .path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .to_path_buf(),
        None => PathBuf::new(),
    }
}

/// Resolves the default parent directory for `File -> New File/Folder` menu actions.
pub(super) fn default_create_parent_dir(active_tab_rel: Option<&Path>) -> PathBuf {
    active_tab_rel
        .and_then(Path::parent)
        .unwrap_or_else(|| Path::new(""))
        .to_path_buf()
}

/// Clamps a context menu origin so it stays inside the viewport with a small safety margin.
pub(super) fn clamp_context_menu_position(
    x: f32,
    y: f32,
    menu_w: f32,
    menu_h: f32,
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32) {
    let max_x = (viewport_w - menu_w - CONTEXT_MENU_MARGIN).max(CONTEXT_MENU_MARGIN);
    let max_y = (viewport_h - menu_h - CONTEXT_MENU_MARGIN).max(CONTEXT_MENU_MARGIN);
    (
        x.clamp(CONTEXT_MENU_MARGIN, max_x),
        y.clamp(CONTEXT_MENU_MARGIN, max_y),
    )
}

/// Returns `true` if dragging `source_rel` onto `target_dir_rel` would perform a valid move.
pub(super) fn can_drop_entry(source_rel: &Path, target_dir_rel: &Path) -> bool {
    validate_move_entry(source_rel, target_dir_rel).is_ok_and(|outcome| outcome.moved)
}

/// Remaps `path` if it equals `old_abs` or sits underneath `old_abs`.
pub(super) fn remap_moved_path(path: &Path, old_abs: &Path, new_abs: &Path) -> Option<PathBuf> {
    if path == old_abs {
        Some(new_abs.to_path_buf())
    } else if let Ok(suffix) = path.strip_prefix(old_abs) {
        Some(new_abs.join(suffix))
    } else {
        None
    }
}

/// Remaps expanded directory entries after moving `old_rel` to `new_rel`, and expands
/// `target_dir` (and its ancestors) so the moved entry remains visible.
pub(super) fn remap_expanded_dirs(
    expanded: &HashSet<PathBuf>,
    old_rel: &Path,
    new_rel: &Path,
    target_dir: &Path,
) -> HashSet<PathBuf> {
    let mut updated = HashSet::with_capacity(expanded.len() + 2);
    for dir in expanded {
        if let Some(remapped) = remap_moved_path(dir, old_rel, new_rel) {
            updated.insert(remapped);
        } else {
            updated.insert(dir.clone());
        }
    }
    if !target_dir.as_os_str().is_empty() {
        for anc in target_dir.ancestors() {
            if !anc.as_os_str().is_empty() {
                updated.insert(anc.to_path_buf());
            }
        }
    }
    updated
}

/// Resolves the target entry for keyboard/menu Delete actions.
pub(super) fn resolve_delete_target(
    selected_entry: Option<&(PathBuf, bool)>,
    active_tab_rel: Option<&Path>,
) -> Option<(PathBuf, bool)> {
    if let Some(entry) = selected_entry {
        return Some(entry.clone());
    }
    active_tab_rel.map(|rel| (rel.to_path_buf(), false))
}

/// Returns `true` if `tab_abs` matches `deleted_abs` or resides inside it.
pub(super) fn tab_affected_by_delete(tab_abs: &Path, deleted_abs: &Path) -> bool {
    tab_abs == deleted_abs || tab_abs.starts_with(deleted_abs)
}

/// Removes `deleted_rel` and any expanded descendants from `expanded`.
pub(super) fn prune_expanded_dirs(
    expanded: &HashSet<PathBuf>,
    deleted_rel: &Path,
) -> HashSet<PathBuf> {
    expanded
        .iter()
        .filter(|dir| !tab_affected_by_delete(dir, deleted_rel))
        .cloned()
        .collect()
}

/// Resolves the target directory for a Paste action triggered by keyboard/menu.
pub(super) fn resolve_paste_target_dir(
    selected_entry: Option<&(PathBuf, bool)>,
    active_tab_rel: Option<&Path>,
) -> PathBuf {
    match selected_entry {
        Some((dir, true)) => dir.clone(),
        Some((file, false)) => file.parent().unwrap_or_else(|| Path::new("")).to_path_buf(),
        None => default_create_parent_dir(active_tab_rel),
    }
}

/// Formats a repository-relative path with POSIX `/` separators for clipboard handoff.
pub(super) fn format_relative_posix_path(rel: &Path) -> String {
    rel.to_string_lossy().replace('\\', "/")
}

/// Estimates context menu height for viewport clamping.
pub(super) fn estimated_context_menu_height(has_entry: bool, has_clipboard: bool) -> f32 {
    let mut rows = 3; // New File, New Folder, Reveal in Finder
    if has_entry {
        rows += 5; // Cut, Copy, Copy Relative Path, Rename, Delete
    }
    if has_clipboard {
        rows += 1; // Paste
    }
    36.0 + (rows as f32) * 30.0
}

fn context_menu_item(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    shortcut: Option<&'static str>,
    danger: bool,
    p: QuarkPalette,
) -> gpui_kit::base::ObservedElement<gpui_kit::Stateful<gpui_kit::Div>> {
    let fg = if danger {
        color(p.status_danger)
    } else {
        color(p.text_primary)
    };
    let icon_fg = if danger {
        color(p.status_danger)
    } else {
        color(p.text_muted)
    };
    div()
        .id(id)
        .test_support()
        .aria_label(SharedString::from(label))
        .px_2p5()
        .py_1p5()
        .rounded(px(CONTROL_RADIUS))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .text_xs()
        .text_color(fg)
        .hover(move |s| s.bg(color(p.bg_hover)))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(Icon::new(icon).size(px(13.)).text_color(icon_fg))
                .child(label),
        )
        .when_some(shortcut, |el, key| {
            el.child(div().text_color(color(p.text_muted)).child(key))
        })
}

pub(super) fn drag_ghost_for(entry: &DraggedTreeEntry, palette: QuarkPalette) -> DragGhostView {
    DragGhostView {
        name: entry.name.clone(),
        is_dir: entry.is_dir,
        palette,
    }
}

fn format_target_dir_label(dir: &Path, root_label: &str) -> String {
    if dir.as_os_str().is_empty() {
        root_label.to_owned()
    } else {
        format!("{}/", dir.display())
    }
}

fn localize_fs_error(err: &CoreError, t: &i18n::FileOpsStrings) -> String {
    match err {
        CoreError::InvalidEntryPath(_) => t.err_invalid_path.to_owned(),
        CoreError::EntryAlreadyExists(path) => {
            format!("{} ({})", t.err_already_exists, path.display())
        }
        CoreError::PathEscapesRepo => t.err_escapes_repo.to_owned(),
        CoreError::CannotMoveIntoSelf => t.err_cannot_move_into_self.to_owned(),
        other => other.to_string(),
    }
}

impl WorkspaceView {
    pub(super) fn on_new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        self.trigger_create_from_menu(CreateEntryKind::File, window, cx);
    }

    pub(super) fn on_new_folder(
        &mut self,
        _: &NewFolder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.trigger_create_from_menu(CreateEntryKind::Directory, window, cx);
    }

    fn trigger_create_from_menu(
        &mut self,
        kind: CreateEntryKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_remote() {
            let msg = i18n::strings(self.settings.locale).file_ops.remote_disabled;
            self.shell.status_message = Some(msg.to_owned());
            cx.notify();
            return;
        }
        self.shell.active_view = SidebarView::Files;
        self.shell.sidebar_visible = true;
        let active_rel = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .and_then(|tab| tab.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);
        let parent_dir = default_create_parent_dir(active_rel.as_deref());
        self.open_create_entry_modal(kind, parent_dir, window, cx);
    }

    pub(super) fn open_file_context_menu(
        &mut self,
        target_dir: PathBuf,
        clicked_entry: Option<(PathBuf, bool)>,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if self.is_remote() {
            return;
        }
        self.file_ops.context_menu = Some(FileTreeContextMenu {
            target_dir,
            clicked_entry,
            position,
        });
        cx.notify();
    }

    pub(super) fn on_rename_entry(
        &mut self,
        _: &RenameEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = &i18n::strings(self.settings.locale).file_ops;
        if self.is_remote() {
            self.shell.status_message = Some(t.remote_disabled.to_owned());
            cx.notify();
            return;
        }
        let active_rel = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .and_then(|tab| tab.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);
        let Some((rel, is_dir)) =
            resolve_delete_target(self.file_ops.selected_entry.as_ref(), active_rel.as_deref())
        else {
            self.shell.status_message = Some(t.no_entry_selected_to_rename.to_owned());
            cx.notify();
            return;
        };
        if !self.repo_root.join(&rel).exists() {
            self.file_ops.selected_entry = None;
            self.shell.status_message = Some(t.no_entry_selected_to_rename.to_owned());
            cx.notify();
            return;
        }
        self.open_rename_entry_modal(rel, is_dir, window, cx);
    }

    pub(super) fn open_rename_entry_modal(
        &mut self,
        rel_path: PathBuf,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_remote() {
            let msg = i18n::strings(self.settings.locale).file_ops.remote_disabled;
            self.shell.status_message = Some(msg.to_owned());
            cx.notify();
            return;
        }
        self.file_ops.context_menu = None;
        self.file_ops.create_draft = None;
        self.file_ops.delete_draft = None;
        let current_name = rel_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_owned();
        self.file_ops.rename_draft = Some(RenameEntryDraft {
            rel_path,
            is_dir,
            error: None,
        });
        self.overlays.active = Some(OverlayKind::RenameEntry);
        self.file_ops.rename_input.update(cx, |input, cx| {
            input.set_value(current_name, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn confirm_rename_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.file_ops.rename_draft.clone() else {
            return;
        };
        let new_name = self.file_ops.rename_input.read(cx).value().to_string();
        let t = &i18n::strings(self.settings.locale).file_ops;

        match rename_workspace_entry(&self.repo_root, &draft.rel_path, &new_name) {
            Ok(outcome) => {
                self.file_ops.rename_draft = None;
                self.overlays.active = None;
                if !outcome.moved {
                    cx.notify();
                    return;
                }

                let old_abs = self.repo_root.join(&draft.rel_path);
                let new_abs = self.repo_root.join(&outcome.dest_rel);
                let mut moved_tabs: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
                for (idx, tab) in self.editor.tabs.iter_mut().enumerate() {
                    if let Some(remapped) = remap_moved_path(&tab.abs_path, &old_abs, &new_abs) {
                        let prev = std::mem::replace(&mut tab.abs_path, remapped.clone());
                        if let Some(name) = remapped.file_name().and_then(|n| n.to_str()) {
                            tab.title = name.to_owned();
                        }
                        tab.preview_kind = detect_preview_kind(&remapped);
                        moved_tabs.push((prev, remapped, self.editor.active_tab == Some(idx)));
                    }
                }

                for (prev_abs, new_tab_abs, is_active) in moved_tabs {
                    self.lsp_did_close(&prev_abs, cx);
                    if is_active {
                        let lang = detect_language(&new_tab_abs).map_or("plain", |l| l.id);
                        self.editor.editor_state.update(cx, |editor, cx| {
                            editor.set_highlighter(lang, cx);
                        });
                        let current_text = self.editor.editor_state.read(cx).value().to_string();
                        self.lsp_did_open(&new_tab_abs, lang, &current_text, window, cx);
                    }
                }

                self.shell.expanded_dirs = remap_expanded_dirs(
                    &self.shell.expanded_dirs,
                    &draft.rel_path,
                    &outcome.dest_rel,
                    Path::new(""),
                );
                self.file_ops.selected_entry = Some((outcome.dest_rel.clone(), draft.is_dir));
                self.refresh_repo_and_tree();
                self.shell.status_message = Some(format!(
                    "{} {} → {}",
                    t.status_renamed,
                    draft.rel_path.display(),
                    outcome.dest_rel.display()
                ));
                self.persist_state();
                cx.notify();
            }
            Err(err) => {
                let message = localize_fs_error(&err, t);
                if let Some(active_draft) = &mut self.file_ops.rename_draft {
                    active_draft.error = Some(message);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn on_delete_entry(
        &mut self,
        _: &DeleteEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = &i18n::strings(self.settings.locale).file_ops;
        if self.is_remote() {
            self.shell.status_message = Some(t.remote_disabled.to_owned());
            cx.notify();
            return;
        }
        let active_rel = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .and_then(|tab| tab.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);
        let Some((rel, is_dir)) =
            resolve_delete_target(self.file_ops.selected_entry.as_ref(), active_rel.as_deref())
        else {
            self.shell.status_message = Some(t.no_entry_selected_to_delete.to_owned());
            cx.notify();
            return;
        };
        if !self.repo_root.join(&rel).exists() {
            self.file_ops.selected_entry = None;
            self.shell.status_message = Some(t.no_entry_selected_to_delete.to_owned());
            cx.notify();
            return;
        }
        self.open_delete_confirm_modal(rel, is_dir, window, cx);
    }

    pub(super) fn open_delete_confirm_modal(
        &mut self,
        rel_path: PathBuf,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_remote() {
            let msg = i18n::strings(self.settings.locale).file_ops.remote_disabled;
            self.shell.status_message = Some(msg.to_owned());
            cx.notify();
            return;
        }
        self.file_ops.context_menu = None;
        self.file_ops.create_draft = None;
        self.file_ops.delete_draft = Some(DeleteEntryDraft {
            rel_path,
            is_dir,
            error: None,
        });
        self.overlays.active = Some(OverlayKind::ConfirmDelete);
        self.file_ops.delete_confirm_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn confirm_delete_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.file_ops.delete_draft.clone() else {
            return;
        };
        let t = &i18n::strings(self.settings.locale).file_ops;

        match delete_workspace_entry(&self.repo_root, &draft.rel_path) {
            Ok(deleted_rel) => {
                self.file_ops.delete_draft = None;
                self.overlays.active = None;

                let deleted_abs = self.repo_root.join(&deleted_rel);
                let tabs_to_close: Vec<usize> = self
                    .editor
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, tab)| tab_affected_by_delete(&tab.abs_path, &deleted_abs))
                    .map(|(idx, _)| idx)
                    .collect();
                for idx in tabs_to_close.into_iter().rev() {
                    self.close_tab(idx, window, cx);
                }

                self.shell.expanded_dirs =
                    prune_expanded_dirs(&self.shell.expanded_dirs, &deleted_rel);
                if self
                    .file_ops
                    .selected_entry
                    .as_ref()
                    .is_some_and(|(rel, _)| tab_affected_by_delete(rel, &deleted_rel))
                {
                    self.file_ops.selected_entry = None;
                }
                if self
                    .file_ops
                    .clipboard
                    .as_ref()
                    .is_some_and(|clip| tab_affected_by_delete(&clip.rel_path, &deleted_rel))
                {
                    self.file_ops.clipboard = None;
                }
                self.refresh_repo_and_tree();
                self.shell.status_message =
                    Some(format!("{}: {}", t.status_deleted, deleted_rel.display()));
                self.persist_state();
                cx.notify();
            }
            Err(err) => {
                let message = localize_fs_error(&err, t);
                if let Some(active_draft) = &mut self.file_ops.delete_draft {
                    active_draft.error = Some(message);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn open_create_entry_modal(
        &mut self,
        kind: CreateEntryKind,
        parent_dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_remote() {
            let msg = i18n::strings(self.settings.locale).file_ops.remote_disabled;
            self.shell.status_message = Some(msg.to_owned());
            cx.notify();
            return;
        }
        self.file_ops.context_menu = None;
        self.file_ops.create_draft = Some(CreateEntryDraft {
            kind,
            parent_dir,
            error: None,
        });
        self.overlays.active = Some(OverlayKind::CreateEntry);
        let t = &i18n::strings(self.settings.locale).file_ops;
        let placeholder = match kind {
            CreateEntryKind::File => t.file_name_placeholder,
            CreateEntryKind::Directory => t.folder_name_placeholder,
        };
        self.file_ops.create_input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn confirm_create_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.file_ops.create_draft.clone() else {
            return;
        };
        let raw_name = self.file_ops.create_input.read(cx).value().to_string();
        let t = &i18n::strings(self.settings.locale).file_ops;

        match create_workspace_entry(&self.repo_root, &draft.parent_dir, &raw_name, draft.kind) {
            Ok(created_rel) => {
                self.file_ops.create_draft = None;
                self.overlays.active = None;
                self.shell.active_view = SidebarView::Files;
                self.shell.sidebar_visible = true;

                for anc in created_rel.ancestors().skip(1) {
                    if !anc.as_os_str().is_empty() {
                        self.shell.expanded_dirs.insert(anc.to_path_buf());
                    }
                }
                if draft.kind == CreateEntryKind::Directory && self.shell.modified_only {
                    self.shell.modified_only = false;
                }

                self.refresh_repo_and_tree();

                let status_prefix = match draft.kind {
                    CreateEntryKind::File => {
                        let abs_path = self.repo_root.join(&created_rel);
                        self.open_file_path(&abs_path, window, cx);
                        self.editor.editor_state.update(cx, |editor, cx| {
                            editor.focus(window, cx);
                        });
                        t.status_created_file
                    }
                    CreateEntryKind::Directory => t.status_created_folder,
                };
                self.shell.status_message =
                    Some(format!("{status_prefix}: {}", created_rel.display()));
                self.persist_state();
                cx.notify();
            }
            Err(err) => {
                let message = localize_fs_error(&err, t);
                if let Some(active_draft) = &mut self.file_ops.create_draft {
                    active_draft.error = Some(message);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn move_tree_entry(
        &mut self,
        source_rel: &Path,
        target_dir_rel: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = &i18n::strings(self.settings.locale).file_ops;
        if self.is_remote() {
            self.shell.status_message = Some(t.remote_disabled.to_owned());
            cx.notify();
            return;
        }
        self.file_ops.context_menu = None;

        let outcome = match move_workspace_entry(&self.repo_root, source_rel, target_dir_rel) {
            Ok(outcome) => outcome,
            Err(err) => {
                self.shell.status_message = Some(localize_fs_error(&err, t));
                cx.notify();
                return;
            }
        };

        if !outcome.moved {
            return;
        }

        let old_abs = self.repo_root.join(source_rel);
        let new_abs = self.repo_root.join(&outcome.dest_rel);
        let mut moved_tabs: Vec<(PathBuf, PathBuf, bool)> = Vec::new();
        for (idx, tab) in self.editor.tabs.iter_mut().enumerate() {
            if let Some(remapped) = remap_moved_path(&tab.abs_path, &old_abs, &new_abs) {
                let prev = std::mem::replace(&mut tab.abs_path, remapped.clone());
                if let Some(name) = remapped.file_name().and_then(|n| n.to_str()) {
                    tab.title = name.to_owned();
                }
                moved_tabs.push((prev, remapped, self.editor.active_tab == Some(idx)));
            }
        }

        for (prev_abs, new_tab_abs, is_active) in moved_tabs {
            self.lsp_did_close(&prev_abs, cx);
            if is_active {
                let lang = detect_language(&new_tab_abs).map_or("plain", |l| l.id);
                let current_text = self.editor.editor_state.read(cx).value().to_string();
                self.lsp_did_open(&new_tab_abs, lang, &current_text, window, cx);
            }
        }

        self.shell.expanded_dirs = remap_expanded_dirs(
            &self.shell.expanded_dirs,
            source_rel,
            &outcome.dest_rel,
            target_dir_rel,
        );
        self.refresh_repo_and_tree();
        self.shell.status_message = Some(format!(
            "{} {} → {}",
            t.status_moved,
            source_rel.display(),
            outcome.dest_rel.display()
        ));
        self.persist_state();
        cx.notify();
    }

    pub(super) fn stage_tree_clipboard(
        &mut self,
        rel_path: PathBuf,
        is_dir: bool,
        mode: FileClipboardMode,
        cx: &mut Context<Self>,
    ) {
        let t = &i18n::strings(self.settings.locale).file_ops;
        if self.is_remote() {
            self.shell.status_message = Some(t.remote_disabled.to_owned());
            cx.notify();
            return;
        }
        self.file_ops.context_menu = None;
        let prefix = match mode {
            FileClipboardMode::Copy => t.status_copied_to_clipboard,
            FileClipboardMode::Cut => t.status_cut_to_clipboard,
        };
        self.shell.status_message = Some(format!("{prefix}: {}", rel_path.display()));
        self.file_ops.clipboard = Some(FileClipboardEntry {
            rel_path,
            is_dir,
            mode,
        });
        cx.notify();
    }

    pub(super) fn copy_selected_tree_entry(&mut self, cx: &mut Context<Self>) {
        if let Some((rel, is_dir)) = self.resolve_active_tree_entry() {
            self.stage_tree_clipboard(rel, is_dir, FileClipboardMode::Copy, cx);
        }
    }

    pub(super) fn cut_selected_tree_entry(&mut self, cx: &mut Context<Self>) {
        if let Some((rel, is_dir)) = self.resolve_active_tree_entry() {
            self.stage_tree_clipboard(rel, is_dir, FileClipboardMode::Cut, cx);
        }
    }

    fn resolve_active_tree_entry(&mut self) -> Option<(PathBuf, bool)> {
        let active_rel = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .and_then(|tab| tab.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);
        let (rel, is_dir) =
            resolve_delete_target(self.file_ops.selected_entry.as_ref(), active_rel.as_deref())?;
        if !self.repo_root.join(&rel).exists() {
            self.file_ops.selected_entry = None;
            return None;
        }
        Some((rel, is_dir))
    }

    pub(super) fn paste_into_selected_tree_target(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active_rel = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .and_then(|tab| tab.abs_path.strip_prefix(&self.repo_root).ok())
            .map(Path::to_path_buf);
        let target_dir =
            resolve_paste_target_dir(self.file_ops.selected_entry.as_ref(), active_rel.as_deref());
        self.paste_tree_entry(target_dir, window, cx);
    }

    pub(super) fn paste_tree_entry(
        &mut self,
        target_dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = &i18n::strings(self.settings.locale).file_ops;
        if self.is_remote() {
            self.shell.status_message = Some(t.remote_disabled.to_owned());
            cx.notify();
            return;
        }
        self.file_ops.context_menu = None;
        let Some(clip) = self.file_ops.clipboard.clone() else {
            return;
        };
        if !self.repo_root.join(&clip.rel_path).exists() {
            self.file_ops.clipboard = None;
            cx.notify();
            return;
        }

        match clip.mode {
            FileClipboardMode::Cut => {
                let is_noop =
                    validate_move_entry(&clip.rel_path, &target_dir).is_ok_and(|o| !o.moved);
                self.move_tree_entry(&clip.rel_path, &target_dir, window, cx);
                if is_noop || !self.repo_root.join(&clip.rel_path).exists() {
                    self.file_ops.clipboard = None;
                    cx.notify();
                }
            }
            FileClipboardMode::Copy => {
                match copy_workspace_entry(&self.repo_root, &clip.rel_path, &target_dir) {
                    Ok(dest_rel) => {
                        if !target_dir.as_os_str().is_empty() {
                            for anc in target_dir.ancestors() {
                                if !anc.as_os_str().is_empty() {
                                    self.shell.expanded_dirs.insert(anc.to_path_buf());
                                }
                            }
                        }
                        if clip.is_dir && self.shell.modified_only {
                            self.shell.modified_only = false;
                        }
                        self.file_ops.selected_entry = Some((dest_rel.clone(), clip.is_dir));
                        self.refresh_repo_and_tree();
                        self.shell.status_message = Some(format!(
                            "{} {} → {}",
                            t.status_pasted_copy,
                            clip.rel_path.display(),
                            dest_rel.display()
                        ));
                        self.persist_state();
                        cx.notify();
                    }
                    Err(err) => {
                        self.shell.status_message = Some(localize_fs_error(&err, t));
                        cx.notify();
                    }
                }
            }
        }
    }

    pub(super) fn on_copy_relative_path(
        &mut self,
        _: &CopyRelativePath,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((rel, _)) = self.resolve_active_tree_entry() {
            self.copy_relative_path_entry(&rel, cx);
        }
    }

    pub(super) fn copy_relative_path_entry(&mut self, rel: &Path, cx: &mut Context<Self>) {
        self.file_ops.context_menu = None;
        let formatted = format_relative_posix_path(rel);
        cx.write_to_clipboard(ClipboardItem::new_string(formatted.clone()));
        let prefix = i18n::strings(self.settings.locale)
            .file_ops
            .status_copied_path;
        self.shell.status_message = Some(format!("{prefix}: {formatted}"));
        cx.notify();
    }

    pub(super) fn on_reveal_in_finder(
        &mut self,
        _: &RevealInFinder,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rel = self.resolve_active_tree_entry().map(|(p, _)| p);
        self.reveal_entry_in_finder(rel.as_deref(), cx);
    }

    pub(super) fn reveal_entry_in_finder(
        &mut self,
        target_rel: Option<&Path>,
        cx: &mut Context<Self>,
    ) {
        let t = &i18n::strings(self.settings.locale).file_ops;
        if self.is_remote() {
            self.shell.status_message = Some(t.remote_disabled.to_owned());
            cx.notify();
            return;
        }
        self.file_ops.context_menu = None;
        let is_specific_entry = target_rel.is_some_and(|p| !p.as_os_str().is_empty());
        let safe_abs = if let Some(rel) = target_rel.filter(|p| !p.as_os_str().is_empty()) {
            resolve_safe_repo_path(&self.repo_root, rel)
        } else {
            std::fs::canonicalize(&self.repo_root).ok()
        };
        let Some(safe_abs) = safe_abs else {
            self.shell.status_message = Some(t.err_escapes_repo.to_owned());
            cx.notify();
            return;
        };

        let display_target = target_rel
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| t.repo_root_label.to_owned(), |p| p.display().to_string());
        self.shell.status_message =
            Some(format!("{}: {display_target}", t.status_revealed_in_finder));
        cx.notify();

        // Skip spawning OS Finder windows during isolated black-box E2E tests.
        if cx.try_global::<crate::QuarkEnv>().is_some() {
            return;
        }

        #[cfg(target_os = "macos")]
        {
            let err_label = t.err_reveal_failed.to_owned();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let mut cmd = std::process::Command::new("/usr/bin/open");
                        if is_specific_entry {
                            cmd.arg("-R");
                        }
                        cmd.arg(&safe_abs).status()
                    })
                    .await;
                if !matches!(result, Ok(status) if status.success()) {
                    let _ = this.update(cx, |view, cx| {
                        view.shell.status_message = Some(err_label);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        #[cfg(not(target_os = "macos"))]
        let _ = (is_specific_entry, safe_abs);
    }

    pub(super) fn render_file_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let Some(menu) = &self.file_ops.context_menu else {
            return div().into_any_element();
        };
        let p = self.palette;
        let t = &i18n::strings(self.settings.locale).file_ops;
        let has_clipboard = self.file_ops.clipboard.is_some();
        let viewport = window.viewport_size();
        let menu_height =
            estimated_context_menu_height(menu.clicked_entry.is_some(), has_clipboard);
        let (left, top) = clamp_context_menu_position(
            f32::from(menu.position.x),
            f32::from(menu.position.y),
            CONTEXT_MENU_WIDTH,
            menu_height,
            f32::from(viewport.width),
            f32::from(viewport.height),
        );
        let target_label = format_target_dir_label(&menu.target_dir, t.repo_root_label);
        let target_for_file = menu.target_dir.clone();
        let target_for_folder = menu.target_dir.clone();
        let target_for_paste = menu.target_dir.clone();
        let clicked_entry = menu.clicked_entry.clone();
        let has_entry = clicked_entry.is_some();

        div()
            .id("file-context-menu-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _: &MouseDownEvent, _, cx| {
                    view.file_ops.context_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|view, _: &MouseDownEvent, _, cx| {
                    view.file_ops.context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("file-context-menu")
                    .test_support()
                    .aria_label(SharedString::from(target_label.clone()))
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(CONTEXT_MENU_WIDTH))
                    .p_1()
                    .rounded(px(OVERLAY_RADIUS))
                    .bg(color(p.bg_elevated))
                    .border_1()
                    .border_color(color(p.border_strong))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px_2p5()
                            .py_1()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .truncate()
                            .child(target_label),
                    )
                    .child(div().h(px(1.)).w_full().bg(color(p.border_subtle)))
                    .child(
                        context_menu_item(
                            "context-menu-new-file",
                            IconName::FilePlus,
                            t.new_file,
                            Some("⌘N"),
                            false,
                            p,
                        )
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                view.open_create_entry_modal(
                                    CreateEntryKind::File,
                                    target_for_file.clone(),
                                    window,
                                    cx,
                                );
                            },
                        )),
                    )
                    .child(
                        context_menu_item(
                            "context-menu-new-folder",
                            IconName::FolderPlus,
                            t.new_folder,
                            Some("⌥⌘N"),
                            false,
                            p,
                        )
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                view.open_create_entry_modal(
                                    CreateEntryKind::Directory,
                                    target_for_folder.clone(),
                                    window,
                                    cx,
                                );
                            },
                        )),
                    )
                    .when(has_entry || has_clipboard, |el| {
                        el.child(div().h(px(1.)).w_full().bg(color(p.border_subtle)))
                    })
                    .when_some(clicked_entry.clone(), |el, (entry_path, entry_is_dir)| {
                        let copy_path = entry_path.clone();
                        el.child(
                            context_menu_item(
                                "context-menu-cut",
                                IconName::Scissors,
                                t.cut_entry,
                                Some("⌘X"),
                                false,
                                p,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.stage_tree_clipboard(
                                        entry_path.clone(),
                                        entry_is_dir,
                                        FileClipboardMode::Cut,
                                        cx,
                                    );
                                },
                            )),
                        )
                        .child(
                            context_menu_item(
                                "context-menu-copy",
                                IconName::Copy,
                                t.copy_entry,
                                Some("⌘C"),
                                false,
                                p,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.stage_tree_clipboard(
                                        copy_path.clone(),
                                        entry_is_dir,
                                        FileClipboardMode::Copy,
                                        cx,
                                    );
                                },
                            )),
                        )
                    })
                    .when(has_clipboard, |el| {
                        el.child(
                            context_menu_item(
                                "context-menu-paste",
                                IconName::ClipboardPaste,
                                t.paste_entry,
                                Some("⌘V"),
                                false,
                                p,
                            )
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.paste_tree_entry(target_for_paste.clone(), window, cx);
                                },
                            )),
                        )
                    })
                    .child(div().h(px(1.)).w_full().bg(color(p.border_subtle)))
                    .when_some(clicked_entry.clone(), |el, (entry_path, _)| {
                        el.child(
                            context_menu_item(
                                "context-menu-copy-path",
                                IconName::ClipboardCopy,
                                t.copy_relative_path,
                                Some("⌥⌘C"),
                                false,
                                p,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.copy_relative_path_entry(&entry_path, cx);
                                },
                            )),
                        )
                    })
                    .child({
                        let reveal_rel = clicked_entry.as_ref().map(|(path, _)| path.clone());
                        context_menu_item(
                            "context-menu-reveal",
                            IconName::ExternalLink,
                            t.reveal_in_finder,
                            Some("⌥⌘R"),
                            false,
                            p,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.reveal_entry_in_finder(reveal_rel.as_deref(), cx);
                        }))
                    })
                    .when_some(clicked_entry, |el, (del_path, del_is_dir)| {
                        let ren_path = del_path.clone();
                        el.child(div().h(px(1.)).w_full().bg(color(p.border_subtle)))
                            .child(
                                context_menu_item(
                                    "context-menu-rename",
                                    IconName::Pencil,
                                    t.rename_entry,
                                    Some("F2"),
                                    false,
                                    p,
                                )
                                .on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        view.open_rename_entry_modal(
                                            ren_path.clone(),
                                            del_is_dir,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                            .child(
                                context_menu_item(
                                    "context-menu-delete",
                                    IconName::Trash,
                                    t.delete_entry,
                                    Some("⌘⌫"),
                                    true,
                                    p,
                                )
                                .on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        view.open_delete_confirm_modal(
                                            del_path.clone(),
                                            del_is_dir,
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_create_entry_modal(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let Some(draft) = &self.file_ops.create_draft else {
            return div().into_any_element();
        };
        let p = self.palette;
        let t = &i18n::strings(self.settings.locale).file_ops;
        let (title, icon) = match draft.kind {
            CreateEntryKind::File => (t.create_file_title, IconName::File),
            CreateEntryKind::Directory => (t.create_folder_title, IconName::Folder),
        };
        let target_label = format_target_dir_label(&draft.parent_dir, t.repo_root_label);

        chrome::overlay_card("create-entry-modal", p, 460.)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px_3p5()
                    .py_2p5()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(
                                Icon::new(icon)
                                    .size(px(15.))
                                    .text_color(color(p.accent_brand)),
                            )
                            .child(title),
                    )
                    .child(
                        div()
                            .max_w(px(240.))
                            .truncate()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(format!("{}: {target_label}", t.target_location_label)),
                    ),
            )
            .child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Input::new(&self.file_ops.create_input).id("create-entry-input"))
                    .when_some(draft.error.clone(), |el, err_msg| {
                        el.child(
                            div()
                                .id("create-entry-error")
                                .test_support()
                                .aria_label(SharedString::from(err_msg.clone()))
                                .text_xs()
                                .text_color(color(p.status_danger))
                                .child(err_msg),
                        )
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .bg(color(p.bg_surface))
                    .border_t_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        chrome::button("create-entry-cancel", p, ButtonTone::Ghost)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.file_ops.create_draft = None;
                                view.overlays.active = None;
                                cx.notify();
                            }))
                            .child(t.cancel_btn),
                    )
                    .child(
                        chrome::button("create-entry-confirm", p, ButtonTone::Primary)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.confirm_create_entry(window, cx);
                            }))
                            .child(t.create_btn),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_delete_confirm_modal(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let Some(draft) = &self.file_ops.delete_draft else {
            return div().into_any_element();
        };
        let p = self.palette;
        let t = &i18n::strings(self.settings.locale).file_ops;
        let (title, warning) = if draft.is_dir {
            (t.delete_folder_title, t.delete_folder_warning)
        } else {
            (t.delete_file_title, t.delete_file_warning)
        };

        chrome::overlay_card("delete-entry-modal", p, 440.)
            .track_focus(&self.file_ops.delete_confirm_focus)
            .on_click(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|view, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "enter" {
                    view.confirm_delete_entry(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .px_3p5()
                    .py_2p5()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(color(p.text_primary))
                    .child(
                        Icon::new(IconName::Trash)
                            .size(px(15.))
                            .text_color(color(p.status_danger)),
                    )
                    .child(title),
            )
            .child(
                div()
                    .p_3p5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .px_2p5()
                            .py_1p5()
                            .rounded(px(CONTROL_RADIUS))
                            .bg(color(p.bg_surface))
                            .border_1()
                            .border_color(color(p.border_subtle))
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(color(p.text_primary))
                            .truncate()
                            .child(draft.rel_path.display().to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(p.text_secondary))
                            .child(warning),
                    )
                    .when_some(draft.error.clone(), |el, err_msg| {
                        el.child(
                            div()
                                .id("delete-entry-error")
                                .test_support()
                                .aria_label(SharedString::from(err_msg.clone()))
                                .text_xs()
                                .text_color(color(p.status_danger))
                                .child(err_msg),
                        )
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .bg(color(p.bg_surface))
                    .border_t_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        chrome::button("delete-entry-cancel", p, ButtonTone::Ghost)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.file_ops.delete_draft = None;
                                view.overlays.active = None;
                                cx.notify();
                            }))
                            .child(t.cancel_btn),
                    )
                    .child(
                        chrome::button("delete-entry-confirm", p, ButtonTone::Danger)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.confirm_delete_entry(window, cx);
                            }))
                            .child(t.delete_btn),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_rename_entry_modal(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let Some(draft) = &self.file_ops.rename_draft else {
            return div().into_any_element();
        };
        let p = self.palette;
        let t = &i18n::strings(self.settings.locale).file_ops;
        let title = if draft.is_dir {
            t.rename_folder_title
        } else {
            t.rename_file_title
        };
        let parent_dir = draft.rel_path.parent().unwrap_or_else(|| Path::new(""));
        let target_label = format_target_dir_label(parent_dir, t.repo_root_label);

        chrome::overlay_card("rename-entry-modal", p, 460.)
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px_3p5()
                    .py_2p5()
                    .border_b_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(color(p.text_primary))
                            .child(
                                Icon::new(IconName::Pencil)
                                    .size(px(15.))
                                    .text_color(color(p.accent_brand)),
                            )
                            .child(title),
                    )
                    .child(
                        div()
                            .max_w(px(240.))
                            .truncate()
                            .text_xs()
                            .text_color(color(p.text_muted))
                            .child(format!("{}: {target_label}", t.target_location_label)),
                    ),
            )
            .child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Input::new(&self.file_ops.rename_input).id("rename-entry-input"))
                    .when_some(draft.error.clone(), |el, err_msg| {
                        el.child(
                            div()
                                .id("rename-entry-error")
                                .test_support()
                                .aria_label(SharedString::from(err_msg.clone()))
                                .text_xs()
                                .text_color(color(p.status_danger))
                                .child(err_msg),
                        )
                    }),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .bg(color(p.bg_surface))
                    .border_t_1()
                    .border_color(color(p.border_subtle))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        chrome::button("rename-entry-cancel", p, ButtonTone::Ghost)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.file_ops.rename_draft = None;
                                view.overlays.active = None;
                                cx.notify();
                            }))
                            .child(t.cancel_btn),
                    )
                    .child(
                        chrome::button("rename-entry-confirm", p, ButtonTone::Primary)
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.confirm_rename_entry(window, cx);
                            }))
                            .child(t.rename_btn),
                    ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    use quark_core::FileNode;

    use super::{
        can_drop_entry, clamp_context_menu_position, default_create_parent_dir,
        estimated_context_menu_height, format_relative_posix_path, prune_expanded_dirs,
        remap_expanded_dirs, remap_moved_path, resolve_context_target_dir, resolve_delete_target,
        resolve_paste_target_dir, tab_affected_by_delete,
    };

    fn make_node(path: &str, is_dir: bool) -> FileNode {
        FileNode {
            path: PathBuf::from(path),
            name: Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            is_dir,
            depth: 0,
            git_status: None,
            is_ignored: false,
        }
    }

    #[test]
    fn resolves_context_target_dir_for_folder_file_and_empty_area() {
        let dir = make_node("src/utils", true);
        let file = make_node("src/utils/mod.rs", false);
        let root_file = make_node("README.md", false);

        assert_eq!(
            resolve_context_target_dir(Some(&dir)),
            PathBuf::from("src/utils")
        );
        assert_eq!(
            resolve_context_target_dir(Some(&file)),
            PathBuf::from("src/utils")
        );
        assert_eq!(
            resolve_context_target_dir(Some(&root_file)),
            PathBuf::from("")
        );
        assert_eq!(resolve_context_target_dir(None), PathBuf::from(""));
    }

    #[test]
    fn resolves_default_create_parent_dir_from_active_tab() {
        assert_eq!(
            default_create_parent_dir(Some(Path::new("crates/quark-core/src/lib.rs"))),
            PathBuf::from("crates/quark-core/src")
        );
        assert_eq!(
            default_create_parent_dir(Some(Path::new("Cargo.toml"))),
            PathBuf::from("")
        );
        assert_eq!(default_create_parent_dir(None), PathBuf::from(""));
    }

    #[test]
    fn clamps_context_menu_position_within_viewport() {
        assert_eq!(
            clamp_context_menu_position(1250.0, 780.0, 210.0, 104.0, 1280.0, 820.0),
            (1062.0, 708.0)
        );
        assert_eq!(
            clamp_context_menu_position(-10.0, 2.0, 210.0, 104.0, 1280.0, 820.0),
            (8.0, 8.0)
        );
        assert_eq!(
            clamp_context_menu_position(120.0, 200.0, 210.0, 104.0, 1280.0, 820.0),
            (120.0, 200.0)
        );
    }

    #[test]
    fn validates_drag_and_drop_targets() {
        assert!(can_drop_entry(Path::new("README.md"), Path::new("src")));
        assert!(can_drop_entry(Path::new("src/main.rs"), Path::new("")));
        assert!(can_drop_entry(Path::new("alpha"), Path::new("beta")));
        assert!(!can_drop_entry(Path::new("alpha"), Path::new("alpha")));
        assert!(!can_drop_entry(
            Path::new("alpha"),
            Path::new("alpha/nested")
        ));
        assert!(!can_drop_entry(Path::new("src/main.rs"), Path::new("src")));
        assert!(!can_drop_entry(Path::new("README.md"), Path::new("")));
    }

    #[test]
    fn remaps_moved_paths_and_expanded_dirs() {
        assert_eq!(
            remap_moved_path(
                Path::new("/repo/alpha/file.rs"),
                Path::new("/repo/alpha"),
                Path::new("/repo/beta/alpha")
            ),
            Some(PathBuf::from("/repo/beta/alpha/file.rs"))
        );
        assert_eq!(
            remap_moved_path(
                Path::new("/repo/README.md"),
                Path::new("/repo/alpha"),
                Path::new("/repo/beta/alpha")
            ),
            None
        );

        let mut expanded = HashSet::new();
        expanded.insert(PathBuf::from("alpha"));
        expanded.insert(PathBuf::from("alpha/sub"));
        expanded.insert(PathBuf::from("other"));

        let next = remap_expanded_dirs(
            &expanded,
            Path::new("alpha"),
            Path::new("beta/alpha"),
            Path::new("beta"),
        );
        assert!(next.contains(&PathBuf::from("beta")));
        assert!(next.contains(&PathBuf::from("beta/alpha")));
        assert!(next.contains(&PathBuf::from("beta/alpha/sub")));
        assert!(next.contains(&PathBuf::from("other")));
        assert!(!next.contains(&PathBuf::from("alpha")));
    }

    #[test]
    fn resolves_delete_targets_and_prunes_expanded_dirs() {
        let selected_dir = (PathBuf::from("src"), true);
        assert_eq!(
            resolve_delete_target(Some(&selected_dir), Some(Path::new("README.md"))),
            Some((PathBuf::from("src"), true))
        );
        assert_eq!(
            resolve_delete_target(None, Some(Path::new("README.md"))),
            Some((PathBuf::from("README.md"), false))
        );
        assert_eq!(resolve_delete_target(None, None), None);

        assert!(tab_affected_by_delete(
            Path::new("/repo/src/lib.rs"),
            Path::new("/repo/src")
        ));
        assert!(tab_affected_by_delete(
            Path::new("/repo/README.md"),
            Path::new("/repo/README.md")
        ));
        assert!(!tab_affected_by_delete(
            Path::new("/repo/src2/lib.rs"),
            Path::new("/repo/src")
        ));

        let mut expanded = HashSet::new();
        expanded.insert(PathBuf::from("src"));
        expanded.insert(PathBuf::from("src/sub"));
        expanded.insert(PathBuf::from("docs"));
        let pruned = prune_expanded_dirs(&expanded, Path::new("src"));
        assert_eq!(pruned.len(), 1);
        assert!(pruned.contains(&PathBuf::from("docs")));
    }

    #[test]
    fn resolves_paste_targets_posix_paths_and_menu_heights() {
        let dir = (PathBuf::from("src"), true);
        let file = (PathBuf::from("src/lib.rs"), false);
        assert_eq!(
            resolve_paste_target_dir(Some(&dir), None),
            PathBuf::from("src")
        );
        assert_eq!(
            resolve_paste_target_dir(Some(&file), None),
            PathBuf::from("src")
        );
        assert_eq!(
            resolve_paste_target_dir(None, Some(Path::new("docs/guide.md"))),
            PathBuf::from("docs")
        );
        assert_eq!(
            format_relative_posix_path(Path::new("crates/quark-core/src/lib.rs")),
            "crates/quark-core/src/lib.rs"
        );
        assert!(
            estimated_context_menu_height(true, true) > estimated_context_menu_height(true, false)
        );
        assert!(
            estimated_context_menu_height(true, false)
                > estimated_context_menu_height(false, false)
        );
    }
}
