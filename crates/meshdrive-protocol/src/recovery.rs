//! Authenticated recovery observations. Counts are point-in-time snapshots.
use serde::{Deserialize, Serialize};
/// Repair job, timestamps in Unix seconds.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct Job {
    /// Job id.
    pub job_id: i64,
    /// Generation id.
    pub generation_id: String,
    /// State.
    pub state: String,
    /// Priority.
    pub priority: i64,
    /// Reason.
    pub reason: String,
    /// Attempts.
    pub attempts: i64,
    /// Created.
    pub created: i64,
    /// Due.
    pub due: i64,
    /// Finished.
    pub finished: Option<i64>,
    /// Last error.
    pub last_error: Option<String>,
}
/// Protection of one generation.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct Report {
    /// Generation id.
    pub generation_id: String,
    /// Rf.
    pub rf: i64,
    /// Receipts.
    pub receipts: i64,
    /// Structural.
    pub structural: i64,
    /// Available.
    pub available: i64,
    /// Verified.
    pub verified: i64,
    /// Prolonged.
    pub prolonged: i64,
    /// Bad.
    pub bad: i64,
    /// Draining.
    pub draining: i64,
    /// Readable.
    pub readable: i64,
    /// Invalid.
    pub invalid: i64,
    /// Unknown.
    pub unknown: i64,
    /// Health.
    pub health: String,
    /// Blocked.
    pub blocked: bool,
}
/// Orphan classification, never deletion authority.
#[derive(Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "sqlx", derive(sqlx::FromRow))]
pub struct Candidate {
    /// Cursor.
    pub cursor: i64,
    /// Generation id.
    pub generation_id: String,
    /// Node id.
    pub node_id: String,
    /// Classification.
    pub classification: String,
}
/// Node intent and current retirement gates.
#[derive(Debug, Serialize, Deserialize)]
pub struct Drain {
    /// Intent.
    pub intent: String,
    /// Remaining.
    pub remaining: i64,
    /// Outstanding.
    pub outstanding: i64,
    /// Affected.
    pub affected: i64,
    /// Blocked.
    pub blocked: i64,
    /// Capacity blocked.
    pub capacity_blocked: i64,
    /// Safe to retire.
    pub safe_to_retire: bool,
}

/// Snapshot of the latest recorded repair attempt.
#[derive(Debug, Serialize, Deserialize)]
pub struct JobDetail {
    /// Durable job.
    #[serde(flatten)]
    pub job: Job,
    /// Selected source if recorded.
    pub source: Option<meshdrive_core::NodeId>,
    /// Last reservation target if recorded.
    pub destination: Option<meshdrive_core::NodeId>,
}
