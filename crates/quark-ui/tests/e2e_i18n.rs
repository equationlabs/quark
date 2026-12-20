//! Black-box E2E tests for multi-language support (i18n) and first-launch system locale detection (`v1.3.0`).
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_core::{Locale, Settings};
use quark_ui::{LaunchConfig, QuarkEnv, SharedGhRunner, init_app, open_settings_window};

use common::{IsolatedEnv, ScriptedGhRunner, TempGitRepo, open_workspace, render_frame};

#[gpui_kit::test]
fn first_launch_auto_detects_system_locale_when_no_settings_file_exists(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let settings_path = env.settings_path();
    assert!(!settings_path.exists());

    let quark_env = QuarkEnv::isolated(
        env.data_path(),
        settings_path,
        SharedGhRunner::custom(ScriptedGhRunner::with_sample_pr()),
    )
    .with_system_locale(Locale::Es);

    cx.update(|cx| {
        cx.set_global(quark_env);
        init_app(cx);
        open_settings_window(cx);
    });
    cx.run_until_parked();

    let handle = cx
        .windows()
        .into_iter()
        .last()
        .expect("settings window handle");
    render_frame(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert_eq!(
            window.find("settings-cat-appearance").label(),
            Some("Apariencia")
        );
        assert_eq!(
            window.find("settings-cat-typography").label(),
            Some("Tipografía")
        );
        assert_eq!(window.find("settings-cat-editor").label(), Some("Editor"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn changing_language_in_settings_live_updates_ui_and_persists(cx: &mut TestAppContext) {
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

    // Switch through all supported locales via the Settings Window only.
    let cases = [
        ("settings-locale-es", Locale::Es, "Apariencia"),
        ("settings-locale-fr", Locale::Fr, "Apparence"),
        ("settings-locale-de", Locale::De, "Erscheinungsbild"),
        ("settings-locale-it", Locale::It, "Aspetto"),
    ];

    for (btn_id, expected_locale, expected_label) in cases {
        cx.update_window(settings_handle, |_, window, cx| {
            window.click(btn_id, cx);
        })
        .unwrap();
        render_frame(cx, settings_handle);

        cx.update_window(settings_handle, |_, window, _| {
            assert_eq!(
                window.find("settings-cat-appearance").label(),
                Some(expected_label)
            );
        })
        .unwrap();

        let saved = Settings::load_from_path(&env.settings_path()).expect("load saved settings");
        assert_eq!(saved.locale, expected_locale);
    }

    // Reset to Defaults restores English.
    cx.update_window(settings_handle, |_, window, cx| {
        window.click("settings-reset-defaults", cx);
    })
    .unwrap();
    render_frame(cx, settings_handle);

    cx.update_window(settings_handle, |_, window, _| {
        assert_eq!(
            window.find("settings-cat-appearance").label(),
            Some("Appearance")
        );
    })
    .unwrap();
    let reset = Settings::load_from_path(&env.settings_path()).expect("load reset settings");
    assert_eq!(reset.locale, Locale::En);
}
