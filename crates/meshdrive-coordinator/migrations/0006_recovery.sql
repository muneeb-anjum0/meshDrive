-- Recovery owners use the existing upload ledger and its cancellation triggers.
CREATE TABLE repair_jobs(
 job_id INTEGER PRIMARY KEY,
 generation_id TEXT NOT NULL REFERENCES chunk_generations(generation_id),
 state TEXT NOT NULL CHECK(state IN ('PENDING','RUNNING','RETRY_WAIT','BLOCKED','COMPLETED','CANCELLED')),
 reason TEXT NOT NULL, priority INTEGER NOT NULL,
 created INTEGER NOT NULL DEFAULT(unixepoch()), due INTEGER NOT NULL DEFAULT(unixepoch()),
 attempts INTEGER NOT NULL DEFAULT 0, claim TEXT UNIQUE REFERENCES uploads(upload_id),
 last_error TEXT, finished INTEGER
);
CREATE UNIQUE INDEX one_live_repair ON repair_jobs(generation_id) WHERE finished IS NULL;
CREATE INDEX repair_ready ON repair_jobs(due,job_id) WHERE finished IS NULL;
CREATE INDEX repair_due ON repair_jobs(state,job_id);
CREATE TABLE repair_attempts(
 upload_id TEXT PRIMARY KEY REFERENCES uploads(upload_id),
 job_id INTEGER NOT NULL REFERENCES repair_jobs(job_id),
 source TEXT REFERENCES storage_nodes(node_id)
);
CREATE INDEX repair_history ON repair_attempts(job_id);
CREATE TABLE recovery_policy(
 id INTEGER PRIMARY KEY CHECK(id=1), stale INTEGER NOT NULL, grace INTEGER NOT NULL,
 cursor TEXT NOT NULL DEFAULT '', last_scrub INTEGER, checked INTEGER NOT NULL DEFAULT 0
);
INSERT INTO recovery_policy(id,stale,grace) VALUES(1,30,300);
CREATE TABLE scrub_progress(
 generation_id TEXT PRIMARY KEY REFERENCES chunk_generations(generation_id),
 checked INTEGER NOT NULL DEFAULT 0, scheduled INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX scrub_order ON scrub_progress(scheduled,generation_id);
INSERT INTO scrub_progress(generation_id,checked) SELECT generation_id,0 FROM chunk_generations WHERE state='ACTIVE';
CREATE TRIGGER scrub_new AFTER UPDATE OF state ON chunk_generations WHEN NEW.state='ACTIVE'
BEGIN INSERT OR IGNORE INTO scrub_progress(generation_id) VALUES(NEW.generation_id); END;
CREATE TRIGGER scrub_insert AFTER INSERT ON chunk_generations WHEN NEW.state='ACTIVE'
BEGIN INSERT OR IGNORE INTO scrub_progress(generation_id) VALUES(NEW.generation_id); END;

-- Do not carry old integrity evidence across a health outage.
ALTER TABLE node_health ADD COLUMN outage_since INTEGER;
CREATE TRIGGER track_outage AFTER UPDATE OF observed_health ON node_health
BEGIN
 UPDATE node_health SET outage_since=CASE WHEN NEW.observed_health!='HEALTHY'
 THEN coalesce(OLD.outage_since,unixepoch()) END WHERE node_id=NEW.node_id;
 UPDATE chunk_replicas SET observation='UNKNOWN' WHERE node_id=NEW.node_id
 AND OLD.observed_health!='HEALTHY' AND NEW.observed_health='HEALTHY' AND observation='VALID';
END;
CREATE VIEW protection AS
 SELECT g.generation_id,
 coalesce((SELECT max(f.effective_replication_factor) FROM file_chunks x JOIN files f USING(file_id)
 WHERE x.generation_id=g.generation_id AND f.state='COMMITTED'),0) rf,
 count(r.node_id) receipts,
 count(*) FILTER(WHERE n.operational_intent='ACTIVE') structural,
 count(*) FILTER(WHERE n.operational_intent='ACTIVE' AND h.observed_health='HEALTHY'
 AND unixepoch(h.observed_at) BETWEEN unixepoch()-p.stale AND unixepoch()+1) available,
 count(*) FILTER(WHERE n.operational_intent='ACTIVE' AND h.observed_health='HEALTHY'
 AND unixepoch(h.observed_at) BETWEEN unixepoch()-p.stale AND unixepoch()+1 AND r.observation='VALID'
 AND unixepoch(r.observed_at) BETWEEN unixepoch()-max(p.stale,300) AND unixepoch()+1) verified,
 count(*) FILTER(WHERE n.operational_intent='ACTIVE' AND
 (h.observed_health!='HEALTHY' OR unixepoch(h.observed_at)<unixepoch()-p.stale)
 AND coalesce(h.outage_since,unixepoch(h.observed_at)+p.stale)<=unixepoch()-p.grace) prolonged,
 count(*) FILTER(WHERE n.operational_intent='ACTIVE' AND r.observation IN ('CORRUPT','AEAD_FAILED','MISSING')) bad,
 count(*) FILTER(WHERE n.operational_intent='DRAINING') draining,
 count(*) FILTER(WHERE n.operational_intent!='RETIRED' AND h.observed_health='HEALTHY'
 AND unixepoch(h.observed_at) BETWEEN unixepoch()-p.stale AND unixepoch()+1 AND r.observation='VALID'
 AND unixepoch(r.observed_at) BETWEEN unixepoch()-max(p.stale,300) AND unixepoch()+1) readable,
 count(*) FILTER(WHERE r.observation IN ('CORRUPT','AEAD_FAILED','MISSING')) invalid,
 count(*) FILTER(WHERE n.operational_intent!='RETIRED' AND
 (r.observation NOT IN ('VALID','CORRUPT','AEAD_FAILED','MISSING') OR
 (r.observation='VALID' AND unixepoch(r.observed_at)<unixepoch()-max(p.stale,300)))) unknown
 FROM chunk_generations g CROSS JOIN recovery_policy p LEFT JOIN chunk_replicas r ON r.generation_id=g.generation_id
 AND EXISTS(SELECT 1 FROM durable_replicas d WHERE d.generation_id=g.generation_id AND d.node_id=r.node_id)
 LEFT JOIN storage_nodes n USING(node_id) LEFT JOIN node_health h USING(node_id)
 WHERE g.state='ACTIVE' GROUP BY g.generation_id;

-- A concurrent upload must not commit a new dependency behind a drain.
CREATE TRIGGER require_active BEFORE INSERT ON file_chunks
WHEN (SELECT storage_mode FROM cluster_settings)='remote_cluster' AND
 (SELECT count(*) FROM durable_replicas JOIN storage_nodes USING(node_id)
 WHERE generation_id=NEW.generation_id AND operational_intent='ACTIVE' AND observation='VALID')
 < (SELECT effective_replication_factor FROM files WHERE file_id=NEW.file_id)
BEGIN SELECT RAISE(ABORT,'missing or inconsistent remote placement (active owners)'); END;

-- Ledger admission is rechecked inside the dispatch transaction. A transition
-- to DRAINING before dispatch leaves an undispatched, releasable reservation.
CREATE TRIGGER active_dispatch BEFORE UPDATE OF state ON capacity_reservations
WHEN NEW.state='WRITING' AND NOT EXISTS(SELECT 1 FROM storage_nodes WHERE node_id=NEW.node_id AND operational_intent='ACTIVE')
BEGIN SELECT RAISE(ABORT,'destination unavailable'); END;
CREATE TRIGGER repair_claim_required BEFORE INSERT ON capacity_reservations
WHEN EXISTS(SELECT 1 FROM repair_attempts a WHERE a.upload_id=NEW.upload_id)
 AND NOT EXISTS(SELECT 1 FROM repair_jobs j JOIN repair_attempts a USING(job_id)
 WHERE j.claim=NEW.upload_id AND a.upload_id=j.claim AND j.generation_id=NEW.generation_id AND j.state='RUNNING')
BEGIN SELECT RAISE(ABORT,'invalid repair claim'); END;
CREATE INDEX upload_chunks_generation ON upload_chunks(generation_id);
CREATE INDEX evidence_generation ON upload_evidence(generation_id);

-- Record the start separately from mutable capacity and polling timestamps.
CREATE TABLE drains(node_id TEXT PRIMARY KEY REFERENCES storage_nodes(node_id),started REAL NOT NULL);
INSERT INTO drains SELECT node_id,julianday('now') FROM storage_nodes WHERE operational_intent='DRAINING';
CREATE TRIGGER drain_start AFTER UPDATE OF operational_intent ON storage_nodes
WHEN NEW.operational_intent='DRAINING'
BEGIN
 INSERT INTO drains VALUES(NEW.node_id,julianday('now'))
 ON CONFLICT(node_id) DO UPDATE SET started=excluded.started;
END;
CREATE INDEX repair_jobs_generation ON repair_jobs(generation_id,finished);
