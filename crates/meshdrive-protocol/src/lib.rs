//! Shared wire contracts, protocol versioning, and API error schemas for MeshDrive.

pub mod api;
pub mod error;
pub mod version;

pub use api::{
    FileInspectResponse, FileListResponse, FileMetadata, HealthResponse, ManifestEntrySummary,
    ReadinessResponse, RenameFileRequest, TransferListResponse, UploadStatus, VerificationStatus,
    VerifyFileResponse,
};
pub use error::{ErrorCode, ErrorDetail, ErrorResponse};
pub use version::{CURRENT_PROTOCOL_VERSION, ProtocolVersion};
