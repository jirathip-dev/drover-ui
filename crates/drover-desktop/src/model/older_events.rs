use drover_client::{BoardState, EventRecord, merge_events};
use drover_presentation::events::{EventScope, EventsEnd};

use super::controller::OlderEventsResponse;

#[derive(Debug, Clone)]
pub(super) struct FetchedOlderEvents {
    pub page: Vec<EventRecord>,
    pub end: EventsEnd,
    pub cursor: Option<i64>,
    pub fallback_limit: Option<usize>,
    pub failed: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct OlderAsk {
    pub scope: EventScope,
    pub before_seq: i64,
    pub history_gen: u64,
    pub max: usize,
    pub held: Vec<EventRecord>,
}

impl OlderAsk {
    pub(super) fn rows_to_hold(scope: &EventScope, board: &BoardState) -> Vec<EventRecord> {
        if scope.is_everything() {
            board.snapshot.events.clone()
        } else {
            Vec::new()
        }
    }

    pub(super) fn trimmed_since(&self, board: &BoardState) -> Vec<EventRecord> {
        let oldest = board.snapshot.events.iter().map(|ev| ev.seq).min();
        let newest_held = self.held.iter().map(|ev| ev.seq).max();
        let (Some(oldest), Some(newest_held)) = (oldest, newest_held) else {
            return Vec::new();
        };
        if newest_held.saturating_add(1) < oldest {
            return Vec::new();
        }
        self.held.iter().filter(|ev| ev.seq < oldest).cloned().collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Placed {
    stale: bool,
    exhausted: bool,
    cap_reached: bool,
}

impl FetchedOlderEvents {
    pub(super) fn joins_board(&self, scope: &EventScope) -> bool {
        scope.is_everything() && (self.failed.is_none() || !self.page.is_empty())
    }

    fn ended(&self) -> bool {
        self.end == EventsEnd::History
    }

    fn leaves_gap(&self, board: &BoardState, trimmed: &[EventRecord], before_seq: i64) -> bool {
        let oldest = board.snapshot.events.iter().chain(trimmed).map(|ev| ev.seq).min();
        let newest = self.page.iter().map(|ev| ev.seq).max();
        oldest.is_some_and(|oldest| match self.fallback_limit {
            Some(_) => newest.is_some_and(|max| max.saturating_add(1) < oldest),
            None => oldest > before_seq,
        })
    }

    pub(super) fn keep_aside(&self, board: &BoardState, ask: &OlderAsk) -> Placed {
        let stale = board.events_history_gen != ask.history_gen;
        Placed {
            stale,
            exhausted: self.ended() && !stale,
            cap_reached: false,
        }
    }

    pub(super) fn merge(&self, board: &mut BoardState, ask: &OlderAsk) -> (bool, Placed) {
        let trimmed = ask.trimmed_since(board);
        if self.leaves_gap(board, &trimmed, ask.before_seq) || board.events_history_gen != ask.history_gen {
            let stale = Placed {
                stale: true,
                exhausted: false,
                cap_reached: false,
            };
            return (false, stale);
        }
        let outcome = board.apply_older_events_page(&merge_events(&trimmed, &self.page), ask.max);
        let placed = Placed {
            stale: false,
            exhausted: outcome.exhausted || self.ended(),
            cap_reached: outcome.cap_reached,
        };
        (outcome.changed, placed)
    }

    pub(super) fn answer(self, ask: OlderAsk, placed: Placed) -> OlderEventsResponse {
        OlderEventsResponse {
            scope: ask.scope,
            before_seq: ask.before_seq,
            history_gen: ask.history_gen,
            stale: placed.stale,
            exhausted: placed.exhausted,
            cap_reached: placed.cap_reached,
            next_fallback_limit: self.fallback_limit,
            cursor: self.cursor,
            reached: match self.end {
                EventsEnd::PageLimit { reached } => Some(reached),
                _ => None,
            },
            page: self.page,
            failed: self.failed,
        }
    }
}
