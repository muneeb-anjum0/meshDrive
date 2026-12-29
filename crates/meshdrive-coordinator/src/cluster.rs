//! Remote storage-node HTTP client, SSRF endpoint validation, and credential loading.

use std::net::IpAddr;
use std::time::Duration;

use bytes::Bytes;
use meshdrive_core::{
    ByteCount, ChunkGenerationId, NodeId, PayloadDigest, SecretString, hash_payload,
};
use meshdrive_protocol::{
    CURRENT_PROTOCOL_VERSION, NodeCapacityResponse, NodeHealthResponse, NodeIdentityResponse,
    NodePayloadVerificationStatus, PayloadVerificationResponse, PayloadVerifyRequest,
    PayloadWriteResponse,
};
use reqwest::StatusCode;

use crate::error::CoordinatorError;

/// Maximum bounded attempts for idempotent remote node operations.
pub const MAX_REMOTE_ATTEMPTS: usize = 3;

/// Validates a storage-node endpoint URL to prevent SSRF and credential-leakage risks.
pub fn validate_node_endpoint(
    raw_url: &str,
    allow_docker_hostnames: bool,
) -> Result<String, CoordinatorError> {
    endpoint_for(raw_url, allow_docker_hostnames, false, &[])
}
fn endpoint_for(
    raw_url: &str,
    allow_docker_hostnames: bool,
    secure: bool,
    lan: &[std::net::SocketAddrV4],
) -> Result<String, CoordinatorError> {
    let scheme = if secure { "https" } else { "http" };
    let parsed = reqwest::Url::parse(raw_url.trim())
        .map_err(|_| CoordinatorError::InvalidInput("invalid node endpoint URL".to_owned()))?;

    if parsed.scheme() != scheme {
        return Err(CoordinatorError::InvalidInput(
            "endpoint scheme conflicts with security policy".to_owned(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CoordinatorError::InvalidInput(
            "node endpoint URL must not contain embedded credentials".to_owned(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(CoordinatorError::InvalidInput(
            "node endpoint URL must not contain query or fragment".to_owned(),
        ));
    }
    if parsed.path() != "" && parsed.path() != "/" {
        return Err(CoordinatorError::InvalidInput(
            "node endpoint URL must not contain a path".to_owned(),
        ));
    }
    let port = parsed.port().ok_or_else(|| {
        CoordinatorError::InvalidInput("node endpoint URL must specify an explicit port".to_owned())
    })?;
    let host = parsed.host_str().ok_or_else(|| {
        CoordinatorError::InvalidInput("node endpoint URL must specify a host".to_owned())
    })?;

    let host_allowed = if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
        ip.is_loopback()
            || matches!(ip,IpAddr::V4(v4) if secure && v4.is_private() && lan.contains(&std::net::SocketAddrV4::new(v4,port)))
    } else if host.eq_ignore_ascii_case("localhost") {
        true
    } else if allow_docker_hostnames {
        is_valid_docker_service_hostname(host)
    } else {
        false
    };

    if !host_allowed
        || port == 0
        || !raw_url
            .trim_end_matches('/')
            .eq_ignore_ascii_case(&format!("{scheme}://{host}:{port}"))
        || raw_url.ends_with("//")
    {
        return Err(CoordinatorError::InvalidInput(
            "node endpoint is outside the configured network policy".to_owned(),
        ));
    }

    Ok(format!("{scheme}://{host}:{port}"))
}

fn is_valid_docker_service_hostname(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 63
        && !host.contains('.')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Loads an outbound node bearer credential from a local secret file.
pub fn load_outbound_credential(path: &str) -> Result<SecretString, CoordinatorError> {
    crate::auth::read_private_token(std::path::Path::new(path))
}

/// Reusable, redirect-disabled HTTP client for `/internal/v1/` storage-node calls.
#[derive(Clone, Debug)]
pub struct RemoteNodeClient {
    lan: std::sync::Arc<[std::net::SocketAddrV4]>,
    secure: bool,
    client: reqwest::Client,
    max_payload_bytes: u64,
    pub(crate) owner: Option<NodeId>,
}

impl RemoteNodeClient {
    /// Constructs a new [`RemoteNodeClient`] with redirects disabled and no env proxy.
    pub fn new(
        request_timeout: Duration,
        max_payload_bytes: u64,
    ) -> Result<Self, CoordinatorError> {
        Self::configured(None, &[], request_timeout, max_payload_bytes)
    }
    pub(crate) fn endpoint(&self, url: &str, docker: bool) -> Result<String, CoordinatorError> {
        endpoint_for(url, docker, self.secure, &self.lan)
    }
    pub(crate) fn configured(
        ca: Option<&std::path::Path>,
        lan: &[std::net::SocketAddrV4],
        request_timeout: Duration,
        max_payload_bytes: u64,
    ) -> Result<Self, CoordinatorError> {
        let mut builder = reqwest::Client::builder();
        if let Some(path) = ca {
            let invalid = || CoordinatorError::InvalidInput("invalid node CA certificate".into());
            let cert = reqwest::Certificate::from_pem(&std::fs::read(path).map_err(|_| invalid())?)
                .map_err(|_| invalid())?;
            builder = builder
                .https_only(true)
                .tls_built_in_root_certs(false)
                .add_root_certificate(cert)
                .min_tls_version(reqwest::tls::Version::TLS_1_3);
        }
        let client = builder
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(5))
            .timeout(request_timeout)
            .build()
            .map_err(|e| {
                tracing::error!(error = %e, "failed to build RemoteNodeClient");
                CoordinatorError::Internal(
                    "failed to initialize remote node HTTP client".to_owned(),
                )
            })?;
        Ok(Self {
            secure: ca.is_some(),
            lan: lan.into(),
            client,
            max_payload_bytes,
            owner: None,
        })
    }

    fn owner_headers(&self) -> reqwest::header::HeaderMap {
        let mut headers = reqwest::header::HeaderMap::new();
        if let Some(id) = self.owner
            && let Ok(value) = id.to_string().parse()
        {
            headers.insert("x-meshdrive-node-id", value);
        }
        headers
    }

    fn check_owner(&self, response: &reqwest::Response) -> Result<(), CoordinatorError> {
        if let Some(id) = self.owner
            && response
                .headers()
                .get("x-meshdrive-node-id")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<NodeId>().ok())
                != Some(id)
        {
            return Err(CoordinatorError::IntegrityFailure(
                "placement owner mismatch".into(),
            ));
        }
        Ok(())
    }

    pub(crate) async fn check_health(
        &self,
        endpoint: &str,
        token: &SecretString,
        id: NodeId,
    ) -> Result<(), CoordinatorError> {
        let h = self.get_health(endpoint, token).await?;
        if h.node_id != id
            || h.status != "ok"
            || h.protocol_version != CURRENT_PROTOCOL_VERSION.as_u16()
        {
            return Err(CoordinatorError::Conflict("invalid node health".into()));
        }
        Ok(())
    }

    /// Queries `GET /internal/v1/identity` and validates protocol compatibility.
    pub async fn get_identity(
        &self,
        endpoint: &str,
        token: &SecretString,
    ) -> Result<NodeIdentityResponse, CoordinatorError> {
        let url = format!("{endpoint}/internal/v1/identity");
        let resp = self
            .client
            .get(&url)
            .headers(self.owner_headers())
            .bearer_auth(token.expose_secret())
            .send()
            .await
            .map_err(map_reqwest_err)?;

        self.check_owner(&resp)?;
        let status = resp.status();
        if status != StatusCode::OK {
            return Err(map_node_http_status(status, "identity"));
        }
        let body: NodeIdentityResponse = bounded_json(resp).await.map_err(|e| {
            tracing::warn!(error = %e, "invalid identity JSON from node");
            CoordinatorError::ServiceUnavailable("invalid node identity response".to_owned())
        })?;
        if body.protocol_version != CURRENT_PROTOCOL_VERSION.as_u16() {
            return Err(CoordinatorError::Conflict(format!(
                "incompatible node protocol version {}",
                body.protocol_version
            )));
        }
        if !body.supported_payload_formats.iter().any(|fmt| {
            fmt == if self.secure {
                "mdch_xchacha20poly1305_v1"
            } else {
                "development_plaintext_v1"
            }
        }) {
            return Err(CoordinatorError::Conflict(
                "node does not support configured payload format".into(),
            ));
        }
        Ok(body)
    }

    /// Queries `GET /internal/v1/health`.
    pub async fn get_health(
        &self,
        endpoint: &str,
        token: &SecretString,
    ) -> Result<NodeHealthResponse, CoordinatorError> {
        let url = format!("{endpoint}/internal/v1/health");
        let resp = self
            .client
            .get(&url)
            .headers(self.owner_headers())
            .bearer_auth(token.expose_secret())
            .send()
            .await
            .map_err(map_reqwest_err)?;
        self.check_owner(&resp)?;
        let status = resp.status();
        if status != StatusCode::OK {
            return Err(map_node_http_status(status, "health"));
        }
        bounded_json(resp).await.map_err(|_| {
            CoordinatorError::ServiceUnavailable("invalid node health response".to_owned())
        })
    }

    /// Queries `GET /internal/v1/capacity`.
    pub async fn get_capacity(
        &self,
        endpoint: &str,
        token: &SecretString,
    ) -> Result<NodeCapacityResponse, CoordinatorError> {
        let url = format!("{endpoint}/internal/v1/capacity");
        let resp = self
            .client
            .get(&url)
            .headers(self.owner_headers())
            .bearer_auth(token.expose_secret())
            .send()
            .await
            .map_err(map_reqwest_err)?;
        self.check_owner(&resp)?;
        let status = resp.status();
        if status != StatusCode::OK {
            return Err(map_node_http_status(status, "capacity"));
        }
        let cap: NodeCapacityResponse = bounded_json(resp).await?;
        let used = cap
            .managed_payload_bytes
            .as_u64()
            .saturating_add(cap.staging_bytes.as_u64())
            .saturating_add(cap.reserved_bytes.as_u64());
        let available = cap.filesystem_available_bytes.as_u64();
        let quota = cap.configured_quota_bytes.as_u64();
        if quota == 0
            || quota > i64::MAX as u64
            || cap.managed_payload_bytes.as_u64() > i64::MAX as u64
            || available > cap.filesystem_total_bytes.as_u64()
            || cap.allocatable_bytes.as_u64() > available.min(quota.saturating_sub(used))
            || chrono::DateTime::parse_from_rfc3339(&cap.observed_at).is_err()
        {
            return Err(CoordinatorError::IntegrityFailure(
                "invalid capacity observation".into(),
            ));
        }
        Ok(cap)
    }

    /// Publishes an immutable payload to `PUT /internal/v1/chunks/{generation_id}` with
    /// bounded retries and ambiguous-write verification reconciliation.
    pub async fn put_chunk(
        &self,
        endpoint: &str,
        token: &SecretString,
        gen_id: ChunkGenerationId,
        payload_len: ByteCount,
        payload_digest: PayloadDigest,
        payload_bytes: Bytes,
    ) -> Result<bool, CoordinatorError> {
        if payload_len.as_u64() > self.max_payload_bytes
            || payload_len.as_u64() != payload_bytes.len() as u64
            || hash_payload(&payload_bytes) != payload_digest
        {
            return Err(CoordinatorError::InvalidInput(
                "invalid outbound payload".into(),
            ));
        }
        let url = format!("{endpoint}/internal/v1/chunks/{gen_id}");
        let mut last_err = None;

        for attempt in 0..MAX_REMOTE_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(50 * (attempt as u64))).await;
            }
            let send_res = self
                .client
                .put(&url)
                .headers(self.owner_headers())
                .bearer_auth(token.expose_secret())
                .header(reqwest::header::CONTENT_LENGTH, payload_len.as_u64())
                .header("x-meshdrive-payload-digest", payload_digest.to_string())
                .body(payload_bytes.clone())
                .send()
                .await;

            match send_res {
                Ok(resp) => {
                    self.check_owner(&resp)?;
                    let status = resp.status();
                    if status == StatusCode::CREATED || status == StatusCode::OK {
                        let parsed: PayloadWriteResponse = match bounded_json(resp).await {
                            Ok(parsed) => parsed,
                            Err(err) => {
                                // The receipt body can be lost after HTTP headers arrive.
                                if let Ok(ver) = self
                                    .verify_chunk(
                                        endpoint,
                                        token,
                                        gen_id,
                                        payload_len,
                                        payload_digest,
                                    )
                                    .await
                                    && ver.status == NodePayloadVerificationStatus::Valid
                                {
                                    return Ok(false);
                                }
                                return Err(err);
                            }
                        };
                        if parsed.created != (status == StatusCode::CREATED)
                            || parsed.generation_id != gen_id
                            || parsed.payload_length != payload_len
                            || parsed.payload_digest != payload_digest
                        {
                            return Err(CoordinatorError::IntegrityFailure(
                                "node write response metadata mismatch".to_owned(),
                            ));
                        }
                        return Ok(parsed.created);
                    }
                    let err = map_node_http_status(status, "put_chunk");
                    if status == StatusCode::SERVICE_UNAVAILABLE {
                        last_err = Some(err);
                        continue;
                    }
                    return Err(err);
                }
                Err(e) => {
                    // Ambiguous outcome (timeout/connection drop): reconcile via verify_chunk.
                    if let Ok(ver) = self
                        .verify_chunk(endpoint, token, gen_id, payload_len, payload_digest)
                        .await
                        && ver.status == NodePayloadVerificationStatus::Valid
                    {
                        return Ok(false);
                    }
                    last_err = Some(map_reqwest_err(e));
                }
            }
        }

        Err(last_err.unwrap_or_else(|| {
            CoordinatorError::ServiceUnavailable("remote chunk write failed".to_owned())
        }))
    }

    /// Checks existence without treating it as evidence of integrity.
    pub async fn exists(
        &self,
        endpoint: &str,
        token: &SecretString,
        id: ChunkGenerationId,
    ) -> Result<bool, CoordinatorError> {
        let response = self
            .client
            .head(format!("{endpoint}/internal/v1/chunks/{id}"))
            .headers(self.owner_headers())
            .bearer_auth(token.expose_secret())
            .send()
            .await
            .map_err(map_reqwest_err)?;
        self.check_owner(&response)?;
        match response.status() {
            StatusCode::OK => Ok(true),
            StatusCode::NOT_FOUND => Ok(false),
            status => Err(map_node_http_status(status, "head")),
        }
    }
    /// Retrieves and independently verifies an opaque payload from `GET /internal/v1/chunks/{generation_id}`.
    pub async fn get_chunk(
        &self,
        endpoint: &str,
        token: &SecretString,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> Result<Bytes, CoordinatorError> {
        if expected_len.as_u64() > self.max_payload_bytes {
            return Err(CoordinatorError::PayloadTooLarge(
                "expected payload exceeds max_payload_bytes".to_owned(),
            ));
        }

        let url = format!("{endpoint}/internal/v1/chunks/{gen_id}");
        let resp = self
            .client
            .get(&url)
            .headers(self.owner_headers())
            .bearer_auth(token.expose_secret())
            .send()
            .await
            .map_err(map_reqwest_err)?;

        self.check_owner(&resp)?;
        let status = resp.status();
        if status != StatusCode::OK {
            return Err(map_node_http_status(status, "get_chunk"));
        }
        let declared = resp
            .headers()
            .get("x-meshdrive-payload-digest")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<PayloadDigest>().ok())
            .ok_or_else(|| {
                CoordinatorError::IntegrityFailure("invalid node digest header".into())
            })?;
        if declared != expected_digest {
            // A well-formed but contradictory header alone is inconclusive.
            // Ask the pinned node to compare the physical object to our descriptor.
            drop(resp);
            use NodePayloadVerificationStatus::{DigestMismatch, InvalidObject, LengthMismatch};
            let corrupt = self
                .verify_chunk(endpoint, token, gen_id, expected_len, expected_digest)
                .await
                .is_ok_and(|e| matches!(e.status, LengthMismatch | DigestMismatch | InvalidObject));
            return Err(CoordinatorError::IntegrityFailure(
                if corrupt {
                    "remote payload corrupted"
                } else {
                    "invalid node digest header"
                }
                .into(),
            ));
        }
        if let Some(cl) = resp.content_length()
            && cl > self.max_payload_bytes
        {
            return Err(CoordinatorError::PayloadTooLarge(
                "node response exceeded max_payload_bytes".to_owned(),
            ));
        }

        let bytes = bounded_body(resp, expected_len.as_u64().min(self.max_payload_bytes)).await?;
        if ByteCount::new(bytes.len() as u64) != expected_len {
            return Err(CoordinatorError::IntegrityFailure(
                "remote payload length mismatch".to_owned(),
            ));
        }
        if hash_payload(&bytes) != expected_digest {
            return Err(CoordinatorError::IntegrityFailure(
                "remote payload BLAKE3 digest mismatch".to_owned(),
            ));
        }
        Ok(bytes.into())
    }

    /// Calls `POST /internal/v1/chunks/{generation_id}/verify`.
    pub async fn verify_chunk(
        &self,
        endpoint: &str,
        token: &SecretString,
        gen_id: ChunkGenerationId,
        expected_len: ByteCount,
        expected_digest: PayloadDigest,
    ) -> Result<PayloadVerificationResponse, CoordinatorError> {
        let url = format!("{endpoint}/internal/v1/chunks/{gen_id}/verify");
        let req_body = PayloadVerifyRequest {
            expected_length: expected_len,
            expected_digest,
        };
        let resp = self
            .client
            .post(&url)
            .headers(self.owner_headers())
            .bearer_auth(token.expose_secret())
            .json(&req_body)
            .send()
            .await
            .map_err(map_reqwest_err)?;
        self.check_owner(&resp)?;
        let status = resp.status();
        if status != StatusCode::OK {
            return Err(map_node_http_status(status, "verify_chunk"));
        }
        let evidence: PayloadVerificationResponse = bounded_json(resp).await.map_err(|_| {
            CoordinatorError::ServiceUnavailable("invalid verify response from node".to_owned())
        })?;
        if evidence.generation_id != gen_id
            || (evidence.status == NodePayloadVerificationStatus::Valid
                && (evidence.observed_length != Some(expected_len)
                    || evidence.observed_digest != Some(expected_digest)))
        {
            return Err(CoordinatorError::IntegrityFailure(
                "inconsistent verification evidence".into(),
            ));
        }
        Ok(evidence)
    }
}

