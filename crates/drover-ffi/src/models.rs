//! `UniFFI` 0.33 record and enum types exported to Swift 6.

mod convert;

/// Connection configuration passed from Swift to construct a [`crate::client::DroverFfiClient`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiServerConfig {
    /// Base URL of the Drover server (e.g. `https://drover.example.ts.net`).
    pub base_url: String,
    /// Optional bearer token sent via `Authorization: Bearer <token>`.
    pub bearer_token: Option<String>,
    /// Delay between SSE reconnect attempts in milliseconds (clamped to >= 100ms).
    pub retry_ms: u64,
    /// Request and SSE idle-read timeout in seconds.
    pub timeout_secs: u64,
    /// Optional path to a JSON file used as an atomic offline snapshot cache.
    pub cache_path: Option<String>,
}

/// Response from `GET /api/v1/health`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHealth {
    pub ok: bool,
    pub version: String,
    pub sha: String,
}

/// Live SSE connection state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiConnectionState {
    Disconnected,
    Connecting,
    Live,
    Reconnecting,
    Offline,
}

/// Decoded event from `/api/v1/stream`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStreamEvent {
    Update { reason: String, id: String },
    Other { event: String, data: String, id: String },
}

/// Lifecycle stage of a queued Drover issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiIssueStage {
    Queued,
    Spike,
    Design,
    Architect,
    Impl,
    Checking,
    Review,
    Verify,
    Fix,
    ReadyToMerge,
    Merged,
    WaitingAsk,
    Parked,
    Closed,
    Unknown,
}

/// One queued issue returned by `GET /api/v1/queue`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiQueueEntry {
    pub repo: String,
    pub issue: u64,
    pub position: i64,
    pub stage: FfiIssueStage,
    pub round: u32,
    pub blocked_by: Vec<u64>,
    pub lane: Option<String>,
    pub pr_number: Option<u64>,
    pub pr_url: Option<String>,
    #[uniffi(default = false)]
    pub pr_draft: bool,
    pub issue_url: Option<String>,
    pub title: Option<String>,
    pub head_sha: Option<String>,
    pub failed_heads: Vec<String>,
    pub last_verdict: Option<String>,
    pub waiting: Option<String>,
    pub updated_at: i64,
    pub is_spike: bool,
}

/// One recently merged issue (within `done_hours`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiRecentDone {
    pub repo: String,
    pub issue: u64,
    pub title: Option<String>,
    pub pr_number: Option<u64>,
    pub merge_sha: Option<String>,
    pub merged_at: i64,
}

/// Normalized response for `GET /api/v1/queue`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiQueueResponse {
    pub items: Vec<FfiQueueEntry>,
    pub recent_done: Vec<FfiRecentDone>,
    pub done_hours: Option<u64>,
}

/// One agent lane with live telemetry.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLaneInfo {
    pub name: String,
    pub repo: Option<String>,
    pub issue: Option<u64>,
    pub role: Option<String>,
    pub state: String,
    pub cwd: String,
    pub exit: Option<i32>,
    pub acp: Option<String>,
    pub account: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub since: Option<i64>,
    pub tok_s: Option<u64>,
    pub rss_bytes: Option<u64>,
    pub cpu_pct: Option<u64>,
    pub branch: Option<String>,
    pub pr_number: Option<u64>,
    pub is_live: bool,
}

/// Log tail returned by `GET /api/v1/lanes/{name}/tail`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLaneTail {
    pub name: String,
    pub tail: String,
}

/// Result of `POST /api/v1/lanes/{name}/{stop,kill}`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLaneActionResult {
    pub ok: bool,
    pub name: String,
    pub action: String,
}

/// One owner ask card.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiAskRecord {
    pub id: String,
    pub repo: String,
    pub issue: Option<u64>,
    pub kind: String,
    pub question: String,
    pub options: Vec<String>,
    pub status: String,
    pub answer: Option<String>,
    pub answered_by: Option<String>,
    pub created_at: i64,
    pub answered_at: Option<i64>,
    pub images: Vec<String>,
}

