use drover_protocol::{
    BoardSnapshot, BoardState, ConnectionState, DEFAULT_MAX_PAGINATED_EVENTS, EventRecord, ReducerAction,
};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::json;

use super::bug_tests::serve;
use super::events::{EventLoad, EventScope, EventsEnd, SCREENFUL};
use super::older::{OlderEvents, is_log_full};
use super::overview::is_up_to_date;
use super::repos::RepoFilter;
use super::{step_index, test_board};

const PAGE: usize = 100;
const KINDS: [&str; 4] = ["merged", "checks-fail", "tick", "ask"];

#[derive(Debug, Clone)]
enum Act {
    Grow(usize),
    Show(EventScope),
    Begin,
    Page,
    Fail,
}

fn scope(filter: &RepoFilter, group: &str, search: &str) -> EventScope {
    EventScope::new(filter.view(&BoardSnapshot::default()), group, search)
}

fn act() -> impl Strategy<Value = Act> {
    let filter = select(vec![RepoFilter::All, RepoFilter::One("a".to_owned())]);
    let scopes = (
        filter,
        select(vec!["all", "merges", "checks"]),
        select(vec!["", "", "tick"]),
    )
        .prop_map(|(filter, group, search)| Act::Show(scope(&filter, group, search)));
    prop_oneof![
        3 => (0..30_usize).prop_map(Act::Grow),
        1 => scopes,
        4 => Just(Act::Begin),
        6 => Just(Act::Page),
        1 => Just(Act::Fail),
    ]
}

fn row(seq: i64) -> EventRecord {
    let pick = usize::try_from(seq * 7 % 11).unwrap();
    let repo = if pick.is_multiple_of(3) { "a" } else { "b" };
    let mut event = test_board::event(seq, KINDS[pick % KINDS.len()], &json!({}));
    repo.clone_into(&mut event.repo);
    event
}

#[derive(Default)]
struct World {
    log: Vec<EventRecord>,
    window: usize,
    board: BoardState,
    list: OlderEvents,
    out: Option<(EventLoad, u64)>,
}

impl World {
    fn new(total: usize, window: usize, max_events: usize) -> Self {
        let board = BoardState {
            max_events,
            ..BoardState::default()
        };
        let mut world = Self {
            window,
            board,
            ..Self::default()
        };
        world.grow(total);
        world
    }

    fn grow(&mut self, count: usize) {
        for _ in 0..count {
            self.log.insert(0, row(i64::try_from(self.log.len()).unwrap() + 1));
        }
        let events: Vec<_> = self.log.iter().take(self.window).cloned().collect();
        let at_risk = self.list.at_risk(&self.board, events.len());
        let history = self.board.events_history_gen;
        self.board.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            events,
            ..BoardSnapshot::default()
        }));
        if history == self.board.events_history_gen {
            self.list.keep_dropped(at_risk, &self.board.snapshot);
        } else {
            self.list.restart();
        }
    }

    fn begin(&mut self) -> bool {
        let load = self.list.begin(&self.board.snapshot, PAGE);
        let begun = load.is_some();
        if let Some(load) = load {
            self.out = Some((load, self.list.turn()));
        }
        begun
    }

    fn page(&mut self) {
        let Some((mut load, turn)) = self.out.take().filter(|(_, turn)| *turn == self.list.turn()) else {
            return;
        };
        if let Some(query) = self.list.next_page(&load) {
            let rows = load.accept(serve(&self.log, &query));
            if self.list.scope().is_everything() {
                self.list.join(&mut self.board, &rows);
            } else {
                self.list.add(load.cursor(), &rows);
            }
            self.out = Some((load, turn));
        } else {
            self.list.finish(load.end().unwrap_or_default());
        }
    }

    fn run(&mut self, act: Act) {
        match act {
            Act::Grow(count) => self.grow(count),
            Act::Show(scope) => self.list.show(scope, &self.board),
            Act::Begin => drop(self.begin()),
            Act::Page => self.page(),
            Act::Fail => {
                if self.out.take().is_some_and(|(_, turn)| turn == self.list.turn()) {
                    self.list.fail();
                }
            }
        }
    }

    fn matching(&self) -> Vec<EventRecord> {
        let scope = self.list.scope();
        self.log.iter().filter(|ev| scope.matches(ev)).cloned().collect()
    }
}

