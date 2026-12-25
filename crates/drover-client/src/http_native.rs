use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use tokio::sync::watch;

use super::{API_PREFIX, ClosedEpics, DEFAULT_RETRY_MS, DEFAULT_TIMEOUT_SECS, MAX_BODY, MIN_RETRY_MS, Payload};
use super::{ClientError, extract_error_message};
use crate::cache::CacheScope;

pub(super) use reqwest::Method;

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
pub(crate) struct AuthState {
    token: Option<String>,
    pub(crate) epoch: u64,
}

/// Async typed client for one Drover server.
#[derive(Clone, Debug)]
pub struct DroverClient {
    http: reqwest::Client,
    base_url: String,
    auth: Arc<watch::Sender<AuthState>>,
    refresh_seq: Arc<AtomicU64>,
    committed_refresh: Arc<AtomicU64>,
    retry_delay: Duration,
    timeout: Duration,
    max_body: usize,
    pub(super) closed_epics: ClosedEpics,
}

impl DroverClient {
    /// Validates `config` and builds a reusable [`DroverClient`].
    pub fn new(config: ClientConfig) -> Result<Self, ClientError> {
        let base_url = validate_base_url(&config.base_url)?;
        let timeout = Duration::from_secs(config.timeout_secs.max(1));
        let http = http_builder(timeout).build()?;
        let auth = AuthState {
            token: config.bearer_token,
            epoch: 0,
        };
        Ok(Self {
            http,
            base_url,
            auth: Arc::new(watch::Sender::new(auth)),
            refresh_seq: Arc::default(),
            committed_refresh: Arc::default(),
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
        self.auth.borrow().token.clone()
    }

    /// Returns the monotonic credential epoch, incremented whenever [`Self::set_bearer_token`] changes the token.
    #[must_use]
    pub fn auth_epoch(&self) -> u64 {
        self.auth.borrow().epoch
    }

    /// Replaces the bearer token used on subsequent HTTP and SSE requests.
    pub fn set_bearer_token(&self, token: Option<String>) {
        self.auth.send_if_modified(|auth| {
            let changed = auth.token != token;
            if changed {
                auth.token = token;
                auth.epoch = auth.epoch.wrapping_add(1);
                self.invalidate_refreshes();
            }
            changed
        });
    }

    pub(crate) fn subscribe_auth(&self) -> watch::Receiver<AuthState> {
        self.auth.subscribe()
    }

    pub(crate) fn next_refresh_seq(&self) -> u64 {
        self.refresh_seq.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    /// Invalidates any in-flight board refreshes started before this call.
    pub fn invalidate_refreshes(&self) {
        self.mark_refresh_committed(self.next_refresh_seq());
    }

    pub(crate) fn mark_refresh_committed(&self, seq: u64) {
        self.committed_refresh.fetch_max(seq, Ordering::SeqCst);
    }

    pub(crate) fn is_latest_committed_refresh(&self, seq: u64, scope: &CacheScope) -> bool {
        self.committed_refresh.load(Ordering::SeqCst) == seq && self.cache_scope() == *scope
    }

    pub(crate) fn is_current_refresh(&self, seq: u64, scope: &CacheScope) -> bool {
        self.refresh_seq.load(Ordering::SeqCst) == seq && self.cache_scope() == *scope
    }

    /// Returns the offline cache identity scope for the normalized base URL and current bearer token.
    #[must_use]
    pub fn cache_scope(&self) -> CacheScope {
        CacheScope::new(&self.base_url, self.auth.borrow().token.as_deref())
    }

    /// Overrides the maximum response body size in bytes (useful for tests or memory-constrained hosts).
    #[must_use]
    pub const fn with_max_body(mut self, max_body: usize) -> Self {
        self.max_body = max_body;
        self
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let url = format!("{}{API_PREFIX}{path}", self.base_url);
        let req = self.http.request(method, url);
        match &self.auth.borrow().token {
            Some(token) => req.header(AUTHORIZATION, format!("Bearer {token}")),
            None => req,
        }
    }

    pub(super) async fn send_payload(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Payload>,
    ) -> Result<Vec<u8>, ClientError> {
        let patience = body.as_ref().and_then(|payload| payload.secs).map(Duration::from_secs);
        let timeout = patience.map_or(self.timeout, |wanted| wanted.max(self.timeout));
        let mut req = self.request(method, path).timeout(timeout);
        if let Some(payload) = body {
            req = req.header(CONTENT_TYPE, payload.kind).body(payload.bytes);
        }
        let mut req = req.build()?;
        for (key, value) in query {
            req.url_mut().query_pairs_mut().append_pair(key, value);
        }
        let spare = (*req.method() == Method::GET).then(|| req.try_clone()).flatten();
        let patient = patience.map(|_| http_builder(timeout).build()).transpose()?;
        let http = patient.as_ref().unwrap_or(&self.http);
        match (exchange(http, req, self.max_body).await, spare) {
            (Err(err), Some(again)) if connection_dropped(&err) => {
                let unpooled = http_builder(self.timeout).pool_max_idle_per_host(0).build()?;
                exchange(&unpooled, again, self.max_body).await?
            }
            (reply, _) => reply?,
        }
    }
}

fn http_builder(timeout: Duration) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10).min(timeout))
        .read_timeout(timeout)
}

