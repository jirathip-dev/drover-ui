use std::sync::atomic::Ordering;

use drover_client::{EventRecord, EventsQuery};
use drover_presentation::events::{EventScope, EventsEnd};
use drover_presentation::repos::RepoView;
use serde_json::{Value, json};

use super::super::{
    FetchedOlderEvents, OlderAsk, OlderEventsResponse, apply_fetched_older_events, fetch_issue_events,
    fetch_older_events, fetch_older_events_page, is_issue_history_event,
};
use super::backend_bench::{Bench, Server, event};

fn rows(seqs: impl IntoIterator<Item = i64>) -> Value {
    let row = |seq| json!({"seq": seq, "ts": seq * 10, "repo": "atlas", "kind": "tick"});
    seqs.into_iter().map(row).collect()
}

fn seqs(events: &[EventRecord]) -> Vec<i64> {
    events.iter().map(|ev| ev.seq).collect()
}

fn kind_scope() -> EventScope {
    EventScope::new(RepoView::default(), "merges", "")
}

#[test]
fn a_page_says_whether_the_log_ends_and_which_limit_an_old_server_needs_next() {
    let bench = Bench::open(Server::default());
    bench.server.json("GET /events?limit=300", &rows(1..=300));
    bench.server.json("GET /events?limit=500", &rows(1..=500));
    let full = "GET /events?limit=3&before_seq=10";
    let session = bench.backend.session_ctx().session;
    let load = |ignores: bool, before_seq: Option<i64>, reply: Value, fallback: usize| {
        bench.server.json(full, &reply);
        session.ignores_before_seq.store(ignores, Ordering::SeqCst);
        let query = EventsQuery {
            limit: Some(3),
            before_seq,
            ..EventsQuery::default()
        };
        let page = bench
            .within(fetch_older_events_page(&session, query, fallback))
            .unwrap();
        let ignores = session.ignores_before_seq.load(Ordering::SeqCst);
        (page.page.len(), page.exhausted, page.fallback_limit, ignores)
    };
    let ten = Some(10);
    assert_eq!(load(false, ten, rows([9, 8, 7]), 0), (3, false, None, false));
    assert_eq!(load(false, ten, rows([9]), 0), (1, false, None, false));
    assert_eq!(load(false, ten, rows([12, 9]), 0), (2, true, Some(150), true));
    assert_eq!(load(false, ten, rows([12, 11, 10]), 0), (300, false, Some(300), true));
    assert_eq!(load(true, ten, rows([9]), 0), (300, false, Some(300), true));
    assert_eq!(load(false, None, rows([9]), 0), (300, false, Some(300), false));
    assert_eq!(load(true, ten, rows([9]), 350), (500, true, Some(500), true));
    assert_eq!(load(true, ten, rows([9]), 499), (500, true, Some(500), true));
    assert_eq!(load(true, ten, rows([9]), 500), (0, true, Some(500), true));
    bench.server.json("GET /events?limit=300", &rows(1..=299));
    assert_eq!(load(true, ten, rows([9]), 0), (299, true, Some(300), true));
}

#[test]
fn a_load_that_nobody_wants_asks_for_nothing_and_a_wanted_one_reads_on() {
    let bench = Bench::open(Server::default());
    let session = bench.backend.session_ctx().session;
    let scope = EventScope::new(RepoView::default(), "all", "tick");
    let load = |wanted: bool| {
        let wanted = move || wanted;
        bench.within(fetch_older_events(&session, &scope, 900, 0, &wanted))
    };
    assert!(load(false).is_none());
    bench
        .server
        .json("GET /events?limit=100&before_seq=900", &rows((890..900).rev()));
    bench.server.json("GET /events?limit=200&before_seq=890", &rows([]));
    let read = load(true).unwrap();
    assert_eq!(seqs(&read.page), (890..900).rev().collect::<Vec<_>>());
    assert_eq!((read.end, read.cursor), (EventsEnd::History, Some(890)));
    assert_eq!((read.fallback_limit, read.failed), (None, None));

    bench.server.reply("GET /events?limit=200&before_seq=890", 500, "busy");
    let partial = load(true).unwrap();
    assert_eq!((partial.page.len(), partial.end), (10, EventsEnd::Failed));
    assert_eq!((partial.cursor, partial.failed.as_deref()), (Some(890), Some("busy")));
}