fn seqs(events: &[EventRecord]) -> Vec<i64> {
    events.iter().map(|ev| ev.seq).collect()
}

proptest! {
    #[test]
    fn prop_the_web_list_never_has_a_hole_or_a_repeat(
        total in 0..500_usize, window in 1..20_usize, max_events in prop_oneof![Just(0_usize), 20..120_usize],
        trace in vec(act(), 1..30),
    ) {
        let mut world = World::new(total, window, max_events);
        for act in trace {
            let label = format!("{act:?}");
            world.run(act);
            let (shown, all) = (world.list.shown(&world.board.snapshot), world.matching());
            prop_assert_eq!(seqs(&shown), seqs(&all[..shown.len().min(all.len())]), "after {}", label);
            if world.list.end() == EventsEnd::History {
                prop_assert_eq!(shown.len(), all.len(), "the list says it ended after {}", label);
            }
            let out = world.out.as_ref().is_some_and(|(_, turn)| *turn == world.list.turn());
            prop_assert_eq!(world.list.is_busy(), out, "after {}", label);
            prop_assert!(!(out && world.begin()), "two loads ran at once");
            for event in &shown {
                let live = world.board.snapshot.events.iter().any(|ev| ev.seq == event.seq);
                prop_assert!(live || world.list.find(event.seq).as_ref() == Some(event));
            }
        }
    }

    #[test]
    fn prop_a_list_that_keeps_loading_reaches_the_first_event(
        total in 1..700_usize, window in 1..40_usize, group in select(vec!["all", "checks", "merges"]),
    ) {
        let mut world = World::new(total, window, 50);
        world.list.show(scope(&RepoFilter::All, group, ""), &world.board);
        for _ in 0..60 {
            let shown = world.list.shown(&world.board.snapshot).len();
            let busy = world.list.is_busy();
            let wants = world.list.wants_more(&world.board.snapshot, shown, true);
            prop_assert_eq!(wants, !busy && world.list.end() == EventsEnd::More);
            prop_assert_eq!(world.list.wants_more(&world.board.snapshot, shown, false), wants && shown < SCREENFUL);
            if wants {
                prop_assert!(world.begin());
            }
            world.page();
        }
        prop_assert_eq!(world.list.end(), EventsEnd::History);
        prop_assert!(!world.begin(), "a finished list asked again");
        prop_assert_eq!(seqs(&world.list.shown(&world.board.snapshot)), seqs(&world.matching()));
    }

    #[test]
    fn prop_a_page_for_another_list_is_dropped(total in 60..300_usize, window in 1..40_usize, restart in any::<bool>()) {
        let mut world = World::new(total, window, 50);
        prop_assert!(world.begin());
        let turn = world.list.turn();
        if restart {
            world.list.restart();
        } else {
            world.list.show(scope(&RepoFilter::All, "merges", ""), &world.board);
        }
        prop_assert!(world.list.turn() != turn && !world.list.is_busy());
        world.page();
        prop_assert_eq!(seqs(&world.list.shown(&world.board.snapshot)), {
            let live = world.board.snapshot.events.iter().filter(|ev| world.list.scope().matches(ev));
            live.map(|ev| ev.seq).collect::<Vec<_>>()
        });
    }

    #[test]
    fn prop_pictures_go_round_and_one_step_back_undoes_one_forward(len in 0..9_usize, at in 0..20_usize, back in any::<bool>()) {
        let (delta, undo) = if back { (-1, 1) } else { (1, -1) };
        let next = step_index(at, len, delta);
        if len == 0 {
            prop_assert_eq!(next, 0);
        } else {
            let here = at % len;
            let want = if back { (here + len - 1) % len } else { (here + 1) % len };
            prop_assert_eq!(next, want);
            prop_assert_eq!(step_index(next, len, undo), here);
        }
    }

    #[test]
    fn prop_only_a_live_board_without_a_failed_read_is_up_to_date(
        connection in select(vec![
            ConnectionState::Live, ConnectionState::Connecting, ConnectionState::Reconnecting, ConnectionState::Offline,
            ConnectionState::Disconnected,
        ]),
        stale in any::<bool>(), failed in any::<bool>(),
    ) {
        let last_error = failed.then(|| "busy".to_owned());
        let board = BoardState { connection, stale, last_error, ..BoardState::default() };
        prop_assert_eq!(is_up_to_date(&board), connection == ConnectionState::Live && !stale && !failed);
    }
}

