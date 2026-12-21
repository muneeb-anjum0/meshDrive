//! Immutable opaque payload store with atomic no-replace `hard_link` publication.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use meshdrive_core::{ByteCount, ChunkGenerationId, PayloadDigest};

use crate::error::StorageError;
use crate::layout::{StorageLayout, StorageNamespace, sync_dir};

const IO_BUF_SIZE: usize = 64 * 1024;

/// Outcome of publishing an immutable physical payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PutOutcome {
    /// A new physical payload file was published atomically.
    Created,
    /// An identical payload already existed and was verified against `expected_digest`.
    AlreadyPresent,
}

/// Metadata observed for a persisted physical payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayloadMetadata {
    /// Generation identifier.
    pub generation_id: ChunkGenerationId,
    /// Persisted byte length.
    pub length: ByteCount,
    /// Computed BLAKE3 payload digest.
    pub digest: PayloadDigest,
}

/// Test-only fault injection boundaries for crash-consistency verification.
#[doc(hidden)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultPoint {
    BeforeTempCreate,
    AfterTempCreate,
    DuringStreaming,
    AfterTempSync,
    BeforeHardLink,
    AfterHardLink,
    BeforeDirSync,
    AfterDirSync,
}

/// Local filesystem store for immutable opaque payloads.
///
/// Uses synchronous POSIX filesystem primitives (`hard_link`, `sync_all`) and bounded
/// 64 KiB streaming buffers. Future Tokio callers should invoke this via `spawn_blocking`.
#[derive(Debug, Clone)]
pub struct LocalPayloadStore {
    layout: StorageLayout,
    max_payload_bytes: ByteCount,
}

impl LocalPayloadStore {
    /// Opens a development-namespaced payload store (`payloads/*.devchunk`).
    pub fn open_development(
        root: impl AsRef<Path>,
        max_payload_bytes: ByteCount,
    ) -> Result<Self, StorageError> {
        Self::open_with_namespace(root, max_payload_bytes, StorageNamespace::Development)
    }

    /// Opens a store with an explicit [`StorageNamespace`].
    pub fn open_with_namespace(
        root: impl AsRef<Path>,
        max_payload_bytes: ByteCount,
        namespace: StorageNamespace,
    ) -> Result<Self, StorageError> {
        if max_payload_bytes == ByteCount::ZERO {
            return Err(StorageError::InvalidStorageRoot {
                reason: "max_payload_bytes must be greater than zero".to_owned(),
            });
        }
        let layout = StorageLayout::open(root, namespace)?;
        Ok(Self {
            layout,
            max_payload_bytes,
        })
    }

    /// Returns the underlying [`StorageLayout`].
    #[must_use]
    pub const fn layout(&self) -> &StorageLayout {
        &self.layout
    }

    /// Atomically publishes an immutable payload without replacing existing content.
    pub fn put_immutable<R: Read>(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
        reader: R,
    ) -> Result<PutOutcome, StorageError> {
        self.put_immutable_with_fault_hook(gen_id, expected_len, expected_digest, reader, &|_| {
            Ok(())
        })
    }

