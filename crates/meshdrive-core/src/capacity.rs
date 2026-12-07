//! Checked byte-count representation compatible with SQLite `INTEGER` (`i64`).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;

/// Non-negative byte count with checked arithmetic and SQLite `i64` range validation.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct ByteCount(u64);

impl ByteCount {
    /// Zero bytes.
    pub const ZERO: Self = Self(0);

    /// Maximum value representable as a signed 64-bit SQLite `INTEGER`.
    pub const MAX_SQLITE_BYTES: u64 = i64::MAX as u64;

    /// Creates a [`ByteCount`] from a `u64`.
    #[must_use]
    pub const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// Returns the raw `u64` byte count.
    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Converts to `i64` for SQLite persistence, failing if `> i64::MAX`.
    pub fn to_sqlite_i64(self) -> Result<i64, CoreError> {
        i64::try_from(self.0).map_err(|_| CoreError::InvalidByteCount {
            reason: "exceeds SQLite signed 64-bit integer range",
        })
    }

    /// Constructs a [`ByteCount`] from a SQLite `i64`, rejecting negative values.
    pub fn from_sqlite_i64(value: i64) -> Result<Self, CoreError> {
        u64::try_from(value)
            .map(Self)
            .map_err(|_| CoreError::InvalidByteCount {
                reason: "negative byte count in persistence layer",
            })
    }

    /// Checked addition, returning [`CoreError::ArithmeticOverflow`] on overflow.
    pub fn checked_add(self, rhs: Self) -> Result<Self, CoreError> {
        self.0
            .checked_add(rhs.0)
            .map(Self)
            .ok_or(CoreError::ArithmeticOverflow)
    }

    /// Checked subtraction, returning [`CoreError::ArithmeticOverflow`] on underflow.
    pub fn checked_sub(self, rhs: Self) -> Result<Self, CoreError> {
        self.0
            .checked_sub(rhs.0)
            .map(Self)
            .ok_or(CoreError::ArithmeticOverflow)
    }

    /// Saturating subtraction (clamps at zero; never wraps).
    #[must_use]
    pub const fn saturating_sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }
}

impl fmt::Display for ByteCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} B", self.0)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn checked_and_saturating_arithmetic() {
        let a = ByteCount::new(100);
        let b = ByteCount::new(40);
        assert_eq!(a.checked_add(b).unwrap(), ByteCount::new(140));
        assert_eq!(a.checked_sub(b).unwrap(), ByteCount::new(60));
        assert!(b.checked_sub(a).is_err());
        assert_eq!(b.saturating_sub(a), ByteCount::ZERO);
        assert!(
            ByteCount::new(u64::MAX)
                .checked_add(ByteCount::new(1))
                .is_err()
        );
    }

    #[test]
    fn sqlite_i64_conversion_bounds() {
        assert_eq!(ByteCount::ZERO.to_sqlite_i64().unwrap(), 0);
        assert_eq!(
            ByteCount::new(ByteCount::MAX_SQLITE_BYTES)
                .to_sqlite_i64()
                .unwrap(),
            i64::MAX
        );
        assert!(ByteCount::new(u64::MAX).to_sqlite_i64().is_err());
        assert!(ByteCount::from_sqlite_i64(-1).is_err());
        assert_eq!(ByteCount::from_sqlite_i64(42).unwrap(), ByteCount::new(42));
    }
}
