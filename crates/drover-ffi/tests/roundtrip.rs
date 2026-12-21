//! End-to-end FFI bridge tests covering cache hydration, async reads/writes, SSE callbacks, and `SseDecoder`.
#![allow(clippy::unwrap_used, reason = "integration test helpers fail tests loudly")]

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::Query;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::sse::{Event, Sse};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use drover_client::{BoardSnapshot, CacheScope, SnapshotCache};
use drover_ffi::models::FfiIssueStage;
use drover_ffi::{
    BoardListener, DroverFfiClient, FfiBoardState, FfiConnectionState, FfiError, FfiServerConfig, FfiStreamEvent,
    SseDecoder, Subscription, ffi_version,
};
use futures_util::{StreamExt as _, stream};
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use tokio::net::TcpListener;
use tokio::sync::{Mutex as AsyncMutex, Notify, mpsc};

/// Mock-server tests holding sockets at once. Each holds up to ~30 file descriptors (its runtime, a listener, SSE and
/// pooled HTTP connections counted on both ends), so 4 stays far below launchd's default 256 soft `RLIMIT_NOFILE`,
/// which `drover serve`'s ratchet measure of `cargo test --workspace` inherits.
static MOCK_SERVER_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

async fn mock_server_slot() -> tokio::sync::SemaphorePermit<'static> {
    MOCK_SERVER_SLOTS.acquire().await.unwrap()
}

fn tiny_drover_status_payload() -> serde_json::Value {
    json!({
        "now": 500,
        "repos": [{
            "name": "demo",
            "paused": false,
            "external_prs": [{
                "number": 91,
                "title": "WIP from codex",
                "head_branch": "codex/wip",
                "base_branch": "staging",
                "draft": true,
                "issue": 7,
                "author": "codex",
                "url": "https://anvil.example/demo/pulls/91",
                "updated_at": 495
            }]
        }]
    })
}

async fn spawn_tiny_drover() -> String {
    let app = Router::new()
        .route("/api/v1/health", get(|| async { Json(json!({ "ok": true, "version": "0.9", "sha": "deadbeef" })) }))
        .route("/api/v1/status", get(|| async { Json(tiny_drover_status_payload()) }))
        .route("/api/v1/stats", get(|| async { Json(json!({ "merged_7d": 4, "queued": 1 })) }))
        .route("/api/v1/queue", get(|| async {
            Json(json!({ "items": [{ "repo": "demo", "issue": 7, "position": 0, "stage": "queued", "pr_number": 91, "pr_draft": true }], "recent_done": [], "done_hours": 24 }))
        }))
        .route("/api/v1/lanes", get(|| async { Json(json!([])) }))
        .route("/api/v1/asks", get(|| async {
            Json(json!([{ "id": "a1", "repo": "demo", "question": "Proceed?", "options": ["Go"], "status": "open" }]))
        }))
        .route("/api/v1/asks/{id}/answer", post(|| async {
            Json(json!({ "id": "a1", "repo": "demo", "question": "Proceed?", "options": ["Go"], "status": "answered", "answer": "Go" }))
        }))
        .route("/api/v1/events", get(|| async { Json(json!([])) }))
        .route("/api/v1/issues", get(|| async { Json(json!([])) }))
        .route("/api/v1/jobs", get(|| async {
            Json(json!({
                "jobs": [{
                    "repo": "demo",
                    "job": "speed-app",
                    "kind": "ratchet",
                    "ratchet": true,
                    "interval_secs": 86400,
                    "last_run_at": 400,
                    "next_run_at": 86800,
                    "status": "ok",
                    "metrics": [{ "name": "status-ms", "value": 14, "prev_value": 22, "unit": "ms", "better": "lower", "slipped": false, "history": [22, 14] }]
                }]
            }))
        }))
        .route("/api/v1/jobs/{repo}/{job}/run", post(|| async { Json(json!({ "ok": true, "started": true })) }))
        .route("/api/v1/queue/{repo}/{issue}", delete(|| async { Json(json!({ "removed": true })) }))
        .route("/api/v1/repos/{repo}/pause", post(|| async { Json(json!({ "name": "demo", "paused": true })) }))
        .route("/api/v1/ops/housekeep", post(|| async { Json(json!({ "ok": true, "pruned": 2 })) }))
        .route("/api/v1/ops/mirror-sync", post(|| async { Json(json!({ "ok": true, "synced": 1 })) }))
        .route("/api/v1/ops/mirror-watch", post(|| async { Json(json!({ "ok": true, "checked": 1 })) }))
        .route("/api/v1/ops/jobs-run", post(|| async { Json(json!({ "ok": true, "ran": 1 })) }))
        .route("/api/v1/stream", get(|| async {
            let items = vec![Ok::<Event, Infallible>(Event::default().id("s1").event("update").data("init"))];
            Sse::new(stream::iter(items).chain(stream::pending()))
        }));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    format!("http://{addr}")
}

enum CallbackMsg {
    Conn(FfiConnectionState),
    Event(FfiStreamEvent),
    State(Box<FfiBoardState>),
    End(Option<FfiError>),
}

struct TestListener(mpsc::UnboundedSender<CallbackMsg>);

impl BoardListener for TestListener {
    fn on_state(&self, state: FfiBoardState) {
        self.0.send(CallbackMsg::State(Box::new(state))).ok();
    }
    fn on_connection(&self, state: FfiConnectionState) {
        self.0.send(CallbackMsg::Conn(state)).ok();
    }
    fn on_event(&self, event: FfiStreamEvent) {
        self.0.send(CallbackMsg::Event(event)).ok();
    }
    fn on_end(&self, error: Option<FfiError>) {
        self.0.send(CallbackMsg::End(error)).ok();
    }
}

fn assert_refreshed_snapshot(refreshed: &FfiBoardState) {
    assert!(!refreshed.stale && refreshed.snapshot.fetched_at == 500 && refreshed.snapshot.asks.len() == 1);
    let status = refreshed.snapshot.status.as_ref().unwrap();
    assert_eq!(status.repos[0].external_prs.len(), 1);
    assert_eq!(status.repos[0].external_prs[0].number, 91);
    assert!(status.repos[0].external_prs[0].draft);
    assert!(refreshed.snapshot.queue[0].pr_draft);
    assert_eq!(refreshed.snapshot.jobs.as_ref().map(Vec::len), Some(1));
}

