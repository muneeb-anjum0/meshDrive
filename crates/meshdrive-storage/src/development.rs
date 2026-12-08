//! Development-only plaintext payload adapter, scoped in-memory deduplication,
//! local ingestion, and verified file reconstruction.
//!
//! **WARNING:** Payloads written by this module use the `MDDEV01\0` development format
//! and are **unencrypted**. They are incompatible with production `MDCH` v1 encrypted
//! envelopes (Phase 6) and must never be used for sensitive data.

use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use meshdrive_core::{
    ByteCount, ChunkGenerationId, ChunkId, ChunkSize, FileId, FileManifest, FileManifestBuilder,
    IncrementalPlaintextHasher, PayloadDigest, PlaintextDigest, hash_payload, hash_plaintext_chunk,
    stream_chunks,
};
use tempfile::NamedTempFile;

use crate::error::StorageError;
use crate::layout::sync_dir;
use crate::store::LocalPayloadStore;

/// Magic header distinguishing Phase 2 development payloads from production `MDCH` envelopes.
pub const DEV_PAYLOAD_MAGIC: [u8; 8] = *b"MDDEV01\0";
/// Header size of the development payload format (`8B magic + 8B plaintext_len`).
pub const DEV_PAYLOAD_HEADER_LEN: usize = 16;
/// Default upper bound for the in-memory session deduplication index.
pub const DEFAULT_MAX_DEDUP_ENTRIES: usize = 100_000;

/// Encodes plaintext chunk bytes into the Phase 2 development payload format (`MDDEV01\0`).
#[must_use]
pub fn encode_dev_payload(plaintext: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(DEV_PAYLOAD_HEADER_LEN + plaintext.len());
    out.extend_from_slice(&DEV_PAYLOAD_MAGIC);
    out.extend_from_slice(&(plaintext.len() as u64).to_le_bytes());
    out.extend_from_slice(plaintext);
    out
}

/// Decodes and validates a Phase 2 development payload (`MDDEV01\0`).
pub fn decode_dev_payload(payload: &[u8]) -> Result<&[u8], StorageError> {
    if payload.len() < DEV_PAYLOAD_HEADER_LEN {
        return Err(StorageError::InvalidPayloadFormat {
            reason: "payload shorter than development header",
        });
    }
    if payload[..8] != DEV_PAYLOAD_MAGIC {
        return Err(StorageError::InvalidPayloadFormat {
            reason: "invalid development magic header",
        });
    }
    let len_bytes: [u8; 8] =
        payload[8..16]
            .try_into()
            .map_err(|_| StorageError::InvalidPayloadFormat {
                reason: "invalid length field",
            })?;
    let expected_len = u64::from_le_bytes(len_bytes);
    let body = &payload[DEV_PAYLOAD_HEADER_LEN..];
    if body.len() as u64 != expected_len {
        return Err(StorageError::InvalidPayloadFormat {
            reason: "declared plaintext length does not match payload body",
        });
    }
    Ok(body)
}

/// Canonical chunk descriptor stored in [`DevDeduplicationIndex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CanonicalDevChunk {
    /// Logical chunk identifier.
    pub chunk_id: ChunkId,
    /// Immutable physical generation identifier.
    pub generation_id: ChunkGenerationId,
    /// Plaintext BLAKE3 digest.
    pub plaintext_digest: PlaintextDigest,
    /// Plaintext chunk byte length.
    pub plaintext_length: ByteCount,
    /// Physical payload BLAKE3 digest.
    pub payload_digest: PayloadDigest,
    /// Physical payload byte length.
    pub payload_length: ByteCount,
}

/// Explicitly session-scoped, in-memory deduplication index for Phase 2 development.
///
/// Does **not** persist across process restarts (persistent deduplication arrives in Phase 3).
#[derive(Debug, Clone)]
pub struct DevDeduplicationIndex {
    entries: HashMap<PlaintextDigest, CanonicalDevChunk>,
    max_entries: usize,
}

impl DevDeduplicationIndex {
    /// Creates an empty index bounded by `max_entries`.
    #[must_use]
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            max_entries,
        }
    }

    /// Number of unique canonical chunks currently tracked in memory.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if no chunks are tracked.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Default for DevDeduplicationIndex {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_DEDUP_ENTRIES)
    }
}