#[test]
fn prop_a_full_list_stays_full_and_keeps_the_newest() {
    let limit = i64::try_from(DEFAULT_MAX_PAGINATED_EVENTS).unwrap();
    let rows = |from: i64, to: i64| (from..=to).rev().map(row).collect::<Vec<_>>();
    let board = BoardSnapshot {
        events: rows(limit + 9, limit + 9),
        ..BoardSnapshot::default()
    };
    let mut list = OlderEvents::default();
    list.show(scope(&RepoFilter::All, "", "drover"), &BoardState::default());
    assert!(list.begin(&board, PAGE).is_some());
    list.add(Some(9), &rows(9, limit + 7));
    assert_eq!(list.end(), EventsEnd::More);
    list.add(Some(8), &rows(8, 8));
    assert_eq!(list.end(), EventsEnd::Full);
    list.add(Some(1), &rows(1, 7));
    assert!(list.find(7).is_none() && list.find(8).is_some());
    list.finish(EventsEnd::History);
    assert_eq!((list.end(), list.is_busy()), (EventsEnd::Full, false));
    assert!(list.begin(&board, PAGE).is_none());
}

#[test]
fn bug_189_web_events_are_not_complete_when_the_board_trimmed_during_the_load() {
    let mut world = World::new(4, 17, 20);
    for act in [Act::Begin, Act::Grow(17), Act::Page, Act::Page] {
        world.run(act);
    }
    assert_eq!(
        seqs(&world.list.shown(&world.board.snapshot)),
        (1..=21).rev().collect::<Vec<_>>()
    );
    assert_eq!(world.list.end(), EventsEnd::History);
}

#[test]
fn bug_189_web_events_reach_the_first_event_while_every_load_sees_a_live_trim() {
    let mut world = World::new(4_000, 250, 2_000);
    let oldest = |world: &World| world.list.shown(&world.board.snapshot).last().unwrap().seq;
    while world.list.end() != EventsEnd::History {
        let before = oldest(&world);
        assert!(world.begin());
        while world.list.is_busy() {
            let waits = world.out.as_ref().is_some_and(|(load, _)| load.end().is_none());
            world.grow(usize::from(waits));
            world.page();
            let shown = seqs(&world.list.shown(&world.board.snapshot));
            assert_eq!(shown, seqs(&world.log[..shown.len()]));
        }
        assert!(
            before == 1 || oldest(&world) < before,
            "a load that succeeded added nothing"
        );
    }
    assert_eq!(oldest(&world), 1);
}

#[test]
fn bug_189_web_events_have_no_hole_after_a_load_that_failed() {
    let mut world = World::new(16, 19, 20);
    let merges = scope(&RepoFilter::All, "merges", "");
    for act in [Act::Show(merges), Act::Begin, Act::Grow(13), Act::Fail, Act::Grow(1)] {
        world.run(act);
    }
    let (shown, all) = (world.list.shown(&world.board.snapshot), world.matching());
    assert!(shown.len() > 3);
    assert_eq!(seqs(&shown), seqs(&all[..shown.len()]));
}

#[test]
fn bug_189_a_full_event_list_stays_full_after_a_page_that_failed() {
    let limit = i64::try_from(DEFAULT_MAX_PAGINATED_EVENTS).unwrap();
    let board = held(limit + 9, 1, 0).snapshot;
    let mut list = OlderEvents::default();
    list.show(scope(&RepoFilter::All, "", "drover"), &BoardState::default());
    let load = list.begin(&board, PAGE).unwrap();
    list.add(Some(10), &held(limit + 8, limit - 1, 0).snapshot.events);
    assert_eq!(list.end(), EventsEnd::More);
    assert!(list.next_page(&load).is_some());
    list.add(Some(9), &[row(9)]);
    assert!(list.next_page(&load).is_none(), "a full list asked for a page");
    list.fail();
    assert_eq!((list.end(), list.is_busy()), (EventsEnd::Full, false));
    assert!(!list.wants_more(&board, 0, true) && list.begin(&board, PAGE).is_none());
}

