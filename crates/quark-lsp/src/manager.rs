//! Per-workspace LSP manager coordinating lazy server startup and diagnostics caching.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use lsp_types::{Diagnostic, Hover, LocationLink, Position, Uri};

use crate::client::{LspClient, RawDiagnosticsEvent};
use crate::error::LspError;
use crate::registry::{lsp_language_id, path_to_uri, specs_for_language, uri_to_path};
use crate::transport::{LspServerLauncher, ProcessLspLauncher};

const INIT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Normalized diagnostics update for a workspace file.
#[derive(Debug, Clone)]
pub struct DiagnosticsUpdate {
    pub path: PathBuf,
    pub diagnostics: Vec<Diagnostic>,
}

struct ActiveServer {
    display_name: &'static str,
    client: Arc<LspClient>,
}

struct ManagerState {
    servers: HashMap<&'static str, ActiveServer>,
    unavailable_groups: HashSet<&'static str>,
    file_groups: HashMap<PathBuf, &'static str>,
    diagnostics: HashMap<PathBuf, Vec<Diagnostic>>,
}

/// Manages lazy per-language stdio LSP servers for a single repository root.
pub struct LspManager<L = ProcessLspLauncher> {
    repo_root: PathBuf,
    root_uri: Uri,
    launcher: L,
    state: Mutex<ManagerState>,
    diagnostics_tx: mpsc::Sender<RawDiagnosticsEvent>,
    diagnostics_rx: Mutex<mpsc::Receiver<RawDiagnosticsEvent>>,
}

impl LspManager<ProcessLspLauncher> {
    /// Creates a manager backed by [`ProcessLspLauncher`].
    pub fn new(repo_root: PathBuf) -> Result<Self, LspError> {
        Self::with_launcher(repo_root, ProcessLspLauncher)
    }
}

impl<L: LspServerLauncher> LspManager<L> {
    /// Creates a manager using a custom [`LspServerLauncher`] (used for deterministic tests).
    pub fn with_launcher(repo_root: PathBuf, launcher: L) -> Result<Self, LspError> {
        let root_uri = path_to_uri(&repo_root)?;
        let (diagnostics_tx, diagnostics_rx) = mpsc::channel();
        Ok(Self {
            repo_root,
            root_uri,
            launcher,
            state: Mutex::new(ManagerState {
                servers: HashMap::new(),
                unavailable_groups: HashSet::new(),
                file_groups: HashMap::new(),
                diagnostics: HashMap::new(),
            }),
            diagnostics_tx,
            diagnostics_rx: Mutex::new(diagnostics_rx),
        })
    }

    /// Returns the display name of the active LSP server responsible for `path`, if any.
    #[must_use]
    pub fn active_server_name_for_path(&self, path: &Path) -> Option<String> {
        let state = self.state.lock().ok()?;
        let group = state.file_groups.get(path)?;
        state
            .servers
            .get(group)
            .map(|server| server.display_name.to_owned())
    }

    /// Returns the cached diagnostics for `path`.
    #[must_use]
    pub fn diagnostics_for_path(&self, path: &Path) -> Vec<Diagnostic> {
        let _ = self.drain_updates();
        self.state
            .lock()
            .ok()
            .and_then(|state| state.diagnostics.get(path).cloned())
            .unwrap_or_default()
    }

    /// Drains all pending `publishDiagnostics` updates and refreshes the internal cache.
    pub fn drain_updates(&self) -> Vec<DiagnosticsUpdate> {
        let mut updates = Vec::new();
        let Ok(rx) = self.diagnostics_rx.lock() else {
            return updates;
        };
        while let Ok(raw) = rx.try_recv() {
            let Some(path) = uri_to_path(&raw.uri) else {
                continue;
            };
            if let Ok(mut state) = self.state.lock() {
                state
                    .diagnostics
                    .insert(path.clone(), raw.diagnostics.clone());
            }
            updates.push(DiagnosticsUpdate {
                path,
                diagnostics: raw.diagnostics,
            });
        }
        updates
    }

