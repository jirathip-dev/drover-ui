use std::sync::Arc;
use std::sync::atomic::Ordering;

use drover_client::{BoardState, ClientConfig, IssueStage, Pet, ReducerAction};
use drover_presentation::events::EventScope;
use drover_presentation::repos::RepoView;
use serde_json::{Value, json};

use super::super::BackendEvent;
use super::backend_bench::{Bench, Server};
use crate::model::config::{LaunchOverrides, Prefs, Tab};
use crate::model::controller::UiState;

fn event_rows(count: i64) -> Value {
    let row = |seq| json!({"seq": seq, "ts": seq, "repo": "atlas", "kind": "tick"});
    (200..200 + count).map(row).collect()
}

fn wait_for_board(bench: &mut Bench, shown: impl Fn(&BoardState) -> bool) {
    loop {
        if let BackendEvent::BoardUpdated(board) = bench.next().event
            && shown(&board)
        {
            return;
        }
    }
}

#[test]
fn a_replaced_session_goes_silent() {
    let mut bench = Bench::open(Server::default());
    let first = bench.backend.session_ctx();
    assert!(first.is_current() && first.tx.is_current());
    let reconnect = |bench: &Bench| bench.backend.reconnect(ClientConfig::new(&bench.url));
    assert_eq!((bench.backend.session_id(), reconnect(&bench)), (1, Ok(2)));
    assert_eq!((bench.backend.session_id(), reconnect(&bench)), (2, Ok(3)));
    assert_eq!(bench.backend.session_id(), 3);
    while bench.next().session_id != 3 {}
    bench.pending();
    assert!(!first.is_current() && !first.tx.is_current());
    first.send(BackendEvent::RefreshDone);
    assert!(bench.pending().iter().all(|ev| ev.session_id == 3));
    let current = bench.backend.session_ctx();
    current.send(BackendEvent::UpdateReadyToRelaunch);
    let arrived = |ev| matches!(ev, BackendEvent::UpdateReadyToRelaunch);
    assert!(arrived(bench.reported()));
}

#[test]
fn an_accepted_change_shows_before_the_next_refresh() {
    let server = Server::default();
    server.json(
        "GET /queue",
        &json!([{"repo": "atlas", "issue": 7, "stage": "queued", "position": 1}]),
    );
    let mut bench = Bench::open(server);
    bench.pending();
    let ctx = bench.backend.session_ctx();
    let parked = ReducerAction::QueueItemParked {
        repo: "atlas".to_owned(),
        issue: 7,
        parked: true,
    };
    bench.within(ctx.apply(parked));
    let stages = |board: &BoardState| board.snapshot.queue.iter().map(|q| q.stage).collect::<Vec<_>>();
    assert_eq!(stages(&ctx.session.store.lock()), [IssueStage::Parked]);
    wait_for_board(&mut bench, |board| stages(board) == [IssueStage::Parked]);
}

#[test]
fn the_pets_the_board_knows_are_the_ones_the_server_listed() {
    let server = Server::default();
    let owl = json!({"id": "owl", "name": "Owl", "rows": 9, "sheet": "/api/v1/pets/owl/sheet"});
    server.json("GET /pets", &json!({"pets": [owl], "agents": {}, "default": "horse"}));
    let bench = Bench::open(server);
    let known = bench.backend.session_ctx().known_pets();
    let want: Vec<Pet> = vec![serde_json::from_value(owl).unwrap()];
    assert_eq!(known, want);
}

#[test]
fn a_new_done_window_refreshes_the_board_with_it() {
    let server = Server::default();
    let mut bench = Bench::open(server);
    bench.pending();
    let week = json!({"now": 168, "repos": []});
    bench.server.json("GET /status?done_hours=168", &week);
    bench.backend.set_done_hours(168);
    wait_for_board(&mut bench, |board| board.snapshot.fetched_at == 168);
    bench
        .server
        .json("GET /status?done_hours=24", &json!({"now": 24, "repos": []}));
    bench.backend.set_done_hours(5);
    wait_for_board(&mut bench, |board| board.snapshot.fetched_at == 24);
    bench.refreshed();
    bench.backend.refresh();
    bench.refreshed();
}

