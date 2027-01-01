use super::*;
use drover_protocol::{NeedsYou, StatusSnapshot, Unreadable};
use serde_json::{Value, json};

const NOW: i64 = 10_000;

fn board(lanes: Vec<Value>, asks: Vec<Value>) -> BoardSnapshot {
    let read = |body: Value| serde_json::from_value(body).unwrap();
    BoardSnapshot {
        fetched_at: NOW - 5,
        status: Some(StatusSnapshot::default()),
        lanes: lanes.into_iter().map(read).collect(),
        asks: asks
            .into_iter()
            .map(|ask| serde_json::from_value(ask).unwrap())
            .collect(),
        ..BoardSnapshot::default()
    }
}

fn lane(n: usize, role: &str, state: &str) -> Value {
    json!({"name": format!("lane-{n}"), "repo": "atlas", "issue": n, "role": role, "state": state, "acp": "codex-acp"})
}

fn ask(n: usize) -> Value {
    json!({"id": format!("q{n}"), "repo": "atlas", "issue": n, "question": "\n Ship it? \nMore", "status": "open", "created_at": 7})
}

fn lanes(count: usize) -> Vec<Value> {
    (1..=count).map(|n| lane(n, "impl", "working")).collect()
}

fn told(items: Value, unreadable: usize) -> NeedsYou {
    let items: Vec<NeedItem> = serde_json::from_value(items).unwrap();
    NeedsYou {
        ok: items.is_empty() && unreadable == 0,
        items,
        unreadable: ["mirrors", "asks", "mirrors", ""]
            .iter()
            .take(unreadable)
            .map(|source| Unreadable {
                source: (*source).into(),
                ..Unreadable::default()
            })
            .collect(),
    }
}

fn said(s: &BoardSnapshot, link: Link) -> (String, String) {
    let head = Overview::new(s).headline(link, NOW);
    (head.title, head.detail)
}

fn pair(title: &str, detail: &str) -> (String, String) {
    (title.into(), detail.into())
}

#[test]
fn pets_shrink_with_more_lanes_and_then_a_count_shows_the_rest() {
    for (count, shown, more, columns, pet_size) in [
        (0, 0, 0, 4, 68),
        (1, 1, 0, 4, 68),
        (8, 8, 0, 4, 68),
        (9, 9, 0, 5, 54),
        (15, 15, 0, 5, 54),
        (16, 16, 0, 6, 42),
        (24, 24, 0, 6, 42),
        (25, 23, 2, 6, 42),
        (30, 23, 7, 6, 42),
    ] {
        let view = Overview::new(&board(lanes(count), vec![]));
        assert_eq!((view.lanes.len(), view.more), (shown, more), "{count} lanes");
        assert_eq!((view.columns, view.pet_size), (columns, pet_size), "{count} lanes");
        assert_eq!(view.quiet.is_some(), count == 0);
    }
}

#[test]
fn a_lane_that_needs_you_never_hides_behind_the_count() {
    let view = Overview::new(&board(lanes(30), vec![ask(30), ask(2)]));
    let calling: Vec<_> = view
        .lanes
        .iter()
        .filter(|pet| pet.needs)
        .map(|pet| pet.lane.as_str())
        .collect();
    assert_eq!(calling, ["lane-2", "lane-30"]);
    assert_eq!((view.lanes.len(), view.more), (23, 7));
    let all = Overview::new(&board(lanes(30), (1..=30).map(ask).collect()));
    assert_eq!((all.lanes.len(), all.more, all.items.len()), (23, 7, 30));
    assert!(all.lanes.iter().all(|pet| pet.needs));
}

#[test]
fn the_headline_says_good_only_when_it_is_known() {
    let calm = board(vec![], vec![]);
    assert_eq!(said(&calm, Link::Live), pair("All good", ""));
    assert_eq!(
        said(&board(lanes(1), vec![]), Link::Live),
        pair("All good", "1 lane working")
    );
    assert_eq!(
        said(&board(lanes(30), vec![]), Link::Live),
        pair("All good", "30 lanes working")
    );
    assert_eq!(
        said(&board(vec![], vec![ask(1)]), Link::Live),
        pair("Needs a look", "1 thing")
    );
    assert_eq!(
        said(&board(vec![], (1..=12).map(ask).collect()), Link::Live),
        pair("Needs a look", "12 things")
    );
    assert_eq!(said(&calm, Link::Stale), pair("Out of date", "Last update 5s ago"));
    assert_eq!(said(&calm, Link::Offline), pair("Offline", "Last update 5s ago"));
    let now = BoardSnapshot {
        fetched_at: NOW,
        ..calm
    };
    assert_eq!(said(&now, Link::Stale), pair("Out of date", "Last update just now"));
    let empty = BoardSnapshot::default();
    assert_eq!(said(&empty, Link::Live), pair("Loading", ""));
    assert_eq!(said(&empty, Link::Offline), pair("Offline", ""));
    assert_eq!(Overview::new(&empty).quiet, None);
}

