//! Typed async HTTP client for Drover's `/api/v1/*` REST API.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::sync::watch;

use crate::cache::CacheScope;
use crate::error::ClientError;
use crate::models::{
    AskAnswerRequest, AskCreateRequest, AskRecord, DashboardStats, DriveReport, DriveRequest, EventRecord, EventsQuery,
    FleetIssue, HealthResponse, HostIssue, HostPr, IssueCreateRequest, JobInfo, JobsWire, LaneActionResult,
    LaneControlRequest, LaneInfo, LaneTail, OkResult, OpsRepoRequest, PrDiff, QueueAddRequest, QueueBlockersRequest,
    QueueEntry, QueueParkRequest, QueueParkResult, QueueRemoveResult, QueueReorderRequest, QueueResponse, QueueWire,
    RepoPauseRequest, RepoStatus, SetupSnapshot, StatusSnapshot,
};
use crate::state::BoardSnapshot;

/// API path prefix served by `drover serve`.
const API_PREFIX: &str = "/api/v1";

/// Default request and idle-read timeout (60s; Drover's SSE keep-alive ticks every 15s).
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// Default delay between SSE reconnect attempts.
pub const DEFAULT_RETRY_MS: u64 = 2_000;

/// Minimum delay between SSE reconnect attempts so `retry_ms = 0` cannot spin-loop.
pub const MIN_RETRY_MS: u64 = 100;

/// Maximum plain HTTP response body size (8 MiB, accommodating large PR diffs and event pages).
const MAX_BODY: usize = 8 << 20;

/// Maximum error message bytes kept from a non-2xx refusal body.
const MAX_ERROR_TEXT: usize = 512;

/// Configuration for [`DroverClient`].
#[derive(Debug, Clone, PartialEq, Eq)]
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

#[derive(Debug)]
struct AuthState {
    token: Option<String>,
    epoch: u64,
}

