//! Typed coordinator configuration and Phase 3 development-mode validation.

use std::net::SocketAddr;
use std::path::PathBuf;

use meshdrive_core::{
    ByteCount, ChunkSize, LogLevel, SecretString, config::DEFAULT_CHUNK_SIZE_BYTES,
};
use serde::Deserialize;

use crate::error::CoordinatorError;

/// Default maximum upload size: 512 MiB.
pub const DEFAULT_MAX_UPLOAD_BYTES: u64 = 512 * 1024 * 1024;
/// Default maximum concurrent uploads.
pub const DEFAULT_MAX_CONCURRENT_UPLOADS: usize = 4;
/// Default maximum concurrent downloads.
pub const DEFAULT_MAX_CONCURRENT_DOWNLOADS: usize = 8;
/// Default maximum concurrent blocking storage tasks.
pub const DEFAULT_MAX_BLOCKING_TASKS: usize = 4;
/// Default SQLite busy timeout in milliseconds.
pub const DEFAULT_SQLITE_BUSY_TIMEOUT_MS: u64 = 5_000;
/// Default SQLite connection pool size.
pub const DEFAULT_DB_MAX_CONNECTIONS: u32 = 8;
/// Default creation claim lease duration in seconds.
pub const DEFAULT_CLAIM_LEASE_SECS: i64 = 300;
/// Default graceful shutdown timeout in seconds.
pub const DEFAULT_SHUTDOWN_GRACE_SECS: u64 = 10;
/// Default upload body idle timeout in seconds.
pub const DEFAULT_UPLOAD_IDLE_TIMEOUT_SECS: u64 = 30;
/// Maximum allowed upload body idle timeout in seconds (24 hours).
pub const MAX_UPLOAD_IDLE_TIMEOUT_SECS: u64 = 86_400;
/// Default node health polling interval in seconds.
pub const DEFAULT_HEALTH_POLL_INTERVAL_SECS: u64 = 5;
/// Default consecutive health failures before marking a node `OFFLINE`.
pub const DEFAULT_HEALTH_FAILURE_THRESHOLD: u32 = 3;
/// Default outbound remote node HTTP request timeout in seconds.
pub const DEFAULT_REMOTE_REQUEST_TIMEOUT_SECS: u64 = 15;
/// Default health observation staleness threshold in seconds.
pub const DEFAULT_HEALTH_STALE_AFTER_SECS: u64 = 30;

/// Coordinator storage operating mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageMode {
    /// Phase 2/3 single-node local `LocalPayloadStore`.
    #[default]
    LocalDevelopment,
    /// Phase 4 distributed storage nodes over `/internal/v1/`.
    RemoteCluster,
}

impl StorageMode {
    /// Returns the canonical SQLite string representation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LocalDevelopment => "local_development",
            Self::RemoteCluster => "remote_cluster",
        }
    }
}

