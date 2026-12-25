#![allow(clippy::unwrap_used, reason = "integration test mock server fails tests loudly")]

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::response::sse::{Event, Sse};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures_util::{StreamExt as _, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, mpsc};

pub type MockSseTx = mpsc::UnboundedSender<Result<Event, Infallible>>;

#[derive(Default)]
pub struct MockState {
    pub stream_hits: AtomicUsize,
    pub last_event_ids: Mutex<Vec<Option<String>>>,
    pub auth_headers: Mutex<Vec<Option<String>>>,
    pub stream_status: Mutex<Option<StatusCode>>,
    pub status_override: Mutex<Option<StatusCode>>,
    pub setup_404: AtomicUsize,
    pub jobs_404: AtomicUsize,
    pub setup_status: Mutex<Option<StatusCode>>,
    pub jobs_status: Mutex<Option<StatusCode>>,
    pub jobs_body: Mutex<Option<Value>>,
    pub board_tick: AtomicUsize,
    pub preserve_board_tick: AtomicBool,
    pub keepalive_only_on_reconnect: AtomicBool,
    pub keepalive_only: AtomicBool,
    pub manual_sse: AtomicBool,
    pub sse_senders: Mutex<Vec<MockSseTx>>,
    pub status_failures_remaining: AtomicUsize,
    pub silent_after_first_stream: AtomicBool,
    pub silent_all_streams: AtomicBool,
    pub empty_first_stream: AtomicBool,
    pub events_hits: AtomicUsize,
    pub events_hit_notify: tokio::sync::Notify,
    pub events_started: Mutex<Option<tokio::sync::oneshot::Sender<usize>>>,
    pub events_release: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    pub lane_role: Mutex<Option<String>>,
    pub lane_since: Mutex<Option<i64>>,
    pub lane_controls: AtomicUsize,
    pub epic_issues: AtomicBool,
    pub closed_issue_hits: AtomicUsize,
    pub closed_issues_fail: AtomicBool,
    pub needs_you: Mutex<Option<(StatusCode, Value)>>,
    pub pets: Mutex<Option<(StatusCode, Value)>>,
    pub sheet_bytes: AtomicUsize,
    pub sheet_versions: Mutex<Vec<Option<String>>>,
    pub event_kinds: Mutex<Vec<Option<String>>>,
}

pub async fn start_mock() -> (String, Arc<MockState>) {
    let state = Arc::new(MockState::default());
    let app = Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/status", get(status))
        .route("/api/v1/stats", get(stats))
        .route("/api/v1/queue", get(queue).post(queue_add))
        .route("/api/v1/queue/{repo}/{issue}", delete(queue_remove))
        .route("/api/v1/queue/{repo}/reorder", post(ok_handler))
        .route("/api/v1/queue/{repo}/{issue}/blockers", post(ok_handler))
        .route("/api/v1/queue/{repo}/{issue}/park", post(queue_park))
        .route("/api/v1/lanes", get(lanes))
        .route("/api/v1/lanes/{name}/tail", get(lane_tail))
        .route("/api/v1/lanes/{name}/stop", post(lane_stop))
        .route("/api/v1/lanes/{name}/kill", post(lane_kill))
        .route("/api/v1/asks", get(asks))
        .route("/api/v1/asks/{id}/answer", post(ask_answer))
        .route("/api/v1/asks/{id}/images/{name}", get(ask_image))
        .route("/api/v1/events", get(events))
        .route("/api/v1/issues", get(issues))
        .route("/api/v1/repos/{repo}/pause", post(repo_pause))
        .route("/api/v1/repos/{repo}/issues", get(repo_issues))
        .route("/api/v1/repos/{repo}/prs", get(repo_prs))
        .route("/api/v1/repos/{repo}/prs/{number}/diff", get(pr_diff))
        .route("/api/v1/drive", post(drive))
        .route("/api/v1/setup", get(setup))
        .route("/api/v1/jobs", get(jobs))
        .route("/api/v1/jobs/{repo}/{job}/run", post(job_run))
        .route("/api/v1/stream", get(sse_stream))
        .merge(auxiliary_routes())
        .with_state(state.clone());

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    (format!("http://{addr}"), state)
}

