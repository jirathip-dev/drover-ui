use std::sync::atomic::Ordering;
use std::time::Duration;

use super::{DesktopBackend, SEARCH_PAUSE_MS};

mod backend_bench;
mod backend_command_tests;
mod backend_history_tests;
mod backend_session_tests;

impl DesktopBackend {
    pub(crate) fn set_job_run_hold_timeout(&self, timeout: Duration) {
        let ms = u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX);
        self.job_run_hold_timeout_ms.store(ms, Ordering::SeqCst);
    }

    pub(crate) fn shorten_search_pause(&self, pause_ms: u64) {
        let shipped = self.search_pause_ms.swap(pause_ms, Ordering::SeqCst);
        assert_eq!(shipped, SEARCH_PAUSE_MS);
    }
}
