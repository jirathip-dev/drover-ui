use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::models::{
    AskRecord, DEFAULT_DONE_HOURS, DashboardStats, EventRecord, FleetIssue, IssueStage, JobInfo, LaneInfo, NeedsYou,
    Pet, PetList, QueueEntry, RecentDoneItem, RepoStatus, SetupSnapshot, StatusSnapshot,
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
    pub done_hours: u64,
    pub lanes: Vec<LaneInfo>,
    pub asks: Vec<AskRecord>,
    pub events: Vec<EventRecord>,
    pub issues: Vec<FleetIssue>,
    /// Closed issues carrying an `epic:` label, counted toward each epic's merged progress.
    pub closed_epic_issues: Vec<FleetIssue>,
    pub setup: Option<SetupSnapshot>,
    /// Transient fetch error from `GET /api/v1/setup` (`None` on success or `404`/`405`/`501` unsupported). When `Some`, [`BoardState::reduce`] preserves any previously loaded `setup` instead of clearing it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_error: Option<String>,
    pub jobs: Option<Vec<JobInfo>>,
    /// Transient fetch error from `GET /api/v1/jobs` (`None` on success or `404`/`405`/`501` unsupported). When `Some`, [`BoardState::reduce`] preserves any previously loaded `jobs` instead of clearing it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jobs_error: Option<String>,
    /// What waits for the owner, or `None` when the server is too old to say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_you: Option<NeedsYou>,
    /// Transient fetch error from `GET /api/v1/needs-you`. When `Some`, [`BoardState::reduce`] keeps the last answer and nobody may call the board good.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_you_error: Option<String>,
    /// The server's pets, or `None` when the server is too old to have any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pets: Option<PetList>,
    /// Transient fetch error from `GET /api/v1/pets`. When `Some`, [`BoardState::reduce`] keeps the last pets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pets_error: Option<String>,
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
            needs_you: None,
            needs_you_error: None,
            pets: None,
            pets_error: None,
        }
    }
}

/// Default maximum number of merged events retained in [`BoardSnapshot::events`] (`2_000`).
pub const DEFAULT_MAX_EVENTS: usize = 2_000;

/// Default ceiling for merged events when the user explicitly paginates older logbook pages (`10_000`).
pub const DEFAULT_MAX_PAGINATED_EVENTS: usize = 10_000;

/// Default maximum number of live events retained by [`fold_live_events`] (`5_000`).
pub const DEFAULT_MAX_RETAINED_EVENTS: usize = 5_000;

