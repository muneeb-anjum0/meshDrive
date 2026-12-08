//! Concurrent publication and fault-injection integration tests.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Cursor;
use std::sync::{Arc, Barrier};
use std::thread;

use meshdrive_core::{ByteCount, ChunkGenerationId, hash_payload};
use meshdrive_storage::{FaultPoint, LocalPayloadStore, PutOutcome, StorageError};
use tempfile::TempDir;

#[test]
fn concurrent_identical_writes_yield_single_creator_and_valid_payload() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(
        LocalPayloadStore::open_development(dir.path(), ByteCount::new(1024 * 1024)).unwrap(),
    );
    let gen_id = ChunkGenerationId::new();
    let payload = vec![0x7c_u8; 32 * 1024];
    let len = ByteCount::new(payload.len() as u64);
    let digest = hash_payload(&payload);

    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));
    let handles: Vec<_> = (0..threads)
        .map(|_| {
            let s = Arc::clone(&store);
            let b = Arc::clone(&barrier);
            let data = payload.clone();
            thread::spawn(move || {
                b.wait();
                s.put_immutable(gen_id, len, digest, Cursor::new(data))
            })
        })
        .collect();

    let mut created = 0usize;
    let mut already_present = 0usize;
    for h in handles {
        match h.join().unwrap().unwrap() {
            PutOutcome::Created => created += 1,
            PutOutcome::AlreadyPresent => already_present += 1,
        }
    }

    assert_eq!(created, 1);
    assert_eq!(already_present, threads - 1);
    assert_eq!(store.get_verified(gen_id, len, digest).unwrap(), payload);
}

#[test]
fn concurrent_conflicting_writes_preserve_winner_without_corruption() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(
        LocalPayloadStore::open_development(dir.path(), ByteCount::new(1024 * 1024)).unwrap(),
    );
    let gen_id = ChunkGenerationId::new();

    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));
    let payloads: Vec<Vec<u8>> = (0..threads)
        .map(|i| vec![u8::try_from(i + 1).unwrap(); 8192])
        .collect();

    let handles: Vec<_> = payloads
        .iter()
        .cloned()
        .map(|data| {
            let s = Arc::clone(&store);
            let b = Arc::clone(&barrier);
            let len = ByteCount::new(data.len() as u64);
            let digest = hash_payload(&data);
            thread::spawn(move || {
                b.wait();
                s.put_immutable(gen_id, len, digest, Cursor::new(data))
            })
        })
        .collect();

    let mut created = 0usize;
    let mut conflicts = 0usize;
    for h in handles {
        match h.join().unwrap() {
            Ok(PutOutcome::Created) => created += 1,
            Ok(PutOutcome::AlreadyPresent) => panic!("distinct payloads cannot be AlreadyPresent"),
            Err(StorageError::ConflictingPayload(id)) if id == gen_id => conflicts += 1,
            Err(other) => panic!("unexpected error: {other}"),
        }
    }

    assert_eq!(created, 1);
    assert_eq!(conflicts, threads - 1);

    let meta = store.inspect(gen_id).unwrap();
    let stored = store
        .get_verified(gen_id, meta.length, meta.digest)
        .unwrap();
    assert!(payloads.contains(&stored));
}

#[test]
fn concurrent_writes_to_different_generations_have_no_collisions() {
    let dir = TempDir::new().unwrap();
    let store = Arc::new(
        LocalPayloadStore::open_development(dir.path(), ByteCount::new(1024 * 1024)).unwrap(),
    );

    let threads = 8;
    let barrier = Arc::new(Barrier::new(threads));
    let items: Vec<(ChunkGenerationId, Vec<u8>)> = (0..threads)
        .map(|i| {
            (
                ChunkGenerationId::new(),
                vec![u8::try_from(i + 10).unwrap(); 4096],
            )
        })
        .collect();

    let handles: Vec<_> = items
        .iter()
        .cloned()
        .map(|(gen_id, data)| {
            let s = Arc::clone(&store);
            let b = Arc::clone(&barrier);
            let len = ByteCount::new(data.len() as u64);
            let digest = hash_payload(&data);
            thread::spawn(move || {
                b.wait();
                let outcome = s
                    .put_immutable(gen_id, len, digest, Cursor::new(&data))
                    .unwrap();
                assert_eq!(outcome, PutOutcome::Created);
                assert_eq!(s.get_verified(gen_id, len, digest).unwrap(), data);
            })
        })
        .collect();

    for h in handles {
        h.join().unwrap();
    }
}

#[test]
fn fault_injection_across_publication_boundaries() {
    let dir = TempDir::new().unwrap();
    let store = LocalPayloadStore::open_development(dir.path(), ByteCount::new(64 * 1024)).unwrap();

    let pre_pub_points = [
        FaultPoint::BeforeTempCreate,
        FaultPoint::AfterTempCreate,
        FaultPoint::DuringStreaming,
        FaultPoint::AfterTempSync,
        FaultPoint::BeforeHardLink,
    ];

    for fp in pre_pub_points {
        let gen_id = ChunkGenerationId::new();
        let data = b"fault-injection-payload";
        let len = ByteCount::new(data.len() as u64);
        let digest = hash_payload(data);

        let err = store
            .put_immutable_with_fault_hook(gen_id, len, digest, Cursor::new(data), &|p| {
                if p == fp {
                    Err(StorageError::FaultInjected("pre-pub"))
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
        assert!(matches!(err, StorageError::FaultInjected(_)));
        assert!(!store.exists(gen_id).unwrap());
    }

    // Post-publication faults leave the published payload intact and safe to retry idempotently
    for fp in [
        FaultPoint::AfterHardLink,
        FaultPoint::BeforeDirSync,
        FaultPoint::AfterDirSync,
    ] {
        let gen_id = ChunkGenerationId::new();
        let data = b"post-pub-payload";
        let len = ByteCount::new(data.len() as u64);
        let digest = hash_payload(data);

        let err = store
            .put_immutable_with_fault_hook(gen_id, len, digest, Cursor::new(data), &|p| {
                if p == fp {
                    Err(StorageError::FaultInjected("post-pub"))
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
        assert!(matches!(err, StorageError::FaultInjected(_)));
        assert!(store.exists(gen_id).unwrap());

        let retry = store
            .put_immutable(gen_id, len, digest, Cursor::new(data))
            .unwrap();
        assert_eq!(retry, PutOutcome::AlreadyPresent);
    }
}
