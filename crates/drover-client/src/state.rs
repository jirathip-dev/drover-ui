//! Deterministic board state reducer shared across desktop (GPUI) and mobile (`SwiftUI` via `UniFFI`).

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::models::{
    AskRecord, DEFAULT_DONE_HOURS, DashboardStats, EventRecord, FleetIssue, IssueStage, LaneInfo, QueueEntry,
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
        }
    }
}

/// Reduced client state driven by HTTP snapshots, SSE stream events, cache loads, and optimistic mutations.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BoardState {
    pub connection: ConnectionState,
    pub snapshot: BoardSnapshot,
    /// `true` when displaying an offline cached snapshot or while disconnected/reconnecting after a drop.
    pub stale: bool,
    /// `true` after an SSE `update` frame or reconnect indicates a fresh HTTP snapshot should be fetched.
    pub refresh_needed: bool,
    pub last_error: Option<String>,
    pub sse_reconnects: u64,
    pub last_event_id: Option<String>,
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

impl BoardState {
    /// Applies `action` deterministically and returns what changed.
    pub fn reduce(&mut self, action: ReducerAction) -> StateChange {
        match action {
            ReducerAction::CacheLoaded(snapshot) => {
                self.snapshot = snapshot;
                self.stale = true;
                StateChange {
                    changed: true,
                    connection_changed: false,
                    should_refresh: false,
                }
            }
            ReducerAction::SnapshotReceived(snapshot) => self.apply_snapshot(snapshot),
            ReducerAction::EventsPageLoaded(page) => {
                let merged = merge_events(&self.snapshot.events, &page);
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
        }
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

    /// Returns the ordered issue numbers currently queued for `repo` (sorted by `position`).
    #[must_use]
    pub fn repo_queue_order(&self, repo: &str) -> Vec<u64> {
        let mut items: Vec<&QueueEntry> = self.snapshot.queue.iter().filter(|item| item.repo == repo).collect();
        items.sort_by_key(|item| (item.position, item.issue));
        items.into_iter().map(|item| item.issue).collect()
    }

    /// Computes a new queue order for `repo` with `issue` moved to the front.
    #[must_use]
    pub fn move_to_top_order(&self, repo: &str, issue: u64) -> Vec<u64> {
        let mut order = Vec::with_capacity(self.snapshot.queue.len());
        order.push(issue);
        for num in self.repo_queue_order(repo) {
            if num != issue {
                order.push(num);
            }
        }
        order
    }

    fn apply_snapshot(&mut self, mut snapshot: BoardSnapshot) -> StateChange {
        if !self.snapshot.events.is_empty() && !snapshot.events.is_empty() {
            snapshot.events = fold_live_events(&self.snapshot.events, &snapshot.events);
        }
        self.snapshot = snapshot;
        self.stale = false;
        self.refresh_needed = false;
        self.last_error = None;
        StateChange {
            changed: true,
            connection_changed: false,
            should_refresh: false,
        }
    }

    fn apply_connection(&mut self, next: ConnectionState) -> StateChange {
        if self.connection == next {
            return StateChange::default();
        }
        let was_down = matches!(
            self.connection,
            ConnectionState::Disconnected | ConnectionState::Reconnecting | ConnectionState::Offline
        );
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
                if was_down {
                    self.refresh_needed = true;
                }
            }
            ConnectionState::Connecting => {}
        }
        StateChange {
            changed: true,
            connection_changed: true,
            should_refresh: self.refresh_needed,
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
            .retain(|item| !(item.repo == repo && item.issue == issue));
        StateChange {
            changed: self.snapshot.queue.len() != before,
            connection_changed: false,
            should_refresh: false,
        }
    }

    fn apply_queue_parked(&mut self, repo: &str, issue: u64, parked: bool) -> StateChange {
        let mut changed = false;
        for item in &mut self.snapshot.queue {
            if item.repo == repo && item.issue == issue {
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

/// Folds a fresh live window into an existing logbook, discarding stale history if a sequence gap occurred.
#[must_use]
pub fn fold_live_events(existing: &[EventRecord], fresh: &[EventRecord]) -> Vec<EventRecord> {
    if existing.is_empty() {
        return fresh.to_vec();
    }
    let newest_existing = existing.iter().map(|ev| ev.seq).max().unwrap_or(0);
    let oldest_fresh = fresh.iter().map(|ev| ev.seq).min().unwrap_or(0);
    if !fresh.is_empty() && oldest_fresh > newest_existing.saturating_add(1) {
        return fresh.to_vec();
    }
    merge_events(existing, fresh)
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
}
