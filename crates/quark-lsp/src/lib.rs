//! Lightweight, OS-agnostic LSP client and language server registry for Quark.

mod client;
mod codec;
mod error;
mod manager;
mod protocol;
mod registry;
mod symbol_fallback;
mod transport;

pub use client::LspClient;
pub use codec::{MAX_MESSAGE_BYTES, encode_message, read_message};
pub use error::LspError;
pub use lsp_types;
pub use manager::{DiagnosticsUpdate, LspManager};
pub use protocol::{
    build_definition_request, build_did_change, build_did_close, build_did_open, build_did_save,
    build_hover_request, build_initialize_params, build_notification, build_request,
    parse_definition_response, parse_hover_response, parse_publish_diagnostics,
};
pub use registry::{
    LspServerSpec, lsp_language_id, path_to_uri, resolve_server_binary, specs_for_language,
    uri_to_path,
};
pub use symbol_fallback::{
    extract_identifier_at, find_symbol_definitions, match_definition_in_line, related_extensions,
};
pub use transport::{LspConnection, LspServerLauncher, ProcessLspLauncher};
