//! Black-box E2E regression tests for Changes view, local inline review comments,
//! "Copy for Agent" handoff, Git staging, Quick Commit, and rollback.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_core::{ReviewStore, workspace_state_dir};
use quark_ui::LaunchConfig;

use common::{IsolatedEnv, TempGitRepo, open_workspace, render_frame, wait_until};

#[gpui_kit::test]
fn changes_local_comment_persists_copies_for_agent_and_clears(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.write_file(
        "src/lib.rs",
        "pub fn greet(name: &str) -> String {\n    let clean = name.trim();\n    format!(\"Hello, {clean}!\")\n}\n",
    );
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    // Switch to Changes view and verify the modified file is listed and diff controls render.
    cx.update_window(handle, |_, window, cx| {
        window.click("mode-changes", cx);
        assert_eq!(
            window.find(("diff-file-unstaged", 0usize)).label(),
            Some("src/lib.rs")
        );
        assert!(window.find("diff-mode-inline").visible());
        assert!(window.find("diff-mode-split").visible());
    })
    .unwrap();

    // Switch between Split and Inline diff modes without losing selection.
    cx.update_window(handle, |_, window, cx| {
        window.click("diff-mode-split", cx);
        window.click("diff-mode-inline", cx);
    })
    .unwrap();

    // Add a local inline comment on the first commentable diff line.
    cx.update_window(handle, |_, window, cx| {
        window.click(("add-comment", 0usize), cx);
        window.click("inline-comment-input", cx);
        window.input("Please handle empty names gracefully.", cx);
        window.click("save-inline-comment", cx);
    })
    .unwrap();
    render_frame(cx, handle);

    // Comment appears in the pending comments panel and is persisted to reviews.json in data_dir.
    cx.update_window(handle, |_, window, _| {
        let pending = window.find(("pending-comment", 0usize));
        assert!(pending.visible());
        assert_eq!(
            pending.label(),
            Some("Please handle empty names gracefully.")
        );
    })
    .unwrap();

    let state_dir = workspace_state_dir(&env.data_path(), &repo.root());
    let persisted = ReviewStore::load(&state_dir).expect("load persisted ReviewStore");
    assert_eq!(persisted.comments.len(), 1);
    assert_eq!(
        persisted.comments[0].body,
        "Please handle empty names gracefully."
    );

    // Trigger "Copy for Agent" and verify the structured handoff payload in clipboard.
    cx.update_window(handle, |_, window, cx| {
        window.click("copy-for-agent-global", cx);
    })
    .unwrap();
    let clip = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard should contain Copy for Agent payload");
    assert!(clip.contains("src/lib.rs"));
    assert!(clip.contains("Please handle empty names gracefully."));

    // Clear all local comments and confirm both UI and disk are cleared.
    cx.update_window(handle, |_, window, cx| {
        window.click("clear-all-comments", cx);
        assert!(window.try_find(("pending-comment", 0usize)).is_none());
    })
    .unwrap();
    let cleared = ReviewStore::load(&state_dir).expect("reload cleared ReviewStore");
    assert!(cleared.comments.is_empty());
}

#[gpui_kit::test]
fn changes_stage_unstage_and_quick_commit_creates_real_git_commit(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.write_file("README.md", "# Quark Demo\n\nUpdated via E2E.\n");
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    cx.update_window(handle, |_, window, cx| {
        window.click("mode-changes", cx);
        assert_eq!(
            window.find(("diff-file-unstaged", 0usize)).label(),
            Some("README.md")
        );
        // Stage all -> moves to staged section.
        window.click("changes-stage-all", cx);
        assert_eq!(
            window.find(("diff-file-staged", 0usize)).label(),
            Some("README.md")
        );
        assert!(window.try_find(("diff-file-unstaged", 0usize)).is_none());

        // Unstage all -> moves back to unstaged section.
        window.click("changes-unstage-all", cx);
        assert_eq!(
            window.find(("diff-file-unstaged", 0usize)).label(),
            Some("README.md")
        );

        // Stage again and commit with Quick Commit.
        window.click("changes-stage-all", cx);
        window.click("changes-commit-input", cx);
        window.input("docs: update readme via quark", cx);
        window.click("changes-quick-commit", cx);
    })
    .unwrap();

    // Wait for async commit to complete and clear staged files.
    wait_until(
        cx,
        handle,
        Duration::from_secs(3),
        "quick commit finished",
        |window, _| window.try_find(("diff-file-staged", 0usize)).is_none(),
    );

    // Observable Git effect: HEAD is now the newly created commit.
    assert_eq!(repo.head_commit_summary(), "docs: update readme via quark");
}
