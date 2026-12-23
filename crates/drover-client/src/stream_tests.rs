use std::convert::Infallible;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;
use futures_util::stream;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::time::timeout;

use super::*;
use crate::client::ClientConfig;
use crate::sim::cases;

#[derive(Default)]
struct Recorder(Mutex<Vec<BoardState>>);

impl StreamCallbacks for Recorder {
    fn on_state(&self, state: BoardState) {
        lock_unpoisoned(&self.0).push(state);
    }
    fn on_connection(&self, _: ConnectionState) {}
    fn on_event(&self, _: SseEvent) {}
    fn on_end(&self, _: Option<ClientError>) {}
}

fn offline_client() -> DroverClient {
    DroverClient::new(ClientConfig::new("http://127.0.0.1:9")).unwrap_or_else(|err| panic!("{err}"))
}

fn http(status: u16) -> ClientError {
    ClientError::Http {
        status,
        message: format!("status {status}"),
    }
}

fn snapshot(value: serde_json::Value) -> BoardSnapshot {
    serde_json::from_value(value).unwrap_or_else(|err| panic!("{err}"))
}

#[test]
fn setup_clock_matches_a_high_water_mark_model() {
    cases(0x5E7C_10C4, 300, |_, rng| {
        let clock = SetupClock::default();
        let (mut issued, mut applied) = (0_u64, 0_u64);
        for _ in 0..24 {
            let probe = u64::try_from(rng.below(10)).unwrap_or_default();
            match rng.below(3) {
                0 => {
                    issued += 1;
                    assert_eq!(clock.begin(), issued);
                }
                1 => {
                    assert_eq!(clock.try_commit(probe), probe > applied);
                    applied = applied.max(probe);
                }
                _ => assert_eq!(clock.is_stale(probe), probe <= applied),
            }
        }
    });
}

#[test]
fn commit_refresh_applies_only_the_current_sequence() {
    let store = BoardStore::open(offline_client(), None);
    let older = store.begin_refresh();
    let current = store.begin_refresh();
    let snap = snapshot(json!({ "fetched_at": 9 }));
    let mut saved = 0;
    let (applied, next) = store.commit(&older, &snap, |_| saved += 1);
    assert!(!applied);
    assert_eq!((next.snapshot.fetched_at, saved), (0, 0));
    let (applied, next) = store.commit(&current, &snap, |_| saved += 1);
    assert!(applied);
    assert_eq!((next.snapshot.fetched_at, saved), (9, 1));
}

#[tokio::test]
async fn refresh_errors_surface_only_for_current_runs_or_terminal_auth() {
    let store = BoardStore::open(offline_client(), None);
    let sink = Recorder::default();
    let run = store.begin_refresh();
    assert!(store.fail_refresh(&run, || false, &sink, http(503)).await.is_ok());
    assert!(matches!(
        store.fail_refresh(&run, || false, &sink, http(401)).await,
        Err(ClientError::Http { status: 401, .. })
    ));
    assert_eq!(store.lock().last_error, None);
    assert!(lock_unpoisoned(&sink.0).is_empty());
    assert!(store.fail_refresh(&run, || true, &sink, http(503)).await.is_err());
    assert_eq!(store.lock().last_error.as_deref(), Some("status 503"));
    assert_eq!(lock_unpoisoned(&sink.0).len(), 1);
    store.client.set_bearer_token(Some("rotated".into()));
    assert!(store.fail_refresh(&run, || true, &sink, http(401)).await.is_ok());
}

#[test]
fn snapshot_reduction_requires_both_the_guard_and_the_current_sequence() {
    let store = BoardStore::open(offline_client(), None);
    let seq = store.setup_clock.begin();
    let snap = || snapshot(json!({ "fetched_at": 7 }));
    let run = store.begin_refresh();
    assert!(store.reduce_snapshot(&run, || false, snap(), seq).is_none());
    let superseded = store.begin_refresh();
    let _newer = store.begin_refresh();
    assert!(store.reduce_snapshot(&superseded, || true, snap(), seq).is_none());
    assert_eq!(store.lock().snapshot.fetched_at, 0);
    let current = store.begin_refresh();
    assert!(store.reduce_snapshot(&current, || true, snap(), seq).is_some());
    assert_eq!(store.lock().snapshot.fetched_at, 7);
}

