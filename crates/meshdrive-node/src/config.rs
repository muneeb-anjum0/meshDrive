//! Typed storage-node configuration and Phase 4 development validation.

use std::net::SocketAddr;
use std::path::PathBuf;

use meshdrive_core::{ByteCount, LogLevel, NodeId, SecretString, config::DEFAULT_CHUNK_SIZE_BYTES};
use serde::Deserialize;

use crate::error::NodeError;

/// Default node quota: 1 GiB.
pub const DEFAULT_NODE_QUOTA_BYTES: u64 = 1024 * 1024 * 1024;
/// Default filesystem safety reserve: 64 MiB.
pub const DEFAULT_FS_SAFETY_RESERVE_BYTES: u64 = 64 * 1024 * 1024;
/// Default max payload size: 4 MiB + 4 KiB envelope headroom.
pub const DEFAULT_MAX_PAYLOAD_BYTES: u64 = DEFAULT_CHUNK_SIZE_BYTES + 4096;
/// Default max concurrent writes.
pub const DEFAULT_MAX_CONCURRENT_WRITES: usize = 4;
/// Default max concurrent reads.
pub const DEFAULT_MAX_CONCURRENT_READS: usize = 8;
/// Default max blocking tasks.
pub const DEFAULT_MAX_BLOCKING_TASKS: usize = 4;
/// Default request idle timeout in seconds.
pub const DEFAULT_REQUEST_IDLE_TIMEOUT_SECS: u64 = 30;
/// Maximum request idle timeout in seconds (24 hours).
pub const MAX_REQUEST_IDLE_TIMEOUT_SECS: u64 = 86_400;
/// Default graceful shutdown timeout in seconds.
pub const DEFAULT_SHUTDOWN_GRACE_SECS: u64 = 10;

/// Configuration for `meshdrive-node`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeConfig {
    /// Directory for `node.id`, `node.lock`, and `node.verifier`.
    pub state_dir: PathBuf,
    /// Directory for immutable physical chunk payloads (`LocalPayloadStore`).
    pub storage_root: PathBuf,
    /// HTTP bind address (loopback required unless `allow_docker_network_bind = true`).
    #[serde(default = "default_bind_addr")]
    pub bind_addr: SocketAddr,
    /// Explicit development-mode activation flag (required in Phase 4).
    #[serde(default)]
    pub development_mode: bool,
    /// Service TLS identity. Required outside explicit plaintext development.
    pub tls: Option<meshdrive_protocol::tls::Identity>,

    /// Allows binding to non-loopback container interfaces inside isolated Docker networks.
    #[serde(default)]
    pub allow_docker_network_bind: bool,
    /// Permit the configured private IPv4 listener in authenticated mode.
    #[serde(default)]
    pub private_lan: bool,
    /// Human-readable node name.
    #[serde(default = "default_node_name")]
    pub node_name: String,
    /// Optional expected `NodeId` to verify against persisted identity.
    #[serde(default)]
    pub expected_node_id: Option<NodeId>,
    /// Configured storage quota in bytes.
    #[serde(default = "default_quota_bytes")]
    pub quota_bytes: u64,
    /// Filesystem safety reserve in bytes.
    #[serde(default = "default_fs_reserve")]
    pub filesystem_safety_reserve_bytes: u64,
    /// Maximum accepted payload size in bytes.
    #[serde(default = "default_max_payload_bytes")]
    pub max_payload_bytes: u64,
    /// Maximum concurrent write requests.
    #[serde(default = "default_max_writes")]
    pub max_concurrent_writes: usize,
    /// Maximum concurrent read requests.
    #[serde(default = "default_max_reads")]
    pub max_concurrent_reads: usize,
    /// Maximum concurrent blocking storage tasks.
    #[serde(default = "default_max_blocking")]
    pub max_blocking_tasks: usize,
    /// Request body idle timeout in seconds.
    #[serde(default = "default_idle_timeout")]
    pub request_idle_timeout_secs: u64,
    /// Path to credential verifier file (64-char SHA-256 hex).
    #[serde(default)]
    pub credential_verifier_file: Option<PathBuf>,
    /// Optional raw bearer token (for isolated tests only).
    #[serde(skip)]
    pub credential_token: Option<SecretString>,
    /// Graceful shutdown timeout in seconds.
    #[serde(default = "default_shutdown_grace")]
    pub shutdown_grace_secs: u64,
    /// Structured logging level.
    #[serde(default)]
    pub log_level: LogLevel,
}

fn default_bind_addr() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 9001))
}
fn default_node_name() -> String {
    "meshdrive-node".to_owned()
}
const fn default_quota_bytes() -> u64 {
    DEFAULT_NODE_QUOTA_BYTES
}
const fn default_fs_reserve() -> u64 {
    DEFAULT_FS_SAFETY_RESERVE_BYTES
}
const fn default_max_payload_bytes() -> u64 {
    DEFAULT_MAX_PAYLOAD_BYTES
}
const fn default_max_writes() -> usize {
    DEFAULT_MAX_CONCURRENT_WRITES
}
const fn default_max_reads() -> usize {
    DEFAULT_MAX_CONCURRENT_READS
}
const fn default_max_blocking() -> usize {
    DEFAULT_MAX_BLOCKING_TASKS
}
const fn default_idle_timeout() -> u64 {
    DEFAULT_REQUEST_IDLE_TIMEOUT_SECS
}
const fn default_shutdown_grace() -> u64 {
    DEFAULT_SHUTDOWN_GRACE_SECS
}