/// Summary of a completed local ingestion operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestResult {
    /// Logical plaintext bytes ingested.
    pub logical_bytes: ByteCount,
    /// Number of logical chunks in the manifest.
    pub logical_chunks: u64,
    /// Number of new physical payloads persisted to disk.
    pub new_physical_payloads: u64,
    /// Number of chunk references satisfied by deduplication.
    pub reused_chunk_references: u64,
    /// Total physical payload bytes newly written to disk.
    pub new_payload_bytes: ByteCount,
    /// Whole-file plaintext BLAKE3 digest.
    pub file_digest: PlaintextDigest,
    /// Validated ordered file manifest.
    pub manifest: FileManifest,
}

/// Sequential Phase 2 development ingest and reconstruction engine.
#[derive(Debug)]
pub struct LocalDevEngine {
    store: LocalPayloadStore,
    chunk_size: ChunkSize,
    dedup: DevDeduplicationIndex,
    manifests: HashMap<FileId, Vec<CanonicalDevChunk>>,
}

impl LocalDevEngine {
    /// Creates a new development engine over `store` with fixed `chunk_size`.
    #[must_use]
    pub fn new(store: LocalPayloadStore, chunk_size: ChunkSize) -> Self {
        Self {
            store,
            chunk_size,
            dedup: DevDeduplicationIndex::default(),
            manifests: HashMap::new(),
        }
    }

    /// Returns a reference to the underlying [`LocalPayloadStore`].
    #[must_use]
    pub const fn store(&self) -> &LocalPayloadStore {
        &self.store
    }

    /// Returns a reference to the session-scoped [`DevDeduplicationIndex`].
    #[must_use]
    pub const fn dedup_index(&self) -> &DevDeduplicationIndex {
        &self.dedup
    }

    /// Ingests an arbitrary byte stream, deduplicating within the current engine session.
    pub fn ingest<R: Read>(
        &mut self,
        file_id: FileId,
        reader: R,
    ) -> Result<IngestResult, StorageError> {
        let mut builder = FileManifestBuilder::new(file_id, self.chunk_size);
        let mut file_hasher = IncrementalPlaintextHasher::new();
        let mut new_physical_payloads: u64 = 0;
        let mut reused_chunk_references: u64 = 0;
        let mut new_payload_bytes = ByteCount::ZERO;
        let mut chunk_descriptors = Vec::new();

        let store = &self.store;
        let dedup = &mut self.dedup;

        let total_bytes = stream_chunks(
            reader,
            self.chunk_size,
            |chunk| -> Result<(), StorageError> {
                file_hasher.update(chunk.data);
                let plaintext_digest = hash_plaintext_chunk(chunk.data);
                let plaintext_len = ByteCount::new(chunk.data.len() as u64);

                if let Some(&existing) = dedup.entries.get(&plaintext_digest) {
                    if existing.plaintext_length != plaintext_len {
                        return Err(StorageError::InvalidPayloadFormat {
                            reason: "deduplication length mismatch",
                        });
                    }
                    // Never trust an index entry without verifying physical storage integrity.
                    store.verify(
                        existing.generation_id,
                        existing.payload_length,
                        existing.payload_digest,
                    )?;
                    builder.push_chunk(
                        plaintext_len,
                        plaintext_digest,
                        existing.chunk_id,
                        existing.generation_id,
                    )?;
                    chunk_descriptors.push(existing);
                    reused_chunk_references += 1;
                    return Ok(());
                }

                if dedup.entries.len() >= dedup.max_entries {
                    return Err(StorageError::DedupIndexLimitExceeded(dedup.max_entries));
                }

                let chunk_id = ChunkId::new();
                let generation_id = ChunkGenerationId::new();
                let encoded = encode_dev_payload(chunk.data);
                let payload_len = ByteCount::new(encoded.len() as u64);
                let payload_digest = hash_payload(&encoded);

                store.put_immutable(
                    generation_id,
                    payload_len,
                    payload_digest,
                    Cursor::new(&encoded),
                )?;

                let descriptor = CanonicalDevChunk {
                    chunk_id,
                    generation_id,
                    plaintext_digest,
                    plaintext_length: plaintext_len,
                    payload_digest,
                    payload_length: payload_len,
                };
                dedup.entries.insert(plaintext_digest, descriptor);

                builder.push_chunk(plaintext_len, plaintext_digest, chunk_id, generation_id)?;
                chunk_descriptors.push(descriptor);
                new_physical_payloads += 1;
                new_payload_bytes = new_payload_bytes.checked_add(payload_len)?;
                Ok(())
            },
        )?;

        let file_digest = file_hasher.finalize();
        let logical_chunks = builder.build(file_digest)?;
        let chunk_count = logical_chunks.entries().len() as u64;
        self.manifests.insert(file_id, chunk_descriptors);

        Ok(IngestResult {
            logical_bytes: total_bytes,
            logical_chunks: chunk_count,
            new_physical_payloads,
            reused_chunk_references,
            new_payload_bytes,
            file_digest,
            manifest: logical_chunks,
        })
    }

