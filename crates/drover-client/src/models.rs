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

/// Defines a wire struct whose fields receive `#[serde(default)]` unless marked `@req`,
/// preserving declaration order for JSON serialization and `Debug` output.
macro_rules! wire_struct {
    (@emit $(#[$meta:meta])* pub struct $name:ident [ $($acc:tt)* ]) => {
        $(#[$meta])*
        pub struct $name { $($acc)* }
    };
    (@emit $(#[$meta:meta])* pub struct $name:ident [ $($acc:tt)* ] $(#[$fmeta:meta])* @req pub $f:ident : $ty:ty $(, $($rest:tt)*)?) => {
        wire_struct!(@emit $(#[$meta])* pub struct $name [ $($acc)* $(#[$fmeta])* pub $f: $ty, ] $($($rest)*)?);
    };
    (@emit $(#[$meta:meta])* pub struct $name:ident [ $($acc:tt)* ] $(#[$fmeta:meta])* pub $f:ident : $ty:ty $(, $($rest:tt)*)?) => {
        wire_struct!(@emit $(#[$meta])* pub struct $name [ $($acc)* $(#[$fmeta])* #[serde(default)] pub $f: $ty, ] $($($rest)*)?);
    };
    ($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* }) => {
        wire_struct!(@emit $(#[$meta])* pub struct $name [] $($body)*);
    };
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

wire_struct! {
    /// Response from `GET /api/v1/health`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct HealthResponse { @req pub ok: bool, pub version: String, pub sha: String }
}

/// Progress of a time-boxed spike lane.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpikeState {
    pub timebox_secs: u64,
    pub branch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrapup_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub findings: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision: Option<SpikeDecision>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub filed: Vec<u64>,
}

wire_struct! {
    /// Merge conflict recorded while updating a PR branch against the integration branch.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct UpdateConflict { @req pub head: String, pub files: Vec<String> }
}

/// Pass/fail verdict recorded for a specific head SHA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageVerdict {
    pub sha: String,
    pub pass: bool,
}

/// Optional multi-stage workflow metadata attached to a [`QueueEntry`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkflowState {
    pub done: Vec<String>,
    pub notes: BTreeMap<String, String>,
    pub verify: Option<StageVerdict>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_conflict: Option<UpdateConflict>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spike: Option<SpikeState>,
}

wire_struct! {
    /// One queued issue returned by `GET /api/v1/queue`.
    #[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
    pub struct QueueEntry {
        @req pub repo: String, @req pub issue: u64,
        pub position: i64, pub stage: IssueStage, pub round: u32, pub blocked_by: Vec<u64>,
        pub lane: Option<String>, pub pr_number: Option<u64>, pub pr_url: Option<String>,
        pub pr_draft: bool, pub issue_url: Option<String>, pub title: Option<String>,
        pub head_sha: Option<String>, pub failed_heads: Vec<String>, pub last_verdict: Option<String>,
        pub waiting: Option<String>, pub updated_at: i64, pub workflow: WorkflowState,
    }
}

wire_struct! {
    /// One recently merged issue (within `done_hours`, default 24h), newest first.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RecentDoneItem {
        @req pub repo: String, @req pub issue: u64,
        #[serde(skip_serializing_if = "Option::is_none")] pub title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub pr_number: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")] pub merge_sha: Option<String>,
        pub merged_at: i64,
    }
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

wire_struct! {
    /// One agent lane returned by `GET /api/v1/lanes` or inside [`StatusSnapshot::active_lanes`].
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LaneInfo {
        @req pub name: String,
        pub repo: Option<String>, pub issue: Option<u64>, pub role: Option<String>,
        pub state: String, pub cwd: String, pub exit: Option<i32>, pub acp: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub account: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub effort: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub since: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")] pub tok_s: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")] pub rss_bytes: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")] pub cpu_pct: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")] pub branch: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub pr_number: Option<u64>,
    }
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

wire_struct! {
    /// Response from `GET /api/v1/lanes/{name}/tail`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct LaneTail { @req pub name: String, pub tail: String }
}

/// Response from `POST /api/v1/lanes/{name}/{stop,kill}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneActionResult {
    pub ok: bool,
    pub name: String,
    pub action: String,
}

wire_struct! {
    /// One owner ask returned by `GET /api/v1/asks` or `POST /api/v1/asks/{id}/answer`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct AskRecord {
        @req pub id: String, @req pub repo: String, pub issue: Option<u64>, pub kind: String,
        @req pub question: String, pub options: Vec<String>, pub status: String,
        pub answer: Option<String>, pub answered_by: Option<String>, pub created_at: i64,
        pub answered_at: Option<i64>, pub images: Vec<String>,
    }
}

impl AskRecord {
    /// Whether this ask is still awaiting an answer.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.status == "open"
    }
}

wire_struct! {
    /// One event returned by `GET /api/v1/events`.
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    pub struct EventRecord {
        @req pub seq: i64, @req pub ts: i64, @req pub repo: String, pub issue: Option<u64>,
        @req pub kind: String, pub actor: String, pub data: Value,
    }
}

impl EventRecord {
    /// Serializes [`Self::data`] as compact JSON for FFI or log viewers.
    #[must_use]
    pub fn data_json(&self) -> String {
        serde_json::to_string(&self.data).unwrap_or_else(|_| "null".to_owned())
    }
}

wire_struct! {
    /// One lane holding a fleet-wide heavy build slot.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct HeavyHolder { @req pub repo: String, pub issue: Option<u64>, @req pub lane: String, @req pub role: String }
}

/// Fleet-wide heavy build slot utilization.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeavySlots {
    pub active: usize,
    pub max: usize,
    pub holders: Vec<HeavyHolder>,
}

