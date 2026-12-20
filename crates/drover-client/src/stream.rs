//! Reconnecting SSE stream driver for Drover's `/api/v1/stream` endpoint.

use std::collections::{BTreeSet, HashMap};
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use crate::cache::SnapshotCache;
use crate::client::{DroverClient, extract_error_message};
use crate::error::ClientError;
use crate::models::{DEFAULT_DONE_HOURS, DEFAULT_EVENTS_LIMIT};
use crate::sse::{SseEvent, SseParser};
use crate::state::{BoardSnapshot, BoardState, ConnectionState, ReducerAction};

/// Maximum bytes read from a refused SSE stream response body (64 KiB).
const REFUSAL_BODY_CAP: usize = 64 << 10;

/// Maximum time spent reading a refused SSE stream response body (5s).
const REFUSAL_BODY_BUDGET: Duration = Duration::from_secs(5);

/// Monotonic sequence tracker preventing older `/setup` responses (from either standalone setup
/// refreshes or full board refreshes) from overwriting fresher setup data without cancelling
/// concurrent board refreshes.
#[derive(Debug, Default)]
pub struct SetupClock {
    issued: AtomicU64,
    applied: AtomicU64,
}

impl SetupClock {
    /// Reserves the next monotonic sequence number before starting a `/setup` fetch.
    pub fn begin(&self) -> u64 {
        self.issued.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    /// Commits `seq` and returns `true` iff no newer setup sequence has already been applied.
    ///
    /// Call while holding the [`BoardState`] mutex right before updating `snapshot.setup`.
    pub fn try_commit(&self, seq: u64) -> bool {
        let prev = self.applied.fetch_max(seq, Ordering::SeqCst);
        seq > prev
    }

    /// Returns `true` if a newer setup sequence has already been applied.
    #[must_use]
    pub fn is_stale(&self, seq: u64) -> bool {
        seq <= self.applied.load(Ordering::SeqCst)
    }
}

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

/// Sink receiving lifecycle callbacks from [`watch_board`], [`watch_board_with`], or [`refresh_into_state`].
///
/// `on_state` and `on_connection` are invoked after releasing the shared [`BoardState`] mutex, serialized
/// by a per-state reduction sequence so concurrent refreshes and mutations always deliver snapshots in
/// exact reduction order while callbacks remain free to read [`BoardState`] or hop threads without deadlocking.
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
    watch_board_with(client, state, cache, move || options, callbacks).await;
}

/// Drives `/api/v1/stream` with reconnects using dynamically resolved [`WatchOptions`] on each live refresh.
///
/// If `options()` changes (for example `done_hours` or `events_limit`) while a snapshot HTTP request is in flight,
/// the stale snapshot is discarded so older options cannot overwrite a newer user selection.
pub async fn watch_board_with<F>(
    client: DroverClient,
    state: Arc<Mutex<BoardState>>,
    cache: Option<SnapshotCache>,
    options: F,
    callbacks: Arc<dyn StreamCallbacks>,
) where
    F: Fn() -> WatchOptions + Send + Sync,
{
    watch_board_with_generation(client, state, cache, options, Arc::new(AtomicU64::new(0)), callbacks).await;
}

/// Drives `/api/v1/stream` with reconnects using dynamically resolved [`WatchOptions`] and a shared monotonic
/// `refresh_gen` counter so an older in-flight live refresh cannot overwrite a newer refresh or optimistic write.
pub async fn watch_board_with_generation<F>(
    client: DroverClient,
    state: Arc<Mutex<BoardState>>,
    cache: Option<SnapshotCache>,
    options: F,
    refresh_gen: Arc<AtomicU64>,
    callbacks: Arc<dyn StreamCallbacks>,
) where
    F: Fn() -> WatchOptions + Send + Sync,
{
    watch_board_with_clocks(
        client,
        state,
        cache,
        options,
        refresh_gen,
        Arc::new(SetupClock::default()),
        callbacks,
    )
    .await;
}

