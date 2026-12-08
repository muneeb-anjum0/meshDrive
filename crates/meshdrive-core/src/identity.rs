//! Strongly typed UUIDv4 domain identifiers.
//!
//! Each identifier is a distinct newtype so unrelated IDs (such as `FileId` and `NodeId`,
//! or `ChunkId` and `ChunkGenerationId`) cannot be interchanged accidentally.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use uuid::{Uuid, Variant, Version};

use crate::error::CoreError;

fn validate_uuid_v4(uuid: Uuid, kind: &'static str) -> Result<Uuid, CoreError> {
    if uuid.get_version() != Some(Version::Random) {
        return Err(CoreError::InvalidIdentifier {
            kind,
            reason: "must be UUIDv4",
        });
    }
    if uuid.get_variant() != Variant::RFC4122 {
        return Err(CoreError::InvalidIdentifier {
            kind,
            reason: "must have RFC 4122 variant",
        });
    }
    Ok(uuid)
}

fn parse_strict_uuid_v4(s: &str, kind: &'static str) -> Result<Uuid, CoreError> {
    if s.len() != 36
        || !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(CoreError::InvalidIdentifier {
            kind,
            reason: "must be a 36-character lowercase hyphenated UUID",
        });
    }
    let uuid = Uuid::parse_str(s).map_err(|_| CoreError::InvalidIdentifier {
        kind,
        reason: "malformed UUID syntax",
    })?;
    validate_uuid_v4(uuid, kind)
}

macro_rules! define_uuid_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(Uuid);

        impl $name {
            /// Generates a new random UUIDv4 identifier.
            #[must_use]
            pub fn new() -> Self {
                Self(Uuid::new_v4())
            }

            /// Wraps an existing [`Uuid`], verifying that it is RFC 4122 UUIDv4.
            pub fn from_uuid(uuid: Uuid) -> Result<Self, CoreError> {
                validate_uuid_v4(uuid, stringify!($name)).map(Self)
            }

            /// Returns the underlying [`Uuid`].
            #[must_use]
            pub fn as_uuid(&self) -> &Uuid {
                &self.0
            }

            /// Returns the 16-byte raw representation (used in authenticated encryption AAD).
            #[must_use]
            pub fn as_bytes(&self) -> &[u8; 16] {
                self.0.as_bytes()
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}", self.0.hyphenated())
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.0.hyphenated())
            }
        }

        impl FromStr for $name {
            type Err = CoreError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                parse_strict_uuid_v4(s, stringify!($name)).map(Self)
            }
        }

        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.serialize_str(&self.to_string())
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let s = String::deserialize(deserializer)?;
                s.parse::<Self>().map_err(de::Error::custom)
            }
        }
    };
}

define_uuid_id!(
    /// Stable logical file identifier.
    FileId
);
define_uuid_id!(
    /// Upload session identifier.
    UploadId
);
define_uuid_id!(
    /// Independent storage node identifier.
    NodeId
);
define_uuid_id!(
    /// Canonical logical chunk metadata identifier (distinct from `PlaintextDigest`).
    ChunkId
);
define_uuid_id!(
    /// Immutable physical encrypted chunk generation identifier.
    ChunkGenerationId
);

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn generates_and_roundtrips_uuid_v4() {
        let file_id = FileId::new();
        let s = file_id.to_string();
        assert_eq!(s.len(), 36);
        assert_eq!(s, s.to_ascii_lowercase());
        let parsed: FileId = s.parse().unwrap();
        assert_eq!(file_id, parsed);

        let json = serde_json::to_string(&file_id).unwrap();
        let from_json: FileId = serde_json::from_str(&json).unwrap();
        assert_eq!(file_id, from_json);
    }

    #[test]
    fn rejects_malformed_or_non_v4_or_uppercase_uuids() {
        let valid = FileId::new().to_string();
        let upper = valid.to_ascii_uppercase();
        assert!(upper.parse::<FileId>().is_err());
        assert!("not-a-uuid".parse::<NodeId>().is_err());
        assert!(
            "00000000-0000-0000-0000-000000000000"
                .parse::<ChunkId>()
                .is_err()
        );
        assert!(serde_json::from_str::<UploadId>(&format!("\"{upper}\"")).is_err());
    }

    #[test]
    fn rejects_non_v4_or_non_rfc4122_variant_from_uuid() {
        let nil = Uuid::nil();
        assert!(ChunkGenerationId::from_uuid(nil).is_err());

        // Version 4 bits set ('4'), but NCS variant ('0' instead of '8'/'9'/'a'/'b')
        let bad_variant = "11111111-1111-4111-0111-111111111111";
        assert!(bad_variant.parse::<FileId>().is_err());
        let raw = Uuid::parse_str(bad_variant).unwrap();
        assert!(FileId::from_uuid(raw).is_err());
    }
}
