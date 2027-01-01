use drover_protocol::{
    BoardSnapshot, BoardState, DEFAULT_MAX_PAGINATED_EVENTS, EventRecord, EventsQuery, merge_events,
};

use super::events::{EventLoad, EventScope, EventsEnd};

/// Whether `board` holds as much of the whole log as paging back to `max` events allows; `0` has no limit.
#[must_use]
pub fn is_log_full(board: &BoardState, max: usize) -> bool {
    max > 0 && board.max_events > 0 && board.snapshot.events.len() >= max.max(board.max_events)
}

/// Whether a list keeps events that live updates trimmed, because a load is out or its older rows go on below them.
#[must_use]
pub const fn keeps_trimmed(loading: bool, loaded: bool) -> bool {
    loading || loaded
}

/// Older events of one list, kept beside the live ones on the board.
#[derive(Debug, Clone, Default)]
pub struct OlderEvents {
    scope: EventScope,
    rows: Vec<EventRecord>,
    cursor: Option<i64>,
    end: EventsEnd,
    busy: bool,
    turn: u64,
}

impl OlderEvents {
    /// Starts over for `scope` and drops a load that is still out. The whole log is full at once if `board` has no room.
    pub fn show(&mut self, scope: EventScope, board: &BoardState) {
        let full = scope.is_everything() && is_log_full(board, DEFAULT_MAX_PAGINATED_EVENTS);
        self.start(scope);
        if full {
            self.end = EventsEnd::Full;
        }
    }

    fn start(&mut self, scope: EventScope) {
        *self = Self {
            scope,
            turn: self.turn.wrapping_add(1),
            ..Self::default()
        };
    }

    /// Starts over for the same scope, for a board whose history was replaced.
    pub fn restart(&mut self) {
        self.start(self.scope.clone());
    }

    #[must_use]
    pub const fn scope(&self) -> &EventScope {
        &self.scope
    }

    #[must_use]
    pub const fn end(&self) -> EventsEnd {
        self.end
    }

    #[must_use]
    pub const fn is_busy(&self) -> bool {
        self.busy
    }

    #[must_use]
    pub const fn turn(&self) -> u64 {
        self.turn
    }

    /// Listed events that `board` may trim when it takes `incoming` more. Hand them to [`Self::keep_dropped`].
    #[must_use]
    pub fn at_risk(&self, board: &BoardState, incoming: usize) -> Vec<EventRecord> {
        let events = &board.snapshot.events;
        if board.max_events == 0 || events.len() + incoming <= board.max_events {
            return Vec::new();
        }
        events.iter().filter(|e| self.scope.matches(e)).cloned().collect()
    }

    /// Keeps the events that `board` did trim, so a list with loaded history gets no hole.
    pub fn keep_dropped(&mut self, mut at_risk: Vec<EventRecord>, board: &BoardSnapshot) {
        let oldest = board.events.last().map_or(i64::MIN, |e| e.seq);
        at_risk.retain(|e| e.seq < oldest);
        if at_risk.is_empty() {
            return;
        }
        if self.scope.is_everything() {
            if self.end == EventsEnd::History {
                self.restart();
            } else if self.busy && self.end != EventsEnd::Full {
                self.rows = merge_events(&self.rows, &at_risk);
                let room = DEFAULT_MAX_PAGINATED_EVENTS.saturating_sub(board.events.len());
                self.rows.truncate(room);
            }
        } else if keeps_trimmed(self.busy, self.cursor.is_some() || !self.rows.is_empty()) {
            self.keep(&at_risk);
        }
    }

    fn keep(&mut self, rows: &[EventRecord]) {
        self.rows = merge_events(&self.rows, rows);
        if self.rows.len() >= DEFAULT_MAX_PAGINATED_EVENTS {
            self.rows.truncate(DEFAULT_MAX_PAGINATED_EVENTS);
            self.end = EventsEnd::Full;
        }
    }

    /// The whole list, newest first.
    #[must_use]
    pub fn shown(&self, board: &BoardSnapshot) -> Vec<EventRecord> {
        let live: Vec<_> = board.events.iter().filter(|e| self.scope.matches(e)).cloned().collect();
        if self.rows.is_empty() {
            live
        } else {
            merge_events(&live, &self.rows)
        }
    }

    #[must_use]
    pub fn find(&self, seq: i64) -> Option<EventRecord> {
        self.rows.iter().find(|e| e.seq == seq).cloned()
    }

    fn before(&self, board: &BoardSnapshot) -> Option<i64> {
        board.events.last().map(|e| e.seq).into_iter().chain(self.cursor).min()
    }

    /// Whether a list showing `shown` events loads older ones without a tap.
    #[must_use]
    pub fn wants_more(&self, board: &BoardSnapshot, shown: usize, near_end: bool) -> bool {
        !self.busy && self.before(board).is_some() && self.end.loads_by_itself(shown, near_end)
    }

    /// Starts one load, or returns `None` while another is out or nothing older is left.
    pub fn begin(&mut self, board: &BoardSnapshot, page: usize) -> Option<EventLoad> {
        let free = !self.busy && self.end.can_load();
        let before = self.before(board).filter(|_| free)?;
        self.busy = true;
        self.end = EventsEnd::More;
        Some(EventLoad::new(self.scope.clone(), Some(before), page))
    }

    /// Adds the rows a filtered load found. The rows of the whole log go to the board instead.
    pub fn add(&mut self, cursor: Option<i64>, rows: &[EventRecord]) {
        self.cursor = cursor;
        self.keep(rows);
    }

    /// Puts a page of the whole log on `board`, joined by the events that it trimmed while the page was out.
    pub fn join(&mut self, board: &mut BoardState, page: &[EventRecord]) {
        let rows = merge_events(&std::mem::take(&mut self.rows), page);
        let placed = board.apply_older_events_page(&rows, DEFAULT_MAX_PAGINATED_EVENTS);
        if placed.cap_reached {
            self.end = EventsEnd::Full;
        }
    }

    /// The next page of `load`, or `None` once the load is finished or the list is full.
    #[must_use]
    pub fn next_page(&self, load: &EventLoad) -> Option<EventsQuery> {
        load.request().filter(|_| self.end.can_load())
    }

    /// Ends the load after a page that failed. A full list stays full.
    pub fn fail(&mut self) {
        self.finish(EventsEnd::Failed);
    }

    /// Ends the load. A full list stays full, and the whole log lets go of trimmed events that no page joined.
    pub fn finish(&mut self, end: EventsEnd) {
        self.busy = false;
        let lost = self.scope.is_everything() && !std::mem::take(&mut self.rows).is_empty();
        if self.end != EventsEnd::Full {
            self.end = if lost && end == EventsEnd::History {
                EventsEnd::More
            } else {
                end
            };
        }
    }
}