/// Drives `/api/v1/stream` with reconnects using shared `refresh_gen` and [`SetupClock`] trackers so standalone
/// `/setup` refreshes and full board refreshes never clobber fresher data from one another.
pub async fn watch_board_with_clocks<F>(
    client: DroverClient,
    state: Arc<Mutex<BoardState>>,
    cache: Option<SnapshotCache>,
    options: F,
    refresh_gen: Arc<AtomicU64>,
    setup_clock: Arc<SetupClock>,
    callbacks: Arc<dyn StreamCallbacks>,
) where
    F: Fn() -> WatchOptions + Send + Sync,
{
    let mut attempt: u32 = 0;
    let mut last_id = lock_state(&state).last_event_id.clone().unwrap_or_default();
    set_connection(&state, &*callbacks, ConnectionState::Connecting).await;

    loop {
        attempt = attempt.saturating_add(1);
        match stream_attempt(
            &client,
            &state,
            cache.as_ref(),
            &options,
            &refresh_gen,
            &setup_clock,
            &*callbacks,
            &mut last_id,
            attempt,
        )
        .await
        {
            Ok(()) => {
                set_connection(&state, &*callbacks, ConnectionState::Reconnecting).await;
            }
            Err(err) if err.stops_stream() => {
                apply_and_notify(&state, &*callbacks, ReducerAction::ErrorOccurred(err.to_string())).await;
                set_connection(&state, &*callbacks, ConnectionState::Disconnected).await;
                callbacks.on_end(Some(err));
                return;
            }
            Err(err) => {
                let next_conn = connection_for_error(&err);
                apply_and_notify(&state, &*callbacks, ReducerAction::ErrorOccurred(err.to_string())).await;
                set_connection(&state, &*callbacks, next_conn).await;
            }
        }
        tokio::time::sleep(client.retry_delay()).await;
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "stream_attempt forwards the shared client, state, cache, options, generation guards, callbacks, cursor, and attempt counter"
)]
async fn stream_attempt<F>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: &F,
    refresh_gen: &AtomicU64,
    setup_clock: &SetupClock,
    callbacks: &dyn StreamCallbacks,
    last_id: &mut String,
    attempt: u32,
) -> Result<(), ClientError>
where
    F: Fn() -> WatchOptions + Send + Sync,
{
    let mut req = client
        .request(reqwest::Method::GET, "/stream")
        .header("accept", "text/event-stream");
    if attempt > 1 && !last_id.is_empty() {
        req = req.header("last-event-id", last_id.as_str());
    }
    let mut response = open_stream(req).await?;
    let conn_change = set_connection(state, callbacks, ConnectionState::Live).await;
    if conn_change.should_refresh {
        refresh_from_stream(client, state, cache, options, refresh_gen, setup_clock, callbacks).await;
    }

    let mut parser = SseParser::new(last_id);
    while let Some(chunk) = response.chunk().await? {
        for event in parser.feed_events(&chunk) {
            parser.last_id().clone_into(last_id);
            callbacks.on_event(event.clone());
            let change = apply_and_notify(state, callbacks, ReducerAction::SseEventReceived(event)).await;
            if change.should_refresh {
                refresh_from_stream(client, state, cache, options, refresh_gen, setup_clock, callbacks).await;
            }
        }
    }
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "forwards shared client, state, cache, options, generation guards, and callbacks for stream refreshes"
)]
async fn refresh_from_stream<F>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: &F,
    refresh_gen: &AtomicU64,
    setup_clock: &SetupClock,
    callbacks: &dyn StreamCallbacks,
) where
    F: Fn() -> WatchOptions + Send + Sync,
{
    refresh_into_state_with_clocks(
        client,
        state,
        cache,
        options,
        refresh_gen,
        setup_clock,
        || true,
        callbacks,
    )
    .await;
}

/// Refreshes the full board snapshot from HTTP, reserving `refresh_gen` before sampling `options()`
/// so an intervening lookback/option change cannot invalidate both concurrent refreshes.
#[allow(
    clippy::too_many_arguments,
    reason = "forwards shared client, state, cache, options, generation guards, predicate, and callbacks"
)]
pub async fn refresh_into_state_with_clocks<F, P>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: F,
    refresh_gen: &AtomicU64,
    setup_clock: &SetupClock,
    extra_guard: P,
    callbacks: &dyn StreamCallbacks,
) where
    F: Fn() -> WatchOptions,
    P: Fn() -> bool,
{
    let req_gen = refresh_gen.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let req_opts = options();
    refresh_into_state_with_setup_clock(
        client,
        state,
        cache,
        req_opts,
        Some(setup_clock),
        || extra_guard() && options() == req_opts && refresh_gen.load(Ordering::SeqCst) == req_gen,
        callbacks,
    )
    .await;
}

