//! Filesystem path layout and directory synchronization for local chunk storage.
//!
//! All physical paths are derived strictly from validated [`ChunkGenerationId`] UUIDv4s,
//! never from user-supplied filenames.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use meshdrive_core::ChunkGenerationId;
use tempfile::NamedTempFile;

use crate::error::StorageError;

/// Storage namespace separating Phase 2 development payloads from Phase 6 encrypted envelopes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageNamespace {
    /// Phase 2 unencrypted development payloads (`payloads/<2-hex>/<uuid>.devchunk`).
    Development,
    /// Production encrypted envelopes (`chunks/<2-hex>/<uuid>.mchk`).
    Production,
}

impl StorageNamespace {
    const fn data_dir_name(self) -> &'static str {
        match self {
            Self::Development => "payloads",
            Self::Production => "chunks",
        }
    }

    const fn file_extension(self) -> &'static str {
        match self {
            Self::Development => "devchunk",
            Self::Production => "mchk",
        }
    }
}

/// Manages validated directory layout under a service-owned storage root.
///
/// Trust assumption: the storage root directory is owned by the MeshDrive service user
/// and protected by OS filesystem permissions against tampering by unprivileged local users.
#[derive(Debug, Clone)]
pub struct StorageLayout {
    root: PathBuf,
    data_dir: PathBuf,
    tmp_dir: PathBuf,
    namespace: StorageNamespace,
}

impl StorageLayout {
    /// Initializes and validates the storage directory layout under `root`.
    pub fn open(root: impl AsRef<Path>, namespace: StorageNamespace) -> Result<Self, StorageError> {
        let root_ref = root.as_ref();
        if root_ref.as_os_str().is_empty() {
            return Err(StorageError::InvalidStorageRoot {
                reason: "storage root path cannot be empty".to_owned(),
            });
        }

        if let Ok(meta) = fs::symlink_metadata(root_ref) {
            if meta.file_type().is_symlink() {
                return Err(StorageError::InvalidStorageRoot {
                    reason: "storage root must not be a symbolic link".to_owned(),
                });
            }
            if !meta.is_dir() {
                return Err(StorageError::InvalidStorageRoot {
                    reason: "storage root exists but is not a directory".to_owned(),
                });
            }
        } else {
            fs::create_dir_all(root_ref).map_err(|source| StorageError::Io {
                context: "creating storage root",
                source,
            })?;
        }

        let canonical_root = fs::canonicalize(root_ref).map_err(|source| StorageError::Io {
            context: "canonicalizing storage root",
            source,
        })?;

        let data_dir = canonical_root.join(namespace.data_dir_name());
        let tmp_dir = canonical_root.join("tmp");

        for dir in [&data_dir, &tmp_dir] {
            if let Ok(meta) = fs::symlink_metadata(dir)
                && meta.file_type().is_symlink()
            {
                return Err(StorageError::InvalidStorageRoot {
                    reason: format!("sub-directory {} must not be a symlink", dir.display()),
                });
            }
            fs::create_dir_all(dir).map_err(|source| StorageError::Io {
                context: "creating storage subdirectory",
                source,
            })?;
        }

        sync_dir(&canonical_root)?;
        sync_dir(&data_dir)?;
        sync_dir(&tmp_dir)?;

        Ok(Self {
            root: canonical_root,
            data_dir,
            tmp_dir,
            namespace,
        })
    }

    /// Returns the canonical storage root path.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the shard directory (`<data_dir>/<2-hex>`) for `gen_id`.
    #[must_use]
    pub fn shard_dir(&self, gen_id: ChunkGenerationId) -> PathBuf {
        let hex = gen_id.to_string();
        let prefix = &hex[..2];
        self.data_dir.join(prefix)
    }

    /// Returns the deterministic immutable payload path for `gen_id`.
    #[must_use]
    pub fn payload_path(&self, gen_id: ChunkGenerationId) -> PathBuf {
        let filename = format!("{gen_id}.{}", self.namespace.file_extension());
        self.shard_dir(gen_id).join(filename)
    }

    /// Ensures the shard directory exists, syncing `data_dir` even during concurrent creation.
    pub fn ensure_shard_dir(&self, gen_id: ChunkGenerationId) -> Result<PathBuf, StorageError> {
        let shard = self.shard_dir(gen_id);
        let existed = shard.exists();
        if !existed {
            fs::create_dir_all(&shard).map_err(|source| StorageError::Io {
                context: "creating shard directory",
                source,
            })?;
        }
        // Another writer may have created the shard without syncing its parent yet.
        sync_dir(&self.data_dir)?;
        Ok(shard)
    }

    /// Creates a unique staging temporary file inside `tmp/` on the same filesystem.
    pub fn create_temp_file(&self) -> Result<NamedTempFile, StorageError> {
        NamedTempFile::new_in(&self.tmp_dir).map_err(|source| StorageError::Io {
            context: "creating temporary staging file",
            source,
        })
    }
}

/// Calls `sync_all()` on a directory handle to persist directory entries.
pub fn sync_dir(path: &Path) -> Result<(), StorageError> {
    let dir = File::open(path).map_err(|source| StorageError::Io {
        context: "opening directory for sync",
        source,
    })?;
    dir.sync_all().map_err(|source| StorageError::Io {
        context: "syncing directory",
        source,
    })
}
