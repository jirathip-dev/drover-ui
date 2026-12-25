use std::collections::BTreeSet;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::cache::{CacheScope, SnapshotCache};
use crate::client::{DroverClient, extract_error_message};
use crate::error::ClientError;
use crate::models::{DEFAULT_DONE_HOURS, DEFAULT_EVENTS_LIMIT};
use crate::sse::{SseEvent, SseParser};
use crate::state::{BoardSnapshot, BoardState, ConnectionState, ReducerAction, StateChange};

const REFUSAL_BODY_CAP: usize = 64 << 10;

const REFUSAL_BODY_BUDGET: Duration = Duration::from_secs(5);

/// Monotonic sequence tracker preventing older `/setup` responses (from either standalone setup refreshes or full board refreshes) from overwriting fresher setup data without cancelling concurrent board refreshes.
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

    /// Commits `seq` and returns `true` iff no newer setup sequence has already been applied.  Call while holding the [`BoardState`] mutex right before updating `snapshot.setup`.
    pub fn try_commit(&self, seq: u64) -> bool {
        let prev = self.applied.fetch_max(seq, Ordering::SeqCst);
        seq > prev
    }

    fn is_stale(&self, seq: u64) -> bool {
        seq <= self.applied.load(Ordering::SeqCst)
    }
}

#[cfg(kani)]
#[path = "stream_kani.rs"]
mod kani_proofs;

/// Options controlling [`BoardStore::watch`] and [`BoardStore::refresh`].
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

/// Sink receiving lifecycle callbacks from [`BoardStore::watch`], [`BoardStore::refresh`], or [`BoardStore::update`].
pub trait StreamCallbacks: Send + Sync {
    fn on_state(&self, state: BoardState);
    fn on_connection(&self, state: ConnectionState);
    fn on_event(&self, event: SseEvent);
    fn on_end(&self, error: Option<ClientError>);
}

/// Identity of one board refresh; a newer refresh, invalidation, or credential change supersedes it.
#[derive(Debug, Clone)]
pub struct RefreshTicket {
    seq: u64,
    scope: CacheScope,
    epoch: u64,
    cache_generation: Option<u64>,
}

/// Reduced board of one client session, shared by its refreshes, live stream, and optimistic writes.
pub struct BoardStore {
    client: DroverClient,
    cache: Option<SnapshotCache>,
    state: Mutex<BoardState>,
    /// Orders standalone `/setup` refreshes against full board refreshes.
    pub setup_clock: SetupClock,
    deliveries: DeliveryQueue,
}

impl BoardStore {
    /// Creates a store for `client`, hydrated (and marked stale) from `cache` when it holds a snapshot for the client's scope.
    #[must_use]
    pub fn open(client: DroverClient, cache: Option<SnapshotCache>) -> Arc<Self> {
        let mut state = BoardState::default();
        let cached = cache.as_ref().and_then(|cache| cache.load(&client.cache_scope()).ok());
        if let Some(snapshot) = cached.flatten() {
            state.reduce(ReducerAction::CacheLoaded(snapshot));
        }
        Arc::new(Self {
            client,
            cache,
            state: Mutex::new(state),
            setup_clock: SetupClock::default(),
            deliveries: DeliveryQueue::default(),
        })
    }

    /// Returns the client this store refreshes from.
    #[must_use]
    pub fn client(&self) -> &DroverClient {
        &self.client
    }

    /// Returns the offline cache this store persists to, if any.
    #[must_use]
    pub const fn cache(&self) -> Option<&SnapshotCache> {
        self.cache.as_ref()
    }

