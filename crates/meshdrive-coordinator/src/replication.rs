//! Generation-scoped replica admission, publication and authenticated retrieval.
pub(crate) mod recovery;
use crate::{
    cluster::{RemoteAdapter, RemoteNodeClient, read_credential},
    error::CoordinatorError as Error,
    metadata::MetadataRepository,
    storage::{PayloadTransport, TransportFuture},
};
use bytes::Bytes;
use meshdrive_core::{
    ByteCount, ChunkGenerationId, NodeId, PayloadDigest, SecretString, UploadId, hash_payload,
};
use meshdrive_protocol::{api::ReplicaChecks, node::ReplicationSummary};
use meshdrive_storage::{PayloadMetadata, PutOutcome};
use sqlx::Row;
use std::collections::BTreeSet;

// A sequence of degraded extensions must never leave owners beyond the
// bounded read/verification set. Admission and enumeration share this cap.
const MAX_OWNERS: i64 = 32;

#[derive(Debug, Clone)]
struct Candidate {
    node: NodeId,
    domain: Option<String>,
    free: i64,
}
fn choose(
    mut pool: Vec<Candidate>,
    mut domains: BTreeSet<String>,
    need: usize,
    size: i64,
) -> Result<Vec<NodeId>, Error> {
    if size <= 0 {
        return Err(Error::InsufficientReplicas);
    }
    pool.retain(|c| c.free >= size);
    let mut chosen = Vec::new();
    while chosen.len() < need {
        let best = pool
            .iter()
            .min_by_key(|c| {
                (
                    !c.domain.as_ref().is_some_and(|d| !domains.contains(d)),
                    std::cmp::Reverse(c.free),
                    c.node,
                )
            })
            .ok_or(Error::InsufficientReplicas)?;
        let id = best.node;
        domains.extend(best.domain.clone());
        chosen.push(id);
        pool.retain(|c| c.node != id);
    }
    Ok(chosen)
}

#[derive(Clone, Copy)]
struct Payload {
    id: ChunkGenerationId,
    len: ByteCount,
    digest: PayloadDigest,
}
struct Attempt {
    node: NodeId,
    key: String,
    upload: UploadId,
    p: Payload,
}
fn conflict() -> Error {
    Error::Conflict("stale replica attempt".into())
}
fn parse_node(id: String) -> Result<NodeId, Error> {
    id.parse()
        .map_err(|_| Error::IntegrityFailure("invalid placement identity".into()))
}

