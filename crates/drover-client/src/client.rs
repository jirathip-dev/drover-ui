#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex, PoisonError};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
#[cfg(not(target_arch = "wasm32"))]
use tokio::sync::watch;

#[cfg(not(target_arch = "wasm32"))]
use crate::cache::CacheScope;
use crate::error::ClientError;
use crate::models::{
    AskAnswerRequest, AskCreateRequest, AskRecord, DashboardStats, DriveReport, DriveRequest, EventRecord, EventsQuery,
    FleetIssue, HealthResponse, HostIssue, HostPr, IssueCreateRequest, JobInfo, JobsWire, LaneActionResult,
    LaneControlRequest, LaneInfo, LaneTail, OkResult, OpsRepoRequest, PrDiff, QueueAddRequest, QueueBlockersRequest,
    QueueEntry, QueueParkRequest, QueueParkResult, QueueRemoveResult, QueueReorderRequest, QueueResponse, QueueWire,
    RepoPauseRequest, RepoStatus, SetupSnapshot, StatusSnapshot,
};
use crate::presentation::run::RunBinding;
use crate::state::BoardSnapshot;

const API_PREFIX: &str = "/api/v1";

/// Default request and idle-read timeout (60s; Drover's SSE keep-alive ticks every 15s).
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// Default delay between SSE reconnect attempts.
pub const DEFAULT_RETRY_MS: u64 = 2_000;

/// Minimum delay between SSE reconnect attempts so `retry_ms = 0` cannot spin-loop.
pub const MIN_RETRY_MS: u64 = 100;

const MAX_BODY: usize = 8 << 20;

const MAX_ERROR_TEXT: usize = 512;

