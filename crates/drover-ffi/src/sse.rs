//! UniFFI-exported incremental SSE decoder for Swift background sessions.

use std::sync::{Arc, Mutex, PoisonError};

use drover_client::SseParser;

use crate::models::FfiStreamEvent;

/// Stateful SSE byte-stream decoder exported to Swift.
#[derive(uniffi::Object)]
pub struct SseDecoder {
    parser: Mutex<SseParser>,
}

#[uniffi::export]
impl SseDecoder {
    /// Creates a decoder resuming after `last_id` (empty for a fresh stream).
    #[allow(
        clippy::needless_pass_by_value,
        reason = "UniFFI hands exported constructors owned strings"
    )]
    #[uniffi::constructor]
    #[must_use]
    pub fn new(last_id: String) -> Arc<Self> {
        Arc::new(Self {
            parser: Mutex::new(SseParser::new(&last_id)),
        })
    }

    /// Feeds one byte `chunk`, returning every complete stream event in order.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "UniFFI hands exported methods owned byte buffers"
    )]
    #[must_use]
    pub fn feed(&self, chunk: Vec<u8>) -> Vec<FfiStreamEvent> {
        let events = self.lock().feed_events(&chunk);
        events.into_iter().map(FfiStreamEvent::from).collect()
    }

    /// Returns the last non-empty SSE `id:` seen so far.
    #[must_use]
    pub fn last_id(&self) -> String {
        self.lock().last_id().to_owned()
    }
}

impl SseDecoder {
    fn lock(&self) -> std::sync::MutexGuard<'_, SseParser> {
        self.parser.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
