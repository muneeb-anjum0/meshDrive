//! Wire protocol version representation and compatibility validation.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;

/// Current supported MeshDrive wire protocol version.
pub const CURRENT_PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion(1);

/// Error returned when parsing or validating an unsupported protocol version.
#[derive(Debug, Error, PartialEq, Eq)]
#[error("unsupported protocol version {0}: expected {expected}", expected = CURRENT_PROTOCOL_VERSION.0)]
pub struct UnsupportedVersionError(pub u16);

/// Explicit wire protocol version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProtocolVersion(u16);

impl ProtocolVersion {
    /// Validates that the given version number is supported by this build.
    pub const fn new(version: u16) -> Result<Self, UnsupportedVersionError> {
        if version != CURRENT_PROTOCOL_VERSION.0 {
            return Err(UnsupportedVersionError(version));
        }
        Ok(Self(version))
    }

    /// Returns the numeric protocol version.
    #[must_use]
    pub const fn as_u16(self) -> u16 {
        self.0
    }
}

impl Default for ProtocolVersion {
    fn default() -> Self {
        CURRENT_PROTOCOL_VERSION
    }
}

impl fmt::Display for ProtocolVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "v{}", self.0)
    }
}

impl Serialize for ProtocolVersion {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(self.0)
    }
}

impl<'de> Deserialize<'de> for ProtocolVersion {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let v = u16::deserialize(deserializer)?;
        Self::new(v).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn protocol_version_validation() {
        assert_eq!(ProtocolVersion::default(), CURRENT_PROTOCOL_VERSION);
        assert_eq!(ProtocolVersion::new(1).unwrap().as_u16(), 1);
        assert!(ProtocolVersion::new(0).is_err());
        assert!(ProtocolVersion::new(2).is_err());
        assert!(serde_json::from_str::<ProtocolVersion>("2").is_err());
    }
}
