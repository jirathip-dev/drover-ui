//! End-to-end FFI bridge tests covering cache hydration, async reads/writes, SSE callbacks, and `SseDecoder`.
#![allow(clippy::unwrap_used, reason = "integration test helpers fail tests loudly")]

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::response::sse::{Event, Sse};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use drover_client::{BoardSnapshot, SnapshotCache};
use drover_ffi::{
    BoardListener, DroverFfiClient, FfiBoardState, FfiConnectionState, FfiError, FfiServerConfig, FfiStreamEvent,
    SseDecoder, ffi_version,
};
use futures_util::{StreamExt as _, stream};
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

async fn spawn_tiny_drover() -> String {
    let app = Router::new()
        .route("/api/v1/health", get(|| async { Json(json!({ "ok": true, "version": "0.9", "sha": "deadbeef" })) }))
        .route("/api/v1/status", get(|| async {
            Json(json!({ "now": 500, "repos": [{ "name": "demo", "paused": false }] }))
        }))
        .route("/api/v1/stats", get(|| async { Json(json!({ "merged_7d": 4, "queued": 1 })) }))
        .route("/api/v1/queue", get(|| async {
            Json(json!({ "items": [{ "repo": "demo", "issue": 7, "position": 0, "stage": "queued" }], "recent_done": [], "done_hours": 24 }))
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
        .route("/api/v1/queue/{repo}/{issue}", delete(|| async { Json(json!({ "removed": true })) }))
        .route("/api/v1/repos/{repo}/pause", post(|| async { Json(json!({ "name": "demo", "paused": true })) }))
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
    fn on_end(&self, _: Option<FfiError>) {}
}

#[tokio::test]
async fn ffi_client_hydrates_cache_refreshes_and_mutates() {
    assert_eq!(ffi_version(), env!("CARGO_PKG_VERSION"));
    let url = spawn_tiny_drover().await;
    let dir = std::env::temp_dir().join(format!("drover-ffi-it-{}", std::process::id()));
    let cache_file = dir.join("cache.json");
    let seed = BoardSnapshot {
        fetched_at: 123,
        ..BoardSnapshot::default()
    };
    SnapshotCache::new(&cache_file).save(&url, &seed).unwrap();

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
    assert!(!refreshed.stale && refreshed.snapshot.fetched_at == 500 && refreshed.snapshot.asks.len() == 1);

    let answered = client.answer_ask("a1".into(), "Go".into(), None).await.unwrap();
    assert_eq!(answered.status, "answered");
    assert_eq!(client.state().snapshot.asks, Vec::new());

    assert!(client.set_repo_paused("demo".into(), true, None).await.unwrap().paused);
    assert!(client.queue_remove("demo".into(), 7).await.unwrap());
    assert_eq!(client.state().snapshot.queue, Vec::new());

    client.clear_cache().unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn ffi_client_subscribes_and_cancels_cleanly() {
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
    tokio::time::timeout(Duration::from_secs(5), async {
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
    tokio::time::timeout(Duration::from_secs(5), async {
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
