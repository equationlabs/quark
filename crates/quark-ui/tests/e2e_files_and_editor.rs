//! Black-box E2E regression tests for Files view, Tree-sitter Editor, Markdown preview,
//! zoom/sidebar shortcuts, rollback, and workspace state persistence.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_core::{WorkspaceState, workspace_state_dir};
use quark_ui::LaunchConfig;

use common::{IsolatedEnv, TempGitRepo, open_workspace, render_frame};

#[gpui_kit::test]
fn files_tree_filter_tabs_markdown_preview_zoom_and_state_persistence(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.write_file("README.md", "# Quark Demo\n\nModified markdown content.\n");
    env.install(cx);

    let window_handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    // Switch to Files view via the top mode switcher.
    cx.update_window(window_handle, |_, window, cx| {
        window.click("mode-files", cx);
        assert!(window.find("modified-only-toggle").visible());
    })
    .unwrap();

    // Toggle "Modified" filter: only modified README.md should appear in the file tree.
    cx.update_window(window_handle, |_, window, cx| {
        window.click("modified-only-toggle", cx);
        let first = window.find(("tree-node", 0usize));
        assert_eq!(first.label(), Some("README.md"));
        assert!(window.try_find(("tree-node", 1usize)).is_none());
    })
    .unwrap();

    // Open README.md -> opens tab and offers Markdown Preview toggle.
    cx.update_window(window_handle, |_, window, cx| {
        window.click(("tree-node", 0usize), cx);
        assert_eq!(window.find(("tab", 0usize)).label(), Some("README.md"));
        assert!(window.find("editor-toggle-preview").visible());
        assert!(window.try_find("editor-markdown-preview").is_none());
    })
    .unwrap();

    // Toggle Markdown Preview on and back off (reflected in both preview panel and status bar).
    cx.update_window(window_handle, |_, window, cx| {
        window.click("editor-toggle-preview", cx);
        assert!(window.find("editor-markdown-preview").visible());
        assert!(
            window
                .find("status-bar-right")
                .label()
                .is_some_and(|s| s.contains("Markdown") && s.contains("Preview")),
            "expected Markdown · Preview in status bar"
        );
        window.click("editor-toggle-preview", cx);
        assert!(window.try_find("editor-markdown-preview").is_none());
    })
    .unwrap();

    // Exercise zoom shortcuts (Cmd+= / Cmd+0) without crashing or breaking editor layout.
    cx.update_window(window_handle, |_, window, cx| {
        window.press("cmd-=", cx);
        window.press("cmd-0", cx);
        assert!(window.find("workspace-editor").visible());
    })
    .unwrap();

    // Focus editor so workspace keybindings dispatch, then toggle sidebar off and back on via Cmd+B.
    cx.update_window(window_handle, |_, window, cx| {
        window.click("workspace-editor", cx);
        window.press("cmd-b", cx);
        assert!(window.try_find("modified-only-toggle").is_none());
        window.press("cmd-b", cx);
        assert!(window.find("modified-only-toggle").visible());
    })
    .unwrap();

    // Observable side effect on disk: workspace state persisted open tab & modified_only_filter
    // inside isolated data_dir (never inside the target repo).
    let state_dir = workspace_state_dir(&env.data_path(), &repo.root());
    let persisted = WorkspaceState::load(&state_dir).expect("load persisted workspace state");
    assert!(persisted.modified_only_filter);
    assert_eq!(persisted.open_files.len(), 1);
    assert_eq!(persisted.open_files[0].to_string_lossy(), "README.md");

    // Reopening a fresh workspace window for the same repo restores the persisted tab (visible in Files view).
    let reopened = open_workspace(cx, LaunchConfig::local(repo.root()));
    cx.update_window(reopened, |_, window, cx| {
        window.click("mode-files", cx);
        assert_eq!(window.find(("tab", 0usize)).label(), Some("README.md"));
    })
    .unwrap();

    // Closing the active tab removes it from the tab bar.
    cx.update_window(reopened, |_, window, cx| {
        window.click(("tab-close", 0usize), cx);
        assert!(window.try_find(("tab", 0usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn files_view_rollback_restores_modified_file_on_disk(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    let original = repo.read_file("README.md");
    repo.write_file("README.md", "# Corrupted edit\n");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
        window.click("modified-only-toggle", cx);
        assert_eq!(
            window.find(("tree-node", 0usize)).label(),
            Some("README.md")
        );
        window.click(("files-discard", 0usize), cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Observable disk effect: file content is restored to HEAD and disappears from modified-only tree.
    assert_eq!(repo.read_file("README.md"), original);
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("tree-node", 0usize)).is_none());
    })
    .unwrap();
}
