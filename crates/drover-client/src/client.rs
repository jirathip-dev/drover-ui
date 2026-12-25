use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::epic_of;
use crate::error::ClientError;
use crate::models::{
    AskRecord, DashboardStats, DriveReport, EventRecord, EventsQuery, FleetIssue, HealthResponse, HostIssue, HostPr,
    IssueCreateRequest, JobInfo, JobsWire, LaneActionResult, LaneInfo, LaneTail, NeedsYou, OkResult, OpsRepoRequest,
    Pet, PetList, PrDiff, QueueAddRequest, QueueEntry, QueueParkResult, QueueRemoveResult, QueueResponse, QueueWire,
    RepoStatus, SetupSnapshot, StatusSnapshot, is_plain_file_name,
};
use crate::push::{ActivityToken, ApnsEnv, ApnsRegistration};
use crate::run::RunBinding;
use crate::state::BoardSnapshot;

#[cfg(target_arch = "wasm32")]
#[path = "http_wasm.rs"]
mod transport;
#[cfg(not(target_arch = "wasm32"))]
#[path = "http_native.rs"]
mod transport;
use transport::Method;
#[cfg(not(target_arch = "wasm32"))]
pub use transport::{ClientConfig, DroverClient, same_server_origin, server_origin};
#[cfg(target_arch = "wasm32")]
pub use transport::{DroverClient, LiveStream};

const API_PREFIX: &str = "/api/v1";

/// Default request and idle-read timeout (60s; Drover's SSE keep-alive ticks every 15s).
pub const DEFAULT_TIMEOUT_SECS: u64 = 60;

/// Default delay between SSE reconnect attempts.
pub const DEFAULT_RETRY_MS: u64 = 2_000;

/// Minimum delay between SSE reconnect attempts so `retry_ms = 0` cannot spin-loop.
pub const MIN_RETRY_MS: u64 = 100;

const MAX_BODY: usize = 8 << 20;

#[cfg(not(target_arch = "wasm32"))]
const MAX_PET_SHEET: usize = 16 << 20;

const MAX_ERROR_TEXT: usize = 512;

const CLOSED_EPICS_SECS: i64 = 60;

const ADD_PET_SECS: u64 = 180;

const JSON: &str = "application/json";

const ADD_UNKNOWN: &str =
    "The connection was lost. Drover may still have added the pet, so look at the list before you try again.";

/// Where a new pet comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PetSource {
    Link(String),
    File { id: Option<String>, zip: Vec<u8> },
}

struct Payload {
    kind: &'static str,
    bytes: Vec<u8>,
    secs: Option<u64>,
}

impl Payload {
    const fn json(bytes: Vec<u8>) -> Self {
        Self {
            kind: JSON,
            bytes,
            secs: None,
        }
    }
}

type ClosedEpics = Arc<Mutex<Option<(i64, Vec<FleetIssue>)>>>;

