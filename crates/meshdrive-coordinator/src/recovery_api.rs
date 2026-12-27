//! Authenticated, bounded maintenance operations. Never expose ledger secrets.
use crate::{
    CoordinatorError as Error,
    api::{AppState, req_id_from},
    metadata::MetadataRepository,
    replication::recovery::evaluate,
};
use axum::{
    Json, Router,
    extract::{Path, Query, Request, State},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use meshdrive_core::{ChunkGenerationId, NodeId};
use meshdrive_protocol::node::RecoverySummary;
use meshdrive_protocol::recovery::{Candidate, Drain, Job, JobDetail, Report};
use serde::{Deserialize, Serialize};
use sqlx::Row;

pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/repairs", get(jobs))
        .route("/repairs/{id}", get(job))
        .route("/orphans", get(orphans))
        .route(
            "/generations/{id}/protection",
            get(protection).post(protection),
        )
        .route("/nodes/{id}/drain", get(drain).post(drain).delete(drain))
        .route("/nodes/{id}/retire", post(drain))
}
fn respond<T: Serialize>(req: &Request, r: Result<T, Error>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => e.into_response_with_id(&req_id_from(req)),
    }
}
fn secure(s: &AppState) -> Result<&MetadataRepository, Error> {
    if s.services.cipher.is_none() {
        return Err(Error::Conflict("secure remote cluster required".into()));
    }
    Ok(&s.services.repo)
}

impl MetadataRepository {
    pub(crate) async fn recovery_summary(&self) -> Result<RecoverySummary, Error> {
        let r = sqlx::query(
            "SELECT count(*) FILTER(WHERE state='PENDING'),count(*) FILTER(WHERE state='RUNNING'),count(*) FILTER(WHERE state='RETRY_WAIT'),count(*) FILTER(WHERE state='BLOCKED'),count(*) FILTER(WHERE state='COMPLETED'),
 (SELECT count(*) FROM storage_nodes WHERE operational_intent='DRAINING'),
 (SELECT count(*) FROM protection WHERE available<rf),
 (SELECT count(*) FROM protection WHERE verified>rf AND rf>0),
 (SELECT coalesce(sum(bytes),0) FROM repair_attempts JOIN capacity_reservations USING(upload_id) WHERE state IN ('RESERVED','WRITING','UNCERTAIN','CONFIRMED')),
 (SELECT last_scrub FROM recovery_policy),(SELECT checked FROM recovery_policy) FROM repair_jobs",
        ).fetch_one(self.pool()).await?;
        Ok(RecoverySummary {
            pending: r.try_get(0)?,
            running: r.try_get(1)?,
            retry_wait: r.try_get(2)?,
            blocked: r.try_get(3)?,
            completed: r.try_get(4)?,
            draining: r.try_get(5)?,
            degraded: r.try_get(6)?,
            excess: r.try_get(7)?,
            reserved_bytes: r.try_get(8)?,
            last_scrub: r.try_get(9)?,
            checked: r.try_get(10)?,
        })
    }
}

#[derive(Deserialize)]
struct Page {
    after: Option<i64>,
    limit: Option<i64>,
    state: Option<String>,
}
impl Page {
    fn bounds(&self) -> Result<(i64, i64), Error> {
        let (a, n) = (self.after.unwrap_or(0), self.limit.unwrap_or(32));
        if a < 0 || !(1..=100).contains(&n) {
            return Err(Error::InvalidInput("invalid recovery page".into()));
        }
        Ok((a, n))
    }
}

