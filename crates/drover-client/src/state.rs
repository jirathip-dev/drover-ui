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
#[serde(default)]
pub struct BoardSnapshot {
    /// Server timestamp (`status.now`) when this snapshot was fetched, or `0` if unavailable.
    pub fetched_at: i64,
    pub status: Option<StatusSnapshot>,
    pub stats: Option<DashboardStats>,
    pub queue: Vec<QueueEntry>,
    pub recent_done: Vec<RecentDoneItem>,
    #[serde(default = "default_done_hours")]
    pub done_hours: u64,
    pub lanes: Vec<LaneInfo>,
    pub asks: Vec<AskRecord>,
    pub events: Vec<EventRecord>,
    pub issues: Vec<FleetIssue>,
    pub setup: Option<SetupSnapshot>,
    /// Transient fetch error from `GET /api/v1/setup` (`None` on success or `404`/`405`/`501` unsupported).
    /// When `Some`, [`BoardState::reduce`] preserves any previously loaded `setup` instead of clearing it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_error: Option<String>,
    pub jobs: Option<Vec<JobInfo>>,
    /// Transient fetch error from `GET /api/v1/jobs` (`None` on success or `404`/`405`/`501` unsupported).
    /// When `Some`, [`BoardState::reduce`] preserves any previously loaded `jobs` instead of clearing it.
    #[serde(skip_serializing_if = "Option::is_none")]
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

impl StateChange {
    const fn only_changed(changed: bool) -> Self {
        Self {
            changed,
            connection_changed: false,
            should_refresh: false,
        }
    }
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
                StateChange::only_changed(true)
            }
            ReducerAction::SnapshotReceived(snapshot) => self.apply_snapshot(snapshot),
            ReducerAction::EventsPageLoaded(page) => {
                let mut merged = merge_events(&self.snapshot.events, &page);
                if self.max_events > 0 {
                    merged.truncate(self.max_events);
                }
                let changed = merged != self.snapshot.events;
                self.snapshot.events = merged;
                StateChange::only_changed(changed)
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
                StateChange::only_changed(changed)
            }
            ReducerAction::ErrorCleared => StateChange::only_changed(self.last_error.take().is_some()),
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
        StateChange::only_changed(true)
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
            changed |= self.snapshot.asks.len() != before;
            if let Some(status) = &mut self.snapshot.status {
                let open_before = status.open_asks.len();
                status.open_asks.retain(|ask| ask.id != answered.id);
                changed |= status.open_asks.len() != open_before;
            }
        }
        StateChange::only_changed(changed)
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
        StateChange::only_changed(changed)
    }

    fn apply_queue_removed(&mut self, repo: &str, issue: u64) -> StateChange {
        let before = self.snapshot.queue.len();
        self.snapshot
            .queue
            .retain(|item| should_retain_queue_item(item, repo, issue));
        StateChange::only_changed(self.snapshot.queue.len() != before)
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
        StateChange::only_changed(changed)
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
        StateChange::only_changed(changed)
    }
}

fn is_strictly_descending(events: &[EventRecord]) -> bool {
    events.windows(2).all(|pair| match pair {
        [a, b] => a.seq > b.seq,
        _ => true,
    })
}

fn merge_descending_bounded(existing: &[EventRecord], incoming: &[EventRecord], limit: usize) -> Vec<EventRecord> {
    let cap = existing.len().saturating_add(incoming.len()).min(limit);
    let mut out = Vec::with_capacity(cap);
    let (mut a, mut b) = (existing, incoming);
    while out.len() < limit {
        match (a.split_first(), b.split_first()) {
            (Some((ea, ra)), Some((eb, rb))) => match ea.seq.cmp(&eb.seq) {
                std::cmp::Ordering::Greater => {
                    out.push(ea.clone());
                    a = ra;
                }
                std::cmp::Ordering::Less => {
                    out.push(eb.clone());
                    b = rb;
                }
                std::cmp::Ordering::Equal => {
                    out.push(eb.clone());
                    a = ra;
                    b = rb;
                }
            },
            (Some((ea, ra)), None) => {
                out.push(ea.clone());
                a = ra;
            }
            (None, Some((eb, rb))) => {
                out.push(eb.clone());
                b = rb;
            }
            (None, None) => break,
        }
    }
    out
}

/// Merges two event slices deduplicated by `seq`, sorted newest (`seq` descending) first.
#[must_use]
pub fn merge_events(existing: &[EventRecord], incoming: &[EventRecord]) -> Vec<EventRecord> {
    merge_events_bounded(existing, incoming, usize::MAX)
}

