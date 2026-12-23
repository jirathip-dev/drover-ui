use std::collections::HashMap;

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
    /// Closed issues carrying an `epic:` label, counted toward each epic's merged progress.
    #[serde(default)]
    pub closed_epic_issues: Vec<FleetIssue>,
    pub setup: Option<SetupSnapshot>,
    /// Transient fetch error from `GET /api/v1/setup` (`None` on success or `404`/`405`/`501` unsupported). When `Some`, [`BoardState::reduce`] preserves any previously loaded `setup` instead of clearing it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_error: Option<String>,
    pub jobs: Option<Vec<JobInfo>>,
    /// Transient fetch error from `GET /api/v1/jobs` (`None` on success or `404`/`405`/`501` unsupported). When `Some`, [`BoardState::reduce`] preserves any previously loaded `jobs` instead of clearing it.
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
            closed_epic_issues: Vec::new(),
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
    /// Monotonic generation bumped whenever [`BoardSnapshot::events`] history is replaced (cache load, sequence gap, backwards reset, or empty/non-empty reset).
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
    CacheLoaded(BoardSnapshot),
    SnapshotReceived(BoardSnapshot),
    EventsPageLoaded(Vec<EventRecord>),
    ConnectionChanged(ConnectionState),
    SseEventReceived(SseEvent),
    AskAnswered(AskRecord),
    RepoPauseUpdated(RepoStatus),
    QueueItemRemoved { repo: String, issue: u64 },
    QueueItemParked { repo: String, issue: u64, parked: bool },
    QueueReordered { repo: String, order: Vec<u64> },
    ErrorOccurred(String),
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

    /// Sets the maximum number of live events retained in [`Self::snapshot`] (clamped to `>= 1`), trimming any excess older events immediately.
    pub fn set_max_retained_events(&mut self, max_events: usize) {
        self.set_max_events(max_events.max(1));
    }

    /// Merges an explicitly paginated older events page, expanding [`Self::max_events`] up to `max_ceiling` when needed so `[load older]` still works once the live cap (`2_000`) is full.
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
        if let Some(limit) = ceiling {
            merged.truncate(limit);
        }
        if self.max_events > 0 {
            self.max_events = self.max_events.max(merged.len());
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
                snapshot.events = merge_events(&[], &snapshot.events);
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
        let active = self
            .snapshot
            .queue
            .iter()
            .filter(|item| is_active_in(item, repo))
            .map(|item| (item.position, item.issue))
            .collect();
        unique_issues_by_position(active)
    }

    /// Computes a new active queue order for `repo` with `issue` moved to the front. Returns an empty `Vec` if `issue` is not actively queued in `repo` (for example merged or closed).
    #[must_use]
    pub fn move_to_top_order(&self, repo: &str, issue: u64) -> Vec<u64> {
        promote_issue(&self.repo_queue_order(repo), issue)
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
        if answered.is_open() {
            for ask in &mut self.snapshot.asks {
                if ask.id == answered.id {
                    *ask = answered.clone();
                    changed = true;
                }
            }
        } else {
            let before = self.snapshot.asks.len();
            self.snapshot.asks.retain(|ask| ask.id != answered.id);
            changed = self.snapshot.asks.len() != before;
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

fn is_active_in(item: &QueueEntry, repo: &str) -> bool {
    item.repo == repo && !item.stage.is_terminal()
}

fn unique_issues_by_position(mut entries: Vec<(i64, u64)>) -> Vec<u64> {
    entries.sort_unstable();
    let mut order = Vec::with_capacity(entries.len());
    for (_, issue) in entries {
        if !order.contains(&issue) {
            order.push(issue);
        }
    }
    order
}

fn promote_issue(current: &[u64], issue: u64) -> Vec<u64> {
    if !current.contains(&issue) {
        return Vec::new();
    }
    let mut order = Vec::with_capacity(current.len());
    order.push(issue);
    for &num in current {
        if num != issue {
            order.push(num);
        }
    }
    order
}

fn newest_first_unique(events: &[EventRecord]) -> Vec<&EventRecord> {
    let mut ordered: Vec<&EventRecord> = events.iter().rev().collect();
    ordered.sort_by_key(|ev| std::cmp::Reverse(ev.seq));
    ordered.dedup_by_key(|ev| ev.seq);
    ordered
}

fn merge_descending_bounded<'a>(
    existing: &[&'a EventRecord],
    incoming: &[&'a EventRecord],
    limit: usize,
) -> Vec<&'a EventRecord> {
    let cap = existing.len().saturating_add(incoming.len()).min(limit);
    let mut out = Vec::with_capacity(cap);
    let (mut a, mut b) = (existing, incoming);
    while out.len() < limit {
        match (a.split_first(), b.split_first()) {
            (Some((ea, ra)), Some((eb, rb))) => match ea.seq.cmp(&eb.seq) {
                std::cmp::Ordering::Greater => {
                    out.push(*ea);
                    a = ra;
                }
                std::cmp::Ordering::Less => {
                    out.push(*eb);
                    b = rb;
                }
                std::cmp::Ordering::Equal => {
                    out.push(*eb);
                    a = ra;
                    b = rb;
                }
            },
            (Some((ea, ra)), None) => {
                out.push(*ea);
                a = ra;
            }
            (None, Some((eb, rb))) => {
                out.push(*eb);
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
    merge_descending_bounded(
        &newest_first_unique(existing),
        &newest_first_unique(incoming),
        max_events.max(1),
    )
    .into_iter()
    .cloned()
    .collect()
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

/// Folds a fresh live window into an existing logbook, discarding stale history if a sequence gap, rewind (including overlapping rewinds), or empty reset occurred, and retaining at most `max_events` newest events.
#[must_use]
pub fn fold_live_events_bounded(
    existing: &[EventRecord],
    fresh: &[EventRecord],
    max_events: usize,
) -> Vec<EventRecord> {
    fold_live_events_checked_bounded(existing, fresh, max_events).0
}

/// Folds a fresh live window into an existing logbook, discarding stale history if a sequence gap, rewind, or empty reset occurred, capped at [`DEFAULT_MAX_RETAINED_EVENTS`].
#[must_use]
pub fn fold_live_events(existing: &[EventRecord], fresh: &[EventRecord]) -> Vec<EventRecord> {
    fold_live_events_bounded(existing, fresh, DEFAULT_MAX_RETAINED_EVENTS)
}

#[cfg(kani)]
#[path = "state_kani.rs"]
mod kani_proofs;

fn should_retain_queue_item(item: &QueueEntry, repo: &str, issue: u64) -> bool {
    !(item.repo == repo && item.issue == issue && !item.stage.is_terminal())
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
