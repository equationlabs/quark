//! Lightweight LSP workspace state, editor providers, diagnostics sync, and navigation actions.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use gpui_kit::component::input::{DefinitionProvider, HoverProvider, Position, Rope, RopeExt as _};
use gpui_kit::{App, Context, Task, Window};
use lsp_types::{Diagnostic, DiagnosticSeverity, Hover, LocationLink};
use quark_lsp::{LspManager, find_symbol_definitions, uri_to_path};

use crate::{NavigateBack, NextDiagnostic, PrevDiagnostic, SharedLspLauncher, SidebarView};

use super::WorkspaceView;

const DID_CHANGE_DEBOUNCE: Duration = Duration::from_millis(250);
const MAX_BACK_STACK_LEN: usize = 50;

/// Saved cursor location for *Navigate Back* (`Ctrl+-`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct NavigationLocation {
    pub(super) path: PathBuf,
    pub(super) line: u32,
    pub(super) character: u32,
}

/// Per-workspace LSP state owned by [`WorkspaceView`].
pub(super) struct LspWorkspaceState {
    pub(super) repo_root: PathBuf,
    pub(super) is_remote: bool,
    pub(super) manager: Option<Arc<LspManager<SharedLspLauncher>>>,
    pub(super) active_file: Arc<Mutex<Option<PathBuf>>>,
    pub(super) pending_change_path: Option<PathBuf>,
    pub(super) pending_change_deadline: Option<Instant>,
    pub(super) back_stack: Vec<NavigationLocation>,
    pub(super) active_diagnostics: Vec<Diagnostic>,
    pub(super) active_server_name: Option<String>,
    pub(super) error_count: usize,
    pub(super) warning_count: usize,
}

impl LspWorkspaceState {
    pub(super) fn new(
        repo_root: &Path,
        is_remote: bool,
        launcher: Option<SharedLspLauncher>,
    ) -> Self {
        let manager = if is_remote {
            None
        } else {
            launcher.and_then(|l| {
                LspManager::with_launcher(repo_root.to_path_buf(), l)
                    .ok()
                    .map(Arc::new)
            })
        };
        Self {
            repo_root: repo_root.to_path_buf(),
            is_remote,
            manager,
            active_file: Arc::new(Mutex::new(None)),
            pending_change_path: None,
            pending_change_deadline: None,
            back_stack: Vec::new(),
            active_diagnostics: Vec::new(),
            active_server_name: None,
            error_count: 0,
            warning_count: 0,
        }
    }

    pub(super) fn set_active_file(&self, path: Option<PathBuf>) {
        if let Ok(mut slot) = self.active_file.lock() {
            *slot = path;
        }
    }
}

struct QuarkDefinitionProvider {
    repo_root: PathBuf,
    manager: Option<Arc<LspManager<SharedLspLauncher>>>,
    active_file: Arc<Mutex<Option<PathBuf>>>,
}

impl DefinitionProvider for QuarkDefinitionProvider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let path = self.active_file.lock().ok().and_then(|slot| slot.clone());
        let Some(path) = path else {
            return Task::ready(Ok(Vec::new()));
        };
        let position = text.offset_to_position(offset);
        let source = text.to_string();
        let repo_root = self.repo_root.clone();
        let manager = self.manager.clone();
        cx.background_executor().spawn(async move {
            if let Some(m) = manager
                && let Ok(links) = m.definition(&path, position)
                && !links.is_empty()
            {
                return Ok(links);
            }
            Ok(find_symbol_definitions(
                &repo_root, &path, &source, position,
            ))
        })
    }
}

struct QuarkHoverProvider {
    manager: Arc<LspManager<SharedLspLauncher>>,
    active_file: Arc<Mutex<Option<PathBuf>>>,
}

impl HoverProvider for QuarkHoverProvider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let path = self.active_file.lock().ok().and_then(|slot| slot.clone());
        let Some(path) = path else {
            return Task::ready(Ok(None));
        };
        let position = text.offset_to_position(offset);
        let manager = Arc::clone(&self.manager);
        cx.background_executor().spawn(async move {
            manager
                .hover(&path, position)
                .map_err(|err| anyhow::anyhow!("{err}"))
        })
    }
}

