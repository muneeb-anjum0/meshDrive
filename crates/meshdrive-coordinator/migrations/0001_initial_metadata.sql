-- Phase 3 Initial Coordinator Metadata Schema
-- Covers only implemented Phase 3 tables: cluster_settings, files, uploads,
-- chunks, chunk_generations, file_chunks, and upload_chunks.

CREATE TABLE IF NOT EXISTS cluster_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    cluster_id TEXT NOT NULL,
    chunk_size_bytes INTEGER NOT NULL CHECK (chunk_size_bytes > 0),
    payload_format TEXT NOT NULL CHECK (payload_format IN ('development_plaintext_v1')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS files (
    file_id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    file_plaintext_digest TEXT NOT NULL,
    chunk_size_bytes INTEGER NOT NULL CHECK (chunk_size_bytes > 0),
    effective_replication_factor INTEGER NOT NULL DEFAULT 1 CHECK (effective_replication_factor = 1),
    state TEXT NOT NULL CHECK (state IN ('COMMITTED', 'DELETED')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    deleted_at TEXT
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_files_active_name
    ON files(name)
    WHERE state = 'COMMITTED';

CREATE TABLE IF NOT EXISTS uploads (
    upload_id TEXT PRIMARY KEY,
    idempotency_key TEXT,
    request_fingerprint TEXT,
    target_file_name TEXT NOT NULL,
    expected_size_bytes INTEGER CHECK (expected_size_bytes IS NULL OR expected_size_bytes >= 0),
    bytes_received INTEGER NOT NULL DEFAULT 0 CHECK (bytes_received >= 0),
    state TEXT NOT NULL CHECK (
        state IN ('PENDING', 'RECEIVING', 'COMMITTING', 'COMMITTED', 'FAILED', 'ABORTED')
    ),
    committed_file_id TEXT REFERENCES files(file_id),
    error_code TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_uploads_idempotency
    ON uploads(idempotency_key)
    WHERE idempotency_key IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_uploads_state
    ON uploads(state, updated_at);

CREATE TABLE IF NOT EXISTS chunks (
    chunk_id TEXT PRIMARY KEY,
    plaintext_digest TEXT NOT NULL UNIQUE,
    plaintext_length INTEGER NOT NULL CHECK (plaintext_length > 0),
    active_generation_id TEXT,
    claim_upload_id TEXT REFERENCES uploads(upload_id),
    claim_attempt_id TEXT,
    expected_generation_id TEXT,
    claim_expires_at TEXT,
    state TEXT NOT NULL CHECK (state IN ('CREATING', 'ACTIVE', 'RETIRED')),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS chunk_generations (
    generation_id TEXT PRIMARY KEY,
    chunk_id TEXT NOT NULL REFERENCES chunks(chunk_id),
    payload_format TEXT NOT NULL CHECK (payload_format IN ('development_plaintext_v1')),
    payload_digest TEXT,
    payload_length INTEGER CHECK (payload_length IS NULL OR payload_length > 0),
    state TEXT NOT NULL CHECK (state IN ('CREATING', 'ACTIVE', 'RETIRED')),
    created_at TEXT NOT NULL,
    UNIQUE (chunk_id, generation_id),
    CHECK (state != 'ACTIVE' OR (payload_digest IS NOT NULL AND payload_length IS NOT NULL))
);

CREATE INDEX IF NOT EXISTS idx_gen_chunk_state
    ON chunk_generations(chunk_id, state);

CREATE TABLE IF NOT EXISTS file_chunks (
    file_id TEXT NOT NULL REFERENCES files(file_id),
    chunk_index INTEGER NOT NULL CHECK (chunk_index >= 0),
    chunk_id TEXT NOT NULL,
    generation_id TEXT NOT NULL,
    plaintext_offset INTEGER NOT NULL CHECK (plaintext_offset >= 0),
    plaintext_length INTEGER NOT NULL CHECK (plaintext_length > 0),
    PRIMARY KEY (file_id, chunk_index),
    FOREIGN KEY (chunk_id, generation_id) REFERENCES chunk_generations(chunk_id, generation_id)
);

CREATE INDEX IF NOT EXISTS idx_file_chunks_gen
    ON file_chunks(generation_id);

CREATE TABLE IF NOT EXISTS upload_chunks (
    upload_id TEXT NOT NULL REFERENCES uploads(upload_id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL CHECK (chunk_index >= 0),
    chunk_id TEXT NOT NULL,
    generation_id TEXT NOT NULL,
    plaintext_offset INTEGER NOT NULL CHECK (plaintext_offset >= 0),
    plaintext_length INTEGER NOT NULL CHECK (plaintext_length > 0),
    PRIMARY KEY (upload_id, chunk_index),
    FOREIGN KEY (chunk_id, generation_id) REFERENCES chunk_generations(chunk_id, generation_id)
);