fn auxiliary_routes() -> Router<Arc<MockState>> {
    let op = |name: &'static str| post(move || async move { Json(json!({ "op": name })) });
    Router::new()
        .route("/api/v1/needs-you", get(needs_you))
        .route("/api/v1/pets", get(pets))
        .route("/api/v1/pets/{id}/sheet", get(pet_sheet))
        .route("/api/v1/repos/{repo}/pulls/{number}/ready", post(pr_ready))
        .route(
            "/api/v1/push/vapid-key",
            get(|| async { Json(json!({ "key": "vapid-pub" })) }),
        )
        .route(
            "/api/v1/push/subscribe",
            post(|| async { Json(json!({ "subscribed": true })) })
                .delete(|| async { Json(json!({ "subscribed": false })) }),
        )
        .route("/api/v1/ops/housekeep", op("housekeep"))
        .route("/api/v1/ops/mirror-sync", op("mirror-sync"))
        .route("/api/v1/ops/mirror-watch", op("mirror-watch"))
        .route("/api/v1/ops/jobs-run", op("jobs-run"))
}

async fn health(State(st): State<Arc<MockState>>, headers: HeaderMap) -> Json<Value> {
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    st.auth_headers.lock().await.push(auth);
    Json(json!({ "ok": true, "version": "0.9.0", "sha": "abc1234" }))
}

async fn status(State(st): State<Arc<MockState>>) -> impl IntoResponse {
    if let Some(code) = *st.status_override.lock().await {
        return (code, Json(json!({ "error": "status refused" }))).into_response();
    }
    let mut rem = st.status_failures_remaining.load(Ordering::SeqCst);
    while rem > 0 {
        match st
            .status_failures_remaining
            .compare_exchange(rem, rem - 1, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => {
                return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "booting" }))).into_response();
            }
            Err(actual) => rem = actual,
        }
    }
    let tick = st.board_tick.load(Ordering::SeqCst);
    let now = i64::try_from(tick).unwrap_or(0) * 100 + 1_700_000_000;
    Json(json!({
        "now": now,
        "heavy": { "active": 1, "max": 2, "holders": [{ "repo": "drover-ui", "issue": 49, "lane": "drv-drover-ui-49-impl", "role": "impl" }] },
        "heavy_in_flight": 1,
        "heavy_cap": 2,
        "repos": [{
            "name": "drover-ui", "provider": "anvil", "slug": "drover-ui", "integration": "staging",
            "paused": false, "auto_recovery": true, "recovery_active": false,
            "in_flight": 1, "effective_cap": 2, "configured_cap": 2, "queued": 1, "open_asks": 1,
            "web_url": "https://anvil.local/drover-ui", "max_rounds": 3, "heavy": true
        }],
        "active_lanes": [],
        "open_asks": [],
        "recent_events": [],
        "recent_done": [{ "repo": "drover-ui", "issue": 48, "title": "web parity", "pr_number": 55, "merge_sha": "d8f9943", "merged_at": now - 60 }],
        "accounts": [{
            "provider": "claude", "active": "main", "rotation": ["main"],
            "accounts": [{ "name": "main", "state": "signed_in", "left_pct": 82, "windows": [{ "label": "5h", "used_pct": 18 }] }]
        }]
    }))
    .into_response()
}

async fn stats() -> Json<Value> {
    Json(json!({
        "merged_7d": 12, "merged_daily": [1, 2, 3, 2, 1, 2, 1], "done_today": 1,
        "busy": 1, "approval": 0, "owner": 1, "rate_limited": 0, "rounds_per_issue": 1.25,
        "in_flight": 1, "in_flight_cap": 3, "needs_you": 1, "in_progress": 1, "queued": 2
    }))
}

