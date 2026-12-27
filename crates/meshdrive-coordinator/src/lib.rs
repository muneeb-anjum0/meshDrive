//! Authoritative MeshDrive Coordinator library.
//!
//! Provides durable SQLite metadata persistence, persistent chunk deduplication,
//! streaming upload/download orchestration, startup reconciliation, and the `/api/v1/`
//! REST API over Phase 2's local immutable payload store.

pub mod api;
pub mod auth;
pub mod cluster;
pub mod config;
pub mod error;
pub mod lock;
pub mod metadata;
pub mod services;
pub mod startup;
pub mod storage;

pub use config::CoordinatorConfig;
pub use error::CoordinatorError;
pub use startup::CoordinatorRuntime;

pub mod crypto;
mod recovery_api;
pub mod replication;