/// Counts `(errors, warnings)` across a slice of LSP diagnostics.
pub(super) fn count_diagnostics(diagnostics: &[Diagnostic]) -> (usize, usize) {
    let mut errors = 0usize;
    let mut warnings = 0usize;
    for diag in diagnostics {
        match diag.severity {
            Some(DiagnosticSeverity::ERROR) => errors += 1,
            Some(DiagnosticSeverity::WARNING) => warnings += 1,
            _ => {}
        }
    }
    (errors, warnings)
}

/// Selects the next or previous diagnostic position relative to `cursor`.
pub(super) fn select_adjacent_diagnostic(
    diagnostics: &[Diagnostic],
    cursor: Position,
    forward: bool,
) -> Option<Position> {
    if diagnostics.is_empty() {
        return None;
    }
    if forward {
        diagnostics
            .iter()
            .map(|d| d.range.start)
            .find(|pos| (pos.line, pos.character) > (cursor.line, cursor.character))
            .or_else(|| diagnostics.first().map(|d| d.range.start))
    } else {
        diagnostics
            .iter()
            .rev()
            .map(|d| d.range.start)
            .find(|pos| (pos.line, pos.character) < (cursor.line, cursor.character))
            .or_else(|| diagnostics.last().map(|d| d.range.start))
    }
}