/// Configuration for [`DroverClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(not(target_arch = "wasm32"))]
pub struct ClientConfig {
    /// Base URL of the Drover server (e.g. `http://127.0.0.1:7780` or `https://drover.example.ts.net`).
    pub base_url: String,
    /// Optional bearer token sent via `Authorization: Bearer <token>`.
    pub bearer_token: Option<String>,
    /// Delay between SSE reconnect attempts in milliseconds (clamped to [`MIN_RETRY_MS`]).
    pub retry_ms: u64,
    /// Per-request timeout and SSE read-stall timeout in seconds.
    pub timeout_secs: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl ClientConfig {
    /// Creates a configuration targeting `base_url` with sensible defaults.
    #[must_use]
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            bearer_token: None,
            retry_ms: DEFAULT_RETRY_MS,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct AuthState {
    token: Option<String>,
    epoch: u64,
}

/// Async typed client for one Drover server.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct DroverClient {
    http: reqwest::Client,
    base_url: String,
    auth: Arc<Mutex<AuthState>>,
    auth_tx: Arc<watch::Sender<u64>>,
    refresh_seq: Arc<AtomicU64>,
    committed_refresh: Arc<AtomicU64>,
    retry_delay: Duration,
    timeout: Duration,
    max_body: usize,
    closed_epics: ClosedEpics,
}

#[cfg(not(target_arch = "wasm32"))]
impl DroverClient {
    /// Validates `config` and builds a reusable [`DroverClient`].
    pub fn new(config: ClientConfig) -> Result<Self, ClientError> {
        let base_url = validate_base_url(&config.base_url)?;
        let timeout_secs = config.timeout_secs.max(1);
        let timeout = Duration::from_secs(timeout_secs);
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10).min(timeout))
            .read_timeout(timeout)
            .build()?;
        let (auth_tx, _auth_rx) = watch::channel(0_u64);
        Ok(Self {
            http,
            base_url,
            auth: Arc::new(Mutex::new(AuthState {
                token: config.bearer_token,
                epoch: 0,
            })),
            auth_tx: Arc::new(auth_tx),
            refresh_seq: Arc::new(AtomicU64::new(0)),
            committed_refresh: Arc::new(AtomicU64::new(0)),
            retry_delay: Duration::from_millis(config.retry_ms.max(MIN_RETRY_MS)),
            timeout,
            max_body: MAX_BODY,
            closed_epics: ClosedEpics::default(),
        })
    }

    /// Returns the normalized server base URL (without trailing slash).
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Returns the configured SSE reconnect delay (at least [`MIN_RETRY_MS`]).
    #[must_use]
    pub const fn retry_delay(&self) -> Duration {
        self.retry_delay
    }

    /// Returns the currently configured bearer token, if any.
    #[must_use]
    pub fn bearer_token(&self) -> Option<String> {
        self.auth.lock().unwrap_or_else(PoisonError::into_inner).token.clone()
    }

    /// Returns the monotonic credential epoch, incremented whenever [`Self::set_bearer_token`] changes the token.
    #[must_use]
    pub fn auth_epoch(&self) -> u64 {
        self.auth.lock().unwrap_or_else(PoisonError::into_inner).epoch
    }

    /// Replaces the bearer token used on subsequent HTTP and SSE requests.
    pub fn set_bearer_token(&self, token: Option<String>) {
        let mut auth = self.auth.lock().unwrap_or_else(PoisonError::into_inner);
        if auth.token == token {
            return;
        }
        auth.token = token;
        auth.epoch = auth.epoch.wrapping_add(1);
        self.invalidate_refreshes();
        self.auth_tx.send_replace(auth.epoch);
    }

    pub(crate) fn subscribe_auth_epoch(&self) -> watch::Receiver<u64> {
        self.auth_tx.subscribe()
    }

    /// Acquires the next monotonic refresh sequence number shared across manual and SSE-triggered board refreshes.
    #[must_use]
    pub fn next_refresh_seq(&self) -> u64 {
        self.refresh_seq.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    /// Invalidates any in-flight board refreshes started before this call.
    pub fn invalidate_refreshes(&self) {
        let barrier = self.refresh_seq.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        self.committed_refresh.fetch_max(barrier, Ordering::SeqCst);
    }

    /// Records `seq` as the newest refresh whose snapshot reached in-memory state; call under the state mutex right after reducing it.
    pub fn mark_refresh_committed(&self, seq: u64) {
        self.committed_refresh.fetch_max(seq, Ordering::SeqCst);
    }

    /// Returns `true` if `seq` is the newest refresh committed to memory, no invalidation followed it, and the credential/server `scope` is unchanged.
    #[must_use]
    pub fn is_latest_committed_refresh(&self, seq: u64, scope: &CacheScope) -> bool {
        self.committed_refresh.load(Ordering::SeqCst) == seq && self.cache_scope() == *scope
    }

    /// Returns `true` if `seq` is still the latest refresh sequence and the credential/server `scope` is unchanged.
    #[must_use]
    pub fn is_current_refresh(&self, seq: u64, scope: &CacheScope) -> bool {
        self.refresh_seq.load(Ordering::SeqCst) == seq && self.cache_scope() == *scope
    }

    /// Returns the offline cache identity scope for the normalized base URL and current bearer token.
    #[must_use]
    pub fn cache_scope(&self) -> CacheScope {
        let token = self.bearer_token();
        CacheScope::new(&self.base_url, token.as_deref())
    }

    /// Overrides the maximum response body size in bytes (useful for tests or memory-constrained hosts).
    #[must_use]
    pub const fn with_max_body(mut self, max_body: usize) -> Self {
        self.max_body = max_body;
        self
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let mut req = self
            .http
            .request(method, format!("{}{API_PREFIX}{path}", self.base_url));
        if let Some(token) = self.bearer_token() {
            req = req.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        req
    }
}

#[cfg(target_arch = "wasm32")]
#[path = "http_wasm.rs"]
mod browser;
#[cfg(target_arch = "wasm32")]
use browser::Method;
#[cfg(target_arch = "wasm32")]
pub use browser::{DroverClient, LiveStream};
#[cfg(not(target_arch = "wasm32"))]
use reqwest::Method;

impl DroverClient {
    /// `GET /api/v1/health`.
    pub async fn health(&self) -> Result<HealthResponse, ClientError> {
        self.get_json("/health", &[]).await
    }

    /// `GET /api/v1/status` (with optional `done_hours` lookback).
    pub async fn status(&self, done_hours: Option<u64>) -> Result<StatusSnapshot, ClientError> {
        let hours = done_hours.map(|h| h.to_string());
        let q: Vec<_> = hours.as_deref().map(|h| ("done_hours", h)).into_iter().collect();
        self.get_json("/status", &q).await
    }

    /// `GET /api/v1/stats`.
    pub async fn stats(&self) -> Result<DashboardStats, ClientError> {
        self.get_json("/stats", &[]).await
    }

    /// `GET /api/v1/queue`, normalized whether the server returns a bare array or `{items, recent_done, done_hours}`.
    pub async fn queue(
        &self,
        repo: Option<&str>,
        all: bool,
        done_hours: Option<u64>,
    ) -> Result<QueueResponse, ClientError> {
        let hours = done_hours.map(|h| h.to_string());
        let mut q = Vec::new();
        if let Some(r) = repo {
            q.push(("repo", r));
        }
        if all {
            q.push(("all", "true"));
        }
        if let Some(h) = hours.as_deref() {
            q.push(("done_hours", h));
        }
        let wire: QueueWire = self.get_json("/queue", &q).await?;
        Ok(wire.into())
    }

    /// `GET /api/v1/lanes`.
    pub async fn lanes(&self, repo: Option<&str>) -> Result<Vec<LaneInfo>, ClientError> {
        self.get_repo_json("/lanes", repo).await
    }

    /// `GET /api/v1/lanes/{name}/tail`.
    pub async fn lane_tail(&self, name: &str, lines: Option<usize>) -> Result<LaneTail, ClientError> {
        let seg = safe_segment(name, "/lanes")?;
        let count = lines.map(|n| n.to_string());
        let q: Vec<_> = count.as_deref().map(|n| ("lines", n)).into_iter().collect();
        self.get_json(&format!("/lanes/{seg}/tail"), &q).await
    }

    /// `GET /api/v1/asks`.
    pub async fn asks(&self, repo: Option<&str>, open: bool) -> Result<Vec<AskRecord>, ClientError> {
        self.get_open_repo_json("/asks", repo, open).await
    }

    /// `GET /api/v1/asks/{id}/images/{name}` returning raw image bytes.
    pub async fn ask_image(&self, id: &str, name: &str) -> Result<Vec<u8>, ClientError> {
        let path = ask_image_path(id, name).ok_or_else(|| ClientError::BadUrl {
            url: format!("/asks/{id}/images/{name}"),
        })?;
        self.send_bytes(Method::GET, &path, &[], None).await
    }

    /// `GET /api/v1/events`.
    pub async fn events(&self, query: &EventsQuery) -> Result<Vec<EventRecord>, ClientError> {
        let limit = query.limit.map(|n| n.to_string());
        let before = query.before_seq.map(|n| n.to_string());
        let kinds = (!query.kinds.is_empty()).then(|| query.kinds.join(","));
        let mut q = Vec::new();
        if let Some(r) = query.repo.as_deref() {
            q.push(("repo", r));
        }
        if let Some(l) = limit.as_deref() {
            q.push(("limit", l));
        }
        if let Some(b) = before.as_deref() {
            q.push(("before_seq", b));
        }
        if let Some(k) = kinds.as_deref() {
            q.push(("kind", k));
        }
        self.get_json("/events", &q).await
    }

    /// `GET /api/v1/issues`.
    pub async fn issues(&self, repo: Option<&str>, open: bool) -> Result<Vec<FleetIssue>, ClientError> {
        self.get_open_repo_json("/issues", repo, open).await
    }

    /// `GET /api/v1/repos/{repo}/issues`.
    pub async fn repo_issues(&self, repo: &str) -> Result<Vec<HostIssue>, ClientError> {
        let seg = safe_segment(repo, "/repos")?;
        self.get_json(&format!("/repos/{seg}/issues"), &[]).await
    }

    /// `GET /api/v1/repos/{repo}/prs`.
    pub async fn repo_prs(&self, repo: &str, open: bool) -> Result<Vec<HostPr>, ClientError> {
        let seg = safe_segment(repo, "/repos")?;
        self.get_json(&format!("/repos/{seg}/prs"), &[("open", bool_str(open))])
            .await
    }

    /// `GET /api/v1/repos/{repo}/prs/{number}/diff`.
    pub async fn pr_diff(&self, repo: &str, number: u64) -> Result<PrDiff, ClientError> {
        let seg = safe_segment(repo, "/repos")?;
        self.get_json(&format!("/repos/{seg}/prs/{number}/diff"), &[]).await
    }

    /// Mark an untracked pull request ready for review.
    pub async fn mark_pr_ready(&self, repo: &str, number: u64) -> Result<Value, ClientError> {
        let repo = safe_segment(repo, "/repos")?;
        self.post_json(
            &format!("/repos/{repo}/pulls/{number}/ready"),
            &serde_json::json!({"actor":"ui"}),
        )
        .await
    }

    /// Fetch the browser push public key and delivery status.
    pub async fn push_key(&self) -> Result<Value, ClientError> {
        self.get_json("/push/vapid-key", &[]).await
    }

    /// Save or remove the browser's current push subscription.
    pub async fn push_subscription(&self, payload: &Value, remove: bool) -> Result<Value, ClientError> {
        let method = if remove { Method::DELETE } else { Method::POST };
        self.send_json(method, "/push/subscribe", &[], Some(serde_json::to_vec(payload)?))
            .await
    }

    /// `GET /api/v1/setup`.
    pub async fn setup(&self, repo: Option<&str>) -> Result<SetupSnapshot, ClientError> {
        self.get_repo_json("/setup", repo).await
    }

    /// `GET /api/v1/jobs`, normalized whether the server returns a bare array or `{ jobs: [...] }`.
    pub async fn jobs(&self, repo: Option<&str>) -> Result<Vec<JobInfo>, ClientError> {
        let wire: JobsWire = self.get_repo_json("/jobs", repo).await?;
        Ok(wire.into())
    }

    /// `POST /api/v1/jobs/{repo}/{job}/run`.
    pub async fn job_run(&self, repo: &str, job: &str, force: bool) -> Result<Value, ClientError> {
        let repo_seg = safe_segment(repo, "/jobs")?;
        let job_seg = safe_segment(job, &format!("/jobs/{repo_seg}"))?;
        self.post_json(
            &format!("/jobs/{repo_seg}/{job_seg}/run"),
            &serde_json::json!({ "force": force }),
        )
        .await
    }

    /// Fetches a full [`BoardSnapshot`] concurrently across Drover's core read endpoints.
    pub async fn fetch_board_snapshot(
        &self,
        done_hours: u64,
        events_limit: usize,
    ) -> Result<BoardSnapshot, ClientError> {
        self.fetch_board_snapshot_reserving_setup(done_hours, events_limit, || ())
            .await
            .map(|(snapshot, ())| snapshot)
    }

    /// Fetches a full [`BoardSnapshot`] like [`Self::fetch_board_snapshot`], calling `reserve_setup` only after the core endpoints succeed and right before `/setup` is issued, and returns its token alongside the snapshot.
    pub async fn fetch_board_snapshot_reserving_setup<R>(
        &self,
        done_hours: u64,
        events_limit: usize,
        reserve_setup: impl FnOnce() -> R,
    ) -> Result<(BoardSnapshot, R), ClientError> {
        let events_query = EventsQuery {
            limit: Some(events_limit),
            ..EventsQuery::default()
        };
        let (status, dashboard_stats, queue_res, lanes, asks, events, issues) = tokio::try_join!(
            self.status(Some(done_hours)),
            self.stats(),
            self.queue(None, false, Some(done_hours)),
            self.lanes(None),
            self.asks(None, true),
            self.events(&events_query),
            self.issues(None, true),
        )?;
        let closed_epic_issues = self.closed_epic_issues(&issues, status.now).await;
        let setup_token = reserve_setup();
        let (setup_res, jobs_res) = tokio::join!(self.setup(None), self.jobs(None));
        let (setup, setup_error) = soft_optional_endpoint(setup_res);
        let (jobs, jobs_error) = soft_optional_endpoint(jobs_res);
        let recent_done = if queue_res.recent_done.is_empty() {
            status.recent_done.clone()
        } else {
            queue_res.recent_done
        };
        let snapshot = BoardSnapshot {
            fetched_at: status.now,
            status: Some(status),
            stats: Some(dashboard_stats),
            queue: queue_res.items,
            recent_done,
            done_hours: queue_res.done_hours.unwrap_or(done_hours),
            lanes,
            asks,
            events,
            issues,
            closed_epic_issues,
            setup,
            setup_error,
            jobs,
            jobs_error,
        };
        Ok((snapshot, setup_token))
    }

    async fn closed_epic_issues(&self, open: &[FleetIssue], now: i64) -> Vec<FleetIssue> {
        if !open.iter().any(|i| crate::presentation::epic_of(&i.labels).is_some()) {
            self.closed_epics.store(None);
            return Vec::new();
        }
        if let Some(cached) = self.closed_epics.fresh(now) {
            return cached;
        }
        match self.issues(None, false).await {
            Ok(all) => {
                let closed = all
                    .into_iter()
                    .filter(|i| {
                        i.state.eq_ignore_ascii_case("closed") && crate::presentation::epic_of(&i.labels).is_some()
                    })
                    .collect::<Vec<_>>();
                self.closed_epics.store(Some((now, closed.clone())));
                closed
            }
            Err(_) => self.closed_epics.last(),
        }
    }

    /// `POST /api/v1/asks/{id}/answer`.
    pub async fn answer_ask(&self, id: &str, choice: &str, actor: Option<&str>) -> Result<AskRecord, ClientError> {
        let seg = safe_segment(id, "/asks")?;
        let body = AskAnswerRequest {
            choice: choice.to_owned(),
            actor: actor.map(str::to_owned),
        };
        self.post_json(&format!("/asks/{seg}/answer"), &body).await
    }

    /// `POST /api/v1/asks`.
    pub async fn create_ask(&self, request: &AskCreateRequest) -> Result<AskRecord, ClientError> {
        self.post_json("/asks", request).await
    }

    /// `POST /api/v1/queue`.
    pub async fn queue_add(&self, request: &QueueAddRequest) -> Result<QueueEntry, ClientError> {
        self.post_json("/queue", request).await
    }

    /// `DELETE /api/v1/queue/{repo}/{issue}`.
    pub async fn queue_remove(&self, repo: &str, issue: u64) -> Result<QueueRemoveResult, ClientError> {
        let seg = safe_segment(repo, "/queue")?;
        self.send_json(Method::DELETE, &format!("/queue/{seg}/{issue}"), &[], None)
            .await
    }

    /// `POST /api/v1/queue/{repo}/reorder`.
    pub async fn queue_reorder(&self, repo: &str, order: &[u64], actor: Option<&str>) -> Result<OkResult, ClientError> {
        let seg = safe_segment(repo, "/queue")?;
        let body = QueueReorderRequest {
            order: order.to_vec(),
            actor: actor.map(str::to_owned),
        };
        self.post_json(&format!("/queue/{seg}/reorder"), &body).await
    }

    /// `POST /api/v1/queue/{repo}/{issue}/blockers`.
    pub async fn queue_set_blockers(
        &self,
        repo: &str,
        issue: u64,
        blockers: &[u64],
        actor: Option<&str>,
    ) -> Result<OkResult, ClientError> {
        let seg = safe_segment(repo, "/queue")?;
        let body = QueueBlockersRequest {
            blockers: blockers.to_vec(),
            actor: actor.map(str::to_owned),
        };
        self.post_json(&format!("/queue/{seg}/{issue}/blockers"), &body).await
    }

    /// `POST /api/v1/queue/{repo}/{issue}/park`.
    pub async fn queue_set_parked(
        &self,
        repo: &str,
        issue: u64,
        parked: bool,
        actor: Option<&str>,
    ) -> Result<QueueParkResult, ClientError> {
        let seg = safe_segment(repo, "/queue")?;
        let body = QueueParkRequest {
            parked,
            actor: actor.map(str::to_owned),
        };
        self.post_json(&format!("/queue/{seg}/{issue}/park"), &body).await
    }

    /// `POST /api/v1/lanes/{name}/stop`.
    pub async fn lane_stop(&self, name: &str, actor: Option<&str>) -> Result<LaneActionResult, ClientError> {
        let seg = safe_segment(name, "/lanes")?;
        self.post_json(
            &format!("/lanes/{seg}/stop"),
            &LaneControlRequest {
                actor: actor.map(str::to_owned),
            },
        )
        .await
    }

    /// `POST /api/v1/lanes/{name}/kill`.
    pub async fn lane_kill(&self, name: &str, actor: Option<&str>) -> Result<LaneActionResult, ClientError> {
        let seg = safe_segment(name, "/lanes")?;
        self.post_json(
            &format!("/lanes/{seg}/kill"),
            &LaneControlRequest {
                actor: actor.map(str::to_owned),
            },
        )
        .await
    }

    /// Re-reads `/api/v1/lanes` and sends stop or kill only while the bound run still owns the lane name.
    pub async fn lane_control_bound(
        &self,
        run: &RunBinding,
        kill: bool,
        actor: Option<&str>,
    ) -> Result<LaneActionResult, ClientError> {
        let lanes = self.lanes(None).await?;
        if !run.controllable_as_seen(&lanes) {
            return Err(ClientError::Local {
                message: format!("{} changed since you opened it; check the lane and try again", run.name),
            });
        }
        if kill {
            self.lane_kill(&run.name, actor).await
        } else {
            self.lane_stop(&run.name, actor).await
        }
    }

    /// `POST /api/v1/repos/{repo}/pause`.
    pub async fn set_repo_paused(
        &self,
        repo: &str,
        paused: bool,
        actor: Option<&str>,
    ) -> Result<RepoStatus, ClientError> {
        let seg = safe_segment(repo, "/repos")?;
        let body = RepoPauseRequest {
            paused,
            actor: actor.map(str::to_owned),
        };
        self.post_json(&format!("/repos/{seg}/pause"), &body).await
    }

    /// `POST /api/v1/drive`.
    pub async fn drive(&self, repo: Option<&str>) -> Result<Vec<DriveReport>, ClientError> {
        self.post_json(
            "/drive",
            &DriveRequest {
                repo: repo.map(str::to_owned),
            },
        )
        .await
    }

    /// `POST /api/v1/repos/{repo}/issues`.
    pub async fn create_issue(&self, repo: &str, request: &IssueCreateRequest) -> Result<HostIssue, ClientError> {
        let seg = safe_segment(repo, "/repos")?;
        self.post_json(&format!("/repos/{seg}/issues"), request).await
    }

    /// `POST /api/v1/ops/housekeep`.
    pub async fn ops_housekeep(&self) -> Result<Value, ClientError> {
        self.post_json("/ops/housekeep", &serde_json::json!({})).await
    }

    /// `POST /api/v1/ops/mirror-sync`.
    pub async fn ops_mirror_sync(&self, request: &OpsRepoRequest) -> Result<Value, ClientError> {
        self.post_json("/ops/mirror-sync", request).await
    }

    /// `POST /api/v1/ops/mirror-watch`.
    pub async fn ops_mirror_watch(&self, request: &OpsRepoRequest) -> Result<Value, ClientError> {
        self.post_json("/ops/mirror-watch", request).await
    }

    /// `POST /api/v1/ops/jobs-run`.
    pub async fn ops_jobs_run(&self, request: &OpsRepoRequest) -> Result<Value, ClientError> {
        self.post_json("/ops/jobs-run", request).await
    }

    /// Alias for [`Self::job_run`]: `POST /api/v1/jobs/{repo}/{job}/run`.
    pub async fn run_job(&self, repo: &str, job: &str, force: bool) -> Result<Value, ClientError> {
        self.job_run(repo, job, force).await
    }

    async fn get_repo_json<T: DeserializeOwned>(&self, path: &str, repo: Option<&str>) -> Result<T, ClientError> {
        let q: Vec<_> = repo.map(|r| ("repo", r)).into_iter().collect();
        self.get_json(path, &q).await
    }

    async fn get_open_repo_json<T: DeserializeOwned>(
        &self,
        path: &str,
        repo: Option<&str>,
        open: bool,
    ) -> Result<T, ClientError> {
        let mut q = vec![("open", bool_str(open))];
        if let Some(r) = repo {
            q.push(("repo", r));
        }
        self.get_json(path, &q).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn send_bytes(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, ClientError> {
        let mut url = reqwest::Url::parse(&format!("{}{API_PREFIX}{path}", self.base_url))
            .map_err(|_| ClientError::BadUrl { url: path.to_owned() })?;
        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for &(k, v) in query {
                pairs.append_pair(k, v);
            }
        }
        let mut req = self.http.request(method, url).timeout(self.timeout);
        if let Some(token) = self.bearer_token() {
            req = req.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        if let Some(payload) = body {
            req = req.header(CONTENT_TYPE, "application/json").body(payload);
        }
        read_checked_body(req.send().await?, self.max_body).await
    }

    async fn send_json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<T, ClientError> {
        let bytes = self.send_bytes(method, path, query, body).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, ClientError> {
        self.send_json(Method::GET, path, query, None).await
    }

    async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let payload = serde_json::to_vec(body).map_err(|err| ClientError::Local {
            message: format!("encode request body: {err}"),
        })?;
        self.send_json(Method::POST, path, &[], Some(payload)).await
    }
}

const fn bool_str(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

#[cfg(not(target_arch = "wasm32"))]
fn parse_base_url(raw: &str) -> Result<reqwest::Url, ClientError> {
    let bad = || ClientError::BadUrl { url: raw.to_owned() };
    let parsed = reqwest::Url::parse(raw).map_err(|_| bad())?;
    let forbidden = parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some();
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() || forbidden {
        return Err(bad());
    }
    Ok(parsed)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn validate_base_url(raw: &str) -> Result<String, ClientError> {
    parse_base_url(raw)?;
    Ok(raw.trim_end_matches('/').to_owned())
}

/// Returns the canonical `scheme://host[:port]` origin for a valid `http`/`https` Drover server URL.
#[must_use]
#[cfg(not(target_arch = "wasm32"))]
pub fn server_origin(raw: &str) -> Option<String> {
    let origin = parse_base_url(raw.trim()).ok()?.origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// Returns `true` when both URLs are valid Drover server URLs sharing the exact same origin (scheme, normalized host, and effective port).
#[must_use]
#[cfg(not(target_arch = "wasm32"))]
pub fn same_server_origin(lhs: &str, rhs: &str) -> bool {
    matches!((server_origin(lhs), server_origin(rhs)), (Some(a), Some(b)) if a == b)
}

pub(crate) fn is_valid_segment_bytes(bytes: &[u8]) -> bool {
    let valid_byte = |&b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    bytes.first().is_some_and(|&first| first != b'.') && bytes.iter().all(valid_byte)
}

const CLOSED_EPICS_SECS: i64 = 60;

#[derive(Debug, Clone, Default)]
pub(crate) struct ClosedEpics(std::sync::Arc<std::sync::Mutex<Option<ClosedEpicsAt>>>);

type ClosedEpicsAt = (i64, Vec<FleetIssue>);

impl ClosedEpics {
    fn store(&self, value: Option<ClosedEpicsAt>) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = value;
    }

    fn fresh(&self, now: i64) -> Option<Vec<FleetIssue>> {
        let guard = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .as_ref()
            .filter(|(at, _)| (0..CLOSED_EPICS_SECS).contains(&now.saturating_sub(*at)))
            .map(|(_, items)| items.clone())
    }

    fn last(&self) -> Vec<FleetIssue> {
        let guard = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.as_ref().map_or_else(Vec::new, |(_, items)| items.clone())
    }
}

/// True for a file name Drover serves as an ask image: non-empty, not hidden, and free of path separators and NUL.
#[must_use]
pub fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0'])
}

fn percent_encode_segment(segment: &str) -> String {
    let hex = |n: u8| char::from_digit(u32::from(n), 16).map(|c| c.to_ascii_uppercase());
    segment
        .bytes()
        .fold(String::with_capacity(segment.len()), |mut out, b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                out.push(char::from(b));
            } else {
                out.push('%');
                out.extend(hex(b >> 4));
                out.extend(hex(b & 0xF));
            }
            out
        })
}

/// API path `/asks/{id}/images/{name}` with the file name percent-encoded, or `None` when either part cannot be served.
#[must_use]
pub fn ask_image_path(id: &str, name: &str) -> Option<String> {
    (is_valid_segment_bytes(id.as_bytes()) && is_plain_file_name(name))
        .then(|| format!("/asks/{id}/images/{}", percent_encode_segment(name)))
}

pub(crate) fn safe_segment(segment: &str, context: &str) -> Result<String, ClientError> {
    if !is_valid_segment_bytes(segment.as_bytes()) {
        return Err(ClientError::BadUrl {
            url: format!("{context}/{segment}"),
        });
    }
    Ok(segment.to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
async fn read_checked_body(mut resp: reqwest::Response, max_body: usize) -> Result<Vec<u8>, ClientError> {
    let status = resp.status().as_u16();
    let is_ok = (200..300).contains(&status);
    let overflow_err = |body: &[u8]| {
        if is_ok {
            ClientError::Decode {
                message: format!("response body exceeds {max_body} bytes"),
            }
        } else {
            ClientError::Http {
                status,
                message: extract_error_message(body),
            }
        }
    };
    if let Some(len) = resp.content_length()
        && u64::try_from(max_body).is_ok_and(|cap| len > cap)
    {
        return Err(overflow_err(&[]));
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len().saturating_add(chunk.len()) > max_body {
            return Err(overflow_err(&body));
        }
        body.extend_from_slice(&chunk);
    }
    if !is_ok {
        return Err(ClientError::Http {
            status,
            message: extract_error_message(&body),
        });
    }
    Ok(body)
}

pub(crate) fn extract_error_message(body: &[u8]) -> String {
    if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) {
        for key in ["error", "message"] {
            if let Some(text) = map.get(key).and_then(Value::as_str) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    return truncate_chars(trimmed, MAX_ERROR_TEXT);
                }
            }
        }
    }
    let text = String::from_utf8_lossy(body);
    truncate_chars(text.trim(), MAX_ERROR_TEXT)
}

const fn is_optional_endpoint_absent(err: &ClientError) -> bool {
    matches!(
        err,
        ClientError::Http {
            status: 404 | 405 | 501,
            ..
        }
    )
}

fn soft_optional_endpoint<T>(res: Result<T, ClientError>) -> (Option<T>, Option<String>) {
    match res {
        Ok(val) => (Some(val), None),
        Err(err) if is_optional_endpoint_absent(&err) => (None, None),
        Err(err) => (None, Some(err.to_string())),
    }
}

fn truncate_chars(text: &str, max_bytes: usize) -> String {
    text.get(..text.floor_char_boundary(max_bytes))
        .unwrap_or_default()
        .to_owned()
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    #[kani::unwind(8)]
    fn verify_safe_segment_blocks_traversal_and_injection() {
        let bytes: [u8; 6] = kani::any();
        let len: usize = kani::any();
        kani::assume(len <= bytes.len());
        let slice = &bytes[..len];

        if is_valid_segment_bytes(slice) {
            assert!(!slice.is_empty());
            assert_ne!(slice[0], b'.');
            for &b in slice {
                assert!(b < 128);
                assert!(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
                assert!(!matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%' | b' '));
                assert!(!b.is_ascii_control());
            }
        } else {
            let valid = !slice.is_empty()
                && slice[0] != b'.'
                && slice
                    .iter()
                    .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
            assert!(!valid);
        }
    }

    #[kani::proof]
    fn verify_optional_endpoint_absent_only_silences_unsupported_statuses() {
        let err = crate::error::any_client_error();
        let absent = is_optional_endpoint_absent(&err);
        match &err {
            ClientError::Http { status, .. } => {
                assert_eq!(absent, matches!(*status, 404 | 405 | 501));
                if matches!(*status, 401 | 403 | 429 | 500 | 502 | 503) {
                    assert!(!absent);
                }
            }
            _ => {
                assert!(!absent);
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(10)]
    fn verify_truncate_chars_utf8_prefix_bound() {
        let choice: u8 = kani::any();
        kani::assume(choice < 4);
        let sample = match choice {
            0 => "abcdef",
            1 => "a\u{00E9}b\u{00E9}",
            2 => "\u{2713}ok\u{2713}",
            _ => "\u{1F680}x\u{1F680}",
        };
        let max_bytes: usize = kani::any();
        kani::assume(max_bytes <= 16);

        let out = truncate_chars(sample, max_bytes);
        assert!(out.len() <= max_bytes);
        assert!(sample.starts_with(&out));
        if sample.len() <= max_bytes {
            assert_eq!(out, sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_base_urls_and_path_segments() {
        assert_eq!(
            validate_base_url("http://127.0.0.1:7780/").unwrap(),
            "http://127.0.0.1:7780"
        );
        assert!(validate_base_url("https://drover.example.com:8443").is_ok());
        assert!(validate_base_url("ftp://example.com").is_err());
        assert!(validate_base_url("http://127.0.0.1:7780?x=1").is_err());
        assert!(validate_base_url("http://user:pass@127.0.0.1:7780").is_err());
        assert!(validate_base_url("http://127.0.0.1:7780#frag").is_err());
        assert!(validate_base_url("http://user@127.0.0.1:7780").is_err());
        assert!(validate_base_url("http://:pass@127.0.0.1:7780").is_err());

        assert_eq!(safe_segment("drover-ui", "/repos").unwrap(), "drover-ui");
        assert!(safe_segment("", "/repos").is_err());
        assert!(safe_segment("../etc", "/repos").is_err());
        assert!(safe_segment("a/b", "/repos").is_err());
    }

    #[test]
    fn extracts_json_and_plain_error_messages() {
        assert_eq!(
            extract_error_message(br#"{"error":"choice is required"}"#),
            "choice is required"
        );
        assert_eq!(extract_error_message(b"  bad gateway  "), "bad gateway");
    }

    #[test]
    fn truncate_chars_keeps_the_longest_utf8_prefix_within_the_budget() {
        let samples = [
            "",
            "abcdef",
            "a\u{00E9}b\u{00E9}",
            "\u{2713}ok\u{2713}",
            "\u{1F680}x\u{1F680}",
        ];
        for sample in samples {
            for max_bytes in 0..=sample.len() + 2 {
                let out = truncate_chars(sample, max_bytes);
                assert!(sample.starts_with(&out), "{sample:?} {max_bytes}");
                assert!(out.len() <= max_bytes, "{sample:?} {max_bytes}");
                let next = sample.get(out.len()..).and_then(|rest| rest.chars().next());
                assert!(
                    next.is_none_or(|c| out.len() + c.len_utf8() > max_bytes),
                    "{sample:?} {max_bytes}"
                );
            }
        }
    }

    #[test]
    fn refresh_sequences_and_auth_epochs_order_every_refresh() {
        let client = DroverClient::new(ClientConfig::new("http://127.0.0.1:7780/")).unwrap();
        assert_eq!(client.base_url(), "http://127.0.0.1:7780");
        assert_eq!(client.auth_epoch(), 0);
        let first = client.next_refresh_seq();
        let second = client.next_refresh_seq();
        assert_eq!((first, second), (1, 2));
        let scope = client.cache_scope();
        assert!(client.is_current_refresh(second, &scope));
        assert!(!client.is_current_refresh(first, &scope));
        client.invalidate_refreshes();
        assert!(!client.is_current_refresh(second, &scope));
        let third = client.next_refresh_seq();
        client.set_bearer_token(Some("tok".into()));
        assert_eq!(client.auth_epoch(), 1);
        client.set_bearer_token(Some("tok".into()));
        assert_eq!(client.auth_epoch(), 1);
        let fourth = client.next_refresh_seq();
        assert!(!client.is_current_refresh(third, &client.cache_scope()));
        assert!(!client.is_current_refresh(fourth, &scope));
        assert!(client.is_current_refresh(fourth, &client.cache_scope()));
    }

    #[test]
    fn latest_committed_refresh_requires_newest_commit_and_unchanged_scope() {
        let client = DroverClient::new(ClientConfig::new("http://127.0.0.1:7780/")).unwrap();
        let scope = client.cache_scope();
        let first = client.next_refresh_seq();
        let second = client.next_refresh_seq();
        assert!(!client.is_latest_committed_refresh(first, &scope));
        client.mark_refresh_committed(first);
        assert!(client.is_latest_committed_refresh(first, &scope));
        client.mark_refresh_committed(second);
        client.mark_refresh_committed(first);
        assert!(client.is_latest_committed_refresh(second, &scope));
        assert!(!client.is_latest_committed_refresh(first, &scope));
        assert!(!client.is_latest_committed_refresh(second, &CacheScope::new("http://127.0.0.1:7781", None)));
        client.invalidate_refreshes();
        assert!(!client.is_latest_committed_refresh(second, &scope));
    }

    #[test]
    fn retry_delay_respects_floor() {
        let mut cfg = ClientConfig::new("http://127.0.0.1:7780");
        cfg.retry_ms = 0;
        let client = DroverClient::new(cfg).unwrap();
        assert_eq!(client.retry_delay(), Duration::from_millis(MIN_RETRY_MS));
    }

    #[test]
    fn server_origin_and_same_origin_comparison() {
        assert_eq!(
            server_origin("https://Example.COM:443/sub/").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            server_origin("http://127.0.0.1:7780/").as_deref(),
            Some("http://127.0.0.1:7780")
        );
        assert_eq!(server_origin("http://[::1]:7780").as_deref(), Some("http://[::1]:7780"));
        assert!(same_server_origin("http://127.0.0.1:7780", "http://127.0.0.1:7780/"));
        assert!(same_server_origin("https://Example.COM:443", "https://example.com"));
        assert!(!same_server_origin("http://127.0.0.1:7780", "http://127.0.0.1:7781"));
        assert!(!same_server_origin("https://example.com", "http://example.com"));
        assert!(!same_server_origin("http://127.0.0.1:7780", "http://localhost:7780"));
        assert!(!same_server_origin("http://127.0.0.1:7780", "not-a-url"));
        assert!(!same_server_origin(
            "http://127.0.0.1:7780",
            "http://user:pass@127.0.0.1:7780"
        ));
    }
}