#[derive(Deserialize)]
struct QueueQ {
    done_hours: Option<u64>,
}

async fn queue(Query(q): Query<QueueQ>) -> Json<Value> {
    let items = json!([{
        "repo": "drover-ui", "issue": 49, "position": 0, "stage": "impl", "round": 1,
        "blocked_by": [], "lane": "drv-drover-ui-49-impl", "title": "Wave 1 client+ffi",
        "failed_heads": [], "updated_at": 1_700_000_000
    }]);
    if let Some(hours) = q.done_hours {
        Json(json!({ "items": items, "recent_done": [], "done_hours": hours }))
    } else {
        Json(items)
    }
}

async fn queue_add(Json(body): Json<Value>) -> Json<Value> {
    Json(json!({
        "repo": body.get("repo"), "issue": body.get("issue"), "position": 1, "stage": "queued", "round": 0
    }))
}

async fn queue_remove() -> Json<Value> {
    Json(json!({ "removed": true }))
}

async fn queue_park(Json(body): Json<Value>) -> Json<Value> {
    Json(json!({ "ok": true, "parked": body.get("parked"), "changed": true }))
}

async fn ok_handler() -> Json<Value> {
    Json(json!({ "ok": true }))
}

async fn lanes(State(st): State<Arc<MockState>>) -> Json<Value> {
    let role = st.lane_role.lock().await.clone().unwrap_or_else(|| "impl".to_owned());
    let since = st.lane_since.lock().await.unwrap_or(1_700_000_000);
    Json(json!([{
        "name": "drv-drover-ui-49-impl", "repo": "drover-ui", "issue": 49, "role": role,
        "state": "working", "cwd": "/tmp/wt", "tok_s": 55, "cpu_pct": 42, "since": since
    }]))
}

async fn lane_tail(Path(name): Path<String>) -> Json<Value> {
    Json(json!({ "name": name, "tail": "compiling drover-client\n" }))
}

async fn lane_stop(State(st): State<Arc<MockState>>, Path(name): Path<String>) -> Json<Value> {
    st.lane_controls.fetch_add(1, Ordering::SeqCst);
    Json(json!({ "ok": true, "name": name, "action": "stop" }))
}

async fn lane_kill(State(st): State<Arc<MockState>>, Path(name): Path<String>) -> Json<Value> {
    st.lane_controls.fetch_add(1, Ordering::SeqCst);
    Json(json!({ "ok": true, "name": name, "action": "kill" }))
}

async fn asks() -> Json<Value> {
    Json(json!([{
        "id": "ask-1", "repo": "drover-ui", "issue": 49, "kind": "owner",
        "question": "Ship Wave 1?", "options": ["Yes", "Hold"], "status": "open", "created_at": 1_700_000_000,
        "images": ["/work/docs/design/mockup.png", "/work/../.env", "/work/docs/home é.png"]
    }]))
}

async fn ask_answer(Path(id): Path<String>, Json(body): Json<Value>) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    let choice = body.get("choice").and_then(Value::as_str).unwrap_or_default();
    if choice.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, Json(json!({ "error": "choice is required" }))));
    }
    Ok(Json(json!({
        "id": id, "repo": "drover-ui", "issue": 49, "kind": "owner", "question": "Ship Wave 1?",
        "options": ["Yes", "Hold"], "status": "answered", "answer": choice, "answered_by": "owner",
        "created_at": 1_700_000_000, "answered_at": 1_700_000_050
    })))
}

async fn ask_image(Path((_, name)): Path<(String, String)>) -> impl IntoResponse {
    if !["mockup.png", "home é.png"].contains(&name.as_str()) {
        return (StatusCode::NOT_FOUND, [("content-type", "image/png")], Vec::new());
    }
    (StatusCode::OK, [("content-type", "image/png")], vec![137u8, 80, 78, 71])
}

async fn pr_ready(Path((repo, number)): Path<(String, u64)>) -> Json<Value> {
    Json(json!({ "ok": true, "repo": repo, "number": number }))
}

