//! Deterministic board state reducer shared across desktop (GPUI) and mobile (`SwiftUI` via `UniFFI`).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::models::{
    AskRecord, DEFAULT_DONE_HOURS, DashboardStats, EventRecord, FleetIssue, IssueStage, JobInfo, LaneInfo, QueueEntry,
    RecentDoneItem, RepoStatus, SetupSnapshot, StatusSnapshot,
};
use crate::sse::SseEvent;

/// Live connection state of the Drover SSE stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConnectionState {
    #[default]
    Disconnected,
    Connecting,
    Live,
    Reconnecting,
    Offline,
}

/// Complete point-in-time snapshot of a Drover server's board state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardSnapshot {
    /// Server timestamp (`status.now`) when this snapshot was fetched, or `0` if unavailable.
    #[serde(default)]
    pub fetched_at: i64,
    #[serde(default)]
    pub status: Option<StatusSnapshot>,
    #[serde(default)]
    pub stats: Option<DashboardStats>,
    #[serde(default)]
    pub queue: Vec<QueueEntry>,
    #[serde(default)]
    pub recent_done: Vec<RecentDoneItem>,
    #[serde(default = "default_done_hours")]
    pub done_hours: u64,
    #[serde(default)]
    pub lanes: Vec<LaneInfo>,
    #[serde(default)]
    pub asks: Vec<AskRecord>,
    #[serde(default)]
    pub events: Vec<EventRecord>,
    #[serde(default)]
    pub issues: Vec<FleetIssue>,
    #[serde(default)]
    pub setup: Option<SetupSnapshot>,
    /// Transient fetch error from `GET /api/v1/setup` (`None` on success or `404`/`405`/`501` unsupported).
    /// When `Some`, [`BoardState::reduce`] preserves any previously loaded `setup` instead of clearing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_error: Option<String>,
    #[serde(default)]
    pub jobs: Option<Vec<JobInfo>>,
    /// Transient fetch error from `GET /api/v1/jobs` (`None` on success or `404`/`405`/`501` unsupported).
    /// When `Some`, [`BoardState::reduce`] preserves any previously loaded `jobs` instead of clearing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jobs_error: Option<String>,
}

const fn default_done_hours() -> u64 {
    DEFAULT_DONE_HOURS
}

impl Default for BoardSnapshot {
    fn default() -> Self {
        Self {
            fetched_at: 0,
            status: None,
            stats: None,
            queue: Vec::new(),
            recent_done: Vec::new(),
            done_hours: DEFAULT_DONE_HOURS,
            lanes: Vec::new(),
            asks: Vec::new(),
            events: Vec::new(),
            issues: Vec::new(),
            setup: None,
            setup_error: None,
            jobs: None,
            jobs_error: None,
        }
    }
}

/// Default maximum number of merged events retained in [`BoardSnapshot::events`] (`2_000`).
pub const DEFAULT_MAX_EVENTS: usize = 2_000;

/// Default ceiling for merged events when the user explicitly paginates older logbook pages (`10_000`).
pub const DEFAULT_MAX_PAGINATED_EVENTS: usize = 10_000;

/// Default maximum number of live events retained by [`fold_live_events`] (`5_000`).
pub const DEFAULT_MAX_RETAINED_EVENTS: usize = 5_000;

const fn default_max_events() -> usize {
    DEFAULT_MAX_EVENTS
}

/// Reduced client state driven by HTTP snapshots, SSE stream events, cache loads, and optimistic mutations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardState {
    /// Monotonically increasing revision incremented on every state mutation so async UI listeners can reject older snapshots.
    #[serde(default)]
    pub revision: u64,
    pub connection: ConnectionState,
    pub snapshot: BoardSnapshot,
    /// `true` when displaying an offline cached snapshot or while disconnected/reconnecting after a drop.
    pub stale: bool,
    /// `true` after an SSE `update` frame or reconnect indicates a fresh HTTP snapshot should be fetched.
    pub refresh_needed: bool,
    pub last_error: Option<String>,
    pub sse_reconnects: u64,
    pub last_event_id: Option<String>,
    /// Maximum number of merged events retained in [`BoardSnapshot::events`] (`0` disables trimming).
    #[serde(default = "default_max_events")]
    pub max_events: usize,
    /// Monotonic generation bumped whenever [`BoardSnapshot::events`] history is replaced
    /// (cache load, sequence gap, backwards reset, or empty/non-empty reset).
    #[serde(default)]
    pub events_history_gen: u64,
}

impl Default for BoardState {
    fn default() -> Self {
        Self {
            revision: 0,
            connection: ConnectionState::default(),
            snapshot: BoardSnapshot::default(),
            stale: false,
            refresh_needed: false,
            last_error: None,
            sse_reconnects: 0,
            last_event_id: None,
            max_events: DEFAULT_MAX_EVENTS,
            events_history_gen: 0,
        }
    }
}

