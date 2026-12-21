//! Node bearer-token provisioning and constant-time verifier.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::NodeError;

/// Constant-time bearer credential verifier for a storage node.
#[derive(Clone)]
pub struct NodeCredentialVerifier {
    token_hash: [u8; 32],
}

impl std::fmt::Debug for NodeCredentialVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeCredentialVerifier")
            .field("token_hash", &"[REDACTED]")
            .finish()
    }
}

impl NodeCredentialVerifier {
    /// Builds a verifier from a raw bearer token string (hashing with SHA-256).
    #[must_use]
    pub fn from_raw_token(token: &str) -> Self {
        let hash = Sha256::digest(token.as_bytes());
        Self {
            token_hash: hash.into(),
        }
    }

    /// Loads a verifier from a file containing the 64-char lowercase hex SHA-256 hash
    /// of the node's bearer token.
    pub fn load_verifier_file(path: &Path) -> Result<Self, NodeError> {
        use std::os::unix::fs::PermissionsExt;
        let meta = fs::symlink_metadata(path)
            .map_err(|_| NodeError::InvalidInput("verifier unavailable".into()))?;
        if !meta.is_file() || meta.permissions().mode() & 0o077 != 0 || meta.len() > 66 {
            return Err(NodeError::InvalidInput(
                "expected private regular verifier file".into(),
            ));
        }
        let content = fs::read_to_string(path).map_err(|e| {
            tracing::error!(error = %e, "failed to read node credential verifier file");
            NodeError::Internal("failed to read credential verifier".to_owned())
        })?;
        let trimmed = content.trim();
        if trimmed.len() != 64
            || !trimmed
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(NodeError::InvalidInput(
                "node credential verifier must be 64 lowercase hex characters".to_owned(),
            ));
        }
        let mut bytes = [0u8; 32];
        for (i, chunk) in trimmed.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            let s = std::str::from_utf8(chunk)
                .map_err(|_| NodeError::InvalidInput("invalid hex in verifier".to_owned()))?;
            bytes[i] = u8::from_str_radix(s, 16)
                .map_err(|_| NodeError::InvalidInput("invalid hex in verifier".to_owned()))?;
        }
        Ok(Self { token_hash: bytes })
    }

    /// Verifies an `Authorization: Bearer <token>` header in constant time.
    pub fn verify_authorization_header(&self, header_value: Option<&str>) -> Result<(), NodeError> {
        let Some(raw) = header_value else {
            return Err(NodeError::Unauthorized(
                "missing Authorization header".to_owned(),
            ));
        };
        let Some(token) = raw.strip_prefix("Bearer ") else {
            return Err(NodeError::Unauthorized(
                "Authorization header must use Bearer scheme".to_owned(),
            ));
        };
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err(NodeError::Unauthorized("empty bearer token".to_owned()));
        }
        let candidate = Sha256::digest(trimmed.as_bytes());
        if self.token_hash.ct_eq(&candidate[..]).into() {
            Ok(())
        } else {
            Err(NodeError::Unauthorized(
                "invalid node bearer token".to_owned(),
            ))
        }
    }
}

/// Provisions a 256-bit random bearer token and its SHA-256 verifier file with `0600` permissions.
pub fn provision_node_credential_files(
    token_path: &Path,
    verifier_path: &Path,
) -> Result<(), NodeError> {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).map_err(|e| {
        tracing::error!(error = %e, "getrandom failed during node credential generation");
        NodeError::Internal("failed to generate random node credential".to_owned())
    })?;
    let token_hex = hex_encode(&raw);
    let verifier_hex = hex_encode(&Sha256::digest(token_hex.as_bytes()));

    write_secret_file(token_path, &token_hex)?;
    write_secret_file(verifier_path, &verifier_hex)?;
    Ok(())
}

fn write_secret_file(path: &Path, content: &str) -> Result<(), NodeError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            tracing::error!(error = %e, "failed to create secret parent dir");
            NodeError::Internal("failed to create secret directory".to_owned())
        })?;
    }
    let mut opts = OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(path).map_err(|e| {
        tracing::error!(error = %e, "failed to open secret file");
        NodeError::Internal("failed to write secret file".to_owned())
    })?;
    writeln!(file, "{content}").map_err(|e| {
        tracing::error!(error = %e, "failed to write secret file");
        NodeError::Internal("failed to write secret file".to_owned())
    })?;
    file.sync_all().map_err(|e| {
        tracing::error!(error = %e, "failed to sync secret file");
        NodeError::Internal("failed to sync secret file".to_owned())
    })?;
    Ok(())
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}
