//! Node-local quota accounting, synchronized write reservations, and real
//! filesystem capacity observations (`statvfs`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use meshdrive_core::{ByteCount, NodeId};
use meshdrive_protocol::NodeCapacityResponse;

use crate::error::NodeError;

#[derive(Debug)]
struct QuotaState {
    managed_payload_bytes: u64,
    staging_bytes: u64,
    reserved_bytes: u64,
    quota_bytes: u64,
    safety_reserve_bytes: u64,
}

/// Thread-safe node-local quota and filesystem capacity manager.
#[derive(Debug)]
pub struct QuotaManager {
    node_id: NodeId,
    storage_root: PathBuf,
    state: Mutex<QuotaState>,
}

impl QuotaManager {
    /// Initializes quota accounting by scanning existing committed payloads and staging
    /// files under `storage_root`.
    pub fn open(
        node_id: NodeId,
        storage_root: PathBuf,
        quota_bytes: u64,
        safety_reserve_bytes: u64,
    ) -> Result<Arc<Self>, NodeError> {
        let managed = sum_dir_bytes(&storage_root.join(if storage_root.join("chunks").is_dir() {
            "chunks"
        } else {
            "payloads"
        }))?;
        let staging = sum_dir_bytes(&storage_root.join("tmp"))?;
        Ok(Arc::new(Self {
            node_id,
            storage_root,
            state: Mutex::new(QuotaState {
                managed_payload_bytes: managed,
                staging_bytes: staging,
                reserved_bytes: 0,
                quota_bytes,
                safety_reserve_bytes,
            }),
        }))
    }

    /// Atomically reserves `bytes` against both the configured quota and observed
    /// filesystem available space.
    pub fn try_reserve(self: &Arc<Self>, bytes: u64) -> Result<QuotaReservation, NodeError> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Sample under the reservation lock so a completed write cannot disappear
        // from both reserved_bytes and the filesystem usage observation.
        let (_fs_total, fs_avail) = observe_filesystem(&self.storage_root)?;

        let used = guard
            .managed_payload_bytes
            .checked_add(guard.staging_bytes)
            .and_then(|v| v.checked_add(guard.reserved_bytes))
            .ok_or_else(|| {
                NodeError::InsufficientCapacity("capacity counter overflow".to_owned())
            })?;

        let projected = used
            .checked_add(bytes)
            .ok_or_else(|| NodeError::InsufficientCapacity("requested size overflow".to_owned()))?;

        if projected > guard.quota_bytes {
            return Err(NodeError::InsufficientCapacity(format!(
                "node quota exhausted: used={used}, requested={bytes}, quota={}",
                guard.quota_bytes
            )));
        }

        let required_fs = guard
            .safety_reserve_bytes
            .checked_add(bytes)
            .and_then(|n| n.checked_add(guard.reserved_bytes))
            .ok_or_else(|| {
                NodeError::InsufficientCapacity("filesystem reserve overflow".to_owned())
            })?;
        if fs_avail < required_fs {
            return Err(NodeError::InsufficientCapacity(format!(
                "filesystem available space ({fs_avail}) below required ({required_fs})"
            )));
        }

        guard.reserved_bytes = guard.reserved_bytes.checked_add(bytes).ok_or_else(|| {
            NodeError::InsufficientCapacity("reserved counter overflow".to_owned())
        })?;

