//! Black-box E2E regression tests for Pull Requests view (default primary view),
//! non-auto-selection on list load, PR detail triage, thread filters, "Viewed" state,
//! CI checks, "Copy for Agent", and submitting a PR review.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_ui::LaunchConfig;

use common::{IsolatedEnv, TempGitRepo, open_workspace, render_frame, wait_until};

#[gpui_kit::test]
fn pull_requests_default_view_does_not_auto_select_and_supports_full_review_flow(
    cx: &mut TestAppContext,
) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    env.install(cx);

    let handle = open_workspace(cx, LaunchConfig::local(repo.root()));

    // Regression guard (v0.20.0): PRs is the default primary view, and loading the open PR list
    // MUST NOT auto-select a PR — the user explicitly chooses from the list.
    wait_until(
        cx,
        handle,
        Duration::from_secs(3),
        "open PR list loaded",
        |window, _| window.try_find(("pr-item", 0usize)).is_some(),
    );
    cx.update_window(handle, |_, window, _| {
        assert_eq!(
            window.find(("pr-item", 0usize)).label(),
            Some("#42 Improve greeting formatting")
        );
        assert!(
            window.try_find("pr-back-btn").is_none(),
            "PR detail should NOT be auto-selected before user clicks a PR"
        );
    })
    .unwrap();

    // Clicking PR #42 loads its detail, files, checks, and threads.
    cx.update_window(handle, |_, window, cx| {
        window.click(("pr-item", 0usize), cx);
    })
    .unwrap();
    wait_until(
        cx,
        handle,
        Duration::from_secs(3),
        "PR #42 detail loaded",
        |window, _| window.try_find("pr-back-btn").is_some(),
    );

    // Verify changed file row, toggle Viewed state, and verify `gh` mutation was invoked.
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(window.find(("pr-file", 0usize)).label(), Some("src/lib.rs"));
        assert_eq!(
            window.find(("pr-file-viewed", 0usize)).label(),
            Some("unviewed")
        );
        window.click(("pr-file-viewed", 0usize), cx);
    })
    .unwrap();
    wait_until(
        cx,
        handle,
        Duration::from_secs(3),
        "file marked viewed",
        |window, _| window.find(("pr-file-viewed", 0usize)).label() == Some("viewed"),
    );

    // Toggle CI checks rollup panel open.
    cx.update_window(handle, |_, window, cx| {
        window.click("pr-checks-toggle", cx);
        assert!(window.find("pr-diff-mode-split").visible());
        window.click("pr-diff-mode-split", cx);
        window.click("pr-diff-mode-inline", cx);
    })
    .unwrap();

    // Exercise "Ask CLI to Review" and verify structured review prompt in clipboard.
    cx.update_window(handle, |_, window, cx| {
        window.click("pr-ask-cli-review", cx);
    })
    .unwrap();
    let review_prompt = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard should contain Ask CLI to Review prompt");
    assert!(review_prompt.contains("#42"));
    assert!(review_prompt.contains("Improve greeting formatting"));

    // Exercise "Copy All Unresolved" and verify PR thread metadata is copied.
    cx.update_window(handle, |_, window, cx| {
        window.click("pr-copy-all-unresolved", cx);
    })
    .unwrap();
    let unresolved_clip = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard should contain unresolved PR threads");
    assert!(unresolved_clip.contains("Consider trimming whitespace"));
    assert!(unresolved_clip.contains("Automated suggestion"));

    // Open the Review composer, select "Request Changes", enter summary, and submit.
    cx.update_window(handle, |_, window, cx| {
        window.click("pr-toggle-review-composer", cx);
        window.click(("pr-review-event", 1usize), cx); // Request Changes
        window.click("pr-review-input", cx);
        window.input("Please address the whitespace handling comment.", cx);
        window.click("pr-review-submit", cx);
    })
    .unwrap();
    wait_until(
        cx,
        handle,
        Duration::from_secs(3),
        "review composer closed after submit",
        |window, _| window.try_find("pr-review-submit").is_none(),
    );

    // Verify black-box outbound contract: `gh` received both markFileAsViewed and REQUEST_CHANGES.
    let gh_calls = env.gh.calls();
    assert!(
        gh_calls
            .iter()
            .any(|args| args.iter().any(|a| a.contains("markFileAsViewed"))),
        "expected markFileAsViewed GraphQL mutation in gh calls"
    );
    assert!(
        gh_calls
            .iter()
            .any(|args| args.iter().any(|a| a == "event=REQUEST_CHANGES")),
        "expected REQUEST_CHANGES review submission in gh calls"
    );

    // Returning to the PR list via Back button works cleanly.
    cx.update_window(handle, |_, window, cx| {
        window.click("pr-back-btn", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, _| {
        assert!(window.find(("pr-item", 0usize)).visible());
        assert!(window.try_find("pr-back-btn").is_none());
    })
    .unwrap();
}
