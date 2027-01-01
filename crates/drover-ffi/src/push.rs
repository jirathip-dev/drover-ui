use std::path::{Path, PathBuf};

use drover_client::glance::FLEET_PETS;
use drover_client::icons::Icon;
use drover_client::{
    ActivityToken, ApnsEnv, ApnsRegistration, BoardSnapshot, DeepLink, DroverClient, FleetCounters, FleetCrew,
    FleetPet, FleetSnapshot, PushAlert, PushStatus, apns_token_hex,
};
use drover_presentation::overview::{self, Opens, Overview};
use drover_presentation::{fmt_age, signal};

use crate::client::DroverFfiClient;
use crate::error::{FfiError, local};
use crate::models::{FfiIcon, FfiTone, to_u64};
use crate::overview::FfiPicture;
use crate::runtime;

ffi_remote! {
    /// See [`ApnsEnv`].
    pub enum FfiApnsEnv = ApnsEnv {
        Sandbox,
        Production,
    }

    /// See [`ActivityToken`].
    pub enum FfiActivityToken = ActivityToken {
        Start,
        Update { activity_id: String, pinned: bool },
    }

    /// See [`ApnsRegistration`].
    pub struct FfiApnsRegistration = ApnsRegistration {
        pub registered: bool,
        pub enabled: bool,
    }

    /// See [`PushStatus`].
    pub struct FfiPushStatus = PushStatus {
        pub on: bool,
        pub note: String,
    }

    /// See [`DeepLink`].
    pub enum FfiDeepLink = DeepLink {
        Ask { id: String },
        Status,
        Lanes,
        Fleet,
    }

    /// See [`PushAlert`].
    pub struct FfiPushAlert = PushAlert {
        pub link: FfiDeepLink,
        pub shown_in_app: bool,
    }

    /// See [`FleetCounters`].
    pub struct FfiFleetCounters = FleetCounters {
        pub open_asks: u64,
        pub active_lanes: u64,
        pub checking: u64,
        pub alerts: u64,
    }
}

ffi_record! {
    /// One working lane on a widget: a still pet and the icon of its stage, or the amber one when it needs the owner.
    pub FfiFleetPet from |v: FleetPet| pre {
        let mark = signal::widget(if v.needs { Icon::Alert } else { v.icon });
    } {
        pub picture: FfiPicture = FfiPicture { id: v.id, sheet: v.sheet },
        /// Row of the pet's picture that shows what it does.
        pub row: u32,
        pub icon: FfiIcon = mark.icon.into(),
        pub tone: FfiTone = mark.tone.into(),
        /// What a screen reader says instead of the icon.
        pub label: String = mark.label,
    }
}

ffi_record! {
    /// The fleet ready to draw on a widget.
    pub FfiFleetGlance from |v: (FleetSnapshot, i64)| pre {
        let (fleet, now) = v;
        let alerts = fleet.counters.alerts;
        let shown_at = fleet.shown_at();
        let warned = fleet.needs() > 0 && alerts > 0;
        let plural = if alerts == 1 { "" } else { "s" };
    } {
        pub counters: FfiFleetCounters = fleet.counters,
        /// The one amber number; see [`FleetSnapshot::needs`].
        pub needs: u64 = fleet.needs(),
        pub headline: String = fleet.headline(),
        /// Said beside `needs`, because the headline then leaves the warnings out.
        pub warnings: Option<String> = warned.then(|| format!("{alerts} warning{plural}")),
        /// What a tap opens.
        pub url: String = fleet.link().url(),
        pub lanes: Vec<FfiFleetPet> = fleet.lanes.iter().cloned().map(Into::into).collect(),
        /// Working lanes without a pet in `lanes`.
        pub more: u64 = fleet.counters.active_lanes.saturating_sub(to_u64(fleet.lanes.len())),
        /// When the oldest thing shown was read.
        pub updated_at: i64 = shown_at,
        /// Whether something shown comes from the last board, so a Live Activity must say its age.
        pub keeps_board: bool = fleet.keeps_board(),
        pub age: String = fmt_age(shown_at, now),
        pub stale: bool = fleet.is_stale(now),
    }
}

/// Outcome of publishing the board to the App Group; `glance` is `nil` until a board has loaded.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiFleetUpdate {
    pub glance: Option<FfiFleetGlance>,
    pub changed: bool,
}

fn glance(snapshot: FleetSnapshot, now: i64) -> FfiFleetGlance {
    (snapshot, now).into()
}

fn crew(board: &BoardSnapshot) -> FleetCrew {
    let screen = Overview::new(board);
    let others = screen.items.iter().filter(|item| item.opens != Opens::Requests);
    let other_needs = to_u64(others.count());
    let (calling, calm): (Vec<_>, Vec<_>) = screen.lanes.into_iter().partition(|pet| pet.needs);
    let lanes = calling.into_iter().chain(calm).take(FLEET_PETS);
    FleetCrew {
        other_needs,
        lanes: lanes
            .map(|pet| FleetPet {
                row: pet.act.row(),
                id: pet.picture.id,
                sheet: pet.picture.sheet,
                icon: overview::stage_icon(board, &pet.lane).unwrap_or(Icon::Dot),
                needs: pet.needs,
            })
            .collect(),
    }
}

