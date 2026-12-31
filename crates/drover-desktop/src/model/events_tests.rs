use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use drover_presentation::events::{EventsEnd, PAGES_PER_LOAD, SCREENFUL};
use drover_presentation::repos::RepoFilter;
use serde_json::json;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;

use super::backend::{DesktopBackend, SessionEvent};
use super::config::Tab;
use super::controller::UiState;
use super::fmt::board::EventFilter;
use super::tests::{
    TestRuntime, connect_test_backend, quiet_board_router, spawn_test_router, test_rt, wait_for_older_events_page,
    wait_for_session_board,
};

type Params = HashMap<String, String>;

#[derive(Clone)]
struct Log {
    total: i64,
    merged_every: i64,
    repos: serde_json::Value,
    older: Arc<Mutex<Vec<Params>>>,
    hold_kindless: bool,
    entered: Arc<Notify>,
    release: Arc<Notify>,
    failures: Arc<Mutex<usize>>,
}

impl Log {
    fn new(total: i64, merged_every: i64) -> Self {
        Self {
            total,
            merged_every,
            repos: json!([]),
            older: Arc::default(),
            hold_kindless: false,
            entered: Arc::default(),
            release: Arc::default(),
            failures: Arc::default(),
        }
    }

    fn rows(&self, params: &Params) -> serde_json::Value {
        let number = |key: &str| params.get(key).and_then(|v| v.parse::<i64>().ok());
        let before = number("before_seq").unwrap_or(i64::MAX);
        let limit = usize::try_from(number("limit").unwrap_or(150).min(500)).unwrap_or(0);
        (1..=self.total)
            .rev()
            .filter(|seq| *seq < before)
            .map(|seq| {
                let kind = if seq % self.merged_every == 0 {
                    "merged"
                } else {
                    "update-failed"
                };
                let repo = if seq % 4 == 0 { "atlas" } else { "beta" };
                (seq, kind, repo)
            })
            .filter(|(_, kind, _)| params.get("kind").is_none_or(|want| want == kind))
            .filter(|(_, _, repo)| params.get("repo").is_none_or(|want| want == repo))
            .take(limit)
            .map(|(seq, kind, repo)| json!({"seq": seq, "ts": seq, "repo": repo, "kind": kind, "actor": "drover"}))
            .collect()
    }

    fn take_queries(&self) -> Vec<Params> {
        std::mem::take(&mut self.older.lock().unwrap())
    }
}

struct Board {
    rt: TestRuntime,
    log: Log,
    backend: DesktopBackend,
    rx: UnboundedReceiver<SessionEvent>,
    ui: UiState,
}

impl Board {
    fn open(log: Log) -> Self {
        let rt = test_rt();
        let served = log.clone();
        let app = quiet_board_router(&log.repos).route(
            "/api/v1/events",
            get(move |Query(params): Query<Params>| {
                let log = served.clone();
                async move {
                    if params.contains_key("before_seq") {
                        log.older.lock().unwrap().push(params.clone());
                        if log.hold_kindless && !params.contains_key("kind") {
                            log.entered.notify_one();
                            log.release.notified().await;
                        }
                        let mut failures = log.failures.lock().unwrap();
                        if *failures > 0 {
                            *failures -= 1;
                            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                        }
                    }
                    axum::Json(log.rows(&params)).into_response()
                }
            }),
        );
        let url = rt.block_on(spawn_test_router(app));
        let (backend, mut rx, mut ui) = connect_test_backend(&url);
        backend.shorten_search_pause(10);
        let board = rt.block_on(wait_for_session_board(
            &mut rx,
            &ui,
            |st| !st.snapshot.events.is_empty(),
            "initial events",
        ));
        ui.apply_board_update(board);
        ui.select_tab(Tab::Events);
        Self {
            rt,
            log,
            backend,
            rx,
            ui,
        }
    }

    fn wait(&mut self) {
        self.rt
            .block_on(wait_for_older_events_page(&mut self.rx, &mut self.ui, "older events"));
    }

    fn wait_for_held_page(&self) {
        let entered = async { tokio::time::timeout(Duration::from_secs(15), self.log.entered.notified()).await };
        self.rt.block_on(entered).expect("the held page was requested");
    }

    fn settle(&mut self) {
        for _ in 0..20 {
            self.backend.follow_events(&mut self.ui, false);
            if !self.ui.is_loading_older_events() {
                return;
            }
            self.wait();
        }
        panic!("the list never stopped loading by itself");
    }

    fn seqs(&self) -> Vec<i64> {
        self.ui.events_in_view().iter().map(|ev| ev.seq).collect()
    }
}

fn assert_no_gap(seqs: &[i64]) {
    assert!(
        seqs.windows(2).all(|pair| pair[0] == pair[1] + 1),
        "missing events: {seqs:?}"
    );
}

#[test]
fn picking_merges_asks_for_that_kind_and_fills_the_list_without_a_click() {
    let mut board = Board::open(Log::new(100_000, 1_200));
    assert!(
        !board.ui.wants_older_events(false),
        "the whole log already fills the screen"
    );
    board.ui.event_filter = EventFilter::Merges;
    assert!(
        board.ui.older_events_pending(),
        "an unread filter is loading, not empty"
    );
    board.settle();
    let queries = board.log.take_queries();
    assert_eq!(queries.len(), 1);
    assert_eq!(queries[0].get("kind").map(String::as_str), Some("merged"));
    assert!(board.seqs().len() >= SCREENFUL);
    assert!(board.ui.events_in_view().iter().all(|ev| ev.kind == "merged"));
    assert_eq!(board.ui.events_end(), EventsEnd::More);

    assert!(
        board.backend.follow_events(&mut board.ui, true),
        "nearing the end loads more"
    );
    board.wait();
    assert_eq!(board.ui.events_end(), EventsEnd::History);
}

