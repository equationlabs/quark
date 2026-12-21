//! Thread-safe JSON-RPC LSP client managing request correlation, versions, and diagnostics.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use lsp_types::{Diagnostic, Hover, LocationLink, Position, Uri};
use serde_json::{Value, json};

use crate::error::LspError;
use crate::protocol::{
    build_definition_request, build_did_change, build_did_close, build_did_open, build_did_save,
    build_hover_request, build_initialize_params, build_notification, build_request,
    parse_definition_response, parse_hover_response, parse_publish_diagnostics,
};
use crate::transport::LspConnection;

type PendingMap = HashMap<i64, mpsc::Sender<Result<Value, LspError>>>;

/// Diagnostics update emitted by a server's `textDocument/publishDiagnostics` notification.
#[derive(Debug, Clone)]
pub(crate) struct RawDiagnosticsEvent {
    pub(crate) uri: Uri,
    pub(crate) diagnostics: Vec<Diagnostic>,
}

/// Active JSON-RPC client bound to a single language server instance.
pub struct LspClient {
    sender: mpsc::Sender<Value>,
    next_id: AtomicI64,
    pending: Arc<Mutex<PendingMap>>,
    versions: Mutex<HashMap<String, i32>>,
    shut_down: AtomicBool,
    _process_guard: Mutex<Option<Box<dyn Send>>>,
}

impl LspClient {
    /// Starts the background dispatcher thread and completes the `initialize` / `initialized` handshake.
    pub(crate) fn start(
        connection: LspConnection,
        root_uri: &Uri,
        root_name: &str,
        timeout: Duration,
        diagnostics_tx: mpsc::Sender<RawDiagnosticsEvent>,
    ) -> Result<Arc<Self>, LspError> {
        let pending: Arc<Mutex<PendingMap>> = Arc::new(Mutex::new(HashMap::new()));
        let sender = connection.sender;
        let receiver = connection.receiver;

        let dispatch_pending = Arc::clone(&pending);
        let dispatch_sender = sender.clone();
        thread::Builder::new()
            .name("quark-lsp-dispatch".to_owned())
            .spawn(move || {
                while let Ok(message) = receiver.recv() {
                    dispatch_message(
                        message,
                        &dispatch_pending,
                        &dispatch_sender,
                        &diagnostics_tx,
                    );
                }
                if let Ok(mut map) = dispatch_pending.lock() {
                    for (_, tx) in map.drain() {
                        let _ = tx.send(Err(LspError::ServerExited));
                    }
                }
            })
            .map_err(|err| LspError::Io(err.to_string()))?;

        let client = Arc::new(Self {
            sender,
            next_id: AtomicI64::new(1),
            pending,
            versions: Mutex::new(HashMap::new()),
            shut_down: AtomicBool::new(false),
            _process_guard: Mutex::new(connection.process_guard),
        });

        let params = build_initialize_params(root_uri, root_name);
        client.request("initialize", params, timeout)?;
        client.notify(build_notification("initialized", json!({})))?;
        Ok(client)
    }

    fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, LspError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| LspError::Io("pending lock poisoned".to_owned()))?
            .insert(id, tx);

        if let Err(err) = self.sender.send(build_request(id, method, params)) {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            return Err(LspError::Io(err.to_string()));
        }

        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                Err(LspError::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(LspError::ServerExited),
        }
    }

    fn notify(&self, payload: Value) -> Result<(), LspError> {
        self.sender
            .send(payload)
            .map_err(|_| LspError::ServerExited)
    }

    /// Sends `textDocument/didOpen`, resetting the document's version to `1`.
    pub fn did_open(&self, uri: &Uri, language_id: &str, text: &str) -> Result<(), LspError> {
        if let Ok(mut versions) = self.versions.lock() {
            versions.insert(uri.as_str().to_owned(), 1);
        }
        self.notify(build_did_open(uri, language_id, 1, text))
    }

    /// Sends a full-content `textDocument/didChange` with an incremented document version.
    pub fn did_change(&self, uri: &Uri, text: &str) -> Result<(), LspError> {
        let next_version = self
            .versions
            .lock()
            .map(|mut versions| {
                let entry = versions.entry(uri.as_str().to_owned()).or_insert(1);
                *entry += 1;
                *entry
            })
            .unwrap_or(2);
        self.notify(build_did_change(uri, next_version, text))
    }

    /// Sends `textDocument/didSave`.
    pub fn did_save(&self, uri: &Uri, text: &str) -> Result<(), LspError> {
        self.notify(build_did_save(uri, text))
    }

    /// Sends `textDocument/didClose`.
    pub fn did_close(&self, uri: &Uri) -> Result<(), LspError> {
        if let Ok(mut versions) = self.versions.lock() {
            versions.remove(uri.as_str());
        }
        self.notify(build_did_close(uri))
    }

    /// Requests `textDocument/definition` at `position`.
    pub fn definition(
        &self,
        uri: &Uri,
        position: Position,
        timeout: Duration,
    ) -> Result<Vec<LocationLink>, LspError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| LspError::Io("pending lock poisoned".to_owned()))?
            .insert(id, tx);

        if let Err(err) = self
            .sender
            .send(build_definition_request(id, uri, position))
        {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            return Err(LspError::Io(err.to_string()));
        }

        let value = match rx.recv_timeout(timeout) {
            Ok(res) => res?,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                return Err(LspError::Timeout);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(LspError::ServerExited),
        };
        Ok(parse_definition_response(value))
    }

    /// Requests `textDocument/hover` at `position`.
    pub fn hover(
        &self,
        uri: &Uri,
        position: Position,
        timeout: Duration,
    ) -> Result<Option<Hover>, LspError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| LspError::Io("pending lock poisoned".to_owned()))?
            .insert(id, tx);

        if let Err(err) = self.sender.send(build_hover_request(id, uri, position)) {
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            return Err(LspError::Io(err.to_string()));
        }

        let value = match rx.recv_timeout(timeout) {
            Ok(res) => res?,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                return Err(LspError::Timeout);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(LspError::ServerExited),
        };
        Ok(parse_hover_response(value))
    }

    /// Sends graceful `shutdown` + `exit` and drops the underlying process handle.
    pub fn shutdown(&self) {
        if self.shut_down.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.request("shutdown", Value::Null, Duration::from_millis(750));
        let _ = self.notify(build_notification("exit", Value::Null));
        if let Ok(mut guard) = self._process_guard.lock() {
            guard.take();
        }
    }
}

fn dispatch_message(
    message: Value,
    pending: &Arc<Mutex<PendingMap>>,
    sender: &mpsc::Sender<Value>,
    diagnostics_tx: &mpsc::Sender<RawDiagnosticsEvent>,
) {
    let has_method = message.get("method").and_then(Value::as_str).is_some();
    let id = message.get("id");

    // Incoming server-to-client request: answer benignly so strict servers never block.
    if has_method && let Some(req_id) = id {
        let reply = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": Value::Null,
        });
        let _ = sender.send(reply);
        return;
    }

    // Response to one of our requests.
    if let Some(resp_id) = id.and_then(Value::as_i64) {
        let waiter = pending.lock().ok().and_then(|mut map| map.remove(&resp_id));
        if let Some(tx) = waiter {
            if let Some(err) = message.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown LSP error")
                    .to_owned();
                let _ = tx.send(Err(LspError::Protocol(msg)));
            } else {
                let result = message.get("result").cloned().unwrap_or(Value::Null);
                let _ = tx.send(Ok(result));
            }
        }
        return;
    }

    // Server notification.
    if message.get("method").and_then(Value::as_str) == Some("textDocument/publishDiagnostics")
        && let Some(params) = message.get("params").cloned()
        && let Some((uri, diagnostics)) = parse_publish_diagnostics(params)
    {
        let _ = diagnostics_tx.send(RawDiagnosticsEvent { uri, diagnostics });
    }
}
