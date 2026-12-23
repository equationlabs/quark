//! Core non-UI services for Quark.
//!
//! Provides declarative JSON settings with hot-reload, zero-pollution workspace
//! state persistence, `.gitignore`-aware file tree scanning, and live filesystem watching.

pub mod error;
pub mod fs_ops;
pub mod launcher;
pub mod review;
pub mod search;
pub mod settings;
pub mod state;
pub mod tree;
pub mod watcher;

pub use error::CoreError;
pub use fs_ops::{
    CreateEntryKind, MoveOutcome, copy_workspace_entry, create_workspace_entry,
    delete_workspace_entry, format_copy_name, move_workspace_entry, rename_workspace_entry,
    validate_delete_entry, validate_move_entry, validate_relative_entry_path,
    validate_rename_entry,
};
pub use launcher::{
    LAUNCHER_BINARY_NAME, LAUNCHER_MARKER, LauncherError, LauncherInstallOutcome,
    default_launcher_target_dirs, install_cli_launcher, install_cli_launcher_in_candidates,
    launcher_script_for_app, resolve_app_bundle_from_exe,
};
pub use review::{
    HandoffContext, PrThreadComment, PrThreadHandoff, ReviewComment, ReviewRequestCheck,
    ReviewRequestContext, ReviewRequestFile, ReviewStore, format_comments_for_agent,
    format_pr_threads_for_agent, format_review_request_for_agent,
};
pub use search::{
    FuzzyMatch, SearchMatch, SearchOptions, SearchResults, fuzzy_find_files, search_project,
};
pub use settings::{
    EditorSettings, Locale, Settings, SettingsEvent, SettingsWatcher, SidebarPosition, ThemeMode,
    clamp_font_size, clamp_line_height, clamp_markdown_max_width, clamp_tab_size,
    default_config_dir, detect_system_locale, normalize_gitlab_host, normalize_hex_accent,
};
pub use state::{
    DisplayWindowBounds, MAX_RECENT_WORKSPACES, RecentWorkspaceEntry, RecentWorkspaceTarget,
    RecentWorkspacesStore, SavedWindowBounds, ViewedFilesStore, WindowGeometryStore, WindowKind,
    WindowMode, WorkspaceState, clamp_window_bounds_to_display, default_data_dir,
    format_display_path, remote_gitlab_state_dir, workspace_hash, workspace_state_dir,
};
pub use tree::{FileNode, FileTree, resolve_safe_repo_path};
pub use watcher::{WorkspaceEvent, WorkspaceWatcher};
