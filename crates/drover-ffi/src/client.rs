use std::sync::{Arc, Mutex, PoisonError, Weak};

use drover_client::{
    BoardState, BoardStore, ClientConfig, DroverClient, EventsQuery, IssueCreateRequest, OpsRepoRequest,
    QueueAddRequest, ReducerAction, SnapshotCache, WatchOptions,
};

use crate::error::FfiError;
use crate::links::FfiRunBinding;
use crate::models::{
    FfiAskRecord, FfiBoardState, FfiDashboardStats, FfiDriveReport, FfiEventRecord, FfiFleetIssue, FfiHealth,
    FfiHostIssue, FfiHostPr, FfiJobRecord, FfiLaneActionResult, FfiLaneInfo, FfiLaneTail, FfiQueueEntry,
    FfiQueueParkResult, FfiQueueResponse, FfiRepoStatus, FfiServerConfig, FfiSetupSnapshot, FfiStatusSnapshot,
};
use crate::runtime;
use crate::stream::{BoardListener, Subscription};

/// UniFFI-exported stateful Drover client owning the HTTP pool, reduced [`BoardState`], and optional offline cache.
#[derive(uniffi::Object)]
pub struct DroverFfiClient {
    pub(crate) store: Arc<BoardStore>,
    subscriptions: Mutex<Vec<Weak<Subscription>>>,
}

#[uniffi::export]
impl DroverFfiClient {
    /// Creates a client for `config` and hydrates the reduced state from `cache_path` when present and valid for the configured server URL and bearer-token identity.
    #[uniffi::constructor]
    pub fn new(config: FfiServerConfig) -> Result<Arc<Self>, FfiError> {
        let client = DroverClient::new(ClientConfig {
            base_url: config.base_url,
            bearer_token: config.bearer_token,
            retry_ms: config.retry_ms,
            timeout_secs: config.timeout_secs,
        })?;
        Ok(Arc::new(Self {
            store: BoardStore::open(client, config.cache_path.map(SnapshotCache::new)),
            subscriptions: Mutex::default(),
        }))
    }

    /// Returns the normalized server base URL.
    #[must_use]
    pub fn base_url(&self) -> String {
        self.store.client().base_url().to_owned()
    }

    /// Sets the maximum number of live events retained in the reduced board state (clamped to `>= 1`), immediately trimming any older retained events above the cap.
    pub fn set_max_retained_events(&self, max_events: u32) {
        let cap = usize::try_from(max_events).unwrap_or(usize::MAX);
        self.store.lock().set_max_retained_events(cap);
    }

    /// Replaces the bearer token for future HTTP and SSE requests, cancelling active subscriptions and invalidating cached and reduced state if changed.
    pub fn set_bearer_token(&self, token: Option<String>) {
        let mut state = self.store.lock();
        if self.store.client().bearer_token() == token {
            return;
        }
        let mut subscriptions = self.subscriptions.lock().unwrap_or_else(PoisonError::into_inner);
        let active: Vec<_> = subscriptions.drain(..).filter_map(|weak| weak.upgrade()).collect();
        drop(subscriptions);
        for subscription in &active {
            subscription.cancel();
        }
        self.store.client().set_bearer_token(token);
        *state = BoardState {
            revision: state.revision.saturating_add(1),
            ..BoardState::default().with_max_retained_events(state.max_retained_events())
        };
        if let Some(cache) = self.store.cache() {
            cache.clear().ok();
        }
        drop(state);
        drop(active);
    }

    /// Returns a snapshot of the current reduced board state.
    #[must_use]
    pub fn state(&self) -> FfiBoardState {
        let state = self.store.lock().clone();
        state.into()
    }