/// Reduced client state driven by HTTP snapshots, SSE stream events, cache loads, and optimistic mutations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardState {
    /// Monotonically increasing revision incremented on every state mutation so async UI listeners can reject older snapshots.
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
    pub max_events: usize,
    /// Monotonic generation bumped whenever [`BoardSnapshot::events`] history is replaced (cache load, sequence gap, backwards reset, or empty/non-empty reset).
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
    PetsChanged(PetList),
    PetAdded(Pet),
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
    #[doc(hidden)]
    #[must_use]
    pub const fn only_changed(changed: bool) -> Self {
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
            self.bump_revision();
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
                retained: self.snapshot.events.len(),
                exhausted: true,
                ..EventsPageOutcome::default()
            };
        }
        let capped = self.max_events > 0 && max_ceiling > 0;
        let ceiling = if capped {
            max_ceiling.max(self.max_events)
        } else {
            usize::MAX
        };
        let changed = self.merge_page(page, ceiling);
        if changed {
            self.bump_revision();
        }
        let retained = self.snapshot.events.len();
        if self.max_events > 0 {
            self.max_events = self.max_events.max(retained);
        }
        EventsPageOutcome {
            changed,
            retained,
            exhausted: !changed || retained >= ceiling,
            cap_reached: retained >= ceiling,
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
                StateChange::only_changed(self.merge_page(&page, self.event_limit()))
            }
            ReducerAction::ConnectionChanged(next) => self.apply_connection(next),
            ReducerAction::SseEventReceived(event) => self.apply_sse_event(&event),
            ReducerAction::AskAnswered(ask) => self.apply_ask_answered(&ask),
            ReducerAction::RepoPauseUpdated(repo) => self.apply_repo_pause(&repo),
            ReducerAction::QueueItemRemoved { repo, issue } => self.apply_queue_removed(&repo, issue),
            ReducerAction::QueueItemParked { repo, issue, parked } => self.apply_queue_parked(&repo, issue, parked),
            ReducerAction::QueueReordered { repo, order } => self.apply_queue_reordered(&repo, &order),
            ReducerAction::PetsChanged(pets) => self.apply_pets(pets),
            ReducerAction::PetAdded(pet) => self.apply_pet_added(pet),
            ReducerAction::ErrorOccurred(message) => {
                let changed = self.last_error.as_deref() != Some(message.as_str());
                self.last_error = Some(message);
                StateChange::only_changed(changed)
            }
            ReducerAction::ErrorCleared => StateChange::only_changed(self.last_error.take().is_some()),
        };
        if change.changed {
            self.bump_revision();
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

    const fn bump_revision(&mut self) {
        self.revision = self.revision.saturating_add(1);
    }

    const fn event_limit(&self) -> usize {
        if self.max_events == 0 {
            usize::MAX
        } else {
            self.max_events
        }
    }

    fn merge_page(&mut self, page: &[EventRecord], limit: usize) -> bool {
        let merged = merge_events_bounded(&self.snapshot.events, page, limit);
        let changed = merged != self.snapshot.events;
        self.snapshot.events = merged;
        changed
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
        if snapshot.needs_you.is_none() && snapshot.needs_you_error.is_some() {
            snapshot.needs_you = self.snapshot.needs_you.take();
        }
        if snapshot.pets.is_none() && snapshot.pets_error.is_some() {
            snapshot.pets = self.snapshot.pets.take();
        }
        self.snapshot = snapshot;
        self.trim_events();
        self.stale = false;
        self.refresh_needed = false;
        self.last_error = None;
        StateChange::only_changed(true)
    }

    fn apply_pets(&mut self, pets: PetList) -> StateChange {
        let error_cleared = self.snapshot.pets_error.take().is_some();
        let replaced = self.snapshot.pets.as_ref() != Some(&pets);
        self.snapshot.pets = Some(pets);
        StateChange::only_changed(error_cleared || replaced)
    }

    fn apply_pet_added(&mut self, pet: Pet) -> StateChange {
        let Some(list) = &mut self.snapshot.pets else {
            return StateChange::default();
        };
        if list.pets.contains(&pet) {
            return StateChange::default();
        }
        list.pets.retain(|known| known.id != pet.id);
        list.pets.push(pet);
        StateChange::only_changed(true)
    }

    fn trim_events(&mut self) -> bool {
        let before = self.snapshot.events.len();
        self.snapshot.events.truncate(self.event_limit());
        self.snapshot.events.len() != before
    }

    fn apply_connection(&mut self, next: ConnectionState) -> StateChange {
        if self.connection == next {
            return StateChange::default();
        }
        self.connection = next;
        self.stale |= !matches!(next, ConnectionState::Live | ConnectionState::Connecting);
        self.refresh_needed |= next == ConnectionState::Live;
        if next == ConnectionState::Reconnecting {
            self.sse_reconnects = self.sse_reconnects.saturating_add(1);
        }
        StateChange {
            changed: true,
            connection_changed: true,
            should_refresh: next == ConnectionState::Live,
        }
    }

    fn apply_sse_event(&mut self, event: &SseEvent) -> StateChange {
        let (id, is_update) = match event {
            SseEvent::Update { id, .. } => (id, true),
            SseEvent::Other { id, .. } => (id, false),
        };
        let new_id = !id.is_empty() && self.last_event_id.as_ref() != Some(id);
        if new_id {
            self.last_event_id = Some(id.clone());
        }
        self.refresh_needed |= is_update;
        StateChange {
            changed: new_id || is_update,
            connection_changed: false,
            should_refresh: is_update,
        }
    }

    fn apply_ask_answered(&mut self, answered: &AskRecord) -> StateChange {
        let same = |ask: &AskRecord| ask.id == answered.id;
        if answered.is_open() {
            let changed = update_where(&mut self.snapshot.asks, same, |ask| *ask = answered.clone());
            return StateChange::only_changed(changed);
        }
        let listed = remove_where(&mut self.snapshot.asks, same);
        let status = self.snapshot.status.as_mut();
        let counted = status.is_some_and(|status| remove_where(&mut status.open_asks, same));
        let needed = self.settle_need(&format!("ask:{}", answered.id));
        StateChange::only_changed(listed || counted || needed)
    }

    fn settle_need(&mut self, id: &str) -> bool {
        let Some(needs) = self.snapshot.needs_you.as_mut() else {
            return false;
        };
        let settled = remove_where(&mut needs.items, |item| item.id == id);
        needs.ok |= settled && needs.items.is_empty() && needs.unreadable.is_empty();
        settled
    }

    fn apply_repo_pause(&mut self, updated: &RepoStatus) -> StateChange {
        let same = |repo: &RepoStatus| repo.name == updated.name;
        let status = self.snapshot.status.as_mut();
        StateChange::only_changed(
            status.is_some_and(|status| update_where(&mut status.repos, same, |repo| *repo = updated.clone())),
        )
    }

    fn apply_queue_removed(&mut self, repo: &str, issue: u64) -> StateChange {
        let gone = |item: &QueueEntry| !should_retain_queue_item(item, repo, issue);
        StateChange::only_changed(remove_where(&mut self.snapshot.queue, gone))
    }

    fn apply_queue_parked(&mut self, repo: &str, issue: u64, parked: bool) -> StateChange {
        let target = if parked { IssueStage::Parked } else { IssueStage::Queued };
        let moves = |item: &QueueEntry| !should_retain_queue_item(item, repo, issue) && item.stage != target;
        StateChange::only_changed(update_where(&mut self.snapshot.queue, moves, |item| {
            item.stage = target;
        }))
    }

    fn apply_queue_reordered(&mut self, repo: &str, order: &[u64]) -> StateChange {
        let positions: HashMap<u64, i64> = order.iter().copied().zip(0..).collect();
        let mut changed = false;
        for item in &mut self.snapshot.queue {
            if item.repo == repo
                && !item.stage.is_terminal()
                && let Some(&position) = positions.get(&item.issue)
            {
                changed |= item.position != position;
                item.position = position;
            }
        }
        if changed {
            let queue = &mut self.snapshot.queue;
            queue.sort_by(|a, b| (&a.repo, a.position, a.issue).cmp(&(&b.repo, b.position, b.issue)));
        }
        StateChange::only_changed(changed)
    }
}