struct Applied {
    scope: EventScope,
    before: i64,
    generation: u64,
    max: usize,
    page: Vec<i64>,
    end: EventsEnd,
    fallback: Option<usize>,
    failed: bool,
}

impl Default for Applied {
    fn default() -> Self {
        Self {
            scope: EventScope::default(),
            before: 11,
            generation: 4,
            max: 0,
            page: vec![10, 9],
            end: EventsEnd::More,
            fallback: None,
            failed: false,
        }
    }
}

fn apply(bench: &Bench, case: Applied) -> (OlderEventsResponse, usize) {
    let ctx = bench.backend.session_ctx();
    {
        let mut state = ctx.session.store.lock();
        state.events_history_gen = 4;
        state.max_events = 10;
        state.snapshot.events = (11..=20).rev().map(event).collect();
    }
    let fetched = FetchedOlderEvents {
        page: case.page.into_iter().map(event).collect(),
        end: case.end,
        cursor: Some(8),
        fallback_limit: case.fallback,
        failed: case.failed.then(|| "busy".to_owned()),
    };
    let ask = OlderAsk {
        scope: case.scope,
        before_seq: case.before,
        history_gen: case.generation,
        max: case.max,
        held: Vec::new(),
    };
    let work = apply_fetched_older_events(&ctx, ask, fetched);
    let resp = bench.within(work);
    let held = ctx.session.store.lock().snapshot.events.len();
    (resp, held)
}

type Outcome = (bool, bool, bool, usize);

fn check(cases: Vec<(&str, Applied, Outcome)>) {
    let bench = Bench::open(Server::default());
    for (label, case, want) in cases {
        let (resp, held) = apply(&bench, case);
        assert_eq!((resp.stale, resp.exhausted, resp.cap_reached, held), want, "{label}");
    }
}

#[test]
fn a_fetched_page_joins_the_board_only_where_the_board_still_ends() {
    let page = |page: Vec<i64>| Applied {
        page,
        ..Applied::default()
    };
    let change = |change: fn(&mut Applied)| {
        let mut case = Applied::default();
        change(&mut case);
        case
    };
    let old_server = |page: Vec<i64>| Applied {
        page,
        fallback: Some(300),
        before: 5,
        ..Applied::default()
    };
    let last = change(|case| case.end = EventsEnd::History);
    check(vec![
        ("the next page", page(vec![10, 9]), (false, false, false, 12)),
        ("the last page", last, (false, true, false, 12)),
        ("nothing older", page(vec![]), (false, true, false, 10)),
        ("a full list", change(|case| case.max = 12), (false, true, true, 12)),
        (
            "a trimmed board",
            change(|case| case.before = 5),
            (true, false, false, 10),
        ),
        (
            "a replaced log",
            change(|case| case.generation = 3),
            (true, false, false, 10),
        ),
        ("an overlap", old_server(vec![15, 10]), (false, false, false, 11)),
        ("a touching page", old_server(vec![10, 9]), (false, false, false, 12)),
        ("a gap", old_server(vec![9, 8]), (true, false, false, 10)),
    ]);
}

#[test]
fn a_filtered_or_failed_load_leaves_the_board_as_it_reads() {
    let failed = |page: Vec<i64>| Applied {
        page,
        failed: true,
        end: EventsEnd::Failed,
        ..Applied::default()
    };
    let filtered = |generation, end| Applied {
        scope: kind_scope(),
        generation,
        end,
        ..Applied::default()
    };
    let history = EventsEnd::History;
    check(vec![
        ("a failure after a page", failed(vec![10]), (false, false, false, 11)),
        ("a failure before any", failed(vec![]), (false, false, false, 10)),
        (
            "a filtered page",
            filtered(4, EventsEnd::More),
            (false, false, false, 10),
        ),
        ("the last filtered page", filtered(4, history), (false, true, false, 10)),
        ("an old log", filtered(3, history), (true, false, false, 10)),
    ]);
}

