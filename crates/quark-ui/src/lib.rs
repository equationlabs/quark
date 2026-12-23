//! Native GPUI desktop shell and Tree-sitter editor for Quark.

mod assets;
mod chrome;
mod diff_view;
mod http_client;
mod i18n;
mod language;
mod markdown;
mod settings;
mod terminal_view;
mod theme;
mod welcome;
mod workspace;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, Global, KeyBinding, Menu, MenuItem,
    PathPromptOptions, Pixels, PromptLevel, Size, TitlebarOptions, WindowBounds, WindowOptions,
    point, px, size,
};
use quark_core::{
    Locale, RecentWorkspaceTarget, RecentWorkspacesStore, SavedWindowBounds, Settings,
    WindowGeometryStore, WindowKind, WindowMode, clamp_window_bounds_to_display, default_data_dir,
    default_launcher_target_dirs, detect_system_locale, install_cli_launcher_in_candidates,
    resolve_app_bundle_from_exe,
};
use quark_forge::GitlabProjectSlug;
use quark_github::{GhCommandOutput, GhCommandRunner, GithubError, ProcessGhRunner};
use quark_gitlab::{GitlabError, GlabCommandOutput, GlabCommandRunner, ProcessGlabRunner};
use quark_lsp::{LspConnection, LspError, LspServerLauncher, LspServerSpec, ProcessLspLauncher};

use crate::settings::SettingsView;
use crate::welcome::WelcomeView;
use crate::workspace::WorkspaceView;

gpui_kit::actions!(
    quark,
    [
        Quit,
        InstallCliLauncher,
        OpenWelcomeWindow,
        OpenRepository,
        OpenGithubPr,
        NewFile,
        NewFolder,
        RenameEntry,
        DeleteEntry,
        CopyRelativePath,
        RevealInFinder,
        ClearRecentWorkspaces,
        OpenRecent0,
        OpenRecent1,
        OpenRecent2,
        OpenRecent3,
        OpenRecent4,
        OpenRecent5,
        OpenRecent6,
        OpenRecent7,
        OpenRecent8,
        OpenRecent9,
        ToggleSidebar,
        OpenSettings,
        SaveActiveFile,
        CloseActiveTab,
        CloseWindow,
        OpenFuzzyFinder,
        OpenProjectSearch,
        ToggleTerminal,
        MoveTabLeft,
        MoveTabRight,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        DismissOverlay,
        NavigateBack,
        NextDiagnostic,
        PrevDiagnostic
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

/// Launch parameters for opening a Quark workspace window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchConfig {
    /// Repository or directory path to open.
    pub repo_root: PathBuf,
    /// Initial sidebar view (`Files`, `Changes`, or `PullRequests`).
    pub initial_view: SidebarView,
    /// Optional GitHub PR or GitLab MR number/IID.
    pub pr_number: Option<u64>,
    /// Optional remote GitHub `owner/repo` slug.
    pub remote_repo: Option<quark_github::RepoSlug>,
    /// Optional remote GitLab `host/group/project` slug.
    pub remote_gitlab: Option<GitlabProjectSlug>,
}

impl LaunchConfig {
    /// Creates a launch configuration for a local repository directory.
    #[must_use]
    pub fn local(repo_root: PathBuf) -> Self {
        Self {
            repo_root,
            initial_view: SidebarView::PullRequests,
            pr_number: None,
            remote_repo: None,
            remote_gitlab: None,
        }
    }

    /// Creates a launch configuration for a remote GitHub repository or Pull Request.
    #[must_use]
    pub fn remote_github(slug: quark_github::RepoSlug, pr_number: Option<u64>) -> Self {
        Self {
            repo_root: PathBuf::new(),
            initial_view: SidebarView::PullRequests,
            pr_number,
            remote_repo: Some(slug),
            remote_gitlab: None,
        }
    }

    /// Creates a launch configuration for a remote GitLab project or Merge Request.
    #[must_use]
    pub fn remote_gitlab(slug: GitlabProjectSlug, mr_iid: Option<u64>) -> Self {
        Self {
            repo_root: PathBuf::new(),
            initial_view: SidebarView::PullRequests,
            pr_number: mr_iid,
            remote_repo: None,
            remote_gitlab: Some(slug),
        }
    }
}

/// Top-level startup target resolved by `crates/quark`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum LaunchTarget {
    /// Launch the Welcome / Launcher window.
    #[default]
    Welcome,
    /// Launch directly into a repository or remote GitHub PR workspace.
    Workspace(LaunchConfig),
}

