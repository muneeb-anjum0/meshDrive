//! Typed coordinator configuration and Phase 3 development-mode validation.

use std::net::SocketAddr;
use std::path::PathBuf;

use meshdrive_core::{
    ByteCount, ChunkSize, CoreError, LogLevel, SecretString, config::DEFAULT_CHUNK_SIZE_BYTES,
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

/// Configuration for the MeshDrive Coordinator service.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoordinatorConfig {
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

impl CoordinatorConfig {
    /// Creates a minimal validated development configuration for a given state and payload directory.
    #[must_use]
    pub fn development_defaults(state_dir: PathBuf, payload_dir: PathBuf) -> Self {
        Self {
            state_dir,
            payload_dir,
            bind_addr: default_bind_addr(),
            development_mode: true,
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
            log_level: LogLevel::Info,
        }
    }

    /// Parses and validates a [`CoordinatorConfig`] from TOML text.
    pub fn from_toml_str(toml_str: &str) -> Result<Self, CoordinatorError> {
        let cfg: Self = toml::from_str(toml_str).map_err(CoreError::from)?;
        cfg.validate(false)?;
        Ok(cfg)
    }

    /// Validates configuration invariants.
    ///
    /// When `allow_small_test_chunks` is `false`, production chunk-size bounds apply.
    pub fn validate(&self, allow_small_test_chunks: bool) -> Result<ChunkSize, CoordinatorError> {
        if !self.development_mode {
            return Err(CoordinatorError::InvalidInput(
                "Phase 3 stores unencrypted development payloads; `development_mode = true` must be explicitly enabled".to_owned(),
            ));
        }
        if !self.bind_addr.ip().is_loopback() {
            return Err(CoordinatorError::InvalidInput(
                "Phase 3 development mode must bind to a loopback address (e.g., 127.0.0.1)"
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
