//! Error types for `quark-core`.

use thiserror::Error;

/// Errors returned by core workspace, settings, tree, and watcher operations.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Underlying filesystem I/O error.
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    /// Failed to parse `~/.config/quark/settings.json`.
    #[error("invalid settings JSON: {0}")]
    InvalidSettings(#[from] serde_json::Error),

    /// Failed to initialize or run a filesystem watcher.
    #[error("filesystem watcher error: {0}")]
    Watch(#[from] notify::Error),

    /// Failed to walk the workspace directory tree.
    #[error("directory walk error: {0}")]
    Walk(#[from] ignore::Error),

    /// Underlying Git inspection error.
    #[error("git error: {0}")]
    Git(#[from] quark_git::GitError),

    /// Invalid search query or pattern.
    #[error("search error: {0}")]
    Search(String),
}
