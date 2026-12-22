uniffi::setup_scaffolding!();

pub mod client;
pub mod error;
pub mod links;
pub mod models;
pub mod presentation;
pub mod sse;
pub mod stream;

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
    let data = (kind == "verdict" && group == "important")
        .then(|| serde_json::from_str::<serde_json::Value>(data_json).ok())
        .flatten();
    let body = data.as_ref().and_then(|d| d.get("body")?.as_str()).unwrap_or_default();
    drover_client::event_in_group(kind, body, group)
}

/// Semantic event color, shared by list rows and detail views.
#[uniffi::export]
#[must_use]
pub fn event_tone(kind: &str) -> models::FfiTone {
    drover_client::presentation::board::event_tone(kind).into()
}
