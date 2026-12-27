//! Secure, coordinator-only client. See [Client::connect] for a round trip.
use meshdrive_core::{ReplicationFactor, SecretString};
pub use meshdrive_protocol::ErrorCode;
use meshdrive_protocol::{
    CURRENT_PROTOCOL_VERSION, ErrorResponse, HealthResponse, ReadinessResponse,
};
use reqwest::{Method, RequestBuilder, Response, Url};
use serde::de::DeserializeOwned;
use std::time::Duration;

mod operations;
mod streaming;
pub use streaming::Stage;

/// No variant contains raw request details, credentials or server prose.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Invalid local input.
    #[error("invalid option, profile or endpoint (use an HTTPS origin)")]
    Invalid,
    /// Profile has no matching credential.
    #[error("missing credential for this profile and trust settings, run login")]
    Missing,
    /// HTTP 401.
    #[error("authentication failed, check your credential")]
    Unauthorized,
    /// HTTP 403.
    #[error("access denied")]
    Forbidden,
    /// Network unavailable.
    #[error("connection failed, check endpoint and coordinator availability")]
    Connection,
    /// Certificate or handshake failure.
    #[error("TLS validation failed, check the CA and certificate identity")]
    Tls,
    /// Deadline reached.
    #[error("request timed out")]
    Timeout,
    /// Invalid response framing or body.
    #[error("invalid, oversized or unexpected coordinator response")]
    Malformed,
    /// Unsupported server.
    #[error("incompatible protocol or development coordinator")]
    Protocol,
    /// Resource missing.
    #[error("resource not found")]
    NotFound,
    /// Protocol error including conflicts and insufficient capacity.
    #[error("coordinator rejected request ({0:?})")]
    Server(ErrorCode),
    /// Local I/O.
    #[error("local file error, check paths, ownership, permissions and free space")]
    Local,
    /// Existing destination.
    #[error("destination exists, choose another path or authorize replacement")]
    Exists,
    /// Verification failed.
    #[error("length or digest mismatch, incomplete or corrupt data")]
    Integrity,
    /// Operation interrupted.
    #[error("cancelled locally, check remote state before retrying mutations")]
    Cancelled,
    /// A mutation might have succeeded.
    #[error("outcome unknown, inspect remote state and transfers before retrying")]
    Unknown,
    /// Publication crossed the rename boundary.
    #[error("published locally but directory synchronization failed")]
    Sync,
}
impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Local
    }
}
/// SDK result.
pub type Result<T> = std::result::Result<T, Error>;