#[test]
fn the_page_limit_travels_with_the_response() {
    let bench = Bench::open(Server::default());
    let reached = |end| {
        let case = Applied {
            scope: kind_scope(),
            fallback: Some(300),
            end,
            ..Applied::default()
        };
        let (resp, _) = apply(&bench, case);
        assert_eq!((resp.before_seq, resp.history_gen, resp.cursor), (11, 4, Some(8)));
        assert_eq!((resp.next_fallback_limit, seqs(&resp.page)), (Some(300), vec![10, 9]));
        resp.reached
    };
    assert_eq!(reached(EventsEnd::PageLimit { reached: 77 }), Some(77));
    assert_eq!(reached(EventsEnd::More), None);
}

#[test]
fn issue_history_is_checks_gates_and_verdicts() {
    for (kind, wanted) in [
        ("check", true),
        ("check-failed", true),
        ("gate-passed", true),
        ("review", true),
        ("spike-verdict", true),
        ("recheck", false),
        ("merged", false),
        ("", false),
    ] {
        let ev = EventRecord {
            kind: kind.to_owned(),
            ..event(1)
        };
        assert_eq!(is_issue_history_event(&ev), wanted, "{kind}");
    }
}

#[test]
fn issue_history_reads_full_pages_until_the_log_ends_or_fails() {
    let bench = Bench::open(Server::default());
    let row = |seq: i64, repo: &str, issue: u64, kind: &str| json!({"seq": seq, "ts": seq, "repo": repo, "issue": issue, "kind": kind});
    let page = |newest: i64, count: i64, special: &[Value]| {
        let filler = (newest - count + 1..=newest)
            .rev()
            .map(|seq| row(seq, "atlas", 7, "tick"));
        let special = special.iter().cloned();
        special
            .chain(filler)
            .take(usize::try_from(count).unwrap())
            .collect::<Value>()
    };
    let load = || {
        let ctx = bench.backend.session_ctx();
        let (events, error) = bench.within(fetch_issue_events(&ctx, "atlas", 7));
        (seqs(&events), error)
    };
    let first = "GET /events?repo=atlas&limit=500";
    let second = "GET /events?repo=atlas&limit=500&before_seq=2001";
    bench.server.json(second, &json!([row(3, "atlas", 7, "gate")]));
    let hits = [
        row(2500, "atlas", 7, "check"),
        row(2500, "atlas", 7, "check"),
        row(2499, "atlas", 8, "check"),
        row(2498, "beta", 7, "check"),
        row(2497, "atlas", 7, "tick"),
    ];
    bench.server.json(first, &page(2500, 499, &hits));
    assert_eq!(load(), (vec![2500], None));
    let mut full = page(2505, 499, &hits);
    full.as_array_mut().unwrap().push(row(2001, "atlas", 7, "tick"));
    bench.server.json(first, &full);
    assert_eq!(load(), (vec![2500, 3], None));
    bench.server.reply(second, 500, "busy");
    assert_eq!(load(), (vec![2500], Some("older history incomplete: busy".to_owned())));
    bench.server.json(second, &json!([row(2001, "atlas", 7, "gate")]));
    assert_eq!(load(), (vec![2500], None));

    let mut plain = page(2505, 499, &[]);
    plain.as_array_mut().unwrap().push(row(2001, "atlas", 7, "tick"));
    bench.server.json(first, &plain);
    bench.server.reply(second, 500, "busy");
    assert_eq!(load(), (vec![], Some("busy".to_owned())));

    let ctx = bench.backend.session_ctx();
    bench.backend.active_session.store(9, Ordering::SeqCst);
    let (events, error) = bench.within(fetch_issue_events(&ctx, "atlas", 7));
    assert_eq!((events.len(), error), (0, None));
}
