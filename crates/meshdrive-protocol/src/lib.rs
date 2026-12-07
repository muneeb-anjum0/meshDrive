//! Shared wire contracts, protocol versioning, and API error schemas for MeshDrive.

pub mod error;
pub mod version;

pub use error::{ErrorCode, ErrorDetail, ErrorResponse};
pub use version::{CURRENT_PROTOCOL_VERSION, ProtocolVersion};