#[test]
fn a_source_that_could_not_be_read_is_never_all_good() {
    let mut s = board(lanes(1), vec![]);
    s.needs_you = Some(told(json!([]), 0));
    assert_eq!(said(&s, Link::Live), pair("All good", "1 lane working"));
    s.needs_you = Some(told(json!([]), 4));
    assert_eq!(
        said(&s, Link::Live),
        pair("Check incomplete", "Could not read mirrors, questions, a source")
    );
    s.needs_you = Some(told(json!([{"id": "mirror:a", "kind": "mirror", "repo": "atlas"}]), 1));
    assert_eq!(
        said(&s, Link::Live),
        pair("Needs a look", "1 thing · Could not read mirrors")
    );
    s.needs_you = Some(NeedsYou::default());
    assert_eq!(
        said(&s, Link::Live),
        pair("Check incomplete", "Could not read everything")
    );
    s.needs_you = Some(told(json!([]), 0));
    s.needs_you_error = Some("busy".into());
    assert_eq!(
        said(&s, Link::Live),
        pair("Check incomplete", "Could not read what needs you")
    );
}

#[test]
fn an_old_server_lists_open_questions_and_keeps_paused_repos_quiet() {
    let mut answered = ask(3);
    answered["status"] = json!("answered");
    let mut paused = ask(4);
    paused["repo"] = json!("ledger");
    let mut s = board(vec![lane(1, "impl", "blocked")], vec![ask(1), answered, paused]);
    s.status = serde_json::from_value(json!({"repos": [
        {"name": "ledger", "paused": true, "in_flight": 0, "effective_cap": 1, "configured_cap": 1}
    ]}))
    .ok();
    assert!(s.status.is_some());
    let view = Overview::new(&s);
    let [row] = view.items.as_slice() else {
        panic!("one question")
    };
    assert_eq!((row.id.as_str(), row.reference.as_str()), ("ask:q1", "atlas#1"));
    assert_eq!(
        (row.title.as_str(), row.state.as_str(), row.since),
        ("Ship it?", "Needs you", 7)
    );
    assert_eq!(row.opens, Opens::Requests);
    assert_eq!(
        view.lanes.first().map(|pet| (pet.needs, pet.act, pet.moving)),
        Some((true, Act::Waiting, true))
    );
}

#[test]
fn the_server_decides_what_needs_you_when_it_can() {
    let mut s = board(
        vec![lane(1, "impl", "working"), lane(2, "rev", "working")],
        vec![ask(1)],
    );
    s.needs_you = Some(told(
        json!([
            {"id": "stuck-lane:lane-2", "kind": "stuck-lane", "repo": "atlas", "issue": 2, "pr": 9, "title": "Old", "since": 3, "agent": "antigravity"},
            {"id": "stuck-lane:gone", "kind": "stuck-lane", "repo": "atlas", "issue": 8, "title": ""},
            {"id": "stuck-lane:disk", "kind": "stuck-lane", "repo": "*", "title": "The disk is too full to start lanes"},
            {"id": "mirror:atlas:main:x", "kind": "mirror", "repo": "atlas", "title": "Push refused"},
            {"id": "tide:1", "kind": "tide", "repo": "atlas", "issue": 5, "title": "New kind"}
        ]),
        0,
    ));
    let view = Overview::new(&s);
    let rows: Vec<_> = view
        .items
        .iter()
        .map(|row| (row.reference.as_str(), row.title.as_str(), row.state.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("atlas#2", "Old", "Stuck"),
            ("atlas#8", "atlas#8", "Stuck"),
            ("All repos", "The disk is too full to start lanes", "Stuck"),
            ("atlas", "Push refused", "Mirror failing"),
            ("atlas#5", "New kind", "Needs you"),
        ]
    );
    let issue = |issue| Opens::Issue {
        repo: "atlas".into(),
        issue,
    };
    let opens: Vec<_> = view.items.iter().map(|row| row.opens.clone()).collect();
    assert_eq!(
        opens,
        [
            Opens::Lane { name: "lane-2".into() },
            issue(8),
            Opens::Nothing,
            Opens::Nothing,
            issue(5)
        ]
    );
    assert_eq!(
        view.items.first().map(|row| (row.pr, row.picture.id.as_str())),
        Some((Some(9), "drop"))
    );
    assert_eq!(
        view.lanes.iter().map(|pet| pet.needs).collect::<Vec<_>>(),
        [false, true]
    );
}

