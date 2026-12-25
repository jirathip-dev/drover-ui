use std::path::{Path, PathBuf};

use drover_client::{
    ActivityToken, ApnsEnv, ApnsRegistration, DeepLink, DroverClient, FleetCounters, FleetRow, FleetSnapshot,
    PushAlert, PushStatus, apns_token_hex,
};

use crate::client::DroverFfiClient;
use crate::error::FfiError;
use crate::models::FfiTone;
use crate::runtime;

/// See [`ApnsEnv`].
pub type FfiApnsEnv = ApnsEnv;

#[uniffi::remote(Enum)]
pub enum FfiApnsEnv {
    Sandbox,
    Production,
}

/// See [`ActivityToken`].
pub type FfiActivityToken = ActivityToken;

#[uniffi::remote(Enum)]
pub enum FfiActivityToken {
    Start,
    Update { activity_id: String, pinned: bool },
}

/// See [`ApnsRegistration`].
pub type FfiApnsRegistration = ApnsRegistration;

#[uniffi::remote(Record)]
pub struct FfiApnsRegistration {
    pub registered: bool,
    pub enabled: bool,
}

/// See [`PushStatus`].
pub type FfiPushStatus = PushStatus;

#[uniffi::remote(Record)]
pub struct FfiPushStatus {
    pub on: bool,
    pub note: String,
}

/// See [`DeepLink`].
pub type FfiDeepLink = DeepLink;

#[uniffi::remote(Enum)]
pub enum FfiDeepLink {
    Ask { id: String },
    Status,
    Lanes,
}

/// See [`PushAlert`].
pub type FfiPushAlert = PushAlert;

#[uniffi::remote(Record)]
pub struct FfiPushAlert {
    pub link: FfiDeepLink,
    pub shown_in_app: bool,
}

/// See [`FleetCounters`].
pub type FfiFleetCounters = FleetCounters;

#[uniffi::remote(Record)]
pub struct FfiFleetCounters {
    pub open_asks: u64,
    pub active_lanes: u64,
    pub checking: u64,
    pub disk_free_gb: u64,
    pub alerts: u64,
}

/// See [`FleetRow`].
pub type FfiFleetRow = FleetRow;

#[uniffi::remote(Record)]
pub struct FfiFleetRow {
    pub label: String,
    pub value: String,
    pub url: String,
    pub urgent: bool,
}

/// Fleet totals ready to draw on a widget.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiFleetGlance {
    pub counters: FfiFleetCounters,
    pub headline: String,
    pub rows: Vec<FfiFleetRow>,
    pub updated_at: i64,
    pub stale: bool,
}

/// Outcome of publishing the board to the App Group; `glance` is `nil` until a board has loaded.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiFleetUpdate {
    pub glance: Option<FfiFleetGlance>,
    pub changed: bool,
}

fn glance(snapshot: FleetSnapshot, now: i64) -> Option<FfiFleetGlance> {
    (snapshot.updated_at > 0).then(|| FfiFleetGlance {
        headline: snapshot.counters.headline(),
        stale: snapshot.is_stale(now),
        counters: snapshot.counters,
        updated_at: snapshot.updated_at,
        rows: snapshot.rows,
    })
}

/// Reads the snapshot the app shared through its App Group, or `nil` when there is none.
#[uniffi::export]
#[must_use]
pub fn fleet_glance(path: &str, now: i64) -> Option<FfiFleetGlance> {
    glance(FleetSnapshot::load(Path::new(path))?, now)
}

/// Draws bare Live Activity counters the way widgets draw the shared snapshot.
#[uniffi::export]
#[must_use]
pub fn fleet_counters_glance(counters: FfiFleetCounters, now: i64) -> FfiFleetGlance {
    FfiFleetGlance {
        headline: counters.headline(),
        rows: counters.rows(),
        counters,
        updated_at: now,
        stale: false,
    }
}

/// Whether the counters hold anything waiting on the owner.
#[uniffi::export]
#[must_use]
pub fn fleet_needs_owner(counters: FfiFleetCounters) -> bool {
    counters.needs_owner()
}

/// Color of the headline over these counters. `nil` keeps the text color.
#[uniffi::export]
#[must_use]
pub const fn fleet_tone(counters: FfiFleetCounters) -> Option<FfiTone> {
    match (counters.open_asks, counters.alerts) {
        (1.., _) => Some(FfiTone::Need),
        (0, 1..) => Some(FfiTone::Bad),
        (0, 0) => None,
    }
}

