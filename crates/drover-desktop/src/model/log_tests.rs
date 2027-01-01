use drover_client::{BoardState, DEFAULT_EVENTS_LIMIT, EventRecord};
use drover_presentation::events::{EventScope, EventsEnd};
use drover_presentation::repos::RepoFilter;
use serde_json::json;

use super::controller::{OlderEventsResponse, UiState};
use super::fmt::board::EventFilter;
use super::test_kit::{board, desk, event, seqs, toast};

const NOTHING: std::ops::RangeInclusive<i64> = std::ops::RangeInclusive::new(1, 0);

fn log(range: std::ops::RangeInclusive<i64>) -> Vec<EventRecord> {
    let repo = |seq: i64| if seq % 2 == 0 { "atlas" } else { "beta" };
    range.rev().map(|seq| event(seq, repo(seq), "tick")).collect()
}

fn next(ui: &UiState, range: std::ops::RangeInclusive<i64>) -> BoardState {
    BoardState {
        max_events: ui.board.max_events,
        events_history_gen: ui.board.events_history_gen,
        snapshot: drover_client::BoardSnapshot {
            events: log(range),
            ..Default::default()
        },
        ..BoardState::default()
    }
}

fn reader(range: std::ops::RangeInclusive<i64>) -> UiState {
    let mut ui = desk(&json!({}));
    ui.board = next(&ui, range);
    ui
}

fn atlas(range: std::ops::RangeInclusive<i64>) -> UiState {
    let mut ui = reader(range);
    ui.select_repo("atlas");
    ui
}

fn answer(ui: &UiState, before_seq: i64) -> OlderEventsResponse {
    OlderEventsResponse {
        scope: ui.event_scope(),
        before_seq,
        history_gen: ui.board.events_history_gen,
        stale: false,
        exhausted: false,
        cap_reached: false,
        next_fallback_limit: None,
        cursor: None,
        reached: None,
        page: Vec::new(),
        failed: None,
    }
}

fn load(ui: &mut UiState, before: i64, change: impl FnOnce(&mut OlderEventsResponse)) {
    assert!(ui.begin_load_older_events(before));
    let mut resp = answer(ui, before);
    change(&mut resp);
    ui.apply_older_events_response(resp);
}

#[test]
fn a_new_filter_starts_its_own_history() {
    let mut ui = reader(11..=20);
    assert!(!ui.sync_events_scope());
    load(&mut ui, 11, |resp| resp.exhausted = true);
    assert_eq!(ui.events_end(), EventsEnd::History);
    assert!(!ui.older_events_pending());
    ui.event_filter = EventFilter::Merges;
    assert!(ui.older_events_pending(), "nobody asked for merges yet");
    assert!(ui.sync_events_scope() && !ui.sync_events_scope());
    assert_eq!(ui.events_end(), EventsEnd::More);
    assert!(ui.begin_load_older_events(11) && ui.is_loading_older_events());
    assert!(!ui.begin_load_older_events(11), "one load at a time");
    assert!(ui.older_events_pending() && !ui.wants_older_events(true));
    ui.search = "x".to_owned();
    assert!(ui.sync_events_scope() && !ui.is_loading_older_events());
}

#[test]
fn a_response_counts_only_for_the_load_that_asked_for_it() {
    type Spoil = fn(&mut OlderEventsResponse);
    let spoils: [Spoil; 4] = [
        |resp| resp.history_gen += 1,
        |resp| resp.scope = EventScope::new(RepoFilter::default().view(&board(&json!({})).snapshot), "merges", ""),
        |resp| resp.before_seq += 1,
        |resp| resp.stale = true,
    ];
    for (case, spoil) in spoils.into_iter().enumerate() {
        let mut ui = reader(11..=20);
        load(&mut ui, 11, |resp| {
            resp.exhausted = true;
            spoil(resp);
        });
        assert_eq!(ui.events_end(), EventsEnd::More, "{case}");
        assert_eq!(ui.is_loading_older_events(), case < 3, "{case}");
    }
}

#[test]
fn the_whole_log_ends_as_the_response_says() {
    for (exhausted, capped, end, label) in [
        (false, false, EventsEnd::More, "load older"),
        (true, false, EventsEnd::History, "all older events loaded"),
        (false, true, EventsEnd::Full, "event limit reached (10000)"),
        (true, true, EventsEnd::Full, "event limit reached (10000)"),
    ] {
        let mut ui = reader(11..=20);
        load(&mut ui, 11, |resp| {
            resp.exhausted = exhausted;
            resp.cap_reached = capped;
        });
        assert_eq!((ui.events_end(), ui.load_older_label().as_str()), (end, label));
        assert_eq!(ui.begin_load_older_events(11), end == EventsEnd::More);
    }
    let mut ui = reader(11..=20);
    assert!(ui.begin_load_older_events(11));
    assert_eq!(ui.load_older_label(), "loading older…");
    ui.apply_older_events_response(OlderEventsResponse {
        failed: Some("busy".to_owned()),
        ..answer(&ui, 11)
    });
    assert_eq!(
        (ui.events_end(), ui.load_older_label().as_str()),
        (EventsEnd::Failed, "retry loading older events")
    );
    assert_eq!(toast(&ui), Some("load older failed: busy"));
    ui.board.max_events = 20_000;
    ui.events_cap_reached = true;
    assert_eq!(ui.load_older_label(), "event limit reached (20000)");
    ui.select_repo("atlas");
    ui.events_cap_reached = true;
    assert_eq!(ui.load_older_label(), "event limit reached (10000)");
    ui.events_cap_reached = false;
    ui.events_reached = Some(70);
    assert_eq!(
        (ui.events_end(), ui.load_older_label().as_str()),
        (EventsEnd::PageLimit { reached: 70 }, "search further back")
    );
}

