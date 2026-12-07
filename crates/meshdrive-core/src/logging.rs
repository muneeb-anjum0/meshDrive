//! Structured logging initialization via `tracing`.

use tracing_subscriber::EnvFilter;

use crate::config::LogLevel;

/// Initializes global structured logging with `RUST_LOG` override support.
///
/// Returns `Ok(())` if initialized or if a global subscriber was already set.
pub fn init_logging(default_level: LogLevel) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(default_level.as_filter_str()));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(true)
        .try_init();
}
