//! Black-box E2E regression tests for native GitLab Merge Request integration (`glab` CLI),
//! Forge logo identification in titlebar, CLI availability status in Welcome Window,
//! local `"Viewed"` persistence, discussion triage, inline diff notes, and MR review submission.
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_core::{
    RecentWorkspaceTarget, RecentWorkspacesStore, ViewedFilesStore, remote_gitlab_state_dir,
};
use quark_ui::LaunchConfig;

use common::{
    IsolatedEnv, ScriptedGlabRunner, TempGitRepo, open_welcome, open_workspace, render_frame,
    wait_until,
};

#[gpui_kit::test]
fn welcome_window_displays_cli_availability_pills_for_gh_and_glab(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new().with_glab(ScriptedGlabRunner::missing());
    env.install(cx);

    let welcome = open_welcome(cx, false);

    wait_until(
        cx,
        welcome,
        Duration::from_secs(3),
        "welcome CLI status pills rendered",
        |window, _| {
            window
                .try_find("welcome-cli-gh")
                .is_some_and(|el| el.label().is_some_and(|label| label != "gh: Checking..."))
        },
    );

    cx.update_window(welcome, |_, window, _| {
        assert_eq!(window.find("welcome-cli-gh").label(), Some("gh: Ready"));
        assert_eq!(
            window.find("welcome-cli-glab").label(),
            Some("glab: Not installed")
        );
        assert!(window.find("welcome-cli-hint").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn remote_gitlab_mr_full_review_flow_from_welcome_window(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    env.install(cx);

    let welcome = open_welcome(cx, true);

    cx.update_window(welcome, |_, window, cx| {
        window.click("welcome-pr-url-input", cx);
        window.input(
            "https://gitlab.com/acme/platform/backend/-/merge_requests/17",
            cx,
        );
        window.click("welcome-open-pr-url", cx);
    })
    .unwrap();

    cx.run_until_parked();
    let workspace = cx
        .windows()
        .into_iter()
        .find(|w| *w != welcome)
        .expect("workspace window should open for GitLab MR URL");

    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "remote GitLab MR !17 loaded",
        |window, _| window.try_find("pr-back-btn").is_some(),
    );

    // Titlebar shows GitLab forge icon + MRs mode switcher + Remote MR pill.
    cx.update_window(workspace, |_, window, _| {
        assert_eq!(window.find("titlebar-forge-icon").label(), Some("GitLab"));
        assert!(window.find("mode-prs").visible());
        assert_eq!(window.find(("pr-file", 0usize)).label(), Some("src/lib.rs"));
    })
    .unwrap();

    // Filter discussions: Bots vs All using sidebar filter.
    cx.update_window(workspace, |_, window, cx| {
        window.click(("pr-sidebar-filter", 3usize), cx); // Bots
        window.click(("pr-sidebar-filter", 0usize), cx); // All
    })
    .unwrap();

    // Toggle "Viewed" and verify local mr_viewed.json persistence under remote_gitlab state dir.
    cx.update_window(workspace, |_, window, cx| {
        assert_eq!(
            window.find(("pr-file-viewed", 0usize)).label(),
            Some("unviewed")
        );
        window.click(("pr-file-viewed", 0usize), cx);
    })
    .unwrap();
    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "GitLab MR file marked viewed",
        |window, _| window.find(("pr-file-viewed", 0usize)).label() == Some("viewed"),
    );
    let mr_state_dir =
        remote_gitlab_state_dir(&env.data_path(), "gitlab.com", "acme/platform/backend");
    let viewed = ViewedFilesStore::load(&mr_state_dir).expect("load mr_viewed.json");
    assert!(viewed.viewed_for(17).contains(&PathBuf::from("src/lib.rs")));

    // Toggle CI Pipeline section and Copy Unresolved for Agent (expects MR !17).
    cx.update_window(workspace, |_, window, cx| {
        window.click("pr-checks-toggle", cx);
        window.click("pr-copy-all-unresolved", cx);
    })
    .unwrap();
    let handoff = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .expect("clipboard should contain MR handoff prompt");
    assert!(handoff.contains("GitLab Merge Request"));
    assert!(handoff.contains("[MR !17]"));
    assert!(handoff.contains("Consider validating hostnames."));

    // Reply to discussion + resolve discussion.
    cx.update_window(workspace, |_, window, cx| {
        window.click("panel-pr-thread-reply-DISC_HUMAN", cx);
    })
    .unwrap();
    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "reply composer opened",
        |window, _| window.try_find("panel-pr-reply-send-DISC_HUMAN").is_some(),
    );
    cx.update_window(workspace, |_, window, cx| {
        window.input("Validated against settings.gitlab_hosts.", cx);
        window.click("panel-pr-reply-send-DISC_HUMAN", cx);
    })
    .unwrap();
    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "reply sent",
        |window, _| window.try_find("panel-pr-reply-send-DISC_HUMAN").is_none(),
    );

    cx.update_window(workspace, |_, window, cx| {
        window.click("panel-pr-thread-resolve-DISC_HUMAN", cx);
    })
    .unwrap();
    cx.run_until_parked();

    // Filter to Unresolved (hides DISC_RESOLVED) so the top inline comment composer fits in viewport.
    cx.update_window(workspace, |_, window, cx| {
        window.click(("pr-sidebar-filter", 1usize), cx); // Unresolved
    })
    .unwrap();
    render_frame(cx, workspace);
    cx.update_window(workspace, |_, window, cx| {
        window.click(("pr-add-comment", 0usize), cx);
    })
    .unwrap();
    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "inline diff comment composer opened",
        |window, _| window.try_find("pr-new-submit").is_some(),
    );
    cx.update_window(workspace, |_, window, cx| {
        window.input("Nice cleanup here.", cx);
        window.click("pr-new-submit", cx);
    })
    .unwrap();
    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "inline diff comment submitted",
        |window, _| window.try_find("pr-new-submit").is_none(),
    );

    // Submit Approve review via Review Composer.
    cx.update_window(workspace, |_, window, cx| {
        window.click("pr-toggle-review-composer", cx);
        window.click(("pr-review-event", 0usize), cx); // Approve
        window.click("pr-review-submit", cx);
    })
    .unwrap();
    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "approve review submitted",
        |window, _| window.try_find("pr-review-submit").is_none(),
    );

    let glab_calls = env.glab.calls();
    assert!(
        glab_calls
            .iter()
            .any(|args| args.iter().any(|a| a.contains("createNote"))
                && args.iter().any(|a| a == "discussionId=DISC_HUMAN")),
        "expected reply createNote mutation in glab calls"
    );
    assert!(
        glab_calls
            .iter()
            .any(|args| args.iter().any(|a| a.contains("discussionToggleResolve"))),
        "expected discussionToggleResolve mutation in glab calls"
    );
    assert!(
        glab_calls
            .iter()
            .any(|args| args.iter().any(|a| a.contains("createDiffNote"))
                && args.iter().any(|a| a == "baseSha=base111")),
        "expected createDiffNote with diffRefs in glab calls"
    );
    assert!(
        glab_calls
            .iter()
            .any(|args| args.windows(2).any(|w| w == ["mr", "approve"])),
        "expected `glab mr approve` in glab calls"
    );

    // Recent workspaces recorded RemoteGitlab.
    let recents = RecentWorkspacesStore::load(&env.data_path()).expect("load recents");
    assert!(matches!(
        &recents.entries[0].target,
        RecentWorkspaceTarget::RemoteGitlab {
            host,
            project_path,
            mr_iid: Some(17),
        } if host == "gitlab.com" && project_path == "acme/platform/backend"
    ));
}

#[gpui_kit::test]
fn local_repo_with_gitlab_origin_auto_detects_gitlab_forge_and_titlebar_icon(
    cx: &mut TestAppContext,
) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    repo.set_remote_origin("git@gitlab.com:acme/platform/backend.git");
    env.install(cx);

    let workspace = open_workspace(cx, LaunchConfig::local(repo.root()));

    wait_until(
        cx,
        workspace,
        Duration::from_secs(3),
        "local GitLab MR list loaded",
        |window, _| window.try_find(("pr-item", 0usize)).is_some(),
    );

    cx.update_window(workspace, |_, window, _| {
        assert_eq!(window.find("titlebar-forge-icon").label(), Some("GitLab"));
        assert_eq!(
            window.find("titlebar-branch-switcher").label(),
            Some("main")
        );
        assert_eq!(
            window.find(("pr-item", 0usize)).label(),
            Some("!17 Add GitLab MR support")
        );
    })
    .unwrap();
}
