//! Thin `UniFFI 0.33` bridge over [`drover_client`] exposing typed Drover state, write actions, offline cache,
//! and reconnecting SSE callbacks to Swift 6.

uniffi::setup_scaffolding!();

pub mod client;
pub mod error;
pub mod models;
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
