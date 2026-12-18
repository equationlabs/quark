//! Domain and adapter errors for GitLab Merge Request integration.

use thiserror::Error;

/// Errors returned by GitLab CLI (`glab`) / GraphQL operations.
#[derive(Debug, Error)]
pub enum GitlabError {
    /// The `glab` binary is not installed or not in `PATH`.
    #[error("GitLab CLI (`glab`) not found in PATH")]
    GlabNotFound,

    /// The `glab` CLI is not authenticated.
    #[error("GitLab CLI is not authenticated (run `glab auth login`): {0}")]
    NotAuthenticated(String),

    /// A `glab` command exited with a non-zero status.
    #[error("GitLab CLI command failed: {0}")]
    CommandFailed(String),

    /// Failed to parse JSON returned by `glab`.
    #[error("failed to parse GitLab response: {0}")]
    ParseError(String),

    /// Caller supplied invalid input before invoking `glab`.
    #[error("invalid GitLab input: {0}")]
    InvalidInput(String),
}
