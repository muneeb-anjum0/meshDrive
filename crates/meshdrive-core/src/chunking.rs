//! Validated fixed-size chunking configuration and streaming chunk reader.

use std::io::{self, Read};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::capacity::ByteCount;
use crate::config::{DEFAULT_CHUNK_SIZE_BYTES, MAX_CHUNK_SIZE_BYTES, MIN_CHUNK_SIZE_BYTES};
use crate::error::CoreError;

/// Validated fixed chunk size.
///
/// Production configuration enforces `64 KiB ..= 64 MiB` (default `4 MiB = 4,194,304` bytes),
/// compatible with the v1 encrypted envelope (`u32` plaintext length).
/// Deterministic tests may construct smaller sizes explicitly via [`ChunkSize::for_testing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChunkSize(usize);

impl ChunkSize {
    /// Default production chunk size (4 MiB).
    pub const DEFAULT: Self = Self(DEFAULT_CHUNK_SIZE_BYTES as usize);

    /// Validates and constructs a production [`ChunkSize`] (`64 KiB ..= 64 MiB`).
    pub fn new(bytes: u64) -> Result<Self, CoreError> {
        if !(MIN_CHUNK_SIZE_BYTES..=MAX_CHUNK_SIZE_BYTES).contains(&bytes) {
            return Err(CoreError::InvalidChunkSize {
                reason: format!(
                    "chunk size ({bytes}) must be between {MIN_CHUNK_SIZE_BYTES} and {MAX_CHUNK_SIZE_BYTES} bytes"
                ),
            });
        }
        usize::try_from(bytes)
            .map(Self)
            .map_err(|_| CoreError::InvalidChunkSize {
                reason: "chunk size exceeds platform usize".to_owned(),
            })
    }

    /// Constructs a smaller chunk size (`1..=MAX_CHUNK_SIZE_BYTES`) for deterministic tests.
    pub fn for_testing(bytes: usize) -> Result<Self, CoreError> {
        let bytes_u64 = u64::try_from(bytes).map_err(|_| CoreError::InvalidChunkSize {
            reason: "chunk size exceeds u64".to_owned(),
        })?;
        if bytes == 0 || bytes_u64 > MAX_CHUNK_SIZE_BYTES {
            return Err(CoreError::InvalidChunkSize {
                reason: format!(
                    "test chunk size ({bytes}) must be between 1 and {MAX_CHUNK_SIZE_BYTES} bytes"
                ),
            });
        }
        Ok(Self(bytes))
    }

    /// Returns the chunk size as `usize`.
    #[must_use]
    pub const fn as_usize(self) -> usize {
        self.0
    }

    /// Returns the chunk size as [`ByteCount`].
    #[must_use]
    pub const fn as_byte_count(self) -> ByteCount {
        ByteCount::new(self.0 as u64)
    }
}

impl Default for ChunkSize {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Serialize for ChunkSize {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u64(self.0 as u64)
    }
}

impl<'de> Deserialize<'de> for ChunkSize {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let bytes = u64::deserialize(deserializer)?;
        Self::new(bytes).map_err(de::Error::custom)
    }
}

/// A single emitted chunk slice with its logical index and byte offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkSlice<'a> {
    /// Zero-based chunk index within the stream.
    pub index: u64,
    /// Byte offset from the start of the stream.
    pub offset: ByteCount,
    /// Chunk payload bytes (`1..=chunk_size`).
    pub data: &'a [u8],
}

