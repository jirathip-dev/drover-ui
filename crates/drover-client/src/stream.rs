//! Reconnecting SSE stream driver for Drover's `/api/v1/stream` endpoint.

use std::collections::{BTreeSet, HashMap};
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;

use crate::cache::{CacheScope, SnapshotCache};
use crate::client::{DroverClient, extract_error_message};
use crate::error::ClientError;
use crate::models::{DEFAULT_DONE_HOURS, DEFAULT_EVENTS_LIMIT};
use crate::sse::{SseEvent, SseParser};
use crate::state::{BoardSnapshot, BoardState, ConnectionState, ReducerAction, StateChange};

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

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn verify_setup_clock_monotonic_high_water_mark() {
        let clock = SetupClock::default();
        let s1 = clock.begin();
        let s2 = clock.begin();
        let s3 = clock.begin();
        assert!(s1 < s2 && s2 < s3);
        assert!(!clock.is_stale(s1));

        // Commit three arbitrary sequences in any order (including repeats and out-of-order arrivals).
        let a: u64 = kani::any();
        let b: u64 = kani::any();
        let c: u64 = kani::any();

        let ok_a = clock.try_commit(a);
        assert_eq!(ok_a, a > 0);
        let high_a = a;
        assert!(clock.is_stale(a));

        let ok_b = clock.try_commit(b);
        assert_eq!(ok_b, b > high_a);
        let high_b = high_a.max(b);
        assert!(clock.is_stale(b));

        let ok_c = clock.try_commit(c);
        assert_eq!(ok_c, c > high_b);
        let high_c = high_b.max(c);
        assert!(clock.is_stale(c));

        let probe: u64 = kani::any();
        assert_eq!(clock.is_stale(probe), probe <= high_c);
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
    /// Called once if the stream terminates permanently (`401`, `403`, `404`, `BadUrl`, `Local`).
    fn on_end(&self, error: Option<ClientError>);
}

struct StreamContext<'a, F> {
    client: &'a DroverClient,
    initial_epoch: u64,
    state: &'a Arc<Mutex<BoardState>>,
    cache: Option<&'a SnapshotCache>,
    options: &'a F,
    refresh_gen: &'a AtomicU64,
    setup_clock: &'a SetupClock,
    callbacks: &'a dyn StreamCallbacks,
}

/// Drives `/api/v1/stream` with reconnects, feeding [`BoardState`], refreshing snapshots on `update` and reconnect,
/// and updating an optional [`SnapshotCache`].
///
/// Stops immediately without emitting further callbacks or mutating state if [`DroverClient::set_bearer_token`]
/// rotates credentials while the stream is active.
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
    let initial_epoch = client.auth_epoch();
    let mut auth_rx = client.subscribe_auth_epoch();
    let ctx = StreamContext {
        client: &client,
        initial_epoch,
        state: &state,
        cache: cache.as_ref(),
        options: &options,
        refresh_gen: &refresh_gen,
        setup_clock: &setup_clock,
        callbacks: &*callbacks,
    };

    let mut attempt: u32 = 0;
    let mut last_id = {
        let guard = lock_state(&state);
        if client.auth_epoch() != initial_epoch {
            return;
        }
        guard.last_event_id.clone().unwrap_or_default()
    };
    if set_connection_if_epoch(&ctx, ConnectionState::Connecting)
        .await
        .is_none()
    {
        return;
    }

    loop {
        if client.auth_epoch() != initial_epoch {
            return;
        }
        attempt = attempt.saturating_add(1);
        let outcome = tokio::select! {
            biased;
            () = wait_for_auth_change(&mut auth_rx, initial_epoch) => return,
            res = stream_attempt(&ctx, &mut last_id, attempt) => res,
        };
        if !handle_stream_outcome(&ctx, outcome).await {
            return;
        }
        tokio::select! {
            biased;
            () = wait_for_auth_change(&mut auth_rx, initial_epoch) => return,
            () = tokio::time::sleep(client.retry_delay()) => {}
        }
    }
}

