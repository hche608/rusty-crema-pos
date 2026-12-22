//! Shared domain primitives: integer money (`Cents`), basis-point tax rates (`TaxBps`),
//! proportional discount/tax allocation, and session-scoped SHA-256 hash chain verification.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::ops::{Add, Sub};

/// Monetary amount in integer cents (`i64`). Floating-point arithmetic is forbidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Cents(pub i64);

impl Cents {
    pub const ZERO: Self = Self(0);

    pub const fn new(cents: i64) -> Self {
        Self(cents)
    }

    pub const fn as_i64(self) -> i64 {
        self.0
    }
}

impl Add for Cents {
    type Output = Self;
    fn add(self, rhs: Self) -> Self::Output {
        Self(self.0 + rhs.0)
    }
}

impl Sub for Cents {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self::Output {
        Self(self.0 - rhs.0)
    }
}

/// Tax rate expressed in basis points (e.g., `1500` = 15.00% GST).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TaxBps(pub i64);

impl TaxBps {
    pub const fn new(bps: i64) -> Self {
        Self(bps)
    }

    /// Computes tax-inclusive GST component from a tax-inclusive net amount using half-up rounding.
    /// Formula: round(net * bps / (10_000 + bps))
    pub const fn extract_inclusive_tax(self, inclusive_net: Cents) -> Cents {
        if self.0 <= 0 || inclusive_net.0 == 0 {
            return Cents::ZERO;
        }
        let numerator = inclusive_net.0 * self.0;
        let denominator = 10_000 + self.0;
        let half = denominator / 2;
        if numerator >= 0 {
            Cents((numerator + half) / denominator)
        } else {
            Cents((numerator - half) / denominator)
        }
    }
}

/// Computes SHA-256 hex digest for an immutable `order_events` entry chained within a session.
pub fn compute_event_hash(
    session_id: &str,
    session_seq: i64,
    idempotency_key: &str,
    event_type: &str,
    amount_delta_cents: i64,
    prev_event_hash: &str,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(session_id.as_bytes());
    hasher.update(b"|");
    hasher.update(session_seq.to_le_bytes());
    hasher.update(b"|");
    hasher.update(idempotency_key.as_bytes());
    hasher.update(b"|");
    hasher.update(event_type.as_bytes());
    hasher.update(b"|");
    hasher.update(amount_delta_cents.to_le_bytes());
    hasher.update(b"|");
    hasher.update(prev_event_hash.as_bytes());
    hex::encode(hasher.finalize())
}
