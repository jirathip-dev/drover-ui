//! Main `UniFFI` client object exposing `drover-client` reads, writes, cache, and live SSE subscriptions to Swift 6.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use drover_client::{
    BoardState, ClientConfig, DroverClient, EventsQuery, IssueCreateRequest, OpsRepoRequest, QueueAddRequest,
    ReducerAction, SnapshotCache, WatchOptions, commit_refresh_with,
};

use crate::error::FfiError;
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
    client: DroverClient,
    state: Arc<Mutex<BoardState>>,
    cache: Option<SnapshotCache>,
    subscriptions: Mutex<Vec<Weak<Subscription>>>,
}

#[uniffi::export]
impl DroverFfiClient {
    /// Creates a client for `config` and hydrates the reduced state from `cache_path` when present and valid
    /// for the configured server URL and bearer-token identity.
    #[uniffi::constructor]
    pub fn new(config: FfiServerConfig) -> Result<Arc<Self>, FfiError> {
        let client_cfg = ClientConfig {
            base_url: config.base_url,
            bearer_token: config.bearer_token,
            retry_ms: config.retry_ms,
            timeout_secs: config.timeout_secs,
        };
        let client = DroverClient::new(client_cfg)?;
        let cache = config.cache_path.map(SnapshotCache::new);
        let scope = client.cache_scope();
        let mut initial = BoardState::default();
        if let Some(store) = &cache
            && let Ok(Some(cached)) = store.load(&scope)
        {
            initial.reduce(ReducerAction::CacheLoaded(cached));
        }
        Ok(Arc::new(Self {
            client,
            state: Arc::new(Mutex::new(initial)),
            cache,
            subscriptions: Mutex::new(Vec::new()),
        }))
    }

    /// Returns the normalized server base URL.
    #[must_use]
    pub fn base_url(&self) -> String {
        self.client.base_url().to_owned()
    }

    /// Sets the maximum number of live events retained in the reduced board state (clamped to `>= 1`),
    /// immediately trimming any older retained events above the cap.
    pub fn set_max_retained_events(&self, max_events: u32) {
        let cap = usize::try_from(max_events).unwrap_or(usize::MAX).max(1);
        self.lock_state().set_max_retained_events(cap);
    }

    /// Replaces the bearer token for future HTTP and SSE requests, cancelling active subscriptions and
    /// invalidating cached and reduced state if changed.
    pub fn set_bearer_token(&self, token: Option<String>) {
        let active: Vec<Arc<Subscription>>;
        {
            let mut guard = self.lock_state();
            if self.client.bearer_token() == token {
                return;
            }
            active = {
                let mut subs = self.subscriptions.lock().unwrap_or_else(PoisonError::into_inner);
                subs.drain(..).filter_map(|weak| weak.upgrade()).collect()
            };
            for sub in &active {
                sub.cancel();
            }
            self.client.set_bearer_token(token);
            let cap = guard.max_retained_events();
            let next_rev = guard.revision.saturating_add(1);
            *guard = BoardState::default().with_max_retained_events(cap);
            guard.revision = next_rev;
            if let Some(store) = &self.cache {
                store.clear().ok();
            }
        }
        drop(active);
    }

    /// Returns a snapshot of the current reduced board state.
    #[must_use]
    pub fn state(&self) -> FfiBoardState {
        FfiBoardState::from(self.lock_state().clone())
    }

