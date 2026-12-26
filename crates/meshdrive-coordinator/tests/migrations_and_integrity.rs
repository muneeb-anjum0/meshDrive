//! Database migration, PRAGMA, and relational constraint tests.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use meshdrive_coordinator::metadata::MetadataRepository;
use meshdrive_core::{ChunkGenerationId, ChunkId, ChunkSize, FileId};
use sqlx::Row;
use tempfile::TempDir;

#[tokio::test]
async fn migrations_pragmas_and_reopen_work() {
    let dir = TempDir::new().unwrap();
    let cs = ChunkSize::for_testing(1024).unwrap();

    {
        let repo = MetadataRepository::open(dir.path(), 4, 5000).await.unwrap();
        repo.ensure_cluster_settings(cs).await.unwrap();

        let mode: String = sqlx::query_scalar("PRAGMA journal_mode;")
            .fetch_one(repo.pool())
            .await
            .unwrap();
        assert_eq!(mode.to_lowercase(), "wal");

        let sync_mode: i64 = sqlx::query_scalar("PRAGMA synchronous;")
            .fetch_one(repo.pool())
            .await
            .unwrap();
        // SQLite FULL = 2
        assert_eq!(sync_mode, 2);

        let fk: i64 = sqlx::query_scalar("PRAGMA foreign_keys;")
            .fetch_one(repo.pool())
            .await
            .unwrap();
        assert_eq!(fk, 1);
        repo.close().await;
    }

    // Reopen existing database cleanly
    let reopened = MetadataRepository::open(dir.path(), 4, 5000).await.unwrap();
    reopened.ensure_cluster_settings(cs).await.unwrap();
    let row = sqlx::query("SELECT chunk_size_bytes FROM cluster_settings WHERE id = 1")
        .fetch_one(reopened.pool())
        .await
        .unwrap();
    let persisted: i64 = row.try_get("chunk_size_bytes").unwrap();
    assert_eq!(persisted, 1024);
}

#[tokio::test]
async fn relational_and_check_constraints_enforce_invariants() {
    let dir = TempDir::new().unwrap();
    let repo = MetadataRepository::open(dir.path(), 4, 5000).await.unwrap();
    repo.ensure_cluster_settings(meshdrive_core::ChunkSize::new(65536).unwrap())
        .await
        .unwrap();
    let now = "2026-12-09T00:00:00Z";

    let c1 = ChunkId::new();
    let c2 = ChunkId::new();
    let g1 = ChunkGenerationId::new();
    let f1 = FileId::new();

    // Insert two chunks
    for (cid, dig) in [(c1, "aa".repeat(32)), (c2, "bb".repeat(32))] {
        sqlx::query(
            "INSERT INTO chunks (chunk_id, plaintext_digest, plaintext_length, state, created_at, updated_at)
             VALUES (?, ?, 10, 'ACTIVE', ?, ?)",
        )
        .bind(cid.to_string())
        .bind(dig)
        .bind(now)
        .bind(now)
        .execute(repo.pool())
        .await
        .unwrap();
    }

    // ACTIVE generation without payload_digest must fail CHECK constraint
    assert!(
        sqlx::query(
            "INSERT INTO chunk_generations (generation_id, chunk_id, legacy_format, state, created_at)
             VALUES (?, ?, 'development_plaintext_v1', 'ACTIVE', ?)",
        )
        .bind(g1.to_string())
        .bind(c1.to_string())
        .bind(now)
        .execute(repo.pool())
        .await
        .is_err()
    );

    // Valid generation belonging to c1
    sqlx::query(
        "INSERT INTO chunk_generations (generation_id, chunk_id, legacy_format, payload_digest, payload_length, state, created_at)
         VALUES (?, ?, 'development_plaintext_v1', ?, 26, 'ACTIVE', ?)",
    )
    .bind(g1.to_string())
    .bind(c1.to_string())
    .bind("cc".repeat(32))
    .bind(now)
    .execute(repo.pool())
    .await
    .unwrap();

    // Valid file
    sqlx::query(
        "INSERT INTO files (file_id, name, size_bytes, file_plaintext_digest, chunk_size_bytes, state, created_at, updated_at)
         VALUES (?, 'test.bin', 10, ?, 1024, 'COMMITTED', ?, ?)",
    )
    .bind(f1.to_string())
    .bind("dd".repeat(32))
    .bind(now)
    .bind(now)
    .execute(repo.pool())
    .await
    .unwrap();

    // Composite FK must reject pairing c2 with g1 (which belongs to c1)
    assert!(
        sqlx::query(
            "INSERT INTO file_chunks (file_id, chunk_index, chunk_id, generation_id, plaintext_offset, plaintext_length)
             VALUES (?, 0, ?, ?, 0, 10)",
        )
        .bind(f1.to_string())
        .bind(c2.to_string())
        .bind(g1.to_string())
        .execute(repo.pool())
        .await
        .is_err()
    );
}