/// Shared, thread-safe `gh` CLI runner adapter (production [`ProcessGhRunner`] by default).
#[derive(Clone)]
pub struct SharedGhRunner(Arc<dyn GhCommandRunner + Send + Sync>);

impl SharedGhRunner {
    /// Creates a runner backed by the local `gh` binary.
    #[must_use]
    pub fn process() -> Self {
        Self(Arc::new(ProcessGhRunner))
    }

    /// Creates a runner backed by a custom [`GhCommandRunner`] (used for deterministic tests).
    #[must_use]
    pub fn custom<R>(runner: R) -> Self
    where
        R: GhCommandRunner + Send + Sync + 'static,
    {
        Self(Arc::new(runner))
    }
}

impl GhCommandRunner for SharedGhRunner {
    fn run(&self, working_dir: &Path, args: &[&str]) -> Result<GhCommandOutput, GithubError> {
        self.0.run(working_dir, args)
    }
}

/// Shared, thread-safe `glab` CLI runner adapter (production [`ProcessGlabRunner`] by default).
#[derive(Clone)]
pub struct SharedGlabRunner(Arc<dyn GlabCommandRunner + Send + Sync>);

impl SharedGlabRunner {
    /// Creates a runner backed by the local `glab` binary.
    #[must_use]
    pub fn process() -> Self {
        Self(Arc::new(ProcessGlabRunner))
    }

    /// Creates a runner backed by a custom [`GlabCommandRunner`] (used for deterministic tests).
    #[must_use]
    pub fn custom<R>(runner: R) -> Self
    where
        R: GlabCommandRunner + Send + Sync + 'static,
    {
        Self(Arc::new(runner))
    }
}

impl GlabCommandRunner for SharedGlabRunner {
    fn run(&self, working_dir: &Path, args: &[&str]) -> Result<GlabCommandOutput, GitlabError> {
        self.0.run(working_dir, args)
    }
}

struct MissingGlabStub;

impl GlabCommandRunner for MissingGlabStub {
    fn run(&self, _working_dir: &Path, _args: &[&str]) -> Result<GlabCommandOutput, GitlabError> {
        Err(GitlabError::GlabNotFound)
    }
}

/// Shared, thread-safe LSP server launcher adapter (production [`ProcessLspLauncher`] by default).
#[derive(Clone)]
pub struct SharedLspLauncher(Arc<dyn LspServerLauncher>);

impl SharedLspLauncher {
    /// Creates a launcher that spawns locally installed language server binaries.
    #[must_use]
    pub fn process() -> Self {
        Self(Arc::new(ProcessLspLauncher))
    }

    /// Creates a launcher backed by a custom [`LspServerLauncher`] (used for deterministic tests).
    #[must_use]
    pub fn custom<L>(launcher: L) -> Self
    where
        L: LspServerLauncher + 'static,
    {
        Self(Arc::new(launcher))
    }
}

impl LspServerLauncher for SharedLspLauncher {
    fn spawn(&self, spec: &LspServerSpec, root_dir: &Path) -> Result<LspConnection, LspError> {
        self.0.spawn(spec, root_dir)
    }
}

/// Optional runtime environment overrides stored as a GPUI [`Global`].
///
/// Production builds use native OS storage and [`ProcessGhRunner`] / [`ProcessGlabRunner`];
/// black-box tests install a `TempDir`-backed `QuarkEnv` so parallel runs never touch
/// user data or mutate process environment variables.
#[derive(Clone)]
pub struct QuarkEnv {
    pub data_dir: Option<PathBuf>,
    pub settings_path: Option<PathBuf>,
    pub gh_runner: SharedGhRunner,
    pub glab_runner: SharedGlabRunner,
    pub lsp_launcher: Option<SharedLspLauncher>,
    pub system_locale: Option<Locale>,
}

impl Global for QuarkEnv {}

impl QuarkEnv {
    /// Creates an isolated environment rooted at `data_dir` with a custom `gh` runner
    /// (and an isolated `glab` stub returning `GlabNotFound` unless overridden via [`Self::with_glab_runner`]).
    /// Defaults `system_locale` to `Locale::En` so tests remain deterministic regardless of host OS locale.
    #[must_use]
    pub fn isolated(data_dir: PathBuf, settings_path: PathBuf, gh_runner: SharedGhRunner) -> Self {
        Self {
            data_dir: Some(data_dir),
            settings_path: Some(settings_path),
            gh_runner,
            glab_runner: SharedGlabRunner::custom(MissingGlabStub),
            lsp_launcher: None,
            system_locale: Some(Locale::En),
        }
    }

