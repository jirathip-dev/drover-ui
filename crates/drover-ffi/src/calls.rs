use crate::bundles::{FfiBundle, FfiBundleHeading, FfiQueueLine, FfiQueueSlot, bundle_heading, queue_lines};
use crate::client::DroverFfiClient;
use crate::error::{FfiError, local};
use crate::event_row;
use crate::events::{
    FfiEventsEnd, FfiEventsRequest, events_button, events_can_load, events_keep_trimmed, events_load_by_themselves,
    events_note, events_screenful, events_search_pause_ms,
};
use crate::links::{
    FfiForgeItem, FfiRunBinding, forge_url, run_acknowledge, run_bind_lane, run_controllable_as_seen, run_current,
    run_observe, run_replaced, run_unconfirmed_notice,
};
use crate::look::{FfiSoftLook, quota_tone, soft_look, stage_signal};
use crate::models::{
    FfiAskRecord, FfiBadge, FfiBoardState, FfiConnectionState, FfiDashboardStats, FfiDriveReport, FfiEventRecord,
    FfiEventRow, FfiFleetIssue, FfiHealth, FfiHostIssue, FfiHostPr, FfiIssueStage, FfiJobRecord, FfiLaneActionResult,
    FfiLaneInfo, FfiLaneTail, FfiQueueEntry, FfiQueueParkResult, FfiQueueResponse, FfiRailRow, FfiRepoStatus,
    FfiServerConfig, FfiSetupSnapshot, FfiSignal, FfiStatusSnapshot, FfiStreamEvent, FfiTone,
};
use crate::overview::{
    FfiAct, FfiHeadline, FfiMark, FfiMarkLook, FfiOverview, FfiPicture, FfiPlaced, FfiPose, FfiRowPet, FfiStance,
    mark_look, overview_headline, overview_sample, pet_place, pet_pose, pet_sheet_rows, pet_shown, queue_pet_sample,
    row_pet_sample,
};
use crate::pet_settings::{
    FfiAgentPet, FfiOffer, FfiOfferText, FfiPetSettings, FfiPetWords, FfiRemoval, FfiShelfPet, pet_agent,
    pet_offer_text, pet_removal, pet_words,
};
use crate::presentation::{
    FfiActivityBlock, FfiAskButton, FfiEdge, FfiLaneField, FfiPatch, activity_blocks, ask_buttons, ask_is_approval,
    ask_text_answer, lane_model, patch_view, queue_rails, repo_host, testing_label,
};
use crate::push::{
    FfiActivityToken, FfiApnsEnv, FfiApnsRegistration, FfiDeepLink, FfiFleetCounters, FfiFleetGlance, FfiFleetUpdate,
    FfiPushAlert, FfiPushStatus, clear_fleet_snapshot, fleet_glance, fleet_needs_owner, fleet_watch_glance,
    parse_deep_link, parse_push_alert, record_fleet_push,
};
use crate::repos::{FfiHiddenRepos, FfiRepoFilter, repo_filter_label, repo_filter_scope};
use crate::toast::{FfiToastCause, toast_clears_on_recovery, toast_timeout_ms};
use crate::wire::{Cells, send};

macro_rules! boundary {
    ($($name:ident)+) => {
        $(uniffi::custom_type!($name, Vec<u8>, {
            remote,
            lower: |value| send(&value),
            try_lift: |sent| Ok(crate::wire::receive(&sent)?),
        });)+

        /// Every type that an object, callback or byte function takes or gives as JSON.
        #[cfg(feature = "bindgen")]
        pub const BOUNDARY: &[&crate::wire::Shape] = &[$(<$name as crate::wire::Wire>::SHAPE),+];
    };
}