impl MetadataRepository {
    async fn reserve(
        &self,
        upload: UploadId,
        p: Payload,
        need: usize,
        stale: u64,
    ) -> Result<Vec<Attempt>, Error> {
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool().begin().await?;
        let gen_id = p.id.to_string();
        let size = p.len.to_sqlite_i64()?;
        let existing:i64=sqlx::query_scalar("SELECT count(*) FROM chunk_replicas WHERE generation_id=? AND placement_state='CONFIRMED'").bind(&gen_id).fetch_one(&mut *tx).await?;
        if existing + i64::try_from(need).map_err(|_| Error::InsufficientReplicas)? > MAX_OWNERS {
            return Err(Error::InsufficientReplicas);
        }
        let domains=sqlx::query_scalar::<_,String>("SELECT n.failure_domain FROM upload_evidence e JOIN storage_nodes n USING(node_id) WHERE upload_id=? AND generation_id=? AND n.failure_domain IS NOT NULL").bind(upload.to_string()).bind(&gen_id).fetch_all(&mut *tx).await?;
        let rows=sqlx::query("SELECT n.node_id,n.failure_domain,h.allocatable_bytes FROM storage_nodes n JOIN node_health h USING(node_id)
 WHERE n.operational_intent='ACTIVE' AND n.protocol_version=1 AND h.observed_health='HEALTHY'
 AND julianday(h.observed_at) BETWEEN julianday('now')-?/86400.0 AND julianday('now')+1.0/86400
 AND h.allocatable_bytes<=n.configured_quota_bytes AND h.allocatable_bytes>=? AND NOT EXISTS(SELECT 1 FROM chunk_replicas r LEFT JOIN capacity_reservations a USING(attempt_id)
 WHERE r.node_id=n.node_id AND r.generation_id=? AND coalesce(a.state,'')!='RELEASED')").bind(i64::try_from(stale).unwrap_or(0)).bind(size).bind(&gen_id).fetch_all(&mut *tx).await?;
        let mut candidates = Vec::new();
        for row in rows {
            candidates.push(Candidate {
                node: parse_node(row.try_get(0)?)?,
                domain: row.try_get(1)?,
                free: row.try_get(2)?,
            });
        }
        let selected = choose(candidates, domains.into_iter().collect(), need, size)?;
        let mut out = Vec::new();
        let now = chrono::Utc::now().to_rfc3339();
        for node in selected {
            let key = uuid::Uuid::new_v4().to_string();
            if sqlx::query("UPDATE node_health SET allocatable_bytes=allocatable_bytes-?1,capacity_epoch=capacity_epoch+1 WHERE node_id=?2 AND allocatable_bytes>=?1").bind(size).bind(node.to_string()).execute(&mut *tx).await?.rows_affected()!=1{return Err(Error::InsufficientReplicas);}
            sqlx::query("INSERT INTO chunk_replicas(generation_id,node_id,attempt_id,expected_payload_length,expected_payload_digest,placement_state,created_at,updated_at) VALUES(?,?,?,?,?,'WRITING',?6,?6)
 ON CONFLICT(generation_id,node_id) DO UPDATE SET attempt_id=excluded.attempt_id,placement_state='WRITING',updated_at=excluded.updated_at").bind(&gen_id).bind(node.to_string()).bind(&key).bind(size).bind(p.digest.to_string()).bind(&now).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO capacity_reservations VALUES(?,?,?,?,?,'RESERVED',?6,?6)")
                .bind(&key)
                .bind(upload.to_string())
                .bind(&gen_id)
                .bind(node.to_string())
                .bind(size)
                .bind(&now)
                .execute(&mut *tx)
                .await?;
            out.push(Attempt {
                node,
                key,
                upload,
                p,
            });
        }
        tx.commit().await?;
        Ok(out)
    }

    async fn transition(&self, a: &Attempt, state: &str) -> Result<(), Error> {
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool().begin().await?;
        let now = chrono::Utc::now().to_rfc3339();
        let from = if state == "WRITING" {
            "RESERVED"
        } else {
            "WRITING"
        };
        if sqlx::query("UPDATE capacity_reservations SET state=?,updated_at=? WHERE attempt_id=? AND upload_id=? AND generation_id=? AND node_id=? AND state=?")
 .bind(state).bind(&now).bind(&a.key).bind(a.upload.to_string()).bind(a.p.id.to_string()).bind(a.node.to_string()).bind(from).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict());}
        if state != "WRITING" {
            if sqlx::query("UPDATE chunk_replicas SET placement_state=?1,updated_at=?2,last_verified_at=CASE WHEN ?1='CONFIRMED' THEN ?2 END,observation=CASE WHEN ?1='CONFIRMED' THEN 'VALID' ELSE 'UNKNOWN' END,observed_at=?2 WHERE attempt_id=?3 AND placement_state='WRITING' AND expected_payload_digest=?4 AND expected_payload_length=?5")
 .bind(state).bind(&now).bind(&a.key).bind(a.p.digest.to_string()).bind(a.p.len.to_sqlite_i64()?).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict());}
            sqlx::query("UPDATE node_health SET capacity_epoch=capacity_epoch+1 WHERE node_id=?")
                .bind(a.node.to_string())
                .execute(&mut *tx)
                .await?;
            if state == "CONFIRMED" {
                evidence(&mut tx, a.upload, a.p.id, a.node).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }
}
async fn evidence(
    conn: &mut sqlx::SqliteConnection,
    u: UploadId,
    g: ChunkGenerationId,
    n: NodeId,
) -> Result<(), Error> {
    sqlx::query("INSERT OR IGNORE INTO upload_evidence VALUES(?,?,?)")
        .bind(u.to_string())
        .bind(g.to_string())
        .bind(n.to_string())
        .execute(conn)
        .await?;
    Ok(())
}

