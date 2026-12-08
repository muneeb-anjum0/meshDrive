//! End-to-end local ingest, deduplication, corruption, and property-based tests.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs::{self, OpenOptions};
use std::io::{Cursor, Seek, SeekFrom, Write};

use meshdrive_core::{ByteCount, ChunkSize, FileId, hash_plaintext_chunk};
use meshdrive_storage::{LocalDevEngine, LocalPayloadStore, StorageError};
use proptest::prelude::*;
use tempfile::TempDir;

#[test]
fn roundtrip_empty_binary_repeated_and_deduplicated_files() {
    let dir = TempDir::new().unwrap();
    let cs = ChunkSize::for_testing(16).unwrap();
    let store =
        LocalPayloadStore::open_development(dir.path(), ByteCount::new(1024 * 1024)).unwrap();
    let mut engine = LocalDevEngine::new(store, cs);

    // 1. Empty file
    let empty_res = engine.ingest(FileId::new(), Cursor::new(b"")).unwrap();
    assert_eq!(empty_res.logical_bytes, ByteCount::ZERO);
    assert_eq!(empty_res.logical_chunks, 0);
    let mut out = Vec::new();
    engine
        .reconstruct_to_writer(&empty_res.manifest, &mut out)
        .unwrap();
    assert!(out.is_empty());

    // 2. Repeated chunks within one file + binary zero bytes
    let mut repeated_input = vec![0x00_u8; 16];
    repeated_input.extend_from_slice(&[0xff_u8; 16]);
    repeated_input.extend_from_slice(&[0x00_u8; 16]);
    repeated_input.extend_from_slice(b"tail");
    let res1 = engine
        .ingest(FileId::new(), Cursor::new(&repeated_input))
        .unwrap();
    assert_eq!(res1.logical_chunks, 4);
    assert_eq!(res1.new_physical_payloads, 3);
    assert_eq!(res1.reused_chunk_references, 1);
    assert_eq!(res1.file_digest, hash_plaintext_chunk(&repeated_input));

    let mut out1 = Vec::new();
    engine
        .reconstruct_to_writer(&res1.manifest, &mut out1)
        .unwrap();
    assert_eq!(out1, repeated_input);

    // 3. Second identical file reuses all 4 chunks
    let res2 = engine
        .ingest(FileId::new(), Cursor::new(&repeated_input))
        .unwrap();
    assert_eq!(res2.new_physical_payloads, 0);
    assert_eq!(res2.reused_chunk_references, 4);
}

#[test]
fn detects_bitflip_corruption_and_missing_payloads_and_protects_output() {
    let dir = TempDir::new().unwrap();
    let cs = ChunkSize::for_testing(32).unwrap();
    let store =
        LocalPayloadStore::open_development(dir.path(), ByteCount::new(1024 * 1024)).unwrap();
    let mut engine = LocalDevEngine::new(store, cs);

    let data = b"0123456789abcdef0123456789abcdef_second_chunk";
    let res = engine.ingest(FileId::new(), Cursor::new(data)).unwrap();

    // Atomic output publication to a new path succeeds, and refuses overwrite
    let out_file = dir.path().join("reconstructed.bin");
    engine
        .reconstruct_to_path(&res.manifest, &out_file)
        .unwrap();
    assert_eq!(fs::read(&out_file).unwrap(), data);
    assert!(matches!(
        engine.reconstruct_to_path(&res.manifest, &out_file),
        Err(StorageError::DestinationExists(_))
    ));

    // Corrupt 1 byte in the second chunk on disk
    let second_gen = res.manifest.entries()[1].generation_id();
    let chunk_path = engine.store().layout().payload_path(second_gen);
    {
        let mut f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&chunk_path)
            .unwrap();
        f.seek(SeekFrom::End(-1)).unwrap();
        f.write_all(&[0xaa]).unwrap();
    }

    let failed_dest = dir.path().join("should_not_exist.bin");
    let err = engine
        .reconstruct_to_path(&res.manifest, &failed_dest)
        .unwrap_err();
    assert!(matches!(err, StorageError::DigestMismatch { .. }));
    assert!(!failed_dest.exists());

    // Delete the chunk file -> MissingPayload
    fs::remove_file(&chunk_path).unwrap();
    let missing_err = engine.verify_manifest_on_disk(&res.manifest).unwrap_err();
    assert!(matches!(missing_err, StorageError::MissingPayload(id) if id == second_gen));
}

proptest! {
    #[test]
    fn prop_ingest_and_reconstruct_preserve_arbitrary_bytes(
        data in proptest::collection::vec(any::<u8>(), 0..512),
        chunk_sz in 1usize..=64,
    ) {
        let dir = TempDir::new().unwrap();
        let cs = ChunkSize::for_testing(chunk_sz).unwrap();
        let store = LocalPayloadStore::open_development(dir.path(), ByteCount::new(1024 * 1024)).unwrap();
        let mut engine = LocalDevEngine::new(store, cs);

        let res = engine.ingest(FileId::new(), Cursor::new(&data)).unwrap();
        let mut out = Vec::new();
        engine.reconstruct_to_writer(&res.manifest, &mut out).unwrap();
        prop_assert_eq!(&out, &data);
    }
}
