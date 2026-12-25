use std::time::Duration;

use drover_client::{BoardState, ConnectionState};
use drover_presentation::events::EventScope;

use crate::model::backend::BackendEvent;
use crate::model::config::{LaunchOverrides, Prefs};
use crate::model::controller::{ActiveSheet, OlderEventsResponse, ToastPlace, UiState};
use crate::model::fmt::Tone;

struct Desk {
    ui: UiState,
    now: Duration,
    timer: Option<(Duration, u64)>,
}

impl Desk {
    fn new() -> Self {
        Self {
            ui: UiState::new(Prefs::default(), LaunchOverrides::default(), None),
            now: Duration::ZERO,
            timer: None,
        }
    }

    fn notify(&mut self) {
        if let Some((id, timeout)) = self.ui.next_toast_timer() {
            self.timer = Some((self.now + timeout, id));
        }
    }

    fn show(&mut self, text: &str, tone: Tone) {
        self.ui.show_toast(text, tone);
        self.notify();
    }

    fn apply(&mut self, event: BackendEvent) {
        self.ui.apply_backend_event(event);
        self.notify();
    }

    fn advance(&mut self, millis: u64) {
        self.now += Duration::from_millis(millis);
        if let Some((_, id)) = self.timer.take_if(|(due, _)| *due <= self.now) {
            self.ui.toast.expire(id);
        }
    }

    fn text(&self) -> Option<&str> {
        self.ui.toast.current().map(|toast| toast.text.as_str())
    }
}

fn board(connection: ConnectionState, last_error: Option<&str>) -> BackendEvent {
    BackendEvent::BoardUpdated(Box::new(BoardState {
        connection,
        last_error: last_error.map(str::to_owned),
        ..BoardState::default()
    }))
}

fn failed_older_events() -> BackendEvent {
    BackendEvent::OlderEventsLoaded(OlderEventsResponse {
        scope: EventScope::default(),
        before_seq: 9,
        history_gen: 0,
        stale: false,
        exhausted: false,
        cap_reached: false,
        next_fallback_limit: None,
        cursor: None,
        reached: None,
        page: Vec::new(),
        failed: Some("connection refused".to_owned()),
    })
}

#[test]
fn a_toast_dismisses_itself_after_the_timeout_for_its_tone() {
    for (tone, millis) in [
        (Tone::Ok, 4_000),
        (Tone::Muted, 4_000),
        (Tone::Need, 7_000),
        (Tone::Bad, 7_000),
    ] {
        let mut desk = Desk::new();
        desk.show("Saved", tone);
        desk.advance(millis - 1);
        assert_eq!(desk.text(), Some("Saved"), "{tone:?}");
        desk.advance(1);
        assert_eq!(desk.text(), None, "{tone:?}");
    }
}

#[test]
fn a_second_toast_stays_for_its_full_time_even_with_the_same_text() {
    for second in ["Copied", "Saved"] {
        let mut desk = Desk::new();
        desk.show("Copied", Tone::Ok);
        desk.advance(3_000);
        desk.show(second, Tone::Ok);
        desk.advance(3_999);
        assert_eq!(desk.text(), Some(second));
        desk.advance(1);
        assert_eq!(desk.text(), None);
    }
}

#[test]
fn redrawing_does_not_extend_a_toast() {
    let mut desk = Desk::new();
    desk.show("Copied", Tone::Ok);
    desk.advance(3_000);
    desk.notify();
    desk.advance(1_000);
    assert_eq!(desk.text(), None);
}

#[test]
fn a_sheet_toast_dismisses_itself_too() {
    let mut desk = Desk::new();
    desk.ui.open_sheet(ActiveSheet::Requests);
    desk.show("answered", Tone::Ok);
    assert!(desk.ui.toast_at(ToastPlace::Sheet).is_some());
    desk.advance(4_000);
    assert_eq!(desk.ui.toast_at(ToastPlace::Sheet), None);
}

#[test]
fn a_live_refresh_clears_failed_reads_and_keeps_other_messages() {
    for failure in [
        failed_older_events(),
        BackendEvent::SetupRefreshed {
            sheet_id: None,
            applied: true,
            result: Err("connection refused".to_owned()),
        },
    ] {
        let mut desk = Desk::new();
        assert!(desk.ui.begin_load_older_events(9));
        desk.apply(failure);
        assert!(desk.text().is_some_and(|text| text.contains("connection refused")));
        desk.apply(board(ConnectionState::Reconnecting, None));
        desk.apply(board(ConnectionState::Live, Some("connection refused")));
        assert!(desk.text().is_some());
        desk.apply(board(ConnectionState::Live, None));
        assert_eq!(desk.text(), None);
    }
    let mut desk = Desk::new();
    desk.show("park failed: atlas#7 is held", Tone::Bad);
    desk.apply(board(ConnectionState::Live, None));
    assert_eq!(desk.text(), Some("park failed: atlas#7 is held"));
}

#[test]
fn reconnected_stays_for_its_full_time_after_replacing_an_old_failure() {
    let mut desk = Desk::new();
    assert!(desk.ui.begin_load_older_events(9));
    desk.apply(failed_older_events());
    desk.advance(6_000);
    desk.ui
        .apply_settings_reconnect("http://host-a:7780".to_owned(), String::new(), None, 2);
    desk.notify();
    desk.apply(board(ConnectionState::Live, None));
    desk.advance(3_999);
    assert_eq!(desk.text(), Some("reconnected"));
    desk.advance(1);
    assert_eq!(desk.text(), None);
}

#[test]
fn a_toast_carried_over_a_reconnect_keeps_its_first_timer() {
    let mut desk = Desk::new();
    desk.show("Copied", Tone::Ok);
    desk.advance(3_000);
    desk.ui.on_reconnect(2);
    desk.notify();
    assert_eq!(desk.text(), Some("Copied"));
    desk.advance(1_000);
    assert_eq!(desk.text(), None);
}

#[test]
fn dismissing_clears_at_once_and_leaves_the_next_toast_alone() {
    let mut desk = Desk::new();
    desk.show("Copied", Tone::Ok);
    desk.advance(3_000);
    assert!(desk.ui.toast.dismiss());
    assert_eq!(desk.text(), None);
    desk.show("Copied", Tone::Ok);
    desk.advance(3_999);
    assert_eq!(desk.text(), Some("Copied"));
}
