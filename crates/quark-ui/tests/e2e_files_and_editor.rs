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

fn find_tree_node_index(window: &gpui_kit::Window, target_label: &str) -> usize {
    for idx in 0..64 {
        if let Some(node) = window.try_find(("tree-node", idx))
            && node.label() == Some(target_label)
        {
            return idx;
        }
    }
    panic!("tree node with label {target_label:?} not found");
}

#[gpui_kit::test]
fn create_file_and_folder_via_shortcuts_and_auto_switch_to_files(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    env.install(cx);

    // Starts in default PullRequests view.
    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    // Cmd+N automatically switches to Files mode and opens the New File modal.
    cx.update_window(handle, |_, window, cx| {
        window.press("cmd-n", cx);
        let modal = window.find("create-entry-modal");
        assert!(modal.visible());
        assert!(
            modal.bounds().size.height < gpui_kit::px(240.),
            "create-entry modal should stay compact, got {:?}",
            modal.bounds().size.height
        );
        window.input("notes.md", cx);
        window.click("create-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(repo.root().join("notes.md").is_file());
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("create-entry-modal").is_none());
        assert_eq!(window.find(("tab", 0usize)).label(), Some("notes.md"));
        let _ = find_tree_node_index(window, "notes.md");
    })
    .unwrap();

    // Cmd+Alt+N creates a nested folder path directly from the modal.
    cx.update_window(handle, |_, window, cx| {
        window.press("cmd-alt-n", cx);
        assert!(window.find("create-entry-modal").visible());
        window.input("docs/guides", cx);
        window.click("create-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(repo.root().join("docs/guides").is_dir());
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("create-entry-modal").is_none());
        let _ = find_tree_node_index(window, "docs");
        let _ = find_tree_node_index(window, "docs/guides");
    })
    .unwrap();
}

