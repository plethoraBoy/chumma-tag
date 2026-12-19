//! Small time helpers shared across services.

use chrono::{DateTime, Utc};

pub fn now() -> DateTime<Utc> {
    Utc::now()
}

/// Epoch-minute bucket used for rotating encounter identifiers.
pub fn epoch_minute(at: DateTime<Utc>) -> i64 {
    at.timestamp() / 60
}

pub fn is_expired(at: DateTime<Utc>, expires_at: DateTime<Utc>) -> bool {
    at >= expires_at
}
