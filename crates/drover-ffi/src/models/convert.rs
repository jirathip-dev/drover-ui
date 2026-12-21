//! Conversions from `drover-client` domain models into `UniFFI` records and enums.

use drover_client::models::{
    AccountInfo, AccountSummary, AskRecord, DashboardStats, DriveReport, EventRecord, ExternalPrInfo, FleetIssue,
    HealthResponse, HeavyHolder, HeavySlots, HostIssue, HostPr, IssueStage, JobMetric, JobOpenIssue, JobRecord,
    LaneActionResult, LaneInfo, LaneTail, QueueEntry, QueueParkResult, QueueResponse, RecentDoneItem,
    RepoSetupSnapshot, RepoStatus, SetupGap, SetupSnapshot, StatusSnapshot, UsageWindow,
};
use drover_client::{BoardSnapshot, BoardState, ConnectionState, SseEvent};

use super::{
    FfiAccountInfo, FfiAccountSummary, FfiAskRecord, FfiBoardSnapshot, FfiBoardState, FfiConnectionState,
    FfiDashboardStats, FfiDriveReport, FfiEventRecord, FfiExternalPrInfo, FfiFleetIssue, FfiHealth, FfiHeavyHolder,
    FfiHeavySlots, FfiHostIssue, FfiHostPr, FfiIssueStage, FfiJobMetric, FfiJobOpenIssue, FfiJobRecord,
    FfiLaneActionResult, FfiLaneInfo, FfiLaneTail, FfiQueueEntry, FfiQueueParkResult, FfiQueueResponse, FfiRecentDone,
    FfiRepoSetup, FfiRepoStatus, FfiSetupGap, FfiSetupSnapshot, FfiStatusSnapshot, FfiStreamEvent, FfiUsageWindow,
};