/// Inputs fed into [`BoardState::reduce`].
#[derive(Debug, Clone, PartialEq)]
pub enum ReducerAction {
    /// Hydrates initial state from the offline snapshot cache; marks [`BoardState::stale`] true.
    CacheLoaded(BoardSnapshot),
    /// Applies a freshly fetched server snapshot; clears `stale`, `refresh_needed`, and `last_error`.
    SnapshotReceived(BoardSnapshot),
    /// Appends an older page of events (e.g. `before_seq` pagination) merged and deduplicated by `seq` desc.
    EventsPageLoaded(Vec<EventRecord>),
    /// Updates the SSE connection state.
    ConnectionChanged(ConnectionState),
    /// Processes an incoming SSE event from `/api/v1/stream`.
    SseEventReceived(SseEvent),
    /// Optimistically reflects an answered ask before the next snapshot lands.
    AskAnswered(AskRecord),
    /// Optimistically reflects a repo pause/resume mutation.
    RepoPauseUpdated(RepoStatus),
    /// Optimistically removes a deleted queue item.
    QueueItemRemoved { repo: String, issue: u64 },
    /// Optimistically updates a queue item's parked state.
    QueueItemParked { repo: String, issue: u64, parked: bool },
    /// Optimistically reorders a repo's queue entries.
    QueueReordered { repo: String, order: Vec<u64> },
    /// Records the most recent client error without dropping the cached snapshot.
    ErrorOccurred(String),
    /// Clears any recorded [`BoardState::last_error`].
    ErrorCleared,
}

/// Summary of what changed after applying a [`ReducerAction`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StateChange {
    pub changed: bool,
    pub connection_changed: bool,
    pub should_refresh: bool,
}

/// Outcome of merging an explicitly paginated older events page via [`BoardState::apply_older_events_page`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EventsPageOutcome {
    /// `true` when at least one new event from the page was retained in [`BoardSnapshot::events`].
    pub changed: bool,
    /// Total number of events now retained in [`BoardSnapshot::events`].
    pub retained: usize,
    /// `true` when no further older pages can be loaded (empty page, duplicate-only page, or ceiling reached).
    pub exhausted: bool,
    /// `true` when pagination stopped because the configured event retention ceiling was reached rather than end-of-history.
    pub cap_reached: bool,
}

impl BoardState {
    /// Creates a fresh [`BoardState`] with a custom merged-events retention cap (`0` disables trimming).
    #[must_use]
    pub fn with_max_events(max_events: usize) -> Self {
        Self {
            max_events,
            ..Self::default()
        }
    }

    /// Updates the merged-events retention cap (`0` disables trimming) and trims retained events immediately.
    pub fn set_max_events(&mut self, max_events: usize) {
        self.max_events = max_events;
        if self.trim_events() {
            self.revision = self.revision.saturating_add(1);
        }
    }

    /// Returns the maximum number of live events retained in [`Self::snapshot`].
    #[must_use]
    pub const fn max_retained_events(&self) -> usize {
        self.max_events
    }

    /// Builder-style setter for the maximum number of retained live events (clamped to `>= 1`).
    #[must_use]
    pub fn with_max_retained_events(mut self, max_events: usize) -> Self {
        self.set_max_retained_events(max_events);
        self
    }

    /// Sets the maximum number of live events retained in [`Self::snapshot`] (clamped to `>= 1`),
    /// trimming any excess older events immediately.
    pub fn set_max_retained_events(&mut self, max_events: usize) {
        self.set_max_events(max_events.max(1));
    }

    /// Merges an explicitly paginated older events page, expanding [`Self::max_events`] up to `max_ceiling` when
    /// needed so `[load older]` still works once the live cap (`2_000`) is full.
    ///
    /// Live-only sessions keep [`Self::max_events`] unchanged; subsequent [`ReducerAction::SnapshotReceived`] calls
    /// retain the expanded cap so the user's loaded history is not immediately truncated away.
    /// Passing `max_ceiling == 0` disables ceiling clamping during pagination.
    pub fn apply_older_events_page(&mut self, page: &[EventRecord], max_ceiling: usize) -> EventsPageOutcome {
        if page.is_empty() {
            return EventsPageOutcome {
                changed: false,
                retained: self.snapshot.events.len(),
                exhausted: true,
                cap_reached: false,
            };
        }
        let mut merged = merge_events(&self.snapshot.events, page);
        let ceiling = if self.max_events == 0 || max_ceiling == 0 {
            None
        } else {
            Some(max_ceiling.max(self.max_events))
        };
        if let Some(limit) = ceiling
            && merged.len() > limit
        {
            merged.truncate(limit);
        }
        if self.max_events > 0 && merged.len() > self.max_events {
            self.max_events = merged.len();
        }
        let changed = merged != self.snapshot.events;
        self.snapshot.events = merged;
        if changed {
            self.revision = self.revision.saturating_add(1);
        }
        let retained = self.snapshot.events.len();
        let hit_ceiling = ceiling.is_some_and(|limit| retained >= limit);
        EventsPageOutcome {
            changed,
            retained,
            exhausted: !changed || hit_ceiling,
            cap_reached: hit_ceiling,
        }
    }

