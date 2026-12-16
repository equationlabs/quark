//! Black-box E2E regression tests for modal overlays (Fuzzy Finder, Project Search,
//! Branch Switcher) and the embedded PTY Terminal Drawer.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_ui::LaunchConfig;

use common::{IsolatedEnv, TempGitRepo, open_workspace, render_frame, wait_until};

#[gpui_kit::test]
fn fuzzy_finder_and_project_search_open_target_files_and_escape_dismisses(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    // Open Fuzzy Finder (Cmd+P), filter for "lib", and open src/lib.rs.
    cx.update_window(handle, |_, window, cx| {
        window.press("cmd-p", cx);
        assert!(window.find("fuzzy-finder-modal").visible());
        window.click("fuzzy-input", cx);
        window.input("lib", cx);
        assert_eq!(
            window.find(("fuzzy-hit", 0usize)).label(),
            Some("src/lib.rs")
        );
        window.click(("fuzzy-hit", 0usize), cx);
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("fuzzy-finder-modal").is_none());
        assert_eq!(window.find(("tab", 0usize)).label(), Some("lib.rs"));
    })
    .unwrap();

    // Open Project Search (Cmd+Shift+F), search for "println", and jump to result.
    cx.update_window(handle, |_, window, cx| {
        window.press("cmd-shift-f", cx);
        assert!(window.find("project-search-modal").visible());
        window.click("project-search-input", cx);
        window.input("println", cx);
        assert_eq!(window.find("project-search-input").value(), Some("println"));
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        assert!(
            window
                .find(("search-hit", 0usize))
                .label()
                .is_some_and(|l| l.starts_with("src/main.rs:")),
            "expected search hit in src/main.rs"
        );
        window.click(("search-hit", 0usize), cx);
    })
    .unwrap();
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert!(window.try_find("project-search-modal").is_none());
        assert_eq!(window.find(("tab", 1usize)).label(), Some("main.rs"));
    })
    .unwrap();

    // Escape dismisses an open overlay cleanly.
    cx.update_window(handle, |_, window, cx| {
        window.press("cmd-p", cx);
        assert!(window.find("fuzzy-finder-modal").visible());
        window.press("escape", cx);
        assert!(window.try_find("fuzzy-finder-modal").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn branch_switcher_checks_out_real_local_git_branch(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.create_branch("feat/e2e-branch");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        assert_eq!(
            window.find("titlebar-branch-switcher").label(),
            Some("main")
        );
        window.click("titlebar-branch-switcher", cx);
        assert!(window.find("branch-switcher-modal").visible());
        window.click("switcher-filter-input", cx);
        window.input("e2e-branch", cx);
        assert_eq!(
            window.find(("switcher-branch", 0usize)).label(),
            Some("feat/e2e-branch")
        );
        window.click(("switcher-branch", 0usize), cx);
    })
    .unwrap();

    wait_until(
        cx,
        handle,
        Duration::from_secs(3),
        "branch switched to feat/e2e-branch",
        |window, _| window.find("titlebar-branch-switcher").label() == Some("feat/e2e-branch"),
    );

    // Observable Git effect: repository HEAD actually switched on disk.
    assert_eq!(repo.current_branch(), "feat/e2e-branch");
}

#[gpui_kit::test]
fn terminal_drawer_opens_spawns_pty_and_closes(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    // Initially hidden; Ctrl+` opens the terminal drawer and spawns a real PTY session.
    cx.update_window(handle, |_, window, cx| {
        assert!(window.try_find("terminal-drawer").is_none());
        window.press("ctrl-`", cx);
        assert!(window.find("terminal-drawer").visible());
        assert!(window.find("terminal-output-scroll").visible());
    })
    .unwrap();

    // Closing via the close button hides the drawer cleanly.
    cx.update_window(handle, |_, window, cx| {
        window.click("terminal-close-btn", cx);
        assert!(window.try_find("terminal-drawer").is_none());
    })
    .unwrap();
}