wire_struct! {
    /// One Shed quota usage window (`5h`, `7d`, `30d`, `quota`).
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct UsageWindow {
        @req pub label: String, @req pub used_pct: u32,
        #[serde(skip_serializing_if = "Option::is_none")] pub resets_at: Option<u64>,
    }
}

wire_struct! {
    /// One Shed account and its quota snapshot.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct AccountInfo {
        @req pub name: String, @req pub state: String,
        #[serde(skip_serializing_if = "Option::is_none")] pub limited_until: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")] pub max_used_pct: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")] pub left_pct: Option<u32>,
        #[serde(skip_serializing_if = "Vec::is_empty")] pub windows: Vec<UsageWindow>,
        pub ending: bool, pub runs: u32,
    }
}

wire_struct! {
    /// Provider-grouped Shed accounts returned in [`StatusSnapshot::accounts`].
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct AccountSummary {
        @req pub provider: String, pub active: Option<String>, pub rotation: Vec<String>, pub accounts: Vec<AccountInfo>,
    }
}

wire_struct! {
    /// Open pull request on the forge not currently tracked in Drover's queue.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct ExternalPrInfo {
        @req pub number: u64,
        pub title: String, pub head_branch: String, pub base_branch: String, pub draft: bool,
        #[serde(skip_serializing_if = "Option::is_none")] pub issue: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")] pub author: Option<String>,
        pub url: String,
        #[serde(skip_serializing_if = "Option::is_none")] pub updated_at: Option<i64>,
    }
}

wire_struct! {
    /// Status summary for one managed repository.
    #[allow(clippy::struct_excessive_bools, reason = "mirrors Drover's flat RepoStatus REST JSON contract")]
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RepoStatus {
        @req pub name: String,
        pub provider: String, pub slug: String, pub integration: String, pub paused: bool,
        pub auto_recovery: bool, pub recovery_active: bool, pub in_flight: usize,
        pub effective_cap: usize, pub configured_cap: usize, pub queued: usize, pub open_asks: usize,
        pub web_url: String, pub max_rounds: u32, pub heavy: bool,
        #[serde(skip_serializing_if = "Vec::is_empty")] pub external_prs: Vec<ExternalPrInfo>,
    }
}

/// Snapshot returned by `GET /api/v1/status`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatusSnapshot {
    pub now: i64,
    pub heavy: HeavySlots,
    pub heavy_in_flight: usize,
    pub heavy_cap: usize,
    pub repos: Vec<RepoStatus>,
    pub active_lanes: Vec<LaneInfo>,
    pub open_asks: Vec<AskRecord>,
    pub recent_events: Vec<EventRecord>,
    pub recent_done: Vec<RecentDoneItem>,
    pub accounts: Vec<AccountSummary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<Value>,
}

/// Dashboard counters returned by `GET /api/v1/stats`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardStats {
    pub merged_7d: usize,
    pub merged_daily: Vec<usize>,
    pub done_today: usize,
    pub busy: usize,
    pub approval: usize,
    pub owner: usize,
    pub rate_limited: usize,
    pub rounds_per_issue: f64,
    pub in_flight: usize,
    pub in_flight_cap: usize,
    pub needs_you: usize,
    pub in_progress: usize,
    pub queued: usize,
}

wire_struct! {
    /// Cross-repo issue item returned by `GET /api/v1/issues`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct FleetIssue {
        @req pub repo: String, pub paused: bool, @req pub number: u64, @req pub title: String,
        pub body: String, pub state: String, pub labels: Vec<String>, pub url: String,
        pub queued: bool, pub stage: Option<IssueStage>, pub round: u32,
        pub pr_number: Option<u64>, pub pr_draft: bool, pub lane: Option<String>,
        pub blocked_by: Vec<u64>, pub waiting: Option<String>,
    }
}

wire_struct! {
    /// Forge issue returned by `GET /api/v1/repos/{repo}/issues` or `POST /api/v1/repos/{repo}/issues`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct HostIssue {
        @req pub number: u64, @req pub title: String,
        pub body: String, pub state: String, pub labels: Vec<String>, pub url: String, pub created_at: i64,
    }
}

wire_struct! {
    /// Pull request returned by `GET /api/v1/repos/{repo}/prs`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct HostPr {
        @req pub number: u64, pub issue: Option<u64>, @req pub title: String,
        pub body: String, pub state: String, pub head_branch: String, pub head_sha: String,
        pub base_branch: String, pub mergeable: bool, pub draft: bool, pub url: String,
    }
}

/// Unified diff returned by `GET /api/v1/repos/{repo}/prs/{number}/diff`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrDiff {
    pub diff: String,
}

wire_struct! {
    /// One setup readiness gap reported by `GET /api/v1/setup`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct SetupGap {
        @req pub id: String, @req pub gap: String,
        pub fix: String, pub scope: String, pub required: bool, pub feature: String,
        #[serde(skip_serializing_if = "Option::is_none")] pub status: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub tool: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub issue: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")] pub issue_repo: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] pub issue_url: Option<String>,
    }
}

wire_struct! {
    /// Setup readiness snapshot for one repo.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct RepoSetupSnapshot {
        @req pub repo: String,
        #[serde(skip_serializing_if = "Option::is_none")] pub scanned_at: Option<i64>,
        pub gaps: Vec<SetupGap>,
    }
}

/// Fleet-wide setup readiness snapshot returned by `GET /api/v1/setup`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetupSnapshot {
    pub repos: Vec<RepoSetupSnapshot>,
}

wire_struct! {
    /// Result of one repo tick returned by `POST /api/v1/drive`.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    pub struct DriveReport {
        @req pub repo: String,
        pub actions: Vec<String>, pub recovery_active: bool, pub effective_cap: usize, pub in_flight: usize,
    }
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