    /// Applies `action` deterministically and returns what changed.
    pub fn reduce(&mut self, action: ReducerAction) -> StateChange {
        let change = match action {
            ReducerAction::CacheLoaded(mut snapshot) => {
                if !snapshot.events.is_empty() {
                    snapshot.events = merge_events(&[], &snapshot.events);
                }
                self.snapshot = snapshot;
                self.trim_events();
                self.events_history_gen = self.events_history_gen.wrapping_add(1);
                self.stale = true;
                StateChange {
                    changed: true,
                    connection_changed: false,
                    should_refresh: false,
                }
            }
            ReducerAction::SnapshotReceived(snapshot) => self.apply_snapshot(snapshot),
            ReducerAction::EventsPageLoaded(page) => {
                let mut merged = merge_events(&self.snapshot.events, &page);
                if self.max_events > 0 {
                    merged.truncate(self.max_events);
                }
                let changed = merged != self.snapshot.events;
                self.snapshot.events = merged;
                StateChange {
                    changed,
                    connection_changed: false,
                    should_refresh: false,
                }
            }
            ReducerAction::ConnectionChanged(next) => self.apply_connection(next),
            ReducerAction::SseEventReceived(event) => self.apply_sse_event(&event),
            ReducerAction::AskAnswered(ask) => self.apply_ask_answered(&ask),
            ReducerAction::RepoPauseUpdated(repo) => self.apply_repo_pause(&repo),
            ReducerAction::QueueItemRemoved { repo, issue } => self.apply_queue_removed(&repo, issue),
            ReducerAction::QueueItemParked { repo, issue, parked } => self.apply_queue_parked(&repo, issue, parked),
            ReducerAction::QueueReordered { repo, order } => self.apply_queue_reordered(&repo, &order),
            ReducerAction::ErrorOccurred(message) => {
                let changed = self.last_error.as_deref() != Some(message.as_str());
                self.last_error = Some(message);
                StateChange {
                    changed,
                    connection_changed: false,
                    should_refresh: false,
                }
            }
            ReducerAction::ErrorCleared => {
                let changed = self.last_error.take().is_some();
                StateChange {
                    changed,
                    connection_changed: false,
                    should_refresh: false,
                }
            }
        };
        if change.changed {
            self.revision = self.revision.saturating_add(1);
        }
        change
    }

    /// Returns currently open asks from the latest snapshot.
    #[must_use]
    pub fn open_asks(&self) -> Vec<&AskRecord> {
        self.snapshot.asks.iter().filter(|ask| ask.is_open()).collect()
    }

    /// Returns currently live lanes from the latest snapshot.
    #[must_use]
    pub fn live_lanes(&self) -> Vec<&LaneInfo> {
        self.snapshot.lanes.iter().filter(|lane| lane.is_live()).collect()
    }

    /// Returns the ordered issue numbers actively queued for `repo` (excluding merged/closed entries, sorted by `position`).
    #[must_use]
    pub fn repo_queue_order(&self, repo: &str) -> Vec<u64> {
        let mut items: Vec<&QueueEntry> = self
            .snapshot
            .queue
            .iter()
            .filter(|item| item.repo == repo && !item.stage.is_terminal())
            .collect();
        items.sort_by_key(|item| (item.position, item.issue));
        let mut order = Vec::with_capacity(items.len());
        for item in items {
            if !order.contains(&item.issue) {
                order.push(item.issue);
            }
        }
        order
    }

    /// Computes a new active queue order for `repo` with `issue` moved to the front.
    /// Returns an empty `Vec` if `issue` is not actively queued in `repo` (for example merged or closed).
    #[must_use]
    pub fn move_to_top_order(&self, repo: &str, issue: u64) -> Vec<u64> {
        let current = self.repo_queue_order(repo);
        if !current.contains(&issue) {
            return Vec::new();
        }
        let mut order = Vec::with_capacity(current.len());
        order.push(issue);
        for num in current {
            if num != issue {
                order.push(num);
            }
        }
        order
    }

    fn apply_snapshot(&mut self, mut snapshot: BoardSnapshot) -> StateChange {
        let (folded, history_replaced) = fold_live_events_checked(&self.snapshot.events, &snapshot.events);
        snapshot.events = folded;
        if history_replaced {
            self.events_history_gen = self.events_history_gen.wrapping_add(1);
        }
        if snapshot.setup.is_none() && snapshot.setup_error.is_some() {
            snapshot.setup = self.snapshot.setup.take();
        }
        if snapshot.jobs.is_none() && snapshot.jobs_error.is_some() {
            snapshot.jobs = self.snapshot.jobs.take();
        }
        self.snapshot = snapshot;
        self.trim_events();
        self.stale = false;
        self.refresh_needed = false;
        self.last_error = None;
        StateChange {
            changed: true,
            connection_changed: false,
            should_refresh: false,
        }
    }

    fn trim_events(&mut self) -> bool {
        if self.max_events > 0 && self.snapshot.events.len() > self.max_events {
            self.snapshot.events.truncate(self.max_events);
            true
        } else {
            false
        }
    }

    fn apply_connection(&mut self, next: ConnectionState) -> StateChange {
        if self.connection == next {
            return StateChange::default();
        }
        self.connection = next;
        match next {
            ConnectionState::Reconnecting => {
                self.stale = true;
                self.sse_reconnects = self.sse_reconnects.saturating_add(1);
            }
            ConnectionState::Offline | ConnectionState::Disconnected => {
                self.stale = true;
            }
            ConnectionState::Live => {
                self.refresh_needed = true;
            }
            ConnectionState::Connecting => {}
        }
        StateChange {
            changed: true,
            connection_changed: true,
            should_refresh: next == ConnectionState::Live && self.refresh_needed,
        }
    }

