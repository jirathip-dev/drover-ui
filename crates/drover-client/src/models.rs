//! Typed wire models for Drover's `/api/v1/*` JSON REST API.

mod jobs;
mod requests;

pub(crate) use jobs::JobsWire;
pub use jobs::{JobInfo, JobMetric, JobOpenIssue, JobRecord};
pub use requests::{
    AskAnswerRequest, AskCreateRequest, DriveRequest, EventsQuery, IssueCreateRequest, LaneControlRequest,
    OpsRepoRequest, QueueAddRequest, QueueBlockersRequest, QueueParkRequest, QueueReorderRequest, RepoPauseRequest,
};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Default lookback window in hours for `recent_done` merged issues.
pub const DEFAULT_DONE_HOURS: u64 = 24;

/// Default page size for `GET /api/v1/events`.
pub const DEFAULT_EVENTS_LIMIT: usize = 150;

/// Response from `GET /api/v1/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub ok: bool,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub sha: String,
}

/// Lifecycle stage of a queued Drover issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IssueStage {
    #[default]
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
    /// Forward-compatible fallback for stages introduced by newer Drover servers.
    #[serde(other)]
    Unknown,
}

impl IssueStage {
    /// Every [`IssueStage`] variant in canonical pipeline order.
    pub const ALL: [Self; 15] = [
        Self::Queued,
        Self::Spike,
        Self::Design,
        Self::Architect,
        Self::Impl,
        Self::Checking,
        Self::Review,
        Self::Verify,
        Self::Fix,
        Self::ReadyToMerge,
        Self::Merged,
        Self::WaitingAsk,
        Self::Parked,
        Self::Closed,
        Self::Unknown,
    ];

    /// Canonical kebab-case stage name matching Drover's wire format.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Spike => "spike",
            Self::Design => "design",
            Self::Architect => "architect",
            Self::Impl => "impl",
            Self::Checking => "checking",
            Self::Review => "review",
            Self::Verify => "verify",
            Self::Fix => "fix",
            Self::ReadyToMerge => "ready-to-merge",
            Self::Merged => "merged",
            Self::WaitingAsk => "waiting-ask",
            Self::Parked => "parked",
            Self::Closed => "closed",
            Self::Unknown => "unknown",
        }
    }

    /// Whether the issue is actively running through a pipeline stage.
    #[must_use]
    pub const fn is_in_flight(self) -> bool {
        matches!(
            self,
            Self::Spike
                | Self::Design
                | Self::Architect
                | Self::Impl
                | Self::Checking
                | Self::Review
                | Self::Verify
                | Self::Fix
                | Self::ReadyToMerge
        )
    }

    /// Whether the issue has reached a terminal stage.
    #[must_use]
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Merged | Self::Closed)
    }
}

/// Owner decision on a finished spike lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpikeDecision {
    Promote,
    Drop,
}

/// Progress of a time-boxed spike lane.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpikeState {
    #[serde(default)]
    pub timebox_secs: u64,
    #[serde(default)]
    pub branch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapup_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub findings: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<SpikeDecision>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filed: Vec<u64>,
}

/// Merge conflict recorded while updating a PR branch against the integration branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateConflict {
    pub head: String,
    #[serde(default)]
    pub files: Vec<String>,
}

/// Pass/fail verdict recorded for a specific head SHA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageVerdict {
    pub sha: String,
    pub pass: bool,
}

/// Optional multi-stage workflow metadata attached to a [`QueueEntry`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowState {
    #[serde(default)]
    pub done: Vec<String>,
    #[serde(default)]
    pub notes: BTreeMap<String, String>,
    #[serde(default)]
    pub verify: Option<StageVerdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_conflict: Option<UpdateConflict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spike: Option<SpikeState>,
}

/// One queued issue returned by `GET /api/v1/queue`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct QueueEntry {
    pub repo: String,
    pub issue: u64,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub stage: IssueStage,
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub blocked_by: Vec<u64>,
    #[serde(default)]
    pub lane: Option<String>,
    #[serde(default)]
    pub pr_number: Option<u64>,
    #[serde(default)]
    pub pr_url: Option<String>,
    #[serde(default)]
    pub pr_draft: bool,
    #[serde(default)]
    pub issue_url: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub head_sha: Option<String>,
    #[serde(default)]
    pub failed_heads: Vec<String>,
    #[serde(default)]
    pub last_verdict: Option<String>,
    #[serde(default)]
    pub waiting: Option<String>,
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub workflow: WorkflowState,
}