/// Refreshes the full board snapshot from HTTP, reduces it into `state`, persists to `cache`, and notifies listeners.
pub async fn refresh_into_state(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: WatchOptions,
    callbacks: &dyn StreamCallbacks,
) {
    refresh_into_state_if(client, state, cache, options, || true, callbacks).await;
}

/// Refreshes the full board snapshot from HTTP and applies it only if `should_apply()` is still true on completion.
pub async fn refresh_into_state_if<P>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: WatchOptions,
    should_apply: P,
    callbacks: &dyn StreamCallbacks,
) where
    P: Fn() -> bool,
{
    refresh_into_state_with_setup_clock(client, state, cache, options, None, should_apply, callbacks).await;
}

/// Refreshes the full board snapshot from HTTP, coordinating `/setup` freshness through an optional [`SetupClock`]
/// so a concurrent standalone `/setup` refresh neither cancels the board refresh nor gets overwritten by stale gaps.
pub async fn refresh_into_state_with_setup_clock<P>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: WatchOptions,
    setup_clock: Option<&SetupClock>,
    should_apply: P,
    callbacks: &dyn StreamCallbacks,
) where
    P: Fn() -> bool,
{
    let setup_seq = setup_clock.map(SetupClock::begin);
    match client
        .fetch_board_snapshot(options.done_hours, options.events_limit)
        .await
    {
        Ok(snapshot) => {
            if !should_apply() {
                return;
            }
            let reduced =
                apply_snapshot_and_notify_if(state, callbacks, &should_apply, snapshot, setup_clock.zip(setup_seq))
                    .await;
            if let (Some(saved_snapshot), Some(cache)) = (reduced, cache) {
                cache.save(client.base_url(), &saved_snapshot).ok();
            }
        }
        Err(err) => {
            apply_and_notify_if(
                state,
                callbacks,
                &should_apply,
                ReducerAction::ErrorOccurred(err.to_string()),
            )
            .await;
        }
    }
}

async fn apply_snapshot_and_notify_if<P>(
    state: &Arc<Mutex<BoardState>>,
    callbacks: &dyn StreamCallbacks,
    should_apply: P,
    mut snapshot: BoardSnapshot,
    setup_guard: Option<(&SetupClock, u64)>,
) -> Option<BoardSnapshot>
where
    P: FnOnce() -> bool,
{
    let (reduced_snapshot, pending) = {
        let mut guard = lock_state(state);
        if !should_apply() {
            return None;
        }
        if let Some((clock, seq)) = setup_guard {
            let setup_superseded = if snapshot.setup_error.is_none() {
                !clock.try_commit(seq)
            } else {
                clock.is_stale(seq)
            };
            if setup_superseded {
                snapshot.setup.clone_from(&guard.snapshot.setup);
                snapshot.setup_error.clone_from(&guard.snapshot.setup_error);
            }
        }
        let change = guard.reduce(ReducerAction::SnapshotReceived(snapshot));
        if !change.changed {
            return None;
        }
        let next_state = guard.clone();
        let saved = next_state.snapshot.clone();
        (Some(saved), Some((DeliveryTicket::acquire(state), next_state)))
    };
    if let Some((ticket, next_state)) = pending {
        ticket.deliver(|| callbacks.on_state(next_state)).await;
    }
    reduced_snapshot
}