        Ok(QuotaReservation {
            manager: Arc::clone(self),
            bytes,
            settled: false,
        })
    }

    /// Returns a current [`NodeCapacityResponse`] snapshot.
    pub fn snapshot(&self) -> Result<NodeCapacityResponse, NodeError> {
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Sample under the reservation lock so a completed write cannot disappear
        // from both reserved_bytes and the filesystem usage observation.
        let (fs_total, fs_avail) = observe_filesystem(&self.storage_root)?;

        let used = guard
            .managed_payload_bytes
            .saturating_add(guard.staging_bytes)
            .saturating_add(guard.reserved_bytes);
        let quota_remaining = guard.quota_bytes.saturating_sub(used);
        let fs_remaining = fs_avail
            .saturating_sub(guard.safety_reserve_bytes)
            .saturating_sub(guard.reserved_bytes);
        let allocatable = quota_remaining.min(fs_remaining);

        Ok(NodeCapacityResponse {
            node_id: self.node_id,
            configured_quota_bytes: ByteCount::new(guard.quota_bytes),
            managed_payload_bytes: ByteCount::new(guard.managed_payload_bytes),
            staging_bytes: ByteCount::new(guard.staging_bytes),
            reserved_bytes: ByteCount::new(guard.reserved_bytes),
            filesystem_total_bytes: ByteCount::new(fs_total),
            filesystem_available_bytes: ByteCount::new(fs_avail),
            allocatable_bytes: ByteCount::new(allocatable),
            observed_at: Utc::now().to_rfc3339(),
        })
    }
}

/// RAII capacity reservation tied to a write operation's lifetime.
#[derive(Debug)]
pub struct QuotaReservation {
    manager: Arc<QuotaManager>,
    bytes: u64,
    settled: bool,
}

impl QuotaReservation {
    /// Converts the reservation into committed `managed_payload_bytes` after `Created`.
    pub fn commit_created(mut self, actual_bytes: u64) {
        let mut guard = self
            .manager
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.reserved_bytes = guard.reserved_bytes.saturating_sub(self.bytes);
        guard.managed_payload_bytes = guard.managed_payload_bytes.saturating_add(actual_bytes);
        self.settled = true;
    }

    /// Releases the reservation without increasing `managed_payload_bytes` after `AlreadyPresent`.
    pub fn commit_duplicate(mut self) {
        let mut guard = self
            .manager
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.reserved_bytes = guard.reserved_bytes.saturating_sub(self.bytes);
        self.settled = true;
    }

    /// Conservatively accounts for `bytes` as managed when publication outcome is ambiguous.
    pub fn commit_ambiguous(mut self) {
        let mut guard = self
            .manager
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.reserved_bytes = guard.reserved_bytes.saturating_sub(self.bytes);
        guard.managed_payload_bytes = guard.managed_payload_bytes.saturating_add(self.bytes);
        self.settled = true;
    }
}

impl Drop for QuotaReservation {
    fn drop(&mut self) {
        if !self.settled {
            let mut guard = self
                .manager
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.reserved_bytes = guard.reserved_bytes.saturating_sub(self.bytes);
            if std::thread::panicking() {
                // Publication may already have occurred. Recount on restart.
                guard.managed_payload_bytes =
                    guard.managed_payload_bytes.saturating_add(self.bytes);
            }
        }
    }
}

/// Queries real filesystem total and available bytes for `path` via `statvfs`.
pub fn observe_filesystem(path: &Path) -> Result<(u64, u64), NodeError> {
    let stat = rustix::fs::statvfs(path).map_err(|e| {
        tracing::error!(error = %e, "statvfs failed on storage_root");
        NodeError::Internal("failed to observe filesystem capacity".to_owned())
    })?;
    let frsize = stat.f_frsize;
    let total = stat.f_blocks.saturating_mul(frsize);
    let avail = stat.f_bavail.saturating_mul(frsize);
    Ok((total, avail))
}

fn sum_dir_bytes(root: &Path) -> Result<u64, NodeError> {
    if !root
        .try_exists()
        .map_err(|_| NodeError::Internal("cannot inspect quota root".into()))?
    {
        return Ok(0);
    }
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| {
            tracing::error!(error = %e, "failed to scan storage directory for quota");
            NodeError::Internal("failed to scan storage directory".to_owned())
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| {
                tracing::error!(error = %e, "failed to read storage dir entry");
                NodeError::Internal("failed to scan storage directory".to_owned())
            })?;
            let meta = entry.metadata().map_err(|e| {
                tracing::error!(error = %e, "failed to stat storage entry");
                NodeError::Internal("failed to stat storage entry".to_owned())
            })?;
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Ok(total)
}