#[test]
fn bug_189_a_full_log_stays_full_after_another_filter_was_shown() {
    let limit = i64::try_from(DEFAULT_MAX_PAGINATED_EVENTS).unwrap();
    let everything = || scope(&RepoFilter::All, "all", "");
    let shown_again = |board: &BoardState| {
        let mut list = OlderEvents::default();
        list.show(scope(&RepoFilter::All, "merges", ""), board);
        assert_eq!(list.end(), EventsEnd::More, "a filtered list has its own room");
        assert!(list.begin(&board.snapshot, PAGE).is_some());
        list.fail();
        list.show(everything(), board);
        list
    };
    let mut board = held(limit + 9, limit - 1, 2_000);
    let mut list = OlderEvents::default();
    assert!(list.begin(&board.snapshot, PAGE).is_some());
    list.join(&mut board, &[row(10), row(9)]);
    list.finish(EventsEnd::More);
    assert_eq!(list.end(), EventsEnd::Full);

    let mut list = shown_again(&board);
    assert_eq!((list.end(), list.is_busy()), (EventsEnd::Full, false));
    assert!(!list.wants_more(&board.snapshot, 0, true) && list.begin(&board.snapshot, PAGE).is_none());
    list.fail();
    assert_eq!(list.end(), EventsEnd::Full, "a full log offered a retry");

    assert_eq!(shown_again(&held(limit, limit - 1, 2_000)).end(), EventsEnd::More);
    assert_eq!(shown_again(&held(limit, limit, 0)).end(), EventsEnd::More);
}

#[test]
fn a_log_is_full_at_the_larger_limit_and_never_without_one() {
    let full = |count, max_events, max| is_log_full(&held(9, count, max_events), max);
    assert_eq!([full(4, 3, 5), full(5, 3, 5), full(6, 3, 5)], [false, true, true]);
    assert_eq!([full(5, 6, 5), full(6, 6, 5)], [false, true]);
    assert_eq!([full(9, 0, 5), full(9, 3, 0)], [false, false]);
}

#[test]
fn a_list_with_room_can_retry_after_a_page_that_failed() {
    let board = held(9, 1, 0).snapshot;
    let mut list = OlderEvents::default();
    assert!(list.begin(&board, PAGE).is_some());
    list.fail();
    assert_eq!((list.end(), list.is_busy()), (EventsEnd::Failed, false));
    assert!(list.begin(&board, PAGE).is_some());
}

fn held(newest: i64, count: i64, max_events: usize) -> BoardState {
    BoardState {
        max_events,
        snapshot: BoardSnapshot {
            events: (0..count).map(|back| row(newest - back)).collect(),
            ..BoardSnapshot::default()
        },
        ..BoardState::default()
    }
}

#[test]
fn only_a_board_over_its_limit_puts_listed_events_at_risk() {
    let list = OlderEvents::default();
    for (limit, incoming, count) in [(0, 9, 0), (10, 5, 0), (10, 6, 5), (5, 0, 0)] {
        assert_eq!(
            list.at_risk(&held(9, 5, limit), incoming).len(),
            count,
            "{limit} {incoming}"
        );
    }
    let mut merges = OlderEvents::default();
    merges.show(scope(&RepoFilter::All, "merges", ""), &BoardState::default());
    assert_eq!(merges.scope(), &scope(&RepoFilter::All, "merges", ""));
    let at_risk = merges.at_risk(&held(30, 20, 20), 1);
    assert!(!at_risk.is_empty() && at_risk.iter().all(|ev| merges.scope().matches(ev)));
}

#[test]
fn a_filtered_list_keeps_exactly_the_events_that_the_board_dropped() {
    let mut list = OlderEvents::default();
    list.show(scope(&RepoFilter::All, "", "drover"), &BoardState::default());
    assert!(list.begin(&held(9, 5, 5).snapshot, PAGE).is_some());
    list.keep_dropped((5..=9).rev().map(row).collect(), &held(12, 5, 5).snapshot);
    let kept: Vec<_> = (1..=12).filter(|seq| list.find(*seq).is_some()).collect();
    assert_eq!(kept, [5, 6, 7]);
}

