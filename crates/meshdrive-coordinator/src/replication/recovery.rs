//! Secure generation maintenance. Claims are also ledger owners, so aborting
//! an interrupted repair uses the same dispatch fence as foreground writes.
use super::*;
use crate::{config::RecoveryPolicy, lock::LifecycleController};
use futures_util::{StreamExt, stream};
use sqlx::{FromRow, SqliteConnection};
use std::{sync::Arc, time::Duration};

#[derive(FromRow)]
struct Protection {
    rf: i64,
    structural: i64,
    available: i64,
    verified: i64,
    prolonged: i64,
    bad: i64,
    draining: i64,
}
impl Protection {
    fn risk(&self) -> Option<(&'static str, i64)> {
        if self.rf == 0 || self.verified >= self.rf {
            return None;
        }
        let reason = if self.structural < self.rf {
            if self.draining > 0 {
                "DRAIN"
            } else {
                "STRUCTURAL"
            }
        } else if self.bad > 0 {
            "INTEGRITY"
        } else if self.available < self.rf && self.prolonged > 0 {
            "OUTAGE"
        } else {
            return None;
        };
        Some((
            reason,
            if self.verified == 1 {
                0
            } else {
                match reason {
                    "STRUCTURAL" => 1,
                    "INTEGRITY" => 2,
                    "OUTAGE" => 3,
                    _ => 4,
                }
            },
        ))
    }
}
async fn status(conn: &mut SqliteConnection, g: &str) -> Result<Option<Protection>, Error> {
    Ok(
        sqlx::query_as("SELECT * FROM protection WHERE generation_id=?")
            .bind(g)
            .fetch_optional(conn)
            .await?,
    )
}

