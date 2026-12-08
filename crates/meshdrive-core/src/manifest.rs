//! Ordered, invariant-enforcing file manifest structures.
//!
//! Deserialization uses a bounded sequence visitor and validates all ordering, offset,
//! length, identity-consistency, and SQLite range invariants so malformed or oversized
//! manifests cannot bypass validation or cause unbounded pre-check allocation.
//! Note: The coordinator constructs manifests from authoritative ingestion results and
//! never accepts raw client-supplied manifests.

use std::collections::HashMap;
use std::fmt;

use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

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

fn deserialize_bounded_entries<'de, D>(deserializer: D) -> Result<Vec<ManifestEntry>, D::Error>
where
    D: Deserializer<'de>,
{
    struct BoundedEntriesVisitor;

    impl<'de> Visitor<'de> for BoundedEntriesVisitor {
        type Value = Vec<ManifestEntry>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(
                f,
                "a sequence of at most {MAX_MANIFEST_ENTRIES} manifest entries"
            )
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            if let Some(hint) = seq.size_hint()
                && hint > MAX_MANIFEST_ENTRIES
            {
                return Err(de::Error::custom(format!(
                    "manifest entry count ({hint}) exceeds limit ({MAX_MANIFEST_ENTRIES})"
                )));
            }
            let cap = seq.size_hint().unwrap_or(0).min(1024);
            let mut entries = Vec::with_capacity(cap);
            while let Some(entry) = seq.next_element::<ManifestEntry>()? {
                if entries.len() >= MAX_MANIFEST_ENTRIES {
                    return Err(de::Error::custom(format!(
                        "manifest entry count exceeds limit ({MAX_MANIFEST_ENTRIES})"
                    )));
                }
                entries.push(entry);
            }
            Ok(entries)
        }
    }

    deserializer.deserialize_seq(BoundedEntriesVisitor)
}

#[derive(Deserialize)]
struct RawFileManifest {
    file_id: FileId,
    total_size: ByteCount,
    file_plaintext_digest: PlaintextDigest,
    chunk_size: ChunkSize,
    #[serde(deserialize_with = "deserialize_bounded_entries")]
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

        let mut seen_chunks: HashMap<ChunkId, (PlaintextDigest, ByteCount)> = HashMap::new();
        let mut seen_gens: HashMap<ChunkGenerationId, (ChunkId, PlaintextDigest, ByteCount)> =
            HashMap::new();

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

            if let Some(&(prev_digest, prev_len)) = seen_chunks.get(&entry.chunk_id) {
                if prev_digest != entry.plaintext_digest || prev_len != entry.plaintext_length {
                    return Err(CoreError::InvalidManifest {
                        reason: format!(
                            "chunk_id {} has contradictory plaintext metadata at index {pos}",
                            entry.chunk_id
                        ),
                    });
                }
            } else {
                seen_chunks.insert(
                    entry.chunk_id,
                    (entry.plaintext_digest, entry.plaintext_length),
                );
            }

            if let Some(&(prev_cid, prev_digest, prev_len)) = seen_gens.get(&entry.generation_id) {
                if prev_cid != entry.chunk_id
                    || prev_digest != entry.plaintext_digest
                    || prev_len != entry.plaintext_length
                {
                    return Err(CoreError::InvalidManifest {
                        reason: format!(
                            "generation_id {} has contradictory metadata at index {pos}",
                            entry.generation_id
                        ),
                    });
                }
            } else {
                seen_gens.insert(
                    entry.generation_id,
                    (
                        entry.chunk_id,
                        entry.plaintext_digest,
                        entry.plaintext_length,
                    ),
                );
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
    seen_chunks: HashMap<ChunkId, (PlaintextDigest, ByteCount)>,
    seen_gens: HashMap<ChunkGenerationId, (ChunkId, PlaintextDigest, ByteCount)>,
}

impl FileManifestBuilder {
    /// Starts building a new manifest for `file_id` with fixed `chunk_size`.
    #[must_use]
    pub fn new(file_id: FileId, chunk_size: ChunkSize) -> Self {
        Self {
            file_id,
            chunk_size,
            next_offset: ByteCount::ZERO,
            entries: Vec::new(),
            seen_chunks: HashMap::new(),
            seen_gens: HashMap::new(),
        }
    }