    /// Overrides the LSP server launcher on this isolated environment.
    #[must_use]
    pub fn with_lsp_launcher(mut self, lsp_launcher: SharedLspLauncher) -> Self {
        self.lsp_launcher = Some(lsp_launcher);
        self
    }

    /// Overrides the `glab` runner on this isolated environment.
    #[must_use]
    pub fn with_glab_runner(mut self, glab_runner: SharedGlabRunner) -> Self {
        self.glab_runner = glab_runner;
        self
    }

    /// Overrides the simulated OS system locale used on first launch.
    #[must_use]
    pub fn with_system_locale(mut self, locale: Locale) -> Self {
        self.system_locale = Some(locale);
        self
    }
}

pub(crate) fn resolve_initial_locale(cx: &App) -> Locale {
    if let Some(locale) = cx
        .try_global::<QuarkEnv>()
        .and_then(|env| env.system_locale)
    {
        return locale;
    }
    detect_system_locale()
}

pub(crate) fn resolve_data_dir(cx: &App) -> Option<PathBuf> {
    if let Some(env) = cx.try_global::<QuarkEnv>() {
        return env.data_dir.clone();
    }
    default_data_dir()
}

pub(crate) fn resolve_settings_path(cx: &App) -> PathBuf {
    if let Some(path) = cx
        .try_global::<QuarkEnv>()
        .and_then(|env| env.settings_path.clone())
    {
        return path;
    }
    Settings::default_path()
        .unwrap_or_else(|| PathBuf::from("Library/Application Support/Quark/settings.json"))
}

pub(crate) fn resolve_gh_runner(cx: &App) -> SharedGhRunner {
    cx.try_global::<QuarkEnv>()
        .map_or_else(SharedGhRunner::process, |env| env.gh_runner.clone())
}

pub(crate) fn resolve_glab_runner(cx: &App) -> SharedGlabRunner {
    cx.try_global::<QuarkEnv>()
        .map_or_else(SharedGlabRunner::process, |env| env.glab_runner.clone())
}

pub(crate) fn resolve_lsp_launcher(cx: &App) -> Option<SharedLspLauncher> {
    if let Some(env) = cx.try_global::<QuarkEnv>() {
        return env.lsp_launcher.clone();
    }
    Some(SharedLspLauncher::process())
}

struct AppSettings(Entity<Settings>);

impl Global for AppSettings {}

#[derive(Default)]
struct SettingsWindowHandle(Option<AnyWindowHandle>);

impl Global for SettingsWindowHandle {}

#[derive(Default)]
struct QuittingApp(bool);

impl Global for QuittingApp {}

/// Returns the reactive global [`Settings`] entity.
pub(crate) fn app_settings_entity(cx: &App) -> Entity<Settings> {
    cx.global::<AppSettings>().0.clone()
}

/// Returns a cloned snapshot of the current application [`Settings`].
pub(crate) fn current_settings(cx: &App) -> Settings {
    app_settings_entity(cx).read(cx).clone()
}

/// Applies `mutate` to a copy of the current [`Settings`], atomically persists it
/// to native OS storage, and notifies all observing windows.
pub(crate) fn update_app_settings(
    cx: &mut App,
    mutate: impl FnOnce(&mut Settings),
) -> Result<Settings, String> {
    let mut updated = current_settings(cx);
    let prev_locale = updated.locale;
    mutate(&mut updated);
    let path = resolve_settings_path(cx);
    updated
        .save_to_path(&path)
        .map_err(|err| format!("Failed to save settings: {err}"))?;
    let entity = app_settings_entity(cx);
    let snapshot = updated.clone();
    entity.update(cx, |state, cx| {
        *state = snapshot;
        cx.notify();
    });
    if updated.locale != prev_locale {
        refresh_app_menus(cx);
    }
    Ok(updated)
}

/// Clears the singleton Settings window handle when that window closes.
pub(crate) fn clear_settings_window_handle(handle: AnyWindowHandle, cx: &mut App) {
    if cx.has_global::<SettingsWindowHandle>() {
        let slot = cx.global_mut::<SettingsWindowHandle>();
        if slot.0 == Some(handle) {
            slot.0 = None;
        }
    }
}

/// Schedules reopening the Welcome Window if closing a Workspace leaves no other open windows
/// and the user did not explicitly quit the app.
pub(crate) fn schedule_welcome_if_no_windows(closing_window: AnyWindowHandle, cx: &mut App) {
    cx.defer(move |cx| {
        let no_other_windows = cx.windows().iter().all(|w| *w == closing_window);
        if no_other_windows && !cx.try_global::<QuittingApp>().is_some_and(|q| q.0) {
            open_welcome_window(false, cx);
        }
    });
}