async fn wait_ffi_end_and_disconnected(
    rx: &mut mpsc::UnboundedReceiver<CallbackMsg>,
    context: &str,
) -> (Option<FfiError>, bool) {
    let mut end_error = None;
    let mut saw_disconnected = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg {
                CallbackMsg::Conn(FfiConnectionState::Disconnected) => saw_disconnected = true,
                CallbackMsg::End(err) => {
                    end_error = err;
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect(context);
    (end_error, saw_disconnected)
}

#[tokio::test]
async fn ffi_client_hydrates_cache_refreshes_and_mutates() {
    let _slot = mock_server_slot().await;
    assert_eq!(ffi_version(), env!("CARGO_PKG_VERSION"));
    let url = spawn_tiny_drover().await;
    let dir = std::env::temp_dir().join(format!("drover-ffi-it-{}", std::process::id()));
    let cache_file = dir.join("cache.json");
    let seed = BoardSnapshot {
        fetched_at: 123,
        ..BoardSnapshot::default()
    };
    SnapshotCache::new(&cache_file)
        .save(&CacheScope::new(&url, None), &seed)
        .unwrap();

    let client = DroverFfiClient::new(FfiServerConfig {
        base_url: url,
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: Some(cache_file.to_string_lossy().into_owned()),
    })
    .unwrap();

    assert!(client.state().stale && client.state().snapshot.fetched_at == 123);
    let health = client.health().await.unwrap();
    assert!(health.ok && health.sha == "deadbeef");

    let refreshed = client.refresh(24, 50).await.unwrap();
    assert_refreshed_snapshot(&refreshed);
    assert_eq!(client.jobs(None).await.unwrap().len(), 1);
    assert!(
        client
            .run_job("demo".into(), "speed-app".into(), true)
            .await
            .unwrap()
            .contains("\"started\":true")
    );

    let answered = client.answer_ask("a1".into(), "Go".into(), None).await.unwrap();
    assert_eq!(answered.status, "answered");
    assert_eq!(client.state().snapshot.asks, Vec::new());

    assert!(client.set_repo_paused("demo".into(), true, None).await.unwrap().paused);
    assert!(client.queue_remove("demo".into(), 7).await.unwrap());
    assert_eq!(client.state().snapshot.queue, Vec::new());

    assert!(client.ops_housekeep().await.unwrap().contains("\"pruned\":2"));
    assert!(
        client
            .ops_mirror_sync(Some("demo".into()), None)
            .await
            .unwrap()
            .contains("\"synced\":1")
    );
    assert!(
        client
            .ops_mirror_watch(None, Some(true))
            .await
            .unwrap()
            .contains("\"checked\":1")
    );
    assert!(client.ops_jobs_run(None, None).await.unwrap().contains("\"ran\":1"));

    client.clear_cache().unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn ffi_client_subscribes_and_cancels_cleanly() {
    let _slot = mock_server_slot().await;
    let url = spawn_tiny_drover().await;
    let client = DroverFfiClient::new(FfiServerConfig {
        base_url: url,
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: None,
    })
    .unwrap();

    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = client.subscribe(24, 50, Arc::new(TestListener(tx))).unwrap();
    let mut saw_live = false;
    let mut saw_update = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg {
                CallbackMsg::Conn(FfiConnectionState::Live) => saw_live = true,
                CallbackMsg::Event(FfiStreamEvent::Update { reason, id }) if reason == "init" && id == "s1" => {
                    saw_update = true;
                }
                CallbackMsg::State(st) if saw_live && saw_update && !st.stale => break,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    sub.cancel();
    assert!(saw_live && saw_update);
}

#[tokio::test]
async fn ffi_client_stops_permanently_on_403_stream_refusal() {
    let _slot = mock_server_slot().await;
    let hits = Arc::new(AtomicUsize::new(0));
    let route_hits = hits.clone();
    let app = Router::new().route(
        "/api/v1/stream",
        get(move || {
            let route_hits = route_hits.clone();
            async move {
                route_hits.fetch_add(1, Ordering::SeqCst);
                (StatusCode::FORBIDDEN, Json(json!({ "error": "forbidden" })))
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });

    let client = DroverFfiClient::new(FfiServerConfig {
        base_url: format!("http://{addr}"),
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: None,
    })
    .unwrap();

    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = client.subscribe(24, 50, Arc::new(TestListener(tx))).unwrap();
    let (end_error, saw_disconnected) =
        wait_ffi_end_and_disconnected(&mut rx, "403 stream error must emit onEnd").await;

    wait_subscription_finished(&sub).await;
    assert!(saw_disconnected);
    assert!(matches!(end_error, Some(FfiError::Http { status: 403, .. })));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(sub.is_finished());
}

#[test]
fn sse_decoder_tracks_cursor_across_chunks() {
    let decoder = SseDecoder::new(String::new());
    let out = decoder.feed(b"id: 9\nevent: update\ndata: tick\n\n".to_vec());
    assert_eq!(
        out,
        vec![FfiStreamEvent::Update {
            reason: "tick".into(),
            id: "9".into(),
        }]
    );
    assert_eq!(decoder.last_id(), "9");
}

#[test]
fn sse_decoder_preserves_split_crlf_across_empty_chunk() {
    let decoder = SseDecoder::new(String::new());
    assert_eq!(decoder.feed(b"id: 11\r\nevent: update\r\ndata: a\r".to_vec()), vec![]);
    assert_eq!(decoder.feed(Vec::new()), vec![]);
    let out = decoder.feed(b"\ndata: b\r\n\r\n".to_vec());
    assert_eq!(
        out,
        vec![FfiStreamEvent::Update {
            reason: "a\nb".into(),
            id: "11".into(),
        }]
    );
    assert_eq!(decoder.last_id(), "11");
}

#[tokio::test]
async fn ffi_client_scopes_cache_by_credentials_and_clears_on_token_change() {
    let _slot = mock_server_slot().await;
    let url = spawn_tiny_drover().await;
    let dir = std::env::temp_dir().join(format!("drover-ffi-auth-cache-{}", std::process::id()));
    let cache_file = dir.join("cache.json");
    let cache_path = cache_file.to_string_lossy().into_owned();

    let account_a = DroverFfiClient::new(FfiServerConfig {
        base_url: url.clone(),
        bearer_token: Some("account-a-secret".into()),
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: Some(cache_path.clone()),
    })
    .unwrap();
    let refreshed = account_a.refresh(24, 50).await.unwrap();
    assert_eq!(refreshed.snapshot.fetched_at, 500);
    assert_eq!(refreshed.snapshot.asks.len(), 1);

    // Same URL with a different bearer token must NOT hydrate Account A's cached board.
    let account_b = DroverFfiClient::new(FfiServerConfig {
        base_url: url.clone(),
        bearer_token: Some("account-b-secret".into()),
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: Some(cache_path.clone()),
    })
    .unwrap();
    assert_eq!(account_b.state().snapshot.fetched_at, 0);
    assert_eq!(account_b.state().snapshot.asks, Vec::new());

    // Same URL with no bearer token must NOT hydrate Account A's cached board.
    let unauthenticated = DroverFfiClient::new(FfiServerConfig {
        base_url: url.clone(),
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: Some(cache_path.clone()),
    })
    .unwrap();
    assert_eq!(unauthenticated.state().snapshot.fetched_at, 0);
    assert_eq!(unauthenticated.state().snapshot.asks, Vec::new());

    // Same URL with Account A's matching token DOES hydrate cleanly.
    let account_a_relaunch = DroverFfiClient::new(FfiServerConfig {
        base_url: url.clone(),
        bearer_token: Some("account-a-secret".into()),
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: Some(cache_path.clone()),
    })
    .unwrap();
    assert!(account_a_relaunch.state().stale);
    assert_eq!(account_a_relaunch.state().snapshot.fetched_at, 500);
    assert_eq!(account_a_relaunch.state().snapshot.asks.len(), 1);

    // Changing the bearer token on an existing client resets in-memory state and clears the cache file.
    account_a_relaunch.set_bearer_token(Some("account-b-secret".into()));
    assert_eq!(account_a_relaunch.state().snapshot.fetched_at, 0);
    assert_eq!(account_a_relaunch.state().snapshot.asks, Vec::new());
    assert!(!cache_file.exists());

    std::fs::remove_dir_all(&dir).ok();
}

type SseEventTx = mpsc::UnboundedSender<Result<Event, Infallible>>;

struct GatedDrover {
    url: String,
    gate_armed: Arc<AtomicBool>,
    entered: Arc<Notify>,
    release: Arc<Notify>,
    sse_senders: Arc<AsyncMutex<Vec<SseEventTx>>>,
}

async fn serve_router(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    format!("http://{addr}")
}

fn empty_list_routes() -> Router {
    Router::new()
        .route("/api/v1/lanes", get(|| async { Json(json!([])) }))
        .route("/api/v1/asks", get(|| async { Json(json!([])) }))
        .route("/api/v1/issues", get(|| async { Json(json!([])) }))
}

fn default_board_router(include_events: bool) -> Router {
    let router = empty_list_routes()
        .route(
            "/api/v1/status",
            get(|| async { Json(json!({ "now": 500, "repos": [{ "name": "demo", "paused": false }] })) }),
        )
        .route(
            "/api/v1/stats",
            get(|| async { Json(json!({ "merged_7d": 1, "queued": 0 })) }),
        )
        .route(
            "/api/v1/queue",
            get(|| async { Json(json!({ "items": [], "recent_done": [], "done_hours": 24 })) }),
        );
    if include_events {
        router.route("/api/v1/events", get(|| async { Json(json!([])) }))
    } else {
        router
    }
}

fn cached_client(url: &str, cache_path: &str) -> Arc<DroverFfiClient> {
    DroverFfiClient::new(FfiServerConfig {
        base_url: url.to_owned(),
        bearer_token: Some("tok".into()),
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: Some(cache_path.to_owned()),
    })
    .unwrap()
}

fn temp_cached_client(url: &str, prefix: &str) -> (std::path::PathBuf, String, Arc<DroverFfiClient>) {
    let dir = std::env::temp_dir().join(format!("{prefix}-{}", std::process::id()));
    let cache_path = dir.join("cache.json").to_string_lossy().into_owned();
    let client = cached_client(url, &cache_path);
    (dir, cache_path, client)
}

async fn spawn_gated_drover(hold_hours: u64, armed: bool) -> GatedDrover {
    let gate_armed = Arc::new(AtomicBool::new(armed));
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let sse_senders: Arc<AsyncMutex<Vec<SseEventTx>>> = Arc::new(AsyncMutex::new(Vec::new()));

    let (status_armed, status_entered, status_release) = (gate_armed.clone(), entered.clone(), release.clone());
    let stream_senders = sse_senders.clone();
    let app = empty_list_routes()
        .route(
            "/api/v1/status",
            get(move |Query(params): Query<HashMap<String, String>>| {
                let (armed, entered, release) = (status_armed.clone(), status_entered.clone(), status_release.clone());
                async move {
                    let hours: u64 = params.get("done_hours").and_then(|s| s.parse().ok()).unwrap_or(24);
                    if hours == hold_hours && armed.load(Ordering::SeqCst) {
                        entered.notify_one();
                        release.notified().await;
                    }
                    let now = if hours == 168 { 900 } else { 400 };
                    Json(json!({ "now": now, "repos": [{ "name": "demo", "paused": false }] }))
                }
            }),
        )
        .route(
            "/api/v1/stats",
            get(|| async { Json(json!({ "merged_7d": 1, "queued": 0 })) }),
        )
        .route(
            "/api/v1/queue",
            get(|Query(params): Query<HashMap<String, String>>| async move {
                let hours: u64 = params.get("done_hours").and_then(|s| s.parse().ok()).unwrap_or(24);
                Json(json!({ "items": [], "recent_done": [], "done_hours": hours }))
            }),
        )
        .route("/api/v1/events", get(|| async { Json(json!([])) }))
        .route(
            "/api/v1/stream",
            get(move || {
                let senders = stream_senders.clone();
                async move {
                    let (tx, rx) = mpsc::unbounded_channel::<Result<Event, Infallible>>();
                    senders.lock().await.push(tx);
                    Sse::new(stream::unfold(rx, |mut rx| async move {
                        rx.recv().await.map(|item| (item, rx))
                    }))
                }
            }),
        );

    GatedDrover {
        url: serve_router(app).await,
        gate_armed,
        entered,
        release,
        sse_senders,
    }
}

#[tokio::test]
async fn ffi_client_overlapping_refreshes_and_clear_cache_never_persist_stale_snapshot() {
    let _slot = mock_server_slot().await;
    let gated = spawn_gated_drover(48, true).await;
    let (dir, cache_path, client) = temp_cached_client(&gated.url, "drover-ffi-overlap");
    let cache_file = dir.join("cache.json");

    // 1. Start slow 48h refresh first, then run fast 168h refresh second; releasing 48h last must NOT overwrite cache.
    let slow_client = client.clone();
    let slow_task = tokio::spawn(async move { slow_client.refresh(48, 50).await.unwrap() });
    tokio::time::timeout(Duration::from_secs(15), gated.entered.notified())
        .await
        .unwrap();

    let newer = client.refresh(168, 50).await.unwrap();
    assert_eq!((newer.snapshot.fetched_at, newer.snapshot.done_hours), (900, 168));

    gated.release.notify_one();
    let _ = slow_task.await.unwrap();

    // Relaunching a new client from the same cache file must hydrate the newer 168h snapshot, never stale 48h.
    let relaunched = cached_client(&gated.url, &cache_path);
    assert_eq!(
        (
            relaunched.state().snapshot.fetched_at,
            relaunched.state().snapshot.done_hours
        ),
        (900, 168)
    );

    // 2. Clearing the cache while a refresh is in flight must prevent that refresh from repopulating the cache file.
    let inflight_client = client.clone();
    let inflight_task = tokio::spawn(async move { inflight_client.refresh(48, 50).await.unwrap() });
    tokio::time::timeout(Duration::from_secs(15), gated.entered.notified())
        .await
        .unwrap();

    client.clear_cache().unwrap();
    assert!(!cache_file.exists());

    gated.release.notify_one();
    let _ = inflight_task.await.unwrap();
    assert!(!cache_file.exists());

    std::fs::remove_dir_all(&dir).ok();
}

type SseSlot = (Option<String>, SseEventTx, tokio::sync::oneshot::Receiver<()>);

struct StreamCloseSignal(Option<tokio::sync::oneshot::Sender<()>>);

impl Drop for StreamCloseSignal {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            tx.send(()).ok();
        }
    }
}

async fn wait_live(rx: &mut mpsc::UnboundedReceiver<CallbackMsg>) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if matches!(msg, CallbackMsg::Conn(FfiConnectionState::Live)) {
                break;
            }
        }
    })
    .await
    .unwrap();
}

