//! Integration tests for `drover-client` against a local Axum mock Drover server.

mod mock;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use drover_client::{
    BoardState, ClientConfig, ClientError, ConnectionState, DroverClient, EventsQuery, QueueAddRequest, SnapshotCache,
    SseEvent, StreamCallbacks, WatchOptions, watch_board,
};
use tokio::sync::mpsc;

#[tokio::test]
async fn typed_reads_roundtrip() {
    let (url, mock_state) = mock::start_mock().await;
    let mut cfg = ClientConfig::new(&url);
    cfg.bearer_token = Some("secret-token".into());
    let client = DroverClient::new(cfg).unwrap();

    let health = client.health().await.unwrap();
    assert!(health.ok && health.version == "0.9.0" && health.sha == "abc1234");
    assert_eq!(
        mock_state.auth_headers.lock().await.as_slice(),
        &[Some("Bearer secret-token".to_owned())]
    );

    let bare_queue = client.queue(None, false, None).await.unwrap();
    assert_eq!(bare_queue.items.len(), 1);
    assert!(bare_queue.done_hours.is_none());

    let wrapped_queue = client.queue(Some("drover-ui"), false, Some(24)).await.unwrap();
    assert_eq!(wrapped_queue.done_hours, Some(24));

    let snap = client.fetch_board_snapshot(24, 50).await.unwrap();
    assert_eq!(
        (
            snap.queue.len(),
            snap.lanes.len(),
            snap.asks.len(),
            snap.recent_done.len()
        ),
        (1, 1, 1, 1)
    );
    assert!(snap.setup.is_some());

    mock_state.setup_404.store(1, std::sync::atomic::Ordering::SeqCst);
    assert!(client.fetch_board_snapshot(24, 50).await.unwrap().setup.is_none());

    let tail = client.lane_tail("drv-drover-ui-49-impl", Some(40)).await.unwrap();
    assert!(tail.tail.contains("drover-client"));
    assert_eq!(
        client.ask_image("ask-1", "mockup.png").await.unwrap(),
        vec![137, 80, 78, 71]
    );
    assert_eq!(client.repo_prs("drover-ui", true).await.unwrap().len(), 1);
    let diff = client.pr_diff("drover-ui", 61).await.unwrap();
    assert!(diff.diff.contains("Cargo.toml"));
    assert_eq!(client.events(&EventsQuery::default()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn write_actions_roundtrip() {
    let (url, _) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let added = client
        .queue_add(&QueueAddRequest {
            repo: "drover-ui".into(),
            issue: 50,
            actor: Some("ui".into()),
            spike: false,
            spike_timebox_secs: None,
        })
        .await
        .unwrap();
    assert_eq!(added.issue, 50);

    let reordered = client.queue_reorder("drover-ui", &[50, 49], Some("ui")).await.unwrap();
    let blockers = client
        .queue_set_blockers("drover-ui", 50, &[49], Some("ui"))
        .await
        .unwrap();
    let parked = client
        .queue_set_parked("drover-ui", 50, true, Some("ui"))
        .await
        .unwrap();
    let removed = client.queue_remove("drover-ui", 50).await.unwrap();
    assert!(reordered.ok && blockers.ok && parked.parked && removed.removed);

    let stopped = client.lane_stop("drv-drover-ui-49-impl", Some("ui")).await.unwrap();
    let killed = client.lane_kill("drv-drover-ui-49-impl", Some("ui")).await.unwrap();
    let paused = client.set_repo_paused("drover-ui", true, Some("ui")).await.unwrap();
    let drove = client.drive(Some("drover-ui")).await.unwrap();
    assert_eq!((stopped.action.as_str(), killed.action.as_str()), ("stop", "kill"));
    assert!(paused.paused && drove.len() == 1);

    let answered = client.answer_ask("ask-1", "Yes", Some("owner")).await.unwrap();
    assert_eq!(answered.status, "answered");
    let bad = client.answer_ask("ask-1", "   ", None).await.unwrap_err();
    assert_eq!(
        bad,
        ClientError::Http {
            status: 400,
            message: "choice is required".into(),
        }
    );
}

enum Signal {
    Conn(ConnectionState),
    Event(SseEvent),
    State(Box<BoardState>),
    End(Option<ClientError>),
}

struct ChannelSink(mpsc::UnboundedSender<Signal>);

impl StreamCallbacks for ChannelSink {
    fn on_state(&self, state: BoardState) {
        self.0.send(Signal::State(Box::new(state))).ok();
    }
    fn on_connection(&self, state: ConnectionState) {
        self.0.send(Signal::Conn(state)).ok();
    }
    fn on_event(&self, event: SseEvent) {
        self.0.send(Signal::Event(event)).ok();
    }
    fn on_end(&self, error: Option<ClientError>) {
        self.0.send(Signal::End(error)).ok();
    }
}

#[tokio::test]
async fn watch_board_reconnects_resumes_with_last_event_id_and_caches_snapshot() {
    let (url, mock_state) = mock::start_mock().await;
    let mut cfg = ClientConfig::new(&url);
    cfg.retry_ms = 100;
    let client = DroverClient::new(cfg).unwrap();

    let cache_dir = std::env::temp_dir().join(format!("drover-client-it-{}", std::process::id()));
    let cache_path = cache_dir.join("snapshot.json");
    let cache = SnapshotCache::new(&cache_path);
    let state = Arc::new(Mutex::new(BoardState::default()));
    let (tx, mut rx) = mpsc::unbounded_channel();

    let handle = tokio::spawn(watch_board(
        client,
        state.clone(),
        Some(cache.clone()),
        WatchOptions::default(),
        Arc::new(ChannelSink(tx)),
    ));

    let mut saw_reconnect = false;
    let mut saw_tick_event = false;
    let mut saw_second_snapshot = false;
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(sig) = rx.recv().await {
            match sig {
                Signal::Conn(ConnectionState::Reconnecting) => saw_reconnect = true,
                Signal::Event(SseEvent::Update { reason, .. }) if reason == "tick" => saw_tick_event = true,
                Signal::State(st) if saw_reconnect && !st.stale && st.snapshot.fetched_at >= 1_700_000_200 => {
                    saw_second_snapshot = true;
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    handle.abort();

    assert!(saw_reconnect && saw_tick_event && saw_second_snapshot);
    let ids = mock_state.last_event_ids.lock().await.clone();
    assert!(ids.len() >= 2);
    assert_eq!(ids[0], None);
    assert_eq!(ids[1].as_deref(), Some("1"));

    let cached = cache.load(&url).unwrap().unwrap();
    assert!(cached.fetched_at >= 1_700_000_200);
    std::fs::remove_dir_all(&cache_dir).ok();
}

#[tokio::test]
async fn watch_board_stops_permanently_on_401() {
    let (url, mock_state) = mock::start_mock().await;
    *mock_state.stream_status.lock().await = Some(StatusCode::UNAUTHORIZED);
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let state = Arc::new(Mutex::new(BoardState::default()));
    let (tx, mut rx) = mpsc::unbounded_channel();

    watch_board(client, state, None, WatchOptions::default(), Arc::new(ChannelSink(tx))).await;

    let mut end_err = None;
    while let Ok(sig) = rx.try_recv() {
        if let Signal::End(err) = sig {
            end_err = err;
        }
    }
    assert!(matches!(end_err, Some(ClientError::Http { status: 401, .. })));
}