type Query<'a> = &'a [(&'a str, Option<String>)];

#[derive(Serialize)]
struct WriteBody<'a> {
    #[serde(flatten)]
    fields: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    actor: Option<&'a str>,
}

impl DroverClient {
    /// `GET /api/v1/health`.
    pub async fn health(&self) -> Result<HealthResponse, ClientError> {
        self.get_json("/health", &[]).await
    }

    /// `GET /api/v1/status` (with optional `done_hours` lookback).
    pub async fn status(&self, done_hours: Option<u64>) -> Result<StatusSnapshot, ClientError> {
        self.get_json("/status", &[("done_hours", text(done_hours))]).await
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
        let query = [
            ("repo", text(repo)),
            ("all", text(all.then_some(true))),
            ("done_hours", text(done_hours)),
        ];
        let wire: QueueWire = self.get_json("/queue", &query).await?;
        Ok(wire.into())
    }

    /// `GET /api/v1/lanes`.
    pub async fn lanes(&self, repo: Option<&str>) -> Result<Vec<LaneInfo>, ClientError> {
        self.get_json("/lanes", &[("repo", text(repo))]).await
    }

    /// `GET /api/v1/lanes/{name}/tail`.
    pub async fn lane_tail(&self, name: &str, lines: Option<usize>) -> Result<LaneTail, ClientError> {
        let path = segment_path("/lanes", name, "/tail")?;
        self.get_json(&path, &[("lines", text(lines))]).await
    }

    /// `GET /api/v1/asks`.
    pub async fn asks(&self, repo: Option<&str>, open: bool) -> Result<Vec<AskRecord>, ClientError> {
        let query = [("open", text(Some(open))), ("repo", text(repo))];
        self.get_json("/asks", &query).await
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
        let query = [
            ("repo", query.repo.clone()),
            ("limit", text(query.limit)),
            ("before_seq", text(query.before_seq)),
            ("kind", (!query.kinds.is_empty()).then(|| query.kinds.join(","))),
        ];
        self.get_json("/events", &query).await
    }

    /// `GET /api/v1/issues`.
    pub async fn issues(&self, repo: Option<&str>, open: bool) -> Result<Vec<FleetIssue>, ClientError> {
        let query = [("open", text(Some(open))), ("repo", text(repo))];
        self.get_json("/issues", &query).await
    }

    /// `GET /api/v1/repos/{repo}/issues`.
    pub async fn repo_issues(&self, repo: &str) -> Result<Vec<HostIssue>, ClientError> {
        self.get_json(&segment_path("/repos", repo, "/issues")?, &[]).await
    }

    /// `GET /api/v1/repos/{repo}/prs`.
    pub async fn repo_prs(&self, repo: &str, open: bool) -> Result<Vec<HostPr>, ClientError> {
        let path = segment_path("/repos", repo, "/prs")?;
        self.get_json(&path, &[("open", text(Some(open)))]).await
    }

    /// `GET /api/v1/repos/{repo}/prs/{number}/diff`.
    pub async fn pr_diff(&self, repo: &str, number: u64) -> Result<PrDiff, ClientError> {
        let path = segment_path("/repos", repo, &format!("/prs/{number}/diff"))?;
        self.get_json(&path, &[]).await
    }

    /// Mark an untracked pull request ready for review.
    pub async fn mark_pr_ready(&self, repo: &str, number: u64) -> Result<Value, ClientError> {
        let path = segment_path("/repos", repo, &format!("/pulls/{number}/ready"))?;
        self.post_json(&path, &json!({"actor":"ui"})).await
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

    /// `POST /api/v1/push/apns`: registers this device's alert token.
    pub async fn register_apns(
        &self,
        token: &str,
        env: ApnsEnv,
        device_id: &str,
    ) -> Result<ApnsRegistration, ClientError> {
        let body = json!({ "token": token, "env": env, "device_id": device_id });
        self.post_json("/push/apns", &body).await
    }

    /// `DELETE /api/v1/push/apns`: forgets every alert token of this device.
    pub async fn unregister_apns(&self, device_id: &str) -> Result<bool, ClientError> {
        self.forget_tokens("/push/apns", &json!({ "device_id": device_id }))
            .await
    }

    /// `POST /api/v1/push/apns/activity`: registers a Live Activity push-to-start or update token.
    pub async fn register_apns_activity(
        &self,
        token: &str,
        env: ApnsEnv,
        device_id: &str,
        activity: &ActivityToken,
    ) -> Result<ApnsRegistration, ClientError> {
        let body = match activity {
            ActivityToken::Start => json!({ "token": token, "env": env, "device_id": device_id, "kind": "start" }),
            ActivityToken::Update { activity_id, pinned } => json!({
                "token": token, "env": env, "device_id": device_id, "kind": "update",
                "activity_id": activity_id, "pinned": pinned,
            }),
        };
        self.post_json("/push/apns/activity", &body).await
    }

    /// `DELETE /api/v1/push/apns/activity`: forgets one kind of activity token, or all of this device's.
    pub async fn unregister_apns_activity(
        &self,
        device_id: &str,
        activity: Option<&ActivityToken>,
    ) -> Result<bool, ClientError> {
        let body = match activity {
            None => json!({ "device_id": device_id }),
            Some(ActivityToken::Start) => json!({ "device_id": device_id, "kind": "start" }),
            Some(ActivityToken::Update { activity_id, .. }) => {
                json!({ "device_id": device_id, "kind": "update", "activity_id": activity_id })
            }
        };
        self.forget_tokens("/push/apns/activity", &body).await
    }

    async fn forget_tokens(&self, path: &str, body: &Value) -> Result<bool, ClientError> {
        let payload = Some(serde_json::to_vec(body)?);
        let reply: Value = self.send_json(Method::DELETE, path, &[], payload).await?;
        Ok(reply.get("removed").and_then(Value::as_bool).unwrap_or_default())
    }

    /// `GET /api/v1/setup`.
    pub async fn setup(&self, repo: Option<&str>) -> Result<SetupSnapshot, ClientError> {
        self.get_json("/setup", &[("repo", text(repo))]).await
    }

    /// `GET /api/v1/jobs`, normalized whether the server returns a bare array or `{ jobs: [...] }`.
    pub async fn jobs(&self, repo: Option<&str>) -> Result<Vec<JobInfo>, ClientError> {
        let wire: JobsWire = self.get_json("/jobs", &[("repo", text(repo))]).await?;
        Ok(wire.into())
    }

    /// `GET /api/v1/needs-you`.
    pub async fn needs_you(&self) -> Result<NeedsYou, ClientError> {
        self.get_json("/needs-you", &[]).await
    }

    /// `GET /api/v1/pets`.
    pub async fn pets(&self) -> Result<PetList, ClientError> {
        self.get_json("/pets", &[]).await
    }

    /// The picture at a pet's `sheet` path, for apps that cannot load it by URL.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn pet_sheet(&self, sheet: &str) -> Result<Vec<u8>, ClientError> {
        let (path, query) = pet_sheet_path(sheet).ok_or_else(|| ClientError::BadUrl { url: sheet.to_owned() })?;
        let roomy = self.clone().with_max_body(MAX_PET_SHEET);
        roomy.send_bytes(Method::GET, path, &query, None).await
    }

    /// `PUT /api/v1/pets/agents/{agent}`, returning the new list.
    pub async fn choose_pet(&self, agent: &str, pet: &str) -> Result<PetList, ClientError> {
        let path = segment_path("/pets/agents", agent, "")?;
        let body = serde_json::to_vec(&json!({ "pet": pet }))?;
        self.send_json(Method::PUT, &path, &[], Some(body)).await
    }

    /// `POST /api/v1/pets`. After a lost connection it looks for a pet that `known` does not have yet.
    pub async fn add_pet(&self, source: PetSource, known: &[Pet]) -> Result<Pet, ClientError> {
        let (id, kind, bytes) = match source {
            PetSource::Link(link) => (None, JSON, serde_json::to_vec(&json!({ "url": link.trim() }))?),
            PetSource::File { id, zip } => (id, "application/zip", zip),
        };
        let payload = Payload {
            kind,
            bytes,
            secs: Some(ADD_PET_SECS),
        };
        match self.send_payload(Method::POST, "/pets", &[], Some(payload)).await {
            Ok(reply) => Ok(serde_json::from_slice(&reply)?),
            Err(ClientError::Network { .. }) => {
                let fresh = id.filter(|id| known.iter().all(|pet| pet.id != *id));
                let added = match fresh {
                    Some(id) => self
                        .pets()
                        .await
                        .ok()
                        .and_then(|list| list.pets.into_iter().find(|pet| pet.id == id)),
                    None => None,
                };
                added.ok_or_else(|| ClientError::Network {
                    message: ADD_UNKNOWN.into(),
                    offline: false,
                })
            }
            Err(err) => Err(err),
        }
    }

    /// `DELETE /api/v1/pets/{id}`, returning the new list. Its agents go back to their default pet.
    pub async fn remove_pet(&self, id: &str) -> Result<PetList, ClientError> {
        let path = segment_path("/pets", id, "")?;
        self.send_json(Method::DELETE, &path, &[], None).await
    }

    /// `POST /api/v1/jobs/{repo}/{job}/run`.
    pub async fn job_run(&self, repo: &str, job: &str, force: bool) -> Result<Value, ClientError> {
        let path = segment_path(&segment_path("/jobs", repo, "")?, job, "/run")?;
        self.post_json(&path, &json!({ "force": force })).await
    }

    /// Fetches a full [`BoardSnapshot`] concurrently across Drover's core read endpoints.
    pub async fn fetch_board_snapshot(
        &self,
        done_hours: u64,
        events_limit: usize,
    ) -> Result<BoardSnapshot, ClientError> {
        let fetched = self.fetch_board_reserving_setup(done_hours, events_limit, || ());
        fetched.await.map(|(snapshot, ())| snapshot)
    }

    pub(crate) async fn fetch_board_reserving_setup<R>(
        &self,
        done_hours: u64,
        events_limit: usize,
        reserve_setup: impl FnOnce() -> R,
    ) -> Result<(BoardSnapshot, R), ClientError> {
        let events_query = EventsQuery {
            limit: Some(events_limit),
            ..EventsQuery::default()
        };
        let (status, dashboard, queue, lanes, asks, events, issues) = tokio::try_join!(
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
        let (setup, jobs, needs_you, pets) =
            tokio::join!(self.setup(None), self.jobs(None), self.needs_you(), self.pets());
        let (setup, setup_error) = soft_optional_endpoint(setup);
        let (jobs, jobs_error) = soft_optional_endpoint(jobs);
        let (needs_you, needs_you_error) = soft_optional_endpoint(needs_you);
        let (pets, pets_error) = soft_optional_endpoint(pets);
        let recent_done = if queue.recent_done.is_empty() {
            status.recent_done.clone()
        } else {
            queue.recent_done
        };
        let snapshot = BoardSnapshot {
            fetched_at: status.now,
            status: Some(status),
            stats: Some(dashboard),
            queue: queue.items,
            recent_done,
            done_hours: queue.done_hours.unwrap_or(done_hours),
            lanes,
            asks,
            events,
            issues,
            closed_epic_issues,
            setup,
            setup_error,
            jobs,
            jobs_error,
            needs_you,
            needs_you_error,
            pets,
            pets_error,
        };
        Ok((snapshot, setup_token))
    }

    fn cached_epics(&self) -> MutexGuard<'_, Option<(i64, Vec<FleetIssue>)>> {
        self.closed_epics.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn closed_epic_issues(&self, open: &[FleetIssue], now: i64) -> Vec<FleetIssue> {
        if !open.iter().any(|issue| epic_of(&issue.labels).is_some()) {
            *self.cached_epics() = None;
            return Vec::new();
        }
        if let Some((at, cached)) = &*self.cached_epics()
            && (0..CLOSED_EPICS_SECS).contains(&now.saturating_sub(*at))
        {
            return cached.clone();
        }
        let Ok(mut closed) = self.issues(None, false).await else {
            return self.cached_epics().clone().unwrap_or_default().1;
        };
        closed.retain(|issue| issue.state.eq_ignore_ascii_case("closed") && epic_of(&issue.labels).is_some());
        *self.cached_epics() = Some((now, closed.clone()));
        closed
    }

    /// `POST /api/v1/asks/{id}/answer`.
    pub async fn answer_ask(&self, id: &str, choice: &str, actor: Option<&str>) -> Result<AskRecord, ClientError> {
        let path = segment_path("/asks", id, "/answer")?;
        self.write(&path, json!({ "choice": choice }), actor).await
    }

    /// `POST /api/v1/queue`.
    pub async fn queue_add(&self, request: &QueueAddRequest) -> Result<QueueEntry, ClientError> {
        self.post_json("/queue", request).await
    }

    /// `DELETE /api/v1/queue/{repo}/{issue}`.
    pub async fn queue_remove(&self, repo: &str, issue: u64) -> Result<QueueRemoveResult, ClientError> {
        let path = segment_path("/queue", repo, &format!("/{issue}"))?;
        self.send_json(Method::DELETE, &path, &[], None).await
    }

    /// `POST /api/v1/queue/{repo}/reorder`.
    pub async fn queue_reorder(&self, repo: &str, order: &[u64], actor: Option<&str>) -> Result<OkResult, ClientError> {
        let path = segment_path("/queue", repo, "/reorder")?;
        self.write(&path, json!({ "order": order }), actor).await
    }

    /// `POST /api/v1/queue/{repo}/{issue}/blockers`.
    pub async fn queue_set_blockers(
        &self,
        repo: &str,
        issue: u64,
        blockers: &[u64],
        actor: Option<&str>,
    ) -> Result<OkResult, ClientError> {
        let path = segment_path("/queue", repo, &format!("/{issue}/blockers"))?;
        self.write(&path, json!({ "blockers": blockers }), actor).await
    }

    /// `POST /api/v1/queue/{repo}/{issue}/park`.
    pub async fn queue_set_parked(
        &self,
        repo: &str,
        issue: u64,
        parked: bool,
        actor: Option<&str>,
    ) -> Result<QueueParkResult, ClientError> {
        let path = segment_path("/queue", repo, &format!("/{issue}/park"))?;
        self.write(&path, json!({ "parked": parked }), actor).await
    }

    /// `POST /api/v1/lanes/{name}/stop`.
    pub async fn lane_stop(&self, name: &str, actor: Option<&str>) -> Result<LaneActionResult, ClientError> {
        self.write(&segment_path("/lanes", name, "/stop")?, json!({}), actor)
            .await
    }

    /// `POST /api/v1/lanes/{name}/kill`.
    pub async fn lane_kill(&self, name: &str, actor: Option<&str>) -> Result<LaneActionResult, ClientError> {
        self.write(&segment_path("/lanes", name, "/kill")?, json!({}), actor)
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
        let path = segment_path("/repos", repo, "/pause")?;
        self.write(&path, json!({ "paused": paused }), actor).await
    }

    /// `POST /api/v1/drive`.
    pub async fn drive(&self, repo: Option<&str>) -> Result<Vec<DriveReport>, ClientError> {
        let body = repo.map_or_else(|| json!({}), |repo| json!({ "repo": repo }));
        self.post_json("/drive", &body).await
    }

    /// `POST /api/v1/repos/{repo}/issues`.
    pub async fn create_issue(&self, repo: &str, request: &IssueCreateRequest) -> Result<HostIssue, ClientError> {
        self.post_json(&segment_path("/repos", repo, "/issues")?, request).await
    }

    /// `POST /api/v1/ops/housekeep`.
    pub async fn ops_housekeep(&self) -> Result<Value, ClientError> {
        self.post_json("/ops/housekeep", &json!({})).await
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

    async fn send_bytes(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Vec<u8>>,
    ) -> Result<Vec<u8>, ClientError> {
        self.send_payload(method, path, query, body.map(Payload::json)).await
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

    async fn get_json<T: DeserializeOwned>(&self, path: &str, query: Query<'_>) -> Result<T, ClientError> {
        let given = query.iter().filter_map(|(key, value)| Some((*key, value.as_deref()?)));
        self.send_json(Method::GET, path, &given.collect::<Vec<_>>(), None)
            .await
    }

    async fn post_json<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> Result<T, ClientError> {
        let payload = serde_json::to_vec(body).map_err(|err| ClientError::Local {
            message: format!("encode request body: {err}"),
        })?;
        self.send_json(Method::POST, path, &[], Some(payload)).await
    }

    async fn write<T: DeserializeOwned>(
        &self,
        path: &str,
        fields: Value,
        actor: Option<&str>,
    ) -> Result<T, ClientError> {
        self.post_json(path, &WriteBody { fields, actor }).await
    }
}

fn text(value: Option<impl ToString>) -> Option<String> {
    value.map(|value| value.to_string())
}

pub(crate) fn is_valid_segment_bytes(bytes: &[u8]) -> bool {
    let valid_byte = |&b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    bytes.first().is_some_and(|&first| first != b'.') && bytes.iter().all(valid_byte)
}

const fn is_unreserved_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~')
}

fn percent_escape(b: u8) -> [char; 3] {
    let hex = |n: u8| char::from_digit(u32::from(n), 16).map_or('0', |c| c.to_ascii_uppercase());
    ['%', hex(b >> 4), hex(b & 0xF)]
}

fn percent_encode(byte: u8) -> String {
    if is_unreserved_byte(byte) {
        char::from(byte).to_string()
    } else {
        percent_escape(byte).into_iter().collect()
    }
}

/// API path `/asks/{id}/images/{name}` with the file name percent-encoded, or `None` when either part cannot be served.
#[must_use]
pub fn ask_image_path(id: &str, name: &str) -> Option<String> {
    let encoded = || name.bytes().map(percent_encode).collect::<String>();
    (is_valid_segment_bytes(id.as_bytes()) && is_plain_file_name(name))
        .then(|| format!("/asks/{id}/images/{}", encoded()))
}

#[cfg(not(target_arch = "wasm32"))]
fn pet_sheet_path(sheet: &str) -> Option<(&str, Vec<(&str, &str)>)> {
    let route = sheet.strip_prefix(API_PREFIX)?;
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    let id = path.strip_prefix("/pets/")?.strip_suffix("/sheet")?;
    let pairs = query.split('&').filter_map(|pair| pair.split_once('='));
    is_valid_segment_bytes(id.as_bytes()).then(|| (path, pairs.collect()))
}

fn segment_path(root: &str, segment: &str, rest: &str) -> Result<String, ClientError> {
    if is_valid_segment_bytes(segment.as_bytes()) {
        Ok(format!("{root}/{segment}{rest}"))
    } else {
        Err(ClientError::BadUrl {
            url: format!("{root}/{segment}"),
        })
    }
}

pub(crate) fn extract_error_message(body: &[u8]) -> String {
    let parsed = serde_json::from_slice::<Value>(body).unwrap_or_default();
    let raw = String::from_utf8_lossy(body);
    let text = ["error", "message"]
        .iter()
        .filter_map(|key| Some(parsed.get(key)?.as_str()?.trim()))
        .find(|text| !text.is_empty());
    truncate_chars(text.unwrap_or(raw.trim()), MAX_ERROR_TEXT)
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
#[path = "client_kani.rs"]
mod kani_proofs;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::transport::validate_base_url;
    use super::*;
    use crate::cache::CacheScope;

    #[test]
    fn ask_image_paths_encode_plain_names_and_refuse_the_rest() {
        assert_eq!(
            ask_image_path("a1", "a b.png").as_deref(),
            Some("/asks/a1/images/a%20b.png")
        );
        assert_eq!(
            ask_image_path("a1", "é#?.png").as_deref(),
            Some("/asks/a1/images/%C3%A9%23%3F.png")
        );
        assert_eq!(ask_image_path("a1", ".env"), None);
        assert_eq!(ask_image_path("../x", "a.png"), None);
    }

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

        assert_eq!(
            segment_path("/repos", "drover-ui", "/prs").unwrap(),
            "/repos/drover-ui/prs"
        );
        assert!(segment_path("/repos", "", "").is_err());
        assert!(segment_path("/repos", "../etc", "").is_err());
        assert!(segment_path("/repos", "a/b", "").is_err());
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