impl RemoteAdapter {
    // An owner snapshot may precede retirement. Read identity and intent together
    // so a retired owner is distinguishable from broken placement metadata.
    async fn route(&self, node: NodeId) -> Result<Option<(String, String)>, Error> {
        let (intent, version, url, path) = sqlx::query_as::<_, (String, i64, String, String)>(
            "SELECT operational_intent,protocol_version,endpoint_url,outbound_credential_ref
             FROM storage_nodes WHERE node_id=?",
        )
        .bind(node.to_string())
        .fetch_optional(self.repo.pool())
        .await?
        .ok_or_else(|| Error::IntegrityFailure("replica references absent node".into()))?;
        match (intent.as_str(), version) {
            ("RETIRED", _) => Ok(None),
            ("ACTIVE" | "DRAINING", 1) => Ok(Some((url, path))),
            _ => Err(Error::IntegrityFailure(
                "invalid replica owner intent or protocol".into(),
            )),
        }
    }
    async fn target(
        &self,
        node: NodeId,
        (endpoint, path): (String, String),
    ) -> Result<(RemoteNodeClient, String, SecretString), Error> {
        if self.credentials.join(node.to_string()) != std::path::Path::new(&path) {
            return Err(Error::IntegrityFailure(
                "invalid credential reference".into(),
            ));
        }
        let mut client = self.client.clone();
        client.owner = Some(node);
        let url = self.client.endpoint(&endpoint, self.allow_docker)?;
        let token = read_credential(path, self.cipher.is_some()).await?;
        Ok((client, url, token))
    }
    async fn publish(&self, a: Attempt, data: Bytes) -> Result<bool, Error> {
        self.publish_checked(a, data, false).await
    }
    async fn publish_checked(
        &self,
        a: Attempt,
        data: Bytes,
        read_back: bool,
    ) -> Result<bool, Error> {
        let permit = self.permits.acquire().await.map_err(|_| conflict())?;
        let route = self.route(a.node).await?.ok_or_else(conflict)?;
        let target = self.target(a.node, route).await;
        self.repo.transition(&a, "WRITING").await?;
        let ok = match target {
            Ok((client, url, token)) => client
                .put_chunk(&url, &token, a.p.id, a.p.len, a.p.digest, data)
                .await
                .is_ok(),
            Err(_) => false,
        };
        drop(permit);
        let ok = ok
            && (!read_back
                || self
                    .read_one(a.p, a.node, None, &mut ReplicaChecks::default())
                    .await?
                    .is_some());
        self.repo
            .transition(&a, if ok { "CONFIRMED" } else { "UNCERTAIN" })
            .await?;
        Ok(ok)
    }

