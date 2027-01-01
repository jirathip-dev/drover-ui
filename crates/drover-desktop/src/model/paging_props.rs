use drover_client::{BoardSnapshot, BoardState, DEFAULT_EVENTS_LIMIT, EventRecord, EventsQuery, ReducerAction};
use drover_presentation::events::{EventLoad, EventScope, EventsEnd};
use drover_presentation::repos::RepoFilter;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

use super::backend::{FALLBACK_EVENTS_LIMIT_MAX, next_fallback_events_limit, page_honours_before_seq};
use super::config::{LaunchOverrides, Prefs};
use super::controller::UiState;
use super::fmt::board::EventFilter;
use super::older_events::{FetchedOlderEvents, OlderAsk};
use super::test_kit::{event, seqs};

const KINDS: [&str; 4] = ["merged", "checks-fail", "tick", "ask"];

#[derive(Debug, Clone)]
enum Act {
    Grow(usize),
    Repo(RepoFilter),
    Group(EventFilter),
    Search(&'static str),
    Ask,
    Arrive { failed: bool },
    Lost,
}

fn act() -> impl Strategy<Value = Act> {
    let repo = prop_oneof![
        Just(RepoFilter::All),
        Just(RepoFilter::Active),
        select(vec!["a", "b"]).prop_map(|name| RepoFilter::One(name.to_owned())),
    ];
    prop_oneof![
        4 => (0..30_usize).prop_map(Act::Grow),
        1 => repo.prop_map(Act::Repo),
        1 => select(vec![EventFilter::All, EventFilter::Merges, EventFilter::Checks]).prop_map(Act::Group),
        1 => select(vec!["", "", "tick"]).prop_map(Act::Search),
        6 => Just(Act::Ask),
        6 => prop::bool::weighted(0.1).prop_map(|failed| Act::Arrive { failed }),
        1 => Just(Act::Lost),
    ]
}

struct World {
    log: Vec<EventRecord>,
    window: usize,
    store: BoardState,
    ui: UiState,
    asked: Option<OlderAsk>,
}

impl World {
    fn new(total: usize, window: usize, max_events: usize, max: usize) -> Self {
        let prefs = Prefs {
            max_paginated_events: max,
            ..Prefs::default()
        };
        let store = BoardState {
            max_events,
            ..BoardState::default()
        };
        let mut world = Self {
            log: Vec::new(),
            window,
            store,
            ui: UiState::new(prefs, LaunchOverrides::default(), None),
            asked: None,
        };
        world.grow(total);
        world
    }

    fn grow(&mut self, count: usize) {
        for _ in 0..count {
            let seq = i64::try_from(self.log.len()).unwrap() + 1;
            let pick = usize::try_from(seq * 7 % 11).unwrap();
            let repo = if pick.is_multiple_of(3) { "a" } else { "b" };
            self.log.insert(0, event(seq, repo, KINDS[pick % KINDS.len()]));
        }
        let events = self.log.iter().take(self.window).cloned().collect();
        let snapshot = BoardSnapshot {
            events,
            ..BoardSnapshot::default()
        };
        self.store.reduce(ReducerAction::SnapshotReceived(snapshot));
        self.ui.apply_board_update(self.store.clone());
    }

    fn serve(&self, query: &EventsQuery) -> Vec<EventRecord> {
        let older = self
            .log
            .iter()
            .filter(|ev| query.before_seq.is_none_or(|before| ev.seq < before));
        let wanted = older
            .filter(|ev| query.repo.as_ref().is_none_or(|repo| *repo == ev.repo))
            .filter(|ev| query.kinds.is_empty() || query.kinds.contains(&ev.kind));
        wanted.take(query.limit.unwrap()).cloned().collect()
    }

    fn ask(&mut self) -> bool {
        self.ui.sync_events_scope();
        let before = self.ui.oldest_events_seq();
        let Some(before_seq) = before.filter(|seq| self.ui.begin_load_older_events(*seq)) else {
            return false;
        };
        self.asked = Some(OlderAsk {
            scope: self.ui.event_scope(),
            before_seq,
            history_gen: self.ui.board.events_history_gen,
            max: self.ui.prefs.max_paginated_events,
            held: OlderAsk::rows_to_hold(&self.ui.event_scope(), &self.store),
        });
        true
    }

