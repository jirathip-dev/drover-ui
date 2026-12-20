//! Pure-Rust Drover HTTP/SSE client, deterministic board state reducer, and atomic offline snapshot cache.
//!
//! Consumed directly by Wave 2 (`drover-desktop` GPUI macOS app) and wrapped by `drover-ffi` (`UniFFI 0.33`) for
//! Wave 3 (`SwiftUI` iOS/iPadOS app).

pub mod cache;
pub mod client;
pub mod error;
pub mod models;
pub mod sse;
pub mod state;
pub mod stream;

pub use cache::SnapshotCache;
pub use client::{ClientConfig, DEFAULT_RETRY_MS, DEFAULT_TIMEOUT_SECS, DroverClient, MIN_RETRY_MS};
pub use error::ClientError;
pub use models::{
    AskAnswerRequest, AskCreateRequest, AskRecord, DEFAULT_DONE_HOURS, DEFAULT_EVENTS_LIMIT, DashboardStats,
    DriveReport, DriveRequest, EventRecord, EventsQuery, FleetIssue, HealthResponse, HostIssue, HostPr,
    IssueCreateRequest, IssueStage, LaneActionResult, LaneControlRequest, LaneInfo, LaneTail, OkResult, OpsRepoRequest,
    PrDiff, QueueAddRequest, QueueBlockersRequest, QueueEntry, QueueParkRequest, QueueParkResult, QueueRemoveResult,
    QueueReorderRequest, QueueResponse, RecentDoneItem, RepoPauseRequest, RepoSetupSnapshot, RepoStatus, SetupGap,
    SetupSnapshot, SpikeDecision, SpikeState, StageVerdict, StatusSnapshot, UpdateConflict, UsageWindow, WorkflowState,
};
pub use sse::{MAX_FRAME, SseEvent, SseFrame, SseParser};
pub use state::{
    BoardSnapshot, BoardState, ConnectionState, ReducerAction, StateChange, fold_live_events, merge_events,
};
pub use stream::{StreamCallbacks, WatchOptions, refresh_into_state, watch_board};
