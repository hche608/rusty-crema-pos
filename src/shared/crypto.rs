use sha2::{Digest, Sha256};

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
