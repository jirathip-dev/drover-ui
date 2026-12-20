//! Reconnecting SSE stream driver for Drover's `/api/v1/stream` endpoint.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::cache::SnapshotCache;
use crate::client::{DroverClient, extract_error_message};
use crate::error::ClientError;
use crate::models::{DEFAULT_DONE_HOURS, DEFAULT_EVENTS_LIMIT};
use crate::sse::{SseEvent, SseParser};
use crate::state::{BoardState, ConnectionState, ReducerAction};

/// Maximum bytes read from a refused SSE stream response body (64 KiB).
const REFUSAL_BODY_CAP: usize = 64 << 10;

/// Maximum time spent reading a refused SSE stream response body (5s).
const REFUSAL_BODY_BUDGET: Duration = Duration::from_secs(5);

/// Options controlling [`watch_board`] live sync behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchOptions {
    /// Lookback window in hours for `recent_done` merged issues.
    pub done_hours: u64,
    /// Page size for `GET /api/v1/events`.
    pub events_limit: usize,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            done_hours: DEFAULT_DONE_HOURS,
            events_limit: DEFAULT_EVENTS_LIMIT,
        }
    }
}

/// Sink receiving lifecycle callbacks from [`run_sse_stream`] or [`watch_board`].
pub trait StreamCallbacks: Send + Sync {
    /// Called whenever the reduced [`BoardState`] changes.
    fn on_state(&self, state: BoardState);
    /// Called only when [`ConnectionState`] transitions to a new value.
    fn on_connection(&self, state: ConnectionState);
    /// Called for every decoded SSE event on `/api/v1/stream`.
    fn on_event(&self, event: SseEvent);
    /// Called once if the stream terminates permanently (`401`, `404`, `BadUrl`, `Local`).
    fn on_end(&self, error: Option<ClientError>);
}

/// Drives `/api/v1/stream` with reconnects, feeding [`BoardState`], refreshing snapshots on `update`, and updating
/// an optional [`SnapshotCache`].
pub async fn watch_board(
    client: DroverClient,
    state: Arc<Mutex<BoardState>>,
    cache: Option<SnapshotCache>,
    options: WatchOptions,
    callbacks: Arc<dyn StreamCallbacks>,
) {
    let mut attempt: u32 = 0;
    let mut last_id = lock_state(&state).last_event_id.clone().unwrap_or_default();
    set_connection(&state, &*callbacks, ConnectionState::Connecting);

    loop {
        attempt = attempt.saturating_add(1);
        match stream_attempt(
            &client,
            &state,
            cache.as_ref(),
            options,
            &*callbacks,
            &mut last_id,
            attempt,
        )
        .await
        {
            Ok(()) => set_connection(&state, &*callbacks, ConnectionState::Reconnecting),
            Err(err) if err.stops_stream() => {
                apply_and_notify(&state, &*callbacks, ReducerAction::ErrorOccurred(err.to_string()));
                set_connection(&state, &*callbacks, ConnectionState::Disconnected);
                callbacks.on_end(Some(err));
                return;
            }
            Err(err) => {
                let next_conn = connection_for_error(&err);
                apply_and_notify(&state, &*callbacks, ReducerAction::ErrorOccurred(err.to_string()));
                set_connection(&state, &*callbacks, next_conn);
            }
        }
        tokio::time::sleep(client.retry_delay()).await;
    }
}

async fn stream_attempt(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: WatchOptions,
    callbacks: &dyn StreamCallbacks,
    last_id: &mut String,
    attempt: u32,
) -> Result<(), ClientError> {
    let mut req = client
        .request(reqwest::Method::GET, "/stream")
        .header("accept", "text/event-stream");
    if attempt > 1 && !last_id.is_empty() {
        req = req.header("last-event-id", last_id.as_str());
    }
    let mut response = open_stream(req).await?;
    set_connection(state, callbacks, ConnectionState::Live);

    let mut parser = SseParser::new(last_id);
    while let Some(chunk) = response.chunk().await? {
        for event in parser.feed_events(&chunk) {
            parser.last_id().clone_into(last_id);
            callbacks.on_event(event.clone());
            let change = apply_and_notify(state, callbacks, ReducerAction::SseEventReceived(event));
            if change.should_refresh {
                refresh_into_state(client, state, cache, options, callbacks).await;
            }
        }
    }
    Ok(())
}

/// Refreshes the full board snapshot from HTTP, reduces it into `state`, persists to `cache`, and notifies listeners.
pub async fn refresh_into_state(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: WatchOptions,
    callbacks: &dyn StreamCallbacks,
) {
    match client
        .fetch_board_snapshot(options.done_hours, options.events_limit)
        .await
    {
        Ok(snapshot) => {
            if let Some(cache) = cache {
                cache.save(client.base_url(), &snapshot).ok();
            }
            apply_and_notify(state, callbacks, ReducerAction::SnapshotReceived(snapshot));
        }
        Err(err) => {
            apply_and_notify(state, callbacks, ReducerAction::ErrorOccurred(err.to_string()));
        }
    }
}

async fn open_stream(request: reqwest::RequestBuilder) -> Result<reqwest::Response, ClientError> {
    let response = request.send().await?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let body = read_refusal_body(response, REFUSAL_BODY_CAP, REFUSAL_BODY_BUDGET).await;
        return Err(ClientError::Http {
            status,
            message: extract_error_message(&body),
        });
    }
    Ok(response)
}

async fn read_refusal_body(mut response: reqwest::Response, cap: usize, budget: Duration) -> Vec<u8> {
    let mut out = Vec::new();
    tokio::time::timeout(budget, async {
        while let Some(chunk) = response.chunk().await.ok().flatten() {
            let remaining = cap.saturating_sub(out.len());
            if remaining == 0 {
                break;
            }
            let take = remaining.min(chunk.len());
            if let Some(slice) = chunk.get(..take) {
                out.extend_from_slice(slice);
            }
            if out.len() >= cap {
                break;
            }
        }
    })
    .await
    .ok();
    out
}

const fn connection_for_error(err: &ClientError) -> ConnectionState {
    if matches!(err, ClientError::Network { offline: true, .. }) {
        ConnectionState::Offline
    } else {
        ConnectionState::Reconnecting
    }
}

fn set_connection(state: &Arc<Mutex<BoardState>>, callbacks: &dyn StreamCallbacks, next: ConnectionState) {
    let (change, snapshot) = {
        let mut guard = lock_state(state);
        let change = guard.reduce(ReducerAction::ConnectionChanged(next));
        (change, guard.clone())
    };
    if change.connection_changed {
        callbacks.on_connection(next);
    }
    if change.changed {
        callbacks.on_state(snapshot);
    }
}

fn apply_and_notify(
    state: &Arc<Mutex<BoardState>>,
    callbacks: &dyn StreamCallbacks,
    action: ReducerAction,
) -> crate::state::StateChange {
    let (change, snapshot) = {
        let mut guard = lock_state(state);
        let change = guard.reduce(action);
        (change, guard.clone())
    };
    if change.changed {
        callbacks.on_state(snapshot);
    }
    change
}

fn lock_state(state: &Arc<Mutex<BoardState>>) -> std::sync::MutexGuard<'_, BoardState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}