#[test]
fn setup_gaps_from_a_superseded_fetch_never_replace_newer_ones() {
    let store = BoardStore::open(offline_client(), None);
    let with_setup = |at: i64, repo: &str| {
        snapshot(json!({ "fetched_at": at, "setup": { "repos": [{ "repo": repo, "gaps": [] }] } }))
    };
    let setup_repo = || {
        store
            .lock()
            .snapshot
            .setup
            .as_ref()
            .and_then(|s| s.repos.first().map(|r| r.repo.clone()))
    };
    let older = store.setup_clock.begin();
    let newer = store.setup_clock.begin();
    let run = store.begin_refresh();
    assert!(
        store
            .reduce_snapshot(&run, || true, with_setup(1, "fresh"), newer)
            .is_some()
    );
    assert_eq!(setup_repo().as_deref(), Some("fresh"));
    let late = store.begin_refresh();
    assert!(
        store
            .reduce_snapshot(&late, || true, with_setup(2, "stale"), older)
            .is_some()
    );
    assert_eq!(setup_repo().as_deref(), Some("fresh"));
}

#[tokio::test]
async fn deliveries_run_in_ticket_order() {
    let queue: &'static DeliveryQueue = Box::leak(Box::default());
    let first = queue.ticket();
    let second = queue.ticket();
    let order = Arc::new(Mutex::new(Vec::new()));
    let late_order = order.clone();
    let late = tokio::spawn(async move {
        second.wait_turn().await;
        lock_unpoisoned(&late_order).push(2);
    });
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(lock_unpoisoned(&order).is_empty());
    timeout(Duration::from_secs(2), first.wait_turn())
        .await
        .unwrap_or_else(|_| panic!("first ticket never got its turn"));
    lock_unpoisoned(&order).push(1);
    drop(first);
    timeout(Duration::from_secs(2), late)
        .await
        .unwrap_or_else(|_| panic!("second ticket never got its turn"))
        .unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(*lock_unpoisoned(&order), [1, 2]);
}

#[test]
fn delivery_queues_stay_occupied_while_tickets_are_pending() {
    let queue = DeliveryQueue::default();
    let occupied = || !lock_unpoisoned(&queue.pending).is_empty();
    let first = queue.ticket();
    let second = queue.ticket();
    drop(first);
    assert!(occupied());
    drop(second);
    assert!(!occupied());
}

fn two_chunks(status: StatusCode, a: &'static str, b: &'static str) -> Response {
    let chunks = stream::iter([Ok::<Bytes, Infallible>(Bytes::from(a)), Ok(Bytes::from(b))]);
    Response::builder()
        .status(status)
        .body(Body::from_stream(chunks))
        .unwrap_or_else(|err| panic!("{err}"))
}

async fn serve(app: Router) -> DroverClient {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap_or_else(|err| panic!("{err}"));
    let addr = listener.local_addr().unwrap_or_else(|err| panic!("{err}"));
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    DroverClient::new(ClientConfig::new(format!("http://{addr}"))).unwrap_or_else(|err| panic!("{err}"))
}

#[tokio::test]
async fn stream_refusals_read_the_whole_error_body_up_to_the_cap() {
    let app = Router::new()
        .route(
            "/api/v1/stream",
            get(|| async { two_chunks(StatusCode::FORBIDDEN, r#"{"error":"stream "#, r#"refused"}"#) }),
        )
        .route(
            "/api/v1/health",
            get(|| async { two_chunks(StatusCode::OK, "0123", "456789") }),
        );
    let client = serve(app).await;
    let refused = open_stream(client.request(reqwest::Method::GET, "/stream")).await;
    assert!(matches!(
        refused,
        Err(ClientError::Http { status: 403, ref message }) if message == "stream refused"
    ));
    let read = |cap| {
        let client = client.clone();
        async move {
            let resp = client
                .request(reqwest::Method::GET, "/health")
                .send()
                .await
                .unwrap_or_else(|err| panic!("{err}"));
            read_refusal_body(resp, cap, Duration::from_secs(5)).await
        }
    };
    assert_eq!(read(6).await, b"012345");
    assert_eq!(read(4).await, b"0123");
    assert_eq!(read(64).await, b"0123456789");
}
