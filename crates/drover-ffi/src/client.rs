//! Main `UniFFI` client object exposing `drover-client` reads, writes, cache, and live SSE subscriptions to Swift 6.

use std::sync::{Arc, Mutex, PoisonError};

use drover_client::{
    BoardState, ClientConfig, DroverClient, EventsQuery, IssueCreateRequest, QueueAddRequest, ReducerAction,
    SnapshotCache, WatchOptions,
};

use crate::error::FfiError;
use crate::models::{
    FfiAskRecord, FfiBoardState, FfiDashboardStats, FfiDriveReport, FfiEventRecord, FfiFleetIssue, FfiHealth,
    FfiHostIssue, FfiHostPr, FfiLaneActionResult, FfiLaneInfo, FfiLaneTail, FfiQueueEntry, FfiQueueParkResult,
    FfiQueueResponse, FfiRepoStatus, FfiServerConfig, FfiSetupSnapshot, FfiStatusSnapshot,
};
use crate::runtime;
use crate::stream::{BoardListener, Subscription};

/// UniFFI-exported stateful Drover client owning the HTTP pool, reduced [`BoardState`], and optional offline cache.
#[derive(uniffi::Object)]
pub struct DroverFfiClient {
    client: DroverClient,
    state: Arc<Mutex<BoardState>>,
    cache: Option<SnapshotCache>,
}

#[uniffi::export]
impl DroverFfiClient {
    /// Creates a client for `config` and hydrates the reduced state from `cache_path` when present and valid.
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
        let mut initial = BoardState::default();
        if let Some(store) = &cache
            && let Ok(Some(cached)) = store.load(client.base_url())
        {
            initial.reduce(ReducerAction::CacheLoaded(cached));
        }
        Ok(Arc::new(Self {
            client,
            state: Arc::new(Mutex::new(initial)),
            cache,
        }))
    }

    /// Returns the normalized server base URL.
    #[must_use]
    pub fn base_url(&self) -> String {
        self.client.base_url().to_owned()
    }

    /// Replaces the bearer token for future HTTP and SSE requests.
    pub fn set_bearer_token(&self, token: Option<String>) {
        self.client.set_bearer_token(token);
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

    /// Clears the offline snapshot cache file if configured.
    pub fn clear_cache(&self) -> Result<(), FfiError> {
        if let Some(cache) = &self.cache {
            cache.clear()?;
        }
        Ok(())
    }

    /// Fetches a full board snapshot, applies it to the state reducer, updates the offline cache, and returns the state.
    pub async fn refresh(&self, done_hours: u64, events_limit: u32) -> Result<FfiBoardState, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        let cache = self.cache.clone();
        let limit = usize::try_from(events_limit).unwrap_or(drover_client::DEFAULT_EVENTS_LIMIT);
        runtime::run(async move {
            let snapshot = client.fetch_board_snapshot(done_hours, limit).await?;
            if let Some(store) = &cache {
                store.save(client.base_url(), &snapshot).ok();
            }
            let next = {
                let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
                guard.reduce(ReducerAction::SnapshotReceived(snapshot));
                guard.clone()
            };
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
        Subscription::start(
            self.client.clone(),
            self.state.clone(),
            self.cache.clone(),
            options,
            listener,
        )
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
        runtime::run(async move {
            let answered = client.answer_ask(&id, &choice, actor.as_deref()).await?;
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .reduce(ReducerAction::AskAnswered(answered.clone()));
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
        };
        runtime::run(async move { Ok(client.queue_add(&req).await?.into()) }).await
    }

    /// `DELETE /api/v1/queue/{repo}/{issue}` and removes it from the reduced state.
    pub async fn queue_remove(&self, repo: String, issue: u64) -> Result<bool, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        runtime::run(async move {
            let res = client.queue_remove(&repo, issue).await?;
            if res.removed {
                state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .reduce(ReducerAction::QueueItemRemoved { repo, issue });
            }
            Ok(res.removed)
        })
        .await
    }

    /// `POST /api/v1/queue/{repo}/reorder` and reorders local reduced state.
    pub async fn queue_reorder(&self, repo: String, order: Vec<u64>, actor: Option<String>) -> Result<bool, FfiError> {
        let client = self.client.clone();
        let state = self.state.clone();
        runtime::run(async move {
            let res = client.queue_reorder(&repo, &order, actor.as_deref()).await?;
            if res.ok {
                state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .reduce(ReducerAction::QueueReordered { repo, order });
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
        runtime::run(async move {
            let res = client.queue_set_parked(&repo, issue, parked, actor.as_deref()).await?;
            if res.ok {
                state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .reduce(ReducerAction::QueueItemParked { repo, issue, parked });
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
        runtime::run(async move {
            let info = client.set_repo_paused(&repo, paused, actor.as_deref()).await?;
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .reduce(ReducerAction::RepoPauseUpdated(info.clone()));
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
}

impl DroverFfiClient {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, BoardState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
