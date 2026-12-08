//! Integration tests for `LocalPayloadStore`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;

use meshdrive_core::{ByteCount, ChunkGenerationId, hash_payload};
use meshdrive_storage::{LocalPayloadStore, PutOutcome, StorageError, StorageNamespace};
use tempfile::TempDir;

#[test]
fn write_read_verify_and_reopen_store() {
    let dir = TempDir::new().unwrap();
    let max_bytes = ByteCount::new(1024 * 1024);
    let payload = b"opaque-immutable-payload-bytes".to_vec();
    let len = ByteCount::new(payload.len() as u64);
    let digest = hash_payload(&payload);
    let gen_id = ChunkGenerationId::new();

    {
        let store = LocalPayloadStore::open_development(dir.path(), max_bytes).unwrap();
        assert!(!store.exists(gen_id).unwrap());

        let outcome = store
            .put_immutable(gen_id, len, digest, Cursor::new(&payload))
            .unwrap();
        assert_eq!(outcome, PutOutcome::Created);
        assert!(store.exists(gen_id).unwrap());

        let path = store.layout().payload_path(gen_id);
        assert!(path.to_string_lossy().contains("payloads"));
        assert!(path.to_string_lossy().ends_with(".devchunk"));
    }

    // Reopen store and verify persisted payload
    let reopened = LocalPayloadStore::open_development(dir.path(), max_bytes).unwrap();
    reopened.verify(gen_id, len, digest).unwrap();
    let read_back = reopened.get_verified(gen_id, len, digest).unwrap();
    assert_eq!(read_back, payload);
    let meta = reopened.inspect(gen_id).unwrap();
    assert_eq!(meta.length, len);
    assert_eq!(meta.digest, digest);
}

#[test]
fn idempotent_duplicate_and_conflict_protection() {
    let dir = TempDir::new().unwrap();
    let store = LocalPayloadStore::open_development(dir.path(), ByteCount::new(1024)).unwrap();
    let gen_id = ChunkGenerationId::new();

    let p1 = b"first-immutable-payload";
    let d1 = hash_payload(p1);
    let l1 = ByteCount::new(p1.len() as u64);

    assert_eq!(
        store
            .put_immutable(gen_id, l1, d1, Cursor::new(p1))
            .unwrap(),
        PutOutcome::Created
    );
    assert_eq!(
        store
            .put_immutable(gen_id, l1, d1, Cursor::new(p1))
            .unwrap(),
        PutOutcome::AlreadyPresent
    );

    // Conflicting payload under same ChunkGenerationId must fail and preserve p1
    let p2 = b"conflicting-payload-xyz";
    let d2 = hash_payload(p2);
    let l2 = ByteCount::new(p2.len() as u64);
    let err = store
        .put_immutable(gen_id, l2, d2, Cursor::new(p2))
        .unwrap_err();
    assert!(matches!(err, StorageError::ConflictingPayload(id) if id == gen_id));
    assert_eq!(store.get_verified(gen_id, l1, d1).unwrap(), p1);
}

#[test]
fn rejects_invalid_lengths_digests_and_symlink_roots() {
    let dir = TempDir::new().unwrap();
    let store = LocalPayloadStore::open_development(dir.path(), ByteCount::new(64)).unwrap();
    let gen_id = ChunkGenerationId::new();

    // Zero length rejected
    assert!(matches!(
        store.put_immutable(gen_id, ByteCount::ZERO, hash_payload(b""), Cursor::new(b"")),
        Err(StorageError::InvalidLength { .. })
    ));

    // Exceeds max payload bytes
    assert!(matches!(
        store.put_immutable(
            gen_id,
            ByteCount::new(65),
            hash_payload(b"a"),
            Cursor::new(b"a")
        ),
        Err(StorageError::PayloadTooLarge { .. })
    ));

    // Short stream rejected
    assert!(matches!(
        store.put_immutable(
            gen_id,
            ByteCount::new(10),
            hash_payload(b"abc"),
            Cursor::new(b"abc")
        ),
        Err(StorageError::InvalidLength { .. })
    ));

    // Oversized stream rejected
    assert!(matches!(
        store.put_immutable(
            gen_id,
            ByteCount::new(3),
            hash_payload(b"abc"),
            Cursor::new(b"abcdef")
        ),
        Err(StorageError::InvalidLength { .. })
    ));

    // Digest mismatch rejected
    assert!(matches!(
        store.put_immutable(
            gen_id,
            ByteCount::new(3),
            hash_payload(b"xyz"),
            Cursor::new(b"abc")
        ),
        Err(StorageError::DigestMismatch { .. })
    ));
    assert!(!store.exists(gen_id).unwrap());

    // Symlink storage root rejected
    let link_path = dir.path().join("symlink_root");
    std::os::unix::fs::symlink(dir.path(), &link_path).unwrap();
    assert!(matches!(
        LocalPayloadStore::open_with_namespace(
            &link_path,
            ByteCount::new(64),
            StorageNamespace::Development
        ),
        Err(StorageError::InvalidStorageRoot { .. })
    ));
}