#[gpui_kit::test]
fn create_entries_via_right_click_context_menu_and_reject_overwrite(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    let original_readme = repo.read_file("README.md");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Right-click `src` folder -> New File... -> creates `src/helper.rs` and opens it in a tab.
    cx.update_window(handle, |_, window, cx| {
        let src_idx = find_tree_node_index(window, "src");
        window.right_click(("tree-node", src_idx), cx);
        assert!(window.find("file-context-menu").visible());
        window.click("context-menu-new-file", cx);
        assert!(window.find("create-entry-modal").visible());
        window.input("helper.rs", cx);
        window.click("create-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(repo.root().join("src/helper.rs").is_file());
    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find(("tab", 0usize)).label(), Some("helper.rs"));
        let _ = find_tree_node_index(window, "src/helper.rs");
    })
    .unwrap();

    // Right-click `src/helper.rs` file -> New Folder... -> creates sibling folder `src/sub`.
    cx.update_window(handle, |_, window, cx| {
        let helper_idx = find_tree_node_index(window, "src/helper.rs");
        window.right_click(("tree-node", helper_idx), cx);
        assert!(window.find("file-context-menu").visible());
        window.click("context-menu-new-folder", cx);
        assert!(window.find("create-entry-modal").visible());
        window.input("sub", cx);
        window.click("create-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(repo.root().join("src/sub").is_dir());

    // Attempting to create an already-existing file (`README.md`) shows an error and never overwrites.
    cx.update_window(handle, |_, window, cx| {
        let readme_idx = find_tree_node_index(window, "README.md");
        window.right_click(("tree-node", readme_idx), cx);
        window.click("context-menu-new-file", cx);
        window.input("README.md", cx);
        window.click("create-entry-confirm", cx);
        assert!(window.find("create-entry-error").visible());
        window.click("create-entry-cancel", cx);
        assert!(window.try_find("create-entry-modal").is_none());
    })
    .unwrap();

    assert_eq!(repo.read_file("README.md"), original_readme);
}

#[gpui_kit::test]
fn drag_and_drop_moves_file_folder_and_back_to_root(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.write_file("alpha/keep.txt", "keep");
    repo.write_file("beta/placeholder.txt", "placeholder");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Open README.md first so we can verify open-tab remapping after moving it.
    cx.update_window(handle, |_, window, cx| {
        let readme_idx = find_tree_node_index(window, "README.md");
        window.click(("tree-node", readme_idx), cx);
        assert_eq!(window.find(("tab", 0usize)).label(), Some("README.md"));
    })
    .unwrap();
    render_frame(cx, handle);

    // Drag README.md into `src`.
    cx.update_window(handle, |_, window, cx| {
        let readme_idx = find_tree_node_index(window, "README.md");
        let src_idx = find_tree_node_index(window, "src");
        window.drag_to(("tree-node", readme_idx), ("tree-node", src_idx), cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(!repo.root().join("README.md").exists());
    assert!(repo.root().join("src/README.md").is_file());

    // Saving the still-open tab should write to `src/README.md` (not recreate root `README.md`).
    cx.update_window(handle, |_, window, cx| {
        window.click("workspace-editor", cx);
        window.press("cmd-s", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    assert!(!repo.root().join("README.md").exists());
    assert!(repo.root().join("src/README.md").is_file());

    // Drag folder `alpha` into folder `beta`.
    cx.update_window(handle, |_, window, cx| {
        let alpha_idx = find_tree_node_index(window, "alpha");
        let beta_idx = find_tree_node_index(window, "beta");
        window.drag_to(("tree-node", alpha_idx), ("tree-node", beta_idx), cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(!repo.root().join("alpha").exists());
    assert!(repo.root().join("beta/alpha/keep.txt").is_file());

    // Drag `src/README.md` back onto empty space in `#file-tree-scroll` (repo root).
    cx.update_window(handle, |_, window, cx| {
        let moved_readme_idx = find_tree_node_index(window, "src/README.md");
        let from = window
            .find(("tree-node", moved_readme_idx))
            .bounds()
            .center();
        let scroll_bounds = window.find("file-tree-scroll").bounds();
        let empty_spot = gpui_kit::point(
            scroll_bounds.center().x,
            scroll_bounds.bottom() - gpui_kit::px(24.),
        );
        window.drag(from, empty_spot, cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(repo.root().join("README.md").is_file());
    assert!(!repo.root().join("src/README.md").exists());
}

#[gpui_kit::test]
fn file_creation_is_blocked_in_remote_workspace(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    env.install(cx);

    let slug = quark_github::RepoSlug {
        owner: "equationlabs".to_owned(),
        name: "quark-demo".to_owned(),
    };
    let handle = open_workspace(cx, LaunchConfig::remote_github(slug, Some(42)));

    cx.update_window(handle, |_, window, cx| {
        window.press("cmd-n", cx);
        assert!(window.try_find("create-entry-modal").is_none());
        assert!(
            window
                .find("status-bar-note")
                .label()
                .is_some_and(|s| s.to_lowercase().contains("remote")),
            "expected remote-disabled status message"
        );
        window.press("cmd-shift-backspace", cx);
        assert!(window.try_find("delete-entry-modal").is_none());
        assert!(
            window
                .find("status-bar-note")
                .label()
                .is_some_and(|s| s.to_lowercase().contains("remote")),
            "expected remote-disabled status message on delete"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn delete_file_and_folder_via_context_menu_and_shortcuts(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.write_file("tmp/sub/item.txt", "remove me");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Right-clicking empty area of file tree must NOT show Delete.
    cx.update_window(handle, |_, window, cx| {
        let scroll_bounds = window.find("file-tree-scroll").bounds();
        let offset = gpui_kit::point(
            scroll_bounds.size.width / 2.0,
            scroll_bounds.size.height - gpui_kit::px(24.),
        );
        window.click_with_options(
            "file-tree-scroll",
            gpui_kit::test::ClickOptions::new()
                .with_button(gpui_kit::MouseButton::Right)
                .with_offset(offset),
            cx,
        );
        assert!(window.find("file-context-menu").visible());
        assert!(window.try_find("context-menu-delete").is_none());
        window.press("escape", cx);
    })
    .unwrap();

    // Open README.md then delete it via right-click context menu.
    cx.update_window(handle, |_, window, cx| {
        let readme_idx = find_tree_node_index(window, "README.md");
        window.click(("tree-node", readme_idx), cx);
        assert_eq!(window.find(("tab", 0usize)).label(), Some("README.md"));
        window.right_click(("tree-node", readme_idx), cx);
        assert!(window.find("context-menu-delete").visible());
        window.click("context-menu-delete", cx);
        let modal = window.find("delete-entry-modal");
        assert!(modal.visible());
        assert!(
            modal.bounds().size.height < gpui_kit::px(240.),
            "delete-entry modal should stay compact, got {:?}",
            modal.bounds().size.height
        );
        window.click("delete-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(!repo.root().join("README.md").exists());
    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("tab", 0usize)).is_none());
    })
    .unwrap();

    // Click folder `tmp` and press Cmd+Backspace to delete the folder and nested contents.
    cx.update_window(handle, |_, window, cx| {
        let tmp_idx = find_tree_node_index(window, "tmp");
        window.click(("tree-node", tmp_idx), cx);
        window.press("cmd-backspace", cx);
        assert!(window.find("delete-entry-modal").visible());
        window.click("delete-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(!repo.root().join("tmp").exists());

    // Focus editor on `src/main.rs`: Cmd+Backspace must NOT trigger Delete modal;
    // Cmd+Shift+Backspace MUST open the Delete modal.
    cx.update_window(handle, |_, window, cx| {
        let main_idx = find_tree_node_index(window, "src");
        window.click(("tree-node", main_idx), cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        let main_idx = find_tree_node_index(window, "src/main.rs");
        window.click(("tree-node", main_idx), cx);
        window.click("workspace-editor", cx);
        window.press("cmd-backspace", cx);
        assert!(window.try_find("delete-entry-modal").is_none());
        window.press("cmd-shift-backspace", cx);
        assert!(window.find("delete-entry-modal").visible());
        window.click("delete-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(!repo.root().join("src/main.rs").exists());
}

#[gpui_kit::test]
fn rename_file_and_folder_via_context_menu_and_shortcut(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.write_file("other.txt", "keep");
    let original_readme = repo.read_file("README.md");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Right-clicking empty area must NOT show Rename.
    cx.update_window(handle, |_, window, cx| {
        let scroll_bounds = window.find("file-tree-scroll").bounds();
        let offset = gpui_kit::point(
            scroll_bounds.size.width / 2.0,
            scroll_bounds.size.height - gpui_kit::px(24.),
        );
        window.click_with_options(
            "file-tree-scroll",
            gpui_kit::test::ClickOptions::new()
                .with_button(gpui_kit::MouseButton::Right)
                .with_offset(offset),
            cx,
        );
        assert!(window.find("file-context-menu").visible());
        assert!(window.try_find("context-menu-rename").is_none());
        window.press("escape", cx);
    })
    .unwrap();

    // Open README.md then rename to GUIDE.md via context menu.
    cx.update_window(handle, |_, window, cx| {
        let readme_idx = find_tree_node_index(window, "README.md");
        window.click(("tree-node", readme_idx), cx);
        assert_eq!(window.find(("tab", 0usize)).label(), Some("README.md"));
        window.right_click(("tree-node", readme_idx), cx);
        assert!(window.find("context-menu-rename").visible());
        window.click("context-menu-rename", cx);
        let modal = window.find("rename-entry-modal");
        assert!(modal.visible());
        assert!(
            modal.bounds().size.height < gpui_kit::px(240.),
            "rename-entry modal should stay compact, got {:?}",
            modal.bounds().size.height
        );
        window.press("cmd-a", cx);
        window.press("backspace", cx);
        window.input("GUIDE.md", cx);
        window.click("rename-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(!repo.root().join("README.md").exists());
    assert!(repo.root().join("GUIDE.md").is_file());
    assert_eq!(repo.read_file("GUIDE.md"), original_readme);
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(window.find(("tab", 0usize)).label(), Some("GUIDE.md"));
        window.click("workspace-editor", cx);
        window.press("cmd-s", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    assert!(!repo.root().join("README.md").exists());
    assert!(repo.root().join("GUIDE.md").is_file());

    // Attempting to rename GUIDE.md onto existing `other.txt` shows an error without overwriting.
    cx.update_window(handle, |_, window, cx| {
        let guide_idx = find_tree_node_index(window, "GUIDE.md");
        window.right_click(("tree-node", guide_idx), cx);
        window.click("context-menu-rename", cx);
        window.press("cmd-a", cx);
        window.press("backspace", cx);
        window.input("other.txt", cx);
        window.click("rename-entry-confirm", cx);
        assert!(window.find("rename-entry-error").visible());
        window.click("rename-entry-cancel", cx);
    })
    .unwrap();
    assert_eq!(repo.read_file("other.txt"), "keep");
    assert!(repo.root().join("GUIDE.md").is_file());

    // Click folder `src` and press F2 to rename to `core_src`.
    cx.update_window(handle, |_, window, cx| {
        let src_idx = find_tree_node_index(window, "src");
        window.click(("tree-node", src_idx), cx);
        window.press("f2", cx);
        assert!(window.find("rename-entry-modal").visible());
        window.press("cmd-a", cx);
        window.press("backspace", cx);
        window.input("core_src", cx);
        window.click("rename-entry-confirm", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    assert!(!repo.root().join("src").exists());
    assert!(repo.root().join("core_src/lib.rs").is_file());
}

#[gpui_kit::test]
fn copy_cut_paste_copy_relative_path_and_reveal_in_finder(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    let original_readme = repo.read_file("README.md");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Copy + Paste README.md in the same root folder creates `README copy.md`.
    cx.update_window(handle, |_, window, cx| {
        let readme_idx = find_tree_node_index(window, "README.md");
        window.click(("tree-node", readme_idx), cx);
        window.press("cmd-c", cx);
        window.press("cmd-v", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    assert_eq!(repo.read_file("README.md"), original_readme);
    assert_eq!(repo.read_file("README copy.md"), original_readme);

    // Copy README.md via context menu and Paste into `src` folder.
    cx.update_window(handle, |_, window, cx| {
        let readme_idx = find_tree_node_index(window, "README.md");
        window.right_click(("tree-node", readme_idx), cx);
        window.click("context-menu-copy", cx);
        let src_idx = find_tree_node_index(window, "src");
        window.right_click(("tree-node", src_idx), cx);
        assert!(window.find("context-menu-paste").visible());
        window.click("context-menu-paste", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    assert_eq!(repo.read_file("src/README.md"), original_readme);

    // Copy folder `src` via context menu and paste into empty space -> `src copy/lib.rs`.
    cx.update_window(handle, |_, window, cx| {
        let src_idx = find_tree_node_index(window, "src");
        window.right_click(("tree-node", src_idx), cx);
        window.click("context-menu-copy", cx);
        let scroll_bounds = window.find("file-tree-scroll").bounds();
        let offset = gpui_kit::point(
            scroll_bounds.size.width / 2.0,
            scroll_bounds.size.height - gpui_kit::px(24.),
        );
        window.click_with_options(
            "file-tree-scroll",
            gpui_kit::test::ClickOptions::new()
                .with_button(gpui_kit::MouseButton::Right)
                .with_offset(offset),
            cx,
        );
        window.click("context-menu-paste", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    assert!(repo.root().join("src copy/lib.rs").is_file());

    // Cut `README copy.md` and paste into `src` -> moved, original removed.
    cx.update_window(handle, |_, window, cx| {
        let copy_idx = find_tree_node_index(window, "README copy.md");
        window.click(("tree-node", copy_idx), cx);
        window.press("cmd-x", cx);
        let src_idx = find_tree_node_index(window, "src");
        window.click(("tree-node", src_idx), cx);
        window.press("cmd-v", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    assert!(!repo.root().join("README copy.md").exists());
    assert!(repo.root().join("src/README copy.md").is_file());

    // Copy Relative Path via context menu and via Cmd+Alt+C shortcut.
    cx.update_window(handle, |_, window, cx| {
        let lib_idx = find_tree_node_index(window, "src/lib.rs");
        window.right_click(("tree-node", lib_idx), cx);
        window.click("context-menu-copy-path", cx);
    })
    .unwrap();
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("src/lib.rs")
    );

    cx.update_window(handle, |_, window, cx| {
        let lib_idx = find_tree_node_index(window, "src/lib.rs");
        window.click(("tree-node", lib_idx), cx);
        window.press("cmd-alt-c", cx);
    })
    .unwrap();
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()).as_deref(),
        Some("src/lib.rs")
    );

    // Reveal in Finder reports status cleanly without launching an OS window in isolated tests.
    cx.update_window(handle, |_, window, cx| {
        let lib_idx = find_tree_node_index(window, "src/lib.rs");
        window.right_click(("tree-node", lib_idx), cx);
        window.click("context-menu-reveal", cx);
        assert!(
            window
                .find("status-bar-note")
                .label()
                .is_some_and(|s| s.contains("Finder")),
            "expected Finder status message"
        );
    })
    .unwrap();

    // Focusing the editor must protect Cmd+C / Cmd+X / Cmd+V from duplicating files.
    cx.update_window(handle, |_, window, cx| {
        window.click("workspace-editor", cx);
        window.press("cmd-c", cx);
        window.press("cmd-v", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    assert!(!repo.root().join("src/lib copy.rs").exists());
}

#[gpui_kit::test]
fn markdown_preview_internal_links_open_repo_documents_and_block_unsafe_targets(
    cx: &mut TestAppContext,
) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.write_file("README.md", "[Guide](./docs/guide.md)\n");
    repo.write_file("docs/guide.md", "[Main](../src/main.rs#L2)\n");
    repo.write_file("src/main.rs", "fn a() {}\nfn b() {}\nfn c() {}\n");
    repo.write_file("broken.md", "[Missing](./does-not-exist.md)\n");
    repo.write_file("escape.md", "[Escape](../../etc/hosts)\n");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Open README.md and toggle Preview.
    cx.update_window(handle, |_, window, cx| {
        let idx = find_tree_node_index(window, "README.md");
        window.click(("tree-node", idx), cx);
        window.click("editor-toggle-preview", cx);
        assert!(window.find("editor-markdown-preview").visible());
    })
    .unwrap();
    render_frame(cx, handle);

    // Click `[Guide](./docs/guide.md)` -> opens guide.md as tab 1 in Markdown Preview mode.
    cx.update_window(handle, |_, window, cx| {
        window.click_at(
            "editor-markdown-preview-body",
            gpui_kit::point(gpui_kit::px(20.), gpui_kit::px(10.)),
            cx,
        );
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find(("tab", 1usize)).label(), Some("guide.md"));
        assert!(window.find("editor-markdown-preview").visible());
        assert!(
            window
                .find("status-bar-right")
                .label()
                .is_some_and(|s| s.contains("Markdown") && s.contains("Preview")),
            "expected Markdown · Preview in status bar for linked guide.md"
        );
    })
    .unwrap();

    // Click `[Main](../src/main.rs#L2)` -> opens src/main.rs as tab 2 in Source mode at line 2.
    cx.update_window(handle, |_, window, cx| {
        window.click_at(
            "editor-markdown-preview-body",
            gpui_kit::point(gpui_kit::px(20.), gpui_kit::px(10.)),
            cx,
        );
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find(("tab", 2usize)).label(), Some("main.rs"));
        assert!(window.try_find("editor-markdown-preview").is_none());
        assert!(window.find("workspace-editor").visible());
        assert!(
            window
                .find("status-bar-right")
                .label()
                .is_some_and(|s| s.contains("Ln 2")),
            "expected status bar cursor on Ln 2, got {:?}",
            window.find("status-bar-right").label()
        );
    })
    .unwrap();

    // Open broken.md, toggle Preview, click link -> status bar reports missing file.
    cx.update_window(handle, |_, window, cx| {
        let idx = find_tree_node_index(window, "broken.md");
        window.click(("tree-node", idx), cx);
        window.click("editor-toggle-preview", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, cx| {
        window.click_at(
            "editor-markdown-preview-body",
            gpui_kit::point(gpui_kit::px(20.), gpui_kit::px(10.)),
            cx,
        );
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("tab", 4usize)).is_none());
        assert!(
            window
                .find("status-bar-note")
                .label()
                .is_some_and(|s| s.contains("Linked file not found")),
            "expected not found message, got {:?}",
            window.find("status-bar-note").label()
        );
    })
    .unwrap();

    // Open escape.md, toggle Preview, click link -> status bar blocks link outside repo.
    cx.update_window(handle, |_, window, cx| {
        let idx = find_tree_node_index(window, "escape.md");
        window.click(("tree-node", idx), cx);
        window.click("editor-toggle-preview", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, cx| {
        window.click_at(
            "editor-markdown-preview-body",
            gpui_kit::point(gpui_kit::px(20.), gpui_kit::px(10.)),
            cx,
        );
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("tab", 5usize)).is_none());
        assert!(
            window
                .find("status-bar-note")
                .label()
                .is_some_and(|s| s.contains("Blocked link outside repository")),
            "expected blocked message, got {:?}",
            window.find("status-bar-note").label()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn editor_tabs_reorder_by_drag_drop_keyboard_and_persist(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.write_file("alpha.rs", "pub fn alpha() {}\n");
    repo.write_file("beta.rs", "pub fn beta() {}\n");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Open 3 tabs in order: README.md, alpha.rs, beta.rs.
    cx.update_window(handle, |_, window, cx| {
        let r = find_tree_node_index(window, "README.md");
        window.click(("tree-node", r), cx);
        let a = find_tree_node_index(window, "alpha.rs");
        window.click(("tree-node", a), cx);
        let b = find_tree_node_index(window, "beta.rs");
        window.click(("tree-node", b), cx);
    })
    .unwrap();
    render_frame(cx, handle);

    let tab_labels = |window: &gpui_kit::Window| -> Vec<String> {
        (0usize..3)
            .filter_map(|i| {
                window
                    .try_find(("tab", i))
                    .and_then(|s| s.label().map(str::to_owned))
            })
            .collect()
    };

    cx.update_window(handle, |_, window, _| {
        assert_eq!(tab_labels(window), vec!["README.md", "alpha.rs", "beta.rs"]);
    })
    .unwrap();

    // Drag tab 2 (beta.rs) onto tab 0 (README.md).
    cx.update_window(handle, |_, window, cx| {
        window.drag_to(("tab", 2usize), ("tab", 0usize), cx);
    })
    .unwrap();
    render_frame(cx, handle);

    let state_dir = workspace_state_dir(&env.data_path(), &repo.root());
    cx.update_window(handle, |_, window, _| {
        assert_eq!(tab_labels(window), vec!["beta.rs", "README.md", "alpha.rs"]);
    })
    .unwrap();
    let persisted = WorkspaceState::load(&state_dir).expect("load persisted workspace state");
    assert_eq!(
        persisted
            .open_files
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        vec!["beta.rs", "README.md", "alpha.rs"]
    );

    // Drag tab 0 (beta.rs) to the trailing empty area of #tab-bar-strip.
    cx.update_window(handle, |_, window, cx| {
        let from = window.find(("tab", 0usize)).bounds().center();
        let strip_bounds = window.find("tab-bar-strip").bounds();
        let trailing = gpui_kit::point(
            strip_bounds.right() - gpui_kit::px(16.),
            strip_bounds.center().y,
        );
        window.drag(from, trailing, cx);
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert_eq!(tab_labels(window), vec!["README.md", "alpha.rs", "beta.rs"]);
    })
    .unwrap();

    // Keyboard shortcuts: Cmd+Ctrl+Left and Cmd+Ctrl+Right move the active tab (beta.rs).
    cx.update_window(handle, |_, window, cx| {
        window.click("workspace-editor", cx);
        window.press("cmd-ctrl-left", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, _| {
        assert_eq!(tab_labels(window), vec!["README.md", "beta.rs", "alpha.rs"]);
    })
    .unwrap();

    cx.update_window(handle, |_, window, cx| {
        window.press("cmd-ctrl-right", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, _| {
        assert_eq!(tab_labels(window), vec!["README.md", "alpha.rs", "beta.rs"]);
    })
    .unwrap();

    // Move left once more and verify persistence on reopen.
    cx.update_window(handle, |_, window, cx| {
        window.press("cmd-ctrl-left", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    let reopened = open_workspace(cx, LaunchConfig::local(repo.root()));
    cx.update_window(reopened, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, reopened);

    cx.update_window(reopened, |_, window, _| {
        assert_eq!(tab_labels(window), vec!["README.md", "beta.rs", "alpha.rs"]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn markdown_preview_toc_anchors_scroll_within_same_document_and_report_missing(
    cx: &mut TestAppContext,
) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    let mut long_doc = String::from("[Jump to Target](#target-section)\n\n");
    for i in 0..60 {
        long_doc.push_str(&format!("Filler paragraph number {i} for scrolling.\n\n"));
    }
    long_doc.push_str("## Target Section\n\nReached target.\n");
    repo.write_file("README.md", &long_doc);
    repo.write_file("missing_anchor.md", "[Nowhere](#does-not-exist)\n");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-files", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Open README.md and toggle Preview.
    cx.update_window(handle, |_, window, cx| {
        let idx = find_tree_node_index(window, "README.md");
        window.click(("tree-node", idx), cx);
        window.click("editor-toggle-preview", cx);
        assert!(window.find("editor-markdown-preview").visible());
    })
    .unwrap();
    render_frame(cx, handle);

    let y0 = cx
        .update_window(handle, |_, window, _| {
            window
                .find("editor-markdown-preview-body")
                .bounds()
                .origin
                .y
        })
        .unwrap();

    // Click `[Jump to Target](#target-section)` -> scrolls in place without opening a new tab.
    cx.update_window(handle, |_, window, cx| {
        window.click_at(
            "editor-markdown-preview-body",
            gpui_kit::point(gpui_kit::px(20.), gpui_kit::px(10.)),
            cx,
        );
    })
    .unwrap();
    render_frame(cx, handle);
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find(("tab", 1usize)).is_none());
        let y1 = window
            .find("editor-markdown-preview-body")
            .bounds()
            .origin
            .y;
        assert!(
            y1 < y0 - gpui_kit::px(100.),
            "expected preview body to scroll up past 100px: y0={y0:?}, y1={y1:?}"
        );
    })
    .unwrap();

    // Open missing_anchor.md, toggle Preview, click missing anchor -> status bar reports it.
    cx.update_window(handle, |_, window, cx| {
        let idx = find_tree_node_index(window, "missing_anchor.md");
        window.click(("tree-node", idx), cx);
        window.click("editor-toggle-preview", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, cx| {
        window.click_at(
            "editor-markdown-preview-body",
            gpui_kit::point(gpui_kit::px(20.), gpui_kit::px(10.)),
            cx,
        );
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert!(
            window
                .find("status-bar-note")
                .label()
                .is_some_and(|s| s.contains("Section not found")),
            "expected Section not found status message, got {:?}",
            window.find("status-bar-note").label()
        );
    })
    .unwrap();
}
