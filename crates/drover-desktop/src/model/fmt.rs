use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) use drover_client::presentation::*;

#[must_use]
pub(crate) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0)
}
