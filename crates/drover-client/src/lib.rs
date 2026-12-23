#[cfg(not(target_arch = "wasm32"))]
pub mod cache;
pub mod client;
pub mod error;
pub mod icons;
pub mod models;
pub mod presentation;
pub use drover_sha256 as sha256;
pub mod sse;
pub mod state;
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
pub use error::ClientError;
pub use models::{
    AccountInfo, AccountSummary, AskAnswerRequest, AskCreateRequest, AskRecord, DEFAULT_DONE_HOURS,
    DEFAULT_EVENTS_LIMIT, DashboardStats, DriveReport, DriveRequest, EventRecord, EventsQuery, ExternalPrInfo,
    FleetIssue, HealthResponse, HeavyHolder, HeavySlots, HostIssue, HostPr, IssueCreateRequest, IssueStage, JobInfo,
    JobMetric, JobOpenIssue, JobRecord, LaneActionResult, LaneControlRequest, LaneInfo, LaneTail, OkResult,
    OpsRepoRequest, PrDiff, QueueAddRequest, QueueBlockersRequest, QueueEntry, QueueParkRequest, QueueParkResult,
    QueueRemoveResult, QueueReorderRequest, QueueResponse, RecentDoneItem, RepoPauseRequest, RepoSetupSnapshot,
    RepoStatus, SetupGap, SetupSnapshot, SpikeDecision, SpikeState, StageVerdict, StatusSnapshot, UpdateConflict,
    UsageWindow, WorkflowState,
};
pub use sha256::{Sha256Hasher, sha256_file, sha256_hex};
pub use sse::{MAX_FRAME, SseEvent, SseFrame, SseParser};
pub use state::{
    BoardSnapshot, BoardState, ConnectionState, DEFAULT_MAX_EVENTS, DEFAULT_MAX_PAGINATED_EVENTS,
    DEFAULT_MAX_RETAINED_EVENTS, EventsPageOutcome, ReducerAction, StateChange, fold_live_events,
    fold_live_events_bounded, merge_events, merge_events_bounded,
};
#[cfg(not(target_arch = "wasm32"))]
pub use stream::{
    SetupClock, StreamCallbacks, WatchOptions, commit_refresh_with, refresh_into_state, refresh_into_state_if,
    refresh_into_state_with_clocks, refresh_into_state_with_setup_clock, update_state_and_notify, watch_board,
    watch_board_with, watch_board_with_clocks, watch_board_with_generation,
};

/// Event chips shared by desktop and Apple. A failure also appears in Important.
#[must_use]
pub fn event_in_group(kind: &str, body: &str, group: &str) -> bool {
    let ask = kind.starts_with("ask") || kind == "needs-decision";
    match group {
        "all" => true,
        "important" => {
            ask || matches!(kind, "merged" | "pr-opened" | "conflict")
                || kind.contains("fail")
                || kind.contains("error")
                || (kind == "verdict" && body.starts_with("FAIL"))
        }
        "asks" => ask,
        "merges" => kind == "merged",
        "checks" => {
            kind == "verdict"
                || ["check", "gate", "review", "verify"]
                    .iter()
                    .any(|p| kind.starts_with(p))
        }
        "lanes" => kind.contains("lane") || kind.contains("spawn") || kind == "run-done",
        "queue" => ["issue", "stage", "queue", "pr-"].iter().any(|p| kind.starts_with(p)),
        _ => kind == group,
    }
}

#[cfg(test)]
#[allow(dead_code, reason = "shared harness: each test module uses a subset")]
mod sim;

#[cfg(test)]
mod parity {
    #[test]
    fn shared_event_cases() {
        let cases: Vec<(String, String, Vec<String>)> =
            serde_json::from_str(include_str!("../../../scripts/event-cases.json")).expect("valid event fixtures");
        for (kind, body, expected) in cases {
            for group in ["important", "asks", "merges", "checks", "lanes", "queue"] {
                assert_eq!(
                    super::event_in_group(&kind, &body, group),
                    expected.iter().any(|g| g == group),
                    "{kind} in {group}"
                );
            }
        }
    }
}