/// Initializes GPUI Kit, menus, global actions, and keyboard bindings for Quark.
pub fn init_app(cx: &mut App) {
    gpui_kit::init(cx);
    let initial_settings =
        Settings::load_or_detect(&resolve_settings_path(cx), resolve_initial_locale(cx))
            .unwrap_or_default();
    let settings_entity = cx.new(|_| initial_settings);
    cx.set_global(AppSettings(settings_entity));
    cx.set_global(SettingsWindowHandle::default());
    cx.set_global(QuittingApp(false));
    refresh_app_menus(cx);

    cx.on_action(|_: &Quit, cx| {
        cx.set_global(QuittingApp(true));
        cx.quit();
    });
    cx.on_action(|_: &OpenSettings, cx| {
        open_settings_window(cx);
    });
    cx.on_action(|_: &InstallCliLauncher, cx| {
        install_cli_launcher_action(cx);
    });
    cx.on_action(|_: &OpenWelcomeWindow, cx| {
        open_welcome_window(false, cx);
    });
    cx.on_action(|_: &OpenRepository, cx| {
        open_repository_picker(None, cx);
    });
    cx.on_action(|_: &OpenGithubPr, cx| {
        open_welcome_window(true, cx);
    });
    cx.on_action(|_: &ClearRecentWorkspaces, cx| {
        if let Some(dir) = resolve_data_dir(cx) {
            let store = RecentWorkspacesStore::default();
            if let Err(err) = store.save(&dir) {
                eprintln!("Failed to clear recent workspaces: {err}");
            }
        }
        refresh_app_menus(cx);
    });
    register_open_recent_actions(cx);

    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("cmd-n", NewFile, None),
        KeyBinding::new("cmd-alt-n", NewFolder, None),
        KeyBinding::new("f2", RenameEntry, None),
        KeyBinding::new("cmd-backspace", DeleteEntry, Some("Workspace && !Input")),
        KeyBinding::new("cmd-shift-backspace", DeleteEntry, None),
        KeyBinding::new(
            "cmd-c",
            gpui_kit::component::input::Copy,
            Some("Workspace && !Input && !Terminal"),
        ),
        KeyBinding::new(
            "cmd-x",
            gpui_kit::component::input::Cut,
            Some("Workspace && !Input && !Terminal"),
        ),
        KeyBinding::new(
            "cmd-v",
            gpui_kit::component::input::Paste,
            Some("Workspace && !Input && !Terminal"),
        ),
        KeyBinding::new("cmd-alt-c", CopyRelativePath, None),
        KeyBinding::new("cmd-alt-r", RevealInFinder, None),
        KeyBinding::new("cmd-shift-n", OpenWelcomeWindow, None),
        KeyBinding::new("cmd-o", OpenRepository, None),
        KeyBinding::new("ctrl-o", OpenRepository, None),
        KeyBinding::new("cmd-shift-o", OpenGithubPr, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-s", SaveActiveFile, None),
        KeyBinding::new("cmd-w", CloseActiveTab, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("cmd-p", OpenFuzzyFinder, None),
        KeyBinding::new("ctrl-p", OpenFuzzyFinder, None),
        KeyBinding::new("cmd-f", gpui_kit::component::input::Search, None),
        KeyBinding::new("cmd-shift-f", OpenProjectSearch, Some("Input")),
        KeyBinding::new("cmd-shift-f", OpenProjectSearch, None),
        KeyBinding::new("ctrl-shift-f", OpenProjectSearch, None),
        KeyBinding::new("ctrl-`", ToggleTerminal, None),
        KeyBinding::new("cmd-j", ToggleTerminal, None),
        KeyBinding::new("ctrl-j", ToggleTerminal, None),
        KeyBinding::new("cmd-ctrl-left", MoveTabLeft, None),
        KeyBinding::new("cmd-ctrl-right", MoveTabRight, None),
        KeyBinding::new("ctrl-shift-pageup", MoveTabLeft, None),
        KeyBinding::new("ctrl-shift-pagedown", MoveTabRight, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("cmd-c", gpui_kit::component::input::Copy, Some("Terminal")),
        KeyBinding::new("cmd-v", gpui_kit::component::input::Paste, Some("Terminal")),
        KeyBinding::new("escape", DismissOverlay, None),
        KeyBinding::new(
            "f12",
            gpui_kit::component::input::GoToDefinition,
            Some("Input && mode == editor"),
        ),
        KeyBinding::new("ctrl--", NavigateBack, None),
        KeyBinding::new("f8", NextDiagnostic, None),
        KeyBinding::new("shift-f8", PrevDiagnostic, None),
    ]);
}

/// Launches the native Quark GPUI desktop application.
pub fn run(target: LaunchTarget) {
    let app = gpui_kit::application()
        .with_assets(crate::assets::QuarkAssets)
        .with_http_client(std::sync::Arc::new(
            crate::http_client::QuarkHttpClient::new(),
        ));
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            open_welcome_window(false, cx);
        }
    });
    app.run(move |cx| {
        init_app(cx);
        cx.activate(true);

        match target.clone() {
            LaunchTarget::Welcome => open_welcome_window(false, cx),
            LaunchTarget::Workspace(config) => open_workspace_window(config, cx),
        }
    });
}

