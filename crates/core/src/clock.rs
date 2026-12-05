//! The wall clock in milliseconds since 1970, as the snapshot, the logs and the command pipe
//! carry it.

use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the time now in milliseconds since 1970.
///
/// Returns 0 when the system clock is set before 1970.
pub fn now_ms() -> u64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
        Err(_) => 0,
    }
}
