//! Pure-Rust Drover HTTP/SSE client, deterministic board state reducer, and atomic offline snapshot cache.
//!
//! Consumed directly by Wave 2 (`drover-desktop` GPUI macOS app) and wrapped by `drover-ffi` (`UniFFI 0.33`) for
//! Wave 3 (`SwiftUI` iOS/iPadOS app).

pub mod cache;
pub mod client;
pub mod error;
pub mod models;
pub use drover_sha256 as sha256;
pub mod sse;
pub mod state;
pub mod stream;

pub use cache::{CacheScope, SnapshotCache};
pub use client::{
    ClientConfig, DEFAULT_RETRY_MS, DEFAULT_TIMEOUT_SECS, DroverClient, MIN_RETRY_MS, same_server_origin, server_origin,
};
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
pub use stream::{
    SetupClock, StreamCallbacks, WatchOptions, commit_refresh_with, refresh_into_state, refresh_into_state_if,
    refresh_into_state_with_clocks, refresh_into_state_with_setup_clock, update_state_and_notify, watch_board,
    watch_board_with, watch_board_with_clocks, watch_board_with_generation,
};
