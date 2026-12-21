-- Phase 4: Persistent storage-node registry, health observations, physical placements,
-- and explicit local_development vs remote_cluster mode tracking.

ALTER TABLE cluster_settings
    ADD COLUMN storage_mode TEXT NOT NULL DEFAULT 'local_development'
    CHECK (storage_mode IN ('local_development', 'remote_cluster'));

CREATE TABLE storage_nodes (
    node_id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    endpoint_url TEXT NOT NULL UNIQUE,
    outbound_credential_ref TEXT NOT NULL,
    operational_intent TEXT NOT NULL CHECK (operational_intent IN ('ACTIVE', 'DRAINING', 'RETIRED')),
    protocol_version INTEGER NOT NULL,
    configured_quota_bytes INTEGER NOT NULL CHECK (configured_quota_bytes > 0),
    failure_domain TEXT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE node_health (
    node_id TEXT PRIMARY KEY REFERENCES storage_nodes(node_id) ON DELETE CASCADE,
    observed_health TEXT NOT NULL CHECK (observed_health IN ('REGISTERED', 'HEALTHY', 'UNREACHABLE', 'OFFLINE')),
    observed_at TEXT NOT NULL,
    last_seen_at TEXT NULL,
    consecutive_failures INTEGER NOT NULL DEFAULT 0 CHECK (consecutive_failures >= 0),
    managed_payload_bytes INTEGER NULL CHECK (managed_payload_bytes >= 0),
    allocatable_bytes INTEGER NULL CHECK (allocatable_bytes >= 0),
    last_error TEXT NULL
);

CREATE TABLE chunk_replicas (
    generation_id TEXT NOT NULL REFERENCES chunk_generations(generation_id) ON DELETE CASCADE,
    node_id TEXT NOT NULL REFERENCES storage_nodes(node_id) ON DELETE RESTRICT,
    placement_state TEXT NOT NULL CHECK (placement_state IN ('WRITING', 'CONFIRMED', 'UNCERTAIN', 'SUSPECT', 'MISSING', 'CORRUPTED')),
    expected_payload_length INTEGER NOT NULL CHECK (expected_payload_length >= 0),
    expected_payload_digest TEXT NOT NULL,
    last_verified_at TEXT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (generation_id, node_id)
);

CREATE INDEX idx_chunk_replicas_node_state ON chunk_replicas(node_id, placement_state);
CREATE INDEX idx_node_health_state ON node_health(observed_health, observed_at);
