//! Black-box E2E tests for lightweight LSP support (`v1.4.0`).
#![allow(clippy::expect_used, clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gpui_kit::component::input::GoToDefinition;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use quark_lsp::{LspConnection, LspError, LspServerLauncher, LspServerSpec, path_to_uri};
use quark_ui::{
    LaunchConfig, NavigateBack, QuarkEnv, SharedGhRunner, SharedLspLauncher, SidebarView, init_app,
};
use serde_json::{Value, json};
use tempfile::tempdir;

use common::{IsolatedEnv, ScriptedGhRunner, TempGitRepo, open_workspace, render_frame};

#[derive(Clone)]
struct FakeLspLauncher {
    definition_target: Option<PathBuf>,
    publish_diagnostics_on_open: bool,
}

impl LspServerLauncher for FakeLspLauncher {
    fn spawn(&self, _spec: &LspServerSpec, _root_dir: &Path) -> Result<LspConnection, LspError> {
        let (client_tx, server_rx) = mpsc::channel::<Value>();
        let (server_tx, client_rx) = mpsc::channel::<Value>();
        let def_target = self.definition_target.clone();
        let publish_diags = self.publish_diagnostics_on_open;

        thread::spawn(move || {
            while let Ok(msg) = server_rx.recv() {
                let method = msg.get("method").and_then(Value::as_str);
                let id = msg.get("id").cloned();
                match method {
                    Some("initialize") => {
                        let _ = server_tx.send(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": { "capabilities": {} }
                        }));
                    }
                    Some("textDocument/didOpen") if publish_diags => {
                        let uri = msg["params"]["textDocument"]["uri"].clone();
                        let _ = server_tx.send(json!({
                            "jsonrpc": "2.0",
                            "method": "textDocument/publishDiagnostics",
                            "params": {
                                "uri": uri,
                                "diagnostics": [
                                    {
                                        "range": {
                                            "start": { "line": 0, "character": 0 },
                                            "end": { "line": 0, "character": 2 }
                                        },
                                        "severity": 1,
                                        "message": "syntax error"
                                    },
                                    {
                                        "range": {
                                            "start": { "line": 1, "character": 0 },
                                            "end": { "line": 1, "character": 3 }
                                        },
                                        "severity": 2,
                                        "message": "unused variable"
                                    }
                                ]
                            }
                        }));
                    }
                    Some("textDocument/definition") => {
                        let result = if let Some(target) = &def_target {
                            let target_uri = path_to_uri(target).expect("target uri");
                            json!([{
                                "targetUri": target_uri.as_str(),
                                "targetRange": {
                                    "start": { "line": 1, "character": 0 },
                                    "end": { "line": 1, "character": 6 }
                                },
                                "targetSelectionRange": {
                                    "start": { "line": 1, "character": 0 },
                                    "end": { "line": 1, "character": 6 }
                                }
                            }])
                        } else {
                            json!(null)
                        };
                        let _ = server_tx.send(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": result
                        }));
                    }
                    Some("shutdown") => {
                        let _ = server_tx.send(json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": null
                        }));
                    }
                    Some("exit") => break,
                    _ => {}
                }
            }
        });

        Ok(LspConnection {
            sender: client_tx,
            receiver: client_rx,
            process_guard: None,
        })
    }
}

fn install_env_with_lsp(cx: &mut TestAppContext, launcher: FakeLspLauncher) {
    let env = IsolatedEnv::new();
    let quark_env = QuarkEnv::isolated(
        env.data_path(),
        env.settings_path(),
        SharedGhRunner::custom(ScriptedGhRunner::with_sample_pr()),
    )
    .with_lsp_launcher(SharedLspLauncher::custom(launcher));

    cx.update(|cx| {
        cx.set_global(quark_env);
        init_app(cx);
    });
    // Leak TempDir guard so storage stays alive for the test duration.
    std::mem::forget(env);
}

fn pump_lsp(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle) {
    for _ in 0..8 {
        cx.executor().advance_clock(Duration::from_millis(60));
        cx.run_until_parked();
        render_frame(cx, handle);
        thread::sleep(Duration::from_millis(15));
    }
}

fn open_file_via_fuzzy(cx: &mut TestAppContext, handle: gpui_kit::AnyWindowHandle, query: &str) {
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(quark_ui::OpenFuzzyFinder), cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.input(query, cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.press("enter", cx);
    })
    .unwrap();
    pump_lsp(cx, handle);
}