/// One recently merged issue (within `done_hours`, default 24h), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentDoneItem {
    pub repo: String,
    pub issue: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_number: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_sha: Option<String>,
    #[serde(default)]
    pub merged_at: i64,
}

/// Normalized response for `GET /api/v1/queue` (handles both bare array and `{items, recent_done, done_hours}`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueResponse {
    pub items: Vec<QueueEntry>,
    pub recent_done: Vec<RecentDoneItem>,
    pub done_hours: Option<u64>,
}

/// Wire helper supporting both bare array and object responses from `/api/v1/queue`.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum QueueWire {
    Wrapped {
        #[serde(default)]
        items: Vec<QueueEntry>,
        #[serde(default)]
        recent_done: Vec<RecentDoneItem>,
        #[serde(default)]
        done_hours: Option<u64>,
    },
    Bare(Vec<QueueEntry>),
}

impl From<QueueWire> for QueueResponse {
    fn from(wire: QueueWire) -> Self {
        match wire {
            QueueWire::Wrapped {
                items,
                recent_done,
                done_hours,
            } => Self {
                items,
                recent_done,
                done_hours,
            },
            QueueWire::Bare(items) => Self {
                items,
                recent_done: Vec::new(),
                done_hours: None,
            },
        }
    }
}

/// One agent lane returned by `GET /api/v1/lanes` or inside [`StatusSnapshot::active_lanes`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneInfo {
    pub name: String,
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub issue: Option<u64>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub exit: Option<i32>,
    #[serde(default)]
    pub acp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tok_s: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_pct: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_number: Option<u64>,
}

impl LaneInfo {
    /// Whether this lane is currently live (matches Drover's `LaneInfo::is_live`).
    #[must_use]
    pub fn is_live(&self) -> bool {
        matches!(
            self.state.as_str(),
            "starting" | "running" | "working" | "blocked" | "waiting-approval" | "rate-limited"
        )
    }
}

/// Response from `GET /api/v1/lanes/{name}/tail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneTail {
    pub name: String,
    #[serde(default)]
    pub tail: String,
}

/// Response from `POST /api/v1/lanes/{name}/{stop,kill}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneActionResult {
    pub ok: bool,
    pub name: String,
    pub action: String,
}

/// One owner ask returned by `GET /api/v1/asks` or `POST /api/v1/asks/{id}/answer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskRecord {
    pub id: String,
    pub repo: String,
    #[serde(default)]
    pub issue: Option<u64>,
    #[serde(default)]
    pub kind: String,
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub answer: Option<String>,
    #[serde(default)]
    pub answered_by: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub answered_at: Option<i64>,
    #[serde(default)]
    pub images: Vec<String>,
}

impl AskRecord {
    /// Whether this ask is still awaiting an answer.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.status == "open"
    }
}

/// One event returned by `GET /api/v1/events`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventRecord {
    pub seq: i64,
    pub ts: i64,
    pub repo: String,
    #[serde(default)]
    pub issue: Option<u64>,
    pub kind: String,
    #[serde(default)]
    pub actor: String,
    #[serde(default)]
    pub data: Value,
}

impl EventRecord {
    /// Serializes [`Self::data`] as compact JSON for FFI or log viewers.
    #[must_use]
    pub fn data_json(&self) -> String {
        serde_json::to_string(&self.data).unwrap_or_else(|_| "null".to_owned())
    }
}

/// One lane holding a fleet-wide heavy build slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeavyHolder {
    pub repo: String,
    #[serde(default)]
    pub issue: Option<u64>,
    pub lane: String,
    pub role: String,
}

/// Fleet-wide heavy build slot utilization.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeavySlots {
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub max: usize,
    #[serde(default)]
    pub holders: Vec<HeavyHolder>,
}

/// One Shed quota usage window (`5h`, `7d`, `30d`, `quota`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageWindow {
    pub label: String,
    pub used_pct: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

/// One Shed account and its quota snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountInfo {
    pub name: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited_until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_used_pct: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_pct: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<UsageWindow>,
    #[serde(default)]
    pub ending: bool,
    #[serde(default)]
    pub runs: u32,
}

