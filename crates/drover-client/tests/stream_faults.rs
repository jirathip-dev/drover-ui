use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use axum::response::sse::Event;
use drover_client::{
    BoardState, BoardStore, ClientConfig, ConnectionState, DroverClient, MIN_RETRY_MS, SseEvent, WatchOptions,
};
use tokio::sync::mpsc;

use crate::{ChannelSink, Signal, mock, watch_board};

pub(crate) async fn next_signal(rx: &mut mpsc::UnboundedReceiver<Signal>) -> Option<Signal> {
    let signal = rx.recv().await;
    if matches!(signal, Some(Signal::Conn(ConnectionState::Reconnecting))) {
        tokio::task::yield_now().await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_millis(MIN_RETRY_MS)).await;
        tokio::time::resume();
    }
    signal
}

fn spawn_watch(
    client: &DroverClient,
    state: BoardState,
) -> (mpsc::UnboundedReceiver<Signal>, tokio::task::JoinHandle<()>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let store = BoardStore::open(client.clone(), None);
    *store.lock() = state;
    let handle = tokio::spawn(watch_board(store, Arc::new(ChannelSink(tx))));
    (rx, handle)
}

fn client_with_retry(url: &str, retry_ms: u64) -> DroverClient {
    let mut cfg = ClientConfig::new(url);
    cfg.retry_ms = retry_ms;
    DroverClient::new(cfg).unwrap()
}

async fn wait_for_hits(hits: &AtomicUsize, wanted: usize) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while hits.load(Ordering::SeqCst) < wanted {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn first_connect_never_resumes_a_cached_event_id() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.keepalive_only.store(true, Ordering::SeqCst);
    let warm = BoardState {
        last_event_id: Some("41".into()),
        ..BoardState::default()
    };
    let (_rx, handle) = spawn_watch(&client_with_retry(&url, 100), warm);
    wait_for_hits(&mock_state.stream_hits, 1).await;
    handle.abort();
    assert_eq!(*mock_state.last_event_ids.lock().await, [None]);
}

#[tokio::test]
async fn reconnects_without_an_event_id_send_no_resume_header() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.empty_first_stream.store(true, Ordering::SeqCst);
    mock_state.silent_after_first_stream.store(true, Ordering::SeqCst);
    let (mut rx, handle) = spawn_watch(&client_with_retry(&url, 100), BoardState::default());
    let reconnects = async {
        while mock_state.stream_hits.load(Ordering::SeqCst) < 2 {
            next_signal(&mut rx).await.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(10), reconnects).await.unwrap();
    handle.abort();
    assert_eq!(*mock_state.last_event_ids.lock().await, [None, None]);
}

#[tokio::test]
async fn events_after_an_update_refresh_stay_on_the_same_connection() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.manual_sse.store(true, Ordering::SeqCst);
    let (mut rx, handle) = spawn_watch(&client_with_retry(&url, 100), BoardState::default());
    wait_for_hits(&mock_state.stream_hits, 1).await;
    let tx = mock_state.sse_senders.lock().await[0].clone();
    tx.send(Ok(Event::default().id("u1").event("update").data("changed")))
        .unwrap();
    tx.send(Ok(Event::default().id("o2").event("note").data("hello")))
        .unwrap();
    let (mut saw_note, mut saw_note_state) = (false, false);
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(sig) = rx.recv().await {
            match sig {
                Signal::Event(SseEvent::Other { id, .. }) if id == "o2" => saw_note = true,
                Signal::State(st) if st.last_event_id.as_deref() == Some("o2") => saw_note_state = true,
                _ => {}
            }
            if saw_note && saw_note_state {
                break;
            }
        }
    })
    .await
    .unwrap();
    handle.abort();
    assert_eq!(mock_state.stream_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn token_rotation_interrupts_the_reconnect_backoff() {
    let (url, mock_state) = mock::start_mock().await;
    *mock_state.stream_status.lock().await = Some(StatusCode::SERVICE_UNAVAILABLE);
    let client = client_with_retry(&url, 60_000);
    let (mut rx, handle) = spawn_watch(&client, BoardState::default());
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(sig) = rx.recv().await {
            if matches!(sig, Signal::Conn(ConnectionState::Reconnecting)) {
                break;
            }
        }
    })
    .await
    .unwrap();
    client.set_bearer_token(Some("rotated".into()));
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("a token change must end the backoff sleep")
        .unwrap();
}

async fn guarded_refresh(url: &str, extra_guard: bool, options_drift: bool) -> i64 {
    let store = BoardStore::open(client_with_retry(url, 100), None);
    let calls = AtomicUsize::new(0);
    let options = || {
        let call = calls.fetch_add(1, Ordering::SeqCst);
        WatchOptions {
            done_hours: if options_drift && call > 0 { 48 } else { 24 },
            ..WatchOptions::default()
        }
    };
    let (tx, _rx) = mpsc::unbounded_channel();
    store.refresh(options, || extra_guard, &ChannelSink(tx)).await.ok();
    store.lock().snapshot.fetched_at
}

#[tokio::test]
async fn clocked_refreshes_apply_only_when_every_guard_still_holds() {
    let (url, _) = mock::start_mock().await;
    assert_eq!(guarded_refresh(&url, true, false).await, 1_700_000_000);
    assert_eq!(guarded_refresh(&url, false, false).await, 0);
    assert_eq!(guarded_refresh(&url, true, true).await, 0);
}
