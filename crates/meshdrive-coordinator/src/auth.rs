//! Administrative bearer-token authentication with constant-time verification.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use meshdrive_core::SecretString;
use subtle::ConstantTimeEq;

use crate::error::CoordinatorError;

/// Verifies administrative bearer credentials in constant time without logging secrets.
#[derive(Debug, Clone)]
pub struct AdminCredential {
    token_hash: [u8; 32],
}

impl AdminCredential {
    /// Initializes or loads the admin token from `explicit_token` or `<state_dir>/admin.token`.
    ///
    /// When generating a new token file, sets `0600` permissions on Linux.
    pub fn init_or_load(
        state_dir: &Path,
        explicit_token: Option<&SecretString>,
    ) -> Result<(Self, Option<SecretString>), CoordinatorError> {
        if let Some(secret) = explicit_token {
            if secret.expose_secret().trim().is_empty() {
                return Err(CoordinatorError::InvalidInput(
                    "admin_token cannot be empty".to_owned(),
                ));
            }
            let hash = *blake3::hash(secret.expose_secret().as_bytes()).as_bytes();
            return Ok((Self { token_hash: hash }, None));
        }

        let token_path = state_dir.join("admin.token");
        if token_path.exists() {
            let content = fs::read_to_string(&token_path).map_err(|e| {
                tracing::error!(error = %e, "failed to read admin token file");
                CoordinatorError::Internal("failed to read admin token".to_owned())
            })?;
            let trimmed = content.trim();
            if trimmed.is_empty() {
                return Err(CoordinatorError::InvalidInput(
                    "stored admin.token file is empty".to_owned(),
                ));
            }
            let hash = *blake3::hash(trimmed.as_bytes()).as_bytes();
            return Ok((Self { token_hash: hash }, Some(SecretString::new(trimmed))));
        }

        let generated = generate_bearer_token()?;
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&token_path)
            .map_err(|e| {
                tracing::error!(error = %e, "failed to create admin.token");
                CoordinatorError::Internal("failed to create admin token file".to_owned())
            })?;
        writeln!(file, "{}", generated.expose_secret()).map_err(|e| {
            tracing::error!(error = %e, "failed to write admin.token");
            CoordinatorError::Internal("failed to write admin token file".to_owned())
        })?;
        file.sync_all().map_err(|e| {
            tracing::error!(error = %e, "failed to sync admin.token");
            CoordinatorError::Internal("failed to sync admin token file".to_owned())
        })?;

        let hash = *blake3::hash(generated.expose_secret().as_bytes()).as_bytes();
        Ok((Self { token_hash: hash }, Some(generated)))
    }

    /// Validates an `Authorization: Bearer <token>` header value in constant time.
    pub fn verify_authorization_header(
        &self,
        header_value: Option<&str>,
    ) -> Result<(), CoordinatorError> {
        let Some(raw) = header_value else {
            return Err(CoordinatorError::Unauthorized(
                "missing Authorization header".to_owned(),
            ));
        };
        let Some(token) = raw.strip_prefix("Bearer ") else {
            return Err(CoordinatorError::Unauthorized(
                "invalid Authorization scheme; expected Bearer token".to_owned(),
            ));
        };
        if token.is_empty() {
            return Err(CoordinatorError::Unauthorized(
                "empty Bearer token".to_owned(),
            ));
        }

        let candidate_hash = *blake3::hash(token.as_bytes()).as_bytes();
        if candidate_hash.ct_eq(&self.token_hash).into() {
            Ok(())
        } else {
            Err(CoordinatorError::Unauthorized(
                "invalid administrative credentials".to_owned(),
            ))
        }
    }
}

fn generate_bearer_token() -> Result<SecretString, CoordinatorError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| {
        tracing::error!(error = %e, "CSPRNG failure generating admin token");
        CoordinatorError::Internal("failed to generate administrative token".to_owned())
    })?;
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    Ok(SecretString::new(hex))
}