    fn apply_sse_event(&mut self, event: &SseEvent) -> StateChange {
        let (id, is_update) = match event {
            SseEvent::Update { id, .. } => (id.as_str(), true),
            SseEvent::Other { id, .. } => (id.as_str(), false),
        };
        let mut changed = false;
        if !id.is_empty() && self.last_event_id.as_deref() != Some(id) {
            self.last_event_id = Some(id.to_owned());
            changed = true;
        }
        if is_update {
            self.refresh_needed = true;
            changed = true;
        }
        StateChange {
            changed,
            connection_changed: false,
            should_refresh: is_update,
        }
    }

    fn apply_ask_answered(&mut self, answered: &AskRecord) -> StateChange {
        let mut changed = false;
        for ask in &mut self.snapshot.asks {
            if ask.id == answered.id {
                *ask = answered.clone();
                changed = true;
            }
        }
        if !answered.is_open() {
            let before = self.snapshot.asks.len();
            self.snapshot.asks.retain(|ask| ask.id != answered.id || ask.is_open());
            if self.snapshot.asks.len() != before {
                changed = true;
            }
            if let Some(status) = &mut self.snapshot.status {
                let open_before = status.open_asks.len();
                status.open_asks.retain(|ask| ask.id != answered.id);
                if status.open_asks.len() != open_before {
                    changed = true;
                }
            }
        }
        StateChange {
            changed,
            connection_changed: false,
            should_refresh: false,
        }
    }

    fn apply_repo_pause(&mut self, updated: &RepoStatus) -> StateChange {
        let mut changed = false;
        if let Some(status) = &mut self.snapshot.status {
            for repo in &mut status.repos {
                if repo.name == updated.name {
                    *repo = updated.clone();
                    changed = true;
                }
            }
        }
        StateChange {
            changed,
            connection_changed: false,
            should_refresh: false,
        }
    }

    fn apply_queue_removed(&mut self, repo: &str, issue: u64) -> StateChange {
        let before = self.snapshot.queue.len();
        self.snapshot
            .queue
            .retain(|item| !(item.repo == repo && item.issue == issue && !item.stage.is_terminal()));
        StateChange {
            changed: self.snapshot.queue.len() != before,
            connection_changed: false,
            should_refresh: false,
        }
    }

    fn apply_queue_parked(&mut self, repo: &str, issue: u64, parked: bool) -> StateChange {
        let mut changed = false;
        for item in &mut self.snapshot.queue {
            if item.repo == repo && item.issue == issue && !item.stage.is_terminal() {
                let target = if parked { IssueStage::Parked } else { IssueStage::Queued };
                if item.stage != target {
                    item.stage = target;
                    changed = true;
                }
            }
        }
        StateChange {
            changed,
            connection_changed: false,
            should_refresh: false,
        }
    }

    fn apply_queue_reordered(&mut self, repo: &str, order: &[u64]) -> StateChange {
        let positions: HashMap<u64, i64> = order
            .iter()
            .enumerate()
            .filter_map(|(idx, &issue)| i64::try_from(idx).ok().map(|pos| (issue, pos)))
            .collect();
        let mut changed = false;
        for item in &mut self.snapshot.queue {
            if item.repo == repo
                && !item.stage.is_terminal()
                && let Some(&pos) = positions.get(&item.issue)
                && item.position != pos
            {
                item.position = pos;
                changed = true;
            }
        }
        if changed {
            self.snapshot.queue.sort_by(|a, b| {
                a.repo
                    .cmp(&b.repo)
                    .then(a.position.cmp(&b.position))
                    .then(a.issue.cmp(&b.issue))
            });
        }
        StateChange {
            changed,
            connection_changed: false,
            should_refresh: false,
        }
    }
}

/// Merges two event slices deduplicated by `seq`, sorted newest (`seq` descending) first.
#[must_use]
pub fn merge_events(existing: &[EventRecord], incoming: &[EventRecord]) -> Vec<EventRecord> {
    let mut by_seq: BTreeMap<i64, EventRecord> = BTreeMap::new();
    for ev in existing {
        by_seq.insert(ev.seq, ev.clone());
    }
    for ev in incoming {
        by_seq.insert(ev.seq, ev.clone());
    }
    by_seq.into_values().rev().collect()
}

/// Merges two event slices deduplicated by `seq`, sorted newest (`seq` descending) first, retaining at most `max_events`.
#[must_use]
pub fn merge_events_bounded(existing: &[EventRecord], incoming: &[EventRecord], max_events: usize) -> Vec<EventRecord> {
    let mut merged = merge_events(existing, incoming);
    merged.truncate(max_events.max(1));
    merged
}

fn event_seq_bounds(events: &[EventRecord]) -> Option<(i64, i64)> {
    let first = events.first()?.seq;
    let (mut min_seq, mut max_seq) = (first, first);
    for ev in events.iter().skip(1) {
        min_seq = min_seq.min(ev.seq);
        max_seq = max_seq.max(ev.seq);
    }
    Some((min_seq, max_seq))
}

