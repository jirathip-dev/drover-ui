use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use drover_client::{AskRecord, BoardState, ConnectionState, EventRecord};
use gpui::{SvgRenderer, size};
use serde_json::{Value, json};

use crate::model::config::{LaunchOverrides, Prefs, Tab, load_prefs_checked, save_prefs};
use crate::model::controller::{ActiveSheet, NewIssueState, UiState};
use crate::model::fmt::Tone;
use crate::model::login_item::LoginItem;
use crate::model::menubar::{
    Anchor, Badge, BadgeLevel, DiskReading, POPOVER_WIDTH, Popover, PopoverToggle, ToggleAction, disk_reading,
    dock_hidden, fmt_gb, health_alerts, quits_after_close, template_rgba,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

const NOW: i64 = 1_700_000_000;

fn event(seq: i64, ts: i64, kind: &str, data: Value) -> EventRecord {
    let mut ev: EventRecord =
        serde_json::from_value(json!({"seq": seq, "ts": ts, "repo": "drover", "kind": kind})).expect("event");
    ev.data = data;
    ev
}

fn disk_warning(seq: i64, ts: i64) -> EventRecord {
    let data = json!({"available_bytes": 67_747_520_512_u64, "used_pct": 86, "threshold_pct": 85});
    event(seq, ts, "disk-warning", data)
}

fn housekeep(seq: i64, ts: i64) -> EventRecord {
    event(seq, ts, "housekeep", json!({"outcome": "busy"}))
}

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

#[test]
fn badge_priority_is_offline_alert_asks_lanes_idle() {
    let mut state = busy_board(3, 2);
    state.snapshot.events = vec![disk_warning(1, NOW)];
    state.connection = ConnectionState::Offline;
    let level = |state: &BoardState| Badge::project(state, true).level;
    assert_eq!(level(&state), BadgeLevel::Offline);
    state.connection = ConnectionState::Disconnected;
    assert_eq!(level(&state), BadgeLevel::Offline);
    state.connection = ConnectionState::Live;
    assert_eq!(level(&state), BadgeLevel::Alert);
    state.snapshot.events.clear();
    assert_eq!(level(&state), BadgeLevel::Asks);
    state.snapshot.asks = vec![ask("done", "answered")];
    assert_eq!(level(&state), BadgeLevel::Lanes);
    state.snapshot.lanes.clear();
    assert_eq!(level(&state), BadgeLevel::Idle);
}

#[test]
fn badge_text_keeps_the_ask_count_beside_an_alert() {
    let badge = |level, asks| Badge {
        level,
        asks,
        tooltip: String::new(),
    };
    assert_eq!(badge(BadgeLevel::Offline, 3).title().as_deref(), Some("×"));
    assert_eq!(badge(BadgeLevel::Alert, 0).title().as_deref(), Some("!"));
    assert_eq!(badge(BadgeLevel::Alert, 3).title().as_deref(), Some("! 3"));
    assert_eq!(badge(BadgeLevel::Asks, 99).title().as_deref(), Some("99"));
    assert_eq!(badge(BadgeLevel::Asks, 100).title().as_deref(), Some("99+"));
    assert_eq!(badge(BadgeLevel::Lanes, 0).title(), None);
    assert_eq!(badge(BadgeLevel::Idle, 0).title(), None);
    assert!(badge(BadgeLevel::Offline, 0).dimmed());
    assert!(!badge(BadgeLevel::Alert, 0).dimmed());
}

#[test]
fn badge_tooltip_names_every_signal() {
    let mut state = busy_board(1, 2);
    assert_eq!(
        Badge::project(&state, true).tooltip,
        "Drover: 1 open ask · 2 active lanes"
    );
    state.snapshot.events = vec![disk_warning(1, NOW)];
    assert_eq!(
        Badge::project(&state, true).tooltip,
        "Drover: Disk 86% full, 67 GB free · 1 open ask · 2 active lanes"
    );
    state.connection = ConnectionState::Offline;
    assert_eq!(
        Badge::project(&state, false).tooltip,
        "Drover: Offline · 1 open ask · 2 active lanes"
    );
    assert_eq!(Badge::project(&busy_board(0, 0), true).tooltip, "Drover: Idle");
}

#[test]
fn degraded_feed_and_failed_backup_raise_alerts() {
    let mut state = busy_board(0, 0);
    assert_eq!(health_alerts(&state, true), Vec::<String>::new());
    assert_eq!(health_alerts(&state, false), ["Fleet data is out of date"]);
    state.connection = ConnectionState::Reconnecting;
    assert_eq!(health_alerts(&state, false), ["Reconnecting"]);
    state.connection = ConnectionState::Connecting;
    assert_eq!(health_alerts(&state, false), Vec::<String>::new());

    let backed = |state: &str| {
        board(json!({"fetched_at": NOW, "status": {"host": {"name": "mini"}, "backup": {"state": state}}}))
    };
    assert_eq!(health_alerts(&backed("failing"), true), ["Backup failing"]);
    assert_eq!(health_alerts(&backed("streaming"), true), Vec::<String>::new());
    assert_eq!(health_alerts(&board(json!({})), false), Vec::<String>::new());
}

#[test]
fn disk_warning_clears_only_after_a_later_clean_pass() {
    let low = DiskReading::Low {
        free_bytes: 67_747_520_512,
        used_pct: 86,
    };
    assert_eq!(disk_reading(&[]), DiskReading::Unknown);
    assert_eq!(disk_reading(&[disk_warning(5, NOW), housekeep(6, NOW)]), low);
    assert_eq!(disk_reading(&[housekeep(6, NOW + 60), disk_warning(5, NOW)]), low);
    assert_eq!(
        disk_reading(&[housekeep(9, NOW + 600), housekeep(6, NOW), disk_warning(5, NOW)]),
        DiskReading::Healthy
    );
    assert_eq!(
        disk_reading(&[disk_warning(12, NOW + 1200), housekeep(9, NOW + 600)]),
        low
    );
    assert_eq!(disk_reading(&[housekeep(6, NOW)]), DiskReading::Unknown);
    assert_eq!(
        disk_reading(&[event(4, NOW, "queued", json!({})), housekeep(6, NOW)]),
        DiskReading::Healthy
    );
    assert_eq!(
        disk_reading(&[event(4, NOW, "disk-warning", json!({}))]),
        DiskReading::Unknown
    );
    assert_eq!(fmt_gb(999_999_999), "0 GB");
}

#[test]
fn popover_projects_counts_quota_and_rows() {
    let mut state = board(json!({
        "fetched_at": NOW,
        "status": {
            "heavy": {"active": 1, "max": 2, "holders": [{"repo": "drover-ui", "issue": 2, "lane": "x", "role": "check"}]},
            "accounts": [
                {"provider": "claude", "active": "work", "accounts": [{"name": "work", "state": "signed_in", "left_pct": 80}]},
                {"provider": "antigravity-acp", "active": "a", "accounts": [{"name": "a", "state": "signed_in", "left_pct": 9}]},
                {"provider": "codex", "accounts": [{"name": "b", "state": "signed_out", "left_pct": 50}]}
            ]
        },
        "queue": [
            {"repo": "drover-ui", "issue": 2, "stage": "checking"},
            {"repo": "drover-ui", "issue": 3, "stage": "checking"}
        ],
        "lanes": [
            {"name": "live", "repo": "drover-ui", "issue": 1, "state": "running"},
            {"name": "gone", "repo": "drover-ui", "issue": 9, "state": "done"}
        ]
    }));
    state.snapshot.asks = vec![ask("a", "open"), ask("b", "answered")];
    state.snapshot.events = vec![disk_warning(1, NOW)];
    let model = Popover::project(&state, true, NOW);
    let counts: Vec<_> = model
        .stats
        .iter()
        .map(|s| (s.label.as_str(), s.value.as_str(), s.tone))
        .collect();
    assert_eq!(
        counts,
        [
            ("Active lanes", "1", Tone::Ok),
            ("Checking", "1", Tone::Purple),
            ("Open asks", "1", Tone::Warn),
            ("Free disk", "67 GB", Tone::Warn),
        ]
    );
    let quotas: Vec<_> = model
        .quotas
        .iter()
        .map(|s| (s.label.as_str(), s.value.as_str(), s.tone))
        .collect();
    assert_eq!(quotas, [("claude", "80%", Tone::Ok), ("antigravity", "9%", Tone::Bad)]);
    assert_eq!(model.status, ("Live".to_owned(), Tone::Ok));
    let [row] = model.asks.as_slice() else {
        panic!("one open ask");
    };
    assert_eq!(
        (
            row.id.as_str(),
            row.target.as_str(),
            row.question.as_str(),
            row.age.as_str()
        ),
        ("a", "drover-ui#7", "Ship it?", "2m")
    );
    let [lane] = model.lanes.as_slice() else {
        panic!("one live lane");
    };
    assert_eq!(lane.name, "live");
    assert!(lane.title.contains("drover-ui#1"), "{}", lane.title);
}

#[test]
fn popover_caps_lists_and_sizes_to_content() {
    let empty = Popover::project(&busy_board(0, 0), true, NOW);
    let full = Popover::project(&busy_board(9, 9), true, NOW);
    assert_eq!((full.asks.len(), full.more_asks), (3, 6));
    assert_eq!((full.lanes.len(), full.more_lanes), (5, 4));
    assert_eq!((empty.more_asks, empty.more_lanes), (0, 0));
    assert!((empty.height() - 377.0).abs() < f32::EPSILON, "{}", empty.height());
    assert!((full.height() - 671.0).abs() < f32::EPSILON, "{}", full.height());

    let mut offline = busy_board(1, 0);
    offline.connection = ConnectionState::Offline;
    assert_eq!(
        Popover::project(&offline, false, NOW).status,
        ("Offline, last known state".to_owned(), Tone::Bad)
    );
    offline.snapshot.fetched_at = 0;
    assert_eq!(Popover::project(&offline, false, NOW).status.0, "Offline");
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
    assert!((tiny.max_height() - 44.0).abs() < f64::EPSILON);
}

#[test]
fn status_image_is_black_with_source_alpha() {
    assert_eq!(
        template_rgba(&[9, 8, 7, 200, 1, 2, 3, 0], false),
        [0, 0, 0, 200, 0, 0, 0, 0]
    );
    assert_eq!(template_rgba(&[9, 8, 7, 200], true), [0, 0, 0, 100]);
}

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

    ui.open_requests();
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
    ui.open_requests();
    ui.open_lanes();
    assert_eq!(ui.sheet, draft);
    assert_eq!(ui.prefs.tab, Tab::Queue);
    assert!(ui.toast.current().is_some());

    ui.sheet = None;
    ui.sheet_parents = draft.map(|sheet| (1, sheet)).into_iter().collect();
    ui.sheet = Some(ActiveSheet::Jobs);
    assert!(!ui.yields_to_menu_bar());

    ui.sheet_parents.clear();
    ui.open_lanes();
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