fn connection_dropped(err: &reqwest::Error) -> bool {
    (err.is_request() || err.is_body() || err.is_decode()) && !err.is_connect() && !err.is_timeout()
}

async fn exchange(
    http: &reqwest::Client,
    req: reqwest::Request,
    max_body: usize,
) -> reqwest::Result<Result<Vec<u8>, ClientError>> {
    read_checked_body(http.execute(req).await?, max_body).await
}

fn parse_base_url(raw: &str) -> Result<reqwest::Url, ClientError> {
    reqwest::Url::parse(raw)
        .ok()
        .filter(|url| matches!(url.scheme(), "http" | "https") && url.host_str().is_some())
        .filter(|url| url.query().is_none() && url.fragment().is_none())
        .filter(|url| url.username().is_empty() && url.password().is_none())
        .ok_or_else(|| ClientError::BadUrl { url: raw.to_owned() })
}

pub(super) fn validate_base_url(raw: &str) -> Result<String, ClientError> {
    parse_base_url(raw)?;
    Ok(raw.trim_end_matches('/').to_owned())
}

/// Returns the canonical `scheme://host[:port]` origin for a valid `http`/`https` Drover server URL.
#[must_use]
pub fn server_origin(raw: &str) -> Option<String> {
    let origin = parse_base_url(raw.trim()).ok()?.origin();
    origin.is_tuple().then(|| origin.ascii_serialization())
}

/// Returns `true` when both URLs are valid Drover server URLs sharing the exact same origin (scheme, normalized host, and effective port).
#[must_use]
pub fn same_server_origin(lhs: &str, rhs: &str) -> bool {
    server_origin(lhs).is_some_and(|origin| server_origin(rhs) == Some(origin))
}

async fn read_checked_body(
    mut resp: reqwest::Response,
    max_body: usize,
) -> reqwest::Result<Result<Vec<u8>, ClientError>> {
    let status = resp.status();
    let refused = |body: &[u8]| ClientError::Http {
        status: status.as_u16(),
        message: extract_error_message(body),
    };
    let overflow = |body: &[u8]| {
        if !status.is_success() {
            return refused(body);
        }
        ClientError::Decode {
            message: format!("response body exceeds {max_body} bytes"),
        }
    };
    let cap = u64::try_from(max_body).unwrap_or(u64::MAX);
    if resp.content_length().is_some_and(|len| len > cap) {
        return Ok(Err(overflow(&[])));
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if body.len().saturating_add(chunk.len()) > max_body {
            return Ok(Err(overflow(&body)));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(if status.is_success() {
        Ok(body)
    } else {
        Err(refused(&body))
    })
}
