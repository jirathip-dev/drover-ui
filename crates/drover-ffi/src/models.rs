//! `UniFFI` 0.33 record and enum types exported to Swift 6.

use drover_client::models::{
    AccountInfo, AccountSummary, AskRecord, DashboardStats, DriveReport, EventRecord, ExternalPrInfo, FleetIssue,
    HealthResponse, HeavyHolder, HeavySlots, HostIssue, HostPr, IssueStage, JobMetric, JobOpenIssue, JobRecord,
    LaneActionResult, LaneInfo, LaneTail, QueueEntry, QueueParkResult, QueueResponse, RecentDoneItem,
    RepoSetupSnapshot, RepoStatus, SetupGap, SetupSnapshot, StatusSnapshot, UsageWindow,
};
use drover_client::{BoardSnapshot, BoardState, ConnectionState, SseEvent};

fn to_u64(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

macro_rules! ffi_unit_enum {
    ($(#[$meta:meta])* $name:ident from $src:path { $($variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
        pub enum $name { $($variant),+ }
        impl From<$src> for $name {
            fn from(v: $src) -> Self {
                match v { $(<$src>::$variant => Self::$variant),+ }
            }
        }
    };
}

macro_rules! ffi_field {
    ($v:ident, $f:ident,) => {
        $v.$f
    };
    ($v:ident, $f:ident, => into) => {
        $v.$f.into()
    };
    ($v:ident, $f:ident, => u64) => {
        to_u64($v.$f)
    };
    ($v:ident, $f:ident, => vec) => {
        $v.$f.into_iter().map(Into::into).collect()
    };
    ($v:ident, $f:ident, => vec_u64) => {
        $v.$f.into_iter().map(to_u64).collect()
    };
    ($v:ident, $f:ident, => opt) => {
        $v.$f.map(Into::into)
    };
    ($v:ident, $f:ident, => opt_vec) => {
        $v.$f.map(|l| l.into_iter().map(Into::into).collect())
    };
    ($v:ident, $f:ident, = $e:expr) => {
        $e
    };
}

macro_rules! ffi_record {
    (
        @build [$( $derive:path ),+]
        $(#[$meta:meta])*
        $name:ident from |$v:ident: $src:path|
        $(pre { $(let $pid:ident = $pexpr:expr;)+ })?
        { $( $(#[$fmeta:meta])* $f:ident : $ty:ty $(=> $conv:ident)? $(= $e:expr)? ),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive($($derive),+)]
        pub struct $name {
            $( $(#[$fmeta])* pub $f: $ty, )+
        }
        impl From<$src> for $name {
            fn from($v: $src) -> Self {
                $($(let $pid = $pexpr;)+)?
                Self { $( $f: ffi_field!($v, $f, $(=> $conv)? $(= $e)?), )+ }
            }
        }
    };
    ($(#[$meta:meta])* $name:ident from |$v:ident: $src:path| $($rest:tt)+) => {
        ffi_record!(@build [Debug, Clone, PartialEq, Eq, uniffi::Record] $(#[$meta])* $name from |$v: $src| $($rest)+);
    };
    ($(#[$meta:meta])* $name:ident from $src:path { $($body:tt)+ }) => {
        ffi_record!(@build [Debug, Clone, PartialEq, Eq, uniffi::Record] $(#[$meta])* $name from |v: $src| { $($body)+ });
    };
    (@float $(#[$meta:meta])* $name:ident from |$v:ident: $src:path| $($rest:tt)+) => {
        ffi_record!(@build [Debug, Clone, PartialEq, uniffi::Record] $(#[$meta])* $name from |$v: $src| $($rest)+);
    };
    (@float $(#[$meta:meta])* $name:ident from $src:path { $($body:tt)+ }) => {
        ffi_record!(@build [Debug, Clone, PartialEq, uniffi::Record] $(#[$meta])* $name from |v: $src| { $($body)+ });
    };
}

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

/// Decoded event from `/api/v1/stream`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FfiStreamEvent {
    Update { reason: String, id: String },
    Other { event: String, data: String, id: String },
}

impl From<SseEvent> for FfiStreamEvent {
    fn from(v: SseEvent) -> Self {
        match v {
            SseEvent::Update { reason, id } => Self::Update { reason, id },
            SseEvent::Other { event, data, id } => Self::Other { event, data, id },
        }
    }
}

ffi_unit_enum! {
    /// Live SSE connection state.
    FfiConnectionState from ConnectionState { Disconnected, Connecting, Live, Reconnecting, Offline }
}

ffi_unit_enum! {
    /// Lifecycle stage of a queued Drover issue.
    FfiIssueStage from IssueStage {
        Queued, Spike, Design, Architect, Impl, Checking, Review, Verify, Fix,
        ReadyToMerge, Merged, WaitingAsk, Parked, Closed, Unknown,
    }
}

ffi_record! {
    /// Response from `GET /api/v1/health`.
    FfiHealth from HealthResponse { ok: bool, version: String, sha: String }
}

ffi_record! {
    /// One queued issue returned by `GET /api/v1/queue`.
    FfiQueueEntry from |v: QueueEntry| {
        repo: String, issue: u64, position: i64, stage: FfiIssueStage => into, round: u32,
        blocked_by: Vec<u64>, lane: Option<String>, pr_number: Option<u64>, pr_url: Option<String>,
        #[uniffi(default = false)] pr_draft: bool,
        issue_url: Option<String>, title: Option<String>, head_sha: Option<String>,
        failed_heads: Vec<String>, last_verdict: Option<String>, waiting: Option<String>,
        updated_at: i64, is_spike: bool = v.workflow.spike.is_some(),
    }
}

ffi_record! {
    /// One recently merged issue (within `done_hours`).
    FfiRecentDone from RecentDoneItem {
        repo: String, issue: u64, title: Option<String>, pr_number: Option<u64>,
        merge_sha: Option<String>, merged_at: i64,
    }
}

ffi_record! {
    /// Normalized response for `GET /api/v1/queue`.
    FfiQueueResponse from QueueResponse {
        items: Vec<FfiQueueEntry> => vec, recent_done: Vec<FfiRecentDone> => vec, done_hours: Option<u64>,
    }
}

ffi_record! {
    /// One agent lane with live telemetry.
    FfiLaneInfo from |v: LaneInfo| pre { let is_live = v.is_live(); } {
        name: String, repo: Option<String>, issue: Option<u64>, role: Option<String>,
        state: String, cwd: String, exit: Option<i32>, acp: Option<String>,
        account: Option<String>, model: Option<String>, effort: Option<String>, since: Option<i64>,
        tok_s: Option<u64>, rss_bytes: Option<u64>, cpu_pct: Option<u64>, branch: Option<String>,
        pr_number: Option<u64>, is_live: bool = is_live,
    }
}

ffi_record! {
    /// Log tail returned by `GET /api/v1/lanes/{name}/tail`.
    FfiLaneTail from LaneTail { name: String, tail: String }
}

ffi_record! {
    /// Result of `POST /api/v1/lanes/{name}/{stop,kill}`.
    FfiLaneActionResult from LaneActionResult { ok: bool, name: String, action: String }
}

ffi_record! {
    /// One owner ask card.
    FfiAskRecord from AskRecord {
        id: String, repo: String, issue: Option<u64>, kind: String, question: String,
        options: Vec<String>, status: String, answer: Option<String>, answered_by: Option<String>,
        created_at: i64, answered_at: Option<i64>, images: Vec<String>,
    }
}

ffi_record! {
    /// One logbook event (`data_json` preserves the structured JSON payload).
    FfiEventRecord from |v: EventRecord| pre { let data_json = v.data_json(); } {
        seq: i64, ts: i64, repo: String, issue: Option<u64>, kind: String, actor: String,
        data_json: String = data_json,
    }
}

ffi_record! {
    /// One lane holding a heavy build slot.
    FfiHeavyHolder from HeavyHolder { repo: String, issue: Option<u64>, lane: String, role: String }
}

ffi_record! {
    /// Fleet-wide heavy build slot usage.
    FfiHeavySlots from HeavySlots { active: u64 => u64, max: u64 => u64, holders: Vec<FfiHeavyHolder> => vec }
}

ffi_record! {
    /// One Shed quota window (`5h`, `7d`, `30d`, `quota`).
    FfiUsageWindow from UsageWindow { label: String, used_pct: u32, resets_at: Option<u64> }
}

ffi_record! {
    /// One Shed account and its quota snapshot.
    FfiAccountInfo from AccountInfo {
        name: String, state: String, limited_until: Option<u64>, max_used_pct: Option<u32>,
        left_pct: Option<u32>, windows: Vec<FfiUsageWindow> => vec, ending: bool, runs: u32,
    }
}

ffi_record! {
    /// Provider-grouped Shed account rotation and headroom.
    FfiAccountSummary from AccountSummary {
        provider: String, active: Option<String>, rotation: Vec<String>,
        accounts: Vec<FfiAccountInfo> => vec,
    }
}

ffi_record! {
    /// Open pull request on the forge not currently tracked in Drover's queue.
    FfiExternalPrInfo from ExternalPrInfo {
        number: u64, title: String, head_branch: String, base_branch: String, draft: bool,
        issue: Option<u64>, author: Option<String>, url: String, updated_at: Option<i64>,
    }
}

ffi_record! {
    /// Status summary for one managed repo.
    #[allow(
        clippy::struct_excessive_bools,
        reason = "mirrors Drover's flat RepoStatus REST JSON contract for Swift"
    )]
    FfiRepoStatus from RepoStatus {
        name: String, provider: String, slug: String, integration: String,
        paused: bool, auto_recovery: bool, recovery_active: bool,
        in_flight: u64 => u64, effective_cap: u64 => u64, configured_cap: u64 => u64,
        queued: u64 => u64, open_asks: u64 => u64,
        web_url: String, max_rounds: u32, heavy: bool,
        #[uniffi(default = [])] external_prs: Vec<FfiExternalPrInfo> => vec,
    }
}

ffi_record! {
    /// Snapshot returned by `GET /api/v1/status`.
    FfiStatusSnapshot from StatusSnapshot {
        now: i64, heavy: FfiHeavySlots => into, heavy_in_flight: u64 => u64, heavy_cap: u64 => u64,
        repos: Vec<FfiRepoStatus> => vec, active_lanes: Vec<FfiLaneInfo> => vec,
        open_asks: Vec<FfiAskRecord> => vec, recent_events: Vec<FfiEventRecord> => vec,
        recent_done: Vec<FfiRecentDone> => vec, accounts: Vec<FfiAccountSummary> => vec,
    }
}

ffi_record! {
    @float
    /// Dashboard counters returned by `GET /api/v1/stats`.
    FfiDashboardStats from DashboardStats {
        merged_7d: u64 => u64, merged_daily: Vec<u64> => vec_u64, done_today: u64 => u64,
        busy: u64 => u64, approval: u64 => u64, owner: u64 => u64, rate_limited: u64 => u64,
        rounds_per_issue: f64, in_flight: u64 => u64, in_flight_cap: u64 => u64,
        needs_you: u64 => u64, in_progress: u64 => u64, queued: u64 => u64,
    }
}

ffi_record! {
    /// Cross-repo issue returned by `GET /api/v1/issues`.
    FfiFleetIssue from FleetIssue {
        repo: String, paused: bool, number: u64, title: String, body: String, state: String,
        labels: Vec<String>, url: String, queued: bool, stage: Option<FfiIssueStage> => opt,
        round: u32, pr_number: Option<u64>,
        #[uniffi(default = false)] pr_draft: bool,
        lane: Option<String>, blocked_by: Vec<u64>, waiting: Option<String>,
    }
}

ffi_record! {
    /// Issue created via `POST /api/v1/repos/{repo}/issues`.
    FfiHostIssue from HostIssue {
        number: u64, title: String, body: String, state: String,
        labels: Vec<String>, url: String, created_at: i64,
    }
}

ffi_record! {
    /// Pull request returned by `GET /api/v1/repos/{repo}/prs`.
    FfiHostPr from HostPr {
        number: u64, issue: Option<u64>, title: String, body: String, state: String,
        head_branch: String, head_sha: String, base_branch: String, mergeable: bool,
        draft: bool, url: String,
    }
}

ffi_record! {
    /// One setup readiness gap.
    FfiSetupGap from SetupGap {
        id: String, gap: String, fix: String, scope: String, required: bool, feature: String,
    }
}

ffi_record! {
    /// Setup readiness snapshot for one repo.
    FfiRepoSetup from RepoSetupSnapshot {
        repo: String, scanned_at: Option<i64>, gaps: Vec<FfiSetupGap> => vec,
    }
}

ffi_record! {
    /// Fleet-wide setup readiness snapshot.
    FfiSetupSnapshot from SetupSnapshot { repos: Vec<FfiRepoSetup> => vec }
}

ffi_record! {
    /// Result of one repo tick from `POST /api/v1/drive`.
    FfiDriveReport from DriveReport {
        repo: String, actions: Vec<String>, recovery_active: bool,
        effective_cap: u64 => u64, in_flight: u64 => u64,
    }
}

ffi_record! {
    /// Result of `POST /api/v1/queue/{repo}/{issue}/park`.
    FfiQueueParkResult from QueueParkResult { ok: bool, parked: bool, changed: bool }
}

ffi_record! {
    @float
    /// One ratchet metric reported on a scheduled job.
    FfiJobMetric from |v: JobMetric| pre {
        let value = v.value_f64().unwrap_or(0.0);
        let prev_value = v.prev_value_f64();
        let better = (!v.better.is_empty()).then_some(v.better);
    } {
        name: String, value: f64 = value, prev_value: Option<f64> = prev_value,
        unit: String, better: Option<String> = better, slipped: bool, history: Vec<f64>,
    }
}

ffi_record! {
    /// Open issue associated with a scheduled or ratchet job.
    FfiJobOpenIssue from JobOpenIssue { number: u64, title: String, url: String }
}

ffi_record! {
    @float
    /// One scheduled or ratchet job returned by `GET /api/v1/jobs`.
    #[allow(
        clippy::struct_excessive_bools,
        reason = "UniFFI record mirrors Drover /api/v1/jobs boolean fields"
    )]
    FfiJobRecord from |v: JobRecord| pre {
        let open_issue = v.parsed_open_issue().map(Into::into);
    } {
        repo: String, job: String, kind: String, builtin: bool, ratchet: bool, enabled: bool,
        repo_paused: bool, interval_secs: Option<u64> = (v.interval_secs > 0).then_some(v.interval_secs),
        last_run_at: Option<i64>, next_run_at: Option<i64>, due: Option<bool>, status: String,
        active_lane: Option<String>, skip_reason: Option<String>,
        last_summary: Option<String> = v.last_summary.or(v.summary),
        last_tail: Option<String>, open_issue: Option<FfiJobOpenIssue> = open_issue,
        metrics: Vec<FfiJobMetric> => vec,
    }
}

ffi_record! {
    @float
    /// Complete board snapshot held inside [`FfiBoardState`].
    FfiBoardSnapshot from BoardSnapshot {
        fetched_at: i64, status: Option<FfiStatusSnapshot> => opt, stats: Option<FfiDashboardStats> => opt,
        queue: Vec<FfiQueueEntry> => vec, recent_done: Vec<FfiRecentDone> => vec, done_hours: u64,
        lanes: Vec<FfiLaneInfo> => vec, asks: Vec<FfiAskRecord> => vec, events: Vec<FfiEventRecord> => vec,
        issues: Vec<FfiFleetIssue> => vec, setup: Option<FfiSetupSnapshot> => opt,
        jobs: Option<Vec<FfiJobRecord>> => opt_vec,
    }
}

ffi_record! {
    @float
    /// Complete reduced board state pushed to Swift `@Observable` stores.
    FfiBoardState from BoardState {
        revision: u64, connection: FfiConnectionState => into, snapshot: FfiBoardSnapshot => into,
        stale: bool, refresh_needed: bool, last_error: Option<String>, sse_reconnects: u64,
        last_event_id: Option<String>,
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    const ALL_CONNS: [ConnectionState; 5] = [
        ConnectionState::Disconnected,
        ConnectionState::Connecting,
        ConnectionState::Live,
        ConnectionState::Reconnecting,
        ConnectionState::Offline,
    ];

    #[kani::proof]
    fn verify_ffi_issue_stage_and_connection_bijection() {
        let i: usize = kani::any();
        let j: usize = kani::any();
        kani::assume(i < IssueStage::ALL.len() && j < IssueStage::ALL.len());
        let lhs: FfiIssueStage = IssueStage::ALL[i].into();
        let rhs: FfiIssueStage = IssueStage::ALL[j].into();
        assert_eq!(lhs == rhs, i == j);

        let a: usize = kani::any();
        let b: usize = kani::any();
        kani::assume(a < ALL_CONNS.len() && b < ALL_CONNS.len());
        let ca: FfiConnectionState = ALL_CONNS[a].into();
        let cb: FfiConnectionState = ALL_CONNS[b].into();
        assert_eq!(ca == cb, a == b);

        let val: usize = kani::any();
        assert!(to_u64(val) <= u64::MAX);
    }
}