/// Rebuilds the macOS application menu bar, syncing `File → Open Recent` and active locale.
pub fn refresh_app_menus(cx: &mut App) {
    let t = &i18n::strings(current_settings(cx).locale).menu;
    let recent_items = build_open_recent_menu_items(cx);
    cx.set_menus(vec![
        Menu::new("Quark").items([
            MenuItem::action(t.app_settings, OpenSettings),
            MenuItem::action(t.install_cli_launcher, InstallCliLauncher),
            MenuItem::separator(),
            MenuItem::action(t.quit_quark, Quit),
        ]),
        Menu::new(t.file_menu).items([
            MenuItem::action(t.new_file, NewFile),
            MenuItem::action(t.new_folder, NewFolder),
            MenuItem::action(t.rename_entry, RenameEntry),
            MenuItem::action(t.delete_entry, DeleteEntry),
            MenuItem::action(t.copy_relative_path, CopyRelativePath),
            MenuItem::action(t.reveal_in_finder, RevealInFinder),
            MenuItem::separator(),
            MenuItem::action(t.welcome_window, OpenWelcomeWindow),
            MenuItem::action(t.open_repository, OpenRepository),
            MenuItem::action(t.open_remote, OpenGithubPr),
            MenuItem::submenu(Menu::new(t.open_recent).items(recent_items)),
            MenuItem::separator(),
            MenuItem::action(t.quick_open, OpenFuzzyFinder),
            MenuItem::separator(),
            MenuItem::action(t.save, SaveActiveFile),
            MenuItem::action(t.close_tab, CloseActiveTab),
            MenuItem::action(t.close_window, CloseWindow),
        ]),
        Menu::new(t.edit_menu).items([
            MenuItem::action(t.undo, gpui_kit::component::input::Undo),
            MenuItem::action(t.redo, gpui_kit::component::input::Redo),
            MenuItem::separator(),
            MenuItem::action(t.cut, gpui_kit::component::input::Cut),
            MenuItem::action(t.copy, gpui_kit::component::input::Copy),
            MenuItem::action(t.paste, gpui_kit::component::input::Paste),
            MenuItem::separator(),
            MenuItem::action(t.find_in_file, gpui_kit::component::input::Search),
            MenuItem::action(t.find_in_project, OpenProjectSearch),
        ]),
        Menu::new(t.selection_menu).items([MenuItem::action(
            t.select_all,
            gpui_kit::component::input::SelectAll,
        )]),
        Menu::new(t.view_menu).items([
            MenuItem::action(t.toggle_sidebar, ToggleSidebar),
            MenuItem::action(t.toggle_terminal, ToggleTerminal),
            MenuItem::separator(),
            MenuItem::action(t.move_tab_left, MoveTabLeft),
            MenuItem::action(t.move_tab_right, MoveTabRight),
            MenuItem::separator(),
            MenuItem::action(t.zoom_in, ZoomIn),
            MenuItem::action(t.zoom_out, ZoomOut),
            MenuItem::action(t.zoom_reset, ZoomReset),
        ]),
    ]);
}

/// Opens the centered Welcome / Launcher window on the last used display (if still connected).
pub fn open_welcome_window(focus_pr_input: bool, cx: &mut App) {
    let display_id = load_last_display_id(cx);
    let default_size = size(px(720.), px(620.));
    let min_size = size(px(620.), px(440.));
    let window_options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Quark".into()),
            ..Default::default()
        }),
        display_id,
        window_bounds: Some(resolve_window_bounds(
            WindowKind::Welcome,
            display_id,
            default_size,
            min_size,
            cx,
        )),
        window_min_size: Some(min_size),
        ..Default::default()
    };

    gpui_kit::open_window(window_options, cx, move |window, cx| {
        cx.new(|cx| WelcomeView::new(focus_pr_input, window, cx))
    })
    .detach();
}

