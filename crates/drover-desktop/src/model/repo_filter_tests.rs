use drover_client::BoardState;
use drover_presentation::repos::RepoFilter;
use drover_presentation::{board, fleet, rails};
use serde_json::json;

use super::config::{LaunchOverrides, Prefs, Tab};
use super::controller::{OlderEventsResponse, UiState};

const REPOS: [&str; 3] = ["app", "busy", "off"];

fn fleet_board(off_paused: bool, busy_lane: &str) -> BoardState {
    let each = |row: fn(&str) -> serde_json::Value| REPOS.map(row);
    let snapshot = serde_json::from_value(json!({
        "fetched_at": 100,
        "status": {"now": 100, "repos": [
            {"name": "app"}, {"name": "busy", "paused": true}, {"name": "off", "paused": off_paused, "queued": 1}
        ]},
        "queue": each(|repo| json!({"repo": repo, "issue": 1, "stage": "queued"})),
        "recent_done": each(|repo| json!({"repo": repo, "issue": 9, "merged_at": 90})),
        "lanes": [
            {"name": "l-app", "repo": "app", "state": "running"},
            {"name": "l-busy", "repo": "busy", "state": busy_lane},
            {"name": "l-off", "repo": "off", "state": "exited"}
        ],
        "asks": [{"id": "a1", "repo": "off", "issue": 1, "kind": "question", "question": "Ship?", "options": [],
            "status": "open", "created_at": 1}],
        "events": [
            {"seq": 14, "ts": 90, "repo": "", "kind": "housekeep", "actor": "drover", "data": {}},
            {"seq": 13, "ts": 90, "repo": "app", "kind": "spawned", "actor": "drover", "data": {}},
            {"seq": 12, "ts": 90, "repo": "busy", "kind": "spawned", "actor": "drover", "data": {}},
            {"seq": 11, "ts": 90, "repo": "off", "kind": "lane-failed", "actor": "drover", "data": {}}
        ]
    }));
    BoardState {
        snapshot: snapshot.expect("fleet fixture"),
        ..BoardState::default()
    }
}

fn fresh() -> UiState {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.apply_board_update(fleet_board(true, "waiting-approval"));
    ui
}

fn shown(ui: &UiState) -> Vec<String> {
    let (s, view) = (&ui.board.snapshot, ui.repo_view());
    let rows = rails::lines(s, &view, "", false, false, |_| false);
    let queue = rows.iter().filter_map(|row| match row {
        rails::QueueLine::Issue(item, _) => Some(item.entry.repo.clone()),
        _ => None,
    });
    let lanes = s
        .lanes
        .iter()
        .filter_map(|l| l.repo.clone())
        .filter(|repo| view.shows(repo));
    let events = ui
        .events_in_view()
        .into_iter()
        .map(|ev| ev.repo)
        .filter(|repo| !repo.is_empty());
    let done = board::recent_done_items(&s.recent_done, None, &[], &view, "", 24, 100);
    let sorted = |names: Vec<String>| {
        let mut names = names;
        names.sort();
        names
    };
    let queue = sorted(queue.collect());
    assert_eq!(queue, sorted(lanes.collect()), "Lanes");
    assert_eq!(queue, sorted(events.collect()), "Events");
    assert_eq!(queue, sorted(done.into_iter().map(|d| d.repo).collect()), "Merged");
    queue
}

#[test]
fn every_tab_shows_the_same_repos_for_each_choice() {
    let mut ui = fresh();
    assert_eq!(ui.repo_filter, RepoFilter::Active);
    assert_eq!(shown(&ui), ["app", "busy"]);
    assert!(ui.events_in_view().iter().any(|ev| ev.repo.is_empty()));
    ui.set_repo_filter(RepoFilter::All);
    assert_eq!(shown(&ui), REPOS);
    ui.select_repo("off");
    assert_eq!(shown(&ui), ["off"]);
    for tab in [Tab::Events, Tab::Lanes, Tab::Queue] {
        ui.select_tab(tab);
        assert_eq!(ui.selected_repo(), Some("off"));
    }
    ui.clear_repo_filter();
    assert_eq!(ui.repo_filter, RepoFilter::Active);
}

#[test]
fn a_restart_or_a_new_server_shows_active_repos_again() {
    for choice in [RepoFilter::All, RepoFilter::One("off".into())] {
        let mut ui = fresh();
        ui.set_repo_filter(choice);
        let restarted = UiState::new(ui.prefs.clone(), LaunchOverrides::default(), None);
        assert_eq!(restarted.repo_filter, RepoFilter::Active);
        ui.on_reconnect(2);
        assert_eq!(ui.repo_filter, RepoFilter::Active);
    }
}

