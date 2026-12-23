#[cfg(not(target_arch = "wasm32"))]
pub mod cache;
pub mod client;
pub mod error;
pub use drover_sha256 as sha256;
#[cfg(not(target_arch = "wasm32"))]
pub mod stream;

#[cfg(not(target_arch = "wasm32"))]
pub use cache::{CacheScope, SnapshotCache};
#[cfg(not(target_arch = "wasm32"))]
pub use client::{
    ClientConfig, DEFAULT_RETRY_MS, DEFAULT_TIMEOUT_SECS, DroverClient, MIN_RETRY_MS, same_server_origin, server_origin,
};
#[cfg(target_arch = "wasm32")]
pub use client::{DroverClient, LiveStream};
pub use drover_protocol::*;
pub use error::ClientError;
pub use sha256::{Sha256Hasher, sha256_file, sha256_hex};
#[cfg(not(target_arch = "wasm32"))]
pub use stream::{
    SetupClock, StreamCallbacks, WatchOptions, commit_refresh_with, refresh_into_state, refresh_into_state_if,
    refresh_into_state_with_clocks, refresh_into_state_with_setup_clock, update_state_and_notify, watch_board,
    watch_board_with, watch_board_with_clocks, watch_board_with_generation,
};

#[cfg(test)]
#[allow(dead_code, reason = "shared harness: each test module uses a subset")]
#[path = "../../drover-protocol/src/sim.rs"]
mod sim;