#[test]
fn all_has_no_missing_events_after_loading_merges() {
    let mut board = Board::open(Log::new(5_000, 100));
    let live = board.seqs();
    board.ui.event_filter = EventFilter::Merges;
    board.settle();
    assert!(board.seqs().last() < live.last());

    board.ui.event_filter = EventFilter::All;
    board.settle();
    assert_eq!(board.seqs(), live);
    board.log.take_queries();
    assert!(board.backend.request_older_events(&mut board.ui));
    board.wait();
    let query = board.log.take_queries().remove(0);
    assert_eq!(query.get("before_seq"), live.last().map(i64::to_string).as_ref());
    assert_eq!(query.get("kind"), None);
    assert!(board.seqs().len() > live.len());
    assert_no_gap(&board.seqs());
}

#[test]
fn a_filter_changed_during_a_load_ignores_the_old_result() {
    let mut log = Log::new(5_000, 50);
    log.hold_kindless = true;
    let mut board = Board::open(log);
    board.ui.event_filter = EventFilter::Queue;
    assert!(board.backend.follow_events(&mut board.ui, false));
    board.wait_for_held_page();

    board.ui.event_filter = EventFilter::Merges;
    assert!(board.ui.older_events_pending());
    assert!(board.backend.follow_events(&mut board.ui, false));
    board.log.release.notify_one();
    board.wait();
    assert!(!board.ui.is_loading_older_events());
    assert!(board.ui.events_in_view().iter().all(|ev| ev.kind == "merged"));

    board.ui.event_filter = EventFilter::Asks;
    assert!(board.backend.follow_events(&mut board.ui, false));
    board.wait_for_held_page();
    board.ui.event_filter = EventFilter::All;
    board.backend.follow_events(&mut board.ui, false);
    assert!(!board.ui.is_loading_older_events(), "the loading state must not stick");
    assert!(!board.ui.older_events_pending());
}

#[test]
fn the_page_limit_says_so_and_continues_from_where_it_stopped() {
    let mut board = Board::open(Log::new(20_000, 100_000));
    board.ui.event_filter = EventFilter::Asks;
    board.settle();
    let queries = board.log.take_queries();
    assert_eq!(queries.len(), PAGES_PER_LOAD);
    assert_eq!(board.seqs(), Vec::<i64>::new());
    let end = board.ui.events_end();
    assert!(matches!(end, EventsEnd::PageLimit { .. }));
    assert!(end.note(20_000).unwrap().starts_with("Searched back"));
    assert_eq!(board.ui.load_older_label(), "search further back");
    assert!(!board.ui.events_exhausted);
    assert!(!board.ui.older_events_pending(), "it waits for the reader");

    let reached = board.ui.oldest_events_seq().unwrap();
    assert!(board.backend.request_older_events(&mut board.ui));
    board.wait();
    let resumed = board.log.take_queries().remove(0);
    assert_eq!(resumed.get("before_seq"), Some(&reached.to_string()));
}

#[test]
fn the_repo_and_search_apply_to_every_page() {
    let mut board = Board::open(Log::new(8_000, 8));
    board.ui.select_repo("atlas");
    board.ui.event_filter = EventFilter::Merges;
    board.ui.search = "Absent".to_owned();
    board.settle();
    let queries = board.log.take_queries();
    assert!(queries.len() > 1);
    for query in &queries {
        assert_eq!(query.get("repo").map(String::as_str), Some("atlas"));
        assert_eq!(query.get("kind").map(String::as_str), Some("merged"));
    }
    assert_eq!(board.seqs(), Vec::<i64>::new());
    board.ui.search.clear();
    board.settle();
    assert!(board.seqs().len() >= SCREENFUL);
}

#[test]
fn a_failed_load_keeps_what_it_read_and_waits_for_a_retry() {
    let mut board = Board::open(Log::new(5_000, 100));
    *board.log.failures.lock().unwrap() = 1;
    board.ui.event_filter = EventFilter::Merges;
    board.settle();
    assert_eq!(board.ui.events_end(), EventsEnd::Failed);
    assert_eq!(board.ui.load_older_label(), "retry loading older events");
    assert!(board.backend.request_older_events(&mut board.ui));
    board.wait();
    assert_eq!(board.ui.events_end(), EventsEnd::More);
    assert!(board.seqs().len() >= 48);
}

#[test]
fn hidden_repos_do_not_count_towards_a_full_list() {
    let mut log = Log::new(5_000, 100);
    log.repos = json!([{"name": "atlas"}, {"name": "beta", "paused": true}]);
    let mut board = Board::open(log);
    assert!(board.seqs().len() < SCREENFUL);
    let whole_log = board.ui.board.snapshot.events.len();
    board.settle();
    assert!(board.seqs().len() >= SCREENFUL);
    assert!(board.ui.events_in_view().iter().all(|ev| ev.repo == "atlas"));
    assert_eq!(board.ui.board.snapshot.events.len(), whole_log);
    assert!(board.log.take_queries().iter().all(|query| !query.contains_key("repo")));

    board.ui.set_repo_filter(RepoFilter::All);
    assert!(board.backend.request_older_events(&mut board.ui));
    board.wait();
    assert_no_gap(&board.seqs());
}