/// Provider-grouped Shed accounts returned in [`StatusSnapshot::accounts`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSummary {
    pub provider: String,
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub rotation: Vec<String>,
    #[serde(default)]
    pub accounts: Vec<AccountInfo>,
}

/// Open pull request on the forge not currently tracked in Drover's queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalPrInfo {
    pub number: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub head_branch: String,
    #[serde(default)]
    pub base_branch: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
}

/// Status summary for one managed repository.
#[allow(
    clippy::struct_excessive_bools,
    reason = "mirrors Drover's flat RepoStatus REST JSON contract"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoStatus {
    pub name: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub integration: String,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub auto_recovery: bool,
    #[serde(default)]
    pub recovery_active: bool,
    #[serde(default)]
    pub in_flight: usize,
    #[serde(default)]
    pub effective_cap: usize,
    #[serde(default)]
    pub configured_cap: usize,
    #[serde(default)]
    pub queued: usize,
    #[serde(default)]
    pub open_asks: usize,
    #[serde(default)]
    pub web_url: String,
    #[serde(default)]
    pub max_rounds: u32,
    #[serde(default)]
    pub heavy: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_prs: Vec<ExternalPrInfo>,
}

/// Snapshot returned by `GET /api/v1/status`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StatusSnapshot {
    #[serde(default)]
    pub now: i64,
    #[serde(default)]
    pub heavy: HeavySlots,
    #[serde(default)]
    pub heavy_in_flight: usize,
    #[serde(default)]
    pub heavy_cap: usize,
    #[serde(default)]
    pub repos: Vec<RepoStatus>,
    #[serde(default)]
    pub active_lanes: Vec<LaneInfo>,
    #[serde(default)]
    pub open_asks: Vec<AskRecord>,
    #[serde(default)]
    pub recent_events: Vec<EventRecord>,
    #[serde(default)]
    pub recent_done: Vec<RecentDoneItem>,
    #[serde(default)]
    pub accounts: Vec<AccountSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<Value>,
}

/// Dashboard counters returned by `GET /api/v1/stats`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DashboardStats {
    #[serde(default)]
    pub merged_7d: usize,
    #[serde(default)]
    pub merged_daily: Vec<usize>,
    #[serde(default)]
    pub done_today: usize,
    #[serde(default)]
    pub busy: usize,
    #[serde(default)]
    pub approval: usize,
    #[serde(default)]
    pub owner: usize,
    #[serde(default)]
    pub rate_limited: usize,
    #[serde(default)]
    pub rounds_per_issue: f64,
    #[serde(default)]
    pub in_flight: usize,
    #[serde(default)]
    pub in_flight_cap: usize,
    #[serde(default)]
    pub needs_you: usize,
    #[serde(default)]
    pub in_progress: usize,
    #[serde(default)]
    pub queued: usize,
}

/// Cross-repo issue item returned by `GET /api/v1/issues`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetIssue {
    pub repo: String,
    #[serde(default)]
    pub paused: bool,
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub queued: bool,
    #[serde(default)]
    pub stage: Option<IssueStage>,
    #[serde(default)]
    pub round: u32,
    #[serde(default)]
    pub pr_number: Option<u64>,
    #[serde(default)]
    pub pr_draft: bool,
    #[serde(default)]
    pub lane: Option<String>,
    #[serde(default)]
    pub blocked_by: Vec<u64>,
    #[serde(default)]
    pub waiting: Option<String>,
}

/// Forge issue returned by `GET /api/v1/repos/{repo}/issues` or `POST /api/v1/repos/{repo}/issues`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostIssue {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub created_at: i64,
}

/// Pull request returned by `GET /api/v1/repos/{repo}/prs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostPr {
    pub number: u64,
    #[serde(default)]
    pub issue: Option<u64>,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub head_branch: String,
    #[serde(default)]
    pub head_sha: String,
    #[serde(default)]
    pub base_branch: String,
    #[serde(default)]
    pub mergeable: bool,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub url: String,
}

/// Unified diff returned by `GET /api/v1/repos/{repo}/prs/{number}/diff`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrDiff {
    pub diff: String,
}

/// One setup readiness gap reported by `GET /api/v1/setup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupGap {
    pub id: String,
    pub gap: String,
    #[serde(default)]
    pub fix: String,
    #[serde(default)]
    pub scope: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub feature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_url: Option<String>,
}

