-- Phase 4 has exactly one physical destination per remote generation.
CREATE UNIQUE INDEX uq_phase4_owner ON chunk_replicas(generation_id);

-- Run inside the file commit transaction, including for deduplicated chunks.
CREATE TRIGGER remote_manifest_requires_receipt
BEFORE INSERT ON file_chunks
WHEN (SELECT storage_mode FROM cluster_settings WHERE id = 1) = 'remote_cluster'
AND NOT EXISTS (
    SELECT 1 FROM chunk_generations g
    JOIN chunks c ON c.chunk_id = g.chunk_id
    JOIN chunk_replicas r ON r.generation_id = g.generation_id
    WHERE g.generation_id = NEW.generation_id AND g.chunk_id = NEW.chunk_id
      AND g.state = 'ACTIVE' AND c.state = 'ACTIVE'
      AND c.active_generation_id = g.generation_id
      AND c.plaintext_length = NEW.plaintext_length
      AND r.placement_state = 'CONFIRMED' AND r.last_verified_at IS NOT NULL
      AND r.expected_payload_length = g.payload_length
      AND r.expected_payload_digest = g.payload_digest
)
BEGIN
    SELECT RAISE(ABORT, 'missing or inconsistent remote placement');
END;
