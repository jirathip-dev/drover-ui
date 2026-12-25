use drover_presentation::toast::{self, ToastCause};

use crate::models::{FfiConnectionState, FfiTone};

/// Why a toast is on screen, which decides whether a recovered board makes it stale.
pub type FfiToastCause = ToastCause;

#[uniffi::remote(Enum)]
pub enum FfiToastCause {
    Notice,
    BoardRead,
}

/// Milliseconds a toast of `tone` stays before it dismisses itself, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn toast_timeout_ms(tone: FfiTone) -> u64 {
    u64::try_from(toast::toast_timeout(tone.into()).as_millis()).unwrap_or(u64::MAX)
}

/// Whether a board in this state makes a toast with this cause stale, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn toast_clears_on_recovery(
    cause: FfiToastCause,
    connection: FfiConnectionState,
    stale: bool,
    failed: bool,
) -> bool {
    cause.clears_on_recovery(connection == FfiConnectionState::Live, stale, failed)
}

#[cfg(test)]
mod tests {
    use drover_presentation::Tone;

    use super::*;

    #[test]
    fn apple_timeouts_match_the_shared_ones_for_every_tone() {
        for tone in [
            Tone::Ok,
            Tone::Need,
            Tone::Bad,
            Tone::Accent,
            Tone::Blue,
            Tone::Pink,
            Tone::Purple,
            Tone::Cyan,
            Tone::Muted,
        ] {
            assert_eq!(Tone::from(FfiTone::from(tone)), tone);
            let shared = toast::toast_timeout(tone).as_millis();
            assert_eq!(u128::from(toast_timeout_ms(tone.into())), shared, "{tone:?}");
        }
        assert_eq!(toast_timeout_ms(FfiTone::Ok), 4_000);
        assert_eq!(toast_timeout_ms(FfiTone::Bad), 7_000);
    }

    #[test]
    fn apple_clears_only_failed_reads_on_a_live_fresh_board() {
        let live = FfiConnectionState::Live;
        let read = ToastCause::BoardRead;
        assert!(toast_clears_on_recovery(read, live, false, false));
        assert!(!toast_clears_on_recovery(ToastCause::Notice, live, false, false));
        assert!(!toast_clears_on_recovery(read, live, true, false));
        assert!(!toast_clears_on_recovery(read, live, false, true));
        assert!(!toast_clears_on_recovery(
            read,
            FfiConnectionState::Reconnecting,
            false,
            false
        ));
    }
}