/// Configuration for the MeshDrive Coordinator service.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoordinatorConfig {
    /// Optional same-origin HTTPS console.
    pub web: Option<WebConfig>,
    /// Automated secure remote maintenance.
    #[serde(default)]
    pub recovery: RecoveryPolicy,
    /// Directory for SQLite metadata, `coordinator.lock`, and `admin.token`.
    pub state_dir: PathBuf,
    /// Directory for local immutable payload storage.
    pub payload_dir: PathBuf,
    /// Loopback HTTP bind address (e.g., `127.0.0.1:8080`).
    #[serde(default = "default_bind_addr")]
    pub bind_addr: SocketAddr,
    /// Explicit development-mode activation flag (required in Phase 3 since payloads are unencrypted).
    #[serde(default)]
    pub development_mode: bool,
    /// Service TLS identity. Required outside explicit plaintext development.
    pub tls: Option<meshdrive_protocol::tls::Identity>,
    /// Binary cluster key path, never a literal key.
    pub master_key_file: Option<PathBuf>,
    /// Explicit private CA for storage services.
    pub node_ca_file: Option<PathBuf>,

    /// Fixed chunk size in bytes.
    #[serde(default = "default_chunk_size")]
    pub chunk_size_bytes: u64,
    /// Optional explicit admin bearer token (primarily for isolated tests; otherwise loaded/generated in `state_dir`).
    #[serde(default)]
    pub admin_token: Option<SecretString>,
    /// Maximum upload size in bytes.
    #[serde(default = "default_max_upload_bytes")]
    pub max_upload_bytes: u64,
    /// Maximum concurrent uploads.
    #[serde(default = "default_max_concurrent_uploads")]
    pub max_concurrent_uploads: usize,
    /// Maximum concurrent downloads.
    #[serde(default = "default_max_concurrent_downloads")]
    pub max_concurrent_downloads: usize,
    /// Maximum concurrent blocking storage tasks.
    #[serde(default = "default_max_blocking_tasks")]
    pub max_blocking_tasks: usize,
    /// SQLite busy timeout in milliseconds.
    #[serde(default = "default_busy_timeout_ms")]
    pub sqlite_busy_timeout_ms: u64,
    /// SQLite connection pool size.
    #[serde(default = "default_db_max_connections")]
    pub db_max_connections: u32,
    /// Creation claim lease duration in seconds.
    #[serde(default = "default_claim_lease_secs")]
    pub claim_lease_secs: i64,
    /// Graceful shutdown grace period in seconds.
    #[serde(default = "default_shutdown_grace_secs")]
    pub shutdown_grace_secs: u64,
    /// Upload body idle timeout in seconds (resets only on non-empty body progress).
    #[serde(default = "default_upload_idle_timeout_secs")]
    pub upload_idle_timeout_secs: u64,
    /// Storage operating mode (`local_development` or `remote_cluster`).
    #[serde(default)]
    pub storage_mode: StorageMode,
    /// Defaults to two remotely and one locally.
    #[serde(default)]
    pub default_replication_factor: Option<meshdrive_core::ReplicationFactor>,
    /// Allows binding to non-loopback container interfaces inside isolated Docker networks.
    #[serde(default)]
    pub allow_docker_network_bind: bool,
    /// Exact RFC 1918 HTTPS destinations. Empty unless explicitly provisioned.
    #[serde(default)]
    pub lan_node_endpoints: Vec<std::net::SocketAddrV4>,
    /// Allows enrolling storage-node endpoints using Docker service hostnames.
    #[serde(default)]
    pub allow_docker_node_endpoints: bool,
    /// Interval in seconds between background node health polls.
    #[serde(default = "default_health_poll_interval_secs")]
    pub health_poll_interval_secs: u64,
    /// Consecutive failed health polls before transitioning `UNREACHABLE` -> `OFFLINE`.
    #[serde(default = "default_health_failure_threshold")]
    pub health_failure_threshold: u32,
    /// Outbound HTTP request timeout in seconds for storage-node calls.
    #[serde(default = "default_remote_request_timeout_secs")]
    pub remote_request_timeout_secs: u64,
    /// Maximum age in seconds before a node's health observation is considered stale.
    #[serde(default = "default_health_stale_after_secs")]
    pub health_stale_after_secs: u64,
    /// Structured logging level.
    #[serde(default)]
    pub log_level: LogLevel,
}

fn default_bind_addr() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 8080))
}
const fn default_chunk_size() -> u64 {
    DEFAULT_CHUNK_SIZE_BYTES
}
const fn default_max_upload_bytes() -> u64 {
    DEFAULT_MAX_UPLOAD_BYTES
}
const fn default_max_concurrent_uploads() -> usize {
    DEFAULT_MAX_CONCURRENT_UPLOADS
}
const fn default_max_concurrent_downloads() -> usize {
    DEFAULT_MAX_CONCURRENT_DOWNLOADS
}
const fn default_max_blocking_tasks() -> usize {
    DEFAULT_MAX_BLOCKING_TASKS
}
const fn default_busy_timeout_ms() -> u64 {
    DEFAULT_SQLITE_BUSY_TIMEOUT_MS
}
const fn default_db_max_connections() -> u32 {
    DEFAULT_DB_MAX_CONNECTIONS
}
const fn default_claim_lease_secs() -> i64 {
    DEFAULT_CLAIM_LEASE_SECS
}
const fn default_shutdown_grace_secs() -> u64 {
    DEFAULT_SHUTDOWN_GRACE_SECS
}
const fn default_upload_idle_timeout_secs() -> u64 {
    DEFAULT_UPLOAD_IDLE_TIMEOUT_SECS
}
const fn default_health_poll_interval_secs() -> u64 {
    DEFAULT_HEALTH_POLL_INTERVAL_SECS
}
const fn default_health_failure_threshold() -> u32 {
    DEFAULT_HEALTH_FAILURE_THRESHOLD
}
const fn default_remote_request_timeout_secs() -> u64 {
    DEFAULT_REMOTE_REQUEST_TIMEOUT_SECS
}
const fn default_health_stale_after_secs() -> u64 {
    DEFAULT_HEALTH_STALE_AFTER_SECS
}