fn map_reqwest_err(err: reqwest::Error) -> CoordinatorError {
    if err.is_timeout() {
        CoordinatorError::ServiceUnavailable("storage node request timed out".to_owned())
    } else if err.is_redirect() {
        CoordinatorError::InvalidInput("storage node attempted forbidden redirect".to_owned())
    } else {
        CoordinatorError::ServiceUnavailable("storage node unreachable".to_owned())
    }
}

fn map_node_http_status(status: StatusCode, op: &str) -> CoordinatorError {
    match status {
        StatusCode::UNPROCESSABLE_ENTITY => {
            CoordinatorError::IntegrityFailure("remote payload corrupted".into())
        }
        StatusCode::UNAUTHORIZED => {
            CoordinatorError::Unauthorized(format!("node rejected credential during {op}"))
        }
        StatusCode::NOT_FOUND => {
            CoordinatorError::IntegrityFailure(format!("remote payload missing during {op}"))
        }
        StatusCode::CONFLICT => {
            CoordinatorError::Conflict(format!("node reported conflict during {op}"))
        }
        StatusCode::PAYLOAD_TOO_LARGE => CoordinatorError::PayloadTooLarge(format!(
            "node rejected oversized payload during {op}"
        )),
        StatusCode::INSUFFICIENT_STORAGE => CoordinatorError::ServiceUnavailable(
            "storage node capacity or quota exhausted".to_owned(),
        ),
        StatusCode::BAD_REQUEST => {
            CoordinatorError::InvalidInput(format!("node rejected invalid request during {op}"))
        }
        _ => CoordinatorError::ServiceUnavailable(format!("node returned {status} during {op}")),
    }
}