/// Async typed client for one Drover server.
#[derive(Clone, Debug)]
pub struct DroverClient {
    http: reqwest::Client,
    base_url: String,
    auth: Arc<Mutex<AuthState>>,
    auth_tx: Arc<watch::Sender<u64>>,
    refresh_seq: Arc<AtomicU64>,
    retry_delay: Duration,
    timeout: Duration,
    max_body: usize,
}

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
            retry_delay: Duration::from_millis(config.retry_ms.max(MIN_RETRY_MS)),
            timeout,
            max_body: MAX_BODY,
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
    ///
    /// When the token changes, invalidates in-flight board refreshes and notifies active [`crate::watch_board`]
    /// streams so connections authenticated under the previous token stop immediately.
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

    /// Subscribes to credential-epoch updates emitted when [`Self::set_bearer_token`] changes the token.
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
        self.refresh_seq.fetch_add(1, Ordering::SeqCst);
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

    /// Builds an authenticated request for `path` under `/api/v1`.
    pub(crate) fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut req = self
            .http
            .request(method, format!("{}{API_PREFIX}{path}", self.base_url));
        if let Some(token) = self.bearer_token() {
            req = req.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        req
    }

    /// `GET /api/v1/health`.
    pub async fn health(&self) -> Result<HealthResponse, ClientError> {
        self.get_json("/health").await
    }

    /// `GET /api/v1/status` (with optional `done_hours` lookback).
    pub async fn status(&self, done_hours: Option<u64>) -> Result<StatusSnapshot, ClientError> {
        let path = match done_hours {
            Some(hours) => format!("/status?done_hours={hours}"),
            None => "/status".to_owned(),
        };
        self.get_json(&path).await
    }

    /// `GET /api/v1/stats`.
    pub async fn stats(&self) -> Result<DashboardStats, ClientError> {
        self.get_json("/stats").await
    }

    /// `GET /api/v1/queue`, normalized whether the server returns a bare array or `{items, recent_done, done_hours}`.
    pub async fn queue(
        &self,
        repo: Option<&str>,
        all: bool,
        done_hours: Option<u64>,
    ) -> Result<QueueResponse, ClientError> {
        let mut params = Vec::new();
        if let Some(repo) = repo {
            params.push(format!("repo={}", percent_encode(repo)));
        }
        if all {
            params.push("all=true".to_owned());
        }
        if let Some(hours) = done_hours {
            params.push(format!("done_hours={hours}"));
        }
        let path = query_path("/queue", &params);
        let wire: QueueWire = self.get_json(&path).await?;
        Ok(wire.into())
    }

    /// `GET /api/v1/lanes`.
    pub async fn lanes(&self, repo: Option<&str>) -> Result<Vec<LaneInfo>, ClientError> {
        let path = repo_query_path("/lanes", repo);
        self.get_json(&path).await
    }

    /// `GET /api/v1/lanes/{name}/tail`.
    pub async fn lane_tail(&self, name: &str, lines: Option<usize>) -> Result<LaneTail, ClientError> {
        let seg = safe_segment(name, "/lanes")?;
        let path = match lines {
            Some(count) => format!("/lanes/{seg}/tail?lines={count}"),
            None => format!("/lanes/{seg}/tail"),
        };
        self.get_json(&path).await
    }

    /// `GET /api/v1/asks`.
    pub async fn asks(&self, repo: Option<&str>, open: bool) -> Result<Vec<AskRecord>, ClientError> {
        let mut params = vec![format!("open={open}")];
        if let Some(repo) = repo {
            params.push(format!("repo={}", percent_encode(repo)));
        }
        self.get_json(&query_path("/asks", &params)).await
    }

    /// `GET /api/v1/asks/{id}/images/{name}` returning raw image bytes.
    pub async fn ask_image(&self, id: &str, name: &str) -> Result<Vec<u8>, ClientError> {
        let id_seg = safe_segment(id, "/asks")?;
        let name_seg = safe_segment(name, "/asks/images")?;
        let path = format!("/asks/{id_seg}/images/{name_seg}");
        self.get_bytes(&path).await
    }

    /// `GET /api/v1/events`.
    pub async fn events(&self, query: &EventsQuery) -> Result<Vec<EventRecord>, ClientError> {
        let mut params = Vec::new();
        if let Some(repo) = &query.repo {
            params.push(format!("repo={}", percent_encode(repo)));
        }
        if let Some(limit) = query.limit {
            params.push(format!("limit={limit}"));
        }
        if let Some(before_seq) = query.before_seq {
            params.push(format!("before_seq={before_seq}"));
        }
        if !query.kinds.is_empty() {
            let joined = query.kinds.join(",");
            params.push(format!("kind={}", percent_encode(&joined)));
        }
        self.get_json(&query_path("/events", &params)).await
    }

    /// `GET /api/v1/issues`.
    pub async fn issues(&self, repo: Option<&str>, open: bool) -> Result<Vec<FleetIssue>, ClientError> {
        let mut params = vec![format!("open={open}")];
        if let Some(repo) = repo {
            params.push(format!("repo={}", percent_encode(repo)));
        }
        self.get_json(&query_path("/issues", &params)).await
    }

    /// `GET /api/v1/repos/{repo}/issues`.
    pub async fn repo_issues(&self, repo: &str) -> Result<Vec<HostIssue>, ClientError> {
        let seg = safe_segment(repo, "/repos")?;
        self.get_json(&format!("/repos/{seg}/issues")).await
    }

    /// `GET /api/v1/repos/{repo}/prs`.
    pub async fn repo_prs(&self, repo: &str, open: bool) -> Result<Vec<HostPr>, ClientError> {
        let seg = safe_segment(repo, "/repos")?;
        self.get_json(&format!("/repos/{seg}/prs?open={open}")).await
    }

    /// `GET /api/v1/repos/{repo}/prs/{number}/diff`.
    pub async fn pr_diff(&self, repo: &str, number: u64) -> Result<PrDiff, ClientError> {
        let seg = safe_segment(repo, "/repos")?;
        self.get_json(&format!("/repos/{seg}/prs/{number}/diff")).await
    }

    /// `GET /api/v1/setup`.
    pub async fn setup(&self, repo: Option<&str>) -> Result<SetupSnapshot, ClientError> {
        let path = repo_query_path("/setup", repo);
        self.get_json(&path).await
    }

    /// `GET /api/v1/jobs`, normalized whether the server returns a bare array or `{ jobs: [...] }`.
    pub async fn jobs(&self, repo: Option<&str>) -> Result<Vec<JobInfo>, ClientError> {
        let path = repo_query_path("/jobs", repo);
        let wire: JobsWire = self.get_json(&path).await?;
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
    ///
    /// Matches the Web UI's `refresh()` behavior: `/setup` and `/jobs` never fail the rest of the board
    /// refresh. `404`/`405`/`501` degrades softly to `None` with no error, while transient failures
    /// (`5xx`, timeout, network) record `setup_error`/`jobs_error` so [`crate::BoardState::reduce`]
    /// preserves any previously loaded `setup`/`jobs` while still updating status, queue, lanes, asks,
    /// and events.
    pub async fn fetch_board_snapshot(
        &self,
        done_hours: u64,
        events_limit: usize,
    ) -> Result<BoardSnapshot, ClientError> {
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
        let (setup_res, jobs_res) = tokio::join!(self.setup(None), self.jobs(None));
        let (setup, setup_error) = soft_optional_endpoint(setup_res);
        let (jobs, jobs_error) = soft_optional_endpoint(jobs_res);
        let recent_done = if queue_res.recent_done.is_empty() {
            status.recent_done.clone()
        } else {
            queue_res.recent_done
        };
        Ok(BoardSnapshot {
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
            setup,
            setup_error,
            jobs,
            jobs_error,
        })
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
        self.delete_json(&format!("/queue/{seg}/{issue}")).await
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
        let body = LaneControlRequest {
            actor: actor.map(str::to_owned),
        };
        self.post_json(&format!("/lanes/{seg}/stop"), &body).await
    }

    /// `POST /api/v1/lanes/{name}/kill`.
    pub async fn lane_kill(&self, name: &str, actor: Option<&str>) -> Result<LaneActionResult, ClientError> {
        let seg = safe_segment(name, "/lanes")?;
        let body = LaneControlRequest {
            actor: actor.map(str::to_owned),
        };
        self.post_json(&format!("/lanes/{seg}/kill"), &body).await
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
        let body = DriveRequest {
            repo: repo.map(str::to_owned),
        };
        self.post_json("/drive", &body).await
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

    async fn get_bytes(&self, path: &str) -> Result<Vec<u8>, ClientError> {
        let resp = self
            .request(reqwest::Method::GET, path)
            .timeout(self.timeout)
            .send()
            .await?;
        read_checked_body(resp, self.max_body).await
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        let bytes = self.get_bytes(path).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ClientError> {
        let payload = serde_json::to_vec(body).map_err(|err| ClientError::Local {
            message: format!("encode request body: {err}"),
        })?;
        let resp = self
            .request(reqwest::Method::POST, path)
            .header(CONTENT_TYPE, "application/json")
            .body(payload)
            .timeout(self.timeout)
            .send()
            .await?;
        let bytes = read_checked_body(resp, self.max_body).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ClientError> {
        let resp = self
            .request(reqwest::Method::DELETE, path)
            .timeout(self.timeout)
            .send()
            .await?;
        let bytes = read_checked_body(resp, self.max_body).await?;
        Ok(serde_json::from_slice(&bytes)?)
    }
}

/// Validates and normalizes a Drover server base URL.
pub(crate) fn validate_base_url(raw: &str) -> Result<String, ClientError> {
    let bad = || ClientError::BadUrl { url: raw.to_owned() };
    let parsed = reqwest::Url::parse(raw).map_err(|_| bad())?;
    let has_forbidden_parts = parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some();
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() || has_forbidden_parts {
        return Err(bad());
    }
    Ok(raw.trim_end_matches('/').to_owned())
}

/// Returns the canonical `scheme://host[:port]` origin for a valid `http`/`https` Drover server URL.
#[must_use]
pub fn server_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    validate_base_url(trimmed).ok()?;
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    let origin = parsed.origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// Returns `true` when both URLs are valid Drover server URLs sharing the exact same origin
/// (scheme, normalized host, and effective port).
#[must_use]
pub fn same_server_origin(lhs: &str, rhs: &str) -> bool {
    match (server_origin(lhs), server_origin(rhs)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn is_valid_segment_bytes(bytes: &[u8]) -> bool {
    let valid_byte = |&b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    bytes.first().is_some_and(|&first| first != b'.') && bytes.iter().all(valid_byte)
}

/// Validates a single URL path segment against traversal or injection.
pub(crate) fn safe_segment(segment: &str, context: &str) -> Result<String, ClientError> {
    if !is_valid_segment_bytes(segment.as_bytes()) {
        return Err(ClientError::BadUrl {
            url: format!("{context}/{segment}"),
        });
    }
    Ok(segment.to_owned())
}

const fn hex_digit(nibble: u8) -> u8 {
    match nibble {
        0..=9 => b'0' + nibble,
        _ => b'A' + (nibble - 10),
    }
}

fn percent_encode_byte(byte: u8) -> ([u8; 3], usize) {
    if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
        ([byte, 0, 0], 1)
    } else {
        ([b'%', hex_digit(byte >> 4), hex_digit(byte & 0x0f)], 3)
    }
}

/// Percent-encodes a query parameter value (preserving RFC 3986 unreserved bytes).
fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len().saturating_mul(3));
    for byte in input.bytes() {
        let (buf, len) = percent_encode_byte(byte);
        for &b in buf.iter().take(len) {
            out.push(char::from(b));
        }
    }
    out
}

fn query_path(base: &str, params: &[String]) -> String {
    if params.is_empty() {
        base.to_owned()
    } else {
        format!("{base}?{}", params.join("&"))
    }
}

fn repo_query_path(base: &str, repo: Option<&str>) -> String {
    match repo {
        Some(name) => format!("{base}?repo={}", percent_encode(name)),
        None => base.to_owned(),
    }
}

/// Reads an HTTP response body up to `max_body` bytes and maps non-2xx statuses to [`ClientError::Http`].
async fn read_checked_body(mut resp: reqwest::Response, max_body: usize) -> Result<Vec<u8>, ClientError> {
    let status = resp.status().as_u16();
    let is_ok = (200..300).contains(&status);
    if let Some(len) = resp.content_length()
        && u64::try_from(max_body).is_ok_and(|cap| len > cap)
    {
        return if is_ok {
            Err(ClientError::Decode {
                message: format!("response body exceeds {max_body} bytes"),
            })
        } else {
            Err(ClientError::Http {
                status,
                message: String::new(),
            })
        };
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len().saturating_add(chunk.len()) > max_body {
            return if is_ok {
                Err(ClientError::Decode {
                    message: format!("response body exceeds {max_body} bytes"),
                })
            } else {
                Err(ClientError::Http {
                    status,
                    message: extract_error_message(&body),
                })
            };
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

/// Extracts a concise error message from Drover's JSON `{"error": "..."}` or plain-text refusal body.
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

fn soft_optional_endpoint<T>(res: Result<T, ClientError>) -> (Option<T>, Option<String>) {
    match res {
        Ok(val) => (Some(val), None),
        Err(ClientError::Http {
            status: 404 | 405 | 501,
            ..
        }) => (None, None),
        Err(err) => (None, Some(err.to_string())),
    }
}

fn truncate_chars(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default().to_owned()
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
    fn verify_percent_encode_rfc3986_safe() {
        let byte: u8 = kani::any();
        let (buf, len) = percent_encode_byte(byte);
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            assert_eq!(len, 1);
            assert_eq!(buf[0], byte);
        } else {
            assert_eq!(len, 3);
            assert_eq!(buf[0], b'%');
            assert!(buf[1].is_ascii_hexdigit() && !buf[1].is_ascii_lowercase());
            assert!(buf[2].is_ascii_hexdigit() && !buf[2].is_ascii_lowercase());
            let hex_val = |h: u8| if h <= b'9' { h - b'0' } else { h - b'A' + 10 };
            assert_eq!((hex_val(buf[1]) << 4) | hex_val(buf[2]), byte);
        }
    }

    #[kani::proof]
    #[kani::unwind(10)]
    fn verify_truncate_chars_utf8_prefix_bound() {
        let choice: u8 = kani::any();
        kani::assume(choice < 4);
        // Covers 1-byte ASCII, 2-byte UTF-8, 3-byte UTF-8, and 4-byte emoji boundaries.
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
