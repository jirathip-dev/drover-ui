#![allow(clippy::unwrap_used, reason = "integration test helpers fail tests loudly")]

mod bug_classes;
mod client_faults;
mod mock;
mod parity;
mod pets;
mod push;
#[path = "../../drover-protocol/src/sim.rs"]
#[allow(dead_code, reason = "shared harness: each test target uses a subset")]
mod sim;
mod stream_faults;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::sse::Event;
use drover_client::{
    BoardState, BoardStore, CacheScope, ClientConfig, ClientError, ConnectionState, DroverClient, EventsQuery,
    QueueAddRequest, ReducerAction, SetupSnapshot, SnapshotCache, SseEvent, StreamCallbacks, WatchOptions,
};
use tokio::sync::{Notify, mpsc};

#[tokio::test]
async fn snapshots_count_closed_epic_members_and_refetch_them_at_most_once_a_minute() {
    let (url, mock_state) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let plain = client.fetch_board_snapshot(24, 10).await.unwrap();
    assert_eq!(plain.closed_epic_issues, Vec::new());
    assert_eq!(mock_state.closed_issue_hits.load(Ordering::SeqCst), 0);
    mock_state.epic_issues.store(true, Ordering::SeqCst);
    let first = client.fetch_board_snapshot(24, 10).await.unwrap();
    assert_eq!(
        first.closed_epic_issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        [40]
    );
    let progress = drover_presentation::board::epic_progress(&first.issues, &first.closed_epic_issues, &first.queue);
    assert_eq!(
        drover_presentation::board::epic_progress_label(&progress, "wave", 1),
        "1/2 merged"
    );
    let again = client.fetch_board_snapshot(24, 10).await.unwrap();
    assert_eq!(again.closed_epic_issues, first.closed_epic_issues);
    assert_eq!(mock_state.closed_issue_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn bound_lane_control_refuses_a_replacement_run() {
    let (url, mock_state) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let lanes = client.lanes(None).await.unwrap();
    let run = drover_presentation::run::RunBinding::bind(&lanes, "drv-drover-ui-49-impl");
    *mock_state.lane_role.lock().await = Some("review".into());
    let refused = client.lane_control_bound(&run, true, Some("ui")).await.unwrap_err();
    assert!(matches!(refused, ClientError::Local { .. }), "{refused:?}");
    assert_eq!(mock_state.lane_controls.load(Ordering::SeqCst), 0);
    *mock_state.lane_role.lock().await = None;
    *mock_state.lane_since.lock().await = Some(1_700_000_900);
    let restarted = client.lane_control_bound(&run, true, Some("ui")).await.unwrap_err();
    assert!(matches!(restarted, ClientError::Local { .. }), "{restarted:?}");
    assert_eq!(mock_state.lane_controls.load(Ordering::SeqCst), 0);
    *mock_state.lane_since.lock().await = None;
    let sent = client.lane_control_bound(&run, true, Some("ui")).await.unwrap();
    assert_eq!(sent.action, "kill");
    assert_eq!(mock_state.lane_controls.load(Ordering::SeqCst), 1);
}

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
    assert_eq!(snap.jobs.as_ref().map(Vec::len), Some(1));

    mock_state.setup_404.store(1, Ordering::SeqCst);
    mock_state.jobs_404.store(1, Ordering::SeqCst);
    let degraded = client.fetch_board_snapshot(24, 50).await.unwrap();
    assert!(degraded.setup.is_none());
    assert!(degraded.jobs.is_none());
    mock_state.setup_404.store(0, Ordering::SeqCst);
    mock_state.jobs_404.store(0, Ordering::SeqCst);

    let tail = client.lane_tail("drv-drover-ui-49-impl", Some(40)).await.unwrap();
    assert!(tail.tail.contains("drover-client"));
    assert_eq!(snap.asks[0].images, ["mockup.png", "home é.png"]);
    for name in &snap.asks[0].images {
        assert_eq!(
            client.ask_image("ask-1", name).await.unwrap(),
            vec![137, 80, 78, 71],
            "{name}"
        );
    }
    assert_eq!(client.repo_issues("drover-ui").await.unwrap().len(), 1);
    assert_eq!(client.jobs(Some("drover-ui")).await.unwrap().len(), 1);
    assert_eq!(
        client.job_run("drover-ui", "perf", true).await.unwrap().get("started"),
        Some(&serde_json::json!(true))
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
            from_pr: None,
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
    let job_run = client.job_run("drover-ui", "speed-app", true).await.unwrap();
    assert_eq!(job_run.get("started").and_then(serde_json::Value::as_bool), Some(true));
    assert_eq!(job_run.get("force").and_then(serde_json::Value::as_bool), Some(true));
}

enum Signal {
    Conn(ConnectionState),
    Event(SseEvent),
    State(Box<BoardState>),
    End(Option<ClientError>),
}

async fn watch_board(store: Arc<BoardStore>, sink: Arc<dyn StreamCallbacks>) {
    store.watch(WatchOptions::default, &*sink).await;
}

async fn refresh_board(store: &Arc<BoardStore>, sink: &dyn StreamCallbacks) {
    store.refresh(WatchOptions::default, || true, sink).await.ok();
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

fn spawn_watch_board_task(
    url: &str,
    retry_ms: u64,
    cache: Option<SnapshotCache>,
) -> (
    Arc<BoardStore>,
    mpsc::UnboundedReceiver<Signal>,
    tokio::task::JoinHandle<()>,
) {
    let mut cfg = ClientConfig::new(url);
    cfg.retry_ms = retry_ms;
    let client = DroverClient::new(cfg).unwrap();
    let store = BoardStore::open(client, cache);
    let (tx, rx) = mpsc::unbounded_channel();
    let handle = tokio::spawn(watch_board(store.clone(), Arc::new(ChannelSink(tx))));
    (store, rx, handle)
}

struct CachedWatch {
    cache_dir: std::path::PathBuf,
    cache: SnapshotCache,
    scope: CacheScope,
    rx: mpsc::UnboundedReceiver<Signal>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for CachedWatch {
    fn drop(&mut self) {
        self.handle.abort();
        std::fs::remove_dir_all(&self.cache_dir).ok();
    }
}

fn spawn_cached_watch(url: &str, dir_prefix: &str) -> CachedWatch {
    let cache_dir = std::env::temp_dir().join(format!("{dir_prefix}-{}", std::process::id()));
    let cache = SnapshotCache::new(cache_dir.join("snapshot.json"));
    let scope = CacheScope::new(url, None);
    let (_store, rx, handle) = spawn_watch_board_task(url, 100, Some(cache.clone()));
    CachedWatch {
        cache_dir,
        cache,
        scope,
        rx,
        handle,
    }
}

#[tokio::test]
async fn watch_board_reconnects_resumes_with_last_event_id_and_caches_snapshot() {
    let (url, mock_state) = mock::start_mock().await;
    let mut watch = spawn_cached_watch(&url, "drover-client-it");

    let mut saw_reconnect = false;
    let mut saw_tick_event = false;
    let mut saw_second_snapshot = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = stream_faults::next_signal(&mut watch.rx).await {
            match sig {
                Signal::Conn(ConnectionState::Reconnecting) => saw_reconnect = true,
                Signal::Event(SseEvent::Update { reason, .. }) if reason == "tick" => saw_tick_event = true,
                Signal::State(st) if saw_reconnect && !st.stale && st.snapshot.fetched_at >= 1_700_000_200 => {
                    saw_second_snapshot = true;
                }
                _ => {}
            }
            if saw_reconnect && saw_tick_event && saw_second_snapshot {
                break;
            }
        }
    })
    .await
    .unwrap();
    watch.handle.abort();

    assert!(saw_reconnect && saw_tick_event && saw_second_snapshot);
    let ids = mock_state.last_event_ids.lock().await.clone();
    assert!(ids.len() >= 2);
    assert_eq!(ids[0], None);
    assert_eq!(ids[1].as_deref(), Some("1"));

    let cached = watch.cache.load(&watch.scope).unwrap().unwrap();
    assert!(cached.fetched_at >= 1_700_000_200);
    assert_eq!(
        watch
            .cache
            .load(&CacheScope::new(&url, Some("different-token")))
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn watch_board_refreshes_on_reconnect_without_initial_update_event() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state
        .keepalive_only_on_reconnect
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mut watch = spawn_cached_watch(&url, "drover-client-keepalive-it");

    let mut saw_reconnect = false;
    let mut saw_live_after_reconnect = false;
    let mut update_events = 0_usize;
    let mut recovered_snapshot = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = stream_faults::next_signal(&mut watch.rx).await {
            match sig {
                Signal::Conn(ConnectionState::Reconnecting) => saw_reconnect = true,
                Signal::Conn(ConnectionState::Live) if saw_reconnect => saw_live_after_reconnect = true,
                Signal::Event(SseEvent::Update { .. }) => update_events += 1,
                Signal::State(st)
                    if saw_live_after_reconnect
                        && !st.stale
                        && !st.refresh_needed
                        && st.snapshot.fetched_at >= 1_700_000_200 =>
                {
                    recovered_snapshot = true;
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("reconnect must refresh board snapshot even when stream only emits keepalives");
    watch.handle.abort();

    assert!(saw_reconnect && saw_live_after_reconnect && recovered_snapshot);
    assert_eq!(
        update_events, 1,
        "reconnected keepalive-only stream must not emit a second update event"
    );
    let ids = mock_state.last_event_ids.lock().await.clone();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], None);
    assert_eq!(ids[1].as_deref(), Some("1"));

    let cached = watch.cache.load(&watch.scope).unwrap().unwrap();
    assert!(cached.fetched_at >= 1_700_000_200);
}

#[tokio::test]
async fn watch_board_refreshes_on_initial_silent_stream_after_failed_startup() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state
        .keepalive_only
        .store(true, std::sync::atomic::Ordering::SeqCst);
    mock_state
        .status_failures_remaining
        .store(1, std::sync::atomic::Ordering::SeqCst);

    let mut watch = spawn_cached_watch(&url, "drover-client-silent-startup-it");

    let mut update_events = 0_usize;
    let mut populated = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = stream_faults::next_signal(&mut watch.rx).await {
            match sig {
                Signal::Event(SseEvent::Update { .. }) => update_events += 1,
                Signal::State(st)
                    if st.connection == ConnectionState::Live
                        && !st.stale
                        && !st.refresh_needed
                        && st.snapshot.fetched_at >= 1_700_000_100
                        && !st.snapshot.queue.is_empty() =>
                {
                    populated = true;
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("silent keepalive-only SSE connection must populate board after startup refresh failure");
    watch.handle.abort();

    assert!(populated);
    assert_eq!(update_events, 0, "silent keepalive stream emitted zero update events");
    let cached = watch.cache.load(&watch.scope).unwrap().unwrap();
    assert!(cached.fetched_at >= 1_700_000_100);
}

#[tokio::test]
async fn watch_board_stops_permanently_on_401_and_403() {
    for (status, expected_code) in [(StatusCode::UNAUTHORIZED, 401), (StatusCode::FORBIDDEN, 403)] {
        let (url, mock_state) = mock::start_mock().await;
        *mock_state.stream_status.lock().await = Some(status);
        let mut cfg = ClientConfig::new(&url);
        cfg.retry_ms = 100;
        let client = DroverClient::new(cfg).unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();

        tokio::time::timeout(
            Duration::from_secs(15),
            watch_board(BoardStore::open(client, None), Arc::new(ChannelSink(tx))),
        )
        .await
        .expect("terminal auth status must terminate watch_board without retrying");

        assert_terminal_auth_end(&mut rx, expected_code);
        assert_eq!(mock_state.last_event_ids.lock().await.len(), 1);
    }
}

fn assert_terminal_auth_end(rx: &mut mpsc::UnboundedReceiver<Signal>, expected_code: u16) {
    let mut end_err = None;
    let mut last_conn = None;
    while let Ok(sig) = rx.try_recv() {
        match sig {
            Signal::End(err) => end_err = err,
            Signal::Conn(conn) => last_conn = Some(conn),
            _ => {}
        }
    }
    assert!(matches!(
        end_err,
        Some(ClientError::Http { status: code, .. }) if code == expected_code
    ));
    assert_eq!(last_conn, Some(ConnectionState::Disconnected));
}

#[tokio::test]
async fn watch_board_stops_immediately_when_bearer_token_rotates() {
    let (url, _) = mock::start_mock().await;
    let mut cfg = ClientConfig::new(&url);
    cfg.bearer_token = Some("tok-a".into());
    cfg.retry_ms = 100;
    let client = DroverClient::new(cfg).unwrap();
    let store = BoardStore::open(client.clone(), None);
    let (tx, mut rx) = mpsc::unbounded_channel();

    let handle = tokio::spawn(watch_board(store, Arc::new(ChannelSink(tx))));

    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = rx.recv().await {
            if matches!(sig, Signal::Conn(ConnectionState::Live)) {
                break;
            }
        }
    })
    .await
    .unwrap();

    client.set_bearer_token(Some("tok-b".into()));
    tokio::time::timeout(Duration::from_secs(15), handle)
        .await
        .expect("watch_board must stop promptly after token rotation")
        .unwrap();
}

#[tokio::test]
async fn watch_board_connects_after_bearer_token_rotated_without_active_receivers() {
    let (url, _) = mock::start_mock().await;
    let mut cfg = ClientConfig::new(&url);
    cfg.retry_ms = 100;
    let client = DroverClient::new(cfg).unwrap();

    client.set_bearer_token(Some("tok-first".into()));

    let store = BoardStore::open(client.clone(), None);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let handle = tokio::spawn(watch_board(store.clone(), Arc::new(ChannelSink(tx))));

    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = rx.recv().await {
            if matches!(sig, Signal::Conn(ConnectionState::Live)) {
                break;
            }
        }
    })
    .await
    .expect("first watch_board after pre-subscribe rotation must reach Live");

    handle.abort();
    handle.await.ok();

    client.set_bearer_token(Some("tok-second".into()));
    let (tx2, mut rx2) = mpsc::unbounded_channel();
    let handle2 = tokio::spawn(watch_board(store, Arc::new(ChannelSink(tx2))));

    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = rx2.recv().await {
            if matches!(sig, Signal::Conn(ConnectionState::Live)) {
                break;
            }
        }
    })
    .await
    .expect("subsequent watch_board after idle rotation must reach Live");

    handle2.abort();
    handle2.await.ok();
}