/// One logbook event (`data_json` preserves the structured JSON payload).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiEventRecord {
    pub seq: i64,
    pub ts: i64,
    pub repo: String,
    pub issue: Option<u64>,
    pub kind: String,
    pub actor: String,
    pub data_json: String,
}

/// One lane holding a heavy build slot.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHeavyHolder {
    pub repo: String,
    pub issue: Option<u64>,
    pub lane: String,
    pub role: String,
}

/// Fleet-wide heavy build slot usage.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHeavySlots {
    pub active: u64,
    pub max: u64,
    pub holders: Vec<FfiHeavyHolder>,
}

/// One Shed quota window (`5h`, `7d`, `30d`, `quota`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiUsageWindow {
    pub label: String,
    pub used_pct: u32,
    pub resets_at: Option<u64>,
}

/// One Shed account and its quota snapshot.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiAccountInfo {
    pub name: String,
    pub state: String,
    pub limited_until: Option<u64>,
    pub max_used_pct: Option<u32>,
    pub left_pct: Option<u32>,
    pub windows: Vec<FfiUsageWindow>,
    pub ending: bool,
    pub runs: u32,
}

/// Provider-grouped Shed account rotation and headroom.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiAccountSummary {
    pub provider: String,
    pub active: Option<String>,
    pub rotation: Vec<String>,
    pub accounts: Vec<FfiAccountInfo>,
}

/// Open pull request on the forge not currently tracked in Drover's queue.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiExternalPrInfo {
    pub number: u64,
    pub title: String,
    pub head_branch: String,
    pub base_branch: String,
    pub draft: bool,
    pub issue: Option<u64>,
    pub author: Option<String>,
    pub url: String,
    pub updated_at: Option<i64>,
}

/// Status summary for one managed repo.
#[allow(
    clippy::struct_excessive_bools,
    reason = "mirrors Drover's flat RepoStatus REST JSON contract for Swift"
)]
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiRepoStatus {
    pub name: String,
    pub provider: String,
    pub slug: String,
    pub integration: String,
    pub paused: bool,
    pub auto_recovery: bool,
    pub recovery_active: bool,
    pub in_flight: u64,
    pub effective_cap: u64,
    pub configured_cap: u64,
    pub queued: u64,
    pub open_asks: u64,
    pub web_url: String,
    pub max_rounds: u32,
    pub heavy: bool,
    #[uniffi(default = [])]
    pub external_prs: Vec<FfiExternalPrInfo>,
}

/// Snapshot returned by `GET /api/v1/status`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiStatusSnapshot {
    pub now: i64,
    pub heavy: FfiHeavySlots,
    pub heavy_in_flight: u64,
    pub heavy_cap: u64,
    pub repos: Vec<FfiRepoStatus>,
    pub active_lanes: Vec<FfiLaneInfo>,
    pub open_asks: Vec<FfiAskRecord>,
    pub recent_events: Vec<FfiEventRecord>,
    pub recent_done: Vec<FfiRecentDone>,
    pub accounts: Vec<FfiAccountSummary>,
}

/// Dashboard counters returned by `GET /api/v1/stats`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiDashboardStats {
    pub merged_7d: u64,
    pub merged_daily: Vec<u64>,
    pub done_today: u64,
    pub busy: u64,
    pub approval: u64,
    pub owner: u64,
    pub rate_limited: u64,
    pub rounds_per_issue: f64,
    pub in_flight: u64,
    pub in_flight_cap: u64,
    pub needs_you: u64,
    pub in_progress: u64,
    pub queued: u64,
}

/// Cross-repo issue returned by `GET /api/v1/issues`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiFleetIssue {
    pub repo: String,
    pub paused: bool,
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: String,
    pub labels: Vec<String>,
    pub url: String,
    pub queued: bool,
    pub stage: Option<FfiIssueStage>,
    pub round: u32,
    pub pr_number: Option<u64>,
    #[uniffi(default = false)]
    pub pr_draft: bool,
    pub lane: Option<String>,
    pub blocked_by: Vec<u64>,
    pub waiting: Option<String>,
}

