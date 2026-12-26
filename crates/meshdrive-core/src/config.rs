//! Foundational configuration primitives and secret-redacting wrappers.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::replication::ReplicationFactor;

/// Default fixed chunk size: 4 MiB.
pub const DEFAULT_CHUNK_SIZE_BYTES: u64 = 4 * 1024 * 1024;
/// Minimum configurable chunk size: 64 KiB.
pub const MIN_CHUNK_SIZE_BYTES: u64 = 64 * 1024;
/// Maximum configurable chunk size: 64 MiB.
pub const MAX_CHUNK_SIZE_BYTES: u64 = 64 * 1024 * 1024;

/// A secret string wrapper that never exposes its contents via `Debug` or `Display`.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct SecretString(String);

impl Drop for SecretString {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.0);
    }
}

impl SecretString {
    /// Wraps a secret string.
    #[must_use]
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    /// Returns the underlying secret slice for authorized callers.
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Supported structured logging levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    /// Very verbose trace diagnostics.
    Trace,
    /// Debug diagnostics.
    Debug,
    /// Standard operational logging (default).
    #[default]
    Info,
    /// Recoverable warnings.
    Warn,
    /// Errors requiring attention.
    Error,
}

impl LogLevel {
    /// Returns the `tracing` filter directive string.
    #[must_use]
    pub const fn as_filter_str(self) -> &'static str {
        match self {
            Self::Trace => "trace",
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

/// Foundational cluster settings validated on load.
///
/// Unknown fields are rejected (`deny_unknown_fields`) to catch configuration typos early.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FoundationConfig {
    /// Default replication factor for newly uploaded files.
    #[serde(default)]
    pub default_replication_factor: ReplicationFactor,

    /// Fixed chunk size in bytes (must be within `64 KiB ..= 64 MiB`).
    #[serde(default = "default_chunk_size")]
    pub chunk_size_bytes: u64,

    /// Structured logging verbosity.
    #[serde(default)]
    pub log_level: LogLevel,
}

const fn default_chunk_size() -> u64 {
    DEFAULT_CHUNK_SIZE_BYTES
}

impl Default for FoundationConfig {
    fn default() -> Self {
        Self {
            default_replication_factor: ReplicationFactor::default(),
            chunk_size_bytes: DEFAULT_CHUNK_SIZE_BYTES,
            log_level: LogLevel::default(),
        }
    }
}

impl FoundationConfig {
    /// Parses and validates a [`FoundationConfig`] from TOML text.
    pub fn from_toml_str(input: &str) -> Result<Self, CoreError> {
        let cfg: Self = toml::from_str(input)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validates all configuration invariants.
    pub fn validate(&self) -> Result<(), CoreError> {
        if self.chunk_size_bytes < MIN_CHUNK_SIZE_BYTES
            || self.chunk_size_bytes > MAX_CHUNK_SIZE_BYTES
        {
            return Err(CoreError::InvalidConfig {
                reason: format!(
                    "chunk_size_bytes ({}) must be between {MIN_CHUNK_SIZE_BYTES} and {MAX_CHUNK_SIZE_BYTES}",
                    self.chunk_size_bytes
                ),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn parses_defaults_and_valid_toml() {
        let cfg = FoundationConfig::from_toml_str("").unwrap();
        assert_eq!(cfg, FoundationConfig::default());

        let custom = FoundationConfig::from_toml_str(
            "default_replication_factor = 3\nchunk_size_bytes = 1048576\nlog_level = \"debug\"\n",
        )
        .unwrap();
        assert_eq!(custom.default_replication_factor.get(), 3);
        assert_eq!(custom.chunk_size_bytes, 1_048_576);
        assert_eq!(custom.log_level, LogLevel::Debug);
    }

    #[test]
    fn rejects_unknown_fields_and_out_of_range_values() {
        assert!(FoundationConfig::from_toml_str("unknown_key = 123\n").is_err());
        assert!(FoundationConfig::from_toml_str("chunk_size_bytes = 1024\n").is_err());
        assert!(FoundationConfig::from_toml_str("default_replication_factor = 0\n").is_err());
    }

    #[test]
    fn secret_string_redacts_debug_and_display() {
        let secret = SecretString::new("super-secret-token-123");
        assert_eq!(format!("{secret}"), "[REDACTED]");
        assert_eq!(format!("{secret:?}"), "[REDACTED]");
        assert_eq!(secret.expose_secret(), "super-secret-token-123");
    }
}