impl CoordinatorConfig {
    /// Creates a minimal validated development configuration for a given state and payload directory.
    #[must_use]
    pub fn development_defaults(state_dir: PathBuf, payload_dir: PathBuf) -> Self {
        Self {
            web: None,
            state_dir,
            payload_dir,
            bind_addr: default_bind_addr(),
            development_mode: true,
            tls: None,
            master_key_file: None,
            node_ca_file: None,
            chunk_size_bytes: DEFAULT_CHUNK_SIZE_BYTES,
            admin_token: None,
            max_upload_bytes: DEFAULT_MAX_UPLOAD_BYTES,
            max_concurrent_uploads: DEFAULT_MAX_CONCURRENT_UPLOADS,
            max_concurrent_downloads: DEFAULT_MAX_CONCURRENT_DOWNLOADS,
            max_blocking_tasks: DEFAULT_MAX_BLOCKING_TASKS,
            sqlite_busy_timeout_ms: DEFAULT_SQLITE_BUSY_TIMEOUT_MS,
            db_max_connections: DEFAULT_DB_MAX_CONNECTIONS,
            claim_lease_secs: DEFAULT_CLAIM_LEASE_SECS,
            shutdown_grace_secs: DEFAULT_SHUTDOWN_GRACE_SECS,
            upload_idle_timeout_secs: DEFAULT_UPLOAD_IDLE_TIMEOUT_SECS,
            storage_mode: StorageMode::LocalDevelopment,
            default_replication_factor: None,
            allow_docker_network_bind: false,
            allow_docker_node_endpoints: false,
            lan_node_endpoints: Vec::new(),
            health_poll_interval_secs: DEFAULT_HEALTH_POLL_INTERVAL_SECS,
            health_failure_threshold: DEFAULT_HEALTH_FAILURE_THRESHOLD,
            remote_request_timeout_secs: DEFAULT_REMOTE_REQUEST_TIMEOUT_SECS,
            recovery: RecoveryPolicy::default(),
            health_stale_after_secs: DEFAULT_HEALTH_STALE_AFTER_SECS,
            log_level: LogLevel::Info,
        }
    }

    /// Parses and validates a [`CoordinatorConfig`] from TOML text.
    pub fn from_toml_str(toml_str: &str) -> Result<Self, CoordinatorError> {
        let cfg: Self = toml::from_str(toml_str)
            .map_err(|_| CoordinatorError::InvalidInput("invalid TOML configuration".into()))?;
        cfg.validate(false)?;
        Ok(cfg)
    }

