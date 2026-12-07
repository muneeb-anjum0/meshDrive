//! Distinct 32-byte cryptographic digest types for plaintext and encrypted payloads.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::error::CoreError;

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn parse_strict_hex_32(s: &str, kind: &'static str) -> Result<[u8; 32], CoreError> {
    if s.len() != 64 {
        return Err(CoreError::InvalidDigest {
            kind,
            reason: "must be exactly 64 lowercase hexadecimal characters",
        });
    }
    let bytes = s.as_bytes();
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let hi = hex_nibble(bytes[i * 2]).ok_or(CoreError::InvalidDigest {
            kind,
            reason: "contains non-hexadecimal or uppercase character",
        })?;
        let lo = hex_nibble(bytes[i * 2 + 1]).ok_or(CoreError::InvalidDigest {
            kind,
            reason: "contains non-hexadecimal or uppercase character",
        })?;
        *slot = (hi << 4) | lo;
    }
    Ok(out)
}

fn format_hex_32(bytes: &[u8; 32], f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for b in bytes {
        write!(f, "{b:02x}")?;
    }
    Ok(())
}

macro_rules! define_digest_32 {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name([u8; 32]);

        impl $name {
            /// Wraps a raw 32-byte BLAKE3 digest.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 32]) -> Self {
                Self(bytes)
            }

            /// Returns the underlying 32-byte slice.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; 32] {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                format_hex_32(&self.0, f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({self})", stringify!($name))
            }
        }

        impl FromStr for $name {
            type Err = CoreError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                parse_strict_hex_32(s, stringify!($name)).map(Self)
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

define_digest_32!(
    /// 32-byte BLAKE3 digest of plaintext chunk or file bytes (used for dedup and E2E verification).
    PlaintextDigest
);
define_digest_32!(
    /// 32-byte BLAKE3 digest of a serialized encrypted chunk envelope (used for node-side scrubbing).
    PayloadDigest
);

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn digest_roundtrip_and_formatting() {
        let bytes = [0xab_u8; 32];
        let d = PlaintextDigest::from_bytes(bytes);
        let hex = d.to_string();
        assert_eq!(hex.len(), 64);
        assert!(hex.bytes().all(|b| b == b'a' || b == b'b'));
        let parsed: PlaintextDigest = hex.parse().unwrap();
        assert_eq!(d, parsed);

        let payload = PayloadDigest::from_bytes(bytes);
        let json = serde_json::to_string(&payload).unwrap();
        let from_json: PayloadDigest = serde_json::from_str(&json).unwrap();
        assert_eq!(payload, from_json);
    }

    #[test]
    fn rejects_invalid_hex_length_or_uppercase() {
        assert!("abcd".parse::<PlaintextDigest>().is_err());
        let upper = "AB".repeat(32);
        assert!(upper.parse::<PlaintextDigest>().is_err());
        let non_hex = "zz".repeat(32);
        assert!(non_hex.parse::<PayloadDigest>().is_err());
        assert!(serde_json::from_str::<PlaintextDigest>("\"short\"").is_err());
    }
}
