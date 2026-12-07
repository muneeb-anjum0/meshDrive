//! Validated replication factor type.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::error::CoreError;

/// Validated replication factor (`1..=5`, default `2`).
///
/// A replication factor of `1` is permitted for single-node development and provides
/// no redundancy against storage-node loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReplicationFactor(u16);

impl ReplicationFactor {
    /// Minimum supported replication factor (single-node dev only).
    pub const MIN: u16 = 1;
    /// Default MVP replication factor.
    pub const DEFAULT_VALUE: u16 = 2;
    /// Maximum supported replication factor in MVP.
    pub const MAX: u16 = 5;

    /// Validates and constructs a [`ReplicationFactor`].
    pub const fn new(value: u16) -> Result<Self, CoreError> {
        if value < Self::MIN || value > Self::MAX {
            return Err(CoreError::InvalidReplicationFactor { value });
        }
        Ok(Self(value))
    }

    /// Returns the underlying `u16` value.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl Default for ReplicationFactor {
    fn default() -> Self {
        Self(Self::DEFAULT_VALUE)
    }
}

impl fmt::Display for ReplicationFactor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl Serialize for ReplicationFactor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u16(self.0)
    }
}

impl<'de> Deserialize<'de> for ReplicationFactor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = u16::deserialize(deserializer)?;
        Self::new(value).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn validates_bounds_and_default() {
        assert_eq!(ReplicationFactor::default().get(), 2);
        assert_eq!(ReplicationFactor::new(1).unwrap().get(), 1);
        assert_eq!(ReplicationFactor::new(5).unwrap().get(), 5);
        assert!(ReplicationFactor::new(0).is_err());
        assert!(ReplicationFactor::new(6).is_err());
    }

    #[test]
    fn deserialization_enforces_validation() {
        assert!(serde_json::from_str::<ReplicationFactor>("0").is_err());
        assert!(serde_json::from_str::<ReplicationFactor>("6").is_err());
        assert_eq!(
            serde_json::from_str::<ReplicationFactor>("3")
                .unwrap()
                .get(),
            3
        );
    }
}