/// Setup readiness snapshot for one repo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoSetupSnapshot {
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scanned_at: Option<i64>,
    #[serde(default)]
    pub gaps: Vec<SetupGap>,
}

/// Fleet-wide setup readiness snapshot returned by `GET /api/v1/setup`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupSnapshot {
    #[serde(default)]
    pub repos: Vec<RepoSetupSnapshot>,
}

/// Result of one repo tick returned by `POST /api/v1/drive`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriveReport {
    pub repo: String,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub recovery_active: bool,
    #[serde(default)]
    pub effective_cap: usize,
    #[serde(default)]
    pub in_flight: usize,
}

/// Generic `{ "ok": true }` mutation response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OkResult {
    pub ok: bool,
}

/// Response from `DELETE /api/v1/queue/{repo}/{issue}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueRemoveResult {
    pub removed: bool,
}

/// Response from `POST /api/v1/queue/{repo}/{issue}/park`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueParkResult {
    pub ok: bool,
    pub parked: bool,
    pub changed: bool,
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(2)]
    fn verify_issue_stage_in_flight_and_terminal_disjoint() {
        let i: usize = kani::any();
        let j: usize = kani::any();
        kani::assume(i < IssueStage::ALL.len() && j < IssueStage::ALL.len());

        let a = IssueStage::ALL[i];
        let b = IssueStage::ALL[j];
        assert!(!(a.is_in_flight() && a.is_terminal()));
        assert!(!a.as_str().is_empty());
        if i != j {
            assert_ne!(a.as_str(), b.as_str());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue_stage_as_str_and_lifecycle_predicates() {
        let cases = [
            (IssueStage::Queued, "queued", false, false),
            (IssueStage::Spike, "spike", true, false),
            (IssueStage::Design, "design", true, false),
            (IssueStage::Architect, "architect", true, false),
            (IssueStage::Impl, "impl", true, false),
            (IssueStage::Checking, "checking", true, false),
            (IssueStage::Review, "review", true, false),
            (IssueStage::Verify, "verify", true, false),
            (IssueStage::Fix, "fix", true, false),
            (IssueStage::ReadyToMerge, "ready-to-merge", true, false),
            (IssueStage::Merged, "merged", false, true),
            (IssueStage::WaitingAsk, "waiting-ask", false, false),
            (IssueStage::Parked, "parked", false, false),
            (IssueStage::Closed, "closed", false, true),
            (IssueStage::Unknown, "unknown", false, false),
        ];
        for (stage, expected_str, expected_in_flight, expected_terminal) in cases {
            assert_eq!(stage.as_str(), expected_str);
            assert_eq!(stage.is_in_flight(), expected_in_flight, "{expected_str}");
            assert_eq!(stage.is_terminal(), expected_terminal, "{expected_str}");
        }
    }

    #[test]
    fn lane_ask_event_and_job_defaults_match_wire_contract() {
        for live in [
            "starting",
            "running",
            "working",
            "blocked",
            "waiting-approval",
            "rate-limited",
        ] {
            let lane = LaneInfo {
                state: live.into(),
                ..LaneInfo::default()
            };
            assert!(lane.is_live(), "{live} must be live");
        }
        for inactive in ["done", "dead", "failed", "idle", ""] {
            let lane = LaneInfo {
                state: inactive.into(),
                ..LaneInfo::default()
            };
            assert!(!lane.is_live(), "{inactive} must not be live");
        }

        let open_ask = AskRecord {
            id: "a1".into(),
            repo: "r".into(),
            issue: None,
            kind: "owner".into(),
            question: "?".into(),
            options: Vec::new(),
            status: "open".into(),
            answer: None,
            answered_by: None,
            created_at: 0,
            answered_at: None,
            images: Vec::new(),
        };
        let mut closed_ask = open_ask.clone();
        closed_ask.status = "answered".into();
        assert!(open_ask.is_open());
        assert!(!closed_ask.is_open());

        let ev = EventRecord {
            seq: 1,
            ts: 10,
            repo: "r".into(),
            issue: None,
            kind: "k".into(),
            actor: "a".into(),
            data: serde_json::json!({ "ok": true }),
        };
        assert_eq!(ev.data_json(), r#"{"ok":true}"#);

        let job: JobInfo = serde_json::from_str(r#"{"repo":"drover-ui","job":"bug-tests"}"#).unwrap();
        assert!(job.enabled, "JobInfo::enabled must default to true when omitted");
    }
}
