-- Retain the original CHECK (=1) as a historical marker. SQLite cannot
-- change it in place and rebuilding files would break incoming foreign keys.
DROP TRIGGER remote_manifest_requires_receipt;
DROP INDEX uq_phase4_owner;
ALTER TABLE files RENAME COLUMN effective_replication_factor TO legacy_single_copy;
ALTER TABLE files ADD COLUMN effective_replication_factor INTEGER NOT NULL DEFAULT 1
 CHECK(effective_replication_factor BETWEEN 1 AND 5);
ALTER TABLE uploads ADD COLUMN requested_rf INTEGER NOT NULL DEFAULT 1 CHECK(requested_rf BETWEEN 1 AND 5);
ALTER TABLE node_health ADD COLUMN capacity_epoch INTEGER NOT NULL DEFAULT 0;
ALTER TABLE node_health ADD COLUMN capacity_frozen INTEGER NOT NULL DEFAULT 0;
ALTER TABLE chunk_replicas ADD COLUMN attempt_id TEXT;
ALTER TABLE chunk_replicas ADD COLUMN observation TEXT NOT NULL DEFAULT 'UNKNOWN';
ALTER TABLE chunk_replicas ADD COLUMN observed_at TEXT;
CREATE TABLE capacity_reservations(
 attempt_id TEXT PRIMARY KEY NOT NULL,
 upload_id TEXT NOT NULL REFERENCES uploads(upload_id),
 generation_id TEXT NOT NULL,
 node_id TEXT NOT NULL,
 bytes INTEGER NOT NULL CHECK(bytes>0),
 state TEXT NOT NULL CHECK(state IN ('RESERVED','WRITING','CONFIRMED','UNCERTAIN','RELEASED','SETTLED')),
 created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
 FOREIGN KEY(generation_id,node_id) REFERENCES chunk_replicas(generation_id,node_id)
);
CREATE INDEX reservations_owner ON capacity_reservations(upload_id,state);
CREATE INDEX reservations_node ON capacity_reservations(node_id,state);
CREATE TABLE upload_evidence(
 upload_id TEXT NOT NULL REFERENCES uploads(upload_id),
 generation_id TEXT NOT NULL, node_id TEXT NOT NULL,
 PRIMARY KEY(upload_id,generation_id,node_id),
 FOREIGN KEY(generation_id,node_id) REFERENCES chunk_replicas(generation_id,node_id)
);
CREATE VIEW durable_replicas AS
 SELECT r.* FROM chunk_replicas r JOIN chunk_generations g USING(generation_id)
 WHERE r.placement_state='CONFIRMED' AND r.last_verified_at IS NOT NULL
 AND r.expected_payload_digest=g.payload_digest AND r.expected_payload_length=g.payload_length
 AND (r.attempt_id IS NULL OR EXISTS(
   SELECT 1 FROM capacity_reservations a WHERE a.attempt_id=r.attempt_id
   AND a.generation_id=r.generation_id AND a.node_id=r.node_id
   AND a.bytes=r.expected_payload_length AND a.state IN ('CONFIRMED','SETTLED')));

-- Abort migration on inconsistent legacy remote data. Interrupted writes
-- without manifest references remain recoverable.
CREATE TABLE migration_guard(valid INTEGER CHECK(valid=1));
INSERT INTO migration_guard SELECT NOT EXISTS(
 SELECT 1 FROM file_chunks f JOIN cluster_settings s ON s.id=1
 LEFT JOIN chunk_generations g ON g.generation_id=f.generation_id AND g.chunk_id=f.chunk_id
 LEFT JOIN chunks c ON c.chunk_id=f.chunk_id
 LEFT JOIN durable_replicas r ON r.generation_id=f.generation_id
 WHERE s.storage_mode='remote_cluster' AND (g.generation_id IS NULL OR r.node_id IS NULL
 OR c.active_generation_id IS NOT g.generation_id OR g.state!='ACTIVE'
 OR c.state!='ACTIVE' OR c.plaintext_length!=f.plaintext_length)
);
INSERT INTO migration_guard SELECT NOT EXISTS(
 SELECT 1 FROM chunk_replicas r LEFT JOIN chunk_generations g USING(generation_id)
 LEFT JOIN durable_replicas d USING(generation_id,node_id)
 WHERE r.placement_state='CONFIRMED' AND d.node_id IS NULL
 AND (g.state IS NULL OR g.state='ACTIVE' OR g.payload_digest IS NOT NULL OR g.payload_length IS NOT NULL
 OR r.last_verified_at IS NULL OR r.expected_payload_length<=0)
);
INSERT INTO migration_guard SELECT NOT EXISTS(
 SELECT 1 FROM chunk_replicas r LEFT JOIN storage_nodes n USING(node_id)
 LEFT JOIN chunk_generations g USING(generation_id)
 WHERE n.node_id IS NULL OR g.generation_id IS NULL OR
 (g.state='ACTIVE' AND (g.payload_length!=r.expected_payload_length OR g.payload_digest!=r.expected_payload_digest))
);
DROP TABLE migration_guard;
-- Quarantine destinations with legacy unresolved writes lacking a debit ledger.
UPDATE node_health SET allocatable_bytes=0 WHERE node_id IN
 (SELECT node_id FROM chunk_replicas WHERE placement_state IN ('WRITING','UNCERTAIN'));