#[derive(Deserialize)]
struct EventsQ {
    limit: Option<usize>,
    kind: Option<String>,
}

async fn events(State(st): State<Arc<MockState>>, Query(q): Query<EventsQ>) -> Json<Value> {
    st.event_kinds.lock().await.push(q.kind.clone());
    st.events_hits.fetch_add(1, Ordering::SeqCst);
    st.events_hit_notify.notify_waiters();
    if let Some(tx) = st.events_started.lock().await.take()
        && tx.send(q.limit.unwrap_or(0)).is_err()
    {}
    let release = st.events_release.lock().await.take();
    if let Some(rx) = release {
        drop(rx.await);
    }
    let seq = i64::try_from(st.board_tick.load(Ordering::SeqCst)).unwrap_or(0) + 10;
    Json(json!([{
        "seq": seq, "ts": 1_700_000_010, "repo": "drover-ui", "issue": 49,
        "kind": "spawn-impl", "actor": "drover", "data": { "lane": "drv-drover-ui-49-impl" }
    }]))
}

#[derive(Deserialize)]
struct IssuesQ {
    open: Option<bool>,
}

async fn issues(State(st): State<Arc<MockState>>, Query(q): Query<IssuesQ>) -> impl IntoResponse {
    let labels = if st.epic_issues.load(Ordering::SeqCst) {
        json!(["epic:wave"])
    } else {
        json!([])
    };
    let open = json!({
        "repo": "drover-ui", "paused": false, "number": 49, "title": "Wave 1", "state": "open", "queued": true,
        "labels": labels
    });
    if q.open == Some(false) {
        st.closed_issue_hits.fetch_add(1, Ordering::SeqCst);
        if st.closed_issues_fail.load(Ordering::SeqCst) {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({ "error": "issues offline" })),
            )
                .into_response();
        }
        return Json(json!([
            open,
            {"repo": "drover-ui", "number": 40, "title": "Wave 0", "state": "closed", "labels": ["epic:wave"]},
            {"repo": "drover-ui", "number": 41, "title": "Other", "state": "closed", "labels": []}
        ]))
        .into_response();
    }
    Json(json!([open])).into_response()
}

async fn repo_pause(Path(repo): Path<String>, Json(body): Json<Value>) -> Json<Value> {
    Json(json!({ "name": repo, "paused": body.get("paused") }))
}

async fn repo_prs() -> Json<Value> {
    Json(json!([{
        "number": 61, "issue": 49, "title": "Wave 1", "state": "open", "head_branch": "drover/issue-49", "base_branch": "staging"
    }]))
}

async fn pr_diff() -> Json<Value> {
    Json(json!({ "diff": "diff --git a/Cargo.toml b/Cargo.toml\n" }))
}

async fn drive() -> Json<Value> {
    Json(
        json!([{ "repo": "drover-ui", "actions": ["spawned impl"], "recovery_active": false, "effective_cap": 2, "in_flight": 1 }]),
    )
}

async fn setup(State(st): State<Arc<MockState>>) -> impl IntoResponse {
    if let Some(status) = *st.setup_status.lock().await {
        return (
            status,
            Json(json!({ "error": format!("setup status {}", status.as_u16()) })),
        )
            .into_response();
    }
    if st.setup_404.load(Ordering::SeqCst) > 0 {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response();
    }
    Json(json!({ "repos": [{ "repo": "drover-ui", "scanned_at": 1_700_000_000, "gaps": [] }] })).into_response()
}

