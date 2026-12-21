//! Typed domain errors for the lightweight LSP client.

use thiserror::Error;

/// Errors produced when locating, spawning, or communicating with a language server.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LspError {
    #[error("no installed language server found for language '{language}'")]
    ServerNotFound { language: String },

    #[error("failed to spawn language server '{command}': {message}")]
    SpawnFailed { command: String, message: String },

    #[error("LSP protocol error: {0}")]
    Protocol(String),

    #[error("LSP I/O error: {0}")]
    Io(String),

    #[error("LSP request timed out")]
    Timeout,

    #[error("language server exited")]
    ServerExited,

    #[error("invalid file URI: {0}")]
    InvalidUri(String),
}