async fn wait_live_snapshot(rx: &mut mpsc::UnboundedReceiver<Signal>, expected_fetched_at: i64) -> usize {
    let mut update_events = 0_usize;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = rx.recv().await {
            match sig {
                Signal::Event(SseEvent::Update { .. }) => update_events += 1,
                Signal::State(st)
                    if st.connection == ConnectionState::Live
                        && !st.stale
                        && !st.refresh_needed
                        && st.last_error.is_none()
                        && st.snapshot.fetched_at == expected_fetched_at =>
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
async fn watch_board_refreshes_after_warm_initial_snapshot_on_silent_keepalive_sse() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.preserve_board_tick.store(true, Ordering::SeqCst);
    mock_state.keepalive_only.store(true, Ordering::SeqCst);
    mock_state.board_tick.store(1, Ordering::SeqCst);

    let mut cfg = ClientConfig::new(&url);
    cfg.retry_ms = 100;
    let client = DroverClient::new(cfg).unwrap();
    let cache_dir = std::env::temp_dir().join(format!("drover-client-warm-startup-{}", std::process::id()));
    let cache = SnapshotCache::new(cache_dir.join("snapshot.json"));
    let scope = client.cache_scope();
    let store = BoardStore::open(client.clone(), Some(cache.clone()));

    let initial = client.fetch_board_snapshot(24, 80).await.unwrap();
    assert_eq!(initial.fetched_at, 1_700_000_100);
    store.lock().reduce(ReducerAction::SnapshotReceived(initial));

    mock_state.board_tick.store(5, Ordering::SeqCst);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let handle = tokio::spawn(watch_board(store.clone(), Arc::new(ChannelSink(tx))));

    let update_events = wait_live_snapshot(&mut rx, 1_700_000_500).await;
    handle.abort();
    handle.await.ok();

    assert_eq!(update_events, 0, "keepalive-only stream emitted zero update events");
    let final_state = store.lock().clone();
    assert_eq!(final_state.snapshot.fetched_at, 1_700_000_500);
    assert_eq!(final_state.snapshot.events.first().map(|e| e.seq), Some(15));
    let cached = cache.load(&scope).unwrap().unwrap();
    assert_eq!(cached.fetched_at, 1_700_000_500);
    std::fs::remove_dir_all(&cache_dir).ok();
}

#[tokio::test]
async fn watch_board_refreshes_on_reconnect_even_when_stream_is_silent() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.silent_after_first_stream.store(true, Ordering::SeqCst);
    let (store, mut rx, handle) = spawn_watch_board_task(&url, 50, None);

    let mut saw_reconnect = false;
    let mut saw_live_after_reconnect = false;
    let mut events_after_reconnect = 0_usize;
    let mut saw_fresh_snapshot = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = stream_faults::next_signal(&mut rx).await {
            match sig {
                Signal::Conn(ConnectionState::Reconnecting) => saw_reconnect = true,
                Signal::Conn(ConnectionState::Live) if saw_reconnect => saw_live_after_reconnect = true,
                Signal::Event(_) if saw_reconnect => events_after_reconnect += 1,
                Signal::State(st)
                    if saw_reconnect && !st.stale && !st.refresh_needed && st.snapshot.fetched_at >= 1_700_000_200 =>
                {
                    saw_fresh_snapshot = true;
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("reconnected silent SSE stream must refresh board without waiting for another event");
    handle.abort();

    assert!(saw_reconnect && saw_live_after_reconnect && saw_fresh_snapshot);
    assert_eq!(
        events_after_reconnect, 0,
        "refresh must occur even though the reconnected stream emitted zero events"
    );
    let final_state = store.lock().clone();
    assert_eq!(final_state.connection, ConnectionState::Live);
    assert!(!final_state.stale && !final_state.refresh_needed);
    assert!(final_state.snapshot.fetched_at >= 1_700_000_200);
}

#[tokio::test]
async fn watch_board_reconnects_and_recovers_after_transient_update_refresh_error() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.preserve_board_tick.store(true, Ordering::SeqCst);
    mock_state.manual_sse.store(true, Ordering::SeqCst);
    mock_state.board_tick.store(1, Ordering::SeqCst);

    let (store, mut rx, handle) = spawn_watch_board_task(&url, 100, None);
    let _ = wait_live_snapshot(&mut rx, 1_700_000_100).await;

    mock_state.status_failures_remaining.store(1, Ordering::SeqCst);
    mock_state.board_tick.store(3, Ordering::SeqCst);
    mock_state.sse_senders.lock().await[0]
        .send(Ok(Event::default().id("u-503").event("update").data("changed")))
        .unwrap();

    let mut saw_reconnecting = false;
    let mut saw_stale_error = false;
    let mut saw_live_after_reconnect = false;
    let mut recovered = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = stream_faults::next_signal(&mut rx).await {
            match sig {
                Signal::Conn(ConnectionState::Reconnecting) => saw_reconnecting = true,
                Signal::Conn(ConnectionState::Live) if saw_reconnecting => saw_live_after_reconnect = true,
                Signal::State(st)
                    if saw_reconnecting && !saw_live_after_reconnect && st.stale && st.last_error.is_some() =>
                {
                    saw_stale_error = true;
                }
                Signal::State(st)
                    if saw_live_after_reconnect
                        && !st.stale
                        && !st.refresh_needed
                        && st.last_error.is_none()
                        && st.snapshot.fetched_at == 1_700_000_300 =>
                {
                    recovered = true;
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("transient update-triggered refresh failure must reconnect and recover");
    handle.abort();
    handle.await.ok();

    assert!(saw_reconnecting && saw_stale_error && saw_live_after_reconnect && recovered);
    let ids = mock_state.last_event_ids.lock().await.clone();
    assert_eq!(ids, vec![None, Some("u-503".to_owned())]);
    assert_eq!(store.lock().snapshot.fetched_at, 1_700_000_300);
}

#[tokio::test]
async fn watch_board_stops_permanently_on_update_refresh_401_and_403() {
    for (status, expected_code) in [(StatusCode::UNAUTHORIZED, 401), (StatusCode::FORBIDDEN, 403)] {
        let (url, mock_state) = mock::start_mock().await;
        mock_state.preserve_board_tick.store(true, Ordering::SeqCst);
        mock_state.manual_sse.store(true, Ordering::SeqCst);
        mock_state.board_tick.store(1, Ordering::SeqCst);

        let (store, mut rx, handle) = spawn_watch_board_task(&url, 100, None);
        let _ = wait_live_snapshot(&mut rx, 1_700_000_100).await;

        *mock_state.status_override.lock().await = Some(status);
        mock_state.sse_senders.lock().await[0]
            .send(Ok(Event::default().id("u-auth").event("update").data("revoked")))
            .unwrap();

        tokio::time::timeout(Duration::from_secs(15), handle)
            .await
            .expect("401/403 during update-triggered refresh must terminate watch_board")
            .unwrap();

        assert_terminal_auth_end(&mut rx, expected_code);
        let final_state = store.lock().clone();
        assert_eq!(final_state.connection, ConnectionState::Disconnected);
        assert!(final_state.stale);
        assert!(final_state.last_error.is_some());
        assert_eq!(mock_state.stream_hits.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn external_prs_and_pr_draft_deserialize_with_defaults_and_full_payload() {
    let legacy_status: drover_client::StatusSnapshot =
        serde_json::from_str(r#"{"now":100,"repos":[{"name":"drover-ui","paused":false}]}"#).unwrap();
    assert_eq!(legacy_status.repos[0].external_prs, Vec::new());

    let legacy_entry: drover_client::QueueEntry = serde_json::from_str(r#"{"repo":"drover-ui","issue":70}"#).unwrap();
    assert!(!legacy_entry.pr_draft);

    let full_status: drover_client::StatusSnapshot = serde_json::from_str(
        r#"{
            "now": 200,
            "repos": [{
                "name": "drover-ui",
                "external_prs": [
                    {
                        "number": 71,
                        "title": "feat: outside agent PR",
                        "head_branch": "codex/feat-70",
                        "base_branch": "staging",
                        "draft": true,
                        "issue": 70,
                        "author": "codex",
                        "url": "https://anvil.example/drover-ui/pulls/71",
                        "updated_at": 190
                    },
                    { "number": 72, "author": null, "updated_at": null }
                ]
            }]
        }"#,
    )
    .unwrap();
    let prs = &full_status.repos[0].external_prs;
    assert_eq!(prs.len(), 2);
    assert_eq!(prs[0].number, 71);
    assert!(prs[0].draft);
    assert_eq!(prs[0].issue, Some(70));
    assert_eq!(prs[0].author.as_deref(), Some("codex"));
    assert_eq!(prs[1].number, 72);
    assert!(!prs[1].draft);
    assert_eq!(prs[1].author, None);
    assert_eq!(prs[1].updated_at, None);

    let draft_entry: drover_client::QueueEntry =
        serde_json::from_str(r#"{"repo":"drover-ui","issue":70,"pr_number":71,"pr_draft":true}"#).unwrap();
    assert!(draft_entry.pr_draft);

    let draft_issue: drover_client::FleetIssue =
        serde_json::from_str(r#"{"repo":"drover-ui","number":70,"title":"t","pr_number":71,"pr_draft":true}"#).unwrap();
    assert!(draft_issue.pr_draft);
}

#[tokio::test]
async fn watch_board_refreshes_on_initial_connect_even_when_stream_is_silent() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.silent_all_streams.store(true, Ordering::SeqCst);
    let (store, mut rx, handle) = spawn_watch_board_task(&url, 50, None);

    let mut saw_live = false;
    let mut events_seen = 0_usize;
    let mut saw_fresh_snapshot = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = rx.recv().await {
            match sig {
                Signal::Conn(ConnectionState::Live) => saw_live = true,
                Signal::Event(_) => events_seen += 1,
                Signal::State(st) if !st.stale && !st.refresh_needed && st.snapshot.fetched_at >= 1_700_000_100 => {
                    saw_fresh_snapshot = true;
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("initial silent SSE stream must refresh board on Connecting -> Live");
    handle.abort();

    assert!(saw_live && saw_fresh_snapshot);
    assert_eq!(
        events_seen, 0,
        "initial snapshot refresh must not depend on receiving an SSE event"
    );
    let final_state = store.lock().clone();
    assert_eq!(final_state.connection, ConnectionState::Live);
    assert!(!final_state.stale && !final_state.refresh_needed);
    assert!(final_state.snapshot.fetched_at >= 1_700_000_100);
}

fn make_pausing_options_fn(
    done_hours: Arc<AtomicU64>,
    paused_tx: tokio::sync::oneshot::Sender<()>,
    resume_rx: std::sync::mpsc::Receiver<()>,
) -> impl Fn() -> WatchOptions + Send + Sync + 'static {
    let injected = Arc::new(AtomicBool::new(false));
    let paused_slot = Mutex::new(Some(paused_tx));
    let resume_slot = Mutex::new(Some(resume_rx));
    move || {
        let current = WatchOptions {
            done_hours: done_hours.load(Ordering::SeqCst),
            events_limit: 50,
        };
        if !injected.swap(true, Ordering::SeqCst) {
            if let Some(tx) = paused_slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            {
                tx.send(()).ok();
            }
            if let Some(rx) = resume_slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            {
                rx.recv_timeout(Duration::from_secs(15)).ok();
            }
        }
        current
    }
}

fn spawn_manual_lookback_refresh(
    store: Arc<BoardStore>,
    done_hours: Arc<AtomicU64>,
    sink: Arc<dyn StreamCallbacks>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let options = || WatchOptions {
            done_hours: done_hours.load(Ordering::SeqCst),
            events_limit: 50,
        };
        store.refresh(options, || true, &*sink).await.ok();
    })
}

async fn wait_for_done_hours_snapshot(rx: &mut mpsc::UnboundedReceiver<Signal>, expected_hours: u64) -> bool {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = rx.recv().await {
            if let Signal::State(st) = sig
                && st.snapshot.fetched_at >= 1_700_000_100
                && st.snapshot.done_hours == expected_hours
            {
                return true;
            }
        }
        false
    })
    .await
    .unwrap_or(false)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_refresh_and_lookback_change_do_not_discard_both_results() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.silent_all_streams.store(true, Ordering::SeqCst);
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let store = BoardStore::open(client.clone(), None);
    let done_hours = Arc::new(AtomicU64::new(24));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let sink: Arc<dyn StreamCallbacks> = Arc::new(ChannelSink(tx));

    let (paused_tx, paused_rx) = tokio::sync::oneshot::channel::<()>();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel::<()>();
    let opts_fn = make_pausing_options_fn(Arc::clone(&done_hours), paused_tx, resume_rx);
    let (watch_store, watch_sink) = (Arc::clone(&store), Arc::clone(&sink));
    let handle = tokio::spawn(async move { watch_store.watch(opts_fn, &*watch_sink).await });

    tokio::time::timeout(Duration::from_secs(15), paused_rx)
        .await
        .expect("stream refresh entered options()")
        .expect("paused signal");

    let (t2_started_tx, t2_started_rx) = tokio::sync::oneshot::channel();
    let (t2_release_tx, t2_release_rx) = tokio::sync::oneshot::channel();
    *mock_state.events_started.lock().await = Some(t2_started_tx);
    *mock_state.events_release.lock().await = Some(t2_release_rx);

    done_hours.store(168, Ordering::SeqCst);
    let t2 = spawn_manual_lookback_refresh(Arc::clone(&store), Arc::clone(&done_hours), Arc::clone(&sink));
    tokio::time::timeout(Duration::from_secs(15), t2_started_rx)
        .await
        .expect("168h refresh entered /api/v1/events")
        .expect("168h events signal");

    resume_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(15), async {
        while mock_state.events_hits.load(Ordering::SeqCst) < 2 {
            mock_state.events_hit_notify.notified().await;
        }
    })
    .await
    .expect("older stream refresh issued /api/v1/events while 168h refresh was paused");

    t2_release_tx.send(()).unwrap();
    t2.await.unwrap();
    assert!(
        wait_for_done_hours_snapshot(&mut rx, 168).await,
        "newer 168h refresh must be applied instead of discarding both concurrent refreshes"
    );
    handle.abort();

    let final_state = store.lock().clone();
    assert_eq!(final_state.snapshot.done_hours, 168);
    assert!(final_state.snapshot.fetched_at >= 1_700_000_100);
}

#[tokio::test]
async fn watch_board_with_discards_stale_refresh_when_events_limit_changes() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.empty_first_stream.store(true, Ordering::SeqCst);
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *mock_state.events_started.lock().await = Some(started_tx);
    *mock_state.events_release.lock().await = Some(release_rx);

    let mut cfg = ClientConfig::new(&url);
    cfg.retry_ms = 5_000;
    let client = DroverClient::new(cfg).unwrap();
    let store = BoardStore::open(client.clone(), None);
    let opts = Arc::new(Mutex::new(WatchOptions {
        done_hours: 24,
        events_limit: 50,
    }));
    let opts_reader = opts.clone();
    let (tx, mut rx) = mpsc::unbounded_channel();

    let watch_store = store.clone();
    let options = move || *opts_reader.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let handle = tokio::spawn(async move { watch_store.watch(options, &ChannelSink(tx)).await });

    let requested_limit = tokio::time::timeout(Duration::from_secs(15), started_rx)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(requested_limit, 50);

    opts.lock().unwrap().events_limit = 200;
    release_tx.send(()).unwrap();

    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(sig) = rx.recv().await {
            if let Signal::Conn(ConnectionState::Reconnecting) = sig {
                break;
            }
        }
    })
    .await
    .unwrap();
    handle.abort();

    let final_state = store.lock().clone();
    assert_eq!(
        final_state.snapshot.fetched_at, 0,
        "stale snapshot fetched with old events_limit must be discarded"
    );
    assert_eq!(final_state.snapshot.events, Vec::new());
}

struct DelayedFirstSink {
    first_paused: AtomicBool,
    first_entered: Arc<Notify>,
    release_first: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
    delivered: Mutex<Vec<i64>>,
}

impl StreamCallbacks for DelayedFirstSink {
    fn on_state(&self, state: BoardState) {
        if !self.first_paused.swap(true, Ordering::SeqCst) {
            self.first_entered.notify_one();
            if let Some(rx) = self
                .release_first
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take()
            {
                let _released = rx.recv_timeout(Duration::from_secs(15)).is_ok();
            }
        }
        self.delivered
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(state.snapshot.fetched_at);
    }

    fn on_connection(&self, _: ConnectionState) {}
    fn on_event(&self, _: SseEvent) {}
    fn on_end(&self, _: Option<ClientError>) {}
}

fn delayed_first_sink() -> (Arc<DelayedFirstSink>, Arc<Notify>, std::sync::mpsc::Sender<()>) {
    let first_entered = Arc::new(Notify::new());
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let sink = Arc::new(DelayedFirstSink {
        first_paused: AtomicBool::new(false),
        first_entered: first_entered.clone(),
        release_first: Mutex::new(Some(release_rx)),
        delivered: Mutex::new(Vec::new()),
    });
    (sink, first_entered, release_tx)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_refreshes_deliver_states_in_strict_reduction_order() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.board_tick.store(1, Ordering::SeqCst);
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let store = BoardStore::open(client.clone(), None);
    let (sink, first_entered, release_tx) = delayed_first_sink();

    let (s1, cb1) = (store.clone(), sink.clone());
    let t1 = tokio::spawn(async move { refresh_board(&s1, &*cb1).await });

    tokio::time::timeout(Duration::from_secs(15), first_entered.notified())
        .await
        .unwrap();

    let (t2_started_tx, t2_started_rx) = tokio::sync::oneshot::channel();
    *mock_state.events_started.lock().await = Some(t2_started_tx);
    mock_state.board_tick.store(2, Ordering::SeqCst);
    let (s2, cb2) = (store.clone(), sink.clone());
    let t2 = tokio::spawn(async move { refresh_board(&s2, &*cb2).await });
    tokio::time::timeout(Duration::from_secs(15), t2_started_rx)
        .await
        .unwrap()
        .unwrap();
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(
        sink.delivered.lock().unwrap().is_empty(),
        "refresh #2 must not overtake refresh #1 while refresh #1 is delivering on_state"
    );

    release_tx.send(()).unwrap();
    t1.await.unwrap();
    t2.await.unwrap();

    let delivered = sink.delivered.lock().unwrap().clone();
    let final_fetched = store.lock().snapshot.fetched_at;
    assert_eq!(
        delivered,
        vec![1_700_000_100, 1_700_000_200],
        "on_state notifications must never overtake each other out of lock order"
    );
    assert_eq!(delivered.last().copied(), Some(final_fetched));
}

struct ReenteringStateLockSink {
    store: Arc<BoardStore>,
    tx: mpsc::UnboundedSender<(Option<ConnectionState>, i64)>,
}

impl StreamCallbacks for ReenteringStateLockSink {
    fn on_state(&self, delivered: BoardState) {
        let locked = self.store.lock().clone();
        assert_eq!(locked.snapshot.fetched_at, delivered.snapshot.fetched_at);
        self.tx.send((None, locked.snapshot.fetched_at)).ok();
    }

    fn on_connection(&self, conn: ConnectionState) {
        let fetched_at = self.store.lock().snapshot.fetched_at;
        self.tx.send((Some(conn), fetched_at)).ok();
    }

    fn on_event(&self, _: SseEvent) {}
    fn on_end(&self, _: Option<ClientError>) {}
}

#[tokio::test]
async fn on_state_and_on_connection_can_lock_board_state_without_deadlock() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.board_tick.store(1, Ordering::SeqCst);
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let store = BoardStore::open(client.clone(), None);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let sink = ReenteringStateLockSink {
        store: Arc::clone(&store),
        tx,
    };

    tokio::time::timeout(Duration::from_secs(15), async {
        refresh_board(&store, &sink).await;
    })
    .await
    .expect("refresh must release BoardState lock before calling on_state");

    let mut saw_refresh = false;
    while let Ok((_, fetched_at)) = rx.try_recv() {
        if fetched_at == 1_700_000_100 {
            saw_refresh = true;
        }
    }
    assert!(saw_refresh, "expected on_state callback with tick=1 snapshot");

    let (watch_tx, mut watch_rx) = mpsc::unbounded_channel();
    let handle = tokio::spawn(watch_board(
        Arc::clone(&store),
        Arc::new(ReenteringStateLockSink {
            store: Arc::clone(&store),
            tx: watch_tx,
        }),
    ));
    let mut saw_live = false;
    let mut saw_state = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some((conn, fetched_at)) = watch_rx.recv().await {
            if conn == Some(ConnectionState::Live) {
                saw_live = true;
            }
            if conn.is_none() && fetched_at == 1_700_000_100 {
                saw_state = true;
            }
            if saw_live && saw_state {
                break;
            }
        }
    })
    .await
    .expect("watch_board callbacks must not deadlock when locking BoardState");
    handle.abort();
}

#[tokio::test]
async fn refresh_preserves_previous_setup_and_jobs_on_transient_error_while_updating_board() {
    let (url, mock_state) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let store = BoardStore::open(client.clone(), None);
    let (tx, _rx) = mpsc::unbounded_channel();
    let sink = ChannelSink(tx);

    refresh_board(&store, &sink).await;
    let snap0 = store.lock().snapshot.clone();
    assert_eq!(snap0.fetched_at, 1_700_000_000);
    assert!(snap0.setup.is_some() && snap0.setup_error.is_none());
    assert_eq!(snap0.jobs.as_deref().map(<[_]>::len), Some(1));
    assert!(snap0.jobs_error.is_none());

    mock_state.board_tick.store(1, Ordering::SeqCst);
    *mock_state.setup_status.lock().await = Some(StatusCode::INTERNAL_SERVER_ERROR);
    *mock_state.jobs_status.lock().await = Some(StatusCode::BAD_GATEWAY);

    let raw_snap = client.fetch_board_snapshot(24, 50).await.unwrap();
    assert_eq!(raw_snap.fetched_at, 1_700_000_100);
    assert!(raw_snap.setup.is_none() && raw_snap.setup_error.as_deref().is_some_and(|m| m.contains("500")));
    assert!(raw_snap.jobs.is_none() && raw_snap.jobs_error.as_deref().is_some_and(|m| m.contains("502")));

    refresh_board(&store, &sink).await;
    let (snap1, last_err1) = {
        let g = store.lock();
        (g.snapshot.clone(), g.last_error.clone())
    };
    assert_eq!(snap1.fetched_at, 1_700_000_100);
    assert!(snap1.setup.is_some() && snap1.setup_error.as_deref().is_some_and(|m| m.contains("500")));
    assert_eq!(snap1.jobs.as_deref().map(<[_]>::len), Some(1));
    assert!(snap1.jobs_error.as_deref().is_some_and(|m| m.contains("502")));
    assert!(last_err1.is_none());

    mock_state.board_tick.store(2, Ordering::SeqCst);
    *mock_state.setup_status.lock().await = None;
    *mock_state.jobs_status.lock().await = None;
    refresh_board(&store, &sink).await;
    let snap2 = store.lock().snapshot.clone();
    assert_eq!(snap2.fetched_at, 1_700_000_200);
    assert!(snap2.setup.is_some() && snap2.setup_error.is_none());
    assert_eq!(snap2.jobs.as_deref().map(<[_]>::len), Some(1));
    assert!(snap2.jobs_error.is_none());

    *mock_state.setup_status.lock().await = Some(StatusCode::NOT_FOUND);
    *mock_state.jobs_status.lock().await = Some(StatusCode::NOT_FOUND);
    refresh_board(&store, &sink).await;
    let snap3 = store.lock().snapshot.clone();
    assert!(snap3.setup.is_none() && snap3.setup_error.is_none());
    assert!(snap3.jobs.is_none() && snap3.jobs_error.is_none());
}

#[tokio::test]
async fn needs_you_and_pets_appear_with_a_newer_server_and_survive_its_faults() {
    let (url, mock_state) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let store = BoardStore::open(client, None);
    let (tx, _rx) = mpsc::unbounded_channel();
    let sink = ChannelSink(tx);
    refresh_board(&store, &sink).await;
    let old = store.lock().snapshot.clone();
    assert!(old.needs_you.is_none() && old.needs_you_error.is_none());
    assert!(old.pets.is_none() && old.pets_error.is_none());

    let needs = serde_json::json!({ "ok": false, "items": [{ "id": "ask:q1", "kind": "ask", "repo": "atlas" }] });
    let pets = serde_json::json!({ "pets": [], "agents": {}, "default": "horse" });
    *mock_state.needs_you.lock().await = Some((StatusCode::OK, needs));
    *mock_state.pets.lock().await = Some((StatusCode::OK, pets));
    refresh_board(&store, &sink).await;
    let new = store.lock().snapshot.clone();
    assert_eq!(new.needs_you.as_ref().map(|needs| needs.items.len()), Some(1));
    assert_eq!(new.pets.as_ref().map(|pets| pets.default.as_str()), Some("horse"));

    let fault = Some((StatusCode::BAD_GATEWAY, serde_json::json!({ "error": "busy" })));
    (*mock_state.needs_you.lock().await).clone_from(&fault);
    *mock_state.pets.lock().await = fault;
    refresh_board(&store, &sink).await;
    let kept = store.lock().snapshot.clone();
    assert_eq!((&kept.needs_you, &kept.pets), (&new.needs_you, &new.pets));
    assert!(kept.needs_you_error.is_some() && kept.pets_error.is_some());
}

#[tokio::test]
async fn pet_sheets_load_only_from_this_server_and_may_be_large() {
    let (url, mock_state) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let nine_mib = 9 << 20;
    mock_state.sheet_bytes.store(nine_mib, Ordering::SeqCst);
    let sheet = client.pet_sheet("/api/v1/pets/drop/sheet?v=0a1b").await.unwrap();
    assert_eq!(sheet.len(), nine_mib);
    client.pet_sheet("/api/v1/pets/drop/sheet").await.unwrap();
    assert_eq!(*mock_state.sheet_versions.lock().await, [Some("0a1b".to_owned()), None]);
    for elsewhere in [
        "https://example.com/api/v1/pets/drop/sheet",
        "/api/v1/pets/../status",
        "/api/v1/pets/../sheet",
        "/api/v1/pets/a/b/sheet",
        "/api/v1/status",
        "",
    ] {
        assert!(
            matches!(client.pet_sheet(elsewhere).await, Err(ClientError::BadUrl { .. })),
            "{elsewhere}"
        );
    }
    mock_state.sheet_bytes.store((16 << 20) + 1, Ordering::SeqCst);
    assert!(client.pet_sheet("/api/v1/pets/drop/sheet").await.is_err());
}

#[tokio::test]
async fn jobs_endpoint_rejects_object_without_jobs_key_and_preserves_prior_jobs() {
    let (url, mock_state) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let store = BoardStore::open(client.clone(), None);
    let (tx, _rx) = mpsc::unbounded_channel();
    let sink = ChannelSink(tx);

    *mock_state.jobs_body.lock().await = Some(serde_json::json!([
        { "repo": "drover-ui", "job": "perf", "enabled": true, "interval_secs": 3600, "status": "ok" }
    ]));
    refresh_board(&store, &sink).await;
    assert_eq!(store.lock().snapshot.jobs.as_deref().map(<[_]>::len), Some(1));
    assert!(store.lock().snapshot.jobs_error.is_none());

    for malformed in [serde_json::json!({}), serde_json::json!({ "error": "bad gateway" })] {
        *mock_state.jobs_body.lock().await = Some(malformed);
        assert!(
            matches!(client.jobs(None).await, Err(ClientError::Decode { .. })),
            "expected Decode error for object missing `jobs` key"
        );
        refresh_board(&store, &sink).await;
        let snap = store.lock().snapshot.clone();
        assert_eq!(
            snap.jobs.as_deref().map(<[_]>::len),
            Some(1),
            "prior jobs must be preserved when /jobs returns a malformed object"
        );
        assert!(snap.jobs_error.is_some(), "malformed /jobs object must set jobs_error");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_refreshes_commit_offline_cache_in_delivery_order() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.board_tick.store(1, Ordering::SeqCst);
    let cache_dir = std::env::temp_dir().join(format!("drover-client-cache-order-{}", std::process::id()));
    let cache = SnapshotCache::new(cache_dir.join("snapshot.json"));
    let scope = CacheScope::new(&url, None);
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let store = BoardStore::open(client.clone(), Some(cache.clone()));
    let (sink, first_entered, release_tx) = delayed_first_sink();

    let (s1, cb1) = (store.clone(), sink.clone());
    let t1 = tokio::spawn(async move { refresh_board(&s1, &*cb1).await });
    tokio::time::timeout(Duration::from_secs(15), first_entered.notified())
        .await
        .unwrap();
    assert_eq!(cache.load(&scope).unwrap().map(|s| s.fetched_at), Some(1_700_000_100));

    mock_state.board_tick.store(2, Ordering::SeqCst);
    let (s2, cb2) = (store.clone(), sink.clone());
    let t2 = tokio::spawn(async move { refresh_board(&s2, &*cb2).await });
    tokio::time::timeout(Duration::from_secs(15), async {
        while store.lock().snapshot.fetched_at != 1_700_000_200 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let early_commit = tokio::time::timeout(Duration::from_millis(80), async {
        while cache.load(&scope).unwrap().map(|s| s.fetched_at) != Some(1_700_000_200) {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(
        early_commit.is_err(),
        "refresh #2 must not commit its cache snapshot before refresh #1 releases its delivery turn"
    );
    assert_eq!(cache.load(&scope).unwrap().map(|s| s.fetched_at), Some(1_700_000_100));

    release_tx.send(()).unwrap();
    t1.await.unwrap();
    t2.await.unwrap();
    assert_eq!(cache.load(&scope).unwrap().map(|s| s.fetched_at), Some(1_700_000_200));
    assert_eq!(
        sink.delivered.lock().unwrap().clone(),
        vec![1_700_000_100, 1_700_000_200]
    );
    std::fs::remove_dir_all(&cache_dir).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn board_refresh_reserves_setup_seq_when_setup_request_is_issued() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.board_tick.store(1, Ordering::SeqCst);
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let store = BoardStore::open(client.clone(), None);
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel();
    *mock_state.events_started.lock().await = Some(started_tx);
    *mock_state.events_release.lock().await = Some(release_rx);
    let (tx, _rx) = mpsc::unbounded_channel();
    let sink = Arc::new(ChannelSink(tx));

    let (s, cb) = (store.clone(), sink.clone());
    let refresh = tokio::spawn(async move { refresh_board(&s, &*cb).await });
    tokio::time::timeout(Duration::from_secs(15), started_rx)
        .await
        .unwrap()
        .unwrap();

    let standalone_seq = store.setup_clock.begin();
    {
        let mut guard = store.lock();
        assert!(store.setup_clock.try_commit(standalone_seq));
        guard.snapshot.setup = Some(SetupSnapshot::default());
    }

    release_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(15), refresh)
        .await
        .unwrap()
        .unwrap();
    let setup = store.lock().snapshot.setup.clone().unwrap();
    assert_eq!(
        setup.repos.first().and_then(|r| r.scanned_at),
        Some(1_700_000_000),
        "setup issued after an intervening standalone refresh must win over it"
    );
}

fn spawn_cached_refresh(store: &Arc<BoardStore>, sink: &Arc<DelayedFirstSink>) -> tokio::task::JoinHandle<()> {
    let (store, sink) = (store.clone(), sink.clone());
    tokio::spawn(async move { refresh_board(&store, &*sink).await })
}

async fn wait_for_state(store: &BoardStore, ready: impl Fn(&BoardState) -> bool) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while !ready(&store.lock()) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

struct WaitingSecondRefresh {
    mock_state: Arc<mock::MockState>,
    cache_dir: std::path::PathBuf,
    cache: SnapshotCache,
    scope: CacheScope,
    client: DroverClient,
    store: Arc<BoardStore>,
    sink: Arc<DelayedFirstSink>,
    release_tx: std::sync::mpsc::Sender<()>,
    refreshes: Vec<tokio::task::JoinHandle<()>>,
}

impl WaitingSecondRefresh {
    async fn start(tag: &str) -> Self {
        let (url, mock_state) = mock::start_mock().await;
        mock_state.board_tick.store(1, Ordering::SeqCst);
        let cache_dir = std::env::temp_dir().join(format!("drover-client-cache-{tag}-{}", std::process::id()));
        let cache = SnapshotCache::new(cache_dir.join("snapshot.json"));
        let scope = CacheScope::new(&url, None);
        let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
        let store = BoardStore::open(client.clone(), Some(cache.clone()));
        let (sink, first_entered, release_tx) = delayed_first_sink();
        let first = spawn_cached_refresh(&store, &sink);
        tokio::time::timeout(Duration::from_secs(15), first_entered.notified())
            .await
            .unwrap();
        mock_state.board_tick.store(2, Ordering::SeqCst);
        let second = spawn_cached_refresh(&store, &sink);
        wait_for_state(&store, |s| s.snapshot.fetched_at == 1_700_000_200).await;
        Self {
            mock_state,
            cache_dir,
            cache,
            scope,
            client,
            store,
            sink,
            release_tx,
            refreshes: vec![first, second],
        }
    }

    async fn release_and_cached_fetched_at(self) -> Option<i64> {
        self.release_tx.send(()).unwrap();
        for refresh in self.refreshes {
            refresh.await.unwrap();
        }
        let cached = self.cache.load(&self.scope).unwrap().map(|s| s.fetched_at);
        std::fs::remove_dir_all(&self.cache_dir).ok();
        cached
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_later_refresh_keeps_waiting_successful_snapshot_in_offline_cache() {
    let mut run = WaitingSecondRefresh::start("failed-later").await;
    run.mock_state.status_failures_remaining.store(1, Ordering::SeqCst);
    run.refreshes.push(spawn_cached_refresh(&run.store, &run.sink));
    wait_for_state(&run.store, |s| s.last_error.is_some()).await;
    assert_eq!(
        run.release_and_cached_fetched_at().await,
        Some(1_700_000_200),
        "a failed newer refresh must not stop the latest successful snapshot from reaching the offline cache"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn invalidated_refresh_skips_offline_cache_write_after_waiting_its_turn() {
    let run = WaitingSecondRefresh::start("invalidated").await;
    run.client.invalidate_refreshes();
    assert_eq!(
        run.release_and_cached_fetched_at().await,
        Some(1_700_000_100),
        "a refresh invalidated while waiting for its delivery turn must not write the offline cache"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn waiting_live_refresh_keeps_newer_manual_commit_in_offline_cache() {
    let run = WaitingSecondRefresh::start("manual-commit").await;
    run.mock_state.board_tick.store(3, Ordering::SeqCst);
    let refresh = run.store.begin_refresh();
    let snapshot = run
        .client
        .fetch_board_snapshot(WatchOptions::default().done_hours, WatchOptions::default().events_limit)
        .await
        .unwrap();
    let save = |snap: &_| run.store.persist(&refresh, snap, || true);
    let (applied, next) = run.store.commit(&refresh, &snapshot, save);
    assert!(applied);
    assert_eq!(next.snapshot.fetched_at, 1_700_000_300);
    assert_eq!(
        run.release_and_cached_fetched_at().await,
        Some(1_700_000_300),
        "an older live refresh waiting for its delivery turn must not overwrite a newer manual commit in the offline cache"
    );
}