    #[allow(
        clippy::needless_pass_by_value,
        reason = "UniFFI hands exported methods owned strings"
    )]
    #[must_use]
    /// Computes a reorder list for `repo` placing `issue` at the top of the queue.
    pub fn move_to_top_order(&self, repo: String, issue: u64) -> Vec<u64> {
        self.store.lock().move_to_top_order(&repo, issue)
    }

    /// Clears the offline snapshot cache file if configured and invalidates in-flight refresh writes.
    pub fn clear_cache(&self) -> Result<(), FfiError> {
        let _guard = self.store.lock();
        self.store.client().invalidate_refreshes();
        self.store.cache().map_or(Ok(()), SnapshotCache::clear)
    }

    /// Fetches a full board snapshot, applies it to the state reducer, updates the offline cache, and returns the state.
    pub async fn refresh(&self, done_hours: u64, events_limit: u32) -> Result<FfiBoardState, FfiError> {
        let store = self.store.clone();
        let refresh = store.begin_refresh();
        let limit = watch_options(done_hours, events_limit).events_limit;
        runtime::run(async move {
            let fetched = store.client().fetch_board_snapshot(done_hours, limit).await;
            let snapshot = fetched.inspect_err(|err| {
                let mut state = store.lock();
                if store.is_current(&refresh) {
                    state.reduce(ReducerAction::ErrorOccurred(err.to_string()));
                }
            })?;
            let commit = move || {
                let save = |snap: &_| store.persist(&refresh, snap, || true);
                store.commit(&refresh, &snapshot, save).1
            };
            let next = tokio::task::spawn_blocking(commit).await;
            next.map(Into::into).map_err(|err| FfiError::Local {
                message: format!("commit board refresh: {err}"),
            })
        })
        .await
    }

    /// Starts a reconnecting SSE subscription on `/api/v1/stream`, delivering reduced state updates to `listener`.
    pub fn subscribe(
        &self,
        done_hours: u64,
        events_limit: u32,
        listener: Arc<dyn BoardListener>,
    ) -> Result<Arc<Subscription>, FfiError> {
        let _guard = self.store.lock();
        let options = watch_options(done_hours, events_limit);
        let subscription = Subscription::start(self.store.clone(), options, listener)?;
        let mut subscriptions = self.subscriptions.lock().unwrap_or_else(PoisonError::into_inner);
        subscriptions.retain(|weak| weak.strong_count() > 0);
        subscriptions.push(Arc::downgrade(&subscription));
        Ok(subscription)
    }

    /// `GET /api/v1/health`.
    pub async fn health(&self) -> Result<FfiHealth, FfiError> {
        self.call(async |c| c.health().await, Into::into).await
    }

    /// `GET /api/v1/status`.
    pub async fn status(&self, done_hours: Option<u64>) -> Result<FfiStatusSnapshot, FfiError> {
        self.call(async move |c| c.status(done_hours).await, Into::into).await
    }

    /// `GET /api/v1/stats`.
    pub async fn stats(&self) -> Result<FfiDashboardStats, FfiError> {
        self.call(async |c| c.stats().await, Into::into).await
    }

    /// `GET /api/v1/queue`.
    pub async fn queue(
        &self,
        repo: Option<String>,
        all: bool,
        done_hours: Option<u64>,
    ) -> Result<FfiQueueResponse, FfiError> {
        let request = async move |c: DroverClient| c.queue(repo.as_deref(), all, done_hours).await;
        self.call(request, Into::into).await
    }

    /// `GET /api/v1/lanes`.
    pub async fn lanes(&self, repo: Option<String>) -> Result<Vec<FfiLaneInfo>, FfiError> {
        self.call(async move |c| c.lanes(repo.as_deref()).await, list).await
    }

    /// `GET /api/v1/lanes/{name}/tail`.
    pub async fn lane_tail(&self, name: String, lines: Option<u32>) -> Result<FfiLaneTail, FfiError> {
        let count = lines.and_then(|n| usize::try_from(n).ok());
        self.call(async move |c| c.lane_tail(&name, count).await, Into::into)
            .await
    }

    /// `GET /api/v1/asks`.
    pub async fn asks(&self, repo: Option<String>, open: bool) -> Result<Vec<FfiAskRecord>, FfiError> {
        self.call(async move |c| c.asks(repo.as_deref(), open).await, list)
            .await
    }

    /// `GET /api/v1/asks/{id}/images/{name}`.
    pub async fn ask_image(&self, id: String, name: String) -> Result<Vec<u8>, FfiError> {
        self.call(async move |c| c.ask_image(&id, &name).await, list).await
    }

    /// The picture at a pet's `sheet` path.
    pub async fn pet_sheet(&self, sheet: String) -> Result<Vec<u8>, FfiError> {
        self.call(async move |c| c.pet_sheet(&sheet).await, list).await
    }

    /// `GET /api/v1/events`.
    pub async fn events(
        &self,
        repo: Option<String>,
        limit: Option<u32>,
        before_seq: Option<i64>,
        kinds: Vec<String>,
    ) -> Result<Vec<FfiEventRecord>, FfiError> {
        let query = EventsQuery {
            repo,
            limit: limit.and_then(|n| usize::try_from(n).ok()),
            before_seq,
            kinds,
        };
        self.call(async move |c| c.events(&query).await, list).await
    }

    /// `GET /api/v1/issues`.
    pub async fn issues(&self, repo: Option<String>, open: bool) -> Result<Vec<FfiFleetIssue>, FfiError> {
        self.call(async move |c| c.issues(repo.as_deref(), open).await, list)
            .await
    }

    /// `GET /api/v1/repos/{repo}/prs`.
    pub async fn repo_prs(&self, repo: String, open: bool) -> Result<Vec<FfiHostPr>, FfiError> {
        self.call(async move |c| c.repo_prs(&repo, open).await, list).await
    }

    /// `GET /api/v1/repos/{repo}/prs/{number}/diff`.
    pub async fn pr_diff(&self, repo: String, number: u64) -> Result<String, FfiError> {
        self.call(async move |c| c.pr_diff(&repo, number).await, |res| res.diff)
            .await
    }

    /// `GET /api/v1/setup`.
    pub async fn setup(&self, repo: Option<String>) -> Result<FfiSetupSnapshot, FfiError> {
        self.call(async move |c| c.setup(repo.as_deref()).await, Into::into)
            .await
    }

    /// `POST /api/v1/asks/{id}/answer` and optimistically updates the reduced state.
    pub async fn answer_ask(
        &self,
        id: String,
        choice: String,
        actor: Option<String>,
    ) -> Result<FfiAskRecord, FfiError> {
        self.mutate(
            async move |c| c.answer_ask(&id, &choice, actor.as_deref()).await,
            |ask| Some(ReducerAction::AskAnswered(ask.clone())),
            Into::into,
        )
        .await
    }

    /// Marks a pull request ready. This does not merge, approve or link it.
    pub async fn mark_pr_ready(&self, repo: String, number: u64) -> Result<(), FfiError> {
        self.call(async move |c| c.mark_pr_ready(&repo, number).await, drop)
            .await
    }

    /// `POST /api/v1/queue`.
    pub async fn queue_add(
        &self,
        repo: String,
        issue: u64,
        spike: bool,
        spike_timebox_secs: Option<u64>,
        actor: Option<String>,
        from_pr: Option<u64>,
    ) -> Result<FfiQueueEntry, FfiError> {
        let req = QueueAddRequest {
            repo,
            issue,
            actor,
            spike,
            spike_timebox_secs,
            from_pr,
        };
        self.call(async move |c| c.queue_add(&req).await, Into::into).await
    }

    /// `DELETE /api/v1/queue/{repo}/{issue}` and removes it from the reduced state.
    pub async fn queue_remove(&self, repo: String, issue: u64) -> Result<bool, FfiError> {
        let removed = ReducerAction::QueueItemRemoved {
            repo: repo.clone(),
            issue,
        };
        self.mutate(
            async move |c| c.queue_remove(&repo, issue).await,
            |res| res.removed.then_some(removed),
            |res| res.removed,
        )
        .await
    }

    /// `POST /api/v1/queue/{repo}/reorder` and reorders local reduced state.
    pub async fn queue_reorder(&self, repo: String, order: Vec<u64>, actor: Option<String>) -> Result<bool, FfiError> {
        let reordered = ReducerAction::QueueReordered {
            repo: repo.clone(),
            order: order.clone(),
        };
        self.mutate(
            async move |c| c.queue_reorder(&repo, &order, actor.as_deref()).await,
            |res| res.ok.then_some(reordered),
            |res| res.ok,
        )
        .await
    }

    /// `POST /api/v1/queue/{repo}/{issue}/blockers`.
    pub async fn queue_set_blockers(
        &self,
        repo: String,
        issue: u64,
        blockers: Vec<u64>,
        actor: Option<String>,
    ) -> Result<bool, FfiError> {
        let request =
            async move |c: DroverClient| c.queue_set_blockers(&repo, issue, &blockers, actor.as_deref()).await;
        self.call(request, |res| res.ok).await
    }

    /// `POST /api/v1/queue/{repo}/{issue}/park` and updates local reduced state.
    pub async fn queue_set_parked(
        &self,
        repo: String,
        issue: u64,
        parked: bool,
        actor: Option<String>,
    ) -> Result<FfiQueueParkResult, FfiError> {
        let updated = ReducerAction::QueueItemParked {
            repo: repo.clone(),
            issue,
            parked,
        };
        self.mutate(
            async move |c| c.queue_set_parked(&repo, issue, parked, actor.as_deref()).await,
            |res| res.ok.then_some(updated),
            Into::into,
        )
        .await
    }

    /// `POST /api/v1/lanes/{name}/stop`.
    pub async fn lane_stop(&self, name: String, actor: Option<String>) -> Result<FfiLaneActionResult, FfiError> {
        self.call(async move |c| c.lane_stop(&name, actor.as_deref()).await, Into::into)
            .await
    }

    /// `POST /api/v1/lanes/{name}/kill`.
    pub async fn lane_kill(&self, name: String, actor: Option<String>) -> Result<FfiLaneActionResult, FfiError> {
        self.call(async move |c| c.lane_kill(&name, actor.as_deref()).await, Into::into)
            .await
    }

    /// Re-reads lanes and sends stop or kill only while `run` still owns the lane name.
    pub async fn lane_control_bound(
        &self,
        run: FfiRunBinding,
        kill: bool,
        actor: Option<String>,
    ) -> Result<FfiLaneActionResult, FfiError> {
        let request = async move |c: DroverClient| c.lane_control_bound(&run, kill, actor.as_deref()).await;
        self.call(request, Into::into).await
    }

    /// `POST /api/v1/repos/{repo}/pause` and updates local reduced state.
    pub async fn set_repo_paused(
        &self,
        repo: String,
        paused: bool,
        actor: Option<String>,
    ) -> Result<FfiRepoStatus, FfiError> {
        self.mutate(
            async move |c| c.set_repo_paused(&repo, paused, actor.as_deref()).await,
            |info| Some(ReducerAction::RepoPauseUpdated(info.clone())),
            Into::into,
        )
        .await
    }

    /// `POST /api/v1/drive`.
    pub async fn drive(&self, repo: Option<String>) -> Result<Vec<FfiDriveReport>, FfiError> {
        self.call(async move |c| c.drive(repo.as_deref()).await, list).await
    }

    /// `POST /api/v1/repos/{repo}/issues`.
    pub async fn create_issue(
        &self,
        repo: String,
        title: String,
        body: String,
        labels: Vec<String>,
        enqueue: bool,
        actor: Option<String>,
    ) -> Result<FfiHostIssue, FfiError> {
        let req = IssueCreateRequest {
            title,
            body,
            labels,
            enqueue,
            actor,
        };
        self.call(async move |c| c.create_issue(&repo, &req).await, Into::into)
            .await
    }

    /// `POST /api/v1/ops/housekeep`.
    pub async fn ops_housekeep(&self) -> Result<String, FfiError> {
        self.call(async |c| c.ops_housekeep().await, |res| res.to_string())
            .await
    }

    /// `POST /api/v1/ops/mirror-sync`.
    pub async fn ops_mirror_sync(&self, repo: Option<String>, force: Option<bool>) -> Result<String, FfiError> {
        let req = OpsRepoRequest { repo, force };
        self.call(async move |c| c.ops_mirror_sync(&req).await, |res| res.to_string())
            .await
    }

    /// `POST /api/v1/ops/mirror-watch`.
    pub async fn ops_mirror_watch(&self, repo: Option<String>, force: Option<bool>) -> Result<String, FfiError> {
        let req = OpsRepoRequest { repo, force };
        self.call(async move |c| c.ops_mirror_watch(&req).await, |res| res.to_string())
            .await
    }

    /// `POST /api/v1/ops/jobs-run`.
    pub async fn ops_jobs_run(&self, repo: Option<String>, force: Option<bool>) -> Result<String, FfiError> {
        let req = OpsRepoRequest { repo, force };
        self.call(async move |c| c.ops_jobs_run(&req).await, |res| res.to_string())
            .await
    }

    /// `GET /api/v1/jobs`.
    pub async fn jobs(&self, repo: Option<String>) -> Result<Vec<FfiJobRecord>, FfiError> {
        self.call(async move |c| c.jobs(repo.as_deref()).await, list).await
    }

    /// `POST /api/v1/jobs/{repo}/{job}/run`.
    pub async fn run_job(&self, repo: String, job: String, force: bool) -> Result<String, FfiError> {
        let request = async move |c: DroverClient| c.job_run(&repo, &job, force).await;
        self.call(request, |res| res.to_string()).await
    }
}

