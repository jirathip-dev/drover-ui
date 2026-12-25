use std::time::Duration;

use drover_protocol::{BoardState, ConnectionState};

use crate::Tone;

/// Why a toast is on screen, which decides whether a recovered board makes it stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastCause {
    Notice,
    BoardRead,
}

impl ToastCause {
    /// Whether a board that is live, fresh and error-free makes this toast stale.
    #[must_use]
    pub const fn clears_on_recovery(self, live: bool, stale: bool, failed: bool) -> bool {
        matches!(self, Self::BoardRead) && live && !stale && !failed
    }
}

/// How long a toast of `tone` stays before it dismisses itself.
#[must_use]
pub const fn toast_timeout(tone: Tone) -> Duration {
    match tone {
        Tone::Need | Tone::Bad => Duration::from_secs(7),
        _ => Duration::from_secs(4),
    }
}

/// One shown toast. `id` differs for every toast, even when the text repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub id: u64,
    pub text: String,
    pub tone: Tone,
    pub cause: ToastCause,
}

impl Toast {
    /// How long this toast stays before it dismisses itself.
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        toast_timeout(self.tone)
    }
}

/// The single toast a client shows. A newer toast replaces the older one and outlives its timer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToastSlot {
    current: Option<Toast>,
    last_id: u64,
}

impl ToastSlot {
    /// Shows a toast and returns the id its timer must pass to [`Self::expire`].
    pub fn show(&mut self, text: impl Into<String>, tone: Tone, cause: ToastCause) -> u64 {
        self.last_id = self.last_id.wrapping_add(1);
        self.current = Some(Toast {
            id: self.last_id,
            text: text.into(),
            tone,
            cause,
        });
        self.last_id
    }

    #[must_use]
    pub const fn current(&self) -> Option<&Toast> {
        self.current.as_ref()
    }

    /// Dismisses whatever is shown and reports whether anything was.
    pub fn dismiss(&mut self) -> bool {
        self.current.take().is_some()
    }

    /// Dismisses toast `id` when its time is up, leaving any newer toast alone.
    pub fn expire(&mut self, id: u64) -> bool {
        self.current.take_if(|toast| toast.id == id).is_some()
    }

    /// Clears a failed board read once `board` has recovered.
    pub fn recover(&mut self, board: &BoardState) -> bool {
        let live = board.connection == ConnectionState::Live;
        let failed = board.last_error.is_some();
        self.current
            .take_if(|toast| toast.cause.clears_on_recovery(live, board.stale, failed))
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(connection: ConnectionState, stale: bool, last_error: Option<&str>) -> BoardState {
        BoardState {
            connection,
            stale,
            last_error: last_error.map(str::to_owned),
            ..BoardState::default()
        }
    }

    #[test]
    fn problems_stay_longer_than_confirmations() {
        for tone in [
            Tone::Ok,
            Tone::Muted,
            Tone::Accent,
            Tone::Blue,
            Tone::Pink,
            Tone::Purple,
            Tone::Cyan,
        ] {
            assert_eq!(toast_timeout(tone), Duration::from_secs(4), "{tone:?}");
        }
        for tone in [Tone::Need, Tone::Bad] {
            assert_eq!(toast_timeout(tone), Duration::from_secs(7), "{tone:?}");
        }
    }

    #[test]
    fn an_older_timer_never_dismisses_a_newer_toast_with_the_same_text() {
        let mut slot = ToastSlot::default();
        let first = slot.show("Copied", Tone::Ok, ToastCause::Notice);
        let second = slot.show("Copied", Tone::Ok, ToastCause::Notice);
        assert_ne!(first, second);
        assert!(!slot.expire(first));
        assert_eq!(
            slot.current().map(|t| (t.id, t.text.as_str())),
            Some((second, "Copied"))
        );
        assert!(slot.expire(second));
        assert_eq!(slot.current(), None);
        assert!(!slot.expire(second));
    }

    #[test]
    fn dismissing_clears_the_toast_and_its_timer_cannot_hit_the_next_one() {
        let mut slot = ToastSlot::default();
        let first = slot.show("Copied", Tone::Ok, ToastCause::Notice);
        assert!(slot.dismiss());
        assert_eq!(slot.current(), None);
        assert!(!slot.dismiss());
        slot.show("Copied", Tone::Ok, ToastCause::Notice);
        assert!(!slot.expire(first));
        assert!(slot.current().is_some());
    }

    #[test]
    fn only_a_live_fresh_board_clears_a_failed_read() {
        let mut slot = ToastSlot::default();
        slot.show("connection refused", Tone::Bad, ToastCause::BoardRead);
        for down in [
            board(ConnectionState::Reconnecting, false, None),
            board(ConnectionState::Live, true, None),
            board(ConnectionState::Live, false, Some("connection refused")),
        ] {
            assert!(!slot.recover(&down), "{down:?}");
        }
        assert!(slot.recover(&board(ConnectionState::Live, false, None)));
        assert_eq!(slot.current(), None);
    }

    #[test]
    fn recovery_keeps_an_unrelated_message() {
        let mut slot = ToastSlot::default();
        let healthy = board(ConnectionState::Live, false, None);
        for (text, tone) in [("reconnected", Tone::Ok), ("Could not park atlas#7", Tone::Bad)] {
            slot.show(text, tone, ToastCause::Notice);
            assert!(!slot.recover(&healthy));
            assert_eq!(slot.current().map(|t| t.text.as_str()), Some(text));
        }
    }
}
