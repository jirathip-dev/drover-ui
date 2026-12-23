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
    let client = offline_client();
    let state = Mutex::new(BoardState::default());
    let scope = client.cache_scope();
    let older_seq = client.next_refresh_seq();
    let current_seq = client.next_refresh_seq();
    let snap = snapshot(json!({ "fetched_at": 9 }));
    let mut saved = 0;
    let (applied, next) = commit_refresh_with(&client, &state, older_seq, &scope, &snap, |_| saved += 1);
    assert!(!applied);
    assert_eq!((next.snapshot.fetched_at, saved), (0, 0));
    let (applied, next) = commit_refresh_with(&client, &state, current_seq, &scope, &snap, |_| saved += 1);
    assert!(applied);
    assert_eq!((next.snapshot.fetched_at, saved), (9, 1));
}

#[tokio::test]
async fn refresh_errors_surface_only_for_current_runs_or_terminal_auth() {
    let client = offline_client();
    let state = Arc::new(Mutex::new(BoardState::default()));
    let sink = Recorder::default();
    let run = RefreshRun::begin(&client, &state, None, &sink);
    assert!(run.apply_error(&|| false, http(503)).await.is_ok());
    assert!(matches!(
        run.apply_error(&|| false, http(401)).await,
        Err(ClientError::Http { status: 401, .. })
    ));
    assert_eq!(lock_unpoisoned(&state).last_error, None);
    assert!(lock_unpoisoned(&sink.0).is_empty());
    assert!(run.apply_error(&|| true, http(503)).await.is_err());
    assert_eq!(lock_unpoisoned(&state).last_error.as_deref(), Some("status 503"));
    assert_eq!(lock_unpoisoned(&sink.0).len(), 1);
    client.set_bearer_token(Some("rotated".into()));
    assert!(run.apply_error(&|| true, http(401)).await.is_ok());
}

#[test]
fn snapshot_reduction_requires_both_the_guard_and_the_current_sequence() {
    let client = offline_client();
    let state = Arc::new(Mutex::new(BoardState::default()));
    let sink = Recorder::default();
    let snap = || snapshot(json!({ "fetched_at": 7 }));
    let run = RefreshRun::begin(&client, &state, None, &sink);
    assert!(run.reduce_snapshot(|| false, snap(), None).is_none());
    let superseded = RefreshRun::begin(&client, &state, None, &sink);
    let _newer = client.next_refresh_seq();
    assert!(superseded.reduce_snapshot(|| true, snap(), None).is_none());
    assert_eq!(lock_unpoisoned(&state).snapshot.fetched_at, 0);
    let current = RefreshRun::begin(&client, &state, None, &sink);
    assert!(current.reduce_snapshot(|| true, snap(), None).is_some());
    assert_eq!(lock_unpoisoned(&state).snapshot.fetched_at, 7);
}

#[test]
fn setup_gaps_from_a_superseded_fetch_never_replace_newer_ones() {
    let client = offline_client();
    let state = Arc::new(Mutex::new(BoardState::default()));
    let sink = Recorder::default();
    let clock = SetupClock::default();
    let with_setup = |at: i64, repo: &str| {
        snapshot(json!({ "fetched_at": at, "setup": { "repos": [{ "repo": repo, "gaps": [] }] } }))
    };
    let setup_repo = || {
        lock_unpoisoned(&state)
            .snapshot
            .setup
            .as_ref()
            .and_then(|s| s.repos.first().map(|r| r.repo.clone()))
    };
    let older = clock.begin();
    let newer = clock.begin();
    let run = RefreshRun::begin(&client, &state, None, &sink);
    assert!(
        run.reduce_snapshot(|| true, with_setup(1, "fresh"), Some((&clock, newer)))
            .is_some()
    );
    assert_eq!(setup_repo().as_deref(), Some("fresh"));
    let late = RefreshRun::begin(&client, &state, None, &sink);
    assert!(
        late.reduce_snapshot(|| true, with_setup(2, "stale"), Some((&clock, older)))
            .is_some()
    );
    assert_eq!(setup_repo().as_deref(), Some("fresh"));
}

#[tokio::test]
async fn deliveries_run_in_ticket_order() {
    let state = Arc::new(Mutex::new(BoardState::default()));
    let first = DeliveryTicket::acquire(&state);
    let second = DeliveryTicket::acquire(&state);
    let order = Arc::new(Mutex::new(Vec::new()));
    let late_order = order.clone();
    let late = tokio::spawn(async move { second.deliver(|| lock_unpoisoned(&late_order).push(2)).await });
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    assert!(lock_unpoisoned(&order).is_empty());
    timeout(
        Duration::from_secs(2),
        first.deliver(|| lock_unpoisoned(&order).push(1)),
    )
    .await
    .unwrap_or_else(|_| panic!("first ticket never got its turn"));
    timeout(Duration::from_secs(2), late)
        .await
        .unwrap_or_else(|_| panic!("second ticket never got its turn"))
        .unwrap_or_else(|err| panic!("{err}"));
    assert_eq!(*lock_unpoisoned(&order), [1, 2]);
}

#[test]
fn delivery_queues_stay_registered_while_tickets_are_pending() {
    let state = Arc::new(Mutex::new(BoardState::default()));
    let key = Arc::as_ptr(&state).addr();
    let registered = || lock_unpoisoned(&DELIVERY_REGISTRY).contains_key(&key);
    let first = DeliveryTicket::acquire(&state);
    let second = DeliveryTicket::acquire(&state);
    drop(first);
    assert!(registered());
    drop(second);
    assert!(!registered());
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