#[test]
fn a_filtered_list_that_loaded_nothing_keeps_no_trimmed_events() {
    let mut list = OlderEvents::default();
    list.show(scope(&RepoFilter::All, "", "drover"), &BoardState::default());
    list.keep_dropped((5..=9).rev().map(row).collect(), &held(12, 5, 5).snapshot);
    assert!((1..=12).all(|seq| list.find(seq).is_none()));
    assert!(list.begin(&held(12, 5, 5).snapshot, PAGE).is_some());
    list.add(Some(4), &[]);
    list.finish(EventsEnd::More);
    list.keep_dropped((5..=9).rev().map(row).collect(), &held(12, 5, 5).snapshot);
    assert!(list.find(7).is_some(), "a list that read further back has a hole");
}

#[test]
fn the_whole_log_keeps_trimmed_events_for_a_load_and_starts_over_only_after_its_end() {
    let (before, after) = (held(9, 5, 5), held(12, 5, 5));
    let trimmed = |ready: fn(&mut OlderEvents, &BoardSnapshot), board: &BoardState| {
        let mut list = OlderEvents::default();
        ready(&mut list, &before.snapshot);
        let turn = list.turn();
        list.keep_dropped(before.snapshot.events.clone(), &board.snapshot);
        let kept: Vec<_> = (1..=12).filter(|seq| list.find(*seq).is_some()).collect();
        (list.turn() != turn, kept)
    };
    let loads: fn(&mut OlderEvents, &BoardSnapshot) = |list, board| drop(list.begin(board, PAGE));
    let fills: fn(&mut OlderEvents, &BoardSnapshot) = |list, board| {
        drop(list.begin(board, PAGE));
        list.join(&mut held(20_000, 10_000, 10_000), &[row(1)]);
        assert_eq!(list.end(), EventsEnd::Full);
    };
    let ends: fn(&mut OlderEvents, &BoardSnapshot) = |list, _| list.finish(EventsEnd::History);
    let nothing = (false, vec![]);
    assert_eq!(trimmed(|_, _| (), &after), nothing);
    assert_eq!(
        [trimmed(loads, &after), trimmed(loads, &before)],
        [(false, vec![5, 6, 7]), nothing.clone()]
    );
    assert_eq!(
        [trimmed(ends, &after), trimmed(ends, &before)],
        [(true, vec![]), nothing.clone()]
    );
    assert_eq!(trimmed(fills, &after), nothing);
}

#[test]
fn a_load_that_no_page_joined_lets_go_of_the_trimmed_events() {
    let finished = |incoming: i64, end: EventsEnd| {
        let mut list = OlderEvents::default();
        assert!(list.begin(&held(9, 5, 5).snapshot, PAGE).is_some());
        list.keep_dropped((5..=9).rev().map(row).collect(), &held(9 + incoming, 5, 5).snapshot);
        list.finish(end);
        assert!(list.find(5).is_none() && !list.is_busy());
        list.end()
    };
    assert_eq!(finished(3, EventsEnd::History), EventsEnd::More);
    assert_eq!(finished(3, EventsEnd::Failed), EventsEnd::Failed);
    assert_eq!(finished(0, EventsEnd::History), EventsEnd::History);
}

#[test]
fn bug_189_live_trims_during_a_load_never_take_the_whole_log_past_its_limit() {
    let limit = i64::try_from(DEFAULT_MAX_PAGINATED_EVENTS).unwrap();
    let total = limit + 50;
    let mut board = held(total, limit - 5, DEFAULT_MAX_PAGINATED_EVENTS - 5);
    let mut list = OlderEvents::default();
    let mut load = list.begin(&board.snapshot, PAGE).unwrap();
    let page = load.accept((1..56).rev().map(row).collect());
    for newest in total + 1..=total + 8 {
        let at_risk = list.at_risk(&board, 1);
        board.reduce(ReducerAction::SnapshotReceived(held(newest, 1, 0).snapshot));
        list.keep_dropped(at_risk, &board.snapshot);
        assert!(list.shown(&board.snapshot).len() <= DEFAULT_MAX_PAGINATED_EVENTS);
    }
    list.join(&mut board, &page);
    list.finish(EventsEnd::More);
    assert_eq!((list.end(), list.is_busy()), (EventsEnd::Full, false));
    assert_eq!(
        seqs(&list.shown(&board.snapshot)),
        (total + 9 - limit..=total + 8).rev().collect::<Vec<_>>()
    );
    assert!(list.begin(&board.snapshot, PAGE).is_none());
}

#[test]
fn a_step_of_zero_shows_the_next_picture() {
    assert_eq!([step_index(0, 3, 0), step_index(2, 3, 0)], [1, 0]);
}