    /// Appends the next ordered chunk entry, enforcing length, offset, and identity consistency.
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
        if let Some(&(prev_digest, prev_len)) = self.seen_chunks.get(&chunk_id)
            && (prev_digest != plaintext_digest || prev_len != plaintext_length)
        {
            return Err(CoreError::InvalidManifest {
                reason: format!("chunk_id {chunk_id} contradicts earlier plaintext descriptor"),
            });
        }
        if let Some(&(prev_cid, prev_digest, prev_len)) = self.seen_gens.get(&generation_id)
            && (prev_cid != chunk_id
                || prev_digest != plaintext_digest
                || prev_len != plaintext_length)
        {
            return Err(CoreError::InvalidManifest {
                reason: format!("generation_id {generation_id} contradicts earlier descriptor"),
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
        self.seen_chunks
            .entry(chunk_id)
            .or_insert((plaintext_digest, plaintext_length));
        self.seen_gens.entry(generation_id).or_insert((
            chunk_id,
            plaintext_digest,
            plaintext_length,
        ));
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
        let chunk_tail = ChunkId::new();
        let gen_tail = ChunkGenerationId::new();
        let dig_tail = hash_plaintext_chunk(b"tail");

        let mut builder = FileManifestBuilder::new(FileId::new(), cs);
        builder
            .push_chunk(cs.as_byte_count(), dig_a, chunk_a, gen_a)
            .unwrap();
        builder
            .push_chunk(cs.as_byte_count(), dig_b, chunk_b, gen_b)
            .unwrap();
        // Valid repeated reference to identical chunk_a / gen_a with identical length & digest
        builder
            .push_chunk(cs.as_byte_count(), dig_a, chunk_a, gen_a)
            .unwrap();
        builder
            .push_chunk(ByteCount::new(128), dig_tail, chunk_tail, gen_tail)
            .unwrap();

        let manifest = builder.build(hash_plaintext_chunk(b"whole")).unwrap();
        assert_eq!(manifest.entries().len(), 4);
        assert_eq!(manifest.entries()[0].chunk_id(), chunk_a);
        assert_eq!(manifest.entries()[2].chunk_id(), chunk_a);
        assert_eq!(manifest.total_size(), ByteCount::new(65_536 * 3 + 128));

        let json = serde_json::to_string(&manifest).unwrap();
        let decoded: FileManifest = serde_json::from_str(&json).unwrap();
        assert_eq!(manifest, decoded);
    }

    #[test]
    fn rejects_contradictory_chunk_and_generation_descriptors() {
        let cs = ChunkSize::new(64 * 1024).unwrap();
        let cid1 = ChunkId::new();
        let cid2 = ChunkId::new();
        let gid1 = ChunkGenerationId::new();
        let gid2 = ChunkGenerationId::new();
        let dig1 = hash_plaintext_chunk(b"one");
        let dig2 = hash_plaintext_chunk(b"two");

        // Same generation with different plaintext digest
        let mut b1 = FileManifestBuilder::new(FileId::new(), cs);
        b1.push_chunk(cs.as_byte_count(), dig1, cid1, gid1).unwrap();
        assert!(b1.push_chunk(cs.as_byte_count(), dig2, cid1, gid1).is_err());

        // Same generation with different logical ChunkId
        let mut b2 = FileManifestBuilder::new(FileId::new(), cs);
        b2.push_chunk(cs.as_byte_count(), dig1, cid1, gid1).unwrap();
        assert!(b2.push_chunk(cs.as_byte_count(), dig1, cid2, gid1).is_err());

        // Same generation with different length (even as final partial chunk)
        let mut b3 = FileManifestBuilder::new(FileId::new(), cs);
        b3.push_chunk(cs.as_byte_count(), dig1, cid1, gid1).unwrap();
        assert!(b3.push_chunk(ByteCount::new(64), dig1, cid1, gid1).is_err());

        // Same logical ChunkId with different plaintext digest across different generations
        let mut b4 = FileManifestBuilder::new(FileId::new(), cs);
        b4.push_chunk(cs.as_byte_count(), dig1, cid1, gid1).unwrap();
        assert!(b4.push_chunk(cs.as_byte_count(), dig2, cid1, gid2).is_err());
    }

    #[test]
    fn rejects_invalid_manifest_mutations() {
        let cs = ChunkSize::new(64 * 1024).unwrap();
        let cid = ChunkId::new();
        let gid = ChunkGenerationId::new();
        let dig = hash_plaintext_chunk(b"x");

        let mut b = FileManifestBuilder::new(FileId::new(), cs);
        assert!(b.push_chunk(ByteCount::ZERO, dig, cid, gid).is_err());

        b.push_chunk(ByteCount::new(10), dig, cid, gid).unwrap();
        assert!(b.push_chunk(ByteCount::new(10), dig, cid, gid).is_err());

        let valid = b.build(dig).unwrap();
        let mut v: serde_json::Value = serde_json::to_value(&valid).unwrap();
        v["total_size"] = serde_json::json!(999);
        assert!(serde_json::from_value::<FileManifest>(v).is_err());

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
    }
}