/// Issue created via `POST /api/v1/repos/{repo}/issues`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHostIssue {
    pub number: u64,
    pub title: String,
    pub body: String,
    pub state: String,
    pub labels: Vec<String>,
    pub url: String,
    pub created_at: i64,
}

/// Pull request returned by `GET /api/v1/repos/{repo}/prs`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiHostPr {
    pub number: u64,
    pub issue: Option<u64>,
    pub title: String,
    pub body: String,
    pub state: String,
    pub head_branch: String,
    pub head_sha: String,
    pub base_branch: String,
    pub mergeable: bool,
    pub draft: bool,
    pub url: String,
}

/// One setup readiness gap.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSetupGap {
    pub id: String,
    pub gap: String,
    pub fix: String,
    pub scope: String,
    pub required: bool,
    pub feature: String,
}

/// Setup readiness snapshot for one repo.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiRepoSetup {
    pub repo: String,
    pub scanned_at: Option<i64>,
    pub gaps: Vec<FfiSetupGap>,
}

/// Fleet-wide setup readiness snapshot.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiSetupSnapshot {
    pub repos: Vec<FfiRepoSetup>,
}

/// Result of one repo tick from `POST /api/v1/drive`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiDriveReport {
    pub repo: String,
    pub actions: Vec<String>,
    pub recovery_active: bool,
    pub effective_cap: u64,
    pub in_flight: u64,
}

/// Result of `POST /api/v1/queue/{repo}/{issue}/park`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiQueueParkResult {
    pub ok: bool,
    pub parked: bool,
    pub changed: bool,
}

/// One ratchet metric reported on a scheduled job.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiJobMetric {
    pub name: String,
    pub value: f64,
    pub prev_value: Option<f64>,
    pub unit: String,
    pub better: Option<String>,
    pub slipped: bool,
    pub history: Vec<f64>,
}

/// Open issue associated with a scheduled or ratchet job.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiJobOpenIssue {
    pub number: u64,
    pub title: String,
    pub url: String,
}

/// One scheduled or ratchet job returned by `GET /api/v1/jobs`.
#[allow(
    clippy::struct_excessive_bools,
    reason = "UniFFI record mirrors Drover /api/v1/jobs boolean fields"
)]
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiJobRecord {
    pub repo: String,
    pub job: String,
    pub kind: String,
    pub builtin: bool,
    pub ratchet: bool,
    pub enabled: bool,
    pub repo_paused: bool,
    pub interval_secs: Option<u64>,
    pub last_run_at: Option<i64>,
    pub next_run_at: Option<i64>,
    pub due: Option<bool>,
    pub status: String,
    pub active_lane: Option<String>,
    pub skip_reason: Option<String>,
    pub last_summary: Option<String>,
    pub last_tail: Option<String>,
    pub open_issue: Option<FfiJobOpenIssue>,
    pub metrics: Vec<FfiJobMetric>,
}

/// Complete board snapshot held inside [`FfiBoardState`].
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiBoardSnapshot {
    pub fetched_at: i64,
    pub status: Option<FfiStatusSnapshot>,
    pub stats: Option<FfiDashboardStats>,
    pub queue: Vec<FfiQueueEntry>,
    pub recent_done: Vec<FfiRecentDone>,
    pub done_hours: u64,
    pub lanes: Vec<FfiLaneInfo>,
    pub asks: Vec<FfiAskRecord>,
    pub events: Vec<FfiEventRecord>,
    pub issues: Vec<FfiFleetIssue>,
    pub setup: Option<FfiSetupSnapshot>,
    pub jobs: Option<Vec<FfiJobRecord>>,
}

/// Complete reduced board state pushed to Swift `@Observable` stores.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FfiBoardState {
    pub revision: u64,
    pub connection: FfiConnectionState,
    pub snapshot: FfiBoardSnapshot,
    pub stale: bool,
    pub refresh_needed: bool,
    pub last_error: Option<String>,
    pub sse_reconnects: u64,
    pub last_event_id: Option<String>,
}
