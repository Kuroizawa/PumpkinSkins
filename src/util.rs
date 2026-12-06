//! Small shared helpers: clocks and UUID conversions.

use std::time::{SystemTime, UNIX_EPOCH};

use pumpkin_plugin_api::uuid::Uuid as WitUuid;
use uuid::Uuid;

/// Unix epoch milliseconds (0 when the clock is before 1970).
#[must_use]
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Unix epoch seconds.
#[must_use]
pub fn now_secs() -> i64 {
    now_ms().div_euclid(1000)
}

#[must_use]
pub const fn to_uuid(id: WitUuid) -> Uuid {
    Uuid::from_u64_pair(id.high, id.low)
}

#[must_use]
pub const fn to_wit(id: Uuid) -> WitUuid {
    let (high, low) = id.as_u64_pair();
    WitUuid { high, low }
}

/// Short, log-safe prefix of a textures value (never the full property).
#[must_use]
pub fn value_hash(value: &str) -> String {
    skins_core::utils::hash_sha256_str_to_hex(value)
        .chars()
        .take(12)
        .collect()
}