async fn handle_stream_outcome<F>(ctx: &StreamContext<'_, F>, outcome: Result<(), ClientError>) -> bool
where
    F: Fn() -> WatchOptions + Send + Sync,
{
    match outcome {
        Ok(()) => set_connection_if_epoch(ctx, ConnectionState::Reconnecting)
            .await
            .is_some(),
        Err(err) if err.stops_stream() => {
            if apply_and_notify_if_epoch(ctx, ReducerAction::ErrorOccurred(err.to_string()))
                .await
                .is_some()
                && set_connection_if_epoch(ctx, ConnectionState::Disconnected)
                    .await
                    .is_some()
                && ctx.client.auth_epoch() == ctx.initial_epoch
            {
                ctx.callbacks.on_end(Some(err));
            }
            false
        }
        Err(err) => {
            let next_conn = connection_for_error(&err);
            apply_and_notify_if_epoch(ctx, ReducerAction::ErrorOccurred(err.to_string()))
                .await
                .is_some()
                && set_connection_if_epoch(ctx, next_conn).await.is_some()
        }
    }
}

async fn stream_attempt<F>(ctx: &StreamContext<'_, F>, last_id: &mut String, attempt: u32) -> Result<(), ClientError>
where
    F: Fn() -> WatchOptions + Send + Sync,
{
    if ctx.client.auth_epoch() != ctx.initial_epoch {
        return Ok(());
    }
    let mut req = ctx
        .client
        .request(reqwest::Method::GET, "/stream")
        .header("accept", "text/event-stream");
    if attempt > 1 && !last_id.is_empty() {
        req = req.header("last-event-id", last_id.as_str());
    }
    let mut response = open_stream(req).await?;
    let Some(conn_change) = set_connection_if_epoch(ctx, ConnectionState::Live).await else {
        return Ok(());
    };
    if conn_change.should_refresh {
        refresh_from_stream(ctx).await?;
        if ctx.client.auth_epoch() != ctx.initial_epoch {
            return Ok(());
        }
    }

    let mut parser = SseParser::new(last_id);
    while let Some(chunk) = response.chunk().await? {
        for event in parser.feed_events(&chunk) {
            if ctx.client.auth_epoch() != ctx.initial_epoch {
                return Ok(());
            }
            parser.last_id().clone_into(last_id);
            ctx.callbacks.on_event(event.clone());
            let Some(change) = apply_and_notify_if_epoch(ctx, ReducerAction::SseEventReceived(event)).await else {
                return Ok(());
            };
            if change.should_refresh {
                refresh_from_stream(ctx).await?;
                if ctx.client.auth_epoch() != ctx.initial_epoch {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

/// Checks refresh sequence and credential scope, reduces `snapshot`, and runs `save_cache` under the same state
/// mutex so an older refresh (whether manual or SSE-triggered) can never overwrite newer reduced state or cache.
///
/// Returns `(applied, next_state)` where `applied` is `true` only when `snapshot` was committed and changed state.
pub fn commit_refresh_with(
    client: &DroverClient,
    state: &Mutex<BoardState>,
    seq: u64,
    scope: &CacheScope,
    snapshot: &BoardSnapshot,
    save_cache: impl FnOnce(&BoardSnapshot),
) -> (bool, BoardState) {
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    if client.is_current_refresh(seq, scope) {
        let change = guard.reduce(ReducerAction::SnapshotReceived(snapshot.clone()));
        save_cache(snapshot);
        return (change.changed, guard.clone());
    }
    (false, guard.clone())
}

async fn refresh_from_stream<F>(ctx: &StreamContext<'_, F>) -> Result<(), ClientError>
where
    F: Fn() -> WatchOptions + Send + Sync,
{
    refresh_into_state_with_clocks_checked(
        ctx.client,
        ctx.state,
        ctx.cache,
        ctx.options,
        ctx.refresh_gen,
        ctx.setup_clock,
        || ctx.client.auth_epoch() == ctx.initial_epoch,
        ctx.callbacks,
    )
    .await
}

/// Refreshes the full board snapshot from HTTP, reserving `refresh_gen` and `client.next_refresh_seq()`
/// before sampling `options()` so an intervening lookback/option change cannot invalidate both concurrent refreshes.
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
    if refresh_into_state_with_clocks_checked(
        client,
        state,
        cache,
        options,
        refresh_gen,
        setup_clock,
        extra_guard,
        callbacks,
    )
    .await
    .is_err()
    {
        // Errors are already reduced into `state` and forwarded to `callbacks.on_state`.
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "forwards shared client, state, cache, options, generation guards, predicate, and callbacks"
)]
async fn refresh_into_state_with_clocks_checked<F, P>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: F,
    refresh_gen: &AtomicU64,
    setup_clock: &SetupClock,
    extra_guard: P,
    callbacks: &dyn StreamCallbacks,
) -> Result<(), ClientError>
where
    F: Fn() -> WatchOptions,
    P: Fn() -> bool,
{
    let req_gen = refresh_gen.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    let seq = client.next_refresh_seq();
    let req_opts = options();
    refresh_into_state_inner(
        client,
        state,
        cache,
        req_opts,
        seq,
        Some(setup_clock),
        || extra_guard() && options() == req_opts && refresh_gen.load(Ordering::SeqCst) == req_gen,
        callbacks,
    )
    .await
}

/// Refreshes the full board snapshot from HTTP, reduces it into `state`, persists to `cache`, and notifies listeners.
///
/// Shares [`DroverClient::next_refresh_seq`] with manual refreshes so delayed responses never overwrite newer data.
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
    let seq = client.next_refresh_seq();
    if refresh_into_state_inner(client, state, cache, options, seq, setup_clock, should_apply, callbacks)
        .await
        .is_err()
    {
        // Errors are already reduced into `state` and forwarded to `callbacks.on_state`.
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "coordinates refresh sequence, optional setup clock, predicate guard, cache, and callbacks"
)]
async fn refresh_into_state_inner<P>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    cache: Option<&SnapshotCache>,
    options: WatchOptions,
    seq: u64,
    setup_clock: Option<&SetupClock>,
    should_apply: P,
    callbacks: &dyn StreamCallbacks,
) -> Result<(), ClientError>
where
    P: Fn() -> bool,
{
    let initial_epoch = client.auth_epoch();
    let scope = client.cache_scope();
    let cache_gen = cache.map(SnapshotCache::generation);
    let setup_seq = setup_clock.map(SetupClock::begin);
    match client
        .fetch_board_snapshot(options.done_hours, options.events_limit)
        .await
    {
        Ok(snapshot) => {
            if !should_apply() || !client.is_current_refresh(seq, &scope) {
                return Ok(());
            }
            if let Some((ticket, next_state, saved_snapshot)) = reduce_snapshot_locked(
                client,
                state,
                seq,
                &scope,
                &should_apply,
                snapshot,
                setup_clock.zip(setup_seq),
            ) {
                persist_and_deliver_snapshot(
                    client,
                    cache,
                    cache_gen,
                    seq,
                    &scope,
                    initial_epoch,
                    ticket,
                    next_state,
                    saved_snapshot,
                    callbacks,
                )
                .await;
            }
            Ok(())
        }
        Err(err) => apply_refresh_error(client, state, seq, &scope, initial_epoch, &should_apply, err, callbacks).await,
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "persists snapshot before ordered delivery using captured refresh sequence and epoch"
)]
async fn persist_and_deliver_snapshot(
    client: &DroverClient,
    cache: Option<&SnapshotCache>,
    cache_gen: Option<u64>,
    seq: u64,
    scope: &CacheScope,
    initial_epoch: u64,
    ticket: DeliveryTicket,
    next_state: BoardState,
    saved_snapshot: BoardSnapshot,
    callbacks: &dyn StreamCallbacks,
) {
    if let (Some(store), Some(expected_gen)) = (cache.cloned(), cache_gen) {
        let client_for_save = client.clone();
        let scope_for_save = scope.clone();
        tokio::task::spawn_blocking(move || {
            store
                .save_if_current(expected_gen, &scope_for_save, &saved_snapshot, || {
                    client_for_save.is_current_refresh(seq, &scope_for_save)
                })
                .ok();
        })
        .await
        .ok();
    }
    ticket
        .deliver(|| {
            if client.auth_epoch() == initial_epoch {
                callbacks.on_state(next_state);
            }
        })
        .await;
}

#[allow(
    clippy::too_many_arguments,
    reason = "applies refresh error under state lock and delivers state transition in order"
)]
async fn apply_refresh_error<P>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    seq: u64,
    scope: &CacheScope,
    initial_epoch: u64,
    should_apply: &P,
    err: ClientError,
    callbacks: &dyn StreamCallbacks,
) -> Result<(), ClientError>
where
    P: Fn() -> bool,
{
    let (is_current, same_scope, pending) = {
        let mut guard = lock_state(state);
        let is_current = should_apply() && client.is_current_refresh(seq, scope);
        let same_scope = client.cache_scope() == *scope;
        let pending = if is_current {
            let change = guard.reduce(ReducerAction::ErrorOccurred(err.to_string()));
            change.changed.then(|| (DeliveryTicket::acquire(state), guard.clone()))
        } else {
            None
        };
        (is_current, same_scope, pending)
    };
    if let Some((ticket, next_state)) = pending {
        ticket
            .deliver(|| {
                if client.auth_epoch() == initial_epoch {
                    callbacks.on_state(next_state);
                }
            })
            .await;
    }
    if is_current || (same_scope && err.stops_stream()) {
        Err(err)
    } else {
        Ok(())
    }
}

fn reduce_snapshot_locked<P>(
    client: &DroverClient,
    state: &Arc<Mutex<BoardState>>,
    seq: u64,
    scope: &CacheScope,
    should_apply: P,
    mut snapshot: BoardSnapshot,
    setup_guard: Option<(&SetupClock, u64)>,
) -> Option<(DeliveryTicket, BoardState, BoardSnapshot)>
where
    P: FnOnce() -> bool,
{
    let mut guard = lock_state(state);
    if !should_apply() || !client.is_current_refresh(seq, scope) {
        return None;
    }
    if let Some((clock, setup_seq)) = setup_guard {
        let setup_superseded = if snapshot.setup_error.is_none() {
            !clock.try_commit(setup_seq)
        } else {
            clock.is_stale(setup_seq)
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
    let saved_snapshot = next_state.snapshot.clone();
    Some((DeliveryTicket::acquire(state), next_state, saved_snapshot))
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

async fn wait_for_auth_change(auth_rx: &mut watch::Receiver<u64>, initial_epoch: u64) {
    if *auth_rx.borrow() != initial_epoch {
        return;
    }
    while auth_rx.changed().await.is_ok() {
        if *auth_rx.borrow_and_update() != initial_epoch {
            return;
        }
    }
    std::future::pending::<()>().await;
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

async fn set_connection_if_epoch<F>(ctx: &StreamContext<'_, F>, next: ConnectionState) -> Option<StateChange> {
    let (change, pending) = {
        let mut guard = lock_state(ctx.state);
        if ctx.client.auth_epoch() != ctx.initial_epoch {
            return None;
        }
        let change = guard.reduce(ReducerAction::ConnectionChanged(next));
        let pending = if !change.connection_changed && !change.changed {
            None
        } else {
            let ticket = DeliveryTicket::acquire(ctx.state);
            let snapshot = change.changed.then(|| guard.clone());
            Some((ticket, change.connection_changed, snapshot))
        };
        (change, pending)
    };
    if let Some((ticket, conn_changed, snapshot)) = pending {
        ticket
            .deliver(|| {
                if ctx.client.auth_epoch() != ctx.initial_epoch {
                    return;
                }
                if conn_changed {
                    ctx.callbacks.on_connection(next);
                }
                if let Some(snap) = snapshot
                    && ctx.client.auth_epoch() == ctx.initial_epoch
                {
                    ctx.callbacks.on_state(snap);
                }
            })
            .await;
    }
    (ctx.client.auth_epoch() == ctx.initial_epoch).then_some(change)
}

async fn apply_and_notify_if_epoch<F>(ctx: &StreamContext<'_, F>, action: ReducerAction) -> Option<StateChange> {
    let (change, pending) = {
        let mut guard = lock_state(ctx.state);
        if ctx.client.auth_epoch() != ctx.initial_epoch {
            return None;
        }
        let change = guard.reduce(action);
        let pending = change
            .changed
            .then(|| (DeliveryTicket::acquire(ctx.state), guard.clone()));
        (change, pending)
    };
    if let Some((ticket, snapshot)) = pending {
        ticket
            .deliver(|| {
                if ctx.client.auth_epoch() == ctx.initial_epoch {
                    ctx.callbacks.on_state(snapshot);
                }
            })
            .await;
    }
    (ctx.client.auth_epoch() == ctx.initial_epoch).then_some(change)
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