/// Color of one fleet total. `nil` keeps the text color.
#[uniffi::export]
#[must_use]
pub fn fleet_row_tone(row: &FfiFleetRow) -> Option<FfiTone> {
    let tone = if row.label == "Needs you" {
        FfiTone::Need
    } else {
        FfiTone::Bad
    };
    row.urgent.then_some(tone)
}

/// Shares counters a Live Activity push delivered; returns whether widgets should reload.
#[uniffi::export]
pub fn record_fleet_push(path: &str, counters: FfiFleetCounters, at: i64) -> Result<bool, FfiError> {
    FleetSnapshot::record_push(Path::new(path), counters, at)
}

/// Removes the shared snapshot when the app leaves its server.
#[uniffi::export]
pub fn clear_fleet_snapshot(path: &str) -> Result<(), FfiError> {
    FleetSnapshot::clear(Path::new(path))
}

/// Parses a `drover://` link, or `nil` for anything the app does not open.
#[uniffi::export]
#[must_use]
pub fn parse_deep_link(url: &str) -> Option<FfiDeepLink> {
    DeepLink::parse(url)
}

/// Parses a notification's `userInfo` JSON down to its link.
#[uniffi::export]
#[must_use]
pub fn parse_push_alert(user_info: &str) -> Option<FfiPushAlert> {
    PushAlert::parse(user_info)
}

#[uniffi::export]
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands exported functions owned bytes"
)]
/// Apple push service for a build with this embedded provisioning profile.
pub fn apns_env(profile: Option<Vec<u8>>) -> FfiApnsEnv {
    ApnsEnv::from_profile(profile.as_deref())
}

#[uniffi::export]
#[must_use]
#[allow(
    clippy::needless_pass_by_value,
    reason = "UniFFI hands exported functions owned values"
)]
/// Status of remote alerts on this device; see [`drover_client::push_status`].
pub fn push_status(
    wanted: bool,
    permitted: bool,
    has_token: bool,
    apple_error: Option<String>,
    reply: Option<FfiApnsRegistration>,
    error: Option<FfiError>,
) -> FfiPushStatus {
    drover_client::push_status(
        wanted,
        permitted,
        has_token,
        apple_error.as_deref(),
        reply,
        error.as_ref(),
    )
}

#[uniffi::export]
impl DroverFfiClient {
    /// `POST /api/v1/push/apns` with the token bytes Apple issued.
    pub async fn register_apns(
        &self,
        token: Vec<u8>,
        env: FfiApnsEnv,
        device_id: String,
    ) -> Result<FfiApnsRegistration, FfiError> {
        let request = async move |c: DroverClient| c.register_apns(&apns_token_hex(&token), env, &device_id).await;
        self.call(request, |reply| reply).await
    }

    /// `POST /api/v1/push/apns/activity` with the token bytes `ActivityKit` issued.
    pub async fn register_apns_activity(
        &self,
        token: Vec<u8>,
        env: FfiApnsEnv,
        device_id: String,
        activity: FfiActivityToken,
    ) -> Result<FfiApnsRegistration, FfiError> {
        let request = async move |c: DroverClient| {
            let token = apns_token_hex(&token);
            c.register_apns_activity(&token, env, &device_id, &activity).await
        };
        self.call(request, |reply| reply).await
    }

    /// `DELETE /api/v1/push/apns` for this device.
    pub async fn unregister_apns(&self, device_id: String) -> Result<bool, FfiError> {
        self.call(async move |c| c.unregister_apns(&device_id).await, |removed| removed)
            .await
    }

    /// `DELETE /api/v1/push/apns/activity` for one kind of token, or every activity token of this device.
    pub async fn unregister_apns_activity(
        &self,
        device_id: String,
        activity: Option<FfiActivityToken>,
    ) -> Result<bool, FfiError> {
        let request = async move |c: DroverClient| c.unregister_apns_activity(&device_id, activity.as_ref()).await;
        self.call(request, |removed| removed).await
    }

    /// Shares the reduced board with widgets at `path`; without a path it only returns the totals.
    pub async fn publish_fleet(&self, path: Option<String>, now: i64) -> Result<FfiFleetUpdate, FfiError> {
        let store = self.store.clone();
        runtime::run(async move {
            let write = move || {
                let board = store.lock().clone();
                FleetSnapshot::publish(path.map(PathBuf::from).as_deref(), &board)
            };
            let written = tokio::task::spawn_blocking(write).await;
            let update = written.map_err(|err| FfiError::Local {
                message: format!("share fleet snapshot: {err}"),
            })??;
            Ok(FfiFleetUpdate {
                glance: glance(update.snapshot, now),
                changed: update.changed,
            })
        })
        .await
    }
}