    /// Same as [`Self::put_immutable`], with a test hook at crash-consistency boundaries.
    #[doc(hidden)]
    pub fn put_immutable_with_fault_hook<R, F>(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
        mut reader: R,
        hook: &F,
    ) -> Result<PutOutcome, StorageError>
    where
        R: Read,
        F: Fn(FaultPoint) -> Result<(), StorageError>,
    {
        if expected_len == ByteCount::ZERO {
            return Err(StorageError::InvalidLength {
                expected: ByteCount::new(1),
                actual: ByteCount::ZERO,
            });
        }
        if expected_len > self.max_payload_bytes {
            return Err(StorageError::PayloadTooLarge {
                max: self.max_payload_bytes,
                actual: expected_len,
            });
        }

        hook(FaultPoint::BeforeTempCreate)?;
        let mut tmp = self.layout.create_temp_file()?;
        hook(FaultPoint::AfterTempCreate)?;

        let mut buf = [0u8; IO_BUF_SIZE];
        let mut hasher = blake3::Hasher::new();
        let mut written = ByteCount::ZERO;
        let max_to_read = expected_len.as_u64();

        loop {
            let remaining = max_to_read.saturating_sub(written.as_u64());
            let read_cap = if remaining == 0 {
                // Read 1 extra byte to detect oversized streams immediately without unbounded writes.
                1
            } else {
                usize::try_from(remaining.min(IO_BUF_SIZE as u64)).unwrap_or(IO_BUF_SIZE)
            };

            match reader.read(&mut buf[..read_cap]) {
                Ok(0) => break,
                Ok(n) => {
                    if remaining == 0 {
                        let actual = written.checked_add(ByteCount::new(n as u64))?;
                        return Err(StorageError::InvalidLength {
                            expected: expected_len,
                            actual,
                        });
                    }
                    tmp.as_file_mut()
                        .write_all(&buf[..n])
                        .map_err(|source| StorageError::Io {
                            context: "writing temporary payload",
                            source,
                        })?;
                    hasher.update(&buf[..n]);
                    written = written.checked_add(ByteCount::new(n as u64))?;
                    hook(FaultPoint::DuringStreaming)?;
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => {
                    return Err(StorageError::Io {
                        context: "reading payload input stream",
                        source: err,
                    });
                }
            }
        }

        if written != expected_len {
            return Err(StorageError::InvalidLength {
                expected: expected_len,
                actual: written,
            });
        }

        let actual_digest = PayloadDigest::from_bytes(*hasher.finalize().as_bytes());
        if actual_digest != expected_digest {
            return Err(StorageError::DigestMismatch {
                expected: expected_digest,
                actual: actual_digest,
            });
        }

        tmp.as_file()
            .sync_all()
            .map_err(|source| StorageError::Io {
                context: "syncing temporary payload",
                source,
            })?;
        hook(FaultPoint::AfterTempSync)?;

        let shard_dir = self.layout.ensure_shard_dir(gen_id)?;
        let dest_path = self.layout.payload_path(gen_id);

        hook(FaultPoint::BeforeHardLink)?;
        match fs::hard_link(tmp.path(), &dest_path) {
            Ok(()) => {
                hook(FaultPoint::AfterHardLink)?;
                hook(FaultPoint::BeforeDirSync)?;
                sync_dir(&shard_dir)?;
                hook(FaultPoint::AfterDirSync)?;
                // Closing `tmp` removes only the staging link in tmp/, leaving `dest_path` intact.
                drop(tmp);
                Ok(PutOutcome::Created)
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                drop(tmp);
                self.verify_existing_for_idempotency(
                    gen_id,
                    &dest_path,
                    &shard_dir,
                    expected_len,
                    expected_digest,
                )
            }
            Err(source) => Err(StorageError::Io {
                context: "atomic hard-link publication",
                source,
            }),
        }
    }

    fn verify_existing_for_idempotency(
        &self,
        gen_id: ChunkGenerationId,
        dest_path: &Path,
        shard_dir: &Path,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> Result<PutOutcome, StorageError> {
        let meta = inspect_path(gen_id, dest_path)?;
        if meta.length != expected_len || meta.digest != expected_digest {
            return Err(StorageError::ConflictingPayload(gen_id));
        }
        Self::sync_existing(dest_path, shard_dir)?;
        Ok(PutOutcome::AlreadyPresent)
    }

    fn sync_existing(dest_path: &Path, shard_dir: &Path) -> Result<(), StorageError> {
        // Ensure durability even if a concurrent creator linked `dest_path` just before syncing.
        let f = File::open(dest_path).map_err(|source| StorageError::Io {
            context: "opening existing payload for sync",
            source,
        })?;
        f.sync_all().map_err(|source| StorageError::Io {
            context: "syncing existing payload",
            source,
        })?;
        sync_dir(shard_dir)?;
        Ok(())
    }

    /// Verification used as a publication receipt must also establish durability.
    pub fn verify_durable(
        &self,
        id: ChunkGenerationId,
        len: ByteCount,
        digest: PayloadDigest,
    ) -> Result<(), StorageError> {
        self.verify(id, len, digest)?;
        Self::sync_existing(&self.layout.payload_path(id), &self.layout.shard_dir(id))
    }

    /// Reads and cryptographically verifies a persisted payload in one pass (no reopen race).
    pub fn get_verified(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> Result<Vec<u8>, StorageError> {
        if expected_len > self.max_payload_bytes {
            return Err(StorageError::PayloadTooLarge {
                max: self.max_payload_bytes,
                actual: expected_len,
            });
        }
        let path = self.layout.payload_path(gen_id);
        let file = open_regular_file(gen_id, &path)?;
        let file_len = ByteCount::new(
            file.metadata()
                .map_err(|source| StorageError::Io {
                    context: "reading payload metadata",
                    source,
                })?
                .len(),
        );
        if file_len != expected_len {
            return Err(StorageError::InvalidLength {
                expected: expected_len,
                actual: file_len,
            });
        }

        let cap =
            usize::try_from(expected_len.as_u64()).map_err(|_| StorageError::PayloadTooLarge {
                max: self.max_payload_bytes,
                actual: expected_len,
            })?;
        let mut data = Vec::with_capacity(cap);
        let mut limited = file.take(expected_len.as_u64().saturating_add(1));
        limited
            .read_to_end(&mut data)
            .map_err(|source| StorageError::Io {
                context: "reading verified payload",
                source,
            })?;

        let actual_len = ByteCount::new(data.len() as u64);
        if actual_len != expected_len {
            return Err(StorageError::InvalidLength {
                expected: expected_len,
                actual: actual_len,
            });
        }

        let actual_digest = meshdrive_core::hash_payload(&data);
        if actual_digest != expected_digest {
            return Err(StorageError::DigestMismatch {
                expected: expected_digest,
                actual: actual_digest,
            });
        }

        Ok(data)
    }

    /// Verifies persisted payload length and digest using a bounded 64 KiB buffer.
    pub fn verify(
        &self,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> Result<(), StorageError> {
        let path = self.layout.payload_path(gen_id);
        let meta = inspect_path(gen_id, &path)?;
        if meta.length != expected_len {
            return Err(StorageError::InvalidLength {
                expected: expected_len,
                actual: meta.length,
            });
        }
        if meta.digest != expected_digest {
            return Err(StorageError::DigestMismatch {
                expected: expected_digest,
                actual: meta.digest,
            });
        }
        Ok(())
    }

    /// Checks whether a payload file exists for `gen_id`.
    pub fn exists(&self, gen_id: ChunkGenerationId) -> Result<bool, StorageError> {
        let path = self.layout.payload_path(gen_id);
        match fs::symlink_metadata(&path) {
            Ok(m) => Ok(m.is_file()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(source) => Err(StorageError::Io {
                context: "checking payload existence",
                source,
            }),
        }
    }

    /// Inspects actual length and digest of a persisted payload.
    pub fn inspect(&self, gen_id: ChunkGenerationId) -> Result<PayloadMetadata, StorageError> {
        let path = self.layout.payload_path(gen_id);
        inspect_path(gen_id, &path)
    }
}

fn open_regular_file(gen_id: ChunkGenerationId, path: &Path) -> Result<File, StorageError> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            return Err(StorageError::MissingPayload(gen_id));
        }
        Err(source) => {
            return Err(StorageError::Io {
                context: "inspecting payload path",
                source,
            });
        }
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(StorageError::InvalidStorageRoot {
            reason: format!("{} is not a regular file", path.display()),
        });
    }
    File::open(path).map_err(|err| {
        if err.kind() == io::ErrorKind::NotFound {
            StorageError::MissingPayload(gen_id)
        } else {
            StorageError::Io {
                context: "opening payload file",
                source: err,
            }
        }
    })
}

fn inspect_path(gen_id: ChunkGenerationId, path: &Path) -> Result<PayloadMetadata, StorageError> {
    let mut file = open_regular_file(gen_id, path)?;
    let mut buf = [0u8; IO_BUF_SIZE];
    let mut hasher = blake3::Hasher::new();
    let mut total = ByteCount::ZERO;

    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buf[..n]);
                total = total.checked_add(ByteCount::new(n as u64))?;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(source) => {
                return Err(StorageError::Io {
                    context: "hashing stored payload",
                    source,
                });
            }
        }
    }

    Ok(PayloadMetadata {
        generation_id: gen_id,
        length: total,
        digest: PayloadDigest::from_bytes(*hasher.finalize().as_bytes()),
    })
}
