//! Ordered, invariant-enforcing file manifest structures.
//!
//! Deserialization validates all ordering, offset, length, and SQLite range invariants
//! so malformed manifests cannot bypass validation.

use serde::{Deserialize, Deserializer, Serialize, de};

use crate::capacity::ByteCount;
use crate::chunking::ChunkSize;
use crate::digest::PlaintextDigest;
use crate::error::CoreError;
use crate::identity::{ChunkGenerationId, ChunkId, FileId};

/// Maximum manifest entries permitted in a single file manifest.
pub const MAX_MANIFEST_ENTRIES: usize = 1_000_000;

/// Single ordered entry in a [`FileManifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    chunk_index: u64,
    plaintext_offset: ByteCount,
    plaintext_length: ByteCount,
    plaintext_digest: PlaintextDigest,
    chunk_id: ChunkId,
    generation_id: ChunkGenerationId,
}

impl ManifestEntry {
    /// Returns the zero-based chunk index.
    #[must_use]
    pub const fn chunk_index(&self) -> u64 {
        self.chunk_index
    }

    /// Returns the byte offset in the logical plaintext file.
    #[must_use]
    pub const fn plaintext_offset(&self) -> ByteCount {
        self.plaintext_offset
    }

    /// Returns the plaintext byte length of this chunk (`1..=chunk_size`).
    #[must_use]
    pub const fn plaintext_length(&self) -> ByteCount {
        self.plaintext_length
    }

    /// Returns the plaintext BLAKE3 digest of this chunk.
    #[must_use]
    pub const fn plaintext_digest(&self) -> PlaintextDigest {
        self.plaintext_digest
    }

    /// Returns the logical [`ChunkId`].
    #[must_use]
    pub const fn chunk_id(&self) -> ChunkId {
        self.chunk_id
    }

    /// Returns the immutable physical [`ChunkGenerationId`].
    #[must_use]
    pub const fn generation_id(&self) -> ChunkGenerationId {
        self.generation_id
    }
}

/// Validated ordered manifest describing a complete logical file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileManifest {
    file_id: FileId,
    total_size: ByteCount,
    file_plaintext_digest: PlaintextDigest,
    chunk_size: ChunkSize,
    entries: Vec<ManifestEntry>,
}

#[derive(Deserialize)]
struct RawFileManifest {
    file_id: FileId,
    total_size: ByteCount,
    file_plaintext_digest: PlaintextDigest,
    chunk_size: ChunkSize,
    entries: Vec<ManifestEntry>,
}

impl<'de> Deserialize<'de> for FileManifest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawFileManifest::deserialize(deserializer)?;
        Self::from_parts(
            raw.file_id,
            raw.total_size,
            raw.file_plaintext_digest,
            raw.chunk_size,
            raw.entries,
        )
        .map_err(de::Error::custom)
    }
}

impl FileManifest {
    /// Validates and constructs a [`FileManifest`] from raw parts.
    pub fn from_parts(
        file_id: FileId,
        total_size: ByteCount,
        file_plaintext_digest: PlaintextDigest,
        chunk_size: ChunkSize,
        entries: Vec<ManifestEntry>,
    ) -> Result<Self, CoreError> {
        if entries.len() > MAX_MANIFEST_ENTRIES {
            return Err(CoreError::InvalidManifest {
                reason: format!(
                    "manifest entry count ({}) exceeds limit ({MAX_MANIFEST_ENTRIES})",
                    entries.len()
                ),
            });
        }

        let _ = total_size.to_sqlite_i64()?;
        let mut expected_offset = ByteCount::ZERO;
        let last_idx = entries.len().saturating_sub(1);

        for (pos, entry) in entries.iter().enumerate() {
            if entry.chunk_index != pos as u64 {
                return Err(CoreError::InvalidManifest {
                    reason: format!("expected chunk_index {pos}, found {}", entry.chunk_index),
                });
            }
            if entry.plaintext_offset != expected_offset {
                return Err(CoreError::InvalidManifest {
                    reason: format!(
                        "chunk {pos} expected offset {}, found {}",
                        expected_offset.as_u64(),
                        entry.plaintext_offset.as_u64()
                    ),
                });
            }
            if entry.plaintext_length == ByteCount::ZERO {
                return Err(CoreError::InvalidManifest {
                    reason: format!("chunk {pos} has zero plaintext length"),
                });
            }
            if pos < last_idx && entry.plaintext_length != chunk_size.as_byte_count() {
                return Err(CoreError::InvalidManifest {
                    reason: format!(
                        "non-final chunk {pos} length {} must equal chunk_size {}",
                        entry.plaintext_length.as_u64(),
                        chunk_size.as_usize()
                    ),
                });
            }
            if entry.plaintext_length > chunk_size.as_byte_count() {
                return Err(CoreError::InvalidManifest {
                    reason: format!(
                        "chunk {pos} length {} exceeds chunk_size {}",
                        entry.plaintext_length.as_u64(),
                        chunk_size.as_usize()
                    ),
                });
            }

            let _ = entry.plaintext_offset.to_sqlite_i64()?;
            let _ = entry.plaintext_length.to_sqlite_i64()?;
            expected_offset = expected_offset.checked_add(entry.plaintext_length)?;
        }

        if expected_offset != total_size {
            return Err(CoreError::InvalidManifest {
                reason: format!(
                    "sum of chunk lengths ({}) does not equal total_size ({})",
                    expected_offset.as_u64(),
                    total_size.as_u64()
                ),
            });
        }

        Ok(Self {
            file_id,
            total_size,
            file_plaintext_digest,
            chunk_size,
            entries,
        })
    }