    /// Locks the reduced state; callbacks run without this lock held.
    pub fn lock(&self) -> MutexGuard<'_, BoardState> {
        lock_unpoisoned(&self.state)
    }

    /// Reserves the newest refresh identity before its first request is sent.
    #[must_use]
    pub fn begin_refresh(&self) -> RefreshTicket {
        RefreshTicket {
            seq: self.client.next_refresh_seq(),
            scope: self.client.cache_scope(),
            epoch: self.client.auth_epoch(),
            cache_generation: self.cache.as_ref().map(SnapshotCache::generation),
        }
    }

    /// Discards refreshes still in flight; call inside [`Self::update`] so an optimistic write is not overwritten by an older snapshot.
    pub fn supersede_refreshes(&self) {
        self.client.next_refresh_seq();
    }

    /// Returns `true` while no newer refresh, invalidation, or credential change has superseded `refresh`.
    #[must_use]
    pub fn is_current(&self, refresh: &RefreshTicket) -> bool {
        self.client.is_current_refresh(refresh.seq, &refresh.scope)
    }

    /// Reduces `snapshot` and runs `save` under one state lock if `refresh` is still current, returning whether it applied and the resulting state.
    pub fn commit(
        &self,
        refresh: &RefreshTicket,
        snapshot: &BoardSnapshot,
        save: impl FnOnce(&BoardSnapshot),
    ) -> (bool, BoardState) {
        let mut state = self.lock();
        let applied = self.is_current(refresh);
        if applied {
            state.reduce(ReducerAction::SnapshotReceived(snapshot.clone()));
            self.client.mark_refresh_committed(refresh.seq);
            save(snapshot);
        }
        (applied, state.clone())
    }

    /// Writes `snapshot` to the offline cache unless it was cleared since `refresh` began or `is_current()` is false.
    pub fn persist(&self, refresh: &RefreshTicket, snapshot: &BoardSnapshot, is_current: impl FnOnce() -> bool) {
        if let Some((cache, generation)) = self.cache.as_ref().zip(refresh.cache_generation) {
            cache
                .save_if_current(generation, &refresh.scope, snapshot, is_current)
                .ok();
        }
    }

    /// Refreshes the full board over HTTP, then reduces, persists, and delivers it only while `is_current()` holds and `options()` is unchanged.
    pub async fn refresh(
        self: &Arc<Self>,
        options: impl Fn() -> WatchOptions,
        is_current: impl Fn() -> bool,
        callbacks: &dyn StreamCallbacks,
    ) -> Result<(), ClientError> {
        let refresh = self.begin_refresh();
        let wanted = options();
        let applies = || is_current() && options() == wanted;
        let reserve_setup = || self.setup_clock.begin();
        let fetched = self
            .client
            .fetch_board_reserving_setup(wanted.done_hours, wanted.events_limit, reserve_setup);
        match Box::pin(fetched).await {
            Ok((snapshot, setup_seq)) => {
                if let Some(delivery) = self.reduce_snapshot(&refresh, applies, snapshot, setup_seq) {
                    delivery.ticket.wait_turn().await;
                    self.persist_latest(&refresh, &delivery.state.snapshot).await;
                    delivery.send(callbacks, || self.is_authorized(refresh.epoch)).await;
                }
                Ok(())
            }
            Err(err) => self.fail_refresh(&refresh, applies, callbacks, err).await,
        }
    }

    /// Mutates the state under its lock and, when `mutate` reports a change, delivers it in strict reduction order after releasing the lock.
    pub async fn update<R>(
        &self,
        callbacks: &dyn StreamCallbacks,
        mutate: impl FnOnce(&mut BoardState) -> (bool, R),
    ) -> R {
        let mutate = |state: &mut BoardState| {
            let (changed, result) = mutate(state);
            (StateChange::only_changed(changed), result)
        };
        self.reduce_and_deliver(callbacks, || true, mutate).await
    }

    /// Drives `/api/v1/stream` with reconnects, refreshing on `update` and reconnect, until a terminal error or credential change.
    pub async fn watch<F>(self: &Arc<Self>, options: F, callbacks: &dyn StreamCallbacks)
    where
        F: Fn() -> WatchOptions + Send + Sync,
    {
        let epoch = self.client.auth_epoch();
        let mut auth = self.client.subscribe_auth();
        let rotated = async {
            auth.wait_for(|auth| auth.epoch != epoch).await.ok();
        };
        let watch = Watch {
            store: self,
            epoch,
            options,
            callbacks,
        };
        tokio::select! {
            biased;
            () = rotated => {}
            () = watch.run() => {}
        }
    }

    fn is_authorized(&self, epoch: u64) -> bool {
        self.client.auth_epoch() == epoch
    }

    fn reduce_snapshot(
        &self,
        refresh: &RefreshTicket,
        applies: impl FnOnce() -> bool,
        mut snapshot: BoardSnapshot,
        setup_seq: u64,
    ) -> Option<Delivery<'_>> {
        let mut state = self.lock();
        if !applies() || !self.is_current(refresh) {
            return None;
        }
        let superseded = if snapshot.setup_error.is_none() {
            !self.setup_clock.try_commit(setup_seq)
        } else {
            self.setup_clock.is_stale(setup_seq)
        };
        if superseded {
            snapshot.setup.clone_from(&state.snapshot.setup);
            snapshot.setup_error.clone_from(&state.snapshot.setup_error);
        }
        let change = state.reduce(ReducerAction::SnapshotReceived(snapshot));
        self.client.mark_refresh_committed(refresh.seq);
        self.deliveries.enqueue(change, &state)
    }

    async fn persist_latest(self: &Arc<Self>, refresh: &RefreshTicket, snapshot: &BoardSnapshot) {
        if self.cache.is_none() {
            return;
        }
        let (store, refresh, snapshot) = (Arc::clone(self), refresh.clone(), snapshot.clone());
        let save = move || {
            let latest = || store.client.is_latest_committed_refresh(refresh.seq, &refresh.scope);
            store.persist(&refresh, &snapshot, latest);
        };
        tokio::task::spawn_blocking(save).await.ok();
    }

    async fn fail_refresh(
        &self,
        refresh: &RefreshTicket,
        applies: impl Fn() -> bool,
        callbacks: &dyn StreamCallbacks,
        err: ClientError,
    ) -> Result<(), ClientError> {
        let record = |state: &mut BoardState| {
            if applies() && self.is_current(refresh) {
                return (state.reduce(ReducerAction::ErrorOccurred(err.to_string())), true);
            }
            let refused = err.stops_stream() && self.client.cache_scope() == refresh.scope;
            (StateChange::default(), refused)
        };
        let live = || self.is_authorized(refresh.epoch);
        if self.reduce_and_deliver(callbacks, live, record).await {
            Err(err)
        } else {
            Ok(())
        }
    }

    async fn reduce_and_deliver<R>(
        &self,
        callbacks: &dyn StreamCallbacks,
        live: impl Fn() -> bool,
        mutate: impl FnOnce(&mut BoardState) -> (StateChange, R),
    ) -> R {
        let (result, delivery) = {
            let mut state = self.lock();
            let (change, result) = mutate(&mut state);
            (result, self.deliveries.enqueue(change, &state))
        };
        if let Some(delivery) = delivery {
            delivery.send(callbacks, live).await;
        }
        result
    }
}