pub(crate) async fn evaluate(conn: &mut SqliteConnection, g: &str) -> Result<(), Error> {
    if let Some((reason, priority)) = status(conn, g).await?.and_then(|s| s.risk()) {
        sqlx::query("INSERT INTO repair_jobs(generation_id,state,priority,reason) VALUES(?,'PENDING',?,?)
 ON CONFLICT(generation_id) WHERE finished IS NULL DO UPDATE SET priority=excluded.priority,reason=excluded.reason WHERE state!='RUNNING'")
 .bind(g).bind(priority).bind(reason).execute(conn).await?;
    } else {
        sqlx::query(
"UPDATE repair_jobs SET state='CANCELLED',finished=unixepoch(),last_error='NO_LONGER_NEEDED' WHERE generation_id=? AND finished IS NULL AND state!='RUNNING'",
).bind(g).execute(conn).await?;
    }
    Ok(())
}

struct Claim {
    job: i64,
    g: String,
    owner: UploadId,
    attempts: i64,
}
fn delay(policy: RecoveryPolicy, n: i64) -> i64 {
    let shift = u32::try_from(n.saturating_sub(1).clamp(0, 17)).unwrap_or(17);
    i64::try_from((policy.retry << shift).min(policy.retry_max)).unwrap_or(86400)
}
impl MetadataRepository {
    async fn detect(&self) -> Result<(), Error> {
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool().begin().await?;
        // The previous bounded batch is joined before this scan. A claim
        // still running here failed to persist its final transaction.
        sqlx::query(
"UPDATE uploads SET state='ABORTED',updated_at=? WHERE upload_id IN (SELECT claim FROM repair_jobs WHERE state='RUNNING') AND state='RECEIVING'",
).bind(chrono::Utc::now().to_rfc3339()).execute(&mut *tx).await?;
        sqlx::query("UPDATE repair_jobs SET state='RETRY_WAIT',claim=NULL,last_error='INTERRUPTED',due=unixepoch()+10 WHERE state='RUNNING'").execute(&mut *tx).await?;
        let page=sqlx::query_scalar::<_,String>("SELECT generation_id FROM scrub_progress WHERE generation_id>(SELECT cursor FROM recovery_policy) ORDER BY generation_id LIMIT 32").fetch_all(&mut *tx).await?;
        for g in &page {
            evaluate(&mut tx, g).await?;
        }
        sqlx::query("UPDATE recovery_policy SET cursor=?")
            .bind(page.last().map_or("", String::as_str))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn claim_repair(&self) -> Result<Option<Claim>, Error> {
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool().begin().await?;
        let Some((job, g, attempts)) = sqlx::query_as::<_, (i64, String, i64)>(
            "SELECT job_id,generation_id,attempts FROM
 (SELECT job_id,generation_id,attempts,priority,due FROM repair_jobs
 WHERE finished IS NULL AND state!='RUNNING' AND due<=unixepoch()
 ORDER BY due,job_id LIMIT 64) ORDER BY priority,due,job_id LIMIT 1",
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(None);
        };
        let owner = UploadId::new();
        let now = chrono::Utc::now().to_rfc3339();
        sqlx::query(
"INSERT INTO uploads(upload_id,target_file_name,state,created_at,updated_at,requested_rf) VALUES(?,'','RECEIVING',?2,?2,1)",
).bind(owner.to_string()).bind(now).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO repair_attempts(upload_id,job_id) VALUES(?,?)")
            .bind(owner.to_string())
            .bind(job)
            .execute(&mut *tx)
            .await?;
        if sqlx::query(
"UPDATE repair_jobs SET state='RUNNING',attempts=attempts+1,claim=? WHERE job_id=? AND claim IS NULL AND finished IS NULL",
).bind(owner.to_string()).bind(job).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
        tx.commit().await?;
        Ok(Some(Claim {
            job,
            g,
            owner,
            attempts: attempts.saturating_add(1),
        }))
    }

    async fn finish_repair(
        &self,
        c: &Claim,
        policy: RecoveryPolicy,
        error: Option<&str>,
    ) -> Result<(), Error> {
        let _gate = self.write_gate.lock().await;
        let mut tx = self.pool().begin().await?;
        let s = status(&mut tx, &c.g).await?;
        let (state, done) = match s {
            None | Some(Protection { rf: 0, .. }) => ("CANCELLED", true),
            Some(ref p) if p.verified >= p.rf => ("COMPLETED", true),
            Some(ref p) if p.risk().is_none() => ("CANCELLED", true),
            _ if matches!(
                error,
                Some("CAPACITY" | "NO_SOURCE" | "INTEGRITY" | "AUTH_OR_IDENTITY" | "METADATA")
            ) =>
            {
                ("BLOCKED", false)
            }
            _ => ("RETRY_WAIT", false),
        };
        if sqlx::query("UPDATE repair_jobs SET state=?,finished=CASE WHEN ? THEN unixepoch() END,claim=NULL,last_error=?,due=unixepoch()+? WHERE job_id=? AND state='RUNNING' AND claim=?")
 .bind(state).bind(done).bind(if done{None}else{error}).bind(delay(policy,c.attempts)).bind(c.job).bind(c.owner.to_string()).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict());}
        let changed = sqlx::query(
            "UPDATE uploads SET state=?,updated_at=? WHERE upload_id=? AND state='RECEIVING'",
        )
        .bind(if state == "COMPLETED" {
            "COMMITTED"
        } else {
            "ABORTED"
        })
        .bind(chrono::Utc::now().to_rfc3339())
        .bind(c.owner.to_string())
        .execute(&mut *tx)
        .await?
        .rows_affected();
        // The claim and its receiving ledger owner must close together.
        if changed != 1 {
            return Err(Error::IntegrityFailure(
                "running repair lost its receiving owner".into(),
            ));
        }
        tx.commit().await?;
        Ok(())
    }

    async fn descriptor(&self, g: &str) -> Result<Payload, Error> {
        let (length,digest):(i64,String)=sqlx::query_as(
"SELECT payload_length,payload_digest FROM chunk_generations WHERE generation_id=? AND state='ACTIVE' AND payload_format='mdch_xchacha20poly1305_v1'",
).bind(g).fetch_one(self.pool()).await?;
        Ok(Payload {
            id: g.parse().map_err(|_| conflict())?,
            len: ByteCount::from_sqlite_i64(length)?,
            digest: digest.parse().map_err(|_| conflict())?,
        })
    }
}