/// Merges two event slices deduplicated by `seq`, sorted newest (`seq` descending) first, retaining at most `max_events`.
#[must_use]
pub fn merge_events_bounded(existing: &[EventRecord], incoming: &[EventRecord], max_events: usize) -> Vec<EventRecord> {
    let limit = max_events.max(1);
    if is_strictly_descending(existing) && is_strictly_descending(incoming) {
        return merge_descending_bounded(existing, incoming, limit);
    }
    let mut by_seq: BTreeMap<i64, EventRecord> = BTreeMap::new();
    for ev in existing {
        by_seq.insert(ev.seq, ev.clone());
    }
    for ev in incoming {
        by_seq.insert(ev.seq, ev.clone());
    }
    by_seq.into_values().rev().take(limit).collect()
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

const fn should_replace_live_history(newest_existing: i64, oldest_fresh: i64, newest_fresh: i64) -> bool {
    oldest_fresh > newest_existing.saturating_add(1) || newest_fresh < newest_existing
}

fn fold_live_events_checked_bounded(
    existing: &[EventRecord],
    fresh: &[EventRecord],
    max_events: usize,
) -> (Vec<EventRecord>, bool) {
    let Some((oldest_fresh, newest_fresh)) = event_seq_bounds(fresh) else {
        return (Vec::new(), !existing.is_empty());
    };
    let Some((_, newest_existing)) = event_seq_bounds(existing) else {
        return (merge_events_bounded(&[], fresh, max_events), true);
    };
    if should_replace_live_history(newest_existing, oldest_fresh, newest_fresh) {
        return (merge_events_bounded(&[], fresh, max_events), true);
    }
    (merge_events_bounded(existing, fresh, max_events), false)
}

fn fold_live_events_checked(existing: &[EventRecord], fresh: &[EventRecord]) -> (Vec<EventRecord>, bool) {
    fold_live_events_checked_bounded(existing, fresh, usize::MAX)
}

/// Folds a fresh live window into an existing logbook, discarding stale history if a sequence gap, rewind
/// (including overlapping rewinds), or empty reset occurred, and retaining at most `max_events` newest events.
#[must_use]
pub fn fold_live_events_bounded(
    existing: &[EventRecord],
    fresh: &[EventRecord],
    max_events: usize,
) -> Vec<EventRecord> {
    fold_live_events_checked_bounded(existing, fresh, max_events).0
}

/// Folds a fresh live window into an existing logbook, discarding stale history if a sequence gap, rewind,
/// or empty reset occurred, capped at [`DEFAULT_MAX_RETAINED_EVENTS`].
#[must_use]
pub fn fold_live_events(existing: &[EventRecord], fresh: &[EventRecord]) -> Vec<EventRecord> {
    fold_live_events_bounded(existing, fresh, DEFAULT_MAX_RETAINED_EVENTS)
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    fn any_connection_state() -> ConnectionState {
        let idx: u8 = kani::any();
        kani::assume(idx < 5);
        match idx {
            0 => ConnectionState::Disconnected,
            1 => ConnectionState::Connecting,
            2 => ConnectionState::Live,
            3 => ConnectionState::Reconnecting,
            _ => ConnectionState::Offline,
        }
    }

    fn any_issue_stage() -> IssueStage {
        let idx: u8 = kani::any();
        kani::assume(idx < 15);
        match idx {
            0 => IssueStage::Queued,
            1 => IssueStage::Spike,
            2 => IssueStage::Design,
            3 => IssueStage::Architect,
            4 => IssueStage::Impl,
            5 => IssueStage::Checking,
            6 => IssueStage::Review,
            7 => IssueStage::Verify,
            8 => IssueStage::Fix,
            9 => IssueStage::ReadyToMerge,
            10 => IssueStage::Merged,
            11 => IssueStage::WaitingAsk,
            12 => IssueStage::Parked,
            13 => IssueStage::Closed,
            _ => IssueStage::Unknown,
        }
    }

    fn make_event(seq: i64) -> EventRecord {
        EventRecord {
            seq,
            ts: 0,
            repo: String::new(),
            issue: None,
            kind: String::new(),
            actor: String::new(),
            data: serde_json::Value::Null,
        }
    }

    fn make_queue_entry(repo: &str, issue: u64, position: i64, stage: IssueStage) -> QueueEntry {
        QueueEntry {
            repo: repo.to_owned(),
            issue,
            position,
            stage,
            ..QueueEntry::default()
        }
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn verify_event_seq_bounds_exact() {
        let s0: i64 = kani::any();
        let s1: i64 = kani::any();
        let s2: i64 = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= 3);
        let events = [make_event(s0), make_event(s1), make_event(s2)];
        let slice = &events[..len];

        match event_seq_bounds(slice) {
            None => assert_eq!(len, 0),
            Some((min_seq, max_seq)) => {
                assert!(len > 0);
                assert!(min_seq <= max_seq);
                let mut saw_min = false;
                let mut saw_max = false;
                for ev in slice {
                    assert!(ev.seq >= min_seq && ev.seq <= max_seq);
                    if ev.seq == min_seq {
                        saw_min = true;
                    }
                    if ev.seq == max_seq {
                        saw_max = true;
                    }
                }
                assert!(saw_min && saw_max);
            }
        }
    }

    #[kani::proof]
    fn verify_connection_state_machine_laws() {
        let prev = any_connection_state();
        let next = any_connection_state();
        let init_rev: u64 = kani::any();
        let init_reconnects: u64 = kani::any();
        let init_stale: bool = kani::any();
        let init_refresh: bool = kani::any();

        let mut state = BoardState {
            revision: init_rev,
            connection: prev,
            stale: init_stale,
            refresh_needed: init_refresh,
            sse_reconnects: init_reconnects,
            ..BoardState::default()
        };

        let change = state.reduce(ReducerAction::ConnectionChanged(next));
        if prev == next {
            assert_eq!(change, StateChange::default());
            assert_eq!(state.revision, init_rev);
            assert_eq!(state.sse_reconnects, init_reconnects);
            assert_eq!(state.stale, init_stale);
            assert_eq!(state.refresh_needed, init_refresh);
        } else {
            assert!(change.changed && change.connection_changed);
            assert_eq!(state.connection, next);
            assert_eq!(state.revision, init_rev.saturating_add(1));
            match next {
                ConnectionState::Reconnecting => {
                    assert!(state.stale);
                    assert_eq!(state.sse_reconnects, init_reconnects.saturating_add(1));
                    assert!(!change.should_refresh);
                }
                ConnectionState::Offline | ConnectionState::Disconnected => {
                    assert!(state.stale);
                    assert_eq!(state.sse_reconnects, init_reconnects);
                    assert!(!change.should_refresh);
                }
                ConnectionState::Live => {
                    assert!(state.refresh_needed);
                    assert!(change.should_refresh);
                    assert_eq!(state.sse_reconnects, init_reconnects);
                }
                ConnectionState::Connecting => {
                    assert_eq!(state.stale, init_stale);
                    assert_eq!(state.sse_reconnects, init_reconnects);
                    assert!(!change.should_refresh);
                }
            }
        }
    }

    #[kani::proof]
    fn verify_board_state_error_and_retention_laws() {
        let had_error: bool = kani::any();
        let init_rev: u64 = kani::any();
        let mut state = BoardState {
            revision: init_rev,
            last_error: had_error.then(|| "err".to_owned()),
            ..BoardState::default()
        };

        let clear = state.reduce(ReducerAction::ErrorCleared);
        assert_eq!(clear.changed, had_error);
        assert!(state.last_error.is_none());
        if had_error {
            assert_eq!(state.revision, init_rev.saturating_add(1));
        } else {
            assert_eq!(state.revision, init_rev);
        }

        let requested: usize = kani::any();
        state.set_max_retained_events(requested);
        assert!(state.max_retained_events() >= 1);
        assert_eq!(state.max_retained_events(), requested.max(1));
    }

    #[kani::proof]
    fn verify_live_event_history_gap_and_rewind_predicate() {
        let newest_existing: i64 = kani::any();
        let oldest_fresh: i64 = kani::any();
        let newest_fresh: i64 = kani::any();
        kani::assume(oldest_fresh <= newest_fresh);

        let replace = should_replace_live_history(newest_existing, oldest_fresh, newest_fresh);
        let is_rewind = newest_fresh < newest_existing;
        let is_gap = oldest_fresh > newest_existing.saturating_add(1);
        assert_eq!(replace, is_rewind || is_gap);

        // Contiguous overlap or exact next-sequence continuation never discards history.
        if !is_rewind && !is_gap {
            assert!(!replace);
            assert!(newest_fresh >= newest_existing);
            assert!(oldest_fresh <= newest_existing.saturating_add(1));
        }
    }

    #[kani::proof]
    #[kani::unwind(4)]
    fn verify_queue_parked_ignores_terminal_items() {
        let stage = any_issue_stage();
        let issue: u64 = kani::any();
        let target: u64 = kani::any();
        let parked: bool = kani::any();

        let mut state = BoardState::default();
        state.snapshot.queue = vec![make_queue_entry("", issue, 0, stage)];
        let change = state.apply_queue_parked("", target, parked);
        if stage.is_terminal() || issue != target {
            assert!(!change.changed);
            assert_eq!(state.snapshot.queue[0].stage, stage);
        } else {
            let want = if parked { IssueStage::Parked } else { IssueStage::Queued };
            assert_eq!(state.snapshot.queue[0].stage, want);
            assert_eq!(change.changed, stage != want);
        }
    }

    #[kani::proof]
    fn verify_queue_removed_ignores_terminal_items() {
        let stage = any_issue_stage();
        let issue: u64 = kani::any();
        let target: u64 = kani::any();

        let entry = make_queue_entry("", issue, 0, stage);
        let retained = should_retain_queue_item(&entry, "", target);
        if stage.is_terminal() || issue != target {
            assert!(retained);
        } else {
            assert!(!retained);
        }
    }
}

fn should_retain_queue_item(item: &QueueEntry, repo: &str, issue: u64) -> bool {
    !(item.repo == repo && item.issue == issue && !item.stage.is_terminal())
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
