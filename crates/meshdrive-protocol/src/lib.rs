//! Shared wire contracts, protocol versioning, and API error schemas for MeshDrive.

pub mod api;
pub mod error;
pub mod node;
pub mod version;

pub use api::{
    FileInspectResponse, FileListResponse, FileMetadata, HealthResponse, ManifestEntrySummary,
    ReadinessResponse, RenameFileRequest, TransferListResponse, UploadStatus, VerificationStatus,
    VerifyFileResponse,
};
pub use error::{ErrorCode, ErrorDetail, ErrorResponse};
pub use node::{
    ClusterSummaryResponse, EnrollNodeRequest, NodeCapacityResponse, NodeHealthResponse,
    NodeIdentityResponse, NodeListResponse, NodeObservedHealth, NodeOperationalIntent,
    NodePayloadVerificationStatus, NodeSummary, PayloadInspectionResponse,
    PayloadVerificationResponse, PayloadVerifyRequest, PayloadWriteResponse,
};
pub use version::{CURRENT_PROTOCOL_VERSION, ProtocolVersion};
pub mod recovery;
pub mod tls;
