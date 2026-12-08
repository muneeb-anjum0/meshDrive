//! BLAKE3 cryptographic hashing helpers preserving semantic digest separation.
//!
//! Hashing alone provides integrity verification only against trusted expected digests;
//! authenticated encryption is added in Phase 6.

use std::io::{self, Read};

use crate::capacity::ByteCount;
use crate::digest::{PayloadDigest, PlaintextDigest};
use crate::error::CoreError;

/// Computes the BLAKE3 [`PlaintextDigest`] of a plaintext chunk slice.
#[must_use]
pub fn hash_plaintext_chunk(data: &[u8]) -> PlaintextDigest {
    let hash = blake3::hash(data);
    PlaintextDigest::from_bytes(*hash.as_bytes())
}

/// Computes the BLAKE3 [`PayloadDigest`] of an opaque physical payload slice.
#[must_use]
pub fn hash_payload(data: &[u8]) -> PayloadDigest {
    let hash = blake3::hash(data);
    PayloadDigest::from_bytes(*hash.as_bytes())
}

/// Incremental BLAKE3 hasher for computing a whole-file [`PlaintextDigest`] during streaming.
#[derive(Debug, Clone)]
pub struct IncrementalPlaintextHasher {
    inner: blake3::Hasher,
}

impl IncrementalPlaintextHasher {
    /// Creates a new incremental plaintext hasher.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: blake3::Hasher::new(),
        }
    }

    /// Feeds additional plaintext bytes into the hasher.
    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    /// Finalizes and returns the [`PlaintextDigest`].
    #[must_use]
    pub fn finalize(self) -> PlaintextDigest {
        let hash = self.inner.finalize();
        PlaintextDigest::from_bytes(*hash.as_bytes())
    }
}

impl Default for IncrementalPlaintextHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// Incrementally hashes an entire [`Read`] stream using a bounded buffer.
pub fn hash_plaintext_reader<R: Read>(
    mut reader: R,
    buf_size: usize,
) -> Result<(PlaintextDigest, ByteCount), CoreError> {
    let cap = buf_size.max(1);
    let mut buf = vec![0u8; cap];
    let mut hasher = IncrementalPlaintextHasher::new();
    let mut total = ByteCount::ZERO;

    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buf[..n]);
                total = total.checked_add(ByteCount::new(n as u64))?;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(CoreError::Io(err)),
        }
    }

    Ok((hasher.finalize(), total))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::io::Cursor;

    use proptest::prelude::*;

    use super::*;
    use crate::chunking::{ChunkSize, stream_chunks};

    #[test]
    fn official_blake3_empty_vector() {
        // Official BLAKE3 empty-input digest:
        // af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262
        let empty = hash_plaintext_chunk(b"");
        assert_eq!(
            empty.to_string(),
            "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262"
        );
        assert_eq!(hash_payload(b"").to_string(), empty.to_string());
    }

    #[test]
    fn incremental_matches_one_shot_and_detects_single_byte_change() {
        let data = b"meshdrive-integrity-test-payload";
        let one_shot = hash_plaintext_chunk(data);

        let mut inc = IncrementalPlaintextHasher::new();
        inc.update(&data[..10]);
        inc.update(&data[10..]);
        assert_eq!(inc.finalize(), one_shot);

        let mut modified = data.to_vec();
        modified[0] ^= 0x01;
        assert_ne!(hash_plaintext_chunk(&modified), one_shot);
    }

    #[test]
    fn reader_hash_matches_one_shot() {
        let data = vec![0x42_u8; 5000];
        let (digest, len) = hash_plaintext_reader(Cursor::new(&data), 512).unwrap();
        assert_eq!(digest, hash_plaintext_chunk(&data));
        assert_eq!(len, ByteCount::new(5000));
    }

    proptest! {
        #[test]
        fn prop_whole_file_digest_is_independent_of_chunk_size(
            data in proptest::collection::vec(any::<u8>(), 0..512),
            cs1 in 1usize..=64,
            cs2 in 1usize..=64,
        ) {
            let mut h1 = IncrementalPlaintextHasher::new();
            stream_chunks(Cursor::new(&data), ChunkSize::for_testing(cs1).unwrap(), |c| {
                h1.update(c.data);
                Ok::<_, CoreError>(())
            }).unwrap();

            let mut h2 = IncrementalPlaintextHasher::new();
            stream_chunks(Cursor::new(&data), ChunkSize::for_testing(cs2).unwrap(), |c| {
                h2.update(c.data);
                Ok::<_, CoreError>(())
            }).unwrap();

            prop_assert_eq!(h1.finalize(), h2.finalize());
        }
    }
}