#[test]
fn a_filtered_page_adds_only_new_events_of_the_filter() {
    let mut ui = atlas(11..=20);
    assert_eq!(seqs(&ui.events_in_view()), [20, 18, 16, 14, 12]);
    assert_eq!(ui.oldest_events_seq(), Some(11));
    load(&mut ui, 11, |resp| {
        resp.page = log(7..=14);
        resp.cursor = Some(5);
        resp.reached = Some(50);
    });
    assert_eq!(seqs(&ui.repo_older_events), [10, 8]);
    assert_eq!(seqs(&ui.events_in_view()), [20, 18, 16, 14, 12, 10, 8]);
    assert_eq!((ui.oldest_events_seq(), ui.events_reached), (Some(5), Some(50)));
    assert_eq!(ui.board.snapshot.events.len(), 10);
    ui.repo_filter = RepoFilter::One("beta".to_owned());
    assert_eq!(
        seqs(&ui.events_in_view()),
        [19, 17, 15, 13, 11],
        "another repo's pages stay out"
    );
    ui.select_repo("beta");
    assert_eq!((ui.repo_older_events.len(), ui.oldest_events_seq()), (0, Some(11)));
}

#[test]
fn a_filtered_list_ends_when_it_is_full_exhausted_or_stops_growing() {
    let page = || log(1..=10);
    let end = |max: usize, change: fn(&mut OlderEventsResponse), page: Vec<EventRecord>| {
        let mut ui = atlas(11..=20);
        ui.prefs.max_paginated_events = max;
        load(&mut ui, 11, |resp| {
            resp.page = page;
            change(resp);
        });
        (ui.events_end(), ui.repo_older_events.len())
    };
    assert_eq!(end(0, |_| {}, page()), (EventsEnd::More, 5));
    assert_eq!(end(6, |_| {}, page()), (EventsEnd::More, 5));
    assert_eq!(end(5, |_| {}, page()), (EventsEnd::Full, 5));
    assert_eq!(end(4, |_| {}, page()), (EventsEnd::Full, 4));
    assert_eq!(end(0, |resp| resp.exhausted = true, page()), (EventsEnd::History, 5));
    assert_eq!(
        end(0, |resp| resp.next_fallback_limit = Some(300), page()),
        (EventsEnd::More, 5)
    );
    assert_eq!(
        end(0, |resp| resp.next_fallback_limit = Some(300), vec![]),
        (EventsEnd::History, 0)
    );
    assert_eq!(end(0, |_| {}, vec![]), (EventsEnd::More, 0));
}

#[test]
fn the_page_size_for_an_old_server_only_grows() {
    let limit = i64::try_from(DEFAULT_EVENTS_LIMIT).expect("limit");
    let shown = |count: i64| reader(1..=count).effective_events_fallback_limit();
    assert_eq!([shown(limit - 1), shown(limit), shown(limit + 1)], [0, 0, 151]);
    let filtered = |count: i64| atlas(1..=count).effective_events_fallback_limit();
    assert_eq!(
        [filtered(limit), filtered(2 * limit), filtered(2 * limit + 2)],
        [0, 0, 151]
    );

    let mut ui = reader(11..=20);
    for (answered, want) in [(300, 300), (450, 450), (300, 450)] {
        load(&mut ui, 11, |resp| resp.next_fallback_limit = Some(answered));
        assert_eq!(ui.effective_events_fallback_limit(), want);
    }
    ui.select_repo("atlas");
    assert_eq!(ui.effective_events_fallback_limit(), 0);
    load(&mut ui, 11, |resp| resp.next_fallback_limit = Some(500));
    assert_eq!(ui.effective_events_fallback_limit(), 500);
    ui.clear_repo_filter();
    assert_eq!(
        ui.effective_events_fallback_limit(),
        450,
        "the whole log remembers its own"
    );
}

