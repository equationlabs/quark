//! Live workspace filesystem watcher with debouncing for external AI CLI edits.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

use crate::error::CoreError;

/// Events emitted by [`WorkspaceWatcher`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceEvent {
    /// One or more workspace files changed on disk (coalesced over the debounce window).
    FilesChanged(Vec<PathBuf>),
}

/// Watches a repository directory recursively and coalesces burst edits.
pub struct WorkspaceWatcher {
    _watcher: RecommendedWatcher,
    receiver: Receiver<WorkspaceEvent>,
    stop_tx: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl WorkspaceWatcher {
    /// Starts watching `root` recursively, coalescing events over `debounce_ms`.
    pub fn new(root: &Path, debounce_ms: u64) -> Result<Self, CoreError> {
        const MAX_RAW_QUEUE: usize = 1024;
        const MAX_OUT_QUEUE: usize = 64;
        const MAX_PENDING_PATHS: usize = 2048;

        let (raw_tx, raw_rx) = mpsc::sync_channel::<Vec<PathBuf>>(MAX_RAW_QUEUE);
        let (out_tx, out_rx) = mpsc::sync_channel::<WorkspaceEvent>(MAX_OUT_QUEUE);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let root_fallback = root.to_path_buf();

        let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            let Ok(event) = res else {
                return;
            };
            let paths: Vec<PathBuf> = event
                .paths
                .into_iter()
                .filter(|p| !is_noisy_git_internal(p))
                .collect();
            if !paths.is_empty() {
                let _ = raw_tx.try_send(paths);
            }
        })?;

        watcher.watch(root, RecursiveMode::Recursive)?;

        let debounce = Duration::from_millis(debounce_ms.max(10));
        let max_wait = debounce.saturating_mul(4).max(Duration::from_millis(500));
        let worker = thread::spawn(move || {
            let mut pending: BTreeSet<PathBuf> = BTreeSet::new();
            let mut first_event: Option<Instant> = None;
            let mut last_event: Option<Instant> = None;

            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }

                let timeout = if last_event.is_some() {
                    Duration::from_millis(20)
                } else {
                    Duration::from_millis(100)
                };

                match raw_rx.recv_timeout(timeout) {
                    Ok(paths) => {
                        for path in paths {
                            if pending.len() >= MAX_PENDING_PATHS {
                                pending.clear();
                                pending.insert(root_fallback.clone());
                                break;
                            }
                            pending.insert(path);
                        }
                        let now = Instant::now();
                        if first_event.is_none() {
                            first_event = Some(now);
                        }
                        last_event = Some(now);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }

                let should_flush = !pending.is_empty()
                    && (last_event.is_some_and(|ts| ts.elapsed() >= debounce)
                        || first_event.is_some_and(|ts| ts.elapsed() >= max_wait));

                if should_flush {
                    let batch: Vec<PathBuf> = pending.iter().cloned().collect();
                    pending.clear();
                    first_event = None;
                    last_event = None;
                    match out_tx.try_send(WorkspaceEvent::FilesChanged(batch)) {
                        Ok(()) | Err(mpsc::TrySendError::Full(_)) => {}
                        Err(mpsc::TrySendError::Disconnected(_)) => break,
                    }
                }
            }
        });

        Ok(Self {
            _watcher: watcher,
            receiver: out_rx,
            stop_tx: Some(stop_tx),
            worker: Some(worker),
        })
    }

    /// Returns a reference to the debounced [`WorkspaceEvent`] receiver.
    #[must_use]
    pub const fn receiver(&self) -> &Receiver<WorkspaceEvent> {
        &self.receiver
    }
}

impl Drop for WorkspaceWatcher {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn is_noisy_git_internal(path: &Path) -> bool {
    let mut prev_is_git = false;
    for comp in path.components() {
        let name = comp.as_os_str();
        if prev_is_git && (name == "objects" || name == "logs") {
            return true;
        }
        prev_is_git = name == ".git";
    }
    false
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use tempfile::tempdir;

    use super::{WorkspaceEvent, WorkspaceWatcher};

    #[test]
    fn watcher_coalesces_burst_file_writes() {
        let dir = tempdir().expect("tempdir");
        let watcher = WorkspaceWatcher::new(dir.path(), 75).expect("start workspace watcher");

        let file_a = dir.path().join("a.rs");
        let file_b = dir.path().join("b.rs");
        fs::write(&file_a, "fn a() {}").expect("write a.rs");
        fs::write(&file_b, "fn b() {}").expect("write b.rs");

        let mut seen_a = false;
        let mut seen_b = false;
        let deadline = std::time::Instant::now() + Duration::from_secs(4);

        while std::time::Instant::now() < deadline && !(seen_a && seen_b) {
            if let Ok(WorkspaceEvent::FilesChanged(paths)) =
                watcher.receiver().recv_timeout(Duration::from_millis(250))
            {
                for p in paths {
                    if p.ends_with("a.rs") {
                        seen_a = true;
                    }
                    if p.ends_with("b.rs") {
                        seen_b = true;
                    }
                }
            }
        }

        assert!(
            seen_a && seen_b,
            "expected both a.rs and b.rs change events"
        );
    }
}