    /// Notifies (and lazily starts if installed) the server for `path`.
    pub fn did_open(
        &self,
        path: &Path,
        tree_sitter_lang_id: &str,
        text: &str,
    ) -> Result<Option<String>, LspError> {
        let specs = specs_for_language(tree_sitter_lang_id);
        let Some(first_spec) = specs.first() else {
            return Ok(None);
        };
        let group = first_spec.group;

        if let Ok(mut state) = self.state.lock() {
            state.file_groups.insert(path.to_path_buf(), group);
            if let Some(existing) = state.servers.get(group) {
                let uri = path_to_uri(path)?;
                existing
                    .client
                    .did_open(&uri, lsp_language_id(tree_sitter_lang_id), text)?;
                return Ok(Some(existing.display_name.to_owned()));
            }
            if state.unavailable_groups.contains(group) {
                return Ok(None);
            }
        }

        let root_name = self
            .repo_root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("workspace");

        let mut started: Option<ActiveServer> = None;
        for spec in specs {
            let Ok(connection) = self.launcher.spawn(spec, &self.repo_root) else {
                continue;
            };
            match LspClient::start(
                connection,
                &self.root_uri,
                root_name,
                INIT_TIMEOUT,
                self.diagnostics_tx.clone(),
            ) {
                Ok(client) => {
                    started = Some(ActiveServer {
                        display_name: spec.display_name,
                        client,
                    });
                    break;
                }
                Err(_) => continue,
            }
        }

        let Some(server) = started else {
            if let Ok(mut state) = self.state.lock() {
                state.unavailable_groups.insert(group);
            }
            return Ok(None);
        };

        let display_name = server.display_name.to_owned();
        let client = Arc::clone(&server.client);
        if let Ok(mut state) = self.state.lock() {
            state.servers.insert(group, server);
        }

        let uri = path_to_uri(path)?;
        client.did_open(&uri, lsp_language_id(tree_sitter_lang_id), text)?;
        Ok(Some(display_name))
    }

    /// Sends a full-content `didChange` notification for `path` if a server is active.
    pub fn did_change(&self, path: &Path, text: &str) -> Result<(), LspError> {
        let Some(client) = self.client_for_path(path) else {
            return Ok(());
        };
        let uri = path_to_uri(path)?;
        client.did_change(&uri, text)
    }

    /// Sends a `didSave` notification for `path` if a server is active.
    pub fn did_save(&self, path: &Path, text: &str) -> Result<(), LspError> {
        let Some(client) = self.client_for_path(path) else {
            return Ok(());
        };
        let uri = path_to_uri(path)?;
        client.did_save(&uri, text)
    }

    /// Sends a `didClose` notification for `path` if a server is active.
    pub fn did_close(&self, path: &Path) -> Result<(), LspError> {
        let client = self.client_for_path(path);
        if let Ok(mut state) = self.state.lock() {
            state.file_groups.remove(path);
            state.diagnostics.remove(path);
        }
        let Some(client) = client else {
            return Ok(());
        };
        let uri = path_to_uri(path)?;
        client.did_close(&uri)
    }

    /// Requests `textDocument/definition` for `path` at `position`.
    pub fn definition(
        &self,
        path: &Path,
        position: Position,
    ) -> Result<Vec<LocationLink>, LspError> {
        let Some(client) = self.client_for_path(path) else {
            return Ok(Vec::new());
        };
        let uri = path_to_uri(path)?;
        client.definition(&uri, position, REQUEST_TIMEOUT)
    }

    /// Requests `textDocument/hover` for `path` at `position`.
    pub fn hover(&self, path: &Path, position: Position) -> Result<Option<Hover>, LspError> {
        let Some(client) = self.client_for_path(path) else {
            return Ok(None);
        };
        let uri = path_to_uri(path)?;
        client.hover(&uri, position, REQUEST_TIMEOUT)
    }