    async fn owners(&self, p: Payload) -> Result<Vec<NodeId>, Error> {
        let rows=sqlx::query_scalar::<_,String>("SELECT r.node_id FROM durable_replicas r JOIN node_health h USING(node_id)
  JOIN storage_nodes n USING(node_id) WHERE n.operational_intent!='RETIRED' AND r.generation_id=? AND r.expected_payload_length=? AND r.expected_payload_digest=?
 ORDER BY (r.observation IN ('MISSING','CORRUPT','AEAD_FAILED')), (h.observed_health='HEALTHY' AND julianday(h.observed_at)>=julianday('now')-?/86400.0) DESC, (r.observation='VALID') DESC,r.node_id LIMIT ?")
 .bind(p.id.to_string()).bind(p.len.to_sqlite_i64()?).bind(p.digest.to_string()).bind(i64::try_from(self.stale_secs).unwrap_or(0)).bind(MAX_OWNERS).fetch_all(self.repo.pool()).await?;
        rows.into_iter().map(parse_node).collect()
    }
    async fn read_one(
        &self,
        p: Payload,
        node: NodeId,
        u: Option<UploadId>,
        checks: &mut ReplicaChecks,
    ) -> Result<Option<Bytes>, Error> {
        let permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| conflict())?;
        let Some(route) = self.route(node).await? else {
            checks.unknown += 1;
            return Ok(None);
        };
        let mut result = match self.target(node, route).await {
            Ok((client, url, token)) => client.get_chunk(&url, &token, p.id, p.len, p.digest).await,
            Err(e) => Err(e),
        };
        if let (Some(cipher), Ok(raw)) = (&self.cipher, &result) {
            let (chunk,digest,len):(String,String,i64)=sqlx::query_as("SELECT c.chunk_id,c.plaintext_digest,c.plaintext_length FROM chunks c JOIN chunk_generations g USING(chunk_id) WHERE g.generation_id=? AND g.payload_format='mdch_xchacha20poly1305_v1'").bind(p.id.to_string()).fetch_one(self.repo.pool()).await?;
            let context = crate::crypto::Context {
                chunk: chunk.parse().map_err(|_| conflict())?,
                generation: p.id,
                digest: digest.parse().map_err(|_| conflict())?,
                len: u64::try_from(len).map_err(|_| conflict())?,
            };
            // Authentication can process a full configured chunk. A cancelled
            // parent must not free the memory budget while this child runs.
            let cipher = cipher.clone();
            let data = raw.clone();
            let child = self.tracker.enter();
            let valid = tokio::task::spawn_blocking(move || {
                let _owned = (child, permit);
                cipher.open(context, &data).is_ok()
            })
            .await
            .map_err(|_| Error::Internal("authentication worker failed".into()))?;
            if !valid {
                result = Err(Error::IntegrityFailure(
                    "encrypted payload authentication failed".into(),
                ));
            }
        }
        let status = match &result {
            Err(Error::IntegrityFailure(m)) if m == "encrypted payload authentication failed" => {
                checks.authentication_failed += 1;
                "AEAD_FAILED"
            }
            Ok(_) => {
                checks.verified += 1;
                "VALID"
            }
            Err(Error::IntegrityFailure(m)) if m.contains("missing") => {
                checks.missing += 1;
                "MISSING"
            }
            Err(Error::IntegrityFailure(m)) if m.contains("BLAKE3") || m.contains("corrupt") => {
                checks.corrupt += 1;
                "CORRUPT"
            }
            Err(Error::IntegrityFailure(m)) if m.contains("owner") => {
                checks.unknown += 1;
                "IDENTITY"
            }
            Err(Error::Unauthorized(_)) => {
                checks.unknown += 1;
                "AUTH"
            }
            Err(Error::ServiceUnavailable(m)) if m.contains("timed out") => {
                checks.unreachable += 1;
                "TIMEOUT"
            }
            Err(Error::ServiceUnavailable(m)) if m.contains("unreachable") => {
                checks.unreachable += 1;
                "UNREACHABLE"
            }
            _ => {
                checks.unknown += 1;
                "INVALID"
            }
        };
        let _gate = self.repo.write_gate.lock().await;
        let mut tx = self.repo.pool().begin().await?;
        sqlx::query("UPDATE chunk_replicas SET
 observation=CASE WHEN observation IN ('MISSING','CORRUPT','AEAD_FAILED') AND ?1 NOT IN ('MISSING','CORRUPT','AEAD_FAILED','VALID') THEN observation ELSE ?1 END,
 observed_at=?2,last_verified_at=CASE WHEN ?1='VALID' THEN ?2 ELSE last_verified_at END WHERE generation_id=?3 AND node_id=?4 AND placement_state='CONFIRMED'").bind(status).bind(chrono::Utc::now().to_rfc3339()).bind(p.id.to_string()).bind(node.to_string()).execute(&mut *tx).await?;
        if let Some(upload) = u.filter(|_| result.is_ok()) {
            evidence(&mut tx, upload, p.id, node).await?;
        }
        tx.commit().await?;
        Ok(result.ok())
    }
    async fn retrieve(
        &self,
        p: Payload,
        all: bool,
        checks: &mut ReplicaChecks,
    ) -> Result<Bytes, Error> {
        let nodes = self.owners(p).await?;
        checks.confirmed += nodes.len() as u64;
        let before = checks.verified;
        let mut first = None;
        for node in nodes {
            if let Some(data) = self.read_one(p, node, None, checks).await? {
                if !all {
                    return Ok(data);
                }
                if first.is_none() {
                    first = Some(data);
                }
            }
        }
        if checks.verified - before < u64::from(checks.required) {
            checks.below_requirement += 1;
        }
        first.ok_or_else(|| {
            if !all && checks.unreachable + checks.unknown > 0 {
                Error::ServiceUnavailable("all recorded replicas exhausted".into())
            } else {
                Error::IntegrityFailure("all recorded replicas exhausted".into())
            }
        })
    }
    async fn extend(&self, u: UploadId, rf: u16, p: Payload, data: Bytes) -> Result<(), Error> {
        let idx = usize::from(p.id.as_bytes()[0]) % self.stripes.len();
        let _guard = self.stripes[idx].lock().await;
        let mut need = usize::from(rf);
        let nodes = self.owners(p).await?;
        let mut checks = ReplicaChecks::default();
        let mut valid_source = false;
        for &node in &nodes {
            let active = sqlx::query_scalar::<_, bool>(
                "SELECT operational_intent='ACTIVE' FROM storage_nodes WHERE node_id=?",
            )
            .bind(node.to_string())
            .fetch_one(self.repo.pool())
            .await?;
            if self
                .read_one(p, node, active.then_some(u), &mut checks)
                .await?
                .is_some()
            {
                valid_source = true;
                if !active {
                    continue;
                }
                need -= 1;
                if need == 0 {
                    return Ok(());
                }
            }
        }
        if !nodes.is_empty() && !valid_source {
            if checks.unreachable + checks.unknown > 0 {
                return Err(Error::ServiceUnavailable(
                    "no reachable verified source replica".into(),
                ));
            }
            return Err(Error::IntegrityFailure(
                "no verified source replica for extension".into(),
            ));
        }
        for _ in 0..3 {
            let attempts = self.repo.reserve(u, p, need, self.stale_secs).await?;
            for result in futures_util::future::join_all(
                attempts.into_iter().map(|a| self.publish(a, data.clone())),
            )
            .await
            {
                if result? {
                    need -= 1;
                }
            }
            if need == 0 {
                return Ok(());
            }
        }
        Err(Error::InsufficientReplicas)
    }
}

impl PayloadTransport for RemoteAdapter {
    fn ensure_replicas(
        &self,
        u: UploadId,
        rf: u16,
        id: ChunkGenerationId,
        data: Bytes,
    ) -> TransportFuture<'_, ()> {
        Box::pin(self.extend(
            u,
            rf,
            Payload {
                id,
                len: ByteCount::new(data.len() as u64),
                digest: hash_payload(&data),
            },
            data,
        ))
    }
    fn put_immutable_payload(
        &self,
        _: ChunkGenerationId,
        _: ByteCount,
        _: PayloadDigest,
        _: Bytes,
    ) -> TransportFuture<'_, PutOutcome> {
        Box::pin(async { Err(conflict()) })
    }
    fn get_verified_payload(
        &self,
        id: ChunkGenerationId,
        len: ByteCount,
        digest: PayloadDigest,
    ) -> TransportFuture<'_, Bytes> {
        Box::pin(async move {
            self.retrieve(
                Payload { id, len, digest },
                false,
                &mut ReplicaChecks::default(),
            )
            .await
        })
    }
    fn scrub<'a>(
        &'a self,
        id: ChunkGenerationId,
        len: ByteCount,
        digest: PayloadDigest,
        c: &'a mut ReplicaChecks,
    ) -> TransportFuture<'a, Bytes> {
        Box::pin(self.retrieve(Payload { id, len, digest }, true, c))
    }
    fn verify_payload(
        &self,
        id: ChunkGenerationId,
        len: ByteCount,
        digest: PayloadDigest,
    ) -> TransportFuture<'_, ()> {
        Box::pin(async move { self.get_verified_payload(id, len, digest).await.map(drop) })
    }
    fn inspect_payload(&self, id: ChunkGenerationId) -> TransportFuture<'_, PayloadMetadata> {
        Box::pin(async move {
            let (length, digest): (i64, String) = sqlx::query_as(
                "SELECT payload_length,payload_digest FROM chunk_generations WHERE generation_id=?",
            )
            .bind(id.to_string())
            .fetch_one(self.repo.pool())
            .await?;
            let length = ByteCount::from_sqlite_i64(length)?;
            let digest = digest.parse().map_err(|_| conflict())?;
            self.get_verified_payload(id, length, digest).await?;
            Ok(PayloadMetadata {
                generation_id: id,
                length,
                digest,
            })
        })
    }
}