async fn wait_live_and_synced(rx: &mut mpsc::UnboundedReceiver<CallbackMsg>) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let CallbackMsg::State(st) = msg
                && st.connection == FfiConnectionState::Live
                && !st.stale
                && !st.refresh_needed
            {
                break;
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn ffi_client_stale_sse_refresh_never_overwrites_newer_manual_refresh_or_cache() {
    let _slot = mock_server_slot().await;
    let gated = spawn_gated_drover(48, false).await;
    let (dir, cache_path, client) = temp_cached_client(&gated.url, "drover-ffi-sse-race");
    let _ = client.refresh(48, 50).await.unwrap();

    // Slow SSE refresh (48h) starts first; newer manual refresh (168h) finishes before it.
    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = client.subscribe(48, 50, Arc::new(TestListener(tx))).unwrap();
    wait_live_and_synced(&mut rx).await;

    gated.gate_armed.store(true, Ordering::SeqCst);
    gated.sse_senders.lock().await[0]
        .send(Ok(Event::default().id("u1").event("update").data("slow-sse")))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(15), gated.entered.notified())
        .await
        .unwrap();

    let newer = client.refresh(168, 50).await.unwrap();
    assert_eq!((newer.snapshot.fetched_at, newer.snapshot.done_hours), (900, 168));

    // Drain callbacks emitted before `newer` committed (e.g., the `u1` StreamEvent state from the
    // primed 48h snapshot) so we specifically assert the released stale SSE refresh emits nothing.
    while rx.try_recv().is_ok() {}
    gated.release.notify_one();
    gated.sse_senders.lock().await[0]
        .send(Ok(Event::default().id("done-1").event("ping").data("after")))
        .unwrap();
    let mut saw_stale_state = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg {
                CallbackMsg::State(st) if st.snapshot.fetched_at == 400 => saw_stale_state = true,
                CallbackMsg::Event(FfiStreamEvent::Other { id, .. }) if id == "done-1" => break,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    sub.cancel();

    assert!(!saw_stale_state, "stale SSE refresh must not emit older snapshot state");
    assert_eq!(
        (client.state().snapshot.fetched_at, client.state().snapshot.done_hours),
        (900, 168)
    );
    let relaunched = cached_client(&gated.url, &cache_path);
    assert_eq!(
        (
            relaunched.state().snapshot.fetched_at,
            relaunched.state().snapshot.done_hours
        ),
        (900, 168)
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn ffi_client_stale_manual_refresh_never_overwrites_newer_sse_refresh_or_cache() {
    let _slot = mock_server_slot().await;
    let gated = spawn_gated_drover(48, true).await;
    let (dir, cache_path, client) = temp_cached_client(&gated.url, "drover-ffi-manual-sse-race");
    let _ = client.refresh(168, 50).await.unwrap();

    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = client.subscribe(168, 50, Arc::new(TestListener(tx))).unwrap();
    wait_live_and_synced(&mut rx).await;

    let slow_manual_client = client.clone();
    let slow_manual = tokio::spawn(async move { slow_manual_client.refresh(48, 50).await.unwrap() });
    tokio::time::timeout(Duration::from_secs(15), gated.entered.notified())
        .await
        .unwrap();

    gated.sse_senders.lock().await[0]
        .send(Ok(Event::default().id("u2").event("update").data("fast-sse")))
        .unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let CallbackMsg::State(st) = msg
                && st.last_event_id.as_deref() == Some("u2")
                && st.snapshot.fetched_at == 900
                && st.snapshot.done_hours == 168
                && !st.refresh_needed
            {
                break;
            }
        }
    })
    .await
    .unwrap();

    gated.release.notify_one();
    let manual_result = slow_manual.await.unwrap();
    sub.cancel();
    assert_eq!(
        (manual_result.snapshot.fetched_at, manual_result.snapshot.done_hours),
        (900, 168)
    );
    let relaunched = cached_client(&gated.url, &cache_path);
    assert_eq!(
        (
            relaunched.state().snapshot.fetched_at,
            relaunched.state().snapshot.done_hours
        ),
        (900, 168)
    );
    std::fs::remove_dir_all(&dir).ok();
}