    /// Gracefully shuts down all active language servers.
    pub fn shutdown_all(&self) {
        let clients: Vec<Arc<LspClient>> = self
            .state
            .lock()
            .map(|mut state| {
                state.file_groups.clear();
                state
                    .servers
                    .drain()
                    .map(|(_, server)| server.client)
                    .collect()
            })
            .unwrap_or_default();
        for client in clients {
            client.shutdown();
        }
    }

    fn client_for_path(&self, path: &Path) -> Option<Arc<LspClient>> {
        let state = self.state.lock().ok()?;
        let group = state.file_groups.get(path)?;
        state.servers.get(group).map(|s| Arc::clone(&s.client))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use lsp_types::Position;
    use serde_json::{Value, json};
    use tempfile::tempdir;

    use super::LspManager;
    use crate::error::LspError;
    use crate::registry::{LspServerSpec, path_to_uri};
    use crate::transport::{LspConnection, LspServerLauncher};

    struct FakeLspLauncher;

    impl LspServerLauncher for FakeLspLauncher {
        fn spawn(
            &self,
            _spec: &LspServerSpec,
            _root_dir: &Path,
        ) -> Result<LspConnection, LspError> {
            let (client_tx, server_rx) = mpsc::channel::<Value>();
            let (server_tx, client_rx) = mpsc::channel::<Value>();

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
                        Some("textDocument/didOpen") => {
                            let uri = msg["params"]["textDocument"]["uri"].clone();
                            let _ = server_tx.send(json!({
                                "jsonrpc": "2.0",
                                "method": "textDocument/publishDiagnostics",
                                "params": {
                                    "uri": uri,
                                    "diagnostics": [{
                                        "range": {
                                            "start": { "line": 0, "character": 0 },
                                            "end": { "line": 0, "character": 4 }
                                        },
                                        "severity": 1,
                                        "message": "fake error"
                                    }]
                                }
                            }));
                        }
                        Some("textDocument/definition") => {
                            let uri = msg["params"]["textDocument"]["uri"].clone();
                            let _ = server_tx.send(json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": [{
                                    "targetUri": uri,
                                    "targetRange": {
                                        "start": { "line": 2, "character": 0 },
                                        "end": { "line": 2, "character": 3 }
                                    },
                                    "targetSelectionRange": {
                                        "start": { "line": 2, "character": 0 },
                                        "end": { "line": 2, "character": 3 }
                                    }
                                }]
                            }));
                        }
                        Some("textDocument/hover") => {
                            let _ = server_tx.send(json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "contents": { "kind": "markdown", "value": "fn main()" }
                                }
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

    #[test]
    fn full_fake_lsp_lifecycle_round_trip() {
        let dir = tempdir().expect("tempdir");
        let file = dir.path().join("main.rs");
        let manager =
            LspManager::with_launcher(dir.path().to_path_buf(), FakeLspLauncher).expect("manager");

        let server_name = manager
            .did_open(&file, "rust", "fn main() {}\n")
            .expect("did_open");
        assert_eq!(server_name.as_deref(), Some("rust-analyzer"));
        assert_eq!(
            manager.active_server_name_for_path(&file).as_deref(),
            Some("rust-analyzer")
        );

        thread::sleep(Duration::from_millis(50));
        let diags = manager.diagnostics_for_path(&file);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].message, "fake error");

        let defs = manager
            .definition(&file, Position::new(0, 1))
            .expect("definition");
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].target_uri, path_to_uri(&file).expect("uri"));

        let hover = manager.hover(&file, Position::new(0, 1)).expect("hover");
        assert!(hover.is_some());

        manager
            .did_change(&file, "fn main() { let x = 1; }\n")
            .expect("change");
        manager
            .did_save(&file, "fn main() { let x = 1; }\n")
            .expect("save");
        manager.did_close(&file).expect("close");
        manager.shutdown_all();
    }
}