    fn arrive(&mut self, failed: bool) -> bool {
        let Some(ask) = self.asked.take() else {
            return false;
        };
        let mut load = EventLoad::new(ask.scope.clone(), Some(ask.before_seq), DEFAULT_EVENTS_LIMIT);
        let mut page = Vec::new();
        while let Some(query) = load.request().filter(|_| !failed) {
            page.extend(load.accept(self.serve(&query)));
        }
        let fetched = FetchedOlderEvents {
            page,
            end: load.end().unwrap_or(EventsEnd::Failed),
            cursor: load.cursor(),
            fallback_limit: None,
            failed: failed.then(|| "busy".to_owned()),
        };
        let placed = if fetched.joins_board(&ask.scope) {
            let (changed, placed) = fetched.merge(&mut self.store, &ask);
            if changed {
                self.ui.apply_board_update(self.store.clone());
            }
            placed
        } else {
            fetched.keep_aside(&self.store, &ask)
        };
        self.ui.apply_older_events_response(fetched.answer(ask, placed));
        true
    }

    fn matching(&self, scope: &EventScope) -> Vec<i64> {
        seqs(
            &self
                .log
                .iter()
                .filter(|ev| scope.matches(ev))
                .cloned()
                .collect::<Vec<_>>(),
        )
    }

