#[cfg(not(target_arch = "wasm32"))]
pub mod cache;
pub mod client;
pub mod error;
#[cfg(not(target_arch = "wasm32"))]
pub mod glance;
pub mod push;
pub use drover_sha256 as sha256;
#[cfg(not(target_arch = "wasm32"))]
pub mod stream;

#[cfg(not(target_arch = "wasm32"))]
pub use cache::{CacheScope, SnapshotCache};
#[cfg(not(target_arch = "wasm32"))]
pub use client::{
    ClientConfig, DEFAULT_RETRY_MS, DEFAULT_TIMEOUT_SECS, DroverClient, MIN_RETRY_MS, PetSource, same_server_origin,
    server_origin,
};
#[cfg(target_arch = "wasm32")]
pub use client::{DroverClient, LiveStream, PetSource};
pub use drover_protocol::*;
pub use error::ClientError;
#[cfg(not(target_arch = "wasm32"))]
pub use glance::{FleetCounters, FleetCrew, FleetPet, FleetSnapshot, FleetUpdate};
pub use push::{
    ActivityToken, ApnsEnv, ApnsRegistration, DeepLink, PushAlert, PushStatus, apns_token_hex, push_status,
};
pub use sha256::{Sha256Hasher, sha256_file, sha256_hex};
#[cfg(not(target_arch = "wasm32"))]
pub use stream::{BoardStore, RefreshTicket, SetupClock, StreamCallbacks, WatchOptions};

#[cfg(test)]
mod client_props;
#[cfg(test)]
#[allow(dead_code, reason = "shared harness: each test module uses a subset")]
#[path = "../../drover-protocol/src/sim.rs"]
mod sim;