fn to_u64(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

impl From<HealthResponse> for FfiHealth {
    fn from(v: HealthResponse) -> Self {
        Self {
            ok: v.ok,
            version: v.version,
            sha: v.sha,
        }
    }
}

impl From<ConnectionState> for FfiConnectionState {
    fn from(v: ConnectionState) -> Self {
        match v {
            ConnectionState::Disconnected => Self::Disconnected,
            ConnectionState::Connecting => Self::Connecting,
            ConnectionState::Live => Self::Live,
            ConnectionState::Reconnecting => Self::Reconnecting,
            ConnectionState::Offline => Self::Offline,
        }
    }
}

impl From<SseEvent> for FfiStreamEvent {
    fn from(v: SseEvent) -> Self {
        match v {
            SseEvent::Update { reason, id } => Self::Update { reason, id },
            SseEvent::Other { event, data, id } => Self::Other { event, data, id },
        }
    }
}

impl From<IssueStage> for FfiIssueStage {
    fn from(v: IssueStage) -> Self {
        match v {
            IssueStage::Queued => Self::Queued,
            IssueStage::Spike => Self::Spike,
            IssueStage::Design => Self::Design,
            IssueStage::Architect => Self::Architect,
            IssueStage::Impl => Self::Impl,
            IssueStage::Checking => Self::Checking,
            IssueStage::Review => Self::Review,
            IssueStage::Verify => Self::Verify,
            IssueStage::Fix => Self::Fix,
            IssueStage::ReadyToMerge => Self::ReadyToMerge,
            IssueStage::Merged => Self::Merged,
            IssueStage::WaitingAsk => Self::WaitingAsk,
            IssueStage::Parked => Self::Parked,
            IssueStage::Closed => Self::Closed,
            IssueStage::Unknown => Self::Unknown,
        }
    }
}

impl From<QueueEntry> for FfiQueueEntry {
    fn from(v: QueueEntry) -> Self {
        Self {
            repo: v.repo,
            issue: v.issue,
            position: v.position,
            stage: v.stage.into(),
            round: v.round,
            blocked_by: v.blocked_by,
            lane: v.lane,
            pr_number: v.pr_number,
            pr_url: v.pr_url,
            pr_draft: v.pr_draft,
            issue_url: v.issue_url,
            title: v.title,
            head_sha: v.head_sha,
            failed_heads: v.failed_heads,
            last_verdict: v.last_verdict,
            waiting: v.waiting,
            updated_at: v.updated_at,
            is_spike: v.workflow.spike.is_some(),
        }
    }
}

impl From<RecentDoneItem> for FfiRecentDone {
    fn from(v: RecentDoneItem) -> Self {
        Self {
            repo: v.repo,
            issue: v.issue,
            title: v.title,
            pr_number: v.pr_number,
            merge_sha: v.merge_sha,
            merged_at: v.merged_at,
        }
    }
}

impl From<QueueResponse> for FfiQueueResponse {
    fn from(v: QueueResponse) -> Self {
        Self {
            items: v.items.into_iter().map(Into::into).collect(),
            recent_done: v.recent_done.into_iter().map(Into::into).collect(),
            done_hours: v.done_hours,
        }
    }
}

impl From<LaneInfo> for FfiLaneInfo {
    fn from(v: LaneInfo) -> Self {
        let is_live = v.is_live();
        Self {
            name: v.name,
            repo: v.repo,
            issue: v.issue,
            role: v.role,
            state: v.state,
            cwd: v.cwd,
            exit: v.exit,
            acp: v.acp,
            account: v.account,
            model: v.model,
            effort: v.effort,
            since: v.since,
            tok_s: v.tok_s,
            rss_bytes: v.rss_bytes,
            cpu_pct: v.cpu_pct,
            branch: v.branch,
            pr_number: v.pr_number,
            is_live,
        }
    }
}

impl From<LaneTail> for FfiLaneTail {
    fn from(v: LaneTail) -> Self {
        Self {
            name: v.name,
            tail: v.tail,
        }
    }
}

impl From<LaneActionResult> for FfiLaneActionResult {
    fn from(v: LaneActionResult) -> Self {
        Self {
            ok: v.ok,
            name: v.name,
            action: v.action,
        }
    }
}

impl From<AskRecord> for FfiAskRecord {
    fn from(v: AskRecord) -> Self {
        Self {
            id: v.id,
            repo: v.repo,
            issue: v.issue,
            kind: v.kind,
            question: v.question,
            options: v.options,
            status: v.status,
            answer: v.answer,
            answered_by: v.answered_by,
            created_at: v.created_at,
            answered_at: v.answered_at,
            images: v.images,
        }
    }
}

impl From<EventRecord> for FfiEventRecord {
    fn from(v: EventRecord) -> Self {
        let data_json = v.data_json();
        Self {
            seq: v.seq,
            ts: v.ts,
            repo: v.repo,
            issue: v.issue,
            kind: v.kind,
            actor: v.actor,
            data_json,
        }
    }
}

impl From<HeavyHolder> for FfiHeavyHolder {
    fn from(v: HeavyHolder) -> Self {
        Self {
            repo: v.repo,
            issue: v.issue,
            lane: v.lane,
            role: v.role,
        }
    }
}

impl From<HeavySlots> for FfiHeavySlots {
    fn from(v: HeavySlots) -> Self {
        Self {
            active: to_u64(v.active),
            max: to_u64(v.max),
            holders: v.holders.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<UsageWindow> for FfiUsageWindow {
    fn from(v: UsageWindow) -> Self {
        Self {
            label: v.label,
            used_pct: v.used_pct,
            resets_at: v.resets_at,
        }
    }
}

impl From<AccountInfo> for FfiAccountInfo {
    fn from(v: AccountInfo) -> Self {
        Self {
            name: v.name,
            state: v.state,
            limited_until: v.limited_until,
            max_used_pct: v.max_used_pct,
            left_pct: v.left_pct,
            windows: v.windows.into_iter().map(Into::into).collect(),
            ending: v.ending,
            runs: v.runs,
        }
    }
}

impl From<AccountSummary> for FfiAccountSummary {
    fn from(v: AccountSummary) -> Self {
        Self {
            provider: v.provider,
            active: v.active,
            rotation: v.rotation,
            accounts: v.accounts.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<ExternalPrInfo> for FfiExternalPrInfo {
    fn from(v: ExternalPrInfo) -> Self {
        Self {
            number: v.number,
            title: v.title,
            head_branch: v.head_branch,
            base_branch: v.base_branch,
            draft: v.draft,
            issue: v.issue,
            author: v.author,
            url: v.url,
            updated_at: v.updated_at,
        }
    }
}

impl From<RepoStatus> for FfiRepoStatus {
    fn from(v: RepoStatus) -> Self {
        Self {
            name: v.name,
            provider: v.provider,
            slug: v.slug,
            integration: v.integration,
            paused: v.paused,
            auto_recovery: v.auto_recovery,
            recovery_active: v.recovery_active,
            in_flight: to_u64(v.in_flight),
            effective_cap: to_u64(v.effective_cap),
            configured_cap: to_u64(v.configured_cap),
            queued: to_u64(v.queued),
            open_asks: to_u64(v.open_asks),
            web_url: v.web_url,
            max_rounds: v.max_rounds,
            heavy: v.heavy,
            external_prs: v.external_prs.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<StatusSnapshot> for FfiStatusSnapshot {
    fn from(v: StatusSnapshot) -> Self {
        Self {
            now: v.now,
            heavy: v.heavy.into(),
            heavy_in_flight: to_u64(v.heavy_in_flight),
            heavy_cap: to_u64(v.heavy_cap),
            repos: v.repos.into_iter().map(Into::into).collect(),
            active_lanes: v.active_lanes.into_iter().map(Into::into).collect(),
            open_asks: v.open_asks.into_iter().map(Into::into).collect(),
            recent_events: v.recent_events.into_iter().map(Into::into).collect(),
            recent_done: v.recent_done.into_iter().map(Into::into).collect(),
            accounts: v.accounts.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<DashboardStats> for FfiDashboardStats {
    fn from(v: DashboardStats) -> Self {
        Self {
            merged_7d: to_u64(v.merged_7d),
            merged_daily: v.merged_daily.into_iter().map(to_u64).collect(),
            done_today: to_u64(v.done_today),
            busy: to_u64(v.busy),
            approval: to_u64(v.approval),
            owner: to_u64(v.owner),
            rate_limited: to_u64(v.rate_limited),
            rounds_per_issue: v.rounds_per_issue,
            in_flight: to_u64(v.in_flight),
            in_flight_cap: to_u64(v.in_flight_cap),
            needs_you: to_u64(v.needs_you),
            in_progress: to_u64(v.in_progress),
            queued: to_u64(v.queued),
        }
    }
}

impl From<FleetIssue> for FfiFleetIssue {
    fn from(v: FleetIssue) -> Self {
        Self {
            repo: v.repo,
            paused: v.paused,
            number: v.number,
            title: v.title,
            body: v.body,
            state: v.state,
            labels: v.labels,
            url: v.url,
            queued: v.queued,
            stage: v.stage.map(Into::into),
            round: v.round,
            pr_number: v.pr_number,
            pr_draft: v.pr_draft,
            lane: v.lane,
            blocked_by: v.blocked_by,
            waiting: v.waiting,
        }
    }
}

impl From<HostIssue> for FfiHostIssue {
    fn from(v: HostIssue) -> Self {
        Self {
            number: v.number,
            title: v.title,
            body: v.body,
            state: v.state,
            labels: v.labels,
            url: v.url,
            created_at: v.created_at,
        }
    }
}

impl From<HostPr> for FfiHostPr {
    fn from(v: HostPr) -> Self {
        Self {
            number: v.number,
            issue: v.issue,
            title: v.title,
            body: v.body,
            state: v.state,
            head_branch: v.head_branch,
            head_sha: v.head_sha,
            base_branch: v.base_branch,
            mergeable: v.mergeable,
            draft: v.draft,
            url: v.url,
        }
    }
}

impl From<SetupGap> for FfiSetupGap {
    fn from(v: SetupGap) -> Self {
        Self {
            id: v.id,
            gap: v.gap,
            fix: v.fix,
            scope: v.scope,
            required: v.required,
            feature: v.feature,
        }
    }
}

impl From<RepoSetupSnapshot> for FfiRepoSetup {
    fn from(v: RepoSetupSnapshot) -> Self {
        Self {
            repo: v.repo,
            scanned_at: v.scanned_at,
            gaps: v.gaps.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<SetupSnapshot> for FfiSetupSnapshot {
    fn from(v: SetupSnapshot) -> Self {
        Self {
            repos: v.repos.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<DriveReport> for FfiDriveReport {
    fn from(v: DriveReport) -> Self {
        Self {
            repo: v.repo,
            actions: v.actions,
            recovery_active: v.recovery_active,
            effective_cap: to_u64(v.effective_cap),
            in_flight: to_u64(v.in_flight),
        }
    }
}

impl From<QueueParkResult> for FfiQueueParkResult {
    fn from(v: QueueParkResult) -> Self {
        Self {
            ok: v.ok,
            parked: v.parked,
            changed: v.changed,
        }
    }
}

impl From<JobMetric> for FfiJobMetric {
    fn from(v: JobMetric) -> Self {
        let value = v.value_f64().unwrap_or(0.0);
        let prev_value = v.prev_value_f64();
        let better = (!v.better.is_empty()).then_some(v.better);
        Self {
            name: v.name,
            value,
            prev_value,
            unit: v.unit,
            better,
            slipped: v.slipped,
            history: v.history,
        }
    }
}

impl From<JobOpenIssue> for FfiJobOpenIssue {
    fn from(v: JobOpenIssue) -> Self {
        Self {
            number: v.number,
            title: v.title,
            url: v.url,
        }
    }
}

impl From<JobRecord> for FfiJobRecord {
    fn from(v: JobRecord) -> Self {
        let open_issue = v.parsed_open_issue().map(Into::into);
        Self {
            repo: v.repo,
            job: v.job,
            kind: v.kind,
            builtin: v.builtin,
            ratchet: v.ratchet,
            enabled: v.enabled,
            repo_paused: v.repo_paused,
            interval_secs: (v.interval_secs > 0).then_some(v.interval_secs),
            last_run_at: v.last_run_at,
            next_run_at: v.next_run_at,
            due: v.due,
            status: v.status,
            active_lane: v.active_lane,
            skip_reason: v.skip_reason,
            last_summary: v.last_summary.or(v.summary),
            last_tail: v.last_tail,
            open_issue,
            metrics: v.metrics.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<BoardSnapshot> for FfiBoardSnapshot {
    fn from(v: BoardSnapshot) -> Self {
        Self {
            fetched_at: v.fetched_at,
            status: v.status.map(Into::into),
            stats: v.stats.map(Into::into),
            queue: v.queue.into_iter().map(Into::into).collect(),
            recent_done: v.recent_done.into_iter().map(Into::into).collect(),
            done_hours: v.done_hours,
            lanes: v.lanes.into_iter().map(Into::into).collect(),
            asks: v.asks.into_iter().map(Into::into).collect(),
            events: v.events.into_iter().map(Into::into).collect(),
            issues: v.issues.into_iter().map(Into::into).collect(),
            setup: v.setup.map(Into::into),
            jobs: v.jobs.map(|list| list.into_iter().map(Into::into).collect()),
        }
    }
}

impl From<BoardState> for FfiBoardState {
    fn from(v: BoardState) -> Self {
        Self {
            revision: v.revision,
            connection: v.connection.into(),
            snapshot: v.snapshot.into(),
            stale: v.stale,
            refresh_needed: v.refresh_needed,
            last_error: v.last_error,
            sse_reconnects: v.sse_reconnects,
            last_event_id: v.last_event_id,
        }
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