/// Reads the snapshot the app shared through its App Group, or `nil` when there is none.
#[uniffi::export]
#[must_use]
pub fn fleet_glance(path: &str, now: i64) -> Option<FfiFleetGlance> {
    let shared = FleetSnapshot::load(Path::new(path))?;
    (shared.updated_at > 0).then(|| glance(shared, now))
}

/// Draws the counters of a Live Activity over the pets the app shared last. `path` is `nil` without an App Group.
#[uniffi::export]
#[must_use]
pub fn fleet_watch_glance(path: Option<String>, counters: FfiFleetCounters, now: i64) -> FfiFleetGlance {
    let shared = path.and_then(|path| FleetSnapshot::load(Path::new(&path)));
    glance(FleetSnapshot::pushed(shared, counters, now), now)
}

/// The still picture kept for a widget at this row, or `nil` when the app has not drawn it yet.
#[uniffi::export]
#[must_use]
pub fn fleet_picture(path: &str, picture: &FfiPicture, row: u32) -> Option<Vec<u8>> {
    std::fs::read(FleetSnapshot::picture(Path::new(path), source(picture), row)).ok()
}

/// Keeps one still picture for widgets and drops the ones no shared lane uses.
#[uniffi::export]
pub fn keep_fleet_picture(path: &str, picture: &FfiPicture, row: u32, png: &[u8]) -> Result<(), FfiError> {
    FleetSnapshot::keep_picture(Path::new(path), source(picture), row, png)
}

fn source(picture: &FfiPicture) -> &str {
    picture.sheet.as_deref().unwrap_or(&picture.id)
}