boundary! {
    FfiActivityToken
    FfiApnsEnv
    FfiApnsRegistration
    FfiBoardState
    FfiConnectionState
    FfiEventRecord
    FfiEventsEnd
    FfiEventsRequest
    FfiHiddenRepos
    FfiLaneInfo
    FfiPicture
    FfiPushStatus
    FfiRepoFilter
    FfiRepoStatus
    FfiServerConfig
    FfiShelfPet
    FfiStance
    FfiStreamEvent
}

#[cfg(feature = "bindgen")]
macro_rules! listed {
    ($($name:ident($( $(& $lent:ident)? $($own:ident)? : $ty:ty $(| $default:tt)? ),*) -> $gives:ty;)+) => {
        &[$(crate::wire::Call {
            name: stringify!($name),
            takes: &[$( wire_part!(stringify!($($lent)? $($own)?), $ty $(, $default)?) ),*],
            gives: <$gives as crate::wire::Wire>::SHAPE,
        }),+]
    };
}

macro_rules! shared_calls {
    (
        calls { $($name:ident($( $(& $lent:ident)? $($own:ident)? : $ty:ty $(| $default:tt)? ),*) -> $gives:ty;)+ }
        tries { $($try:ident($( $(& $try_lent:ident)? $($try_own:ident)? : $try_ty:ty ),*) -> $try_gives:ty;)+ }
    ) => {
        /// Runs the shared function `name` on its arguments, a JSON array, and gives its answer as JSON.
        #[uniffi::export]
        pub fn invoke_shared(name: &str, sent: &[u8]) -> Result<Vec<u8>, FfiError> {
            let mut row = Cells::read(sent)?;
            match name {
                $(stringify!($name) => {
                    $( let $($lent)? $($own)?: $ty = row.next()?; )*
                    let answer: $gives = $name($( $(&$lent)? $($own)? ),*);
                    Ok(send(&answer))
                })+
                $(stringify!($try) => {
                    $( let $($try_lent)? $($try_own)?: $try_ty = row.next()?; )*
                    let answer: $try_gives = $try($( $(&$try_lent)? $($try_own)? ),*)?;
                    Ok(send(&answer))
                })+
                _ => Err(local(format!("no shared function {name}"))),
            }
        }

        /// The shared functions that always answer.
        #[cfg(feature = "bindgen")]
        pub const CALLS: &[crate::wire::Call] =
            listed! { $($name($( $(& $lent)? $($own)? : $ty $(| $default)? ),*) -> $gives;)+ };

        /// The shared functions that can fail.
        #[cfg(feature = "bindgen")]
        pub const TRIES: &[crate::wire::Call] =
            listed! { $($try($( $(& $try_lent)? $($try_own)? : $try_ty ),*) -> $try_gives;)+ };
    };
}