    /// Computes a reorder list for `repo` placing `issue` at the top of the queue.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "UniFFI hands exported methods owned strings"
    )]
    #[must_use]
    pub fn move_to_top_order(&self, repo: String, issue: u64) -> Vec<u64> {
        self.lock_state().move_to_top_order(&repo, issue)
    }

    /// Clears the offline snapshot cache file if configured and invalidates in-flight refresh writes.
    pub fn clear_cache(&self) -> Result<(), FfiError> {
        let _guard = self.lock_state();
        self.client.invalidate_refreshes();
        if let Some(cache) = &self.cache {
            cache.clear()?;
        }
        Ok(())
    }

    /// Fetches a full board snapshot, applies it to the state reducer, updates the offline cache, and returns the state.
    ///
    /// Out-of-order responses from older overlapping refreshes (manual or SSE-triggered) do not overwrite newer
    /// reduced state or cache; sequence checks, state reduction, and cache persistence are serialized under the state mutex.
    pub async fn refresh(&self, done_hours: u64, events_limit: u32) -> Result<FfiBoardState, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        let cache = self.cache.clone();
        let scope = client.cache_scope();
        let cache_gen = cache.as_ref().map(SnapshotCache::generation);
        let seq = client.next_refresh_seq();
        let limit = usize::try_from(events_limit).unwrap_or(drover_client::DEFAULT_EVENTS_LIMIT);
        runtime::run(async move {
            let snapshot = match client.fetch_board_snapshot(done_hours, limit).await {
                Ok(snapshot) => snapshot,
                Err(err) => {
                    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
                    if client.is_current_refresh(seq, &scope) {
                        guard.reduce(ReducerAction::ErrorOccurred(err.to_string()));
                    }
                    return Err(err.into());
                }
            };
            let next = tokio::task::spawn_blocking(move || {
                let (_, next) = commit_refresh_with(&client, &state, seq, &scope, &snapshot, |snap| {
                    if let (Some(store), Some(expected_gen)) = (&cache, cache_gen) {
                        store.save_if_generation(expected_gen, &scope, snap).ok();
                    }
                });
                next
            })
            .await
            .map_err(|err| FfiError::Local {
                message: format!("commit board refresh: {err}"),
            })?;
            Ok(FfiBoardState::from(next))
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
        let options = WatchOptions {
            done_hours,
            events_limit: usize::try_from(events_limit).unwrap_or(drover_client::DEFAULT_EVENTS_LIMIT),
        };
        let _guard = self.lock_state();
        let sub = Subscription::start(
            self.client.clone(),
            self.state.clone(),
            self.cache.clone(),
            options,
            listener,
        )?;
        let mut subs = self.subscriptions.lock().unwrap_or_else(PoisonError::into_inner);
        subs.retain(|weak| weak.strong_count() > 0);
        subs.push(Arc::downgrade(&sub));
        Ok(sub)
    }

    /// `GET /api/v1/health`.
    pub async fn health(&self) -> Result<FfiHealth, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.health().await?.into()) }).await
    }

    /// `GET /api/v1/status`.
    pub async fn status(&self, done_hours: Option<u64>) -> Result<FfiStatusSnapshot, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.status(done_hours).await?.into()) }).await
    }

    /// `GET /api/v1/stats`.
    pub async fn stats(&self) -> Result<FfiDashboardStats, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.stats().await?.into()) }).await
    }

    /// `GET /api/v1/queue`.
    pub async fn queue(
        &self,
        repo: Option<String>,
        all: bool,
        done_hours: Option<u64>,
    ) -> Result<FfiQueueResponse, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.queue(repo.as_deref(), all, done_hours).await?.into()) }).await
    }

    /// `GET /api/v1/lanes`.
    pub async fn lanes(&self, repo: Option<String>) -> Result<Vec<FfiLaneInfo>, FfiError> {
        let client = self.client.clone();
        runtime::run(async move {
            let list = client.lanes(repo.as_deref()).await?;
            Ok(list.into_iter().map(Into::into).collect())
        })
        .await
    }

    /// `GET /api/v1/lanes/{name}/tail`.
    pub async fn lane_tail(&self, name: String, lines: Option<u32>) -> Result<FfiLaneTail, FfiError> {
        let client = self.client.clone();
        let count = lines.and_then(|n| usize::try_from(n).ok());
        runtime::run(async move { Ok(client.lane_tail(&name, count).await?.into()) }).await
    }

    /// `GET /api/v1/asks`.
    pub async fn asks(&self, repo: Option<String>, open: bool) -> Result<Vec<FfiAskRecord>, FfiError> {
        let client = self.client.clone();
        runtime::run(async move {
            let list = client.asks(repo.as_deref(), open).await?;
            Ok(list.into_iter().map(Into::into).collect())
        })
        .await
    }

    /// `GET /api/v1/asks/{id}/images/{name}`.
    pub async fn ask_image(&self, id: String, name: String) -> Result<Vec<u8>, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.ask_image(&id, &name).await?) }).await
    }

    /// `GET /api/v1/events`.
    pub async fn events(
        &self,
        repo: Option<String>,
        limit: Option<u32>,
        before_seq: Option<i64>,
        kinds: Vec<String>,
    ) -> Result<Vec<FfiEventRecord>, FfiError> {
        let client = self.client.clone();
        let query = EventsQuery {
            repo,
            limit: limit.and_then(|n| usize::try_from(n).ok()),
            before_seq,
            kinds,
        };
        runtime::run(async move {
            let list = client.events(&query).await?;
            Ok(list.into_iter().map(Into::into).collect())
        })
        .await
    }

    /// `GET /api/v1/issues`.
    pub async fn issues(&self, repo: Option<String>, open: bool) -> Result<Vec<FfiFleetIssue>, FfiError> {
        let client = self.client.clone();
        runtime::run(async move {
            let list = client.issues(repo.as_deref(), open).await?;
            Ok(list.into_iter().map(Into::into).collect())
        })
        .await
    }

    /// `GET /api/v1/repos/{repo}/prs`.
    pub async fn repo_prs(&self, repo: String, open: bool) -> Result<Vec<FfiHostPr>, FfiError> {
        let client = self.client.clone();
        runtime::run(async move {
            let list = client.repo_prs(&repo, open).await?;
            Ok(list.into_iter().map(Into::into).collect())
        })
        .await
    }

    /// `GET /api/v1/repos/{repo}/prs/{number}/diff`.
    pub async fn pr_diff(&self, repo: String, number: u64) -> Result<String, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.pr_diff(&repo, number).await?.diff) }).await
    }

    /// `GET /api/v1/setup`.
    pub async fn setup(&self, repo: Option<String>) -> Result<FfiSetupSnapshot, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.setup(repo.as_deref()).await?.into()) }).await
    }

    /// `POST /api/v1/asks/{id}/answer` and optimistically updates the reduced state.
    pub async fn answer_ask(
        &self,
        id: String,
        choice: String,
        actor: Option<String>,
    ) -> Result<FfiAskRecord, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        let epoch = client.auth_epoch();
        runtime::run(async move {
            let answered = client.answer_ask(&id, &choice, actor.as_deref()).await?;
            reduce_if_auth_epoch(&client, &state, epoch, ReducerAction::AskAnswered(answered.clone()));
            Ok(answered.into())
        })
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
    ) -> Result<FfiQueueEntry, FfiError> {
        let client = self.client.clone();
        let req = QueueAddRequest {
            repo,
            issue,
            actor,
            spike,
            spike_timebox_secs,
            from_pr: None,
        };
        runtime::run(async move { Ok(client.queue_add(&req).await?.into()) }).await
    }

    /// `DELETE /api/v1/queue/{repo}/{issue}` and removes it from the reduced state.
    pub async fn queue_remove(&self, repo: String, issue: u64) -> Result<bool, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        let epoch = client.auth_epoch();
        runtime::run(async move {
            let res = client.queue_remove(&repo, issue).await?;
            if res.removed {
                reduce_if_auth_epoch(&client, &state, epoch, ReducerAction::QueueItemRemoved { repo, issue });
            }
            Ok(res.removed)
        })
        .await
    }

    /// `POST /api/v1/queue/{repo}/reorder` and reorders local reduced state.
    pub async fn queue_reorder(&self, repo: String, order: Vec<u64>, actor: Option<String>) -> Result<bool, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        let epoch = client.auth_epoch();
        runtime::run(async move {
            let res = client.queue_reorder(&repo, &order, actor.as_deref()).await?;
            if res.ok {
                reduce_if_auth_epoch(&client, &state, epoch, ReducerAction::QueueReordered { repo, order });
            }
            Ok(res.ok)
        })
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
        let client = self.client.clone();
        runtime::run(async move {
            let res = client
                .queue_set_blockers(&repo, issue, &blockers, actor.as_deref())
                .await?;
            Ok(res.ok)
        })
        .await
    }

    /// `POST /api/v1/queue/{repo}/{issue}/park` and updates local reduced state.
    pub async fn queue_set_parked(
        &self,
        repo: String,
        issue: u64,
        parked: bool,
        actor: Option<String>,
    ) -> Result<FfiQueueParkResult, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        let epoch = client.auth_epoch();
        runtime::run(async move {
            let res = client.queue_set_parked(&repo, issue, parked, actor.as_deref()).await?;
            if res.ok {
                reduce_if_auth_epoch(
                    &client,
                    &state,
                    epoch,
                    ReducerAction::QueueItemParked { repo, issue, parked },
                );
            }
            Ok(res.into())
        })
        .await
    }

    /// `POST /api/v1/lanes/{name}/stop`.
    pub async fn lane_stop(&self, name: String, actor: Option<String>) -> Result<FfiLaneActionResult, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.lane_stop(&name, actor.as_deref()).await?.into()) }).await
    }

    /// `POST /api/v1/lanes/{name}/kill`.
    pub async fn lane_kill(&self, name: String, actor: Option<String>) -> Result<FfiLaneActionResult, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.lane_kill(&name, actor.as_deref()).await?.into()) }).await
    }

    /// `POST /api/v1/repos/{repo}/pause` and updates local reduced state.
    pub async fn set_repo_paused(
        &self,
        repo: String,
        paused: bool,
        actor: Option<String>,
    ) -> Result<FfiRepoStatus, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        let epoch = client.auth_epoch();
        runtime::run(async move {
            let info = client.set_repo_paused(&repo, paused, actor.as_deref()).await?;
            reduce_if_auth_epoch(&client, &state, epoch, ReducerAction::RepoPauseUpdated(info.clone()));
            Ok(info.into())
        })
        .await
    }

    /// `POST /api/v1/drive`.
    pub async fn drive(&self, repo: Option<String>) -> Result<Vec<FfiDriveReport>, FfiError> {
        let client = self.client.clone();
        runtime::run(async move {
            let reports = client.drive(repo.as_deref()).await?;
            Ok(reports.into_iter().map(Into::into).collect())
        })
        .await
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
        let client = self.client.clone();
        let req = IssueCreateRequest {
            title,
            body,
            labels,
            enqueue,
            actor,
        };
        runtime::run(async move { Ok(client.create_issue(&repo, &req).await?.into()) }).await
    }

    /// `POST /api/v1/ops/housekeep`.
    pub async fn ops_housekeep(&self) -> Result<String, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.ops_housekeep().await?.to_string()) }).await
    }

    /// `POST /api/v1/ops/mirror-sync`.
    pub async fn ops_mirror_sync(&self, repo: Option<String>, force: Option<bool>) -> Result<String, FfiError> {
        let client = self.client.clone();
        let req = OpsRepoRequest { repo, force };
        runtime::run(async move { Ok(client.ops_mirror_sync(&req).await?.to_string()) }).await
    }

    /// `POST /api/v1/ops/mirror-watch`.
    pub async fn ops_mirror_watch(&self, repo: Option<String>, force: Option<bool>) -> Result<String, FfiError> {
        let client = self.client.clone();
        let req = OpsRepoRequest { repo, force };
        runtime::run(async move { Ok(client.ops_mirror_watch(&req).await?.to_string()) }).await
    }

    /// `POST /api/v1/ops/jobs-run`.
    pub async fn ops_jobs_run(&self, repo: Option<String>, force: Option<bool>) -> Result<String, FfiError> {
        let client = self.client.clone();
        let req = OpsRepoRequest { repo, force };
        runtime::run(async move { Ok(client.ops_jobs_run(&req).await?.to_string()) }).await
    }

    /// `GET /api/v1/jobs`.
    pub async fn jobs(&self, repo: Option<String>) -> Result<Vec<FfiJobRecord>, FfiError> {
        let client = self.client.clone();
        runtime::run(async move {
            let list = client.jobs(repo.as_deref()).await?;
            Ok(list.into_iter().map(Into::into).collect())
        })
        .await
    }

    /// `POST /api/v1/jobs/{repo}/{job}/run`.
    pub async fn run_job(&self, repo: String, job: String, force: bool) -> Result<String, FfiError> {
        let client = self.client.clone();
        runtime::run(async move { Ok(client.run_job(&repo, &job, force).await?.to_string()) }).await
    }
}