struct Watch<'a, F> {
    store: &'a Arc<BoardStore>,
    epoch: u64,
    options: F,
    callbacks: &'a dyn StreamCallbacks,
}

impl<F: Fn() -> WatchOptions + Send + Sync> Watch<'_, F> {
    fn is_live(&self) -> bool {
        self.store.is_authorized(self.epoch)
    }

    async fn run(&self) {
        let mut last_id = self.store.lock().last_event_id.clone().unwrap_or_default();
        let mut resuming = false;
        let mut live = self.connection_changed(ConnectionState::Connecting).await;
        while live {
            let outcome = self.attempt(&mut last_id, resuming).await;
            resuming = true;
            live = self.settle(outcome).await;
            if live {
                tokio::time::sleep(self.store.client.retry_delay()).await;
            }
        }
    }

    async fn settle(&self, outcome: Result<(), ClientError>) -> bool {
        let Err(err) = outcome else {
            return self.connection_changed(ConnectionState::Reconnecting).await;
        };
        let stops = err.stops_stream();
        let next = match err {
            _ if stops => ConnectionState::Disconnected,
            ClientError::Network { offline: true, .. } => ConnectionState::Offline,
            _ => ConnectionState::Reconnecting,
        };
        let recorded = self.reduce(ReducerAction::ErrorOccurred(err.to_string())).await;
        let live = recorded.is_some() && self.connection_changed(next).await;
        if live && stops {
            self.callbacks.on_end(Some(err));
        }
        live && !stops
    }

    async fn attempt(&self, last_id: &mut String, resuming: bool) -> Result<(), ClientError> {
        let mut request = self
            .store
            .client
            .request(reqwest::Method::GET, "/stream")
            .header("accept", "text/event-stream");
        if resuming && !last_id.is_empty() {
            request = request.header("last-event-id", last_id.as_str());
        }
        let mut response = open_stream(request).await?;
        if !self
            .step(ReducerAction::ConnectionChanged(ConnectionState::Live))
            .await?
        {
            return Ok(());
        }
        let mut parser = SseParser::new(last_id);
        while let Some(chunk) = response.chunk().await? {
            for event in parser.feed_events(&chunk) {
                if !self.is_live() {
                    return Ok(());
                }
                parser.last_id().clone_into(last_id);
                self.callbacks.on_event(event.clone());
                if !self.step(ReducerAction::SseEventReceived(event)).await? {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    async fn step(&self, action: ReducerAction) -> Result<bool, ClientError> {
        let change = self.reduce(action).await;
        if change.is_some_and(|change| change.should_refresh) {
            self.store
                .refresh(&self.options, || self.is_live(), self.callbacks)
                .await?;
        }
        Ok(self.is_live())
    }

    async fn connection_changed(&self, next: ConnectionState) -> bool {
        self.reduce(ReducerAction::ConnectionChanged(next)).await.is_some()
    }

    async fn reduce(&self, action: ReducerAction) -> Option<StateChange> {
        let reduce = |state: &mut BoardState| {
            let change = self.is_live().then(|| state.reduce(action));
            (change.unwrap_or_default(), change)
        };
        let change = self.store.reduce_and_deliver(self.callbacks, || self.is_live(), reduce);
        change.await.filter(|_| self.is_live())
    }
}

async fn open_stream(request: reqwest::RequestBuilder) -> Result<reqwest::Response, ClientError> {
    let response = request.send().await?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = read_refusal_body(response, REFUSAL_BODY_CAP, REFUSAL_BODY_BUDGET).await;
    Err(ClientError::Http {
        status: status.as_u16(),
        message: extract_error_message(&body),
    })
}

async fn read_refusal_body(mut response: reqwest::Response, cap: usize, budget: Duration) -> Vec<u8> {
    let mut out = Vec::new();
    let read = async {
        while out.len() < cap
            && let Some(chunk) = response.chunk().await.ok().flatten()
        {
            out.extend_from_slice(&chunk);
        }
    };
    tokio::time::timeout(budget, read).await.ok();
    out.truncate(cap);
    out
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct DeliveryQueue {
    pending: Mutex<BTreeSet<u64>>,
    turn: tokio::sync::Notify,
}

impl DeliveryQueue {
    fn ticket(&self) -> DeliveryTicket<'_> {
        let mut pending = lock_unpoisoned(&self.pending);
        let number = pending.last().map_or(0, |last| last + 1);
        pending.insert(number);
        DeliveryTicket { queue: self, number }
    }

    fn enqueue(&self, change: StateChange, state: &BoardState) -> Option<Delivery<'_>> {
        change.changed.then(|| Delivery {
            ticket: self.ticket(),
            connection: change.connection_changed.then_some(state.connection),
            state: state.clone(),
        })
    }
}

struct DeliveryTicket<'a> {
    queue: &'a DeliveryQueue,
    number: u64,
}

impl DeliveryTicket<'_> {
    async fn wait_turn(&self) {
        loop {
            let mut turn = pin!(self.queue.turn.notified());
            turn.as_mut().enable();
            if lock_unpoisoned(&self.queue.pending).first() == Some(&self.number) {
                return;
            }
            turn.await;
        }
    }
}

impl Drop for DeliveryTicket<'_> {
    fn drop(&mut self) {
        lock_unpoisoned(&self.queue.pending).remove(&self.number);
        self.queue.turn.notify_waiters();
    }
}

struct Delivery<'a> {
    ticket: DeliveryTicket<'a>,
    connection: Option<ConnectionState>,
    state: BoardState,
}

impl Delivery<'_> {
    async fn send(self, callbacks: &dyn StreamCallbacks, live: impl Fn() -> bool) {
        self.ticket.wait_turn().await;
        if let Some(connection) = self.connection
            && live()
        {
            callbacks.on_connection(connection);
        }
        if live() {
            callbacks.on_state(self.state);
        }
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
