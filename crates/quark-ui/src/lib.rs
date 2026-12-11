//! Native GPUI desktop shell and Tree-sitter editor for Quark.

pub mod assets;
pub mod diff_view;
pub mod http_client;
pub mod language;
pub mod markdown;
pub mod terminal_view;
pub mod theme;
pub mod workspace;

use std::path::PathBuf;

use gpui_kit::component::Root;
use gpui_kit::{AppContext, KeyBinding, Menu, MenuItem, WindowOptions, px, size};

use crate::workspace::WorkspaceView;

gpui_kit::actions!(
    quark,
    [
        Quit,
        ToggleSidebar,
        OpenSettings,
        SaveActiveFile,
        CloseActiveTab,
        OpenFuzzyFinder,
        OpenProjectSearch,
        ToggleTerminal,
        DismissOverlay
    ]
);

/// Active view in the 3-view workspace sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarView {
    #[default]
    Files,
    Changes,
    PullRequests,
}

/// Launch parameters passed from the `quark` CLI binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchConfig {
    /// Repository or directory path to open.
    pub repo_root: PathBuf,
    /// Initial sidebar view (`Files`, `Changes`, or `PullRequests`).
    pub initial_view: SidebarView,
    /// Optional GitHub PR number when launched via `quark pr <number>`.
    pub pr_number: Option<u64>,
    /// Optional remote GitHub `owner/repo` slug when launched via `quark pr <github-url>`.
    pub remote_repo: Option<quark_github::RepoSlug>,
}

/// Launches the native Quark GPUI window.
pub fn run(config: LaunchConfig) {
    gpui_kit::application()
        .with_assets(crate::assets::QuarkAssets)
        .with_http_client(std::sync::Arc::new(
            crate::http_client::QuarkHttpClient::new(),
        ))
        .run(move |cx| {
            gpui_kit::init(cx);
            cx.activate(true);
            cx.set_menus(vec![
                Menu::new("Quark").items([
                    MenuItem::action("Settings...", OpenSettings),
                    MenuItem::separator(),
                    MenuItem::action("Quit Quark", Quit),
                ]),
                Menu::new("File").items([
                    MenuItem::action("Quick Open...", OpenFuzzyFinder),
                    MenuItem::separator(),
                    MenuItem::action("Save", SaveActiveFile),
                    MenuItem::action("Close Tab", CloseActiveTab),
                ]),
                Menu::new("Edit").items([MenuItem::action("Find in Project", OpenProjectSearch)]),
                Menu::new("View").items([
                    MenuItem::action("Toggle Sidebar", ToggleSidebar),
                    MenuItem::action("Toggle Terminal", ToggleTerminal),
                ]),
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.bind_keys([
                KeyBinding::new("cmd-q", Quit, None),
                KeyBinding::new("ctrl-q", Quit, None),
                KeyBinding::new("cmd-b", ToggleSidebar, None),
                KeyBinding::new("cmd-,", OpenSettings, None),
                KeyBinding::new("cmd-s", SaveActiveFile, None),
                KeyBinding::new("cmd-w", CloseActiveTab, None),
                KeyBinding::new("cmd-p", OpenFuzzyFinder, None),
                KeyBinding::new("ctrl-p", OpenFuzzyFinder, None),
                KeyBinding::new("cmd-shift-f", OpenProjectSearch, None),
                KeyBinding::new("ctrl-shift-f", OpenProjectSearch, None),
                KeyBinding::new("ctrl-`", ToggleTerminal, None),
                KeyBinding::new("cmd-j", ToggleTerminal, None),
                KeyBinding::new("ctrl-j", ToggleTerminal, None),
                KeyBinding::new("escape", DismissOverlay, None),
            ]);

            let window_options = WindowOptions {
                window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                    gpui_kit::Bounds::centered(None, size(px(1280.), px(820.)), cx),
                )),
                window_min_size: Some(size(px(800.), px(520.))),
                ..Default::default()
            };

            let launch_cfg = config.clone();
            gpui_kit::open_window(window_options, cx, move |window, cx| {
                let view = cx.new(|cx| WorkspaceView::new(launch_cfg, window, cx));
                cx.new(|cx| Root::new(view, window, cx))
            })
            .detach();
        });
}
