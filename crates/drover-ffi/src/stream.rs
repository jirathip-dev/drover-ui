//! Live SSE subscription bridge exported to Swift via `UniFFI` 0.33 callback interfaces.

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
    /// Emitted whenever the reduced board state updates (snapshot fetched, SSE tick, optimistic write, or error).
    fn on_state(&self, state: FfiBoardState);
    /// Emitted only when the SSE connection state transitions.
    fn on_connection(&self, state: FfiConnectionState);
    /// Emitted for every decoded SSE frame on `/api/v1/stream`.
    fn on_event(&self, event: FfiStreamEvent);
    /// Emitted once if the stream terminates permanently (`401`, `403`, `404`, `BadUrl`, `Local`, or panic).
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