async fn job(State(s): State<AppState>, Path(id): Path<i64>, req: Request) -> Response {
    let result=async {
 let _guard=s.services.tracker.try_enter()?;
 let mut tx=secure(&s)?.pool().begin().await?;
 let job=sqlx::query_as::<_,Job>("SELECT * FROM repair_jobs WHERE job_id=?")
 .bind(id).fetch_optional(&mut *tx).await?.ok_or_else(||Error::NotFound("unknown repair job".into()))?;
 let (source,destination)=sqlx::query_as::<_,(Option<String>,Option<String>)>(
 "SELECT a.source,c.node_id FROM repair_attempts a LEFT JOIN capacity_reservations c USING(upload_id)
 WHERE a.job_id=? ORDER BY a.rowid DESC,c.rowid DESC LIMIT 1")
 .bind(id).fetch_optional(&mut *tx).await?.unwrap_or_default();
 tx.commit().await?;
 Ok(JobDetail{job,source:source.map(|x|x.parse()).transpose()?,destination:destination.map(|x|x.parse()).transpose()?})
 }.await;
    respond(&req, result)
}
async fn jobs(State(s): State<AppState>, Query(q): Query<Page>, req: Request) -> Response {
    let r = async {
        let _guard = s.services.tracker.try_enter()?;
        let (a, n) = q.bounds()?;
        let rows = sqlx::query_as::<_, Job>(
            "SELECT * FROM repair_jobs WHERE job_id>?1 AND (?2 IS NULL OR state=?2)
         ORDER BY job_id LIMIT ?3",
        )
        .bind(a)
        .bind(q.state)
        .bind(n)
        .fetch_all(secure(&s)?.pool())
        .await?;
        Ok(rows)
    }
    .await;
    respond(&req, r)
}

async fn orphans(State(s): State<AppState>, Query(q): Query<Page>, req: Request) -> Response {
    let r = async {
 let _guard = s.services.tracker.try_enter()?;
 let (a,n) = q.bounds()?;
 let rows = sqlx::query_as::<_,Candidate>(
    "SELECT r.rowid cursor,r.generation_id,r.node_id, CASE
 WHEN a.state='RELEASED' THEN 'UNDISPATCHED'
 WHEN r.placement_state='UNCERTAIN' THEN 'UNCERTAIN'
 WHEN EXISTS(SELECT 1 FROM repair_jobs j WHERE j.generation_id=r.generation_id AND j.finished IS NULL) THEN 'REPAIR'
 WHEN r.placement_state='WRITING' OR EXISTS(SELECT 1 FROM upload_chunks x JOIN uploads u USING(upload_id) WHERE x.generation_id=r.generation_id AND u.state IN ('RECEIVING','COMMITTING')) OR EXISTS(SELECT 1 FROM upload_evidence e WHERE e.generation_id=r.generation_id) THEN 'UPLOAD'
 WHEN NOT EXISTS(SELECT 1 FROM protection p WHERE p.generation_id=r.generation_id AND p.rf>0) THEN 'UNREFERENCED'
 WHEN EXISTS(SELECT 1 FROM protection p WHERE p.generation_id=r.generation_id AND p.receipts>p.rf) THEN 'EXCESS_CANDIDATE'
 ELSE 'REFERENCED' END classification
 FROM chunk_replicas r LEFT JOIN capacity_reservations a USING(attempt_id)
 WHERE r.rowid>? ORDER BY r.rowid LIMIT ?",
 ).bind(a).bind(n).fetch_all(secure(&s)?.pool()).await?;
 Ok(rows)
 }.await;
    respond(&req, r)
}

async fn protection(State(s): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    let write = req.method() == axum::http::Method::POST;
    let r = async {
        let _guard = s.services.tracker.try_enter()?;
        let repo = secure(&s)?;
        let g = id.parse::<ChunkGenerationId>()?.to_string();
        let _gate = repo.write_gate.lock().await;
        let mut tx = repo.pool().begin().await?;
        if write {
            evaluate(&mut tx, &g).await?;
            sqlx::query("UPDATE scrub_progress SET scheduled=-1 WHERE generation_id=?")
                .bind(&g)
                .execute(&mut *tx)
                .await?;
        }
        let report = sqlx::query_as::<_, Report>("SELECT p.*,
 CASE WHEN rf=0 THEN 'UNREFERENCED' WHEN verified>=rf THEN 'PROTECTED'
 WHEN readable>0 THEN 'READABLE_DEGRADED'
 WHEN receipts>0 AND invalid=receipts THEN 'NO_INTACT_RECORDED_SOURCE'
 WHEN available=0 THEN 'UNAVAILABLE'
 ELSE 'NO_VERIFIED_SOURCE' END health,
 EXISTS(SELECT 1 FROM repair_jobs j WHERE j.generation_id=p.generation_id AND state='BLOCKED') blocked
 FROM protection p WHERE generation_id=?")
            .bind(g)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| Error::NotFound("unknown active generation".into()))?;
        tx.commit().await?;
        Ok(report)
    }
    .await;
    respond(&req, r)
}

async fn drain(State(s): State<AppState>, Path(id): Path<String>, req: Request) -> Response {
    let action = match *req.method() {
        axum::http::Method::POST if req.uri().path().ends_with("/retire") => {
            Some(("DRAINING", "RETIRED"))
        }
        axum::http::Method::POST => Some(("ACTIVE", "DRAINING")),
        axum::http::Method::DELETE => Some(("DRAINING", "ACTIVE")),
        _ => None,
    };
    let r=async {
        let _guard = s.services.tracker.try_enter()?;
        let repo=secure(&s)?;
        let id=id.parse::<NodeId>()?.to_string();
        let _gate=repo.write_gate.lock().await;
        let mut tx=repo.pool().begin().await?;
        let mut intent:String=sqlx::query_scalar("SELECT operational_intent FROM storage_nodes WHERE node_id=?")
            .bind(&id).fetch_optional(&mut *tx).await?
            .ok_or_else(||Error::NotFound("unknown node".into()))?;
        if let Some((from,to))=action{
            if intent!=from{return Err(Error::Conflict("invalid node transition".into()))}
            sqlx::query("UPDATE storage_nodes SET operational_intent=?,updated_at=? WHERE node_id=?")
                .bind(to).bind(chrono::Utc::now().to_rfc3339()).bind(&id).execute(&mut *tx).await?;
            intent=to.into();
        }
        // Use only subsequent full checks on active peers. A negative
        // observation or a stale peer invalidates a previously safe drain.
        let remaining:i64=sqlx::query_scalar(
            "SELECT count(*) FROM chunk_replicas r JOIN drains d ON d.node_id=r.node_id
             WHERE r.node_id=?1 AND r.placement_state='CONFIRMED' AND
             (SELECT rf FROM protection WHERE generation_id=r.generation_id)>
             (SELECT count(*) FROM durable_replicas a JOIN storage_nodes n USING(node_id)
              JOIN node_health h USING(node_id) CROSS JOIN recovery_policy p
              WHERE a.generation_id=r.generation_id AND n.operational_intent='ACTIVE'
              AND h.observed_health='HEALTHY' AND a.observation='VALID'
              AND unixepoch(h.observed_at) BETWEEN unixepoch()-p.stale AND unixepoch()+1
              AND julianday(a.observed_at)>=d.started
              AND unixepoch(a.observed_at) BETWEEN unixepoch()-max(p.stale,300) AND unixepoch()+1)")
            .bind(&id).fetch_one(&mut *tx).await?;
        let outstanding:i64=sqlx::query_scalar(
            "SELECT count(*) FROM chunk_replicas r LEFT JOIN capacity_reservations a USING(attempt_id)
             WHERE r.node_id=? AND r.placement_state IN ('WRITING','UNCERTAIN') AND coalesce(a.state,'')!='RELEASED'")
            .bind(&id).fetch_one(&mut *tx).await?;
        let (affected,blocked,capacity_blocked)=sqlx::query_as::<_,(i64,i64,i64)>(
        "SELECT count(*),count(j.job_id),count(*) FILTER(WHERE j.last_error='CAPACITY')
        FROM chunk_replicas r JOIN protection p USING(generation_id)
        LEFT JOIN repair_jobs j ON j.generation_id=r.generation_id AND j.state='BLOCKED'
        WHERE r.node_id=? AND r.placement_state='CONFIRMED' AND p.rf>0")
        .bind(&id).fetch_one(&mut *tx).await?;
        let safe=remaining==0&&outstanding==0;
        if matches!(action,Some((_,"RETIRED")))&&!safe{
            return Err(Error::Conflict("drain has unresolved dependencies".into()))
        }
        tx.commit().await?;
        Ok(Drain{affected,blocked,capacity_blocked,safe_to_retire:safe&&intent=="DRAINING",intent,remaining,outstanding})
    }.await;
    respond(&req, r)
}