fn update_where<T>(items: &mut [T], wanted: impl Fn(&T) -> bool, mut apply: impl FnMut(&mut T)) -> bool {
    let mut changed = false;
    for item in items.iter_mut().filter(|item| wanted(item)) {
        apply(item);
        changed = true;
    }
    changed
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

fn remove_where<T>(items: &mut Vec<T>, gone: impl Fn(&T) -> bool) -> bool {
    let before = items.len();
    items.retain(|item| !gone(item));
    items.len() != before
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
    let seqs = || events.iter().map(|event| event.seq);
    Some((seqs().min()?, seqs().max()?))
}

const fn should_replace_live_history(newest_existing: i64, oldest_fresh: i64, newest_fresh: i64) -> bool {
    oldest_fresh > newest_existing.saturating_add(1) || newest_fresh < newest_existing
}

fn fold_live_events_checked(existing: &[EventRecord], fresh: &[EventRecord]) -> (Vec<EventRecord>, bool) {
    let Some((oldest_fresh, newest_fresh)) = event_seq_bounds(fresh) else {
        return (Vec::new(), !existing.is_empty());
    };
    let replaced = event_seq_bounds(existing)
        .is_none_or(|(_, newest)| should_replace_live_history(newest, oldest_fresh, newest_fresh));
    (merge_events(if replaced { &[] } else { existing }, fresh), replaced)
}

/// Folds a fresh live window into an existing logbook, discarding stale history if a sequence gap, rewind, or empty reset occurred, capped at [`DEFAULT_MAX_RETAINED_EVENTS`].
#[must_use]
pub fn fold_live_events(existing: &[EventRecord], fresh: &[EventRecord]) -> Vec<EventRecord> {
    let mut folded = fold_live_events_checked(existing, fresh).0;
    folded.truncate(DEFAULT_MAX_RETAINED_EVENTS);
    folded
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

#[cfg(test)]
#[path = "state_props.rs"]
mod props;