fn fold_live_events_checked(existing: &[EventRecord], fresh: &[EventRecord]) -> (Vec<EventRecord>, bool) {
    let Some((oldest_fresh, newest_fresh)) = event_seq_bounds(fresh) else {
        return (Vec::new(), !existing.is_empty());
    };
    let Some((_, newest_existing)) = event_seq_bounds(existing) else {
        return (merge_events(&[], fresh), true);
    };
    if oldest_fresh > newest_existing.saturating_add(1) || newest_fresh < newest_existing {
        return (merge_events(&[], fresh), true);
    }
    (merge_events(existing, fresh), false)
}

/// Folds a fresh live window into an existing logbook, discarding stale history if a sequence gap, rewind
/// (including overlapping rewinds), or empty reset occurred, and retaining at most `max_events` newest events.
#[must_use]
pub fn fold_live_events_bounded(
    existing: &[EventRecord],
    fresh: &[EventRecord],
    max_events: usize,
) -> Vec<EventRecord> {
    let mut folded = fold_live_events_checked(existing, fresh).0;
    folded.truncate(max_events.max(1));
    folded
}

/// Folds a fresh live window into an existing logbook, discarding stale history if a sequence gap, rewind,
/// or empty reset occurred, capped at [`DEFAULT_MAX_RETAINED_EVENTS`].
#[must_use]
pub fn fold_live_events(existing: &[EventRecord], fresh: &[EventRecord]) -> Vec<EventRecord> {
    fold_live_events_bounded(existing, fresh, DEFAULT_MAX_RETAINED_EVENTS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::WorkflowState;

    fn sample_entry(repo: &str, issue: u64, position: i64) -> QueueEntry {
        QueueEntry {
            repo: repo.into(),
            issue,
            position,
            stage: IssueStage::Queued,
            round: 0,
            blocked_by: Vec::new(),
            lane: None,
            pr_number: None,
            pr_url: None,
            pr_draft: false,
            issue_url: None,
            title: Some(format!("Issue #{issue}")),
            head_sha: None,
            failed_heads: Vec::new(),
            last_verdict: None,
            waiting: None,
            updated_at: 100,
            workflow: WorkflowState::default(),
        }
    }

    fn sample_event(seq: i64) -> EventRecord {
        EventRecord {
            seq,
            ts: seq * 10,
            repo: "drover-ui".into(),
            issue: Some(49),
            kind: "merged".into(),
            actor: "drover".into(),
            data: serde_json::Value::Null,
        }
    }

    #[test]
    fn reducer_tracks_cache_sse_reconnect_and_snapshot_lifecycle() {
        let mut state = BoardState::default();
        let cached = BoardSnapshot {
            fetched_at: 100,
            events: vec![sample_event(5), sample_event(4)],
            ..BoardSnapshot::default()
        };
        let c1 = state.reduce(ReducerAction::CacheLoaded(cached));
        assert!(c1.changed && state.stale);

        let c_conn = state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
        assert!(c_conn.connection_changed && !c_conn.should_refresh && !state.refresh_needed);

        let c2 = state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
        assert!(c2.connection_changed && c2.should_refresh && state.refresh_needed);
        assert!(
            !state
                .reduce(ReducerAction::ConnectionChanged(ConnectionState::Live))
                .changed
        );

        let c3 = state.reduce(ReducerAction::SseEventReceived(SseEvent::Update {
            reason: "tick".into(),
            id: "ev-9".into(),
        }));
        assert!(c3.should_refresh);
        assert_eq!(state.last_event_id.as_deref(), Some("ev-9"));

        let fresh = BoardSnapshot {
            fetched_at: 200,
            events: vec![sample_event(6), sample_event(5)],
            ..BoardSnapshot::default()
        };
        state.reduce(ReducerAction::SnapshotReceived(fresh));
        assert!(!state.stale && !state.refresh_needed && state.last_error.is_none());
        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![6, 5, 4]);

        state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Reconnecting));
        assert!(state.stale);
        assert_eq!(state.sse_reconnects, 1);
    }

    #[test]
    fn optimistic_queue_and_ask_mutations_update_state() {
        let mut state = BoardState::default();
        state.snapshot.queue = vec![sample_entry("r", 10, 0), sample_entry("r", 20, 1)];
        assert_eq!(state.move_to_top_order("r", 20), vec![20, 10]);

        let reordered = state.reduce(ReducerAction::QueueReordered {
            repo: "r".into(),
            order: vec![20, 10],
        });
        assert!(reordered.changed);
        assert_eq!(state.repo_queue_order("r"), vec![20, 10]);

        state.reduce(ReducerAction::QueueItemParked {
            repo: "r".into(),
            issue: 10,
            parked: true,
        });
        assert_eq!(state.snapshot.queue[1].stage, IssueStage::Parked);

        state.reduce(ReducerAction::QueueItemRemoved {
            repo: "r".into(),
            issue: 20,
        });
        assert_eq!(state.repo_queue_order("r"), vec![10]);
    }

    #[test]
    fn fold_live_events_replaces_history_on_sequence_gap() {
        let old = vec![sample_event(3), sample_event(2)];
        let gapped = vec![sample_event(10), sample_event(9)];
        let folded = fold_live_events(&old, &gapped);
        let seqs: Vec<i64> = folded.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![10, 9]);
    }

    #[test]
    fn reducer_enforces_bounded_event_retention_across_overlapping_windows() {
        let mut state = BoardState::default().with_max_retained_events(100);
        for step in 0_i64..6 {
            let start = step * 40 + 1;
            let end = start + 79;
            let window: Vec<EventRecord> = (start..=end).rev().map(sample_event).collect();
            state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
                fetched_at: end,
                events: window,
                ..BoardSnapshot::default()
            }));
            assert!(state.snapshot.events.len() <= 100);
        }

        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        let expected: Vec<i64> = (181..=280).rev().collect();
        assert_eq!(seqs, expected);

        // Lowering the retention cap trims existing retained history immediately.
        state.set_max_retained_events(25);
        let trimmed: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(trimmed, (256..=280).rev().collect::<Vec<i64>>());
    }

    #[test]
    fn default_fold_live_events_caps_at_default_max_retained_events() {
        let mut retained = Vec::new();
        for start in (1_i64..=5_401).step_by(200) {
            let window: Vec<EventRecord> = (start..start + 250).rev().map(sample_event).collect();
            retained = fold_live_events(&retained, &window);
            assert!(retained.len() <= DEFAULT_MAX_RETAINED_EVENTS);
        }
        assert_eq!(retained.len(), DEFAULT_MAX_RETAINED_EVENTS);
        assert_eq!(retained.first().map(|e| e.seq), Some(5_650));
        assert_eq!(retained.last().map(|e| e.seq), Some(651));
    }

    #[test]
    fn fold_live_events_and_reducer_reset_on_overlapping_and_disjoint_rewinds() {
        let initial: Vec<EventRecord> = (1_i64..=100).rev().map(sample_event).collect();
        let rewound: Vec<EventRecord> = (1_i64..=20).rev().map(sample_event).collect();

        // Overlapping rewind (1..=100 -> 1..=20) must drop obsolete events 21..=100.
        let folded = fold_live_events(&initial, &rewound);
        let folded_seqs: Vec<i64> = folded.iter().map(|e| e.seq).collect();
        assert_eq!(folded_seqs, (1_i64..=20).rev().collect::<Vec<i64>>());

        // Partial overlapping rewind (50..=100 -> 1..=60) must drop obsolete events 61..=100.
        let upper: Vec<EventRecord> = (50_i64..=100).rev().map(sample_event).collect();
        let partial_rewind: Vec<EventRecord> = (1_i64..=60).rev().map(sample_event).collect();
        let partial_seqs: Vec<i64> = fold_live_events(&upper, &partial_rewind)
            .iter()
            .map(|e| e.seq)
            .collect();
        assert_eq!(partial_seqs, (1_i64..=60).rev().collect::<Vec<i64>>());

        // Same behavior through BoardState::reduce(SnapshotReceived).
        let mut state = BoardState::default();
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 100,
            events: initial,
            ..BoardSnapshot::default()
        }));
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 200,
            events: rewound,
            ..BoardSnapshot::default()
        }));
        let reduced_seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(reduced_seqs, (1_i64..=20).rev().collect::<Vec<i64>>());

        // Disjoint rewind (50..=100 -> 1..=10) also resets cleanly.
        let disjoint_seqs: Vec<i64> =
            fold_live_events(&upper, &(1_i64..=10).rev().map(sample_event).collect::<Vec<_>>())
                .iter()
                .map(|e| e.seq)
                .collect();
        assert_eq!(disjoint_seqs, (1_i64..=10).rev().collect::<Vec<i64>>());
    }

    #[test]
    fn fold_live_events_and_reducer_clear_history_on_empty_fresh_window() {
        let initial: Vec<EventRecord> = (1_i64..=50).rev().map(sample_event).collect();

        // Direct fold with empty fresh window clears obsolete retained history.
        assert_eq!(fold_live_events(&initial, &[]), Vec::new());

        // Reducer SnapshotReceived with empty events clears retained history and resumes cleanly on new events.
        let mut state = BoardState::default();
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 100,
            events: initial,
            ..BoardSnapshot::default()
        }));
        assert_eq!(state.snapshot.events.len(), 50);

        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 200,
            events: Vec::new(),
            ..BoardSnapshot::default()
        }));
        assert_eq!(state.snapshot.events, Vec::new());

        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 300,
            events: (1_i64..=5).rev().map(sample_event).collect(),
            ..BoardSnapshot::default()
        }));
        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![5, 4, 3, 2, 1]);
    }

    #[test]
    fn connecting_to_live_always_requires_refresh_after_cold_warm_and_errored_states() {
        // Cold state: Disconnected -> Connecting -> Live must trigger refresh so silent SSE cannot leave board empty.
        let mut cold = BoardState::default();
        let c1 = cold.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
        assert!(!c1.should_refresh);
        let c2 = cold.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
        assert!(c2.should_refresh && cold.refresh_needed);

        // Warm state: even after a fresh initial snapshot, Connecting -> Live must still require a post-subscribe
        // refresh so changes between the initial HTTP snapshot and SSE connect are never lost on a quiet stream.
        let mut warm = BoardState::default();
        warm.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 100,
            ..BoardSnapshot::default()
        }));
        warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
        let c3 = warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
        assert!(c3.should_refresh && warm.refresh_needed);
        // Redundant Live -> Live transition remains a no-op.
        let c3_dup = warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
        assert!(!c3_dup.changed && !c3_dup.should_refresh);

        // After an ErrorOccurred (e.g., failed refresh on resume), Connecting -> Live must require refresh.
        let mut errored = BoardState::default();
        errored.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 100,
            ..BoardSnapshot::default()
        }));
        errored.reduce(ReducerAction::ErrorOccurred("503 unavailable".into()));
        errored.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
        let c4 = errored.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
        assert!(c4.should_refresh && errored.refresh_needed);
    }

    #[test]
    fn revision_increments_monotonically_on_every_state_change() {
        let mut state = BoardState::default();
        assert_eq!(state.revision, 0);

        state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
            fetched_at: 10,
            events: vec![sample_event(1), sample_event(2)],
            ..BoardSnapshot::default()
        }));
        assert_eq!(state.revision, 1);

        // No-op transition leaves revision unchanged.
        state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Disconnected));
        assert_eq!(state.revision, 1);

        state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
        assert_eq!(state.revision, 2);

        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 20,
            events: vec![sample_event(3), sample_event(2)],
            ..BoardSnapshot::default()
        }));
        assert_eq!(state.revision, 3);

        // Trimming retained events increments revision.
        state.set_max_retained_events(1);
        assert_eq!(state.revision, 4);

        // Setting a larger cap without trimming leaves revision unchanged.
        state.set_max_retained_events(10);
        assert_eq!(state.revision, 4);
    }

    #[test]
    fn snapshot_and_pagination_trim_events_to_configurable_cap() {
        let mut state = BoardState::with_max_events(3);
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 100,
            events: vec![sample_event(3), sample_event(2), sample_event(1)],
            ..BoardSnapshot::default()
        }));
        // Merging a newer overlapping window trims the oldest events to stay at max_events=3.
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 200,
            events: vec![sample_event(5), sample_event(4), sample_event(3)],
            ..BoardSnapshot::default()
        }));
        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![5, 4, 3]);

        // Loading an older page cannot grow past max_events either.
        let change = state.reduce(ReducerAction::EventsPageLoaded(vec![sample_event(2), sample_event(1)]));
        assert!(!change.changed);
        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![5, 4, 3]);

        // Raising the cap allows older pages; lowering trims immediately.
        state.set_max_events(5);
        let change = state.reduce(ReducerAction::EventsPageLoaded(vec![sample_event(2), sample_event(1)]));
        assert!(change.changed);
        assert_eq!(state.snapshot.events.len(), 5);
        state.set_max_events(2);
        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![5, 4]);

        // Default cap is DEFAULT_MAX_EVENTS, and legacy JSON without max_events deserializes with it.
        assert_eq!(BoardState::default().max_events, DEFAULT_MAX_EVENTS);
        let decoded: BoardState = serde_json::from_str(
            r#"{"connection":"disconnected","snapshot":{},"stale":false,"refresh_needed":false,"last_error":null,"sse_reconnects":0,"last_event_id":null}"#,
        )
        .expect("decode legacy BoardState");
        assert_eq!(decoded.max_events, DEFAULT_MAX_EVENTS);

        // Zero disables trimming.
        let mut uncapped = BoardState::with_max_events(0);
        uncapped.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            events: vec![sample_event(2), sample_event(1)],
            ..BoardSnapshot::default()
        }));
        uncapped.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            events: vec![sample_event(4), sample_event(3), sample_event(2)],
            ..BoardSnapshot::default()
        }));
        assert_eq!(uncapped.snapshot.events.len(), 4);
    }

    #[test]
    fn apply_older_events_page_expands_past_live_cap_and_marks_exhausted_at_ceiling() {
        // Fill BoardState to the default 2,000 live cap (seqs 1001..=3000).
        let mut state = BoardState::default();
        let initial: Vec<EventRecord> = (1001..=3000).rev().map(sample_event).collect();
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 100,
            events: initial,
            ..BoardSnapshot::default()
        }));
        assert_eq!(state.snapshot.events.len(), DEFAULT_MAX_EVENTS);
        assert_eq!(state.max_events, DEFAULT_MAX_EVENTS);

        // Loading an older page expands retention past 2,000 and keeps the older events.
        let older_page: Vec<EventRecord> = (901..=1000).rev().map(sample_event).collect();
        let outcome = state.apply_older_events_page(&older_page, 2_200);
        assert!(outcome.changed);
        assert!(!outcome.exhausted);
        assert!(!outcome.cap_reached);
        assert_eq!(outcome.retained, 2_100);
        assert_eq!(state.max_events, 2_100);
        assert_eq!(state.snapshot.events.last().map(|ev| ev.seq), Some(901));

        // A subsequent live snapshot keeps the expanded cap instead of dropping back to 2,000.
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 200,
            events: vec![sample_event(3002), sample_event(3001), sample_event(3000)],
            ..BoardSnapshot::default()
        }));
        assert_eq!(state.snapshot.events.len(), 2_100);
        assert_eq!(state.snapshot.events.first().map(|ev| ev.seq), Some(3002));
        assert_eq!(state.snapshot.events.last().map(|ev| ev.seq), Some(903));

        // Duplicate-only page reports unchanged + exhausted without cap_reached.
        let dup = state.apply_older_events_page(&[sample_event(903), sample_event(904)], 2_200);
        assert!(!dup.changed);
        assert!(dup.exhausted);
        assert!(!dup.cap_reached);

        // Hitting max_ceiling retains up to the ceiling and sets exhausted + cap_reached.
        let past_ceiling: Vec<EventRecord> = (700..=902).rev().map(sample_event).collect();
        let capped = state.apply_older_events_page(&past_ceiling, 2_200);
        assert!(capped.changed);
        assert!(capped.exhausted);
        assert!(capped.cap_reached);
        assert_eq!(capped.retained, 2_200);
        assert_eq!(state.max_events, 2_200);

        // Empty page is always exhausted and not cap_reached.
        let empty = state.apply_older_events_page(&[], 2_200);
        assert!(!empty.changed && empty.exhausted && !empty.cap_reached);
    }

    #[test]
    fn repo_queue_order_and_mutations_ignore_terminal_entries() {
        let mut merged = sample_entry("r", 10, 0);
        merged.stage = IssueStage::Merged;
        let mut closed = sample_entry("r", 11, 1);
        closed.stage = IssueStage::Closed;
        let active_a = sample_entry("r", 20, 2);
        let active_b = sample_entry("r", 30, 3);

        let mut state = BoardState::default();
        state.snapshot.queue = vec![merged, closed, active_a, active_b];

        assert_eq!(state.repo_queue_order("r"), vec![20, 30]);
        assert_eq!(state.move_to_top_order("r", 30), vec![30, 20]);
        assert!(
            state.move_to_top_order("r", 10).is_empty(),
            "merged entries must not produce a reorder payload"
        );
        assert!(
            state.move_to_top_order("r", 11).is_empty(),
            "closed entries must not produce a reorder payload"
        );

        // Optimistic park/remove/reorder must leave terminal entries untouched.
        assert!(
            !state
                .reduce(ReducerAction::QueueItemParked {
                    repo: "r".into(),
                    issue: 10,
                    parked: true,
                })
                .changed
        );
        assert!(
            !state
                .reduce(ReducerAction::QueueItemRemoved {
                    repo: "r".into(),
                    issue: 11,
                })
                .changed
        );
        assert_eq!(state.snapshot.queue[0].stage, IssueStage::Merged);
        assert_eq!(state.snapshot.queue[1].stage, IssueStage::Closed);
    }

    #[test]
    fn events_history_gen_advances_only_when_history_is_replaced() {
        let mut state = BoardState::default();
        assert_eq!(state.events_history_gen, 0);

        // CacheLoaded replaces history.
        state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
            events: vec![sample_event(5), sample_event(4)],
            ..BoardSnapshot::default()
        }));
        let gen_cache = state.events_history_gen;
        assert_eq!(gen_cache, 1);

        // Overlapping live snapshot preserves generation.
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            events: vec![sample_event(7), sample_event(6), sample_event(5)],
            ..BoardSnapshot::default()
        }));
        assert_eq!(state.events_history_gen, gen_cache);

        // Paginating older pages preserves generation.
        let outcome = state.apply_older_events_page(&[sample_event(3), sample_event(2)], 100);
        assert!(outcome.changed);
        assert_eq!(state.events_history_gen, gen_cache);

        // Sequence gap replaces history and advances generation.
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            events: vec![sample_event(50), sample_event(49)],
            ..BoardSnapshot::default()
        }));
        let gen_gap = state.events_history_gen;
        assert_eq!(gen_gap, gen_cache + 1);
        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![50, 49]);

        // Backwards sequence reset also replaces history and advances generation.
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            events: vec![sample_event(3), sample_event(2)],
            ..BoardSnapshot::default()
        }));
        let gen_reset = state.events_history_gen;
        assert_eq!(gen_reset, gen_gap + 1);
        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs, vec![3, 2]);

        // Emptying history advances generation, while empty -> empty does not.
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot::default()));
        assert_eq!(state.events_history_gen, gen_reset + 1);
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot::default()));
        assert_eq!(state.events_history_gen, gen_reset + 1);
    }

    #[test]
    fn overlapping_backwards_sequence_reset_replaces_obsolete_events_and_bumps_generation() {
        let mut state = BoardState::default();
        let cached_events: Vec<EventRecord> = (1..=100).rev().map(sample_event).collect();
        state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
            fetched_at: 100,
            events: cached_events,
            ..BoardSnapshot::default()
        }));
        let gen_before = state.events_history_gen;
        assert_eq!(state.snapshot.events.len(), 100);

        // Server restarts/resets sequence to 1..=10 (overlapping the cached 1..=100 range).
        let reset_events: Vec<EventRecord> = (1..=10).rev().map(sample_event).collect();
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: 200,
            events: reset_events,
            ..BoardSnapshot::default()
        }));

        let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
        let expected: Vec<i64> = (1..=10).rev().collect();
        assert_eq!(
            seqs, expected,
            "obsolete events 11..=100 must be dropped on overlapping backwards reset"
        );
        assert_eq!(
            state.events_history_gen,
            gen_before + 1,
            "overlapping backwards reset must bump events_history_gen to invalidate outstanding pagination"
        );
    }
}
