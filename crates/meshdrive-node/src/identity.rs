//! Persistent node identity, dual-directory ownership locks, and lifecycle control.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use meshdrive_core::NodeId;
use tokio::sync::Notify;

use crate::error::NodeError;

const STATE_IDENTITY_FILE: &str = "node.id";
const STORAGE_IDENTITY_FILE: &str = ".meshdrive-node-id";

/// Exclusive local locks guarding `<state_dir>/node.lock` and `<storage_root>/.meshdrive-storage.lock`.
#[derive(Debug)]
pub struct NodeLocks {
    _state_lock: File,
    _storage_lock: File,
}

impl NodeLocks {
    /// Acquires exclusive non-blocking locks on both `state_dir` and `storage_root`.
    pub fn acquire(state_dir: &Path, storage_root: &Path) -> Result<Self, NodeError> {
        let state_lock = acquire_lock_file(&state_dir.join("node.lock"), "state_dir")?;
        let storage_lock = acquire_lock_file(
            &storage_root.join(".meshdrive-storage.lock"),
            "storage_root",
        )?;
        Ok(Self {
            _state_lock: state_lock,
            _storage_lock: storage_lock,
        })
    }
}

fn acquire_lock_file(path: &Path, label: &str) -> Result<File, NodeError> {
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)
        .map_err(|e| {
            tracing::error!(error = %e, label = label, "failed to open node lock file");
            NodeError::Internal("failed to open node lock file".to_owned())
        })?;

    file.try_lock().map_err(|e| {
        tracing::warn!(error = %e, label = label, "node lock already held by another process");
        NodeError::Conflict(format!(
            "another storage-node process already owns this {label}"
        ))
    })?;

    Ok(file)
}

/// Initializes or loads the persistent [`NodeId`] bound to both `state_dir` and `storage_root`.
pub fn init_or_load_node_identity(
    state_dir: &Path,
    storage_root: &Path,
    expected_node_id: Option<NodeId>,
) -> Result<NodeId, NodeError> {
    let state_id_path = state_dir.join(STATE_IDENTITY_FILE);
    let storage_id_path = storage_root.join(STORAGE_IDENTITY_FILE);

    let state_id = read_identity_file(&state_id_path)?;
    let storage_id = read_identity_file(&storage_id_path)?;

    let resolved = match (state_id, storage_id) {
        (Some(a), Some(b)) => {
            if a != b {
                return Err(NodeError::Conflict(format!(
                    "node identity mismatch between state_dir ({a}) and storage_root ({b})"
                )));
            }
            a
        }
        (Some(_), None) | (None, Some(_)) => {
            return Err(NodeError::Conflict(
                "incomplete node identity state: only one of state_dir or storage_root has a NodeId"
                    .to_owned(),
            ));
        }
        (None, None) => {
            for namespace in ["payloads", "chunks", "tmp"] {
                if storage_root
                    .join(namespace)
                    .try_exists()
                    .map_err(|_| NodeError::Internal("cannot inspect storage root".into()))?
                {
                    return Err(NodeError::Conflict(
                        "refusing to initialize identity over an existing storage layout".into(),
                    ));
                }
            }
            let id = expected_node_id.unwrap_or_default();
            write_identity_file_atomic(&state_id_path, id)?;
            write_identity_file_atomic(&storage_id_path, id)?;
            id
        }
    };

    if let Some(expected) = expected_node_id
        && resolved != expected
    {
        return Err(NodeError::Conflict(format!(
            "configured expected_node_id ({expected}) does not match persisted NodeId ({resolved})"
        )));
    }

    Ok(resolved)
}

fn read_identity_file(path: &Path) -> Result<Option<NodeId>, NodeError> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && (!meta.is_file() || meta.len() > 128)
    {
        return Err(NodeError::InvalidInput("invalid identity file".into()));
    }
    match fs::read_to_string(path) {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(NodeError::InvalidInput(
                    "empty node identity file".to_owned(),
                ));
            }
            let id: NodeId = trimmed.parse().map_err(|_| {
                NodeError::InvalidInput("malformed NodeId in identity file".to_owned())
            })?;
            Ok(Some(id))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => {
            tracing::error!(error = %e, "failed to read node identity file");
            Err(NodeError::Internal(
                "failed to read node identity file".to_owned(),
            ))
        }
    }
}

fn write_identity_file_atomic(path: &Path, id: NodeId) -> Result<(), NodeError> {
    let tmp_path = path.with_extension("id.tmp");
    {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)
            .map_err(|e| {
                tracing::error!(error = %e, "failed to create temp identity file");
                NodeError::Internal("failed to persist node identity".to_owned())
            })?;
        writeln!(file, "{id}").map_err(|e| {
            tracing::error!(error = %e, "failed to write temp identity file");
            NodeError::Internal("failed to persist node identity".to_owned())
        })?;
        file.sync_all().map_err(|e| {
            tracing::error!(error = %e, "failed to sync temp identity file");
            NodeError::Internal("failed to persist node identity".to_owned())
        })?;
    }
    fs::rename(&tmp_path, path).map_err(|e| {
        tracing::error!(error = %e, "failed to rename identity file");
        NodeError::Internal("failed to persist node identity".to_owned())
    })?;
    if let Some(dir) = path.parent() {
        File::open(dir)
            .and_then(|d| d.sync_all())
            .map_err(|_| NodeError::Internal("failed to sync identity directory".into()))?;
    }
    Ok(())
}

#[derive(Debug)]
struct NodeLifecycleInner {
    admitting: bool,
    active_ops: usize,
    locks: Option<NodeLocks>,
}

/// Lifecycle controller owning [`NodeLocks`], admission state, and active operations.
#[derive(Debug)]
pub struct NodeLifecycleController {
    inner: Mutex<NodeLifecycleInner>,
    idle_notify: Notify,
}

impl NodeLifecycleController {
    /// Creates a new lifecycle controller owning `locks`.
    #[must_use]
    pub fn new(locks: NodeLocks) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(NodeLifecycleInner {
                admitting: true,
                active_ops: 0,
                locks: Some(locks),
            }),
            idle_notify: Notify::new(),
        })
    }

    /// Atomically checks admission and registers an active operation.
    pub fn try_enter(self: &Arc<Self>) -> Result<NodeOperationGuard, NodeError> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.admitting {
            return Err(NodeError::ServiceUnavailable(
                "storage node is shutting down".to_owned(),
            ));
        }
        guard.active_ops += 1;
        drop(guard);
        Ok(NodeOperationGuard {
            controller: Arc::clone(self),
        })
    }

    /// Closes admission to new operations.
    pub fn close_admission(&self) {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.admitting = false;
        if guard.active_ops == 0 {
            self.idle_notify.notify_waiters();
        }
    }

    /// Returns active operation count.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .active_ops
    }

    /// Waits for all active operations to complete and releases [`NodeLocks`].
    pub async fn shutdown_and_release(&self) {
        self.close_admission();
        loop {
            let notified = self.idle_notify.notified();
            if self.active_count() == 0 {
                break;
            }
            notified.await;
        }
        let locks = {
            let mut guard = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.locks.take()
        };
        drop(locks);
    }
}

/// RAII guard retaining node ownership until dropped.
#[derive(Debug)]
pub struct NodeOperationGuard {
    controller: Arc<NodeLifecycleController>,
}

impl Drop for NodeOperationGuard {
    fn drop(&mut self) {
        let notify = {
            let mut guard = self
                .controller
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.active_ops = guard.active_ops.saturating_sub(1);
            guard.active_ops == 0
        };
        if notify {
            self.controller.idle_notify.notify_waiters();
        }
    }
}
