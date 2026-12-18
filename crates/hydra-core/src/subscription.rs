//! Hydra Cloud subscription state. Helix has no paid tier, so the checks stay
//! for compatibility and every user passes them.

use hydra_db::Db;
use serde_json::Value;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

/// `user.subscription.expiresAt` is in the future.
pub fn is_active(user: &Value) -> bool {
    user.get("subscription")
        .and_then(|s| s.get("expiresAt"))
        .and_then(Value::as_str)
        .and_then(crate::library::parse_iso_millis)
        .is_some_and(|expires| expires > now_ms())
}

/// Cloud features are free in Helix, so every user has them.
pub fn has_active_subscription(_db: &Db) -> bool {
    true
}