#[test]
fn the_active_view_follows_pauses_and_lanes() {
    let mut ui = fresh();
    ui.apply_board_update(fleet_board(false, "running"));
    assert_eq!(shown(&ui), REPOS);
    assert_eq!(ui.repo_view().notice(), None);
    ui.apply_board_update(fleet_board(true, "running"));
    assert_eq!(shown(&ui), ["app", "busy"]);
    ui.apply_board_update(fleet_board(true, "exited"));
    assert_eq!(shown(&ui), ["app"]);
    let notice = ui.repo_view().notice().map(|n| n.text);
    assert_eq!(notice.as_deref(), Some("2 paused repos hidden"));
}

#[test]
fn a_paused_repo_kept_by_a_live_lane_is_marked() {
    let ui = fresh();
    let s = &ui.board.snapshot;
    let marked = |repo: &str| {
        let lane = s.lanes.iter().find(|l| l.repo.as_deref() == Some(repo)).expect("lane");
        let row = fleet::lane_row(s, lane, true);
        row.details.iter().any(|field| field.label == "Repo paused")
    };
    assert!(marked("busy") && !marked("app"));
}

#[test]
fn asks_on_hidden_repos_stay_counted_and_listed() {
    let ui = fresh();
    assert!(!ui.repo_view().shows("off"));
    assert_eq!(fleet::summary(&ui.board.snapshot).get(1), Some(&1));
    let asks = ui.asks_in_view_order();
    assert_eq!(asks.iter().map(|ask| ask.repo.as_str()).collect::<Vec<_>>(), ["off"]);
}

#[test]
fn an_idle_fleet_offers_all_repos() {
    let mut ui = fresh();
    let mut paused = fleet_board(true, "exited");
    let status = paused.snapshot.status.iter_mut();
    for repo in status.flat_map(|st| &mut st.repos) {
        repo.paused = true;
    }
    for lane in &mut paused.snapshot.lanes {
        "exited".clone_into(&mut lane.state);
    }
    ui.apply_board_update(paused);
    let notice = ui.repo_view().notice().expect("notice");
    assert!(notice.none_active);
    assert_eq!(
        (notice.text.as_str(), notice.action.as_str()),
        ("No active repos · 3 paused repos hidden", "Show all")
    );
    ui.set_repo_filter(RepoFilter::All);
    assert_eq!(shown(&ui), REPOS);
}

#[test]
fn fleet_actions_and_the_graph_treat_active_and_all_alike() {
    let mut ui = fresh();
    ui.toggle_graph();
    for choice in [RepoFilter::Active, RepoFilter::All] {
        ui.set_repo_filter(choice);
        assert_eq!((ui.selected_repo(), ui.repo_filter.action_scope()), (None, "All repos"));
        assert!(ui.graph_visible());
    }
    ui.select_repo("off");
    assert_eq!(
        (ui.selected_repo(), ui.repo_filter.action_scope()),
        (Some("off"), "off")
    );
}

fn end_of_history(ui: &UiState) -> OlderEventsResponse {
    OlderEventsResponse {
        scope: ui.event_scope(),
        before_seq: 11,
        history_gen: ui.board.events_history_gen,
        stale: false,
        exhausted: true,
        cap_reached: false,
        next_fallback_limit: None,
        cursor: None,
        reached: None,
        page: Vec::new(),
        failed: None,
    }
}

#[test]
fn switching_between_active_and_all_keeps_the_page_when_nothing_is_hidden() {
    let mut ui = fresh();
    ui.apply_board_update(fleet_board(false, "running"));
    assert!(ui.begin_load_older_events(11));
    ui.set_repo_filter(RepoFilter::All);
    assert!(ui.is_loading_older_events());
    ui.apply_older_events_response(end_of_history(&ui));
    ui.clear_repo_filter();
    assert_eq!(ui.load_older_label(), "all older events loaded");
    ui.select_repo("app");
    assert_eq!(ui.load_older_label(), "load older");
}

#[test]
fn a_change_of_hidden_repos_starts_the_event_list_again() {
    let mut ui = fresh();
    assert!(ui.begin_load_older_events(11));
    let hidden = end_of_history(&ui);
    ui.set_repo_filter(RepoFilter::All);
    assert!(!ui.is_loading_older_events());
    ui.apply_older_events_response(hidden);
    assert!(!ui.events_exhausted);

    ui.clear_repo_filter();
    assert!(ui.begin_load_older_events(11));
    ui.apply_board_update(fleet_board(false, "running"));
    assert!(ui.sync_events_scope());
    assert!(!ui.is_loading_older_events());
    assert_eq!(shown(&ui), REPOS);
}
