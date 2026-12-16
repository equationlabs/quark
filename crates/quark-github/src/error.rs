//! Domain and adapter errors for GitHub Pull Request integration.

use thiserror::Error;

/// Errors returned by GitHub CLI / GraphQL operations.
#[derive(Debug, Error)]
pub enum GithubError {
    /// The `gh` binary is not installed or not in `PATH`.
    #[error("GitHub CLI (`gh`) not found in PATH")]
    GhNotFound,

    /// The `gh` CLI is not authenticated.
    #[error("GitHub CLI is not authenticated (run `gh auth login`): {0}")]
    NotAuthenticated(String),

    /// A `gh` command exited with a non-zero status.
    #[error("GitHub CLI command failed: {0}")]
    CommandFailed(String),

    /// Failed to parse JSON returned by `gh`.
    #[error("failed to parse GitHub response: {0}")]
    ParseError(String),

    /// Caller supplied invalid input before invoking `gh`.
    #[error("invalid GitHub input: {0}")]
    InvalidInput(String),
}