fn network(err: reqwest::Error) -> Error {
    if err.is_timeout() {
        return Error::Timeout;
    }
    let mut cause = std::error::Error::source(&err);
    while let Some(e) = cause {
        let msg = e.to_string().to_ascii_lowercase();
        if ["certificate", "tls", "handshake", "peer is incompatible"]
            .iter()
            .any(|s| msg.contains(s))
        {
            return Error::Tls;
        }
        cause = e.source();
    }
    Error::Connection
}
/// Only an HTTPS origin is accepted. Reject URL parser normalization of
/// numeric hosts, dot segments, backslashes, credentials and empty ports.
pub fn endpoint(raw: &str) -> Result<Url> {
    let authority = raw.strip_prefix("https://").ok_or(Error::Invalid)?;
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    if !authority.is_ascii()
        || authority.len() > 260
        || authority.contains(['@', '/', '?', '#', '%', '\\'])
        || authority.bytes().any(|b| !b.is_ascii_graphic())
    {
        return Err(Error::Invalid);
    }
    let url = Url::parse(raw).map_err(|_| Error::Invalid)?;
    let host = url.host_str().ok_or(Error::Invalid)?;
    if !host.starts_with('[')
        && host.split('.').any(|s| {
            s.is_empty()
                || s.len() > 63
                || s.starts_with('-')
                || s.ends_with('-')
                || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(Error::Invalid);
    }
    let port = url.port_or_known_default().ok_or(Error::Invalid)?;
    if port == 0
        || !(authority.eq_ignore_ascii_case(host)
            || authority.eq_ignore_ascii_case(&format!("{host}:{port}")))
    {
        return Err(Error::Invalid);
    }
    Ok(url)
}
/// Client transport settings. Timeout applies to metadata and transfer inactivity.
pub struct Config<'a> {
    /// Coordinator origin.
    pub origin: &'a str,
    /// Explicit trust root in PEM format.
    pub ca: &'a [u8],
    /// Seconds, 1 through 3600.
    pub timeout: u64,
}
impl Config<'_> {
    /// Validate settings and construct the isolated TLS transport without sending a request.
    pub fn validate(&self) -> Result<()> {
        self.build().map(drop)
    }
    fn build(&self) -> Result<(Url, reqwest::Client, Duration)> {
        let url = endpoint(self.origin)?;
        if !(1..=3600).contains(&self.timeout) {
            return Err(Error::Invalid);
        }
        let timeout = Duration::from_secs(self.timeout);
        let mut roots = reqwest::Certificate::from_pem_bundle(self.ca).map_err(|_| Error::Tls)?;
        if roots.len() != 1 {
            return Err(Error::Tls);
        }
        let cert = roots.pop().ok_or(Error::Tls)?;
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .https_only(true)
            .min_tls_version(reqwest::tls::Version::TLS_1_3)
            .tls_built_in_root_certs(false)
            .add_root_certificate(cert)
            .connect_timeout(timeout.min(Duration::from_secs(10)))
            .build()
            .map_err(|_| Error::Tls)?;
        Ok((url, http, timeout))
    }
}
/// Reusable secure session.
#[derive(Clone)]
pub struct Client {
    url: Url,
    http: reqwest::Client,
    timeout: Duration,
    token: SecretString,
    /// Readiness at connection time.
    pub readiness: ReadinessResponse,
}
impl Client {
    /// Validate the public probes before attaching a bearer to any request.
    /// Call cluster to check authorization.
    ///
    /// ```no_run
    /// use meshdrive_client::{Client,Config,Error};
    /// use meshdrive_core::SecretString;
    /// use std::path::Path;
    /// # async fn run() -> Result<(),Error> {
    /// let ca=std::fs::read("ca.pem")?;
    /// let raw=meshdrive_protocol::tls::private_file(Path::new("admin.token"),4096)?;
    /// let token=SecretString::new(std::str::from_utf8(&raw).map_err(|_|Error::Invalid)?.trim());
    /// let c=Client::connect(Config{origin:"https://localhost:9443",ca:&ca,timeout:60},token).await?;
    /// let cluster=c.cluster().await?;
    /// let list=c.files(20,0,None).await?;
    /// let file=c.upload(Path::new("input"),"example",Some(2),|_,_,_|{}).await?;
    /// match c.download(file.file_id,Some(Path::new("output")),false,|_,_,_|{}).await {
    ///     Err(Error::Exists)=>return Err(Error::Exists),
    ///     result=>{result?;}
    /// }
    /// # Ok(()) }
    /// ```
    pub async fn connect(config: Config<'_>, token: SecretString) -> Result<Self> {
        let (url, http, timeout) = config.build()?;
        let raw = token.expose_secret();
        if raw.is_empty() {
            return Err(Error::Missing);
        }
        if raw.len() > 4096 || !raw.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(Error::Invalid);
        }
        let probe = |path: &str| -> Result<RequestBuilder> {
            Ok(http
                .get(url.join(path).map_err(|_| Error::Invalid)?)
                .timeout(timeout))
        };
        let h: HealthResponse = json(probe("health")?, 200, false).await?;
        if h.protocol_version != CURRENT_PROTOCOL_VERSION.as_u16() || h.status != "ok" {
            return Err(Error::Protocol);
        }
        let readiness: ReadinessResponse = json(probe("ready")?, 200, false).await?;
        if readiness.development_mode
            || readiness.payload_format != "mdch_xchacha20poly1305_v1"
            || !readiness.ready
            || ReplicationFactor::new(readiness.effective_replication_factor).is_err()
        {
            return Err(Error::Protocol);
        }
        Ok(Self {
            url,
            http,
            timeout,
            token,
            readiness,
        })
    }
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let mut url = self.url.clone();
        url.set_path(&format!("/api/v1/{path}"));
        self.http
            .request(method, url)
            .bearer_auth(self.token.expose_secret())
    }
    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        json(
            self.request(Method::GET, path).timeout(self.timeout),
            200,
            false,
        )
        .await
    }
}
async fn bounded<T: DeserializeOwned>(mut response: Response, max: usize) -> Result<T> {
    if response
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.split(';').next())
        != Some("application/json")
        || response.content_length().is_some_and(|n| n > max as u64)
    {
        return Err(Error::Malformed);
    }
    let mut buf = Vec::new();
    while let Some(bytes) = response.chunk().await.map_err(network)? {
        if bytes.len() > max - buf.len() {
            return Err(Error::Malformed);
        }
        buf.extend_from_slice(&bytes);
    }
    serde_json::from_slice(&buf).map_err(|_| Error::Malformed)
}
async fn check(response: Response, status: u16) -> Result<Response> {
    match response.status().as_u16() {
        n if n == status => Ok(response),
        401 => Err(Error::Unauthorized),
        403 => Err(Error::Forbidden),
        404 => Err(Error::NotFound),
        400..=599 => {
            let body: ErrorResponse = bounded(response, 16384).await?;
            Err(Error::Server(body.error.code))
        }
        _ => Err(Error::Malformed),
    }
}
fn uncertainty(e: Error) -> Error {
    match e {
        Error::Connection
        | Error::Timeout
        | Error::Malformed
        | Error::Server(ErrorCode::InternalError | ErrorCode::RequestTimeout) => Error::Unknown,
        _ => e,
    }
}
async fn json<T: DeserializeOwned>(request: RequestBuilder, status: u16, write: bool) -> Result<T> {
    let r = async {
        let response = request.send().await.map_err(|e| {
            if write && !e.is_connect() {
                Error::Unknown
            } else {
                network(e)
            }
        })?;
        bounded(check(response, status).await?, 4 * 1024 * 1024).await
    }
    .await;
    if write { r.map_err(uncertainty) } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_ambiguous_origins() {
        for raw in [
            "http://example.org",
            "https://x@host",
            "https://host:0",
            "https://host:65536",
            "https://host:",
            "https://127.1",
            "https://0x7f000001",
            "https://x/../",
            "https://x#",
            "https://x?a",
            "https://x\\@evil",
            "https://-bad",
            "https://x/%2f",
            "https://x\n",
        ] {
            assert!(endpoint(raw).is_err(), "{raw}");
        }
        for raw in [
            "https://[::1]:443/",
            "https://127.0.0.1:9443",
            "https://example.org",
        ] {
            assert!(endpoint(raw).is_ok())
        }
    }
    #[test]
    fn empty_trust_store_is_not_configuration() {
        for ca in [b"".as_slice(), b"not a certificate"] {
            assert!(matches!(
                Config {
                    origin: "https://localhost",
                    ca,
                    timeout: 12
                }
                .validate(),
                Err(Error::Tls)
            ));
        }
    }
    #[test]
    fn remote_basename_policy() {
        for name in [
            "",
            "..",
            "../other",
            "/absolute",
            "windows\\path",
            "line\nbreak",
            "\u{1b}[31m",
            "x\u{202e}txt",
        ] {
            assert!(operations::filename(name).is_err())
        }
        assert!(operations::filename("résumé #1.txt").is_ok());
    }
    #[test]
    fn lost_acknowledgements_are_not_rejections() {
        for e in [
            Error::Malformed,
            Error::Timeout,
            Error::Connection,
            Error::Server(ErrorCode::InternalError),
        ] {
            assert!(matches!(uncertainty(e), Error::Unknown))
        }
        assert!(matches!(
            uncertainty(Error::Server(ErrorCode::InsufficientReplicas)),
            Error::Server(ErrorCode::InsufficientReplicas)
        ));
    }
}