/// Opens the singleton native Settings Window, or focuses it if already open.
pub fn open_settings_window(cx: &mut App) {
    if let Some(existing) = cx.try_global::<SettingsWindowHandle>().and_then(|g| g.0)
        && cx.windows().contains(&existing)
    {
        let _ = existing.update(cx, |_, window, _| {
            window.activate_window();
        });
        return;
    }

    let display_id = active_display_id(cx).or_else(|| load_last_display_id(cx));
    let title = i18n::strings(current_settings(cx).locale)
        .settings
        .window_title;
    let default_size = size(px(960.), px(720.));
    let min_size = size(px(760.), px(520.));
    let window_options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        display_id,
        window_bounds: Some(resolve_window_bounds(
            WindowKind::Settings,
            display_id,
            default_size,
            min_size,
            cx,
        )),
        window_min_size: Some(min_size),
        ..Default::default()
    };

    gpui_kit::open_window(window_options, cx, |window, cx| {
        let handle = window.window_handle();
        if cx.has_global::<SettingsWindowHandle>() {
            cx.global_mut::<SettingsWindowHandle>().0 = Some(handle);
        } else {
            cx.set_global(SettingsWindowHandle(Some(handle)));
        }
        cx.new(|cx| SettingsView::new(window, cx))
    })
    .detach();
}

/// Records the target in `recent_workspaces.json`, refreshes menus, and opens a Workspace Window.
pub fn open_workspace_window(config: LaunchConfig, cx: &mut App) {
    let display_id = active_display_id(cx).or_else(|| load_last_display_id(cx));
    open_workspace_window_on_display(config, display_id, cx);
}

/// Opens a Workspace Window centered on the given display (or primary display if `None`).
pub fn open_workspace_window_on_display(
    config: LaunchConfig,
    display_id: Option<gpui_kit::DisplayId>,
    cx: &mut App,
) {
    if let Some(dir) = resolve_data_dir(cx) {
        let mut store = RecentWorkspacesStore::load_or_default(&dir);
        if let Some(slug) = &config.remote_repo {
            store.record_remote_github(&slug.owner, &slug.name, config.pr_number);
        } else if let Some(slug) = &config.remote_gitlab {
            store.record_remote_gitlab(&slug.host, &slug.project_path, config.pr_number);
        } else {
            store.record_local(&config.repo_root);
        }
        if let Err(err) = store.save(&dir) {
            eprintln!("Failed to save recent workspaces: {err}");
        }
    }
    refresh_app_menus(cx);

    let default_size = size(px(1280.), px(820.));
    let min_size = size(px(800.), px(520.));
    let window_options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Quark".into()),
            ..Default::default()
        }),
        display_id,
        window_bounds: Some(resolve_window_bounds(
            WindowKind::Workspace,
            display_id,
            default_size,
            min_size,
            cx,
        )),
        window_min_size: Some(min_size),
        ..Default::default()
    };

    gpui_kit::open_window(window_options, cx, move |window, cx| {
        cx.new(|cx| WorkspaceView::new(config, window, cx))
    })
    .detach();
}

fn display_id_for_handle(handle: AnyWindowHandle, cx: &mut App) -> Option<gpui_kit::DisplayId> {
    handle
        .update(cx, |_, window, cx| window.display(cx).map(|d| d.id()))
        .ok()
        .flatten()
}

fn active_display_id(cx: &mut App) -> Option<gpui_kit::DisplayId> {
    cx.active_window()
        .and_then(|handle| display_id_for_handle(handle, cx))
}

pub(crate) fn save_window_geometry(kind: WindowKind, window: &gpui_kit::Window, cx: &App) {
    let Some(dir) = resolve_data_dir(cx) else {
        return;
    };
    let Some(uuid) = window
        .display(cx)
        .and_then(|d| d.uuid().ok())
        .map(|u| u.to_string())
    else {
        return;
    };
    let wb = window.window_bounds();
    let mode = match wb {
        WindowBounds::Windowed(_) => WindowMode::Windowed,
        WindowBounds::Maximized(_) => WindowMode::Maximized,
        WindowBounds::Fullscreen(_) => WindowMode::Fullscreen,
    };
    let bounds = wb.get_bounds();
    let saved = SavedWindowBounds {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width),
        height: f32::from(bounds.size.height),
        mode,
    };
    if saved.width <= 0.0 || saved.height <= 0.0 {
        return;
    }

    let mut store = WindowGeometryStore::load_or_default(&dir);
    store.record(&uuid, kind, saved);
    let _ = store.save(&dir);
}