impl MetadataRepository {
    pub(crate) async fn replication_summary(
        &self,
        stale: u64,
    ) -> Result<ReplicationSummary, Error> {
        let row=sqlx::query("WITH required AS (
 SELECT generation_id,max(effective_replication_factor) rf FROM file_chunks JOIN files USING(file_id)
 WHERE state='COMMITTED' AND (SELECT storage_mode FROM cluster_settings WHERE id=1)='remote_cluster' GROUP BY generation_id),
 samples AS (SELECT q.*,r.node_id,n.failure_domain,r.observation,h.observed_health,
 coalesce(h.observed_health='HEALTHY' AND julianday(h.observed_at) BETWEEN julianday('now')-?1/86400.0 AND julianday('now')+1.0/86400 AND n.operational_intent!='RETIRED',0) live,
 coalesce(r.observation='VALID' AND julianday(r.observed_at) BETWEEN julianday('now')-?1/86400.0 AND julianday('now')+1.0/86400,0) recent
 FROM required q LEFT JOIN durable_replicas r USING(generation_id) LEFT JOIN node_health h USING(node_id) LEFT JOIN storage_nodes n USING(node_id)),
 counts AS (SELECT generation_id,rf,count(node_id) receipts,count(distinct failure_domain) domains,sum(live AND recent) good,
 sum(observation='MISSING') missing,sum(observation IN ('CORRUPT','AEAD_FAILED')) corrupt,
 sum(node_id IS NOT NULL AND (observed_health IN ('UNREACHABLE','OFFLINE') OR observation IN ('UNREACHABLE','TIMEOUT'))) unreachable,
 sum(node_id IS NOT NULL AND (NOT live OR NOT recent) AND observed_health NOT IN ('UNREACHABLE','OFFLINE') AND observation NOT IN ('MISSING','CORRUPT','AEAD_FAILED','UNREACHABLE','TIMEOUT')) unknown
 FROM samples GROUP BY generation_id)
 SELECT count(*),sum(receipts<rf),sum(good<rf),sum(good=0),sum(domains<rf),sum(receipts),sum(unreachable),sum(unknown),sum(missing),sum(corrupt),
 (SELECT sum(bytes) FROM capacity_reservations WHERE state='RESERVED'),
 (SELECT sum(bytes) FROM capacity_reservations WHERE state='WRITING'),
 (SELECT sum(bytes) FROM capacity_reservations WHERE state='CONFIRMED'),
 (SELECT sum(bytes) FROM capacity_reservations WHERE state='UNCERTAIN') FROM counts").bind(i64::try_from(stale).unwrap_or(0)).fetch_one(self.pool()).await?;
        let get = |i: usize| -> Result<u64, Error> {
            u64::try_from(row.try_get::<Option<i64>, _>(i)?.unwrap_or_default())
                .map_err(|_| conflict())
        };
        Ok(ReplicationSummary {
            generations: get(0)?,
            under_replicated: get(1)?,
            insufficient_recent_verification: get(2)?,
            no_observed_readable_copy: get(3)?,
            reduced_domain_diversity: get(4)?,
            confirmed: get(5)?,
            unreachable: get(6)?,
            unknown: get(7)?,
            missing: get(8)?,
            corrupt: get(9)?,
            reserved_bytes: get(10)?,
            writing_bytes: get(11)?,
            unsettled_bytes: get(12)?,
            uncertain_bytes: get(13)?,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use meshdrive_core::{ChunkId, hash_plaintext_chunk};
    #[test]
    fn placement_permutation_capacity_domains_and_distinct_identity() {
        let mut ids = [NodeId::new(); 5];
        for n in &mut ids {
            *n = NodeId::new();
        }
        ids.sort();
        let mut nodes = Vec::new();
        for (i, (d, free)) in [
            (Some("a"), 10),
            (Some("a"), 10),
            (Some("b"), 8),
            (None, 9),
            (None, 8),
        ]
        .into_iter()
        .enumerate()
        {
            nodes.push(Candidate {
                node: ids[i],
                domain: d.map(String::from),
                free,
            });
        }
        nodes.push(nodes[0].clone());
        for _ in 0..6 {
            assert_eq!(
                choose(nodes.clone(), BTreeSet::new(), 1, 10).unwrap(),
                [ids[0]]
            );
            assert_eq!(
                choose(nodes.clone(), BTreeSet::new(), 2, 8).unwrap(),
                [ids[0], ids[2]]
            );
            assert_eq!(
                choose(nodes.clone(), BTreeSet::from(["a".into()]), 1, 8).unwrap(),
                [ids[2]]
            );
            assert_eq!(
                choose(nodes.clone(), BTreeSet::new(), 5, 8).unwrap(),
                [ids[0], ids[2], ids[1], ids[3], ids[4]]
            );
            assert!(choose(nodes.clone(), BTreeSet::new(), 6, 8).is_err());
            assert!(choose(nodes.clone(), BTreeSet::new(), 4, 9).is_err());
            assert!(choose(nodes.clone(), BTreeSet::new(), 1, i64::MAX).is_err());
            assert!(choose(nodes.clone(), BTreeSet::new(), 1, -1).is_err());
            nodes.rotate_left(1);
        }
    }
    pub(super) async fn fixture(dir: &tempfile::TempDir) -> (MetadataRepository, NodeId) {
        let repo = MetadataRepository::open(dir.path(), 5, 3000).await.unwrap();
        repo.ensure_cluster_settings(meshdrive_core::ChunkSize::new(65536).unwrap())
            .await
            .unwrap();
        let n = NodeId::new();
        repo.enroll_node(
            n,
            "n",
            "http://127.0.0.1:9000",
            "test",
            1,
            ByteCount::new(100),
            None,
            ByteCount::new(0),
            ByteCount::new(100),
        )
        .await
        .unwrap();
        (repo, n)
    }
    async fn claim(repo: &MetadataRepository) -> (UploadId, Payload) {
        let u = UploadId::new();
        let id = ChunkGenerationId::new();
        let c = ChunkId::new();
        let bytes = vec![1; 100];
        repo.begin_upload(u, 1, &id.to_string(), None, None, None)
            .await
            .unwrap();
        sqlx::query("INSERT INTO chunks(chunk_id,plaintext_digest,plaintext_length,claim_upload_id,expected_generation_id,state,created_at,updated_at) VALUES(?,?,100,?,?,'CREATING','t','t')").bind(c.to_string()).bind(hash_plaintext_chunk(c.to_string().as_bytes()).to_string()).bind(u.to_string()).bind(id.to_string()).execute(repo.pool()).await.unwrap();
        sqlx::query("INSERT INTO chunk_generations VALUES(?,?,'development_plaintext_v1',NULL,NULL,'CREATING','t','development_plaintext_v1')").bind(id.to_string()).bind(c.to_string()).execute(repo.pool()).await.unwrap();
        (
            u,
            Payload {
                id,
                len: ByteCount::new(100),
                digest: hash_payload(&bytes),
            },
        )
    }
    #[tokio::test]
    async fn retirement_between_selection_and_dispatch_preserves_evidence() {
        use std::{sync::Arc, time::Duration};
        let dir = tempfile::tempdir().unwrap();
        let (repo, node) = fixture(&dir).await;
        let (upload, p) = claim(&repo).await;
        let attempt = repo.reserve(upload, p, 1, 60).await.unwrap().pop().unwrap();
        repo.transition(&attempt, "WRITING").await.unwrap();
        repo.transition(&attempt, "CONFIRMED").await.unwrap();
        sqlx::query("UPDATE chunk_generations SET payload_digest=?,payload_length=100")
            .bind(p.digest.to_string())
            .execute(repo.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE storage_nodes SET operational_intent='DRAINING'")
            .execute(repo.pool())
            .await
            .unwrap();
        let remote = RemoteAdapter {
            cipher: None,
            stripes: vec![],
            permits: Arc::new(tokio::sync::Semaphore::new(1)),
            tracker: crate::lock::LifecycleController::new_for_tests(),
            stale_secs: 60,
            repo: repo.clone(),
            client: RemoteNodeClient::new(Duration::from_secs(1), 1024).unwrap(),
            allow_docker: false,
            credentials: dir.path().into(),
        };
        // Force exactly the interleaving between the two independent SELECTs.
        let selected = remote.owners(p).await.unwrap();
        assert_eq!(selected, [node]);
        sqlx::query("UPDATE storage_nodes SET operational_intent='RETIRED'")
            .execute(repo.pool())
            .await
            .unwrap();
        let mut checks = ReplicaChecks::default();
        assert!(
            remote
                .read_one(p, selected[0], None, &mut checks)
                .await
                .unwrap()
                .is_none()
        );
        let evidence: String = sqlx::query_scalar("SELECT observation FROM chunk_replicas")
            .fetch_one(repo.pool())
            .await
            .unwrap();
        assert_eq!(evidence, "VALID");
        assert_eq!(checks.unknown, 1);
        assert!(matches!(
            remote.read_one(p, NodeId::new(), None, &mut checks).await,
            Err(Error::IntegrityFailure(_))
        ));
    }
    async fn balance(repo: &MetadataRepository) -> (i64, i64) {
        sqlx::query_as("SELECT allocatable_bytes,capacity_epoch FROM node_health")
            .fetch_one(repo.pool())
            .await
            .unwrap()
    }
    async fn poll(repo: &MetadataRepository, n: NodeId, free: u64, epoch: i64) {
        let cap = meshdrive_protocol::NodeCapacityResponse {
            node_id: n,
            configured_quota_bytes: ByteCount::new(100),
            managed_payload_bytes: ByteCount::new(100 - free),
            staging_bytes: ByteCount::new(0),
            reserved_bytes: ByteCount::new(0),
            filesystem_total_bytes: ByteCount::new(100),
            filesystem_available_bytes: ByteCount::new(free),
            allocatable_bytes: ByteCount::new(free),
            observed_at: chrono::Utc::now().to_rfc3339(),
        };
        repo.record_health_success(n, &cap, epoch).await.unwrap();
    }
    #[tokio::test]
    async fn concurrent_admission_release_and_stale_owner() {
        let dir = tempfile::tempdir().unwrap();
        let (r, _) = fixture(&dir).await;
        let (u, p) = claim(&r).await;
        let (v, q) = claim(&r).await;
        let (x, y) = tokio::join!(r.reserve(u, p, 1, 60), r.reserve(v, q, 1, 60));
        assert_ne!(x.is_ok(), y.is_ok());
        let mut a = x.or(y).unwrap().pop().unwrap();
        assert_eq!(balance(&r).await.0, 0);
        let owner = a.upload;
        a.upload = UploadId::new();
        assert!(r.transition(&a, "WRITING").await.is_err());
        a.upload = owner;
        for _ in 0..2 {
            r.mark_upload_terminal_failure(owner, "ABORTED", "cancel", "cancel")
                .await
                .unwrap();
            assert_eq!(balance(&r).await.0, 100);
        }
        assert!(r.transition(&a, "WRITING").await.is_err());
    }
    #[tokio::test]
    async fn pool_separates_quota_from_placement_and_stale_samples() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, id) = fixture(&dir).await;
        let summary = || repo.cluster_summary(crate::config::StorageMode::RemoteCluster, 60, 2);
        let snapshot = summary().await.unwrap().pool.unwrap();
        assert_eq!(snapshot.allocatable_bytes, 100);
        let (u, p) = claim(&repo).await;
        repo.reserve(u, p, 1, 60).await.unwrap();
        let charged = summary().await.unwrap().pool.unwrap();
        assert_eq!(charged.allocatable_bytes, 0);
        assert_eq!(charged.reachable_bytes, snapshot.configured_bytes);
        sqlx::query("UPDATE node_health SET observed_at='2001-01-01'")
            .execute(repo.pool())
            .await
            .unwrap();
        let old = summary().await.unwrap().pool.unwrap();
        assert_eq!(
            (old.stale_nodes, old.reachable_bytes, old.eligible_bytes),
            (1, 0, 0)
        );
        assert!(!repo.get_node(60, id).await.unwrap().capacity_fresh);
        sqlx::query("UPDATE storage_nodes SET operational_intent='RETIRED'")
            .execute(repo.pool())
            .await
            .unwrap();
        assert_eq!(summary().await.unwrap().pool.unwrap().configured_bytes, 0);
    }
    #[tokio::test]
    async fn eligibility_rechecked_before_debit() {
        let dir = tempfile::tempdir().unwrap();
        let (r, n) = fixture(&dir).await;
        let (u, p) = claim(&r).await;
        for change in [
            "UPDATE node_health SET observed_health='OFFLINE'",
            "UPDATE node_health SET observed_health='HEALTHY',observed_at='2001-01-01'",
            "UPDATE storage_nodes SET operational_intent='DRAINING'",
            "UPDATE storage_nodes SET operational_intent='RETIRED'",
            "UPDATE storage_nodes SET operational_intent='ACTIVE',protocol_version=2",
            "UPDATE storage_nodes SET protocol_version=1,configured_quota_bytes=99",
        ] {
            let epoch = balance(&r).await.1;
            poll(&r, n, 100, epoch).await;
            sqlx::query(change).execute(r.pool()).await.unwrap();
            assert!(r.reserve(u, p, 1, 60).await.is_err(), "{change}");
            assert_eq!(balance(&r).await.0, 100);
        }
    }
    #[tokio::test]
    async fn poll_fenced_across_dispatch_confirmation_and_restart() {
        for phase in ["RESERVED", "WRITING", "UNCERTAIN", "CONFIRMED"] {
            let dir = tempfile::tempdir().unwrap();
            let (r, n) = fixture(&dir).await;
            let (u, p) = claim(&r).await;
            let a = r.reserve(u, p, 1, 60).await.unwrap().pop().unwrap();
            poll(&r, n, 100, 0).await;
            assert_eq!(balance(&r).await.0, 0);
            if phase != "RESERVED" {
                r.transition(&a, "WRITING").await.unwrap();
            }
            let before = balance(&r).await.1;
            if matches!(phase, "CONFIRMED" | "UNCERTAIN") {
                r.transition(&a, phase).await.unwrap();
                poll(&r, n, 100, before).await;
            }
            assert_eq!(balance(&r).await.0, 0);
            r.close().await;
            let r = MetadataRepository::open(dir.path(), 3, 3000).await.unwrap();
            r.reconcile_on_startup().await.unwrap();
            assert!(r.transition(&a, "CONFIRMED").await.is_err());
            for _ in 0..2 {
                let free = if phase == "CONFIRMED" { 0 } else { 100 };
                poll(&r, n, free, balance(&r).await.1).await;
                let state: String = sqlx::query_scalar("SELECT state FROM capacity_reservations")
                    .fetch_one(r.pool())
                    .await
                    .unwrap();
                assert_eq!(
                    state,
                    match phase {
                        "RESERVED" => "RELEASED",
                        "CONFIRMED" => "SETTLED",
                        _ => "UNCERTAIN",
                    }
                );
                assert_eq!(
                    balance(&r).await.0,
                    if phase == "RESERVED" { 100 } else { 0 }
                );
            }
        }
    }

    #[tokio::test]
    async fn no_double_charge_and_no_credit_after_quota_shrink() {
        let dir = tempfile::tempdir().unwrap();
        let (r, n) = fixture(&dir).await;
        let (u, mut p) = claim(&r).await;
        p.len = ByteCount::new(40);
        let a = r.reserve(u, p, 1, 60).await.unwrap().pop().unwrap();
        assert_eq!(balance(&r).await.0, 60);
        poll(&r, n, 100, balance(&r).await.1).await;
        assert_eq!(balance(&r).await.0, 60);
        r.transition(&a, "WRITING").await.unwrap();
        r.transition(&a, "CONFIRMED").await.unwrap();
        for _ in 0..2 {
            poll(&r, n, 60, balance(&r).await.1).await;
            assert_eq!(balance(&r).await.0, 60);
        }
        let (v, mut q) = claim(&r).await;
        q.len = ByteCount::new(60);
        r.reserve(v, q, 1, 60).await.unwrap();
        poll(&r, n, 10, balance(&r).await.1).await;
        r.mark_upload_terminal_failure(v, "ABORTED", "cancel", "cancel")
            .await
            .unwrap();
        assert!(balance(&r).await.0 <= 10);
        poll(&r, n, 10, balance(&r).await.1).await;
        assert_eq!(balance(&r).await.0, 10);
    }
}
