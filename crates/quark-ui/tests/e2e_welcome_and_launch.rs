//! Black-box E2E regression tests for the Welcome Window and app launch flows.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_core::RecentWorkspacesStore;

use common::{IsolatedEnv, TempGitRepo, open_welcome, render_frame, wait_until};

#[gpui_kit::test]
fn welcome_validates_pr_url_and_opens_remote_pr_workspace(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    env.install(cx);

    let welcome = open_welcome(cx, true);

    // Submitting an empty input surfaces a validation error without opening a workspace.
    cx.update_window(welcome, |_, window, cx| {
        window.click("welcome-open-pr-url", cx);
        let err = window.find("welcome-error");
        assert!(err.visible());
        assert!(
            err.label()
                .is_some_and(|msg| msg.contains("GitHub Pull Request")),
            "expected empty-input validation message, got {:?}",
            err.label()
        );
    })
    .unwrap();

    // Entering an invalid URL surfaces a parse error.
    cx.update_window(welcome, |_, window, cx| {
        window.click("welcome-pr-url-input", cx);
        window.input("not-a-valid-github-url", cx);
        window.click("welcome-open-pr-url", cx);
        let err = window.find("welcome-error");
        assert!(err.visible());
        assert!(
            err.label()
                .is_some_and(|msg| msg.contains("Invalid remote target")),
            "expected invalid target error, got {:?}",
            err.label()
        );
    })
    .unwrap();

    // Replacing with a valid GitHub PR URL opens a remote PR workspace and persists it in recents.
    cx.update_window(welcome, |_, window, cx| {
        window.click("welcome-pr-url-input", cx);
        window.press("cmd-a", cx);
        window.input("https://github.com/equationlabs/quark-demo/pull/42", cx);
        window.click("welcome-open-pr-url", cx);
    })
    .unwrap();

    cx.run_until_parked();
    let workspace = cx
        .windows()
        .into_iter()
        .find(|w| *w != welcome)
        .expect("workspace window should open for valid PR URL");

    // Remote PR workspace loads PR #42 detail from the scripted `gh` runner.
    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "remote PR detail loaded",
        |window, _| window.try_find("pr-toggle-review-composer").is_some(),
    );

    // Observable side effect on disk: recent_workspaces.json recorded the remote PR.
    let recents = RecentWorkspacesStore::load(&env.data_path()).expect("load recent workspaces");
    assert_eq!(recents.entries.len(), 1);
    assert!(recents.entries[0].label.contains("quark-demo"));
}

#[gpui_kit::test]
fn welcome_lists_removes_and_reopens_recent_local_repositories(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo_a = TempGitRepo::new();
    let repo_b = TempGitRepo::new();

    let mut store = RecentWorkspacesStore::default();
    store.record_local(&repo_a.root());
    store.record_local(&repo_b.root());
    store
        .save(&env.data_path())
        .expect("seed recent_workspaces.json");

    env.install(cx);
    let welcome = open_welcome(cx, false);

    // Both recent rows are visible (most recent first: repo_b at 0, repo_a at 1).
    cx.update_window(welcome, |_, window, _| {
        assert!(window.find(("welcome-recent-row", 0usize)).visible());
        assert!(window.find(("welcome-recent-row", 1usize)).visible());
    })
    .unwrap();

    // Removing the second recent entry updates both UI and disk persistence.
    cx.update_window(welcome, |_, window, cx| {
        window.click(("welcome-recent-remove", 1usize), cx);
    })
    .unwrap();
    render_frame(cx, welcome);

    cx.update_window(welcome, |_, window, _| {
        assert!(window.try_find(("welcome-recent-row", 0usize)).is_some());
        assert!(window.try_find(("welcome-recent-row", 1usize)).is_none());
    })
    .unwrap();

    let persisted = RecentWorkspacesStore::load(&env.data_path()).expect("reload recents");
    assert_eq!(persisted.entries.len(), 1);

    // Clicking the remaining recent repo opens its Workspace window.
    cx.update_window(welcome, |_, window, cx| {
        window.click(("welcome-recent-row", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();

    let workspace = cx
        .windows()
        .into_iter()
        .find(|w| *w != welcome)
        .expect("workspace window should open from recent repo click");
    render_frame(cx, workspace);

    cx.update_window(workspace, |_, window, _| {
        assert_eq!(
            window.find("titlebar-branch-switcher").label(),
            Some("main")
        );
    })
    .unwrap();

    // Closing the last Workspace window automatically reopens the Welcome Window.
    cx.update_window(workspace, |_, window, cx| {
        window.dispatch_action(Box::new(quark_ui::CloseWindow), cx);
    })
    .unwrap();
    cx.run_until_parked();

    let reopened_welcome = cx
        .windows()
        .into_iter()
        .find(|w| *w != workspace)
        .expect("welcome window should reopen after closing last workspace");
    render_frame(cx, reopened_welcome);
    cx.update_window(reopened_welcome, |_, window, _| {
        assert!(window.find("welcome-open-local-repo").visible());
    })
    .unwrap();
}