impl DroverFfiClient {
    pub(crate) async fn call<T, R, Fut>(
        &self,
        request: impl FnOnce(DroverClient) -> Fut + Send + 'static,
        convert: impl FnOnce(T) -> R + Send + 'static,
    ) -> Result<R, FfiError>
    where
        Fut: Future<Output = Result<T, FfiError>> + Send,
        R: Send + 'static,
    {
        self.mutate(request, |_| None, convert).await
    }

    pub(crate) async fn mutate<T, R, Fut>(
        &self,
        request: impl FnOnce(DroverClient) -> Fut + Send + 'static,
        action: impl FnOnce(&T) -> Option<ReducerAction> + Send + 'static,
        convert: impl FnOnce(T) -> R + Send + 'static,
    ) -> Result<R, FfiError>
    where
        Fut: Future<Output = Result<T, FfiError>> + Send,
        R: Send + 'static,
    {
        let store = self.store.clone();
        let epoch = store.client().auth_epoch();
        runtime::run(async move {
            let value = request(store.client().clone()).await?;
            if let Some(action) = action(&value) {
                let mut state = store.lock();
                if store.client().auth_epoch() == epoch {
                    state.reduce(action);
                }
            }
            Ok(convert(value))
        })
        .await
    }
}

fn list<T, R: From<T>>(items: Vec<T>) -> Vec<R> {
    items.into_iter().map(Into::into).collect()
}

