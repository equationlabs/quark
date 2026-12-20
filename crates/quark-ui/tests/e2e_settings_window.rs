//! Black-box E2E regression tests for Quark's native Settings Window (`v1.2.0`).
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_core::{Settings, SidebarPosition, ThemeMode};
use quark_ui::LaunchConfig;

use common::{IsolatedEnv, TempGitRepo, open_welcome, open_workspace, render_frame};

#[gpui_kit::test]
fn settings_window_opens_from_workspace_without_json_tab_and_is_singleton(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    env.install(cx);

    let workspace_handle = open_workspace(cx, LaunchConfig::local(repo.root()));
    let initial_windows = cx.windows().len();

    // Clicking titlebar-settings opens a dedicated Settings window (no JSON tab in editor).
    cx.update_window(workspace_handle, |_, window, cx| {
        window.click("titlebar-settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), initial_windows + 1);

    let settings_handle = cx
        .windows()
        .into_iter()
        .find(|h| *h != workspace_handle)
        .expect("settings window handle");
    render_frame(cx, settings_handle);

    cx.update_window(settings_handle, |_, window, _| {
        assert!(window.find("settings-cat-appearance").visible());
        assert!(window.find("settings-theme-dark").visible());
    })
    .unwrap();

    // Workspace editor must NOT have opened any settings.json tab.
    cx.update_window(workspace_handle, |_, window, cx| {
        window.click("mode-files", cx);
        assert!(window.try_find(("tab", 0usize)).is_none());
    })
    .unwrap();

    // Re-triggering Settings reuses the existing window (singleton).
    cx.update_window(workspace_handle, |_, window, cx| {
        window.click("titlebar-settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), initial_windows + 1);
}

#[gpui_kit::test]
fn settings_changes_persist_atomically_and_reset_to_defaults(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    env.install(cx);

    let workspace_handle = open_workspace(cx, LaunchConfig::local(repo.root()));
    cx.update_window(workspace_handle, |_, window, cx| {
        window.click("titlebar-settings", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let settings_handle = cx
        .windows()
        .into_iter()
        .find(|h| *h != workspace_handle)
        .expect("settings window handle");
    render_frame(cx, settings_handle);

    // Appearance: switch to Light theme, Ocean Blue accent, and Left sidebar.
    cx.update_window(settings_handle, |_, window, cx| {
        window.click("settings-theme-light", cx);
        window.click("settings-sidebar-left", cx);
        window.click(("settings-accent-preset", 1usize), cx);
    })
    .unwrap();

    // Typography: increment font size and toggle ligatures off.
    cx.update_window(settings_handle, |_, window, cx| {
        window.click("settings-cat-typography", cx);
        window.click("settings-font-size-inc", cx);
        window.click("settings-font-ligatures", cx);
    })
    .unwrap();

    // Editor: tab size 2, word wrap on, inline PR comments off.
    cx.update_window(settings_handle, |_, window, cx| {
        window.click("settings-cat-editor", cx);
        window.click("settings-tab-size-2", cx);
        window.click("settings-word-wrap", cx);
        window.click("settings-inline-pr-comments", cx);
    })
    .unwrap();

    // Confirm Integrations category is not shown.
    cx.update_window(settings_handle, |_, window, _| {
        assert!(window.try_find("settings-cat-integrations").is_none());
    })
    .unwrap();
    cx.run_until_parked();

    let saved = Settings::load_from_path(&env.settings_path()).expect("load saved settings");
    assert_eq!(saved.theme, ThemeMode::QuarkLight);
    assert_eq!(saved.sidebar_position, SidebarPosition::Left);
    assert_eq!(saved.accent, "#0284C7");
    assert_eq!(saved.font_size, 14);
    assert!(!saved.font_ligatures);
    assert_eq!(saved.editor.tab_size, 2);
    assert!(saved.editor.word_wrap);
    assert!(!saved.editor.inline_pr_comments);

    // Reset to Defaults restores both disk state and UI cleanly.
    cx.update_window(settings_handle, |_, window, cx| {
        window.click("settings-reset-defaults", cx);
    })
    .unwrap();
    cx.run_until_parked();

    let reset = Settings::load_from_path(&env.settings_path()).expect("load reset settings");
    assert_eq!(reset, Settings::default());
}

#[gpui_kit::test]
fn settings_window_opens_from_welcome_window(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    env.install(cx);

    let welcome_handle = open_welcome(cx, false);
    let initial_windows = cx.windows().len();

    cx.update_window(welcome_handle, |_, window, cx| {
        window.click("welcome-settings", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.windows().len(), initial_windows + 1);

    let settings_handle = cx
        .windows()
        .into_iter()
        .find(|h| *h != welcome_handle)
        .expect("settings window handle");
    render_frame(cx, settings_handle);
    cx.update_window(settings_handle, |_, window, _| {
        assert!(window.find("settings-cat-appearance").visible());
    })
    .unwrap();
}