/// Streams `reader` into fixed-size chunks using a single bounded buffer of `chunk_size` bytes.
///
/// - Handles short reads and retries [`io::ErrorKind::Interrupted`].
/// - Never emits zero-length chunks (empty input produces 0 callbacks).
/// - Exact multiples of `chunk_size` do not emit a trailing empty chunk.
pub fn stream_chunks<R, E, F>(
    mut reader: R,
    chunk_size: ChunkSize,
    mut on_chunk: F,
) -> Result<ByteCount, E>
where
    R: Read,
    E: From<CoreError>,
    F: FnMut(ChunkSlice<'_>) -> Result<(), E>,
{
    let cap = chunk_size.as_usize();
    let mut buf = vec![0u8; cap];
    let mut index: u64 = 0;
    let mut offset = ByteCount::ZERO;

    loop {
        let mut filled = 0usize;
        while filled < cap {
            match reader.read(&mut buf[filled..cap]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(CoreError::Io(err).into()),
            }
        }

        if filled == 0 {
            break;
        }

        let slice = ChunkSlice {
            index,
            offset,
            data: &buf[..filled],
        };
        on_chunk(slice)?;

        offset = offset.checked_add(ByteCount::new(filled as u64))?;
        index = index.checked_add(1).ok_or(CoreError::ArithmeticOverflow)?;

        if filled < cap {
            break;
        }
    }

    Ok(offset)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::io::{self, Cursor, Read};

    use proptest::prelude::*;

    use super::*;

    struct ShortAndInterruptedReader<'a> {
        data: &'a [u8],
        pos: usize,
        step: usize,
        interrupt_every: usize,
        calls: usize,
        fail_at: Option<usize>,
    }

    impl<'a> Read for ShortAndInterruptedReader<'a> {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            if self.fail_at == Some(self.calls) {
                return Err(io::Error::other("injected read failure"));
            }
            if self.interrupt_every > 0 && self.calls.is_multiple_of(self.interrupt_every) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "interrupted"));
            }
            if self.pos >= self.data.len() {
                return Ok(0);
            }
            let take = out.len().min(self.step).min(self.data.len() - self.pos);
            out[..take].copy_from_slice(&self.data[self.pos..self.pos + take]);
            self.pos += take;
            Ok(take)
        }
    }

    fn collect(data: &[u8], chunk_size: ChunkSize) -> (Vec<(u64, u64, Vec<u8>)>, ByteCount) {
        let mut out = Vec::new();
        let total = stream_chunks(Cursor::new(data), chunk_size, |c| {
            out.push((c.index, c.offset.as_u64(), c.data.to_vec()));
            Ok::<_, CoreError>(())
        })
        .unwrap();
        (out, total)
    }

    #[test]
    fn chunk_size_bounds_enforced() {
        assert!(ChunkSize::new(0).is_err());
        assert!(ChunkSize::new(1024).is_err());
        assert!(ChunkSize::new(MAX_CHUNK_SIZE_BYTES + 1).is_err());
        assert_eq!(
            ChunkSize::new(DEFAULT_CHUNK_SIZE_BYTES).unwrap(),
            ChunkSize::DEFAULT
        );
        assert!(ChunkSize::for_testing(0).is_err());
        assert_eq!(ChunkSize::for_testing(4).unwrap().as_usize(), 4);
    }

    #[test]
    fn handles_empty_exact_and_partial_boundaries() {
        let cs = ChunkSize::for_testing(4).unwrap();

        let (empty, total) = collect(b"", cs);
        assert!(empty.is_empty());
        assert_eq!(total, ByteCount::ZERO);

        let (one, total) = collect(b"a", cs);
        assert_eq!(one, vec![(0, 0, b"a".to_vec())]);
        assert_eq!(total, ByteCount::new(1));

        let (exact_one, total) = collect(b"abcd", cs);
        assert_eq!(exact_one, vec![(0, 0, b"abcd".to_vec())]);
        assert_eq!(total, ByteCount::new(4));

        let (plus_one, total) = collect(b"abcde", cs);
        assert_eq!(
            plus_one,
            vec![(0, 0, b"abcd".to_vec()), (1, 4, b"e".to_vec())]
        );
        assert_eq!(total, ByteCount::new(5));

        let (exact_two, total) = collect(b"abcdefgh", cs);
        assert_eq!(
            exact_two,
            vec![(0, 0, b"abcd".to_vec()), (1, 4, b"efgh".to_vec())]
        );
        assert_eq!(total, ByteCount::new(8));

        let (zeros, total) = collect(&[0u8; 6], cs);
        assert_eq!(zeros.len(), 2);
        assert_eq!(total, ByteCount::new(6));
    }

    #[test]
    fn handles_short_reads_interrupted_and_errors() {
        let cs = ChunkSize::for_testing(4).unwrap();
        let data = b"hello world";
        let reader = ShortAndInterruptedReader {
            data,
            pos: 0,
            step: 2,
            interrupt_every: 2,
            calls: 0,
            fail_at: None,
        };
        let mut reconstructed = Vec::new();
        let total = stream_chunks(reader, cs, |c| {
            reconstructed.extend_from_slice(c.data);
            Ok::<_, CoreError>(())
        })
        .unwrap();
        assert_eq!(reconstructed, data);
        assert_eq!(total, ByteCount::new(data.len() as u64));

        let failing_reader = ShortAndInterruptedReader {
            data,
            pos: 0,
            step: 2,
            interrupt_every: 0,
            calls: 0,
            fail_at: Some(2),
        };
        let err = stream_chunks(failing_reader, cs, |_| Ok::<_, CoreError>(())).unwrap_err();
        assert!(matches!(err, CoreError::Io(_)));
    }

    #[test]
    fn streams_large_generated_input_without_full_allocation() {
        // 10 MiB streamed through a 64 KiB reader without holding 10 MiB in a Vec
        let total_len: u64 = 10 * 1024 * 1024;
        let reader = io::repeat(0x5a).take(total_len);
        let cs = ChunkSize::new(64 * 1024).unwrap();
        let mut count = 0u64;
        let streamed = stream_chunks(reader, cs, |c| {
            assert_eq!(c.data.len(), cs.as_usize());
            count += 1;
            Ok::<_, CoreError>(())
        })
        .unwrap();
        assert_eq!(streamed, ByteCount::new(total_len));
        assert_eq!(count, total_len / 65_536);
    }

    proptest! {
        #[test]
        fn prop_chunking_preserves_content_and_boundaries(
            data in proptest::collection::vec(any::<u8>(), 0..512),
            chunk_sz in 1usize..=64
        ) {
            let cs = ChunkSize::for_testing(chunk_sz).unwrap();
            let mut reassembled = Vec::new();
            let mut sizes = Vec::new();
            let total = stream_chunks(Cursor::new(&data), cs, |c| {
                reassembled.extend_from_slice(c.data);
                sizes.push(c.data.len());
                Ok::<_, CoreError>(())
            }).unwrap();

            prop_assert_eq!(&reassembled, &data);
            prop_assert_eq!(total.as_u64(), data.len() as u64);
            if let Some((last, rest)) = sizes.split_last() {
                for &s in rest {
                    prop_assert_eq!(s, chunk_sz);
                }
                prop_assert!(*last >= 1 && *last <= chunk_sz);
            } else {
                prop_assert!(data.is_empty());
            }
        }
    }
}