impl WorkspaceView {
    pub(super) fn attach_lsp_providers(&self, cx: &mut Context<Self>) {
        if self.lsp.is_remote {
            return;
        }
        let repo_root = self.lsp.repo_root.clone();
        let manager = self.lsp.manager.clone();
        let active_file = Arc::clone(&self.lsp.active_file);
        let weak_view = cx.entity().downgrade();

        self.editor.editor_state.update(cx, |editor, _cx| {
            let lsp = editor.lsp_mut();
            lsp.definition_provider = Some(Rc::new(QuarkDefinitionProvider {
                repo_root,
                manager: manager.clone(),
                active_file: Arc::clone(&active_file),
            }));
            if let Some(manager) = manager {
                lsp.hover_provider = Some(Rc::new(QuarkHoverProvider {
                    manager,
                    active_file,
                }));
            }
            lsp.show_document = Some(Rc::new(move |params, window, cx| {
                if params.external == Some(true) {
                    return false;
                }
                let Some(target_path) = uri_to_path(&params.uri) else {
                    return false;
                };
                let selection = params.selection;
                let weak = weak_view.clone();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |view, cx| {
                        view.handle_lsp_show_document(&target_path, selection, window, cx);
                    });
                });
                true
            }));
        });
    }

    pub(super) fn handle_lsp_show_document(
        &mut self,
        target_path: &Path,
        selection: Option<lsp_types::Range>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_path = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .map(|tab| tab.abs_path.clone());
        let cursor = self.editor.editor_state.read(cx).cursor_position();

        let Some(safe_path) = self.resolve_allowed_editor_path(target_path) else {
            let msg = crate::i18n::strings(self.settings.locale)
                .shell
                .lsp_outside_repo;
            self.shell.status_message = Some(format!("{msg}: {}", target_path.display()));
            cx.notify();
            return;
        };

        if let Some(prev_path) = current_path {
            if self.lsp.back_stack.len() >= MAX_BACK_STACK_LEN {
                self.lsp.back_stack.remove(0);
            }
            self.lsp.back_stack.push(NavigationLocation {
                path: prev_path,
                line: cursor.line,
                character: cursor.character,
            });
        }

        self.shell.active_view = SidebarView::Files;
        self.open_file_path(&safe_path, window, cx);
        if let Some(range) = selection {
            self.editor.editor_state.update(cx, |editor, cx| {
                editor.set_cursor_position(range.start, window, cx);
            });
        }
        cx.notify();
    }

    pub(super) fn lsp_did_open(
        &mut self,
        path: &Path,
        tree_sitter_lang_id: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lsp.set_active_file(Some(path.to_path_buf()));
        let Some(manager) = self.lsp.manager.clone() else {
            return;
        };
        let path_buf = path.to_path_buf();
        let lang_id = tree_sitter_lang_id.to_owned();
        let text_owned = text.to_owned();
        self.lsp.active_server_name = manager.active_server_name_for_path(path);
        self.sync_active_diagnostics(cx);

        cx.spawn_in(window, async move |this, cx| {
            let path_for_task = path_buf.clone();
            let result = cx
                .background_executor()
                .spawn(async move { manager.did_open(&path_for_task, &lang_id, &text_owned) })
                .await;
            if let Ok(server_name) = result {
                let _ = this.update(cx, |view, cx| {
                    let active_matches = view
                        .editor
                        .active_tab
                        .and_then(|idx| view.editor.tabs.get(idx))
                        .is_some_and(|tab| tab.abs_path == path_buf);
                    if active_matches {
                        view.lsp.active_server_name = server_name;
                        view.sync_active_diagnostics(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn lsp_schedule_did_change(&mut self, cx: &mut Context<Self>) {
        if self.lsp.manager.is_none() {
            return;
        }
        let Some(path) = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .map(|tab| tab.abs_path.clone())
        else {
            return;
        };
        self.lsp.pending_change_path = Some(path);
        self.lsp.pending_change_deadline = Some(Instant::now() + DID_CHANGE_DEBOUNCE);
        let _ = cx;
    }

    pub(super) fn lsp_flush_pending_change(&mut self, cx: &Context<Self>) {
        let Some(path) = self.lsp.pending_change_path.take() else {
            return;
        };
        self.lsp.pending_change_deadline = None;
        let Some(manager) = self.lsp.manager.clone() else {
            return;
        };
        let active_matches = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .is_some_and(|tab| tab.abs_path == path);
        if !active_matches {
            return;
        }
        let text = self.editor.editor_state.read(cx).value().to_string();
        cx.background_executor()
            .spawn(async move {
                let _ = manager.did_change(&path, &text);
            })
            .detach();
    }

    pub(super) fn lsp_did_save(&mut self, path: &Path, text: &str, cx: &Context<Self>) {
        self.lsp.pending_change_path = None;
        self.lsp.pending_change_deadline = None;
        let Some(manager) = self.lsp.manager.clone() else {
            return;
        };
        let path = path.to_path_buf();
        let text = text.to_owned();
        cx.background_executor()
            .spawn(async move {
                let _ = manager.did_save(&path, &text);
            })
            .detach();
    }

    pub(super) fn lsp_did_close(&mut self, path: &Path, cx: &Context<Self>) {
        if self.lsp.pending_change_path.as_deref() == Some(path) {
            self.lsp.pending_change_path = None;
            self.lsp.pending_change_deadline = None;
        }
        let Some(manager) = self.lsp.manager.clone() else {
            return;
        };
        let path = path.to_path_buf();
        cx.background_executor()
            .spawn(async move {
                let _ = manager.did_close(&path);
            })
            .detach();
    }

    pub(super) fn lsp_clear_active(&mut self, cx: &mut Context<Self>) {
        self.lsp.set_active_file(None);
        self.lsp.active_server_name = None;
        self.lsp.active_diagnostics.clear();
        self.lsp.error_count = 0;
        self.lsp.warning_count = 0;
        self.editor.editor_state.update(cx, |editor, cx| {
            let text = editor.text().clone();
            if let Some(diags) = editor.diagnostics_mut() {
                diags.reset(&text);
            }
            cx.notify();
        });
    }

    pub(super) fn poll_lsp(&mut self, cx: &mut Context<Self>) {
        if let Some(deadline) = self.lsp.pending_change_deadline
            && Instant::now() >= deadline
        {
            self.lsp_flush_pending_change(cx);
        }

        let Some(manager) = self.lsp.manager.clone() else {
            return;
        };
        let updates = manager.drain_updates();
        if updates.is_empty() {
            return;
        }
        let active_path = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .map(|tab| tab.abs_path.clone());
        if let Some(path) = active_path
            && updates.iter().any(|u| u.path == path)
        {
            self.lsp.active_server_name = manager.active_server_name_for_path(&path);
            self.sync_active_diagnostics(cx);
            cx.notify();
        }
    }

    pub(super) fn sync_active_diagnostics(&mut self, cx: &mut Context<Self>) {
        let Some(manager) = &self.lsp.manager else {
            return;
        };
        let Some(path) = self
            .editor
            .active_tab
            .and_then(|idx| self.editor.tabs.get(idx))
            .map(|tab| tab.abs_path.clone())
        else {
            self.lsp.active_diagnostics.clear();
            self.lsp.error_count = 0;
            self.lsp.warning_count = 0;
            return;
        };

        let mut diagnostics = manager.diagnostics_for_path(&path);
        diagnostics.sort_by_key(|d| (d.range.start.line, d.range.start.character));
        let (errors, warnings) = count_diagnostics(&diagnostics);
        self.lsp.error_count = errors;
        self.lsp.warning_count = warnings;
        self.lsp.active_diagnostics = diagnostics.clone();

        self.editor.editor_state.update(cx, |editor, cx| {
            let text = editor.text().clone();
            if let Some(set) = editor.diagnostics_mut() {
                set.reset(&text);
                set.extend(diagnostics);
            }
            cx.notify();
        });
    }

    pub(super) fn shutdown_lsp(&self) {
        if let Some(manager) = self.lsp.manager.clone() {
            let _ = thread::Builder::new()
                .name("quark-lsp-shutdown".to_owned())
                .spawn(move || {
                    manager.shutdown_all();
                });
        }
    }

    pub(super) fn on_navigate_back(
        &mut self,
        _: &NavigateBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(loc) = self.lsp.back_stack.pop() else {
            return;
        };
        if let Some(safe_path) = self.resolve_allowed_editor_path(&loc.path) {
            self.shell.active_view = SidebarView::Files;
            self.open_file_path(&safe_path, window, cx);
            let target = Position::new(loc.line, loc.character);
            self.editor.editor_state.update(cx, |editor, cx| {
                editor.set_cursor_position(target, window, cx);
            });
            cx.notify();
        }
    }

    pub(super) fn on_next_diagnostic(
        &mut self,
        _: &NextDiagnostic,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_diagnostic(true, window, cx);
    }

    pub(super) fn on_prev_diagnostic(
        &mut self,
        _: &PrevDiagnostic,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_diagnostic(false, window, cx);
    }

    fn jump_diagnostic(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let cursor = self.editor.editor_state.read(cx).cursor_position();
        let Some(target) =
            select_adjacent_diagnostic(&self.lsp.active_diagnostics, cursor, forward)
        else {
            self.shell.status_message = Some(
                crate::i18n::strings(self.settings.locale)
                    .shell
                    .lsp_no_diagnostics
                    .to_owned(),
            );
            cx.notify();
            return;
        };
        self.shell.active_view = SidebarView::Files;
        self.editor.editor_state.update(cx, |editor, cx| {
            editor.set_cursor_position(target, window, cx);
        });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::input::Position;
    use lsp_types::{Diagnostic, DiagnosticSeverity, Range};

    use super::{count_diagnostics, select_adjacent_diagnostic};

    fn make_diag(line: u32, ch: u32, severity: DiagnosticSeverity) -> Diagnostic {
        Diagnostic {
            range: Range::new(Position::new(line, ch), Position::new(line, ch + 4)),
            severity: Some(severity),
            ..Default::default()
        }
    }

    #[test]
    fn counts_errors_and_warnings() {
        let list = vec![
            make_diag(1, 0, DiagnosticSeverity::ERROR),
            make_diag(2, 0, DiagnosticSeverity::WARNING),
            make_diag(3, 0, DiagnosticSeverity::INFORMATION),
            make_diag(4, 0, DiagnosticSeverity::ERROR),
        ];
        assert_eq!(count_diagnostics(&list), (2, 1));
    }

    #[test]
    fn selects_adjacent_diagnostic_wrapping_both_directions() {
        let list = vec![
            make_diag(2, 0, DiagnosticSeverity::ERROR),
            make_diag(5, 4, DiagnosticSeverity::WARNING),
        ];
        assert_eq!(
            select_adjacent_diagnostic(&list, Position::new(0, 0), true),
            Some(Position::new(2, 0))
        );
        assert_eq!(
            select_adjacent_diagnostic(&list, Position::new(2, 0), true),
            Some(Position::new(5, 4))
        );
        assert_eq!(
            select_adjacent_diagnostic(&list, Position::new(9, 0), true),
            Some(Position::new(2, 0))
        );
        assert_eq!(
            select_adjacent_diagnostic(&list, Position::new(0, 0), false),
            Some(Position::new(5, 4))
        );
        assert_eq!(
            select_adjacent_diagnostic(&[], Position::new(0, 0), true),
            None
        );
    }
}