/// Whether the counters hold anything waiting on the owner.
#[uniffi::export]
#[must_use]
pub fn fleet_needs_owner(counters: FfiFleetCounters) -> bool {
    counters.needs_owner()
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
                let crew = crew(&board.snapshot);
                FleetSnapshot::publish(path.map(PathBuf::from).as_deref(), &board, crew)
            };
            let written = tokio::task::spawn_blocking(write).await;
            let update = written.map_err(|err| local(format!("share fleet snapshot: {err}")))??;
            Ok(FfiFleetUpdate {
                glance: (update.snapshot.updated_at > 0).then(|| glance(update.snapshot, now)),
                changed: update.changed,
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drover_client::{BoardState, ReducerAction};

    fn board(lanes: usize) -> Result<BoardSnapshot, serde_json::Error> {
        let agents = ["claude", "antigravity-acp", "secret-agent"];
        let lanes: Vec<_> = (0..lanes)
            .zip(agents.into_iter().cycle())
            .map(|(n, agent)| {
                serde_json::json!({"name": format!("drv-vault-{n}"), "repo": "vault", "issue": n, "acp": agent,
                    "role": if n == 1 { "secret-job" } else { "fix" }, "state": "working"})
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "fetched_at": 100,
            "lanes": lanes,
            "asks": [{"id": "q1", "repo": "vault", "issue": 7, "question": "Ship the vault?", "status": "open"}],
            "queue": [{"repo": "vault", "issue": 1, "title": "Vault title"}],
        }))
    }

    #[test]
    fn a_widget_gets_few_pets_with_the_ones_that_need_you_first() -> Result<(), Box<dyn std::error::Error>> {
        let shared = crew(&board(8)?);
        assert_eq!((shared.lanes.len(), shared.other_needs), (FLEET_PETS, 0));
        let state = BoardState {
            snapshot: board(8)?,
            ..BoardState::default()
        };
        let shown = glance(FleetSnapshot::publish(None, &state, shared)?.snapshot, 160);
        let marks: Vec<_> = shown.lanes.iter().map(|pet| (pet.label.as_str(), pet.row)).collect();
        let fixing = ("Fixing", 7);
        assert_eq!(
            marks,
            [("Needs you", 6), ("Job", 7), ("Working", 7), fixing, fixing, fixing]
        );
        assert_eq!(shown.lanes.first().map(|pet| pet.tone), Some(FfiTone::Need));
        assert_eq!((shown.needs, shown.more, shown.warnings), (1, 2, None));
        assert_eq!((shown.age.as_str(), shown.url.as_str()), ("1m", "drover://asks/q1"));
        assert_eq!(crew(&BoardSnapshot::default()), FleetCrew::default());
        Ok(())
    }

    #[test]
    fn a_locked_screen_learns_no_name_from_the_shared_file() -> Result<(), Box<dyn std::error::Error>> {
        let board = board(3)?;
        let shared = crew(&board);
        let state = BoardState {
            snapshot: board,
            ..BoardState::default()
        };
        let saved = serde_json::to_string(&FleetSnapshot::publish(None, &state, shared)?.snapshot)?;
        for private in ["vault", "Vault", "secret", "drv-"] {
            assert!(!saved.contains(private), "{private} in {saved}");
        }
        Ok(())
    }

    #[test]
    fn a_live_activity_draws_its_counters_over_the_shared_pets() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("drover-ffi-watch-{}", std::process::id()));
        let path = dir.join("fleet.json");
        let state = BoardState {
            snapshot: board(3)?,
            ..BoardState::default()
        };
        FleetSnapshot::publish(Some(&path), &state, crew(&state.snapshot))?;
        let file = path.display().to_string();
        let counters = FfiFleetCounters {
            open_asks: 3,
            active_lanes: 2,
            alerts: 1,
            ..FfiFleetCounters::default()
        };
        let shown = fleet_watch_glance(Some(file.clone()), counters, 400);
        assert_eq!((shown.needs, shown.lanes.len(), shown.more), (3, 2, 0));
        assert_eq!((shown.updated_at, shown.age.as_str()), (100, "5m"));
        assert_eq!(shown.warnings.as_deref(), Some("1 warning"));
        let pet = shown.lanes.first().ok_or("no pet")?;
        assert_eq!(fleet_picture(&file, &pet.picture, pet.row), None);
        assert_eq!(keep_fleet_picture(&file, &pet.picture, pet.row, b"png"), Ok(()));
        assert_eq!(fleet_picture(&file, &pet.picture, pet.row), Some(b"png".to_vec()));
        assert!(keep_fleet_picture(&file, &pet.picture, pet.row, &[]).is_err());
        let other = FfiPicture {
            id: "other".into(),
            sheet: None,
        };
        assert_eq!(fleet_picture(&file, &other, pet.row), None);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_first_push_is_shown_once_it_has_a_time() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("drover-ffi-first-push-{}", std::process::id()));
        let file = dir.join("fleet.json").display().to_string();
        for (at, updated_at) in [(0, None), (1, Some(1))] {
            record_fleet_push(&file, FfiFleetCounters::default(), at)?;
            assert_eq!(fleet_glance(&file, 60).map(|shown| shown.updated_at), updated_at);
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn a_question_the_fleet_screen_could_not_read_is_never_quiet() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("drover-ffi-unread-{}", std::process::id()));
        let path = dir.join("fleet.json");
        let answer = |unreadable| serde_json::from_value(serde_json::json!({"ok": false, "unreadable": unreadable}));
        let calm = BoardSnapshot {
            asks: Vec::new(),
            needs_you: answer(serde_json::json!([]))?,
            ..board(1)?
        };
        let failed = BoardSnapshot {
            needs_you_error: Some("busy".into()),
            ..board(1)?
        };
        let unreadable = BoardSnapshot {
            needs_you: answer(serde_json::json!([{"source": "asks", "detail": "busy"}]))?,
            ..board(1)?
        };
        for asked in [failed, unreadable] {
            let mut state = BoardState::default();
            state.reduce(ReducerAction::SnapshotReceived(calm.clone()));
            let before = FleetSnapshot::publish(Some(&path), &state, crew(&state.snapshot))?.snapshot;
            assert_eq!((before.needs(), before.link()), (0, DeepLink::Fleet));

            state.reduce(ReducerAction::SnapshotReceived(asked));
            let screen = Overview::new(&state.snapshot);
            assert_eq!((screen.items.len(), screen.unread.len()), (0, 1));
            let widget = FleetSnapshot::publish(Some(&path), &state, crew(&state.snapshot))?.snapshot;
            let counters = FfiFleetCounters {
                open_asks: 1,
                active_lanes: 1,
                ..FfiFleetCounters::default()
            };
            let pushed = fleet_watch_glance(Some(path.display().to_string()), counters, 160);
            for shown in [glance(widget, 160), pushed] {
                assert_eq!((shown.needs, shown.headline.as_str()), (1, "1 needs you"));
                assert_eq!(shown.url, "drover://asks/q1");
            }
            std::fs::remove_dir_all(&dir)?;
        }
        Ok(())
    }

    #[test]
    fn a_live_activity_tells_the_age_of_needs_it_keeps_without_lanes() -> Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("drover-ffi-needs-{}", std::process::id()));
        let path = dir.join("fleet.json");
        let state = BoardState {
            snapshot: board(0)?,
            ..BoardState::default()
        };
        let stuck = FleetCrew {
            other_needs: 2,
            ..FleetCrew::default()
        };
        FleetSnapshot::publish(Some(&path), &state, stuck)?;
        let shown = fleet_watch_glance(Some(path.display().to_string()), FfiFleetCounters::default(), 7_300);
        assert_eq!((shown.needs, shown.lanes.len(), shown.keeps_board), (2, 0, true));
        assert_eq!((shown.age.as_str(), shown.stale), ("2h", true));
        assert!(!fleet_watch_glance(None, FfiFleetCounters::default(), 7_300).keeps_board);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