impl NodeConfig {
    /// Creates a minimal validated development configuration for tests.
    #[must_use]
    pub fn development_defaults(state_dir: PathBuf, storage_root: PathBuf) -> Self {
        Self {
            state_dir,
            storage_root,
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            development_mode: true,
            tls: None,
            allow_docker_network_bind: false,
            private_lan: false,
            node_name: default_node_name(),
            expected_node_id: None,
            quota_bytes: DEFAULT_NODE_QUOTA_BYTES,
            filesystem_safety_reserve_bytes: DEFAULT_FS_SAFETY_RESERVE_BYTES,
            max_payload_bytes: DEFAULT_MAX_PAYLOAD_BYTES,
            max_concurrent_writes: DEFAULT_MAX_CONCURRENT_WRITES,
            max_concurrent_reads: DEFAULT_MAX_CONCURRENT_READS,
            max_blocking_tasks: DEFAULT_MAX_BLOCKING_TASKS,
            request_idle_timeout_secs: DEFAULT_REQUEST_IDLE_TIMEOUT_SECS,
            credential_verifier_file: None,
            credential_token: None,
            shutdown_grace_secs: DEFAULT_SHUTDOWN_GRACE_SECS,
            log_level: LogLevel::Info,
        }
    }

    /// Parses and validates a [`NodeConfig`] from TOML text.
    pub fn from_toml_str(toml_str: &str) -> Result<Self, NodeError> {
        let cfg: Self = toml::from_str(toml_str)
            .map_err(|_| NodeError::InvalidInput("invalid TOML configuration".into()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validates configuration invariants.
    pub fn validate(&self) -> Result<(), NodeError> {
        if self.development_mode == self.tls.is_some()
            || (!self.development_mode
                && (self.credential_token.is_some() || self.credential_verifier_file.is_none()))
        {
            return Err(NodeError::InvalidInput(
                "inconsistent security mode, key or TLS configuration".into(),
            ));
        }
        if self.private_lan
            && (self.development_mode
                || self.allow_docker_network_bind
                || !matches!(self.bind_addr, std::net::SocketAddr::V4(a) if a.ip().is_private() && !matches!(a.port(),0|443)))
        {
            return Err(NodeError::InvalidInput("private_lan requires TLS, Docker binding off and a private IPv4 address with a non-default port".into()));
        }
        if !self.private_lan
            && !self.allow_docker_network_bind
            && !self.bind_addr.ip().is_loopback()
        {
            return Err(NodeError::InvalidInput(
                "non-loopback listener requires explicit private_lan or Docker mode".to_owned(),
            ));
        }
        if self.state_dir.as_os_str().is_empty() || self.storage_root.as_os_str().is_empty() {
            return Err(NodeError::InvalidInput(
                "state_dir and storage_root must be non-empty".to_owned(),
            ));
        }
        if self.node_name.trim().is_empty() || self.node_name.len() > 128 {
            return Err(NodeError::InvalidInput(
                "node_name must be between 1 and 128 characters".to_owned(),
            ));
        }
        if self.max_payload_bytes > meshdrive_core::config::MAX_CHUNK_SIZE_BYTES + 4096
            || self.shutdown_grace_secs == 0
            || self.shutdown_grace_secs > 86400
        {
            return Err(NodeError::InvalidInput(
                "unsupported payload or shutdown limit".into(),
            ));
        }
        if self.quota_bytes == 0 || self.max_payload_bytes == 0 {
            return Err(NodeError::InvalidInput(
                "quota_bytes and max_payload_bytes must be positive".to_owned(),
            ));
        }
        if self.max_concurrent_writes == 0
            || self.max_concurrent_reads == 0
            || self.max_blocking_tasks == 0
        {
            return Err(NodeError::InvalidInput(
                "concurrency limits must be at least 1".to_owned(),
            ));
        }
        if self.request_idle_timeout_secs == 0
            || self.request_idle_timeout_secs > MAX_REQUEST_IDLE_TIMEOUT_SECS
        {
            return Err(NodeError::InvalidInput(format!(
                "request_idle_timeout_secs must be between 1 and {MAX_REQUEST_IDLE_TIMEOUT_SECS}"
            )));
        }
        let _ = ByteCount::new(self.quota_bytes).to_sqlite_i64()?;
        let _ = ByteCount::new(self.max_payload_bytes).to_sqlite_i64()?;
        if self.credential_verifier_file.is_some() == self.credential_token.is_some()
            || self
                .credential_token
                .as_ref()
                .is_some_and(|v| v.expose_secret().trim().is_empty())
        {
            return Err(NodeError::InvalidInput(
                "configure a private credential_verifier_file".to_owned(),
            ));
        }
        Ok(())
    }
}

#[test]
fn private_bind_is_explicit_and_secure() -> Result<(), Box<dyn std::error::Error>> {
    let mut cfg = NodeConfig::development_defaults("state".into(), "store".into());
    cfg.bind_addr = "10.1.2.3:9000".parse()?;
    assert!(cfg.validate().is_err());
    cfg.private_lan = true;
    assert!(cfg.validate().is_err());
    cfg.development_mode = false;
    cfg.credential_verifier_file = Some("verifier".into());
    cfg.tls = Some(meshdrive_protocol::tls::Identity {
        certificate: "cert".into(),
        private_key: "key".into(),
    });
    cfg.validate()?;
    for address in ["0.0.0.0:9000", "192.0.2.1:9000", "10.1.2.3:0", "[::]:9000"] {
        cfg.bind_addr = address.parse()?;
        assert!(cfg.validate().is_err());
    }
    Ok(())
}