    /// Reconstructs `manifest` into `writer`, verifying every chunk and the whole-file digest.
    ///
    /// Note: writing to an arbitrary [`Write`] sink is not atomic if a later chunk fails.
    /// Use [`Self::reconstruct_to_path`] for atomic no-overwrite file output.
    pub fn reconstruct_to_writer<W: Write>(
        &self,
        manifest: &FileManifest,
        mut writer: W,
    ) -> Result<(), StorageError> {
        let mut file_hasher = IncrementalPlaintextHasher::new();
        let mut total_written = ByteCount::ZERO;

        for entry in manifest.entries() {
            let expected_payload_len = entry
                .plaintext_length()
                .checked_add(ByteCount::new(DEV_PAYLOAD_HEADER_LEN as u64))?;

            let expected_payload_digest = self
                .manifests
                .get(&manifest.file_id())
                .and_then(|list| list.get(entry.chunk_index() as usize))
                .map(|d| d.payload_digest)
                .or_else(|| {
                    self.dedup
                        .entries
                        .get(&entry.plaintext_digest())
                        .map(|d| d.payload_digest)
                });

            let payload_bytes = if let Some(digest) = expected_payload_digest {
                self.store
                    .get_verified(entry.generation_id(), expected_payload_len, digest)?
            } else {
                let meta = self.store.inspect(entry.generation_id())?;
                self.store
                    .get_verified(entry.generation_id(), expected_payload_len, meta.digest)?
            };

            let plaintext = decode_dev_payload(&payload_bytes)?;
            if ByteCount::new(plaintext.len() as u64) != entry.plaintext_length() {
                return Err(StorageError::InvalidLength {
                    expected: entry.plaintext_length(),
                    actual: ByteCount::new(plaintext.len() as u64),
                });
            }

            let actual_chunk_digest = hash_plaintext_chunk(plaintext);
            if actual_chunk_digest != entry.plaintext_digest() {
                return Err(StorageError::PlaintextDigestMismatch {
                    expected: entry.plaintext_digest(),
                    actual: actual_chunk_digest,
                });
            }

            writer
                .write_all(plaintext)
                .map_err(|source| StorageError::Io {
                    context: "writing reconstructed plaintext",
                    source,
                })?;
            file_hasher.update(plaintext);
            total_written = total_written.checked_add(entry.plaintext_length())?;
        }

        if total_written != manifest.total_size() {
            return Err(StorageError::InvalidLength {
                expected: manifest.total_size(),
                actual: total_written,
            });
        }

        let actual_file_digest = file_hasher.finalize();
        if actual_file_digest != manifest.file_plaintext_digest() {
            return Err(StorageError::FileDigestMismatch {
                expected: manifest.file_plaintext_digest(),
                actual: actual_file_digest,
            });
        }

        Ok(())
    }

    /// Reconstructs `manifest` to a new file at `dest` without overwriting existing files.
    pub fn reconstruct_to_path(
        &self,
        manifest: &FileManifest,
        dest: &Path,
    ) -> Result<(), StorageError> {
        if dest.exists() {
            return Err(StorageError::DestinationExists(dest.to_path_buf()));
        }
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut tmp = NamedTempFile::new_in(parent).map_err(|source| StorageError::Io {
            context: "creating temporary reconstruction output",
            source,
        })?;

        self.reconstruct_to_writer(manifest, tmp.as_file_mut())?;
        tmp.as_file()
            .sync_all()
            .map_err(|source| StorageError::Io {
                context: "syncing reconstructed output",
                source,
            })?;

        match fs::hard_link(tmp.path(), dest) {
            Ok(()) => {
                sync_dir(parent)?;
                drop(tmp);
                Ok(())
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                drop(tmp);
                Err(StorageError::DestinationExists(dest.to_path_buf()))
            }
            Err(source) => {
                drop(tmp);
                Err(StorageError::Io {
                    context: "publishing reconstructed output",
                    source,
                })
            }
        }
    }

    /// Reads and verifies the file via [`File::open`] to confirm readability on disk.
    pub fn verify_manifest_on_disk(&self, manifest: &FileManifest) -> Result<(), StorageError> {
        let mut sink = std::io::sink();
        self.reconstruct_to_writer(manifest, &mut sink)
    }
}