    /// Returns the logical [`FileId`].
    #[must_use]
    pub const fn file_id(&self) -> FileId {
        self.file_id
    }

    /// Returns the total logical plaintext byte size.
    #[must_use]
    pub const fn total_size(&self) -> ByteCount {
        self.total_size
    }

    /// Returns the whole-file plaintext BLAKE3 digest.
    #[must_use]
    pub const fn file_plaintext_digest(&self) -> PlaintextDigest {
        self.file_plaintext_digest
    }

    /// Returns the configured [`ChunkSize`] used for this manifest.
    #[must_use]
    pub const fn chunk_size(&self) -> ChunkSize {
        self.chunk_size
    }

    /// Returns the ordered manifest entries.
    #[must_use]
    pub fn entries(&self) -> &[ManifestEntry] {
        &self.entries
    }
}

/// Incremental builder that validates each manifest entry as it is appended.
#[derive(Debug, Clone)]
pub struct FileManifestBuilder {
    file_id: FileId,
    chunk_size: ChunkSize,
    next_offset: ByteCount,
    entries: Vec<ManifestEntry>,
}

impl FileManifestBuilder {
    /// Starts building a new manifest for `file_id` with fixed `chunk_size`.
    #[must_use]
    pub const fn new(file_id: FileId, chunk_size: ChunkSize) -> Self {
        Self {
            file_id,
            chunk_size,
            next_offset: ByteCount::ZERO,
            entries: Vec::new(),
        }
    }

    /// Appends the next ordered chunk entry, enforcing length and offset invariants immediately.
    pub fn push_chunk(
        &mut self,
        plaintext_length: ByteCount,
        plaintext_digest: PlaintextDigest,
        chunk_id: ChunkId,
        generation_id: ChunkGenerationId,
    ) -> Result<(), CoreError> {
        if self.entries.len() >= MAX_MANIFEST_ENTRIES {
            return Err(CoreError::InvalidManifest {
                reason: format!("manifest exceeds maximum of {MAX_MANIFEST_ENTRIES} entries"),
            });
        }
        if plaintext_length == ByteCount::ZERO {
            return Err(CoreError::InvalidManifest {
                reason: "manifest cannot contain zero-length chunks".to_owned(),
            });
        }
        if plaintext_length > self.chunk_size.as_byte_count() {
            return Err(CoreError::InvalidManifest {
                reason: "chunk length exceeds configured chunk_size".to_owned(),
            });
        }
        if let Some(prev) = self.entries.last()
            && prev.plaintext_length != self.chunk_size.as_byte_count()
        {
            return Err(CoreError::InvalidManifest {
                reason: "cannot append after a partial final chunk".to_owned(),
            });
        }

        let new_offset = self.next_offset.checked_add(plaintext_length)?;
        let _ = new_offset.to_sqlite_i64()?;

        let entry = ManifestEntry {
            chunk_index: self.entries.len() as u64,
            plaintext_offset: self.next_offset,
            plaintext_length,
            plaintext_digest,
            chunk_id,
            generation_id,
        };
        self.entries.push(entry);
        self.next_offset = new_offset;
        Ok(())
    }