#[test]
fn a_lane_waiting_for_approval_needs_you_unless_its_repo_is_paused() {
    let mut s = board(vec![lane(1, "impl", "waiting-approval")], vec![]);
    s.needs_you = Some(told(json!([]), 0));
    let view = Overview::new(&s);
    let row = view.items.first().unwrap();
    assert_eq!((row.id.as_str(), row.state.as_str()), ("approval:lane-1", "Needs you"));
    assert_eq!(row.opens, Opens::Lane { name: "lane-1".into() });
    assert!(view.lanes.first().unwrap().needs);
    s.needs_you = Some(told(
        json!([{"id": "ask:q1", "kind": "ask", "repo": "atlas", "issue": 1}]),
        0,
    ));
    assert_eq!(Overview::new(&s).items.len(), 1);
    s.needs_you = None;
    s.status = serde_json::from_value(json!({"repos": [
        {"name": "atlas", "paused": true, "in_flight": 0, "effective_cap": 1, "configured_cap": 1}
    ]}))
    .ok();
    assert_eq!(Overview::new(&s).items, []);
}

#[test]
fn a_pet_does_what_its_lane_does() {
    let s = board(
        vec![
            lane(1, "impl", "working"),
            lane(2, "fix", "running"),
            lane(3, "rev", "working"),
            lane(4, "checks", "working"),
            lane(5, "impl", "rate-limited"),
            lane(6, "impl", "done"),
            json!({"name": "nightly", "state": "working"}),
        ],
        vec![],
    );
    let view = Overview::new(&s);
    let pets: Vec<_> = view
        .lanes
        .iter()
        .map(|pet| (pet.act, pet.moving, pet.spoken.as_str()))
        .collect();
    assert_eq!(
        pets,
        [
            (Act::Working, true, "atlas#1, working"),
            (Act::Working, true, "atlas#2, working"),
            (Act::Reviewing, true, "atlas#3, in review"),
            (Act::Reviewing, true, "atlas#4, in review"),
            (Act::Working, false, "atlas#5, rate limited"),
            (Act::Working, true, "nightly, working"),
        ]
    );
    let places: Vec<_> = view.lanes.iter().map(|pet| (pet.offset_ms, pet.lift)).collect();
    assert_eq!(
        places,
        [(0, 0), (1300, -8), (2600, 4), (3900, -4), (2100, -8), (3400, 4)]
    );
}

#[test]
fn only_a_fresh_board_is_live() {
    for connection in [ConnectionState::Offline, ConnectionState::Disconnected] {
        assert_eq!(Link::new(false, connection), Link::Offline);
    }
    for connection in [
        ConnectionState::Live,
        ConnectionState::Connecting,
        ConnectionState::Reconnecting,
    ] {
        assert_eq!(Link::new(false, connection), Link::Stale);
    }
    assert_eq!(Link::new(true, ConnectionState::Live), Link::Live);
}

#[test]
fn a_widget_keeps_the_stage_of_a_lane_that_needs_you() {
    let s = board(
        vec![lane(1, "fix", "waiting-approval"), lane(2, "review", "working")],
        vec![ask(2)],
    );
    let icon = |name| stage_icon(&s, name);
    assert_eq!(
        [icon("lane-1"), icon("lane-2"), icon("gone")],
        [Some(Icon::Fix), Some(Icon::Review), None]
    );
    let view = Overview::new(&s);
    assert_eq!(view.pictures().count(), view.lanes.len() + view.items.len());
}

#[test]
fn a_pet_says_what_its_lane_waits_for() {
    let elsewhere = json!({"name": "lane-9", "repo": "ledger", "issue": 1, "role": "impl", "state": "working"});
    let loose = json!({"name": "lane-8", "repo": "atlas", "role": "impl", "state": "working"});
    let mut whole_repo = ask(1);
    whole_repo["issue"] = Value::Null;
    let s = board(
        vec![
            lane(1, "impl", "working"),
            lane(2, "rev", "rate-limited"),
            elsewhere,
            loose,
        ],
        vec![ask(1), whole_repo],
    );
    let view = Overview::new(&s);
    let pets: Vec<_> = view.lanes.iter().map(|pet| (pet.spoken.as_str(), pet.needs)).collect();
    assert_eq!(
        pets,
        [
            ("atlas#1, needs you", true),
            ("atlas#2, rate limited", false),
            ("ledger#1, working", false),
            ("atlas, lane-8, working", false),
        ]
    );
}