fn resolve_window_bounds(
    kind: WindowKind,
    display_id: Option<gpui_kit::DisplayId>,
    default_size: Size<Pixels>,
    min_size: Size<Pixels>,
    cx: &App,
) -> WindowBounds {
    let fallback = WindowBounds::centered(display_id, default_size, cx);
    let Some(dir) = resolve_data_dir(cx) else {
        return fallback;
    };
    let display = display_id
        .and_then(|id| cx.find_display(id))
        .or_else(|| cx.primary_display());
    let Some(display) = display else {
        return fallback;
    };
    let Ok(uuid) = display.uuid() else {
        return fallback;
    };
    let store = WindowGeometryStore::load_or_default(&dir);
    let Some(saved) = store.bounds_for(&uuid.to_string(), kind) else {
        return fallback;
    };
    let visible = display.visible_bounds();
    let Some(clamped) = clamp_window_bounds_to_display(
        saved,
        f32::from(visible.origin.x),
        f32::from(visible.origin.y),
        f32::from(visible.size.width),
        f32::from(visible.size.height),
        f32::from(min_size.width),
        f32::from(min_size.height),
    ) else {
        return fallback;
    };
    let bounds = Bounds {
        origin: point(px(clamped.x), px(clamped.y)),
        size: size(px(clamped.width), px(clamped.height)),
    };
    match clamped.mode {
        WindowMode::Windowed => WindowBounds::Windowed(bounds),
        WindowMode::Maximized => WindowBounds::Maximized(bounds),
        WindowMode::Fullscreen => WindowBounds::Fullscreen(bounds),
    }
}

fn load_last_display_id(cx: &App) -> Option<gpui_kit::DisplayId> {
    let dir = resolve_data_dir(cx)?;
    let store = WindowGeometryStore::load_or_default(&dir);
    let saved = store.last_display_uuid?;
    let saved = saved.trim();
    if saved.is_empty() {
        return None;
    }
    cx.displays()
        .into_iter()
        .find(|d| d.uuid().ok().is_some_and(|u| u.to_string() == saved))
        .map(|d| d.id())
}

/// Opens the native folder picker (`NSOpenPanel` on macOS) to select a local repository.
pub fn open_repository_picker(close_window: Option<AnyWindowHandle>, cx: &mut App) {
    let target_display = close_window
        .and_then(|handle| display_id_for_handle(handle, cx))
        .or_else(|| active_display_id(cx));
    let prompt = i18n::strings(current_settings(cx).locale)
        .menu
        .open_repository;
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(prompt.into()),
    });

    cx.spawn(async move |cx| {
        if let Ok(Ok(Some(paths))) = receiver.await
            && let Some(path) = paths.into_iter().next()
        {
            cx.update(|cx| {
                open_workspace_window_on_display(LaunchConfig::local(path), target_display, cx);
                if let Some(handle) = close_window {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            });
        }
    })
    .detach();
}

/// Records a local repository path (e.g. after switching worktrees) and refreshes app menus.
pub fn record_local_recent_and_refresh_menus(repo_root: &Path, cx: &mut App) {
    if let Some(dir) = resolve_data_dir(cx) {
        let mut store = RecentWorkspacesStore::load_or_default(&dir);
        store.record_local(repo_root);
        if let Err(err) = store.save(&dir) {
            eprintln!("Failed to save recent workspaces: {err}");
        }
    }
    refresh_app_menus(cx);
}

fn build_open_recent_menu_items(cx: &App) -> Vec<MenuItem> {
    let entries = resolve_data_dir(cx)
        .as_deref()
        .map(RecentWorkspacesStore::load_or_default)
        .unwrap_or_default()
        .entries;

    let mut items = Vec::new();
    for (idx, entry) in entries.into_iter().take(10).enumerate() {
        let item = match idx {
            0 => MenuItem::action(entry.label, OpenRecent0),
            1 => MenuItem::action(entry.label, OpenRecent1),
            2 => MenuItem::action(entry.label, OpenRecent2),
            3 => MenuItem::action(entry.label, OpenRecent3),
            4 => MenuItem::action(entry.label, OpenRecent4),
            5 => MenuItem::action(entry.label, OpenRecent5),
            6 => MenuItem::action(entry.label, OpenRecent6),
            7 => MenuItem::action(entry.label, OpenRecent7),
            8 => MenuItem::action(entry.label, OpenRecent8),
            _ => MenuItem::action(entry.label, OpenRecent9),
        };
        items.push(item);
    }

    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    let clear_label = i18n::strings(current_settings(cx).locale).menu.clear_recent;
    items.push(MenuItem::action(clear_label, ClearRecentWorkspaces));
    items
}

