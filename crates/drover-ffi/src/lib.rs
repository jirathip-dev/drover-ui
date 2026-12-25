uniffi::setup_scaffolding!();

#[macro_use]
pub mod models;
pub mod bundles;
pub mod client;
pub mod error;
pub mod events;
pub mod links;
pub mod look;
pub mod presentation;
pub mod push;
pub mod repos;
pub mod sse;
pub mod stream;
pub mod toast;

mod runtime;

pub use client::DroverFfiClient;
pub use error::FfiError;
pub use models::{FfiBoardState, FfiConnectionState, FfiServerConfig, FfiStreamEvent};
pub use sse::SseDecoder;
pub use stream::{BoardListener, Subscription};

/// Returns the crate version so Swift apps can verify Rust library and generated bindings match.
#[uniffi::export]
#[must_use]
pub fn ffi_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Match the desktop event groups, retaining exact matches for raw kind filters.
#[uniffi::export]
#[must_use]
pub fn event_in_group(kind: &str, data_json: &str, group: &str) -> bool {
    let data = (kind == "verdict")
        .then(|| serde_json::from_str::<serde_json::Value>(data_json).ok())
        .flatten();
    let body = data.as_ref().and_then(|d| d.get("body")?.as_str()).unwrap_or_default();
    drover_client::event_in_group(kind, body, group)
}

/// Semantic event color, shared by list rows and detail views.
#[uniffi::export]
#[must_use]
pub fn event_tone(kind: &str) -> models::FfiTone {
    drover_presentation::board::event_tone(kind).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_importance_reads_the_body_from_event_json() {
        assert!(event_in_group("verdict", r#"{"body":"FAIL: clippy"}"#, "important"));
        assert!(!event_in_group("verdict", r#"{"body":"PASS"}"#, "important"));
        assert!(!event_in_group("verdict", "not json", "important"));
        assert!(event_in_group("verdict", r#"{"body":"PASS"}"#, "checks"));
        assert!(event_in_group("merged", "{}", "important"));
        assert!(!event_in_group("spawn-impl", r#"{"body":"FAIL"}"#, "important"));
    }

    #[test]
    fn event_tone_matches_the_shared_board_palette() {
        assert_eq!(
            event_tone("merged"),
            drover_presentation::board::event_tone("merged").into()
        );
        assert_ne!(event_tone("merged"), event_tone("conflict"));
    }
}
