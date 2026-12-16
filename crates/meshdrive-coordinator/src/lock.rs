//! Exclusive local process singleton lock for the coordinator state directory.
//!
//! Uses standard-library [`std::fs::File::try_lock`] (zero `unsafe` code).
//! The lock file is held for the coordinator's lifetime and never unlinked while held.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::sync::Notify;

use crate::error::CoordinatorError;

/// Tracks active authoritative coordinator operations (HTTP handlers, background
/// cleanup, and `spawn_blocking` storage tasks) so singleton ownership is never
/// released while state-mutating work can still run.
#[derive(Debug, Default)]
pub struct OperationTracker {
    active: AtomicUsize,
    idle_notify: Notify,
}

impl OperationTracker {
    /// Creates a new [`OperationTracker`] with zero active operations.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Acquires an RAII guard representing one active authoritative operation.
    #[must_use]
    pub fn enter(self: &Arc<Self>) -> OperationGuard {
        self.active.fetch_add(1, Ordering::AcqRel);
        OperationGuard {
            tracker: Arc::clone(self),
        }
    }

    /// Returns the number of currently active authoritative operations.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    /// Waits until all active authoritative operations have completed.
    pub async fn wait_until_idle(&self) {
        loop {
            let notified = self.idle_notify.notified();
            if self.active.load(Ordering::Acquire) == 0 {
                return;
            }
            notified.await;
        }
    }
}

/// RAII guard that keeps [`OperationTracker`] non-idle until dropped.
#[derive(Debug)]
pub struct OperationGuard {
    tracker: Arc<OperationTracker>,
}

impl Drop for OperationGuard {
    fn drop(&mut self) {
        if self.tracker.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.tracker.idle_notify.notify_waiters();
        }
    }
}

/// Exclusive process lock guarding `<state_dir>/coordinator.lock`.
#[derive(Debug)]
pub struct CoordinatorLock {
    _file: File,
    path: PathBuf,
}

impl CoordinatorLock {
    /// Acquires an exclusive non-blocking lock on `<state_dir>/coordinator.lock`.
    pub fn acquire(state_dir: &Path) -> Result<Self, CoordinatorError> {
        let lock_path = state_dir.join("coordinator.lock");
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| {
                tracing::error!(error = %e, "failed to open coordinator lock file");
                CoordinatorError::Internal("failed to open coordinator lock file".to_owned())
            })?;

        file.try_lock().map_err(|e| {
            tracing::warn!(error = %e, "coordinator lock already held by another process");
            CoordinatorError::Conflict(
                "another coordinator instance is already running for this state directory"
                    .to_owned(),
            )
        })?;

        Ok(Self {
            _file: file,
            path: lock_path,
        })
    }

    /// Returns the lock file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}