#[test]
fn a_cancelled_load_reports_nothing() {
    let mut bench = Bench::open(Server::default());
    let turns = Arc::clone(&bench.backend.older_events_turn);
    let idle = Arc::strong_count(&turns);
    let page = "GET /events?limit=100&before_seq=300";
    bench.server.json(page, &event_rows(100));
    bench.backend.shorten_search_pause(0);
    let load = |bench: &Bench| {
        let scope = EventScope::new(RepoView::default(), "all", "tick");
        bench.backend.load_older_events(scope, 300, 0, 0, 0);
    };
    bench.server.hold(page);
    load(&bench);
    bench.within(bench.server.entered.notified());
    assert_eq!(bench.backend.cancel_older_events(), 2);
    assert_eq!(bench.backend.cancel_older_events(), 3);
    bench.pending();
    bench.server.let_go();
    bench.within(async {
        while Arc::strong_count(&turns) > idle {
            tokio::task::yield_now().await;
        }
    });
    let loaded = |ev: &BackendEvent| matches!(ev, BackendEvent::OlderEventsLoaded(_));
    assert!(!bench.pending().iter().any(|ev| loaded(&ev.event)));
    load(&bench);
    assert_eq!(turns.load(Ordering::SeqCst), 4);
    let BackendEvent::OlderEventsLoaded(resp) = bench.reported() else {
        panic!("a page of events");
    };
    assert_eq!((resp.page.len(), resp.failed), (100, None));
}

#[test]
fn bug_189_a_page_joins_the_board_that_trimmed_while_it_was_out() {
    let server = Server::default();
    server.json("GET /events", &event_rows(60));
    let mut bench = Bench::open(server);
    bench.pending();
    let store = Arc::clone(&bench.backend.session_ctx().session.store);
    store.lock().set_max_events(60);
    let generation = store.lock().events_history_gen;
    let page = "GET /events?limit=150&before_seq=200";
    let row = |seq| json!({"seq": seq, "ts": seq, "repo": "atlas", "kind": "tick"});
    bench.server.json(page, &(50..200).rev().map(row).collect());
    bench.server.hold(page);
    bench
        .backend
        .load_older_events(EventScope::default(), 200, 10_000, generation, 0);
    bench.within(bench.server.entered.notified());
    bench.server.json("GET /events", &event_rows(65));
    bench.backend.refresh();
    bench.refreshed();
    let held = || store.lock().snapshot.events.iter().map(|ev| ev.seq).collect::<Vec<_>>();
    assert_eq!(held(), (205..265).rev().collect::<Vec<_>>());
    bench.server.let_go();
    let BackendEvent::OlderEventsLoaded(resp) = bench.reported() else {
        panic!("a page of events");
    };
    assert!(!resp.stale && !resp.exhausted);
    assert_eq!(held(), (50..265).rev().collect::<Vec<_>>());
}

fn log_reader(bench: &Bench) -> UiState {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.board = bench.backend.session_ctx().session.store.lock().clone();
    ui.select_tab(Tab::Events);
    ui
}

#[test]
fn older_events_follow_the_reader_only_on_the_events_tab() {
    let server = Server::default();
    server.json("GET /events", &event_rows(60));
    let bench = Bench::open(server);
    let follow = |ui: &mut UiState, near_end| {
        let changed = bench.backend.follow_events(ui, near_end);
        (changed, ui.is_loading_older_events())
    };
    let mut ui = log_reader(&bench);
    assert_eq!(follow(&mut ui, false), (false, false));
    assert_eq!(follow(&mut ui, true), (true, true));
    assert_eq!(follow(&mut ui, true), (false, true));

    let mut elsewhere = log_reader(&bench);
    elsewhere.select_tab(Tab::Fleet);
    assert_eq!(follow(&mut elsewhere, true), (false, false));
    elsewhere.search = "tick".to_owned();
    assert_eq!(follow(&mut elsewhere, true), (true, false));

    let mut searching = log_reader(&bench);
    searching.search = "tick".to_owned();
    assert_eq!(follow(&mut searching, true), (true, false));
    assert_eq!(follow(&mut searching, false), (false, false));
    assert_eq!(follow(&mut searching, true), (true, true));

    let mut empty = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    assert!(!bench.backend.request_older_events(&mut empty));
    assert!(bench.backend.request_older_events(&mut log_reader(&bench)));
}

#[test]
fn a_pet_file_is_read_up_to_sixteen_megabytes() {
    let mut bench = Bench::open(Server::default());
    let path = std::env::temp_dir().join(format!("drover-pet-size-{}.zip", std::process::id()));
    let mut read = |bytes: u64| {
        std::fs::File::create(&path).unwrap().set_len(bytes).unwrap();
        bench.backend.read_pet_file(5, path.clone());
        let BackendEvent::PetFileRead { sheet_id: 5, result } = bench.reported() else {
            panic!("a pet file");
        };
        result.map(|file| (file.zip.len(), file.pet.is_some()))
    };
    let limit = 16 << 20;
    assert_eq!(read(3), Ok((3, false)));
    assert_eq!(read(limit), Ok((16 << 20, false)));
    let refused = "The file is larger than 16 MB, so Drover cannot take it.";
    assert_eq!(read(limit + 1), Err(refused.to_owned()));
    std::fs::remove_file(&path).unwrap();
}