async fn spawn_auth_sse_drover() -> (String, Arc<AsyncMutex<Vec<SseSlot>>>) {
    let slots: Arc<AsyncMutex<Vec<SseSlot>>> = Arc::new(AsyncMutex::new(Vec::new()));
    let stream_slots = slots.clone();
    let app = default_board_router(true).route(
        "/api/v1/stream",
        get(move |headers: axum::http::HeaderMap| {
            let slots = stream_slots.clone();
            async move {
                let auth = headers
                    .get(axum::http::header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                let (tx, rx) = mpsc::unbounded_channel::<Result<Event, Infallible>>();
                let (closed_tx, closed_rx) = tokio::sync::oneshot::channel();
                slots.lock().await.push((auth, tx, closed_rx));
                let guard = StreamCloseSignal(Some(closed_tx));
                let body = stream::unfold((rx, guard), |(mut rx, guard)| async move {
                    rx.recv().await.map(|item| (item, (rx, guard)))
                });
                Sse::new(body)
            }
        }),
    );
    (serve_router(app).await, slots)
}

struct AuthStreamSession {
    sub: Arc<Subscription>,
    rx: mpsc::UnboundedReceiver<CallbackMsg>,
    sse: SseEventTx,
    closed: tokio::sync::oneshot::Receiver<()>,
}

async fn wait_subscription_finished(sub: &Subscription) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while !sub.is_finished() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

async fn wait_event_and_state_id(rx: &mut mpsc::UnboundedReceiver<CallbackMsg>, wanted: &str) {
    let mut saw_event = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg {
                CallbackMsg::Event(FfiStreamEvent::Other { ref id, .. }) if id == wanted => {
                    saw_event = true;
                }
                CallbackMsg::State(ref st) if st.last_event_id.as_deref() == Some(wanted) => {
                    assert!(saw_event, "expected event callback before state callback for {wanted}");
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
}

async fn connect_auth_stream_and_verify_event(
    client: &DroverFfiClient,
    slots: &Arc<AsyncMutex<Vec<SseSlot>>>,
    expected_auth: &str,
    event_id: &str,
    payload: &str,
) -> AuthStreamSession {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = client.subscribe(24, 50, Arc::new(TestListener(tx))).unwrap();
    wait_live(&mut rx).await;

    let (auth, sse, closed) = slots.lock().await.remove(0);
    assert_eq!(auth.as_deref(), Some(expected_auth));
    sse.send(Ok(Event::default().id(event_id).event("ping").data(payload)))
        .unwrap();
    wait_event_and_state_id(&mut rx, event_id).await;
    AuthStreamSession { sub, rx, sse, closed }
}

#[tokio::test]
async fn ffi_client_set_bearer_token_cancels_active_subscriptions_and_stops_stale_events() {
    let _slot = mock_server_slot().await;
    let (url, slots) = spawn_auth_sse_drover().await;
    let client = DroverFfiClient::new(FfiServerConfig {
        base_url: url,
        bearer_token: Some("account-a".into()),
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: None,
    })
    .unwrap();

    let mut session_a = connect_auth_stream_and_verify_event(&client, &slots, "Bearer account-a", "a1", "from-a").await;

    client.set_bearer_token(Some("account-b".into()));
    wait_subscription_finished(&session_a.sub).await;

    session_a
        .sse
        .send(Ok(Event::default().id("a2").event("ping").data("stale-a")))
        .ok();
    tokio::time::timeout(Duration::from_secs(15), session_a.closed)
        .await
        .expect("old authenticated SSE stream must close after token rotation")
        .ok();
    assert!(
        tokio::time::timeout(Duration::from_millis(15), session_a.rx.recv())
            .await
            .is_err(),
        "old listener must receive no callbacks after token rotation"
    );
    assert_eq!(client.state().connection, FfiConnectionState::Disconnected);
    assert_eq!(client.state().last_event_id, None);

    let session_b = connect_auth_stream_and_verify_event(&client, &slots, "Bearer account-b", "b1", "from-b").await;
    session_b.sub.cancel();
}

#[tokio::test]
async fn ffi_client_set_bearer_token_before_subscribe_allows_future_streams() {
    let _slot = mock_server_slot().await;
    let (url, slots) = spawn_auth_sse_drover().await;
    let client = DroverFfiClient::new(FfiServerConfig {
        base_url: url,
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: None,
    })
    .unwrap();

    // Rotate credentials before the first subscription (no watch receivers yet).
    client.set_bearer_token(Some("account-b".into()));
    let session_b = connect_auth_stream_and_verify_event(&client, &slots, "Bearer account-b", "b1", "from-b").await;
    session_b.sub.cancel();
    wait_subscription_finished(&session_b.sub).await;

    // Rotate again while no subscription is active; the subsequent subscription must also connect.
    client.set_bearer_token(Some("account-c".into()));
    let session_c = connect_auth_stream_and_verify_event(&client, &slots, "Bearer account-c", "c1", "from-c").await;
    session_c.sub.cancel();
}

async fn spawn_sliding_events_drover() -> String {
    let step = Arc::new(AtomicUsize::new(0));
    let events_step = step.clone();
    let app = default_board_router(false).route(
        "/api/v1/events",
        get(move || {
            let step = events_step.clone();
            async move {
                let idx = i64::try_from(step.fetch_add(1, Ordering::SeqCst)).unwrap_or(0);
                let start = idx * 40 + 1;
                let end = start + 79;
                let items: Vec<serde_json::Value> = (start..=end)
                    .rev()
                    .map(|seq| {
                        json!({
                            "seq": seq,
                            "ts": seq * 10,
                            "repo": "demo",
                            "issue": 51,
                            "kind": "checks",
                            "actor": "drover",
                            "data": {}
                        })
                    })
                    .collect();
                Json(json!(items))
            }
        }),
    );
    serve_router(app).await
}

#[tokio::test]
async fn ffi_client_enforces_bounded_event_retention_across_sliding_windows() {
    let _slot = mock_server_slot().await;
    let url = spawn_sliding_events_drover().await;
    let client = DroverFfiClient::new(FfiServerConfig {
        base_url: url,
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: None,
    })
    .unwrap();
    client.set_max_retained_events(100);

    for _ in 0..4 {
        let state = client.refresh(24, 80).await.unwrap();
        assert!(state.snapshot.events.len() <= 100);
    }

    let seqs: Vec<i64> = client.state().snapshot.events.iter().map(|e| e.seq).collect();
    let expected: Vec<i64> = (101..=200).rev().collect();
    assert_eq!(seqs, expected);
}

async fn wait_mutation_gate(
    entered: &mpsc::UnboundedSender<&'static str>,
    label: &'static str,
    release: &mut tokio::sync::watch::Receiver<bool>,
) {
    entered.send(label).ok();
    while !*release.borrow_and_update() {
        if release.changed().await.is_err() {
            break;
        }
    }
}

fn gated_json_route(
    entered: &mpsc::UnboundedSender<&'static str>,
    release: &tokio::sync::watch::Receiver<bool>,
    label: &'static str,
    body: serde_json::Value,
) -> impl Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = Json<serde_json::Value>> + Send>> + Clone + Send + 'static
{
    let tx = entered.clone();
    let rx = release.clone();
    move || {
        let tx = tx.clone();
        let mut rx = rx.clone();
        let body = body.clone();
        Box::pin(async move {
            wait_mutation_gate(&tx, label, &mut rx).await;
            Json(body)
        })
    }
}

fn gated_snapshot_routes() -> Router {
    let open_ask = json!({
        "id": "ask-1", "repo": "drover-ui", "issue": 10,
        "question": "Proceed?", "options": ["Yes"], "status": "open"
    });
    let status_ask = open_ask.clone();
    Router::new()
        .route(
            "/api/v1/status",
            get(move || {
                let ask = status_ask.clone();
                async move {
                    Json(json!({
                        "now": 700,
                        "repos": [{ "name": "drover-ui", "paused": false }],
                        "open_asks": [ask]
                    }))
                }
            }),
        )
        .route(
            "/api/v1/stats",
            get(|| async { Json(json!({ "merged_7d": 1, "queued": 2 })) }),
        )
        .route(
            "/api/v1/queue",
            get(|| async {
                Json(json!({
                    "items": [
                        { "repo": "drover-ui", "issue": 10, "position": 0, "stage": "queued" },
                        { "repo": "drover-ui", "issue": 20, "position": 1, "stage": "queued" }
                    ],
                    "recent_done": [],
                    "done_hours": 24
                }))
            }),
        )
        .route("/api/v1/lanes", get(|| async { Json(json!([])) }))
        .route("/api/v1/asks", get(move || async move { Json(json!([open_ask])) }))
        .route("/api/v1/events", get(|| async { Json(json!([])) }))
        .route("/api/v1/issues", get(|| async { Json(json!([])) }))
}

async fn spawn_gated_mutations_drover() -> (
    String,
    mpsc::UnboundedReceiver<&'static str>,
    tokio::sync::watch::Sender<bool>,
) {
    let (entered_tx, entered_rx) = mpsc::unbounded_channel();
    let (release_tx, release_rx) = tokio::sync::watch::channel(false);

    let app = gated_snapshot_routes()
        .route(
            "/api/v1/repos/{repo}/pause",
            post(gated_json_route(
                &entered_tx,
                &release_rx,
                "pause",
                json!({ "name": "drover-ui", "paused": true }),
            )),
        )
        .route(
            "/api/v1/asks/{id}/answer",
            post(gated_json_route(
                &entered_tx,
                &release_rx,
                "answer",
                json!({
                    "id": "ask-1", "repo": "drover-ui", "issue": 10,
                    "question": "Proceed?", "options": ["Yes"], "status": "answered", "answer": "Yes"
                }),
            )),
        )
        .route(
            "/api/v1/queue/{repo}/{issue}",
            delete(gated_json_route(
                &entered_tx,
                &release_rx,
                "remove",
                json!({ "removed": true }),
            )),
        )
        .route(
            "/api/v1/queue/{repo}/reorder",
            post(gated_json_route(
                &entered_tx,
                &release_rx,
                "reorder",
                json!({ "ok": true }),
            )),
        )
        .route(
            "/api/v1/queue/{repo}/{issue}/park",
            post(gated_json_route(
                &entered_tx,
                &release_rx,
                "park",
                json!({ "ok": true, "parked": true, "changed": true }),
            )),
        );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    (format!("http://{addr}"), entered_rx, release_tx)
}

fn spawn_all_optimistic_mutations(
    client: &Arc<DroverFfiClient>,
    actor: &'static str,
) -> Vec<tokio::task::JoinHandle<()>> {
    let (c1, c2, c3, c4, c5) = (
        client.clone(),
        client.clone(),
        client.clone(),
        client.clone(),
        client.clone(),
    );
    vec![
        tokio::spawn(async move {
            c1.set_repo_paused("drover-ui".into(), true, Some(actor.into()))
                .await
                .unwrap();
        }),
        tokio::spawn(async move {
            c2.answer_ask("ask-1".into(), "Yes".into(), Some(actor.into()))
                .await
                .unwrap();
        }),
        tokio::spawn(async move {
            assert!(c3.queue_remove("drover-ui".into(), 10).await.unwrap());
        }),
        tokio::spawn(async move {
            assert!(
                c4.queue_reorder("drover-ui".into(), vec![20, 10], Some(actor.into()))
                    .await
                    .unwrap()
            );
        }),
        tokio::spawn(async move {
            assert!(
                c5.queue_set_parked("drover-ui".into(), 20, true, Some(actor.into()))
                    .await
                    .unwrap()
                    .ok
            );
        }),
    ]
}

#[tokio::test]
async fn ffi_client_stale_mutations_never_overwrite_state_after_token_rotation() {
    let _slot = mock_server_slot().await;
    let (url, mut entered_rx, release_tx) = spawn_gated_mutations_drover().await;
    let client = DroverFfiClient::new(FfiServerConfig {
        base_url: url,
        bearer_token: Some("account-a".into()),
        retry_ms: 100,
        timeout_secs: 15,
        cache_path: None,
    })
    .unwrap();

    // Launch all five optimistic mutations under account-a and pause them mid-flight on the server.
    let stale_tasks = spawn_all_optimistic_mutations(&client, "a");
    tokio::time::timeout(Duration::from_secs(15), async {
        for _ in 0..5 {
            entered_rx.recv().await.unwrap();
        }
    })
    .await
    .expect("all five mutations must reach the server before rotation");

    // Rotate credentials and hydrate the new session's state.
    client.set_bearer_token(Some("account-b".into()));
    let refreshed = client.refresh(24, 50).await.unwrap();
    assert!(!refreshed.snapshot.status.as_ref().unwrap().repos[0].paused);

    // Release delayed responses from account-a; none may overwrite account-b's state.
    release_tx.send(true).unwrap();
    for task in stale_tasks {
        task.await.unwrap();
    }

    let after = client.state();
    let status = after.snapshot.status.as_ref().unwrap();
    assert!(
        !status.repos[0].paused,
        "stale pause must not overwrite rotated session"
    );
    assert_eq!(after.snapshot.asks.len(), 1, "stale answer must not clear rotated ask");
    assert_eq!(status.open_asks.len(), 1, "stale answer must not clear open_asks");
    let queue_issues: Vec<u64> = after.snapshot.queue.iter().map(|item| item.issue).collect();
    assert_eq!(queue_issues, vec![10, 20], "stale remove/reorder must not alter queue");
    assert_eq!(after.snapshot.queue[1].stage, FfiIssueStage::Queued);

    // Same-epoch mutations under account-b must still apply optimistically.
    client
        .set_repo_paused("drover-ui".into(), true, Some("b".into()))
        .await
        .unwrap();
    client
        .answer_ask("ask-1".into(), "Yes".into(), Some("b".into()))
        .await
        .unwrap();
    client
        .queue_set_parked("drover-ui".into(), 20, true, Some("b".into()))
        .await
        .unwrap();
    client
        .queue_reorder("drover-ui".into(), vec![20, 10], Some("b".into()))
        .await
        .unwrap();
    assert!(client.queue_remove("drover-ui".into(), 10).await.unwrap());

    let updated = client.state();
    assert!(updated.snapshot.status.as_ref().unwrap().repos[0].paused);
    assert_eq!(updated.snapshot.asks.len(), 0);
    assert_eq!(updated.snapshot.queue.len(), 1);
    assert_eq!(updated.snapshot.queue[0].issue, 20);
    assert_eq!(updated.snapshot.queue[0].stage, FfiIssueStage::Parked);
}

struct ControllableDrover {
    url: String,
    now_ts: Arc<AtomicUsize>,
    status_failures: Arc<AtomicUsize>,
    status_override: Arc<AsyncMutex<Option<StatusCode>>>,
    sse_senders: Arc<AsyncMutex<Vec<SseEventTx>>>,
    stream_hits: Arc<AtomicUsize>,
}

async fn controllable_status_response(
    now_ts: &AtomicUsize,
    failures: &AtomicUsize,
    override_code: &AsyncMutex<Option<StatusCode>>,
) -> axum::response::Response {
    if let Some(code) = *override_code.lock().await {
        return (code, Json(json!({ "error": "refused" }))).into_response();
    }
    let mut rem = failures.load(Ordering::SeqCst);
    while rem > 0 {
        match failures.compare_exchange(rem, rem - 1, Ordering::SeqCst, Ordering::SeqCst) {
            Ok(_) => {
                return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": "booting" }))).into_response();
            }
            Err(actual) => rem = actual,
        }
    }
    let now = now_ts.load(Ordering::SeqCst);
    Json(json!({ "now": now, "repos": [{ "name": "drover-ui", "paused": false }] })).into_response()
}

async fn spawn_controllable_drover(initial_now: usize, initial_failures: usize) -> ControllableDrover {
    let now_ts = Arc::new(AtomicUsize::new(initial_now));
    let status_failures = Arc::new(AtomicUsize::new(initial_failures));
    let status_override: Arc<AsyncMutex<Option<StatusCode>>> = Arc::new(AsyncMutex::new(None));
    let sse_senders: Arc<AsyncMutex<Vec<SseEventTx>>> = Arc::new(AsyncMutex::new(Vec::new()));
    let stream_hits = Arc::new(AtomicUsize::new(0));

    let (st_now, st_fail, st_override) = (now_ts.clone(), status_failures.clone(), status_override.clone());
    let (stream_txs, hits) = (sse_senders.clone(), stream_hits.clone());
    let app = empty_list_routes()
        .route(
            "/api/v1/status",
            get(move || {
                let (now_ts, failures, status_override) = (st_now.clone(), st_fail.clone(), st_override.clone());
                async move { controllable_status_response(&now_ts, &failures, &status_override).await }
            }),
        )
        .route(
            "/api/v1/stats",
            get(|| async { Json(json!({ "merged_7d": 2, "queued": 1 })) }),
        )
        .route(
            "/api/v1/queue",
            get(|| async {
                Json(json!({
                    "items": [{ "repo": "drover-ui", "issue": 51, "position": 0, "stage": "impl" }],
                    "recent_done": [],
                    "done_hours": 24
                }))
            }),
        )
        .route("/api/v1/events", get(|| async { Json(json!([])) }))
        .route(
            "/api/v1/stream",
            get(move || {
                let (senders, hits) = (stream_txs.clone(), hits.clone());
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    let (tx, rx) = mpsc::unbounded_channel::<Result<Event, Infallible>>();
                    tx.send(Ok(Event::default().comment("keep-alive"))).ok();
                    senders.lock().await.push(tx);
                    Sse::new(stream::unfold(rx, |mut rx| async move {
                        rx.recv().await.map(|item| (item, rx))
                    }))
                }
            }),
        );
    ControllableDrover {
        url: serve_router(app).await,
        now_ts,
        status_failures,
        status_override,
        sse_senders,
        stream_hits,
    }
}

fn plain_ffi_client(url: String) -> Arc<DroverFfiClient> {
    DroverFfiClient::new(FfiServerConfig {
        base_url: url,
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 10,
        cache_path: None,
    })
    .unwrap()
}

async fn wait_ffi_live_fetched_at(rx: &mut mpsc::UnboundedReceiver<CallbackMsg>, expected_now: i64) -> usize {
    let mut update_events = 0_usize;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg {
                CallbackMsg::Event(FfiStreamEvent::Update { .. }) => update_events += 1,
                CallbackMsg::State(st)
                    if st.connection == FfiConnectionState::Live
                        && !st.stale
                        && !st.refresh_needed
                        && st.last_error.is_none()
                        && st.snapshot.fetched_at == expected_now =>
                {
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    update_events
}

#[tokio::test]
async fn ffi_client_failed_initial_refresh_recovers_on_silent_keepalive_sse() {
    let _slot = mock_server_slot().await;
    let server = spawn_controllable_drover(777, 1).await;
    let client = plain_ffi_client(server.url);

    // Simulate failed startup refresh (503).
    assert!(client.refresh(24, 50).await.is_err());
    assert!(client.state().last_error.is_some());

    // Subsequent silent keepalive-only SSE connection must still refresh and populate the board.
    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = client.subscribe(24, 50, Arc::new(TestListener(tx))).unwrap();
    let update_events = wait_ffi_live_fetched_at(&mut rx, 777).await;
    sub.cancel();

    assert_eq!(update_events, 0);
    assert_eq!(client.state().snapshot.queue[0].issue, 51);
    assert!(client.state().last_error.is_none());
}

#[tokio::test]
async fn ffi_client_warm_startup_refreshes_missed_changes_on_silent_keepalive_sse() {
    let _slot = mock_server_slot().await;
    let server = spawn_controllable_drover(700, 0).await;
    let client = plain_ffi_client(server.url);

    // 1. Successful initial HTTP refresh leaves board warm and non-stale.
    let initial = client.refresh(24, 50).await.unwrap();
    assert_eq!(initial.snapshot.fetched_at, 700);
    assert!(!initial.stale && initial.last_error.is_none());

    // 2. Server mutates before SSE connects; SSE then sends only keepalives.
    server.now_ts.store(850, Ordering::SeqCst);

    // 3. Subscribing must still refresh after connecting so the 700 -> 850 change is not lost.
    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = client.subscribe(24, 50, Arc::new(TestListener(tx))).unwrap();
    let update_events = wait_ffi_live_fetched_at(&mut rx, 850).await;
    sub.cancel();

    assert_eq!(update_events, 0);
    assert_eq!(client.state().snapshot.fetched_at, 850);
}

#[tokio::test]
async fn ffi_client_reconnects_on_transient_update_refresh_error() {
    let _slot = mock_server_slot().await;
    let server = spawn_controllable_drover(700, 0).await;
    let client = plain_ffi_client(server.url);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let sub = client.subscribe(24, 50, Arc::new(TestListener(tx))).unwrap();
    let _ = wait_ffi_live_fetched_at(&mut rx, 700).await;

    server.status_failures.store(1, Ordering::SeqCst);
    server.now_ts.store(900, Ordering::SeqCst);
    server.sse_senders.lock().await[0]
        .send(Ok(Event::default().id("u-503").event("update").data("changed")))
        .unwrap();

    let mut saw_reconnecting = false;
    let mut saw_live_again = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg {
                CallbackMsg::Conn(FfiConnectionState::Reconnecting) => saw_reconnecting = true,
                CallbackMsg::Conn(FfiConnectionState::Live) if saw_reconnecting => saw_live_again = true,
                CallbackMsg::State(st)
                    if saw_live_again && !st.stale && !st.refresh_needed && st.snapshot.fetched_at == 900 =>
                {
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("transient update-triggered refresh error must reconnect and recover via FFI");
    sub.cancel();
    assert!(saw_reconnecting && saw_live_again);
}

#[tokio::test]
async fn ffi_client_stops_on_terminal_401_and_403_update_refresh_errors() {
    let _slot = mock_server_slot().await;
    for (status, expected_code) in [(StatusCode::UNAUTHORIZED, 401), (StatusCode::FORBIDDEN, 403)] {
        let server = spawn_controllable_drover(700, 0).await;
        let client = plain_ffi_client(server.url);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let sub = client.subscribe(24, 50, Arc::new(TestListener(tx))).unwrap();
        let _ = wait_ffi_live_fetched_at(&mut rx, 700).await;

        *server.status_override.lock().await = Some(status);
        server.sse_senders.lock().await[0]
            .send(Ok(Event::default().id("u-auth").event("update").data("revoked")))
            .unwrap();

        let (end_error, saw_disconnected) =
            wait_ffi_end_and_disconnected(&mut rx, "401/403 during update-triggered refresh must emit onEnd").await;
        wait_subscription_finished(&sub).await;
        assert!(saw_disconnected);
        assert!(matches!(
            end_error,
            Some(FfiError::Http { status: code, .. }) if code == expected_code
        ));
        assert_eq!(server.stream_hits.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn ffi_board_state_revision_increases_monotonically_across_transitions() {
    let _slot = mock_server_slot().await;
    let url = spawn_tiny_drover().await;
    let client = DroverFfiClient::new(FfiServerConfig {
        base_url: url,
        bearer_token: Some("tok-1".into()),
        retry_ms: 100,
        timeout_secs: 10,
        cache_path: None,
    })
    .unwrap();

    let rev0 = client.state().revision;
    assert_eq!(rev0, 0);

    let after_refresh = client.refresh(24, 50).await.unwrap();
    assert!(after_refresh.revision > rev0);

    let _ = client
        .set_repo_paused("demo".into(), true, Some("test".into()))
        .await
        .unwrap();
    let after_pause = client.state();
    assert!(after_pause.revision > after_refresh.revision);

    client.set_bearer_token(Some("tok-2".into()));
    let after_rotate = client.state();
    assert!(after_rotate.revision > after_pause.revision);

    let after_second_refresh = client.refresh(24, 50).await.unwrap();
    assert!(after_second_refresh.revision > after_rotate.revision);
}

struct ReenteringListener {
    client: Arc<DroverFfiClient>,
    tx: mpsc::UnboundedSender<(Option<FfiConnectionState>, bool, i64)>,
}

impl BoardListener for ReenteringListener {
    fn on_state(&self, state: FfiBoardState) {
        // Direct re-entrant read on the callback thread.
        let direct = self.client.state();
        // Synchronous cross-thread read simulating a Swift main-thread hop from inside on_state.
        let client_ref = Arc::clone(&self.client);
        let hopped = std::thread::spawn(move || client_ref.state()).join().unwrap();
        assert_eq!(direct.snapshot.fetched_at, hopped.snapshot.fetched_at);
        self.tx.send((None, state.stale, direct.snapshot.fetched_at)).ok();
    }

    fn on_connection(&self, conn: FfiConnectionState) {
        let cur = self.client.state();
        self.tx.send((Some(conn), cur.stale, cur.snapshot.fetched_at)).ok();
    }

    fn on_event(&self, _: FfiStreamEvent) {}
    fn on_end(&self, _: Option<FfiError>) {}
}

#[tokio::test]
async fn ffi_listener_reading_client_state_inside_on_state_does_not_deadlock() {
    let _slot = mock_server_slot().await;
    let url = spawn_tiny_drover().await;
    let client = Arc::new(
        DroverFfiClient::new(FfiServerConfig {
            base_url: url,
            bearer_token: None,
            retry_ms: 100,
            timeout_secs: 15,
            cache_path: None,
        })
        .unwrap(),
    );

    let (tx, mut rx) = mpsc::unbounded_channel();
    let listener = Arc::new(ReenteringListener {
        client: Arc::clone(&client),
        tx,
    });
    let sub = client.subscribe(24, 50, listener).unwrap();
    let mut saw_live = false;
    let mut saw_fresh_state = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some((conn, stale, fetched_at)) = rx.recv().await {
            if conn == Some(FfiConnectionState::Live) {
                saw_live = true;
            }
            if conn.is_none() && !stale && fetched_at == 500 {
                saw_fresh_state = true;
            }
            if saw_live && saw_fresh_state {
                break;
            }
        }
    })
    .await
    .expect("listener reading client.state() from inside on_state/on_connection must not deadlock");
    sub.cancel();
    assert!(saw_live && saw_fresh_state);
}