impl DroverFfiClient {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, BoardState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn reduce_if_auth_epoch(client: &DroverClient, state: &Mutex<BoardState>, epoch: u64, action: ReducerAction) {
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    if client.auth_epoch() == epoch {
        guard.reduce(action);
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
        let state = Arc::new(Mutex::new(BoardState::default()));
        let seq1 = client.next_refresh_seq();

        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (newer_done_tx, newer_done_rx) = mpsc::channel();

        // Thread 1 passes seq1 and begins saving `older_snap`, pausing inside the save step.
        let (c1, st1, sc1, ca1) = (client.clone(), state.clone(), scope.clone(), cache.clone());
        let t1 = std::thread::spawn(move || {
            let older = sample_snapshot(100, 48);
            commit_refresh_with(&c1, &st1, seq1, &sc1, &older, |snap| {
                entered_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
                ca1.save(&sc1, snap).unwrap();
            })
            .1
        });
        entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();

        // Thread 2 starts a newer refresh (seq2) while Thread 1 is mid-save.
        let seq2 = client.next_refresh_seq();
        let (c2, st2, sc2, ca2) = (client, state, scope.clone(), cache.clone());
        let t2 = std::thread::spawn(move || {
            let newer = sample_snapshot(200, 168);
            let (_, next) = commit_refresh_with(&c2, &st2, seq2, &sc2, &newer, |snap| {
                ca2.save(&sc2, snap).unwrap();
            });
            newer_done_tx.send(()).unwrap();
            next
        });

        // Thread 2 must wait on the mutex while Thread 1's save is still executing.
        assert!(newer_done_rx.recv_timeout(Duration::from_millis(80)).is_err());

        // Release Thread 1 so its older save finishes, then Thread 2 writes the newer snapshot last.
        release_tx.send(()).unwrap();
        let _ = t1.join().unwrap();
        let final_state = t2.join().unwrap();
        newer_done_rx.recv_timeout(Duration::from_secs(3)).unwrap();

        assert_eq!(
            (final_state.snapshot.fetched_at, final_state.snapshot.done_hours),
            (200, 168)
        );
        let persisted = cache.load(&scope).unwrap().unwrap();
        assert_eq!((persisted.fetched_at, persisted.done_hours), (200, 168));
        std::fs::remove_dir_all(&dir).ok();
    }
}