async fn bounded_body(
    mut response: reqwest::Response,
    limit: u64,
) -> Result<Vec<u8>, CoordinatorError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(map_reqwest_err)? {
        if body.len().saturating_add(chunk.len()) as u64 > limit {
            return Err(CoordinatorError::PayloadTooLarge(
                "oversized node response".into(),
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

async fn bounded_json<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
) -> Result<T, CoordinatorError> {
    serde_json::from_slice(&bounded_body(response, 65536).await?)
        .map_err(|_| CoordinatorError::ServiceUnavailable("invalid node response".into()))
}

#[derive(Debug)]
pub(crate) struct RemoteAdapter {
    pub cipher: Option<std::sync::Arc<crate::crypto::Cipher>>,
    pub stripes: Vec<tokio::sync::Mutex<()>>,
    pub permits: std::sync::Arc<tokio::sync::Semaphore>,
    pub tracker: std::sync::Arc<crate::lock::LifecycleController>,
    pub stale_secs: u64,
    pub repo: crate::metadata::MetadataRepository,
    pub client: RemoteNodeClient,
    pub allow_docker: bool,
    pub credentials: std::path::PathBuf,
}

pub(crate) async fn read_credential(
    path: String,
    secure: bool,
) -> Result<SecretString, CoordinatorError> {
    tokio::task::spawn_blocking(move || {
        let token = load_outbound_credential(&path)?;
        if secure {
            crate::auth::validate_secure_token(&token)?;
        }
        Ok(token)
    })
    .await
    .map_err(|_| CoordinatorError::Internal("credential worker failed".into()))?
}

#[test]
fn private_nodes_require_tls_and_exact_socket() {
    let lan = [std::net::SocketAddrV4::new(
        std::net::Ipv4Addr::new(192, 168, 7, 9),
        9443,
    )];
    assert!(endpoint_for("https://192.168.7.9:9443", false, true, &lan).is_ok());
    for url in [
        "https://192.168.7.9:9444",
        "https://192.168.7.8:9443",
        "https://192.168.7.9:9443/path",
        "https://example.org:9443",
        "https://169.254.1.1:9443",
        "https://[::1]:9443?x",
    ] {
        assert!(endpoint_for(url, false, true, &lan).is_err());
    }
    assert!(endpoint_for("http://192.168.7.9:9443", false, false, &lan).is_err());
    assert!(endpoint_for("https://192.168.7.9:9443", false, true, &[]).is_err());
}
