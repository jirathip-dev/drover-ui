use std::time::Duration;

use drover_client::{BoardState, ConnectionState};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Value, json};

use super::fmt::Tone;
use super::menubar::{
    Anchor, Badge, POPOVER_WIDTH, Popover, PopoverToggle, ToggleAction, dock_hidden, quits_after_close, template_rgba,
};

const NOW: i64 = 1_700_000_000;
const CLICK_WINDOW: u64 = 250;

fn connection() -> impl Strategy<Value = ConnectionState> {
    select(vec![
        ConnectionState::Live,
        ConnectionState::Connecting,
        ConnectionState::Reconnecting,
        ConnectionState::Offline,
        ConnectionState::Disconnected,
    ])
}

fn board() -> impl Strategy<Value = BoardState> {
    let asks = vec(("[#>* -]{0,3}[a-z ]{0,8}", any::<bool>(), 0..400_i64), 0..6);
    let lanes = vec((select(vec!["running", "done", "blocked"]), 1..9_u64), 0..9);
    let windows = vec(0..130_u64, 0..5);
    (asks, lanes, windows, any::<bool>(), connection()).prop_map(|(asks, lanes, windows, paused, connection)| {
        let asks: Vec<Value> = (0..).zip(asks).map(|(n, (question, open, age))| json!({
            "id": format!("ask-{n}"), "repo": "atlas", "issue": n + 1, "question": question,
            "status": if open { "open" } else { "answered" }, "created_at": NOW - age,
        })).collect();
        let lanes: Vec<Value> = (0..).zip(lanes).map(|(n, (state, issue))| json!({
            "name": format!("lane-{n}"), "repo": "atlas", "issue": issue, "state": state, "role": "impl",
        })).collect();
        let accounts: Vec<Value> = (0..).zip(windows).map(|(n, used)| json!({
            "provider": format!("agent-{n}-acp"),
            "accounts": [{ "name": "main", "active": true, "state": "ok", "windows": [{ "label": "5h", "used_pct": used }] }],
        })).collect();
        let status = json!({ "now": NOW, "repos": [{ "name": "atlas", "paused": paused }], "accounts": accounts });
        let snapshot = json!({ "fetched_at": NOW, "asks": asks, "lanes": lanes, "status": status });
        BoardState { connection, snapshot: serde_json::from_value(snapshot).unwrap(), ..BoardState::default() }
    })
}

proptest! {
    #[test]
    fn prop_the_icon_and_the_panel_count_the_same_work(state in board(), fresh in any::<bool>()) {
        let (badge, panel) = (Badge::project(&state, fresh, NOW), Popover::project(&state, fresh, NOW));
        prop_assert_eq!(badge.needs, panel.needs.len() + panel.more_needs);
        prop_assert_eq!(badge.title().is_some(), badge.needs > 0);
        prop_assert!(panel.more_needs == 0 || panel.needs.len() == 3);
        prop_assert_eq!(state.live_lanes().len(), panel.lanes.len() + panel.more_lanes);
        prop_assert!(panel.more_lanes == 0 || panel.lanes.len() == 5);
        prop_assert_eq!(panel.status.words.is_none(), fresh, "only a fresh board may say nothing");
        prop_assert_eq!(badge.dimmed, panel.status.tone == Tone::Bad);
        prop_assert!(!panel.status.spoken.is_empty());
        for need in &panel.needs {
            prop_assert!(!need.text.is_empty() && !need.text.starts_with(['#', '>', '*', '-', ' ']));
            let asked = need.ask_id().filter(|id| state.snapshot.asks.iter().any(|ask| ask.id == *id && ask.is_open()));
            prop_assert!(asked.is_some(), "{:?} opens no open request", need.id);
        }
        prop_assert!(panel.quotas.iter().all(|quota| quota.left_pct <= 100 && !quota.provider.ends_with("-acp")));
    }

    #[test]
    fn prop_a_menu_never_makes_the_panel_shorter(state in board()) {
        let panel = Popover::project(&state, true, NOW);
        prop_assert!(panel.body_height() >= 0.0);
        prop_assert!(panel.height(false) > panel.body_height());
        prop_assert!(panel.height(true) >= panel.height(false));
        let fewer = Popover { lanes: Vec::new(), ..panel.clone() };
        prop_assert!(fewer.height(false) <= panel.height(false));
    }

    #[test]
    fn prop_clicks_and_lost_focus_open_and_close_the_panel_in_turn(trace in vec((0..3_u8, 0..400_u64), 1..40)) {
        let (mut toggle, mut open, mut lost) = (PopoverToggle::default(), false, None);
        let mut now = 0;
        for (act, wait) in trace {
            now += wait;
            let at = Duration::from_millis(now);
            match act {
                0 => {
                    let closing = lost.take().is_some_and(|then| now - then < CLICK_WINDOW);
                    let want = match (open, closing) {
                        (true, _) => ToggleAction::Close,
                        (false, true) => ToggleAction::Ignore,
                        (false, false) => ToggleAction::Open,
                    };
                    prop_assert_eq!(toggle.click(at), want);
                    open = want == ToggleAction::Open;
                }
                1 => {
                    toggle.focus_lost(at);
                    lost = if open { Some(now) } else { lost };
                    open = false;
                }
                _ => {
                    toggle.closed();
                    open = false;
                }
            }
            prop_assert_eq!(toggle.is_open(), open);
        }
    }

    #[test]
    fn prop_the_app_always_keeps_a_way_back(windows in 0..4_usize, hide in any::<bool>(), menu_bar in any::<bool>()) {
        let hidden = dock_hidden(hide, windows > 0, menu_bar);
        prop_assert!(!hidden || (menu_bar && windows == 0));
        prop_assert_eq!(quits_after_close(windows, menu_bar), windows == 0 && !menu_bar);
        prop_assert!(!(hidden && quits_after_close(windows, menu_bar)));
    }

    #[test]
    fn prop_the_panel_stays_on_its_screen(left in -4000..4000_i32, width in 400..4000_i32, at in 0.0..1.0_f64, tall in 100..3000_i32) {
        let (left, width) = (f64::from(left), f64::from(width));
        let anchor = Anchor {
            center_x: left + width * at, bottom_y: 24.0, screen_left: left, screen_right: left + width,
            screen_bottom: f64::from(tall),
        };
        let (x, y) = anchor.popover_origin();
        prop_assert!(x >= left && x + f64::from(POPOVER_WIDTH) <= left + width);
        prop_assert!(y >= anchor.bottom_y && y + anchor.max_height() <= anchor.screen_bottom);
    }

    #[test]
    fn prop_the_status_picture_is_black_and_keeps_its_shape(pixels in vec(any::<[u8; 4]>(), 0..40), dimmed in any::<bool>()) {
        let flat: Vec<u8> = pixels.iter().flatten().copied().collect();
        let image = template_rgba(&flat, dimmed);
        prop_assert_eq!(image.len(), flat.len());
        for (from, to) in pixels.iter().zip(image.chunks(4)) {
            let alpha = if dimmed { from[3] / 2 } else { from[3] };
            prop_assert_eq!(to, [0, 0, 0, alpha]);
        }
    }
}