/// Mutates `state` under its lock and delivers the resulting snapshot via `callbacks.on_state`
/// after releasing the lock, preserving strict reduction order against concurrent refreshes.
pub async fn update_state_and_notify<F, R>(
    state: &Arc<Mutex<BoardState>>,
    callbacks: &dyn StreamCallbacks,
    mutate: F,
) -> R
where
    F: FnOnce(&mut BoardState) -> (bool, R),
{
    let (result, pending) = {
        let mut guard = lock_state(state);
        let (changed, result) = mutate(&mut guard);
        let pending = changed.then(|| (DeliveryTicket::acquire(state), guard.clone()));
        (result, pending)
    };
    if let Some((ticket, snapshot)) = pending {
        ticket.deliver(|| callbacks.on_state(snapshot)).await;
    }
    result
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

async fn set_connection(
    state: &Arc<Mutex<BoardState>>,
    callbacks: &dyn StreamCallbacks,
    next: ConnectionState,
) -> crate::state::StateChange {
    let (change, pending) = {
        let mut guard = lock_state(state);
        let change = guard.reduce(ReducerAction::ConnectionChanged(next));
        let pending = if !change.connection_changed && !change.changed {
            None
        } else {
            let ticket = DeliveryTicket::acquire(state);
            let snapshot = change.changed.then(|| guard.clone());
            Some((ticket, change.connection_changed, snapshot))
        };
        (change, pending)
    };
    if let Some((ticket, conn_changed, snapshot)) = pending {
        ticket
            .deliver(|| {
                if conn_changed {
                    callbacks.on_connection(next);
                }
                if let Some(snap) = snapshot {
                    callbacks.on_state(snap);
                }
            })
            .await;
    }
    change
}

async fn apply_and_notify(
    state: &Arc<Mutex<BoardState>>,
    callbacks: &dyn StreamCallbacks,
    action: ReducerAction,
) -> crate::state::StateChange {
    apply_and_notify_if(state, callbacks, || true, action).await
}

async fn apply_and_notify_if<P>(
    state: &Arc<Mutex<BoardState>>,
    callbacks: &dyn StreamCallbacks,
    should_apply: P,
    action: ReducerAction,
) -> crate::state::StateChange
where
    P: FnOnce() -> bool,
{
    let (change, pending) = {
        let mut guard = lock_state(state);
        if !should_apply() {
            return crate::state::StateChange::default();
        }
        let change = guard.reduce(action);
        let pending = change.changed.then(|| (DeliveryTicket::acquire(state), guard.clone()));
        (change, pending)
    };
    if let Some((ticket, snapshot)) = pending {
        ticket.deliver(|| callbacks.on_state(snapshot)).await;
    }
    change
}

fn lock_state(state: &Arc<Mutex<BoardState>>) -> std::sync::MutexGuard<'_, BoardState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

struct DeliveryInner {
    next_ticket: u64,
    pending: BTreeSet<u64>,
}

struct DeliveryQueue {
    inner: Mutex<DeliveryInner>,
    notify: tokio::sync::Notify,
}

impl DeliveryQueue {
    fn new() -> Self {
        Self {
            inner: Mutex::new(DeliveryInner {
                next_ticket: 0,
                pending: BTreeSet::new(),
            }),
            notify: tokio::sync::Notify::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, DeliveryInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

static DELIVERY_REGISTRY: LazyLock<Mutex<HashMap<usize, Arc<DeliveryQueue>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct DeliveryTicket {
    key: usize,
    queue: Arc<DeliveryQueue>,
    ticket: u64,
}

impl DeliveryTicket {
    fn acquire(state: &Arc<Mutex<BoardState>>) -> Self {
        let key = Arc::as_ptr(state).addr();
        let mut reg = DELIVERY_REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = Arc::clone(reg.entry(key).or_insert_with(|| Arc::new(DeliveryQueue::new())));
        let ticket = {
            let mut inner = queue.lock();
            let seq = inner.next_ticket;
            inner.next_ticket = inner.next_ticket.saturating_add(1);
            inner.pending.insert(seq);
            seq
        };
        drop(reg);
        Self { key, queue, ticket }
    }

    async fn wait_turn(&self) {
        loop {
            let mut notified = pin!(self.queue.notify.notified());
            notified.as_mut().enable();
            if self.queue.lock().pending.first() == Some(&self.ticket) {
                return;
            }
            notified.await;
        }
    }

    async fn deliver(self, f: impl FnOnce()) {
        self.wait_turn().await;
        f();
        drop(self);
    }
}

impl Drop for DeliveryTicket {
    fn drop(&mut self) {
        let mut reg = DELIVERY_REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
        let mut inner = self.queue.lock();
        inner.pending.remove(&self.ticket);
        if inner.pending.is_empty()
            && reg
                .get(&self.key)
                .is_some_and(|existing| Arc::ptr_eq(existing, &self.queue))
        {
            reg.remove(&self.key);
        }
        drop(inner);
        drop(reg);
        self.queue.notify.notify_waiters();
    }
}