impl RemoteAdapter {
    // Scrub and repair use the same generation stripe as upload-driven extension.
    async fn reconcile(&self, p: Payload) -> Result<(), Error> {
        let g = p.id.to_string();
        let rows=sqlx::query_as::<_,(String,String)>("SELECT r.node_id,r.attempt_id FROM chunk_replicas r JOIN capacity_reservations a USING(attempt_id,generation_id,node_id)
 WHERE r.generation_id=? AND r.placement_state='UNCERTAIN' AND a.state='UNCERTAIN' AND a.bytes=? AND r.expected_payload_digest=? AND r.expected_payload_length=a.bytes ORDER BY a.updated_at,r.node_id LIMIT 1")
 .bind(&g).bind(p.len.to_sqlite_i64()?).bind(p.digest.to_string()).fetch_all(self.repo.pool()).await?;
        for (n, key) in rows {
            let node = parse_node(n.clone())?;
            // A GET can observe a newly linked file before its directory
            // sync. Require the node's durable verification and local AEAD.
            let route = self.route(node).await?.ok_or_else(|| {
                Error::IntegrityFailure("retired node has an unresolved write".into())
            })?;
            let durable = match self.target(node, route).await {
                Ok((client, url, token)) => client
                    .verify_chunk(&url, &token, p.id, p.len, p.digest)
                    .await
                    .is_ok_and(|e| {
                        e.status == meshdrive_protocol::NodePayloadVerificationStatus::Valid
                    }),
                Err(_) => false,
            };
            let ok = durable
                && self
                    .read_one(p, node, None, &mut ReplicaChecks::default())
                    .await?
                    .is_some();
            let _gate = self.repo.write_gate.lock().await;
            let mut tx = self.repo.pool().begin().await?;
            let now = chrono::Utc::now().to_rfc3339();
            // The GET has authenticated this exact immutable object. Do not increase
            // free space here. Fence any old capacity snapshot and await a fresh poll.
            if sqlx::query(
"UPDATE capacity_reservations SET state=CASE WHEN ? THEN 'SETTLED' ELSE state END,updated_at=? WHERE attempt_id=? AND state='UNCERTAIN'",
).bind(ok).bind(&now).bind(&key).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
            if ok {
                if sqlx::query(
"UPDATE chunk_replicas SET placement_state='CONFIRMED',observation='VALID',last_verified_at=?1,observed_at=?1,updated_at=?1 WHERE attempt_id=?2 AND placement_state='UNCERTAIN' AND (SELECT count(*) FROM durable_replicas WHERE generation_id=?3)<?4",
).bind(&now).bind(key).bind(&g).bind(MAX_OWNERS).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
                sqlx::query(
                    "UPDATE node_health SET capacity_epoch=capacity_epoch+1 WHERE node_id=?",
                )
                .bind(n)
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    async fn repair(&self, c: &Claim) -> Result<Option<&'static str>, Error> {
        let p = self.repo.descriptor(&c.g).await?;
        let _guard = self.stripes[usize::from(p.id.as_bytes()[0]) % self.stripes.len()]
            .lock()
            .await;
        self.reconcile(p).await?;
        if status(&mut *self.repo.pool().acquire().await?, &c.g)
            .await?
            .and_then(|s| s.risk())
            .is_none()
        {
            return Ok(None);
        }
        let mut source = None;
        let mut checks = ReplicaChecks::default();
        let mut active = 0;
        for node in self.owners(p).await? {
            let intent: String =
                sqlx::query_scalar("SELECT operational_intent FROM storage_nodes WHERE node_id=?")
                    .bind(node.to_string())
                    .fetch_one(self.repo.pool())
                    .await?;
            if intent == "RETIRED" {
                continue;
            }
            let eligible = intent == "ACTIVE";
            if let Some(raw) = self
                .read_one(p, node, eligible.then_some(c.owner), &mut checks)
                .await?
            {
                if eligible {
                    active += 1;
                }
                if source.is_none() {
                    source = Some((node, raw));
                }
            }
        }
        let Some((node, raw)) = source else {
            return Ok(Some(if checks.corrupt + checks.authentication_failed > 0 {
                "INTEGRITY"
            } else if checks.unknown > 0 {
                "AUTH_OR_IDENTITY"
            } else {
                "NO_SOURCE"
            }));
        };
        let need = {
            let _gate = self.repo.write_gate.lock().await;
            let mut tx = self.repo.pool().begin().await?;
            let Some(s) = status(&mut tx, &c.g).await? else {
                return Ok(None);
            };
            if s.risk().is_none() || active >= s.rf {
                return Ok(None);
            }
            if sqlx::query(
"UPDATE repair_attempts SET source=? WHERE upload_id=? AND EXISTS(SELECT 1 FROM repair_jobs WHERE claim=? AND state='RUNNING')",
).bind(node.to_string()).bind(c.owner.to_string()).bind(c.owner.to_string()).execute(&mut *tx).await?.rows_affected()!=1{return Err(conflict())}
            tx.commit().await?;
            usize::try_from(s.rf - active).map_err(|_| conflict())?
        };
        // Make partial progress even when fewer than the desired number fit.
        for _ in 0..need {
            let a = self
                .repo
                .reserve(c.owner, p, 1, self.stale_secs)
                .await?
                .pop()
                .ok_or_else(conflict)?;
            if !self.publish_checked(a, raw.clone(), true).await? {
                return Ok(Some("PUBLICATION_UNCERTAIN"));
            }
        }
        Ok(None)
    }

    async fn work(&self, policy: RecoveryPolicy) -> Result<(), Error> {
        let Some(c) = self.repo.claim_repair().await? else {
            return Ok(());
        };
        let result = match tokio::time::timeout(Duration::from_secs(120), self.repair(&c)).await {
            Err(_) => Some("TIMEOUT"),
            Ok(Err(Error::InsufficientReplicas)) => Some("CAPACITY"),
            Ok(Err(Error::IntegrityFailure(_))) => Some("INTEGRITY"),
            Ok(Err(Error::Conflict(_))) => Some("METADATA"),
            Ok(Err(_)) => Some("TRANSIENT"),
            Ok(Ok(r)) => r,
        };
        self.repo.finish_repair(&c, policy, result).await
    }

    async fn scrub_generation(&self, g: String) -> Result<(), Error> {
        let p = self.repo.descriptor(&g).await?;
        let _guard = self.stripes[usize::from(p.id.as_bytes()[0]) % self.stripes.len()]
            .lock()
            .await;
        self.reconcile(p).await?;
        for n in self.owners(p).await? {
            self.read_one(p, n, None, &mut ReplicaChecks::default())
                .await?;
        }
        let _gate = self.repo.write_gate.lock().await;
        let mut tx = self.repo.pool().begin().await?;
        evaluate(&mut tx, &g).await?;
        sqlx::query("UPDATE scrub_progress SET checked=unixepoch() WHERE generation_id=?")
            .bind(g)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE recovery_policy SET last_scrub=unixepoch(),checked=checked+1")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    async fn scrub_batch(
        &self,
        policy: RecoveryPolicy,
        tracker: &Arc<LifecycleController>,
    ) -> Result<(), Error> {
        // Rotate attempts even when a slow generation times out. Successful
        // completion has its own counter and timestamp.
        let page = {
            let _gate = self.repo.write_gate.lock().await;
            sqlx::query_scalar::<_, String>(
            "UPDATE scrub_progress SET scheduled=unixepoch() WHERE generation_id IN
             (SELECT generation_id FROM scrub_progress ORDER BY scheduled,generation_id LIMIT 8) RETURNING generation_id",
            ).fetch_all(self.repo.pool()).await?
        };
        stream::iter(page)
            .for_each_concurrent(policy.scrub_workers, |g| async move {
                let Ok(_worker) = tracker.try_enter() else {
                    return;
                };
                if !matches!(
                    tokio::time::timeout(Duration::from_secs(120), self.scrub_generation(g)).await,
                    Ok(Ok(()))
                ) {
                    tracing::warn!("scrub generation interrupted");
                }
            })
            .await;
        Ok(())
    }

    pub(crate) async fn maintain(
        &self,
        policy: RecoveryPolicy,
        tracker: &Arc<LifecycleController>,
    ) {
        let repairs = async {
            loop {
                tokio::time::sleep(Duration::from_secs(policy.interval)).await;
                let Ok(_guard) = tracker.try_enter() else {
                    break;
                };
                if self.repo.detect().await.is_err() {
                    tracing::warn!("repair scan failed");
                    continue;
                }
                stream::iter(0..policy.workers)
                    .for_each_concurrent(policy.workers, |_| async {
                        let Ok(_worker) = tracker.try_enter() else {
                            return;
                        };
                        if self.work(policy).await.is_err() {
                            tracing::warn!("repair iteration failed");
                        }
                    })
                    .await;
            }
        };
        let scrubs = async {
            loop {
                tokio::time::sleep(Duration::from_secs(policy.scrub_interval)).await;
                let Ok(_guard) = tracker.try_enter() else {
                    break;
                };
                if self.scrub_batch(policy, tracker).await.is_err() {
                    tracing::warn!("scrub batch failed");
                }
            }
        };
        tokio::join!(repairs, scrubs);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use meshdrive_core::{ChunkId, FileId};
    use tempfile::TempDir;

    async fn generation(repo: &MetadataRepository, rf: i64) -> Payload {
        let p = Payload {
            id: ChunkGenerationId::new(),
            len: ByteCount::new(100),
            digest: hash_payload(&[1; 100]),
        };
        let g = p.id.to_string();
        let chunk = ChunkId::new().to_string();
        let file = FileId::new().to_string();
        let mut db = repo.pool().acquire().await.unwrap();
        sqlx::query(
"INSERT INTO chunks(chunk_id,plaintext_digest,plaintext_length,active_generation_id,state,created_at,updated_at) VALUES(?1,?2,48,?2,'ACTIVE','t','t')",
).bind(&chunk).bind(&g).execute(&mut *db).await.unwrap();
        sqlx::query(
"INSERT INTO chunk_generations VALUES(?,?,'development_plaintext_v1',?,100,'ACTIVE','t','development_plaintext_v1')",
).bind(&g).bind(&chunk).bind(p.digest.to_string()).execute(&mut *db).await.unwrap();
        sqlx::query(
"INSERT INTO files(file_id,name,size_bytes,file_plaintext_digest,chunk_size_bytes,state,created_at,updated_at,effective_replication_factor) VALUES(?1,?1,48,?1,65536,'COMMITTED','t','t',?2)",
).bind(&file).bind(rf).execute(&mut *db).await.unwrap();
        sqlx::query("INSERT INTO file_chunks VALUES(?,0,?,?,0,48)")
            .bind(file)
            .bind(chunk)
            .bind(&g)
            .execute(&mut *db)
            .await
            .unwrap();
        evaluate(&mut db, &g).await.unwrap();
        p
    }
    async fn fixture() -> (TempDir, MetadataRepository, Payload) {
        let d = TempDir::new().unwrap();
        let (r, _) = super::super::tests::fixture(&d).await;
        let p = generation(&r, 1).await;
        (d, r, p)
    }
    async fn state(r: &MetadataRepository) -> String {
        sqlx::query_scalar("SELECT state FROM repair_jobs ORDER BY job_id DESC LIMIT 1")
            .fetch_one(r.pool())
            .await
            .unwrap()
    }
    #[test]
    fn policy_grace_priority_and_saturating_retry() {
        let mut s = Protection {
            rf: 2,
            structural: 2,
            verified: 1,
            available: 1,
            prolonged: 0,
            bad: 0,
            draining: 0,
        };
        assert_eq!(s.risk(), None);
        s.prolonged = 1;
        assert_eq!(s.risk(), Some(("OUTAGE", 0)));
        s.bad = 1;
        assert_eq!(s.risk(), Some(("INTEGRITY", 0)));
        s.verified = 2;
        assert_eq!(s.risk(), None);
        let policy = RecoveryPolicy::default();
        assert_eq!(
            [1, 2, 3, i64::MAX].map(|n| delay(policy, n)),
            [10, 20, 40, 3600]
        );
    }
    #[tokio::test]
    async fn bounded_scan_uses_keyed_replica_lookup() {
        let (_d, r, p) = fixture().await;
        let plan = sqlx::query("EXPLAIN QUERY PLAN SELECT * FROM protection WHERE generation_id=?")
            .bind(p.id.to_string())
            .fetch_all(r.pool())
            .await
            .unwrap();
        assert!(
            !plan
                .iter()
                .any(|row| row.get::<String, _>(3).starts_with("SCAN r"))
        );
        for _ in 0..34 {
            generation(&r, 2).await;
        }
        r.detect().await.unwrap();
        let n:i64=sqlx::query_scalar("SELECT count(*) FROM scrub_progress WHERE generation_id<=(SELECT cursor FROM recovery_policy)").fetch_one(r.pool()).await.unwrap();
        assert_eq!(n, 32);
    }
    #[tokio::test]
    async fn stale_repair_upload_rolls_back_job_completion() {
        let (_dir, repo, _) = fixture().await;
        let claim = repo.claim_repair().await.unwrap().unwrap();
        // Inject a terminal ledger owner without releasing the job claim.
        sqlx::query("UPDATE uploads SET state='ABORTED' WHERE upload_id=?")
            .bind(claim.owner.to_string())
            .execute(repo.pool())
            .await
            .unwrap();
        assert!(
            repo.finish_repair(&claim, RecoveryPolicy::default(), Some("CAPACITY"))
                .await
                .is_err()
        );
        assert_eq!(state(&repo).await, "RUNNING");
        repo.detect().await.unwrap();
        assert_eq!(state(&repo).await, "RETRY_WAIT");
    }

    #[tokio::test]
    async fn concurrent_claim_and_restart_fence_old_worker() {
        let (_d, r, p) = fixture().await;
        evaluate(&mut r.pool().acquire().await.unwrap(), &p.id.to_string())
            .await
            .unwrap();
        let (a, b) = tokio::join!(r.claim_repair(), r.claim_repair());
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_ne!(a.is_some(), b.is_some());
        let stale = a.or(b).unwrap();
        r.reconcile_on_startup().await.unwrap();
        r.reconcile_on_startup().await.unwrap();
        let fresh = r.claim_repair().await.unwrap().unwrap();
        assert_eq!(stale.job, fresh.job);
        assert_ne!(stale.owner, fresh.owner);
        assert!(
            r.finish_repair(&stale, RecoveryPolicy::default(), None)
                .await
                .is_err()
        );
        assert!(r.reserve(stale.owner, p, 1, 60).await.is_err());
        assert_eq!(state(&r).await, "RUNNING");
        r.finish_repair(&fresh, RecoveryPolicy::default(), Some("CAPACITY"))
            .await
            .unwrap();
        assert_eq!(state(&r).await, "BLOCKED");
        assert!(r.claim_repair().await.unwrap().is_none());
        r.reconcile_on_startup().await.unwrap();
        assert_eq!(state(&r).await, "BLOCKED");
        sqlx::query("UPDATE repair_jobs SET due=0")
            .execute(r.pool())
            .await
            .unwrap();
        let retry = r.claim_repair().await.unwrap().unwrap();
        assert_eq!(retry.attempts, 3);
        sqlx::query("UPDATE files SET state='DELETED'")
            .execute(r.pool())
            .await
            .unwrap();
        r.finish_repair(&retry, RecoveryPolicy::default(), None)
            .await
            .unwrap();
        assert_eq!(state(&r).await, "CANCELLED");
    }
    #[tokio::test]
    async fn cancellation_before_dispatch_versus_after_dispatch() {
        for dispatched in [false, true] {
            let (_d, r, p) = fixture().await;
            let c = r.claim_repair().await.unwrap().unwrap();
            let a = r.reserve(c.owner, p, 1, 60).await.unwrap().pop().unwrap();
            if dispatched {
                r.transition(&a, "WRITING").await.unwrap();
            }
            r.reconcile_on_startup().await.unwrap();
            let result:(String,i64)=sqlx::query_as("SELECT state,allocatable_bytes FROM capacity_reservations JOIN node_health USING(node_id)").fetch_one(r.pool()).await.unwrap();
            assert_eq!(
                result,
                if dispatched {
                    ("UNCERTAIN".into(), 0)
                } else {
                    ("RELEASED".into(), 100)
                }
            );
            assert!(r.transition(&a, "CONFIRMED").await.is_err());
        }
    }
    #[tokio::test]
    async fn confirmation_survives_interrupted_job_and_insufficient_rf() {
        let (_d, r, _) = fixture().await;
        let p = generation(&r, 2).await;
        sqlx::query("UPDATE repair_jobs SET priority=0 WHERE generation_id=?")
            .bind(p.id.to_string())
            .execute(r.pool())
            .await
            .unwrap();
        let c = r.claim_repair().await.unwrap().unwrap();
        assert_eq!(c.g, p.id.to_string());
        let a = r.reserve(c.owner, p, 1, 60).await.unwrap().pop().unwrap();
        r.transition(&a, "WRITING").await.unwrap();
        r.transition(&a, "CONFIRMED").await.unwrap();
        r.reconcile_on_startup().await.unwrap();
        let retry = r.claim_repair().await.unwrap().unwrap();
        assert_eq!(retry.g, c.g);
        r.finish_repair(&retry, RecoveryPolicy::default(), None)
            .await
            .unwrap();
        assert_eq!(state(&r).await, "RETRY_WAIT");
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM durable_replicas")
                .fetch_one(r.pool())
                .await
                .unwrap(),
            1
        );
    }
    #[tokio::test]
    async fn foreground_and_repair_contend_for_same_debit() {
        let (_d, r, p) = fixture().await;
        let c = r.claim_repair().await.unwrap().unwrap();
        let u = UploadId::new();
        r.begin_upload(u, 1, "test", None, None, None)
            .await
            .unwrap();
        let other = generation(&r, 1).await;
        let (a, b) = tokio::join!(r.reserve(c.owner, p, 1, 60), r.reserve(u, other, 1, 60));
        assert_ne!(a.is_ok(), b.is_ok());
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT sum(bytes) FROM capacity_reservations")
                .fetch_one(r.pool())
                .await
                .unwrap(),
            100
        );
    }
}
