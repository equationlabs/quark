//! Transport port and stdio subprocess adapter for language servers.

use std::io::{BufReader, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;

use serde_json::Value;

use crate::codec::{encode_message, read_message};
use crate::error::LspError;
use crate::registry::{LspServerSpec, resolve_server_binary};

/// Active bidirectional JSON-RPC connection to a language server.
pub struct LspConnection {
    pub sender: mpsc::Sender<Value>,
    pub receiver: mpsc::Receiver<Value>,
    /// Optional RAII handle that terminates the underlying process on drop.
    pub process_guard: Option<Box<dyn Send>>,
}

/// Port for launching a language server process (or substituting an in-memory fake in tests).
pub trait LspServerLauncher: Send + Sync {
    fn spawn(&self, spec: &LspServerSpec, root_dir: &Path) -> Result<LspConnection, LspError>;
}

struct ChildGuard(Option<Child>);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.process_guard_take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl ChildGuard {
    fn process_guard_take(&mut self) -> Option<Child> {
        self.0.take()
    }
}

/// Default production launcher spawning locally installed stdio language server binaries.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessLspLauncher;

impl LspServerLauncher for ProcessLspLauncher {
    fn spawn(&self, spec: &LspServerSpec, root_dir: &Path) -> Result<LspConnection, LspError> {
        let binary =
            resolve_server_binary(spec.command).ok_or_else(|| LspError::ServerNotFound {
                language: spec.group.to_owned(),
            })?;

        let mut child = Command::new(&binary)
            .args(spec.args)
            .current_dir(root_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| LspError::SpawnFailed {
                command: binary.display().to_string(),
                message: err.to_string(),
            })?;

        let mut stdin = child.stdin.take().ok_or_else(|| LspError::SpawnFailed {
            command: binary.display().to_string(),
            message: "failed to capture stdin".to_owned(),
        })?;
        let stdout = child.stdout.take().ok_or_else(|| LspError::SpawnFailed {
            command: binary.display().to_string(),
            message: "failed to capture stdout".to_owned(),
        })?;

        let (out_tx, out_rx) = mpsc::channel::<Value>();
        let (in_tx, in_rx) = mpsc::channel::<Value>();

        thread::Builder::new()
            .name(format!("quark-lsp-write-{}", spec.id))
            .spawn(move || {
                while let Ok(message) = out_rx.recv() {
                    let Ok(bytes) = encode_message(&message) else {
                        continue;
                    };
                    if stdin.write_all(&bytes).is_err() || stdin.flush().is_err() {
                        break;
                    }
                }
            })
            .map_err(|err| LspError::SpawnFailed {
                command: binary.display().to_string(),
                message: err.to_string(),
            })?;

        thread::Builder::new()
            .name(format!("quark-lsp-read-{}", spec.id))
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                while let Ok(Some(message)) = read_message(&mut reader) {
                    if in_tx.send(message).is_err() {
                        break;
                    }
                }
            })
            .map_err(|err| LspError::SpawnFailed {
                command: binary.display().to_string(),
                message: err.to_string(),
            })?;

        Ok(LspConnection {
            sender: out_tx,
            receiver: in_rx,
            process_guard: Some(Box::new(ChildGuard(Some(child)))),
        })
    }
}