CREATE TRIGGER remote_manifest_requires_receipt BEFORE INSERT ON file_chunks
WHEN (SELECT storage_mode FROM cluster_settings WHERE id=1)='remote_cluster'
BEGIN
 SELECT CASE WHEN (
  SELECT COUNT(DISTINCT r.node_id) FROM durable_replicas r
  JOIN chunk_generations g USING(generation_id)
  JOIN chunks c ON c.chunk_id=g.chunk_id
  WHERE r.generation_id=NEW.generation_id AND g.chunk_id=NEW.chunk_id
    AND g.state='ACTIVE' AND c.state='ACTIVE' AND c.active_generation_id=g.generation_id
    AND c.plaintext_length=NEW.plaintext_length AND r.observation='VALID'
 ) < (SELECT effective_replication_factor FROM files WHERE file_id=NEW.file_id)
 THEN RAISE(ABORT,'missing or inconsistent remote placement') END;
END;
CREATE TRIGGER protect_requirement BEFORE UPDATE OF effective_replication_factor ON files
WHEN NEW.effective_replication_factor<>OLD.effective_replication_factor
BEGIN SELECT RAISE(ABORT,'file replication requirement is immutable'); END;

-- Durable debit is made once on reservation. Cancellation releases only
-- destinations that never crossed the pre-dispatch fence.
CREATE TRIGGER finish_reservations AFTER UPDATE OF state ON uploads
WHEN NEW.state IN ('ABORTED','FAILED','COMMITTED')
BEGIN
 UPDATE node_health SET allocatable_bytes=allocatable_bytes+(
   SELECT SUM(bytes) FROM capacity_reservations a WHERE a.node_id=node_health.node_id
   AND a.upload_id=NEW.upload_id AND a.state='RESERVED'),capacity_epoch=capacity_epoch+1
 WHERE capacity_frozen=0 AND node_id IN (SELECT node_id FROM capacity_reservations WHERE upload_id=NEW.upload_id AND state='RESERVED');
 UPDATE chunk_replicas SET placement_state='UNCERTAIN' WHERE attempt_id IN
  (SELECT attempt_id FROM capacity_reservations WHERE upload_id=NEW.upload_id AND state IN ('RESERVED','WRITING'));
 UPDATE capacity_reservations SET state=CASE state WHEN 'RESERVED' THEN 'RELEASED' ELSE 'UNCERTAIN' END,
 updated_at=NEW.updated_at WHERE upload_id=NEW.upload_id AND state IN ('RESERVED','WRITING');
 DELETE FROM upload_evidence WHERE upload_id=NEW.upload_id;
END;

CREATE UNIQUE INDEX attempt_owner ON chunk_replicas(attempt_id);
CREATE TRIGGER reserve_owner BEFORE INSERT ON capacity_reservations
WHEN NOT EXISTS(
 SELECT 1 FROM uploads u JOIN chunk_generations g ON g.generation_id=NEW.generation_id
 JOIN chunks c USING(chunk_id) JOIN chunk_replicas r USING(generation_id)
 WHERE u.upload_id=NEW.upload_id AND u.state='RECEIVING' AND r.node_id=NEW.node_id
 AND r.attempt_id=NEW.attempt_id AND r.expected_payload_length=NEW.bytes
 AND ((c.state='ACTIVE' AND c.active_generation_id=g.generation_id AND g.state='ACTIVE'
 AND g.payload_digest=r.expected_payload_digest AND g.payload_length=NEW.bytes)
 OR (c.state='CREATING' AND c.expected_generation_id=g.generation_id AND c.claim_upload_id=u.upload_id)))
BEGIN SELECT RAISE(ABORT,'stale reservation'); END;
CREATE TRIGGER transition_owner BEFORE UPDATE OF state ON capacity_reservations
WHEN NEW.state IN ('WRITING','CONFIRMED') AND NOT EXISTS(
 SELECT 1 FROM uploads u JOIN chunk_generations g ON g.generation_id=NEW.generation_id
 JOIN chunks c USING(chunk_id) JOIN chunk_replicas r USING(generation_id)
 WHERE u.upload_id=NEW.upload_id AND u.state='RECEIVING' AND r.node_id=NEW.node_id
 AND r.attempt_id=NEW.attempt_id AND r.placement_state='WRITING'
 AND (c.active_generation_id=g.generation_id OR (c.expected_generation_id=g.generation_id AND c.claim_upload_id=u.upload_id)))
BEGIN SELECT RAISE(ABORT,'stale reservation owner'); END;

-- Application code never edits committed manifest entries in place.
CREATE TRIGGER immutable_remote_entry BEFORE UPDATE ON file_chunks
WHEN (SELECT storage_mode FROM cluster_settings WHERE id=1)='remote_cluster'
BEGIN SELECT RAISE(ABORT,'remote manifest entries are immutable'); END;

CREATE TRIGGER canonical_destination BEFORE INSERT ON chunk_replicas
WHEN NEW.expected_payload_length<=0 OR EXISTS(
 SELECT 1 FROM chunk_generations g WHERE g.generation_id=NEW.generation_id
 AND g.state='ACTIVE' AND (g.payload_digest!=NEW.expected_payload_digest OR g.payload_length!=NEW.expected_payload_length)
) OR EXISTS(
 SELECT 1 FROM chunk_replicas r WHERE r.generation_id=NEW.generation_id
 AND (r.expected_payload_digest!=NEW.expected_payload_digest OR r.expected_payload_length!=NEW.expected_payload_length)
)
BEGIN SELECT RAISE(ABORT,'inconsistent replica descriptor'); END;

CREATE TRIGGER immutable_descriptor BEFORE UPDATE OF generation_id,node_id,expected_payload_digest,expected_payload_length ON chunk_replicas
BEGIN SELECT RAISE(ABORT,'replica descriptor is immutable'); END;