fn open_recent_by_index(index: usize, cx: &mut App) {
    let Some(dir) = resolve_data_dir(cx) else {
        return;
    };
    let store = RecentWorkspacesStore::load_or_default(&dir);
    let Some(entry) = store.entries.get(index) else {
        return;
    };

    match &entry.target {
        RecentWorkspaceTarget::Local { path } => {
            if path.is_dir() {
                open_workspace_window(LaunchConfig::local(path.clone()), cx);
            } else {
                open_welcome_window(false, cx);
            }
        }
        RecentWorkspaceTarget::RemoteGithub {
            owner,
            repo,
            pr_number,
        } => {
            let slug = quark_github::RepoSlug {
                owner: owner.clone(),
                name: repo.clone(),
            };
            open_workspace_window(LaunchConfig::remote_github(slug, *pr_number), cx);
        }
        RecentWorkspaceTarget::RemoteGitlab {
            host,
            project_path,
            mr_iid,
        } => {
            let slug = GitlabProjectSlug {
                host: host.clone(),
                project_path: project_path.clone(),
            };
            open_workspace_window(LaunchConfig::remote_gitlab(slug, *mr_iid), cx);
        }
    }
}

fn register_open_recent_actions(cx: &mut App) {
    cx.on_action(|_: &OpenRecent0, cx| open_recent_by_index(0, cx));
    cx.on_action(|_: &OpenRecent1, cx| open_recent_by_index(1, cx));
    cx.on_action(|_: &OpenRecent2, cx| open_recent_by_index(2, cx));
    cx.on_action(|_: &OpenRecent3, cx| open_recent_by_index(3, cx));
    cx.on_action(|_: &OpenRecent4, cx| open_recent_by_index(4, cx));
    cx.on_action(|_: &OpenRecent5, cx| open_recent_by_index(5, cx));
    cx.on_action(|_: &OpenRecent6, cx| open_recent_by_index(6, cx));
    cx.on_action(|_: &OpenRecent7, cx| open_recent_by_index(7, cx));
    cx.on_action(|_: &OpenRecent8, cx| open_recent_by_index(8, cx));
    cx.on_action(|_: &OpenRecent9, cx| open_recent_by_index(9, cx));
}

fn install_cli_launcher_action(cx: &mut App) {
    let app_bundle = std::env::current_exe()
        .ok()
        .and_then(|exe| resolve_app_bundle_from_exe(&exe))
        .or_else(|| {
            let fallback = PathBuf::from("/Applications/Quark.app");
            fallback.is_dir().then_some(fallback)
        });

    let Some(app_bundle) = app_bundle else {
        show_launcher_prompt(
            PromptLevel::Warning,
            "Quark.app Not Found",
            "Move Quark.app to /Applications and launch it from there before installing the command-line launcher.",
            cx,
        );
        return;
    };

    let home = std::env::var_os("HOME").map(PathBuf::from);
    let candidates = default_launcher_target_dirs(home.as_deref());
    match install_cli_launcher_in_candidates(&app_bundle, &candidates) {
        Ok(outcome) => {
            let verb = if outcome.was_updated {
                "Updated"
            } else {
                "Installed"
            };
            let path_hint = outcome
                .installed_path
                .parent()
                .filter(|dir| *dir != Path::new("/usr/local/bin"))
                .map(|dir| {
                    format!(
                        "\n\nEnsure {} is on your PATH, then run `quark .` from any repository.",
                        dir.display()
                    )
                })
                .unwrap_or_else(|| {
                    "\n\nRun `quark .` from any repository to open it in Quark.".into()
                });
            let detail = format!(
                "{verb} `quark` at {} -> {}.{}",
                outcome.installed_path.display(),
                outcome.app_bundle.display(),
                path_hint
            );
            show_launcher_prompt(
                PromptLevel::Info,
                "Command-Line Launcher Ready",
                &detail,
                cx,
            );
        }
        Err(err) => {
            show_launcher_prompt(
                PromptLevel::Warning,
                "Failed to Install Command-Line Launcher",
                &err.to_string(),
                cx,
            );
        }
    }
}

fn show_launcher_prompt(level: PromptLevel, message: &str, detail: &str, cx: &mut App) {
    if let Some(handle) = cx.active_window() {
        let _ = handle.update(cx, |_, window, cx| {
            let prompt = window.prompt(level, message, Some(detail), &["OK"], cx);
            cx.spawn(async move |_| {
                let _ = prompt.await;
            })
            .detach();
        });
    } else {
        eprintln!("{message}: {detail}");
    }
}