#[test]
fn a_replaced_log_starts_over_and_a_growing_one_does_not() {
    for (label, range, generation, replaced) in [
        ("the same", 11..=20, 0, false),
        ("newer events", 11..=25, 0, false),
        ("the next events", 21..=25, 0, false),
        ("a gap", 22..=25, 0, true),
        ("older events only", 11..=19, 0, true),
        ("another history", 11..=20, 1, true),
        ("nothing", NOTHING, 0, true),
    ] {
        let mut ui = reader(11..=20);
        assert!(ui.begin_load_older_events(11));
        let mut fresh = next(&ui, range);
        fresh.events_history_gen = generation;
        ui.apply_board_update(fresh);
        assert_eq!(ui.is_loading_older_events(), !replaced, "{label}");
    }
    let mut empty = desk(&json!({}));
    assert!(empty.begin_load_older_events(11));
    empty.apply_board_update(next(&empty, NOTHING));
    assert!(empty.is_loading_older_events());
    empty.apply_board_update(next(&empty, 1..=2));
    assert!(!empty.is_loading_older_events());
}

#[test]
fn a_trimmed_log_can_load_again_unless_it_is_at_its_ceiling() {
    use EventsEnd::{Failed, Full, History, More};
    let trimmed = |max: usize, live: usize, before: EventsEnd, range| {
        let mut ui = reader(11..=20);
        ui.prefs.max_paginated_events = max;
        ui.events_exhausted = matches!(before, History | Full);
        ui.events_cap_reached = before == Full;
        ui.events_failed = before == Failed;
        let fresh = BoardState {
            max_events: live,
            ..next(&ui, range)
        };
        ui.apply_board_update(fresh);
        ui.events_end()
    };
    for (max, live, before, after) in [
        (10, 5, History, Full),
        (10, 5, Full, Full),
        (10, 5, Failed, Failed),
        (10, 5, More, More),
        (5, 10, History, Full),
        (11, 5, History, More),
        (5, 11, History, More),
        (11, 5, Failed, More),
        (0, 5, History, More),
        (5, 0, History, More),
        (0, 5, Failed, More),
        (5, 0, Failed, More),
    ] {
        assert_eq!(trimmed(max, live, before, 12..=21), after, "{max} {live} {before:?}");
    }
    assert_eq!(trimmed(100, 100, History, 11..=21), History, "nothing was trimmed");
}

#[test]
fn a_filtered_list_keeps_what_the_live_log_drops() {
    let kept = |ui: &mut UiState, range| {
        ui.apply_board_update(next(ui, range));
        (seqs(&ui.repo_older_events), ui.events_end())
    };
    let mut unread = atlas(11..=20);
    unread.events_exhausted = true;
    assert_eq!(
        kept(&mut unread, 12..=21),
        (vec![], EventsEnd::History),
        "no event of the filter was dropped"
    );
    assert_eq!(
        kept(&mut unread, 14..=22),
        (vec![], EventsEnd::More),
        "it can be loaded again"
    );

    let mut loading = atlas(11..=20);
    assert!(loading.begin_load_older_events(11));
    assert_eq!(kept(&mut loading, 14..=21), (vec![12], EventsEnd::More));

    let mut searched = atlas(11..=20);
    load(&mut searched, 11, |resp| resp.cursor = Some(3));
    assert_eq!(kept(&mut searched, 14..=21), (vec![12], EventsEnd::More));

    let mut read = atlas(11..=20);
    load(&mut read, 11, |resp| resp.page = log(9..=10));
    assert_eq!(kept(&mut read, 14..=21), (vec![12, 10], EventsEnd::More));
    read.prefs.max_paginated_events = 3;
    assert_eq!(kept(&mut read, 16..=22), (vec![14, 12, 10], EventsEnd::More));
    assert_eq!(kept(&mut read, 18..=23), (vec![16, 14, 12], EventsEnd::Full));
}

#[test]
fn a_short_list_loads_by_itself_only_when_there_is_something_older() {
    let mut ui = reader(11..=20);
    assert!(ui.wants_older_events(false) && ui.older_events_pending());
    assert!(!desk(&json!({})).wants_older_events(true));
    let full = reader(1..=60);
    assert!(!full.wants_older_events(false) && full.wants_older_events(true));
    assert!(!full.older_events_pending());
    load(&mut ui, 11, |resp| resp.exhausted = true);
    assert!(!ui.wants_older_events(true));
}

#[test]
fn the_dependency_graph_is_remembered_for_all_repos_and_for_one() {
    let mut ui = reader(1..=2);
    ui.focused_node = Some("atlas#7".to_owned());
    assert!(!ui.graph_visible());
    ui.toggle_graph();
    assert_eq!((ui.graph_visible(), &ui.focused_node), (true, &None));
    ui.select_repo("atlas");
    assert!(ui.graph_visible());
    ui.toggle_graph();
    assert!(!ui.graph_visible() && ui.all_graph);
    ui.toggle_graph();
    ui.clear_repo_filter();
    assert!(ui.graph_visible() && !ui.hide_repo_graph);
    ui.toggle_graph();
    assert!(!ui.graph_visible());
}