    /// Validates configuration invariants.
    ///
    /// When `allow_small_test_chunks` is `false`, production chunk-size bounds apply.
    pub fn validate(&self, allow_small_test_chunks: bool) -> Result<ChunkSize, CoordinatorError> {
        self.recovery.validate()?;
        if self.storage_mode == StorageMode::LocalDevelopment
            && self
                .default_replication_factor
                .is_some_and(|r| r.get() != 1)
        {
            return Err(CoordinatorError::InvalidInput(
                "local storage requires RF1".into(),
            ));
        }
        if self.development_mode == self.tls.is_some()
            || self.development_mode == self.master_key_file.is_some()
            || self.development_mode == self.node_ca_file.is_some()
            || (!self.development_mode
                && (self.storage_mode != StorageMode::RemoteCluster || self.admin_token.is_some()))
        {
            return Err(CoordinatorError::InvalidInput(
                "inconsistent security mode, key or TLS configuration".into(),
            ));
        }
        if !self.lan_node_endpoints.is_empty()
            && (self.development_mode
                || self.allow_docker_node_endpoints
                || self
                    .lan_node_endpoints
                    .iter()
                    .any(|a| !a.ip().is_private() || matches!(a.port(), 0 | 443)))
        {
            return Err(CoordinatorError::InvalidInput("lan_node_endpoints requires secure mode, Docker names disabled and private IPv4 addresses with explicit non-default ports".into()));
        }
        if !self.allow_docker_network_bind && !self.bind_addr.ip().is_loopback() {
            return Err(CoordinatorError::InvalidInput(
                "coordinator bind_addr must be loopback unless allow_docker_network_bind = true"
                    .to_owned(),
            ));
        }
        if self.state_dir.as_os_str().is_empty() || self.payload_dir.as_os_str().is_empty() {
            return Err(CoordinatorError::InvalidInput(
                "state_dir and payload_dir must be non-empty".to_owned(),
            ));
        }
        if self.max_concurrent_uploads == 0
            || self.max_concurrent_downloads == 0
            || self.max_blocking_tasks == 0
            || self.db_max_connections == 0
        {
            return Err(CoordinatorError::InvalidInput(
                "concurrency and pool limits must be at least 1".to_owned(),
            ));
        }
        if self.claim_lease_secs <= 0 {
            return Err(CoordinatorError::InvalidInput(
                "claim_lease_secs must be positive".to_owned(),
            ));
        }
        if self.upload_idle_timeout_secs == 0
            || self.upload_idle_timeout_secs > MAX_UPLOAD_IDLE_TIMEOUT_SECS
        {
            return Err(CoordinatorError::InvalidInput(format!(
                "upload_idle_timeout_secs must be between 1 and {MAX_UPLOAD_IDLE_TIMEOUT_SECS}"
            )));
        }
        if self.health_poll_interval_secs == 0
            || [
                self.health_poll_interval_secs,
                self.health_stale_after_secs,
                self.remote_request_timeout_secs,
                self.shutdown_grace_secs,
            ]
            .iter()
            .any(|v| *v > 86400)
            || self.health_failure_threshold == 0
            || self.remote_request_timeout_secs == 0
            || self.health_stale_after_secs == 0
        {
            return Err(CoordinatorError::InvalidInput(
                "health and remote timeout settings must be positive".to_owned(),
            ));
        }
        let _ = ByteCount::new(self.max_upload_bytes).to_sqlite_i64()?;
        if let Some(tok) = &self.admin_token
            && tok.expose_secret().trim().is_empty()
        {
            return Err(CoordinatorError::InvalidInput(
                "admin_token cannot be empty".to_owned(),
            ));
        }

        let chunk_size = if allow_small_test_chunks {
            ChunkSize::for_testing(usize::try_from(self.chunk_size_bytes).map_err(|_| {
                CoordinatorError::InvalidInput("chunk_size_bytes exceeds usize".to_owned())
            })?)?
        } else {
            ChunkSize::new(self.chunk_size_bytes)?
        };
        Ok(chunk_size)
    }
}

/// Bounded secure-cluster maintenance policy, all times in seconds.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RecoveryPolicy {
    /// Continuous outage before automatic replacement.
    pub outage_grace: u64,
    /// Delay between recovery scans.
    pub interval: u64,
    /// Delay between scrub batches.
    pub scrub_interval: u64,
    /// Maximum concurrent repair generations.
    pub workers: usize,
    /// Maximum concurrent scrub generations.
    pub scrub_workers: usize,
    /// Initial retry delay.
    pub retry: u64,
    /// Maximum retry delay.
    pub retry_max: u64,
}
impl Default for RecoveryPolicy {
    fn default() -> Self {
        Self {
            outage_grace: 300,
            interval: 5,
            scrub_interval: 60,
            workers: 1,
            scrub_workers: 1,
            retry: 10,
            retry_max: 3600,
        }
    }
}
impl RecoveryPolicy {
    fn validate(self) -> Result<(), CoordinatorError> {
        if !(1..=4).contains(&self.workers)
            || !(1..=4).contains(&self.scrub_workers)
            || self.retry > self.retry_max
            || self.outage_grace > 604800
            || [
                self.interval,
                self.scrub_interval,
                self.retry,
                self.retry_max,
            ]
            .iter()
            .any(|v| !(1..=86400).contains(v))
        {
            return Err(CoordinatorError::InvalidInput(
                "invalid recovery policy".into(),
            ));
        }
        Ok(())
    }
}

/// Operator-owned Vite output and canonical browser origin.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebConfig {
    /// Absolute directory containing index.html and assets/.
    pub root: PathBuf,
    /// HTTPS origin without a trailing slash.
    pub origin: String,
    /// Optional idle timeout. Defaults to 15 minutes.
    pub idle_seconds: Option<u64>,
}