fn newer(answer: Option<&(StatusCode, Value)>) -> (StatusCode, Json<Value>) {
    let missing = || (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" })));
    answer.map_or_else(missing, |(status, body)| (*status, Json(body.clone())))
}

async fn needs_you(State(st): State<Arc<MockState>>) -> impl IntoResponse {
    newer(st.needs_you.lock().await.as_ref())
}

async fn pets(State(st): State<Arc<MockState>>) -> impl IntoResponse {
    newer(st.pets.lock().await.as_ref())
}

async fn pet_sheet(State(st): State<Arc<MockState>>, Query(q): Query<HashMap<String, String>>) -> Vec<u8> {
    st.sheet_versions.lock().await.push(q.get("v").cloned());
    vec![7; st.sheet_bytes.load(Ordering::SeqCst)]
}

async fn repo_issues() -> Json<Value> {
    Json(json!([{ "number": 51, "title": "Backlog item", "state": "open", "labels": ["feat"] }]))
}

async fn jobs(State(st): State<Arc<MockState>>) -> impl IntoResponse {
    if let Some(status) = *st.jobs_status.lock().await {
        return (
            status,
            Json(json!({ "error": format!("jobs status {}", status.as_u16()) })),
        )
            .into_response();
    }
    if st.jobs_404.load(Ordering::SeqCst) > 0 {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not found" }))).into_response();
    }
    if let Some(body) = st.jobs_body.lock().await.clone() {
        return Json(body).into_response();
    }
    Json(json!({
        "jobs": [{
            "repo": "drover-ui",
            "job": "speed-app",
            "kind": "ratchet",
            "ratchet": true,
            "enabled": true,
            "interval_secs": 604_800,
            "last_run_at": 1_699_990_000,
            "next_run_at": 1_700_594_800,
            "due": false,
            "status": "ok",
            "open_issue": 49,
            "metrics": [{
                "name": "status-ms",
                "value": 14,
                "prev_value": 22,
                "unit": "ms",
                "better": "lower",
                "slipped": false,
                "history": [25, 22, 14]
            }]
        }]
    }))
    .into_response()
}

async fn job_run(Path((repo, job)): Path<(String, String)>, Json(body): Json<Value>) -> Json<Value> {
    Json(json!({ "ok": true, "started": true, "repo": repo, "job": job, "force": body.get("force") }))
}

async fn sse_stream(State(st): State<Arc<MockState>>, headers: HeaderMap) -> impl IntoResponse {
    let last_id = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    st.last_event_ids.lock().await.push(last_id);
    if let Some(status) = *st.stream_status.lock().await {
        return (status, Json(json!({ "error": "stream refused" }))).into_response();
    }
    let hit = st.stream_hits.fetch_add(1, Ordering::SeqCst);
    if !st.preserve_board_tick.load(Ordering::SeqCst) {
        st.board_tick.store(hit + 1, Ordering::SeqCst);
    }
    if st.manual_sse.load(Ordering::SeqCst) {
        let (tx, rx) = mpsc::unbounded_channel::<Result<Event, Infallible>>();
        st.sse_senders.lock().await.push(tx);
        let body = stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|item| (item, rx)) });
        return Sse::new(body).into_response();
    }
    if st.keepalive_only.load(Ordering::SeqCst) || (hit > 0 && st.keepalive_only_on_reconnect.load(Ordering::SeqCst)) {
        let keepalive = stream::once(async { Ok::<Event, Infallible>(Event::default().comment("keep-alive")) })
            .chain(stream::pending());
        return Sse::new(keepalive).into_response();
    }
    if st.silent_all_streams.load(Ordering::SeqCst) || (hit >= 1 && st.silent_after_first_stream.load(Ordering::SeqCst))
    {
        return Sse::new(stream::pending::<Result<Event, Infallible>>()).into_response();
    }
    if hit == 0 && st.empty_first_stream.load(Ordering::SeqCst) {
        return Sse::new(stream::empty::<Result<Event, Infallible>>()).into_response();
    }
    let payload = if hit == 0 {
        vec![Ok::<Event, Infallible>(
            Event::default().id("1").event("update").data("init"),
        )]
    } else {
        vec![Ok::<Event, Infallible>(
            Event::default().id("2").event("update").data("tick"),
        )]
    };
    Sse::new(stream::iter(payload)).into_response()
}