#[gpui_kit::test]
fn lsp_displays_diagnostics_and_updates_status_bar(cx: &mut TestAppContext) {
    let repo = TempGitRepo::new();
    let main_rs = repo.root().join("src/main.rs");
    fs::create_dir_all(main_rs.parent().unwrap()).unwrap();
    fs::write(&main_rs, "fn main() {\n    let x = 1;\n}\n").unwrap();

    install_env_with_lsp(
        cx,
        FakeLspLauncher {
            definition_target: None,
            publish_diagnostics_on_open: true,
        },
    );

    let mut cfg = LaunchConfig::local(repo.root());
    cfg.initial_view = SidebarView::Files;
    let handle = open_workspace(cx, cfg);

    open_file_via_fuzzy(cx, handle, "main.rs");

    cx.update_window(handle, |_, window, _| {
        assert_eq!(
            window.find("status-lsp-server").label(),
            Some("LSP: rust-analyzer")
        );
        assert_eq!(
            window.find("status-lsp-diagnostics").label(),
            Some("✕ 1  ▲ 1")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn lsp_go_to_definition_opens_target_file_and_navigates_back(cx: &mut TestAppContext) {
    let repo = TempGitRepo::new();
    let src = repo.root().join("src");
    fs::create_dir_all(&src).unwrap();
    let main_rs = src.join("main.rs");
    let helper_rs = src.join("helper.rs");
    fs::write(&main_rs, "fn main() { helper(); }\n").unwrap();
    fs::write(&helper_rs, "// helper\npub fn helper() {}\n").unwrap();

    install_env_with_lsp(
        cx,
        FakeLspLauncher {
            definition_target: Some(helper_rs.clone()),
            publish_diagnostics_on_open: false,
        },
    );

    let mut cfg = LaunchConfig::local(repo.root());
    cfg.initial_view = SidebarView::Files;
    let handle = open_workspace(cx, cfg);

    open_file_via_fuzzy(cx, handle, "main.rs");

    cx.update_window(handle, |_, window, cx| {
        window.click("workspace-editor", cx);
        window.press("up", cx);
        window.press("home", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(GoToDefinition), cx);
    })
    .unwrap();
    pump_lsp(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find(("tab", 0usize)).label(), Some("main.rs"));
        assert_eq!(window.find(("tab", 1usize)).label(), Some("helper.rs"));
        assert_eq!(
            window.find("status-lsp-server").label(),
            Some("LSP: rust-analyzer")
        );
    })
    .unwrap();

    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(NavigateBack), cx);
    })
    .unwrap();
    pump_lsp(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find(("tab", 0usize)).label(), Some("main.rs"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn lsp_blocks_definition_outside_repository(cx: &mut TestAppContext) {
    let repo = TempGitRepo::new();
    let outside_dir = tempdir().unwrap();
    let outside_file = outside_dir.path().join("secret.rs");
    fs::write(&outside_file, "pub fn secret() {}\n").unwrap();

    let src = repo.root().join("src");
    fs::create_dir_all(&src).unwrap();
    let main_rs = src.join("main.rs");
    fs::write(&main_rs, "fn main() { secret(); }\n").unwrap();

    install_env_with_lsp(
        cx,
        FakeLspLauncher {
            definition_target: Some(outside_file.clone()),
            publish_diagnostics_on_open: false,
        },
    );

    let mut cfg = LaunchConfig::local(repo.root());
    cfg.initial_view = SidebarView::Files;
    let handle = open_workspace(cx, cfg);

    open_file_via_fuzzy(cx, handle, "main.rs");

    cx.update_window(handle, |_, window, cx| {
        window.click("workspace-editor", cx);
        window.press("up", cx);
        window.press("home", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(GoToDefinition), cx);
    })
    .unwrap();
    pump_lsp(cx, handle);

    cx.update_window(handle, |_, window, _| {
        let note_el = window.find("status-bar-note");
        let note = note_el.label().unwrap_or_default();
        assert!(
            note.contains("Definition is outside repository"),
            "expected outside-repo notice, got {note:?}"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn go_to_definition_fallback_works_without_any_lsp_server(cx: &mut TestAppContext) {
    let env = IsolatedEnv::new();
    let repo = TempGitRepo::new();
    let src = repo.root().join("src");
    fs::create_dir_all(&src).unwrap();
    let main_rs = src.join("main.rs");
    let helper_rs = src.join("helper.rs");
    // Single-token file so any cursor position sits on the `helper` symbol.
    fs::write(&main_rs, "helper();").unwrap();
    fs::write(&helper_rs, "// comment\npub fn helper() {}\n").unwrap();

    // IsolatedEnv installs QuarkEnv with lsp_launcher = None (zero LSP servers).
    env.install(cx);

    let mut cfg = LaunchConfig::local(repo.root());
    cfg.initial_view = SidebarView::Files;
    let handle = open_workspace(cx, cfg);

    open_file_via_fuzzy(cx, handle, "main.rs");

    cx.update_window(handle, |_, window, cx| {
        window.click("workspace-editor", cx);
        window.press("up", cx);
        window.press("home", cx);
    })
    .unwrap();
    render_frame(cx, handle);
    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(GoToDefinition), cx);
    })
    .unwrap();
    pump_lsp(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find(("tab", 0usize)).label(), Some("main.rs"));
        assert_eq!(window.find(("tab", 1usize)).label(), Some("helper.rs"));
    })
    .unwrap();

    cx.update_window(handle, |_, window, cx| {
        window.dispatch_action(Box::new(NavigateBack), cx);
    })
    .unwrap();
    pump_lsp(cx, handle);

    cx.update_window(handle, |_, window, _| {
        assert_eq!(window.find(("tab", 0usize)).label(), Some("main.rs"));
    })
    .unwrap();
}
