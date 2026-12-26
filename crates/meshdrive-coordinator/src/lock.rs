//! Exclusive local process singleton lock for the coordinator state directory.
//!
//! Uses standard-library [`std::fs::File::try_lock`] (zero `unsafe` code).
//! The lock file is held for the coordinator's lifetime and never unlinked while held.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

use crate::error::CoordinatorError;

#[derive(Debug)]
struct LifecycleInner {
    admitting: bool,
    active_ops: usize,
    lock: Option<CoordinatorLock>,
}

/// Shared coordinator lifecycle controller owning the singleton lock, admission
/// state, and active-operation count.
///
/// Admission checks and operation registration are serialized under a single
/// mutex so new authoritative operations cannot start after shutdown begins,
/// and `CoordinatorLock` cannot be released while any [`OperationGuard`] exists.
#[derive(Debug)]
pub struct LifecycleController {
    inner: Mutex<LifecycleInner>,
    idle_notify: Notify,
}

/// Backwards-compatible alias for [`LifecycleController`].
pub type OperationTracker = LifecycleController;

impl LifecycleController {
    /// Creates a new [`LifecycleController`] owning `lock` with admission open.
    #[must_use]
    pub fn new(lock: CoordinatorLock) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(LifecycleInner {
                admitting: true,
                active_ops: 0,
                lock: Some(lock),
            }),
            idle_notify: Notify::new(),
        })
    }

    /// Creates a lockless [`LifecycleController`] for isolated unit/transport tests.
    #[must_use]
    pub fn new_for_tests() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(LifecycleInner {
                admitting: true,
                active_ops: 0,
                lock: None,
            }),
            idle_notify: Notify::new(),
        })
    }

    /// Atomically checks that admission is open and registers an active operation.
    pub fn try_enter(self: &Arc<Self>) -> Result<OperationGuard, CoordinatorError> {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !guard.admitting {
            return Err(CoordinatorError::ServiceUnavailable(
                "coordinator is shutting down".to_owned(),
            ));
        }
        guard.active_ops += 1;
        drop(guard);
        Ok(OperationGuard {
            tracker: Arc::clone(self),
        })
    }

    /// Registers an active operation unconditionally (for cleanup of already-admitted work
    /// or test harnesses).
    #[must_use]
    pub(crate) fn enter(self: &Arc<Self>) -> OperationGuard {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.active_ops += 1;
        drop(guard);
        OperationGuard {
            tracker: Arc::clone(self),
        }
    }

    /// Atomically closes admission to new authoritative operations.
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

    /// Returns whether new authoritative operations are currently admitted.
    #[must_use]
    pub fn is_admitting(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .admitting
    }

    /// Returns the number of currently active authoritative operations.
    #[must_use]
    pub fn active_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .active_ops
    }

    /// Waits until all active authoritative operations have completed.
    pub async fn wait_until_idle(&self) {
        loop {
            let notified = self.idle_notify.notified();
            if self.active_count() == 0 {
                return;
            }
            notified.await;
        }
    }

    /// Closes admission, waits for all active operations to finish, and releases
    /// the singleton lock.
    pub async fn shutdown_and_release(&self) {
        self.close_admission();
        self.wait_until_idle().await;
        let lock = {
            let mut guard = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.lock.take()
        };
        drop(lock);
    }
}

/// RAII guard that keeps [`LifecycleController`] non-idle and retains singleton
/// ownership until dropped.
#[derive(Debug)]
pub struct OperationGuard {
    tracker: Arc<LifecycleController>,
}

impl Drop for OperationGuard {
    fn drop(&mut self) {
        let should_notify = {
            let mut guard = self
                .tracker
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.active_ops = guard.active_ops.saturating_sub(1);
            guard.active_ops == 0
        };
        if should_notify {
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

impl Drop for CoordinatorLock {
    fn drop(&mut self) {
        // A concurrently spawned subprocess may briefly inherit a descriptor
        // until exec. Release ownership explicitly at the end of our lifetime.
        let _ = self._file.unlock();
    }
}
