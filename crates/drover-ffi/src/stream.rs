mod gate;

use std::sync::{Arc, Mutex};

use drover_client::{BoardState, DroverClient, SnapshotCache, WatchOptions, watch_board};
use tokio::task::AbortHandle;

use crate::error::FfiError;
use crate::models::{FfiBoardState, FfiConnectionState, FfiStreamEvent};
use crate::runtime;
use gate::Gate;

/// Callback interface implemented in Swift (`@Observable` store) to receive live board updates.
#[uniffi::export(with_foreign)]
pub trait BoardListener: Send + Sync {
    fn on_state(&self, state: FfiBoardState);
    fn on_connection(&self, state: FfiConnectionState);
    fn on_event(&self, event: FfiStreamEvent);
    fn on_end(&self, error: Option<FfiError>);
}

/// Handle to a running background SSE subscription; cancelled by [`Subscription::cancel`] or `Drop`.
#[derive(uniffi::Object)]
pub struct Subscription {
    task: AbortHandle,
    gate: Arc<Gate>,
}

#[uniffi::export]
impl Subscription {
    /// Stops the subscription immediately without waiting on any in-flight callback.
    pub fn cancel(&self) {
        self.gate.close();
        self.task.abort();
    }

    /// Returns `true` once the background stream task has ended.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.task.is_finished()
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Subscription {
    pub(crate) fn start(
        client: DroverClient,
        state: Arc<Mutex<BoardState>>,
        cache: Option<SnapshotCache>,
        options: WatchOptions,
        listener: Arc<dyn BoardListener>,
    ) -> Result<Arc<Self>, FfiError> {
        let gate = Gate::new(listener);
        let task = runtime::spawn(watch_board(client, state, cache, options, gate.clone()))?;
        let abort = task.abort_handle();
        let watch = gate.clone();
        runtime::spawn(async move {
            if task.await.is_err_and(|err| err.is_panic()) {
                watch.notify_panic("the board stream stopped after a panic".to_owned());
            }
        })?;
        Ok(Arc::new(Self { task: abort, gate }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit tests fail loudly on unexpected errors")]
mod tests {
    use std::time::Duration;

    use drover_client::ClientConfig;

    use super::*;

    struct Silent;

    impl BoardListener for Silent {
        fn on_state(&self, _: FfiBoardState) {}
        fn on_connection(&self, _: FfiConnectionState) {}
        fn on_event(&self, _: FfiStreamEvent) {}
        fn on_end(&self, _: Option<FfiError>) {}
    }

    #[tokio::test]
    async fn dropping_a_live_subscription_stops_its_stream_task() {
        let mut config = ClientConfig::new("http://127.0.0.1:9");
        config.retry_ms = 60_000;
        let client = DroverClient::new(config).unwrap();
        let options = WatchOptions {
            done_hours: 24,
            events_limit: 10,
        };
        let sub = Subscription::start(client, Arc::default(), None, options, Arc::new(Silent)).unwrap();
        assert!(!sub.is_finished());
        let task = sub.task.clone();
        drop(sub);
        let stopped = tokio::time::timeout(Duration::from_secs(5), async {
            while !task.is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(stopped.is_ok());
    }
}