fn watch_options(done_hours: u64, events_limit: u32) -> WatchOptions {
    WatchOptions {
        done_hours,
        events_limit: usize::try_from(events_limit).unwrap_or(drover_client::DEFAULT_EVENTS_LIMIT),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit tests fail loudly on unexpected errors")]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use drover_client::BoardSnapshot;

    use super::*;

    fn sample_snapshot(fetched_at: i64, done_hours: u64) -> BoardSnapshot {
        BoardSnapshot {
            fetched_at,
            done_hours,
            ..BoardSnapshot::default()
        }
    }

    #[test]
    fn commit_refresh_serializes_older_cache_save_before_newer_commit() {
        let dir = std::env::temp_dir().join(format!("drover-ffi-serialize-{}", std::process::id()));
        let cache = SnapshotCache::new(dir.join("cache.json"));
        let client = DroverClient::new(ClientConfig::new("http://127.0.0.1:7780")).unwrap();
        let scope = client.cache_scope();
        let store = BoardStore::open(client, None);
        let older_refresh = store.begin_refresh();

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (newer_done_tx, newer_done_rx) = mpsc::channel();

        let (st1, sc1, ca1) = (store.clone(), scope.clone(), cache.clone());
        let t1 = std::thread::spawn(move || {
            let older = sample_snapshot(100, 48);
            st1.commit(&older_refresh, &older, |snap| {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(15)).unwrap();
                ca1.save(&sc1, snap).unwrap();
            })
            .1
        });
        entered_rx.recv_timeout(Duration::from_secs(15)).unwrap();

        let newer_refresh = store.begin_refresh();
        let (st2, sc2, ca2) = (store, scope.clone(), cache.clone());
        let (t2_started_tx, t2_started_rx) = mpsc::channel();
        let t2 = std::thread::spawn(move || {
            let newer = sample_snapshot(200, 168);
            t2_started_tx.send(()).unwrap();
            let (_, next) = st2.commit(&newer_refresh, &newer, |snap| {
                ca2.save(&sc2, snap).unwrap();
            });
            newer_done_tx.send(()).unwrap();
            next
        });
        t2_started_rx.recv_timeout(Duration::from_secs(15)).unwrap();

        assert!(newer_done_rx.recv_timeout(Duration::from_millis(10)).is_err());

        release_tx.send(()).unwrap();
        let _ = t1.join().unwrap();
        let final_state = t2.join().unwrap();
        newer_done_rx.recv_timeout(Duration::from_secs(15)).unwrap();

        assert_eq!(
            (final_state.snapshot.fetched_at, final_state.snapshot.done_hours),
            (200, 168)
        );
        let persisted = cache.load(&scope).unwrap().unwrap();
        assert_eq!((persisted.fetched_at, persisted.done_hours), (200, 168));
        std::fs::remove_dir_all(&dir).ok();
    }

    struct Silent;

    impl BoardListener for Silent {
        fn on_state(&self, _: crate::models::FfiBoardState) {}
        fn on_connection(&self, _: crate::models::FfiConnectionState) {}
        fn on_event(&self, _: crate::models::FfiStreamEvent) {}
        fn on_end(&self, _: Option<FfiError>) {}
    }

    #[test]
    fn subscribe_prunes_dropped_handles_and_keeps_live_ones() {
        let client = DroverFfiClient::new(FfiServerConfig {
            base_url: "http://127.0.0.1:9".into(),
            bearer_token: None,
            retry_ms: 60_000,
            timeout_secs: 1,
            cache_path: None,
        })
        .unwrap();
        let tracked = || {
            let subs = client.subscriptions.lock().unwrap();
            (subs.len(), subs.iter().filter(|w| w.upgrade().is_some()).count())
        };
        let first = client.subscribe(24, 10, Arc::new(Silent)).unwrap();
        let dropped = client.subscribe(24, 10, Arc::new(Silent)).unwrap();
        drop(dropped);
        let third = client.subscribe(24, 10, Arc::new(Silent)).unwrap();
        assert_eq!(tracked(), (2, 2));
        client.set_bearer_token(Some("rotated".into()));
        assert_eq!(tracked(), (0, 0));
        drop((first, third));
    }
}