    /// Finalizes and returns the validated [`FileManifest`].
    pub fn build(self, file_plaintext_digest: PlaintextDigest) -> Result<FileManifest, CoreError> {
        FileManifest::from_parts(
            self.file_id,
            self.next_offset,
            file_plaintext_digest,
            self.chunk_size,
            self.entries,
        )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;
    use crate::hashing::hash_plaintext_chunk;

    #[test]
    fn builds_empty_and_repeated_chunk_manifests() {
        let cs = ChunkSize::new(64 * 1024).unwrap();
        let empty = FileManifestBuilder::new(FileId::new(), cs)
            .build(hash_plaintext_chunk(b""))
            .unwrap();
        assert_eq!(empty.total_size(), ByteCount::ZERO);
        assert!(empty.entries().is_empty());

        let chunk_a = ChunkId::new();
        let gen_a = ChunkGenerationId::new();
        let dig_a = hash_plaintext_chunk(b"a");
        let chunk_b = ChunkId::new();
        let gen_b = ChunkGenerationId::new();
        let dig_b = hash_plaintext_chunk(b"b");

        let mut builder = FileManifestBuilder::new(FileId::new(), cs);
        builder
            .push_chunk(cs.as_byte_count(), dig_a, chunk_a, gen_a)
            .unwrap();
        builder
            .push_chunk(cs.as_byte_count(), dig_b, chunk_b, gen_b)
            .unwrap();
        // Repeated reference to chunk_a at index 2 (partial final chunk)
        builder
            .push_chunk(ByteCount::new(128), dig_a, chunk_a, gen_a)
            .unwrap();

        let manifest = builder.build(hash_plaintext_chunk(b"whole")).unwrap();
        assert_eq!(manifest.entries().len(), 3);
        assert_eq!(manifest.entries()[0].chunk_id(), chunk_a);
        assert_eq!(manifest.entries()[2].chunk_id(), chunk_a);
        assert_eq!(manifest.total_size(), ByteCount::new(65_536 * 2 + 128));

        let json = serde_json::to_string(&manifest).unwrap();
        let decoded: FileManifest = serde_json::from_str(&json).unwrap();
        assert_eq!(manifest, decoded);
    }

    #[test]
    fn rejects_invalid_manifest_mutations() {
        let cs = ChunkSize::new(64 * 1024).unwrap();
        let cid = ChunkId::new();
        let gid = ChunkGenerationId::new();
        let dig = hash_plaintext_chunk(b"x");

        // Zero-length chunk rejected
        let mut b = FileManifestBuilder::new(FileId::new(), cs);
        assert!(b.push_chunk(ByteCount::ZERO, dig, cid, gid).is_err());

        // Appending after partial chunk rejected
        b.push_chunk(ByteCount::new(10), dig, cid, gid).unwrap();
        assert!(b.push_chunk(ByteCount::new(10), dig, cid, gid).is_err());

        // Tampered JSON total_size rejected on deserialize
        let valid = b.build(dig).unwrap();
        let mut v: serde_json::Value = serde_json::to_value(&valid).unwrap();
        v["total_size"] = serde_json::json!(999);
        assert!(serde_json::from_value::<FileManifest>(v).is_err());

        // Duplicate index rejected
        let bad_entry = ManifestEntry {
            chunk_index: 0,
            plaintext_offset: ByteCount::ZERO,
            plaintext_length: cs.as_byte_count(),
            plaintext_digest: dig,
            chunk_id: cid,
            generation_id: gid,
        };
        let dup_idx = vec![bad_entry.clone(), bad_entry];
        assert!(
            FileManifest::from_parts(FileId::new(), ByteCount::new(65_536 * 2), dig, cs, dup_idx)
                .is_err()
        );

        // Missing index (0, 2) rejected
        let missing_idx = vec![
            ManifestEntry {
                chunk_index: 0,
                plaintext_offset: ByteCount::ZERO,
                plaintext_length: cs.as_byte_count(),
                plaintext_digest: dig,
                chunk_id: cid,
                generation_id: gid,
            },
            ManifestEntry {
                chunk_index: 2,
                plaintext_offset: cs.as_byte_count(),
                plaintext_length: cs.as_byte_count(),
                plaintext_digest: dig,
                chunk_id: cid,
                generation_id: gid,
            },
        ];
        assert!(
            FileManifest::from_parts(
                FileId::new(),
                ByteCount::new(65_536 * 2),
                dig,
                cs,
                missing_idx
            )
            .is_err()
        );

        // Incorrect offset rejected
        let bad_offset = vec![
            ManifestEntry {
                chunk_index: 0,
                plaintext_offset: ByteCount::ZERO,
                plaintext_length: cs.as_byte_count(),
                plaintext_digest: dig,
                chunk_id: cid,
                generation_id: gid,
            },
            ManifestEntry {
                chunk_index: 1,
                plaintext_offset: ByteCount::new(100),
                plaintext_length: cs.as_byte_count(),
                plaintext_digest: dig,
                chunk_id: cid,
                generation_id: gid,
            },
        ];
        assert!(
            FileManifest::from_parts(
                FileId::new(),
                ByteCount::new(65_536 * 2),
                dig,
                cs,
                bad_offset
            )
            .is_err()
        );
    }
}