shared_calls! {
    calls {
        bundle_heading(&bundle: FfiBundle, shown: u64, now: i64) -> FfiBundleHeading;
        queue_lines(&slots: Vec<FfiQueueSlot>, &folded: Vec<String>) -> Vec<FfiQueueLine>;
        events_load_by_themselves(end: FfiEventsEnd, shown: u64, near_end: bool) -> bool;
        events_can_load(end: FfiEventsEnd) -> bool;
        events_button(end: FfiEventsEnd) -> String;
        events_note(end: FfiEventsEnd, now: i64) -> Option<String>;
        events_keep_trimmed(loading: bool, loaded: bool) -> bool;
        events_screenful() -> u64;
        events_search_pause_ms() -> u64;
        event_row(event: FfiEventRecord, &issue_title: String) -> FfiEventRow;
        run_bind_lane(lane: FfiLaneInfo) -> FfiRunBinding;
        run_observe(run: FfiRunBinding, lanes: Vec<FfiLaneInfo>) -> FfiRunBinding;
        run_current(&run: FfiRunBinding, lanes: Vec<FfiLaneInfo>) -> Option<FfiLaneInfo>;
        run_replaced(&run: FfiRunBinding, lanes: Vec<FfiLaneInfo>) -> bool;
        run_controllable_as_seen(&run: FfiRunBinding, lanes: Vec<FfiLaneInfo>) -> bool;
        run_unconfirmed_notice(&run: FfiRunBinding) -> Option<String>;
        run_acknowledge(run: FfiRunBinding) -> FfiRunBinding;
        forge_url(kind: FfiForgeItem, &repo: String, number: u64, &url: String, &provider: String, &slug: String, &base: String, &page_host: String) -> String;
        soft_look(dark: bool) -> FfiSoftLook;
        stage_signal(stage: FfiIssueStage) -> FfiSignal;
        quota_tone(left_pct: u32) -> FfiTone;
        mark_look(mark: FfiMark) -> FfiMarkLook;
        row_pet_sample(lane: FfiLaneInfo) -> Option<FfiRowPet>;
        queue_pet_sample(entry: FfiQueueEntry, lanes: Vec<FfiLaneInfo>) -> Option<FfiRowPet>;
        overview_headline(&screen: FfiOverview, fresh: bool, connection: FfiConnectionState, now: i64) -> FfiHeadline;
        overview_sample(lanes: Vec<FfiLaneInfo>, asks: Vec<FfiAskRecord>, now: i64) -> FfiOverview;
        pet_pose(act: FfiAct, moving: bool, ms: u64, mark: Option<FfiMark> | None) -> FfiPose;
        pet_shown(stance: FfiStance, pose: FfiPose) -> FfiPose;
        pet_sheet_rows(width: u32, height: u32) -> Option<u32>;
        pet_place(stance: FfiStance, size: f32) -> FfiPlaced;
        pet_words() -> FfiPetWords;
        pet_agent(&settings: FfiPetSettings, &picked: String) -> Option<FfiAgentPet>;
        pet_removal(&settings: FfiPetSettings, &id: String) -> Option<FfiRemoval>;
        pet_offer_text(&offer: FfiOffer) -> FfiOfferText;
        queue_rails(&keys: Vec<String>, &edges: Vec<FfiEdge>, focus: Option<String>, compact: bool) -> Vec<FfiRailRow>;
        testing_label() -> String;
        lane_model(&lane: FfiLaneInfo) -> Option<FfiLaneField>;
        patch_view(&raw: String) -> FfiPatch;
        activity_blocks(&raw: String, lane: bool) -> Vec<FfiActivityBlock>;
        repo_host(&provider: String) -> Option<FfiBadge>;
        ask_buttons(&ask: FfiAskRecord) -> Vec<FfiAskButton>;
        ask_is_approval(&ask: FfiAskRecord) -> bool;
        fleet_glance(&path: String, now: i64) -> Option<FfiFleetGlance>;
        fleet_watch_glance(path: Option<String>, counters: FfiFleetCounters, now: i64) -> FfiFleetGlance;
        fleet_needs_owner(counters: FfiFleetCounters) -> bool;
        parse_deep_link(&url: String) -> Option<FfiDeepLink>;
        parse_push_alert(&user_info: String) -> Option<FfiPushAlert>;
        repo_filter_label(&filter: FfiRepoFilter) -> String;
        repo_filter_scope(&filter: FfiRepoFilter) -> String;
        toast_timeout_ms(tone: FfiTone) -> u64;
        toast_clears_on_recovery(cause: FfiToastCause, connection: FfiConnectionState, stale: bool, failed: bool) -> bool;
    }
    tries {
        ask_text_answer(&ask: FfiAskRecord, &draft: String) -> Option<String>;
        record_fleet_push(&path: String, counters: FfiFleetCounters, at: i64) -> bool;
        clear_fleet_snapshot(&path: String) -> ();
    }
}