    fn run(&mut self, act: Act) {
        match act {
            Act::Grow(count) => self.grow(count),
            Act::Repo(filter) => self.ui.set_repo_filter(filter),
            Act::Group(filter) => {
                self.ui.event_filter = filter;
                self.ui.sync_events_scope();
            }
            Act::Search(text) => {
                text.clone_into(&mut self.ui.search);
                self.ui.sync_events_scope();
            }
            Act::Ask => drop(self.ask()),
            Act::Arrive { failed } => drop(self.arrive(failed)),
            Act::Lost => self.asked = None,
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn prop_the_event_list_never_has_a_hole_or_a_repeat(
        total in 0..500_usize, window in 1..40_usize, max_events in 20..120_usize,
        max in prop_oneof![Just(0_usize), 1..300_usize], trace in vec(act(), 1..24),
    ) {
        let mut world = World::new(total, window, max_events, max);
        for act in trace {
            let label = format!("{act:?}");
            world.run(act);
            let scope = world.ui.event_scope();
            let (shown, all) = (seqs(&world.ui.events_in_view()), world.matching(&scope));
            prop_assert_eq!(&shown[..], &all[..shown.len().min(all.len())], "after {}", label);
            let end = world.ui.events_end();
            if end == EventsEnd::History {
                prop_assert_eq!(shown.len(), all.len(), "the list says it ended after {}", label);
                prop_assert!(!world.ask(), "a finished list asked again");
            }
            if !scope.is_everything() && max > 0 {
                prop_assert!(world.ui.repo_older_events.len() <= max);
            }
        }
    }

    #[test]
    fn prop_a_list_that_keeps_loading_reaches_the_first_event(
        total in 1..700_usize, window in 1..40_usize, filter in select(vec![EventFilter::All, EventFilter::Checks]),
        fails in vec(any::<bool>(), 0..4),
    ) {
        let mut world = World::new(total, window, 50, 0);
        world.ui.event_filter = filter;
        world.ui.sync_events_scope();
        for failed in fails.into_iter().chain(std::iter::repeat_n(false, 12)) {
            if world.ask() {
                prop_assert!(!world.ask(), "a second load started while one was out");
                world.arrive(failed);
                prop_assert_eq!(failed, world.ui.events_end() == EventsEnd::Failed);
            }
        }
        prop_assert_eq!(world.ui.events_end(), EventsEnd::History);
        prop_assert_eq!(seqs(&world.ui.events_in_view()), world.matching(&world.ui.event_scope()));
    }

    #[test]
    fn prop_an_answer_to_an_older_question_changes_nothing(
        total in 60..300_usize, window in 1..40_usize, wrong in 0..3_u8,
    ) {
        let mut world = World::new(total, window, 50, 0);
        prop_assert!(world.ask());
        let asked = world.asked.clone().unwrap();
        let ask = match wrong {
            0 => OlderAsk { history_gen: asked.history_gen + 1, ..asked },
            1 => OlderAsk { before_seq: asked.before_seq - 1, ..asked },
            _ => OlderAsk { scope: EventScope::new(RepoFilter::All.view(&BoardSnapshot::default()), "merges", ""), ..asked },
        };
        let page = world.serve(&EventsQuery { before_seq: Some(ask.before_seq), limit: Some(9), ..EventsQuery::default() });
        let fetched = FetchedOlderEvents {
            page, end: EventsEnd::History, cursor: Some(1), fallback_limit: None, failed: None,
        };
        let shown = seqs(&world.ui.events_in_view());
        let placed = fetched.keep_aside(&world.store, &ask);
        world.ui.apply_older_events_response(fetched.answer(ask, placed));
        prop_assert!(world.ui.is_loading_older_events());
        prop_assert_eq!(world.ui.events_end(), EventsEnd::More);
        prop_assert_eq!(seqs(&world.ui.events_in_view()), shown);
    }

    #[test]
    fn prop_an_old_server_is_asked_for_more_until_the_limit(start in 0..2_000_usize) {
        let (mut limit, mut steps) = (start, 0);
        while limit < FALLBACK_EVENTS_LIMIT_MAX {
            let next = next_fallback_events_limit(limit);
            prop_assert!(next > limit && next <= FALLBACK_EVENTS_LIMIT_MAX && next > DEFAULT_EVENTS_LIMIT);
            (limit, steps) = (next, steps + 1);
        }
        prop_assert!(steps <= FALLBACK_EVENTS_LIMIT_MAX / DEFAULT_EVENTS_LIMIT + 1);
        prop_assert_eq!(next_fallback_events_limit(limit), FALLBACK_EVENTS_LIMIT_MAX);
    }

    #[test]
    fn prop_a_page_honours_the_cursor_only_when_all_of_it_is_older(rows in vec(1..40_i64, 0..8), before in 1..40_i64) {
        let page: Vec<_> = rows.iter().map(|seq| event(*seq, "a", "tick")).collect();
        prop_assert_eq!(page_honours_before_seq(&page, before), rows.iter().max().is_none_or(|max| *max < before));
    }
}

#[test]
fn bug_189_desktop_events_reach_the_first_event_while_every_load_sees_a_live_trim() {
    let mut world = World::new(4_000, 250, 2_000, 10_000);
    while world.ui.events_end() != EventsEnd::History {
        let before = world.ui.oldest_events_seq().unwrap();
        assert!(world.ask());
        world.grow(1);
        world.arrive(false);
        let shown = seqs(&world.ui.events_in_view());
        assert_eq!(shown, world.matching(&world.ui.event_scope())[..shown.len()]);
        assert!(
            before == 1 || world.ui.oldest_events_seq().unwrap() < before,
            "a load that succeeded added nothing"
        );
    }
    assert_eq!(world.ui.oldest_events_seq(), Some(1));
}

#[test]
fn bug_189_a_full_desktop_log_stays_full_after_another_filter_was_shown() {
    let mut world = World::new(400, 40, 50, 120);
    while world.ui.events_end() != EventsEnd::Full {
        assert!(world.ask());
        world.arrive(false);
    }
    world.run(Act::Group(EventFilter::Merges));
    assert_eq!(
        world.ui.events_end(),
        EventsEnd::More,
        "a filtered list has its own room"
    );
    assert!(world.ask());
    world.arrive(true);
    assert_eq!(world.ui.events_end(), EventsEnd::Failed);
    world.run(Act::Group(EventFilter::All));
    assert_eq!(world.ui.events_end(), EventsEnd::Full);
    assert!(!world.ui.wants_older_events(true) && !world.ask());
    assert_eq!(world.ui.events_in_view().len(), 120);

    world.ui.prefs.max_paginated_events = 0;
    world.run(Act::Group(EventFilter::Merges));
    world.run(Act::Group(EventFilter::All));
    assert_eq!(world.ui.events_end(), EventsEnd::More);
}

#[test]
fn bug_189_only_a_load_of_the_whole_log_copies_the_history() {
    let mut board = BoardState::default();
    board.snapshot.events = (1..=9).rev().map(|seq| event(seq, "a", "tick")).collect();
    let view = || RepoFilter::All.view(&board.snapshot);
    let held = |scope: &EventScope| OlderAsk::rows_to_hold(scope, &board).len();
    assert_eq!(held(&EventScope::new(view(), "all", "")), 9);
    assert_eq!(held(&EventScope::new(view(), "all", "tick")), 0);
    assert_eq!(held(&EventScope::new(view(), "merges", "")), 0);
}

#[test]
fn a_load_gets_back_only_what_the_board_trimmed_since_it_was_asked() {
    let trimmed = |held: std::ops::RangeInclusive<i64>, board: std::ops::RangeInclusive<i64>| {
        let rows = |seqs: std::ops::RangeInclusive<i64>| seqs.rev().map(|seq| event(seq, "a", "tick")).collect();
        let ask = OlderAsk {
            scope: EventScope::default(),
            before_seq: 5,
            history_gen: 0,
            max: 0,
            held: rows(held),
        };
        let mut state = BoardState::default();
        state.snapshot.events = rows(board);
        seqs(&ask.trimmed_since(&state))
    };
    assert_eq!(trimmed(5..=9, 5..=9), Vec::<i64>::new());
    assert_eq!(trimmed(5..=9, 7..=11), [6, 5]);
    assert_eq!(trimmed(5..=9, 10..=14), [9, 8, 7, 6, 5]);
    assert_eq!(trimmed(5..=9, 11..=15), Vec::<i64>::new());
}
