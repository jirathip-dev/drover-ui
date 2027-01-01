use std::path::Path;
#[cfg(all(target_os = "macos", feature = "gui"))]
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use drover_client::icons::Icon;
use drover_client::{AskRecord, BoardState, ConnectionState};
use drover_presentation::overview::Opens;
#[cfg(all(target_os = "macos", feature = "gui"))]
use gpui::{SvgRenderer, size};
use serde_json::{Value, json};

use crate::model::config::{LaunchOverrides, Prefs, Tab, load_prefs_checked, save_prefs};
use crate::model::controller::{ActiveSheet, NewIssueState, UiState};
use crate::model::fmt::Tone;
use crate::model::login_item::LoginItem;
use crate::model::menubar::{
    Anchor, Badge, Command, MENU_PAD, MENU_TOP, MenuKey, POPOVER_WIDTH, Popover, PopoverToggle, Status, ToggleAction,
    dock_hidden, menu_height, menu_key, quits_after_close, template_rgba,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

const NOW: i64 = 1_700_000_000;

fn ask(id: &str, status: &str) -> AskRecord {
    serde_json::from_value(json!({
        "id": id, "repo": "drover-ui", "issue": 7, "status": status, "created_at": NOW - 120,
        "question": "\n## **Ship it?**\nDetails follow"
    }))
    .expect("ask")
}

fn board(value: Value) -> BoardState {
    BoardState {
        connection: ConnectionState::Live,
        snapshot: serde_json::from_value(value).expect("snapshot"),
        ..BoardState::default()
    }
}

fn busy_board(asks: usize, lanes: usize) -> BoardState {
    let lanes: Vec<Value> = (0..lanes)
        .map(|n| json!({"name": format!("lane-{n}"), "repo": "drover-ui", "issue": n + 1, "state": "running"}))
        .collect();
    let mut board = board(json!({"fetched_at": NOW, "lanes": lanes}));
    board.snapshot.asks = (0..asks).map(|n| ask(&format!("ask-{n}"), "open")).collect();
    board
}

fn badge(state: &BoardState, fresh: bool) -> Badge {
    Badge::project(state, fresh, NOW)
}

fn panel(state: &BoardState) -> Popover {
    Popover::project(state, true, NOW)
}

fn needing(items: &Value) -> BoardState {
    let mut state = busy_board(0, 1);
    state.snapshot.needs_you = serde_json::from_value(json!({"ok": false, "items": items})).expect("needs");
    state
}

#[test]
fn the_menu_bar_shows_a_number_only_when_something_needs_you() {
    let shown = |asks, lanes| badge(&busy_board(asks, lanes), true).title();
    assert_eq!(shown(0, 0), None);
    assert_eq!(shown(0, 20), None);
    assert_eq!(shown(1, 2).as_deref(), Some("1"));
    assert_eq!(shown(99, 0).as_deref(), Some("99"));
    assert_eq!(shown(100, 0).as_deref(), Some("99+"));

    let mut state = busy_board(0, 2);
    state.connection = ConnectionState::Offline;
    assert_eq!(
        (badge(&state, false).title(), badge(&state, false).dimmed),
        (None, true)
    );
    state.connection = ConnectionState::Reconnecting;
    assert_eq!(
        (badge(&state, false).title(), badge(&state, false).dimmed),
        (None, false)
    );
    let stuck = json!([{"id": "stuck-lane:lane-0", "kind": "stuck-lane", "repo": "drover-ui", "issue": 1}]);
    assert_eq!(badge(&needing(&stuck), true).title().as_deref(), Some("1"));
}

#[test]
fn a_question_in_a_paused_repo_stays_quiet() {
    let mut state = busy_board(2, 0);
    state.snapshot.status = serde_json::from_value(json!({"repos": [
        {"name": "drover-ui", "paused": true, "in_flight": 0, "effective_cap": 1, "configured_cap": 1}
    ]}))
    .expect("status");
    assert_eq!(badge(&state, true).title(), None);
    assert_eq!(panel(&state).needs, []);
}

#[test]
fn the_tooltip_says_what_the_number_counts() {
    let tooltip = |state: &BoardState, fresh| badge(state, fresh).tooltip;
    let mut state = busy_board(1, 2);
    assert_eq!(tooltip(&state, true), "Drover: 1 needs you · 2 lanes");
    assert_eq!(tooltip(&busy_board(2, 1), true), "Drover: 2 need you · 1 lane");
    assert_eq!(tooltip(&busy_board(0, 0), true), "Drover: All good");
    assert_eq!(tooltip(&state, false), "Drover: Out of date · 1 needs you · 2 lanes");
    state.connection = ConnectionState::Offline;
    assert_eq!(tooltip(&state, false), "Drover: Offline · 1 needs you · 2 lanes");
    assert_eq!(tooltip(&BoardState::default(), false), "Drover: Offline");
}

#[test]
fn only_a_live_board_has_a_status_without_words() {
    let mut state = busy_board(0, 1);
    let status = |state: &BoardState, fresh, now| Popover::project(state, fresh, now).status;
    let worded = |tone, words: &str| Status {
        tone,
        spoken: words.to_owned(),
        words: Some(words.to_owned()),
    };
    let live = status(&state, true, NOW);
    assert_eq!((live.tone, live.spoken.as_str(), live.words), (Tone::Ok, "Live", None));
    assert_eq!(
        status(&state, false, NOW + 300),
        worded(Tone::Muted, "Out of date · 5m ago")
    );
    state.connection = ConnectionState::Offline;
    assert_eq!(status(&state, false, NOW + 300), worded(Tone::Bad, "Offline · 5m ago"));
    assert_eq!(panel(&state).lanes.len(), 1);

    let mut empty = BoardState {
        connection: ConnectionState::Connecting,
        ..BoardState::default()
    };
    assert_eq!(status(&empty, false, NOW), worded(Tone::Muted, "Loading"));
    empty.connection = ConnectionState::Offline;
    assert_eq!(status(&empty, false, NOW), worded(Tone::Bad, "Offline"));
}

#[test]
fn a_row_has_the_pet_the_title_and_the_stage_of_its_lane() {
    let lane = |n: u64, role: &str, acp: Value| json!({"name": format!("l{n}"), "repo": "drover-ui", "issue": n, "state": "running", "role": role, "acp": acp});
    let state = board(json!({
        "fetched_at": NOW,
        "queue": [
            {"repo": "drover-ui", "issue": 2, "stage": "checking", "waiting": "checks running"},
            {"repo": "drover-ui", "issue": 3, "stage": "checking"}
        ],
        "issues": [{"repo": "drover-ui", "number": 1, "title": "Short panel", "state": "open"}],
        "lanes": [
            lane(1, "impl", json!("antigravity-acp")), lane(4, "fix", json!("claude")), lane(5, "review", Value::Null),
            {"name": "gone", "repo": "drover-ui", "issue": 9, "state": "done"}
        ]
    }));
    let model = panel(&state);
    let rows: Vec<_> = model
        .lanes
        .iter()
        .map(|row| {
            let pet = row.pet.as_ref().map(|pet| pet.picture.id.as_str());
            (
                row.reference.as_str(),
                row.title.as_str(),
                row.signal.icon,
                row.signal.tone,
                pet,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("drover-ui#1", "Short panel", Icon::Code, Tone::Blue, Some("drop")),
            ("drover-ui#4", "", Icon::Fix, Tone::Pink, Some("horse")),
            ("drover-ui#5", "", Icon::Review, Tone::Purple, None),
        ]
    );
    let spoken: Vec<_> = model.lanes.iter().map(super::menubar::LaneLine::spoken).collect();
    assert_eq!(
        spoken,
        [
            "drover-ui#1, Short panel, Building",
            "drover-ui#4, Fixing",
            "drover-ui#5, In review"
        ]
    );
    assert_eq!(model.lanes_label.as_deref(), Some("3 lanes"));
    assert_eq!(
        model.checks(),
        Some((Icon::Setup, Tone::Cyan, "1 check running".to_owned()))
    );
    assert_eq!(model.pictures().count(), 2);
    assert_eq!(panel(&busy_board(0, 1)).checks(), None);
}

#[test]
fn a_long_list_ends_with_how_many_more() {
    let rows = |count| {
        let model = panel(&busy_board(0, count));
        (
            model.lanes_label.unwrap_or_default(),
            model.lanes.len(),
            model.more_lanes,
        )
    };
    assert_eq!(rows(0), ("No lanes working".to_owned(), 0, 0));
    assert_eq!(rows(1), ("1 lane".to_owned(), 1, 0));
    assert_eq!(rows(5), ("5 lanes".to_owned(), 5, 0));
    assert_eq!(rows(7), ("7 lanes".to_owned(), 5, 2));
    assert_eq!(rows(20), ("20 lanes".to_owned(), 5, 15));
    assert_eq!(panel(&BoardState::default()).lanes_label, None);
}

#[test]
fn each_question_gets_a_card() {
    let model = panel(&busy_board(2, 0));
    let cards: Vec<_> = model
        .needs
        .iter()
        .map(|card| {
            (
                card.ask_id(),
                card.reference.as_str(),
                card.text.as_str(),
                card.age.as_str(),
            )
        })
        .collect();
    assert_eq!(
        cards,
        [
            (Some("ask-0"), "drover-ui#7", "Ship it?", "2m"),
            (Some("ask-1"), "drover-ui#7", "Ship it?", "2m"),
        ]
    );
    assert_eq!(
        model.needs.first().map(super::menubar::NeedCard::spoken).as_deref(),
        Some("drover-ui#7, needs you, Ship it?")
    );
    let many = panel(&busy_board(9, 9));
    assert_eq!((many.needs.len(), many.more_needs), (3, 6));
}

#[test]
fn a_card_does_not_repeat_its_reference() {
    let text = |title: &str| {
        let item = json!([{"id": "ask:q1", "kind": "ask", "repo": "atlas", "issue": 4, "title": title}]);
        panel(&needing(&item))
            .needs
            .first()
            .map_or_default(|card| card.text.clone())
    };
    assert_eq!(text("atlas#4 spike finished: read it"), "Spike finished: read it");
    assert_eq!(text("atlas#4: état"), "État");
    assert_eq!(text("atlas#41 is next"), "atlas#41 is next");
    assert_eq!(text("## **ship it?**"), "ship it?");
    assert_eq!(text("atlas#4"), "Needs you");
    assert_eq!(text("**"), "Needs you");
}

#[test]
fn the_disk_shows_only_while_it_stops_lanes() {
    let warning = json!({"seq": 1, "ts": NOW, "repo": "drover", "kind": "disk-warning",
        "data": {"available_bytes": 67_747_520_512_u64, "used_pct": 86, "threshold_pct": 85}});
    let mut state = busy_board(0, 1);
    state.snapshot.events = vec![serde_json::from_value(warning).expect("event")];
    let quiet = panel(&state);
    assert_eq!((quiet.needs.len(), quiet.notes.len()), (0, 0));
    assert_eq!(badge(&state, true).title(), None);

    let full = needing(&json!([
        {"id": "stuck-lane:disk", "kind": "stuck-lane", "repo": "*", "title": "The disk is too full to start lanes"}
    ]));
    let model = panel(&full);
    let [card] = model.needs.as_slice() else {
        panic!("one card for the disk");
    };
    assert_eq!(
        (card.text.as_str(), &card.opens, card.ask_id()),
        ("The disk is too full to start lanes", &Opens::Nothing, None)
    );
}

#[test]
fn a_source_that_could_not_be_read_is_named() {
    let mut state = busy_board(0, 0);
    state.snapshot.needs_you = serde_json::from_value(json!({
        "ok": false, "items": [], "unreadable": [{"source": "asks", "detail": "busy"}]
    }))
    .expect("needs");
    assert_eq!(panel(&state).notes, ["Could not read questions"]);
    assert_eq!(badge(&state, true).tooltip, "Drover: Check incomplete");
}

#[test]
fn quota_is_low_under_fifteen_percent() {
    let group = |provider: &str, state: &str, left: u32| json!({"provider": provider, "active": "a", "accounts": [{"name": "a", "state": state, "left_pct": left}]});
    let state = board(json!({"fetched_at": NOW, "status": {"accounts": [
        group("claude", "signed_in", 78), group("codex", "signed_in", 0), group("antigravity-acp", "signed_in", 15),
        group("gemini", "signed_in", 14), group("other", "signed_out", 50)
    ]}}));
    let model = panel(&state);
    let bars: Vec<_> = model
        .quotas
        .iter()
        .map(|q| (q.provider.as_str(), q.left_pct, q.low()))
        .collect();
    assert_eq!(
        bars,
        [
            ("claude", 78, false),
            ("codex", 0, true),
            ("antigravity", 15, false),
            ("gemini", 14, true)
        ]
    );
    assert_eq!(panel(&busy_board(0, 1)).quotas, []);
}

#[test]
fn the_window_is_as_tall_as_its_content() {
    let height = |state: &BoardState| panel(state).height(false);
    let near = |have: f32, want: f32| assert!((have - want).abs() < 0.01, "{have} is not {want}");
    near(height(&BoardState::default()), 104.0);
    near(height(&busy_board(0, 0)), 139.0);
    near(height(&busy_board(0, 1)), 182.0);
    near(height(&busy_board(0, 20)), 367.0);
    near(height(&busy_board(2, 1)), 354.0);
    near(height(&busy_board(9, 0)), 425.0);

    let groups = |count: usize| {
        let group = json!({"provider": "claude", "accounts": [{"name": "a", "state": "signed_in", "left_pct": 80}]});
        board(json!({"fetched_at": NOW, "status": {"accounts": vec![group; count]}}))
    };
    near(height(&groups(3)), 224.0);
    near(height(&groups(4)), 262.5);

    near(menu_height(), 115.0);
    let short = panel(&busy_board(0, 0));
    near(short.height(true), MENU_TOP + menu_height() + MENU_PAD * 2.0);
    let tall = panel(&busy_board(3, 5));
    near(tall.height(true), tall.height(false));
}

#[test]
fn every_command_has_one_place_and_a_key_reaches_it() {
    let placed: Vec<_> = Command::HEADER
        .into_iter()
        .chain(Command::MENU)
        .chain([Command::FOOTER])
        .map(Command::label)
        .collect();
    assert_eq!(
        placed,
        [
            "Refresh",
            "More",
            "Launch at login",
            "Hide Dock icon when closed",
            "Quit Drover",
            "Open Drover"
        ]
    );
    for (key, shift, wanted) in [
        ("tab", false, Some(MenuKey::Next)),
        ("down", false, Some(MenuKey::Next)),
        ("tab", true, Some(MenuKey::Previous)),
        ("up", false, Some(MenuKey::Previous)),
        ("escape", false, Some(MenuKey::Dismiss)),
        ("enter", false, None),
        ("space", false, None),
        ("q", false, None),
    ] {
        assert_eq!(menu_key(key, shift), wanted, "{key}");
    }
}

#[test]
fn menu_bar_clicks_toggle_and_absorb_the_dismissing_click() {
    let at = Duration::from_millis;
    let mut toggle = PopoverToggle::default();
    assert_eq!(toggle.click(at(0)), ToggleAction::Open);
    assert!(toggle.is_open());
    assert_eq!(toggle.click(at(10)), ToggleAction::Close);
    toggle.closed();
    assert_eq!(toggle.click(at(20)), ToggleAction::Open);

    toggle.focus_lost(at(1000));
    assert!(!toggle.is_open());
    assert_eq!(toggle.click(at(1100)), ToggleAction::Ignore);
    assert_eq!(toggle.click(at(1150)), ToggleAction::Open);

    toggle.focus_lost(at(2000));
    assert_eq!(toggle.click(at(2250)), ToggleAction::Open);
    toggle.closed();
    toggle.focus_lost(at(3000));
    assert_eq!(toggle.click(at(3001)), ToggleAction::Open);
}

#[test]
fn closing_the_window_keeps_the_menu_bar_alive() {
    assert!(!quits_after_close(0, true));
    assert!(quits_after_close(0, false));
    assert!(!quits_after_close(1, false));
    assert!(dock_hidden(true, false, true));
    assert!(!dock_hidden(true, true, true));
    assert!(!dock_hidden(true, false, false));
    assert!(!dock_hidden(false, false, true));
}

#[test]
fn popover_stays_on_the_clicked_screen() {
    let anchor = |center_x| Anchor {
        center_x,
        bottom_y: 30.0,
        screen_left: 1920.0,
        screen_right: 3840.0,
        screen_bottom: 720.0,
    };
    let width = f64::from(POPOVER_WIDTH);
    assert_eq!(anchor(2800.0).popover_origin(), (2800.0 - width / 2.0, 34.0));
    assert_eq!(anchor(3830.0).popover_origin(), (3840.0 - width - 8.0, 34.0));
    assert_eq!(anchor(1930.0).popover_origin(), (1928.0, 34.0));
    assert!((anchor(2800.0).max_height() - 678.0).abs() < f64::EPSILON);
    let tiny = Anchor {
        screen_bottom: 0.0,
        ..anchor(2800.0)
    };
    assert!((tiny.max_height() - 46.0).abs() < f64::EPSILON);
}

#[test]
fn status_image_is_black_with_source_alpha() {
    assert_eq!(
        template_rgba(&[9, 8, 7, 200, 1, 2, 3, 0], false),
        [0, 0, 0, 200, 0, 0, 0, 0]
    );
    assert_eq!(template_rgba(&[9, 8, 7, 200], true), [0, 0, 0, 100]);
}

#[cfg(all(target_os = "macos", feature = "gui"))]
#[test]
fn status_image_keeps_the_horse_clear_at_18_px() {
    let svg = include_bytes!("../../../../assets/logo/drover-menubar.svg");
    let image = SvgRenderer::new(Arc::new(()))
        .render_single_frame(svg, 0.25)
        .expect("render");
    assert_eq!(image.size(0).map(|edge| edge.0), size(18, 18));
    let alpha: Vec<u8> = template_rgba(image.as_bytes(0).expect("pixels"), false)
        .into_iter()
        .skip(3)
        .step_by(4)
        .collect();
    let at = |x: usize, y: usize| alpha.get(y * 18 + x).copied().expect("inside the image");
    for (part, x, y) in [("left ear", 4, 2), ("right ear", 13, 2), ("face", 9, 8)] {
        assert!(at(x, y) > 200, "{part} is solid: {}", at(x, y));
    }
    for (part, x, y) in [
        ("left eye", 5, 9),
        ("right eye", 12, 9),
        ("nose", 9, 14),
        ("corner", 0, 0),
    ] {
        assert!(at(x, y) < 90, "{part} is open: {}", at(x, y));
    }
}

fn ui_with_asks() -> UiState {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.board = busy_board(3, 1);
    ui
}

#[test]
fn menu_bar_ask_opens_first_in_requests() {
    let mut ui = ui_with_asks();
    ui.snooze_ask("ask-2", NOW);
    assert!(ui.open_ask("ask-2"));
    assert_eq!(ui.sheet, Some(ActiveSheet::Requests));
    assert!(!ui.is_ask_snoozed("ask-2", NOW));
    let order = |ui: &UiState| -> Vec<String> { ui.asks_in_view_order().iter().map(|a| a.id.clone()).collect() };
    assert_eq!(order(&ui), ["ask-2", "ask-0", "ask-1"]);

    ui.open_sheet(ActiveSheet::Requests);
    assert_eq!(ui.focused_ask, None);
    assert_eq!(order(&ui), ["ask-0", "ask-1", "ask-2"]);

    assert!(ui.open_ask("missing"));
    assert_eq!(ui.focused_ask, None);
    assert!(ui.toast.current().is_some_and(|t| t.text.contains("already answered")));
}

#[test]
fn menu_bar_navigation_never_drops_unsaved_edits() {
    let mut ui = ui_with_asks();
    ui.open_sheet(ActiveSheet::NewIssue(NewIssueState {
        title: "Draft".to_owned(),
        ..NewIssueState::default()
    }));
    let draft = ui.sheet.clone();
    assert!(!ui.open_ask("ask-0"));
    ui.open_from_menu_bar(Tab::Lanes);
    assert_eq!(ui.sheet, draft);
    assert_eq!(ui.prefs.tab, Tab::Fleet);
    assert!(ui.toast.current().is_some());

    ui.sheet = None;
    ui.sheet_parents = draft.map(|sheet| (1, sheet)).into_iter().collect();
    ui.sheet = Some(ActiveSheet::Jobs);
    assert!(!ui.yields_to_menu_bar());

    ui.sheet_parents.clear();
    ui.open_from_menu_bar(Tab::Lanes);
    assert_eq!((ui.sheet.is_none(), ui.prefs.tab), (true, Tab::Lanes));
}

#[test]
fn login_item_round_trips_and_rejects_temporary_bundles() {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!("drover-login-item-{}-{seq}", std::process::id()));
    let bundle = Path::new("/Applications/R&D/Drover.app");
    let item = LoginItem::new(&home, bundle).expect("installed bundle");
    assert!(!item.is_enabled());
    item.set_enabled(false).expect("disabling twice is fine");
    item.set_enabled(true).expect("enable");
    assert!(item.is_enabled());
    let plist = home.join("Library/LaunchAgents/com.jirathip.drover.desktop.login.plist");
    let text = std::fs::read_to_string(&plist).expect("plist");
    assert!(text.contains("<string>/Applications/R&amp;D/Drover.app</string>"));

    let moved = LoginItem::new(&home, Path::new("/Applications/Drover.app")).expect("moved bundle");
    assert!(!moved.is_enabled());
    item.set_enabled(false).expect("disable");
    assert!(!item.is_enabled() && !plist.exists());
    drop(std::fs::remove_dir_all(&home));

    for rejected in [
        "/Volumes/Drover/Drover.app",
        "/private/var/folders/x/AppTranslocation/1/d/Drover.app",
        "Drover.app",
    ] {
        assert_eq!(LoginItem::new(&home, Path::new(rejected)), None, "{rejected}");
    }
    assert_eq!(LoginItem::new(Path::new(""), bundle), None);
}

#[test]
fn hide_dock_preference_persists() {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("drover-dock-pref-{}-{seq}.json", std::process::id()));
    assert!(!Prefs::default().hide_dock_when_closed);
    let prefs = Prefs {
        hide_dock_when_closed: true,
        ..Prefs::default()
    };
    save_prefs(&path, &prefs).expect("save");
    assert_eq!(load_prefs_checked(&path).prefs, prefs);
    drop(std::fs::remove_file(&path));
}