macro_rules! client_calls {
    ($($name:ident($($arg:ident : $ty:ty),*) -> $gives:ty;)+) => {
        #[uniffi::export]
        impl DroverFfiClient {
            /// Runs the client request `name` on its arguments, a JSON array, and gives its answer as JSON.
            pub async fn invoke(&self, name: String, sent: Vec<u8>) -> Result<Vec<u8>, FfiError> {
                let mut row = Cells::read(&sent)?;
                match name.as_str() {
                    $(stringify!($name) => {
                        $( let $arg: $ty = row.next()?; )*
                        let answer: $gives = Box::pin(self.$name($($arg),*)).await?;
                        Ok(send(&answer))
                    })+
                    _ => Err(local(format!("no client request {name}"))),
                }
            }
        }

        /// The requests of [`DroverFfiClient`].
        #[cfg(feature = "bindgen")]
        pub const REQUESTS: &[crate::wire::Call] = listed! { $($name($($arg: $ty),*) -> $gives;)+ };
    };
}

client_calls! {
    refresh(done_hours: u64, events_limit: u32) -> FfiBoardState;
    health() -> FfiHealth;
    status(done_hours: Option<u64>) -> FfiStatusSnapshot;
    stats() -> FfiDashboardStats;
    queue(repo: Option<String>, all: bool, done_hours: Option<u64>) -> FfiQueueResponse;
    lanes(repo: Option<String>) -> Vec<FfiLaneInfo>;
    lane_tail(name: String, lines: Option<u32>) -> FfiLaneTail;
    asks(repo: Option<String>, open: bool) -> Vec<FfiAskRecord>;
    events(repo: Option<String>, limit: Option<u32>, before_seq: Option<i64>, kinds: Vec<String>) -> Vec<FfiEventRecord>;
    issues(repo: Option<String>, open: bool) -> Vec<FfiFleetIssue>;
    repo_prs(repo: String, open: bool) -> Vec<FfiHostPr>;
    pr_diff(repo: String, number: u64) -> String;
    setup(repo: Option<String>) -> FfiSetupSnapshot;
    answer_ask(id: String, choice: String, actor: Option<String>) -> FfiAskRecord;
    mark_pr_ready(repo: String, number: u64) -> ();
    queue_add(repo: String, issue: u64, spike: bool, spike_timebox_secs: Option<u64>, actor: Option<String>, from_pr: Option<u64>) -> FfiQueueEntry;
    queue_remove(repo: String, issue: u64) -> bool;
    queue_reorder(repo: String, order: Vec<u64>, actor: Option<String>) -> bool;
    queue_set_blockers(repo: String, issue: u64, blockers: Vec<u64>, actor: Option<String>) -> bool;
    queue_set_parked(repo: String, issue: u64, parked: bool, actor: Option<String>) -> FfiQueueParkResult;
    lane_stop(name: String, actor: Option<String>) -> FfiLaneActionResult;
    lane_kill(name: String, actor: Option<String>) -> FfiLaneActionResult;
    lane_control_bound(run: FfiRunBinding, kill: bool, actor: Option<String>) -> FfiLaneActionResult;
    set_repo_paused(repo: String, paused: bool, actor: Option<String>) -> FfiRepoStatus;
    drive(repo: Option<String>) -> Vec<FfiDriveReport>;
    create_issue(repo: String, title: String, body: String, labels: Vec<String>, enqueue: bool, actor: Option<String>) -> FfiHostIssue;
    ops_housekeep() -> String;
    ops_mirror_sync(repo: Option<String>, force: Option<bool>) -> String;
    ops_mirror_watch(repo: Option<String>, force: Option<bool>) -> String;
    ops_jobs_run(repo: Option<String>, force: Option<bool>) -> String;
    jobs(repo: Option<String>) -> Vec<FfiJobRecord>;
    run_job(repo: String, job: String, force: bool) -> String;
    choose_pet(agent: String, pet: String) -> ();
    add_pet_link(link: String) -> FfiShelfPet;
    remove_pet(id: String) -> ();
    unregister_apns(device_id: String) -> bool;
    unregister_apns_activity(device_id: String, activity: Option<FfiActivityToken>) -> bool;
    publish_fleet(path: Option<String>, now: i64) -> FfiFleetUpdate;
}
