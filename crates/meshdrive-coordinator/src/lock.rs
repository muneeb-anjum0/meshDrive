//! Exclusive local process singleton lock for the coordinator state directory.
//!
//! Uses standard-library [`std::fs::File::try_lock`] (zero `unsafe` code).
//! The lock file is held for the coordinator's lifetime and never unlinked while held.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use crate::error::CoordinatorError;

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
