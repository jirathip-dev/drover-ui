use drover_client::models::{
    AccountInfo, AccountSummary, DashboardStats, DriveReport, EventRecord, ExternalPrInfo, FleetIssue, HealthResponse,
    HeavyHolder, HeavySlots, HostIssue, HostPr, IssueStage, JobInfo, JobMetric, JobOpenIssue, LaneActionResult,
    LaneInfo, LaneTail, QueueEntry, QueueParkResult, QueueResponse, RecentDoneItem, RepoSetupSnapshot, RepoStatus,
    SetupGap, SetupSnapshot, StatusSnapshot, UsageWindow,
};
use drover_client::{BoardSnapshot, BoardState, ConnectionState};

pub(crate) fn to_u64(value: usize) -> u64 {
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

ffi_unit_enum! { FfiTone from drover_presentation::Tone { Ok, Need, Bad, Accent, Blue, Pink, Purple, Cyan, Muted } }
impl From<FfiTone> for drover_presentation::Tone {
    fn from(tone: FfiTone) -> Self {
        match tone {
            FfiTone::Ok => Self::Ok,
            FfiTone::Need => Self::Need,
            FfiTone::Bad => Self::Bad,
            FfiTone::Accent => Self::Accent,
            FfiTone::Blue => Self::Blue,
            FfiTone::Pink => Self::Pink,
            FfiTone::Purple => Self::Purple,
            FfiTone::Cyan => Self::Cyan,
            FfiTone::Muted => Self::Muted,
        }
    }
}
ffi_unit_enum! { FfiStroke from drover_presentation::rails::Stroke { Through, Up, Down, Fork } }
ffi_unit_enum! { FfiWorkflowStateKind from drover_presentation::board::StepState { Done,Active,Fail,Todo } }
ffi_unit_enum! { FfiIcon from drover_client::icons::Icon { Pull,
Branch,
Queue,
Events,
Lanes,
Ops,
Alert,
Check,
Claude,
Codex,
Gemini,
Provider,
Refresh,
Setup,
Settings,
Copy,
Graph,
Repo,
Search, Fix, Review, Merge, Inbox, Jobs, Code, Host, Cloud, Anvil, Github, Gitlab,
Pass,
Fail,
Tick,
Cross,
Talk,
Pause,
Dot,
Fleet } }
ffi_unit_enum! { FfiRhythm from drover_presentation::work::Rhythm { Wave, Steps, Breathe } }

macro_rules! ffi_field {
    ($v:ident, $f:ident,) => {
        $v.$f
    };
    ($v:ident, $f:ident, => into) => {
        $v.$f.into()
    };
    ($v:ident, $f:ident, => u64) => {
        $crate::models::to_u64($v.$f)
    };
    ($v:ident, $f:ident, => vec) => {
        $v.$f.into_iter().map(Into::into).collect()
    };
    ($v:ident, $f:ident, => vec_u64) => {
        $v.$f.into_iter().map($crate::models::to_u64).collect()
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
pub type FfiStreamEvent = drover_client::SseEvent;

#[uniffi::remote(Enum)]
pub enum FfiStreamEvent {
    Update { reason: String, id: String },
    Other { event: String, data: String, id: String },
}

ffi_unit_enum! {
    FfiConnectionState from ConnectionState { Disconnected, Connecting, Live, Reconnecting, Offline }
}

ffi_unit_enum! {
    FfiIssueStage from IssueStage {
        Queued, Spike, Design, Architect, Impl, Checking, Review, Verify, Fix,
        ReadyToMerge, Merged, WaitingAsk, Parked, Closed, Unknown,
    }
}
impl From<FfiIssueStage> for IssueStage {
    fn from(stage: FfiIssueStage) -> Self {
        match stage {
            FfiIssueStage::Queued => Self::Queued,
            FfiIssueStage::Spike => Self::Spike,
            FfiIssueStage::Design => Self::Design,
            FfiIssueStage::Architect => Self::Architect,
            FfiIssueStage::Impl => Self::Impl,
            FfiIssueStage::Checking => Self::Checking,
            FfiIssueStage::Review => Self::Review,
            FfiIssueStage::Verify => Self::Verify,
            FfiIssueStage::Fix => Self::Fix,
            FfiIssueStage::ReadyToMerge => Self::ReadyToMerge,
            FfiIssueStage::Merged => Self::Merged,
            FfiIssueStage::WaitingAsk => Self::WaitingAsk,
            FfiIssueStage::Parked => Self::Parked,
            FfiIssueStage::Closed => Self::Closed,
            FfiIssueStage::Unknown => Self::Unknown,
        }
    }
}

ffi_record! {
    FfiHealth from HealthResponse { ok: bool, version: String, sha: String }
}

ffi_record! {
    FfiPhase from drover_presentation::work::Phase {
        icon: FfiIcon => into, tone: FfiTone => into, rhythm: FfiRhythm => into, cycle_ms: u64
    }
}

ffi_record! {
    FfiBadge from drover_presentation::machines::Badge {
        caption: String, label: String, icon: Option<FfiIcon> => opt, spoken: String
    }
}

ffi_record! {
    FfiSlotCount from drover_presentation::machines::SlotCount { label: String, tone: FfiTone => into }
}

ffi_record! {
    FfiSignal from drover_presentation::signal::Signal {
        icon: FfiIcon => into, tone: FfiTone => into, label: String, word: Option<String>
    }
}

ffi_record! {
    FfiEventRow from drover_presentation::signal::EventRow {
        signal: FfiSignal => into, title: String, text: String, reference: String, pr: Option<u64>
    }
}

ffi_record! {
    FfiQueueStatus from |v: drover_presentation::work::QueueStatus| pre { let signal = v.signal(); } {
        signal: FfiSignal = signal.into(), label: String, phase: FfiPhase => into, moving: bool, reason: Option<String>, reason_tone: FfiTone => into,
        started: Option<i64>, machine: Option<FfiBadge> => opt,
    }
}

ffi_record! {
    FfiCheckGate from drover_presentation::gates::Gate {
        name: String, status: String, time: String, tone: FfiTone => into
    }
}

ffi_record! {
    FfiChecks from drover_presentation::work::Checks {
        heading: String, tone: FfiTone => into, tail: String, summary:String, gates: Vec<FfiCheckGate> => vec
    }
}

ffi_record! {
    FfiVerdict from drover_presentation::board::VerdictEntry {
        kind: String, verdict: String, body: String, tone: FfiTone => into, ts: i64
    }
}

ffi_record! {
    FfiTrack from drover_presentation::rails::Track {
        x: u16, stroke: FfiStroke => into, tone: FfiTone => into, dim: bool
    }
}

ffi_record! {
    FfiRailRow from |v: drover_presentation::rails::RailRow| pre { let node = v.has_node(); } {
        width: u16, tracks: Vec<FfiTrack> => vec, blocked: bool, focused: bool, node: bool = node
    }
}

ffi_record! {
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
    FfiRecentDone from RecentDoneItem {
        repo: String, issue: u64, title: Option<String>, pr_number: Option<u64>,
        merge_sha: Option<String>, merged_at: i64,
    }
}

ffi_record! {
    FfiQueueResponse from QueueResponse {
        items: Vec<FfiQueueEntry> => vec, recent_done: Vec<FfiRecentDone> => vec, done_hours: Option<u64>,
    }
}

ffi_record! {
    FfiLaneInfo from |v: LaneInfo| pre { let is_live = v.is_live(); } {
        name: String, repo: Option<String>, issue: Option<u64>, role: Option<String>,
        state: String, cwd: String, exit: Option<i32>, acp: Option<String>,
        account: Option<String>, model: Option<String>, effort: Option<String>, since: Option<i64>,
        tok_s: Option<u64>, rss_bytes: Option<u64>, cpu_pct: Option<u64>, branch: Option<String>,
        pr_number: Option<u64>, is_live: bool = is_live,
        #[uniffi(default = None)] model_name: Option<String>,
    }
}

ffi_record! {
    FfiLaneTail from LaneTail { name: String, tail: String }
}

ffi_record! {
    FfiLaneActionResult from LaneActionResult { ok: bool, name: String, action: String }
}

/// One owner ask card.
pub type FfiAskRecord = drover_client::AskRecord;

#[uniffi::remote(Record)]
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

ffi_record! {
    FfiEventRecord from |v: EventRecord| pre { let data_json = v.data_json(); } {
        seq: i64, ts: i64, repo: String, issue: Option<u64>, kind: String, actor: String,
        data_json: String = data_json,
    }
}

ffi_record! {
    FfiHeavyHolder from HeavyHolder { repo: String, issue: Option<u64>, lane: String, role: String }
}

ffi_record! {
    FfiHeavySlots from HeavySlots { active: u64 => u64, max: u64 => u64, holders: Vec<FfiHeavyHolder> => vec }
}

ffi_record! {
    FfiUsageWindow from UsageWindow { label: String, used_pct: u32, resets_at: Option<u64> }
}

ffi_record! {
    FfiAccountInfo from AccountInfo {
        name: String, state: String, limited_until: Option<u64>, max_used_pct: Option<u32>,
        left_pct: Option<u32>, windows: Vec<FfiUsageWindow> => vec, ending: bool, runs: u32,
    }
}

ffi_record! {
    FfiAccountSummary from AccountSummary {
        provider: String, active: Option<String>, rotation: Vec<String>,
        accounts: Vec<FfiAccountInfo> => vec,
    }
}

ffi_record! {
    FfiExternalPrInfo from ExternalPrInfo {
        number: u64, title: String, head_branch: String, base_branch: String, draft: bool,
        issue: Option<u64>, author: Option<String>, url: String, updated_at: Option<i64>,
    }
}

ffi_record! {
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
    FfiStatusSnapshot from StatusSnapshot {
        now: i64, heavy: FfiHeavySlots => into, heavy_in_flight: u64 => u64, heavy_cap: u64 => u64,
        repos: Vec<FfiRepoStatus> => vec, active_lanes: Vec<FfiLaneInfo> => vec,
        open_asks: Vec<FfiAskRecord>, recent_events: Vec<FfiEventRecord> => vec,
        recent_done: Vec<FfiRecentDone> => vec, accounts: Vec<FfiAccountSummary> => vec,
    }
}

ffi_record! {
    @float
    FfiDashboardStats from DashboardStats {
        merged_7d: u64 => u64, merged_daily: Vec<u64> => vec_u64, done_today: u64 => u64,
        busy: u64 => u64, approval: u64 => u64, owner: u64 => u64, rate_limited: u64 => u64,
        rounds_per_issue: f64, in_flight: u64 => u64, in_flight_cap: u64 => u64,
        needs_you: u64 => u64, in_progress: u64 => u64, queued: u64 => u64,
    }
}

ffi_record! {
    FfiFleetIssue from FleetIssue {
        repo: String, paused: bool, number: u64, title: String, body: String, state: String,
        labels: Vec<String>, url: String, queued: bool, stage: Option<FfiIssueStage> => opt,
        round: u32, pr_number: Option<u64>,
        #[uniffi(default = false)] pr_draft: bool,
        lane: Option<String>, blocked_by: Vec<u64>, waiting: Option<String>,
    }
}

ffi_record! {
    FfiHostIssue from HostIssue {
        number: u64, title: String, body: String, state: String,
        labels: Vec<String>, url: String, created_at: i64,
    }
}

ffi_record! {
    FfiHostPr from HostPr {
        number: u64, issue: Option<u64>, title: String, body: String, state: String,
        head_branch: String, head_sha: String, base_branch: String, mergeable: bool,
        draft: bool, url: String,
    }
}

ffi_record! {
    FfiSetupGap from SetupGap {
        id: String, gap: String, fix: String, scope: String, required: bool, feature: String,
    }
}

ffi_record! {
    FfiRepoSetup from RepoSetupSnapshot {
        repo: String, scanned_at: Option<i64>, gaps: Vec<FfiSetupGap> => vec,
    }
}

ffi_record! {
    FfiSetupSnapshot from SetupSnapshot { repos: Vec<FfiRepoSetup> => vec }
}

ffi_record! {
    FfiDriveReport from DriveReport {
        repo: String, actions: Vec<String>, recovery_active: bool,
        effective_cap: u64 => u64, in_flight: u64 => u64,
    }
}

ffi_record! {
    FfiQueueParkResult from QueueParkResult { ok: bool, parked: bool, changed: bool }
}

ffi_record! {
    @float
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
    FfiJobOpenIssue from JobOpenIssue { number: u64, title: String, url: String }
}

ffi_record! {
    @float
    #[allow(
        clippy::struct_excessive_bools,
        reason = "UniFFI record mirrors Drover /api/v1/jobs boolean fields"
    )]
    FfiJobRecord from |v: JobInfo| pre {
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
    FfiBoardSnapshot from |v: BoardSnapshot| pre { let presentation = Some(crate::presentation::FfiPresentation::from(&v)); } {
        fetched_at: i64, status: Option<FfiStatusSnapshot> => opt, stats: Option<FfiDashboardStats> => opt,
        queue: Vec<FfiQueueEntry> => vec, recent_done: Vec<FfiRecentDone> => vec, done_hours: u64,
        lanes: Vec<FfiLaneInfo> => vec, asks: Vec<FfiAskRecord>, events: Vec<FfiEventRecord> => vec,
        issues: Vec<FfiFleetIssue> => vec, setup: Option<FfiSetupSnapshot> => opt,
        jobs: Option<Vec<FfiJobRecord>> => opt_vec,
        #[uniffi(default = None)] presentation: Option<crate::presentation::FfiPresentation> = presentation,
    }
}

ffi_record! {
    @float
    FfiBoardState from BoardState {
        revision: u64, connection: FfiConnectionState => into, snapshot: FfiBoardSnapshot => into,
        stale: bool, refresh_needed: bool, last_error: Option<String>, sse_reconnects: u64,
        last_event_id: Option<String>,
    }
}

#[cfg(kani)]
#[path = "models_kani.rs"]
mod kani_proofs;
