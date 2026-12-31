use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::header::{CONTENT_LENGTH, CONTENT_TYPE};
use axum::response::Response;
use axum::routing::get;
use drover_client::{ClientConfig, ClientError, DroverClient, EventsQuery, OpsRepoRequest};
use futures_util::stream;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::mock;

#[tokio::test]
async fn auxiliary_endpoints_return_the_server_payload() {
    let (url, _) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    assert_eq!(client.stats().await.unwrap().merged_7d, 12);
    assert_eq!(
        client.mark_pr_ready("drover-ui", 61).await.unwrap(),
        json!({ "ok": true, "repo": "drover-ui", "number": 61 })
    );
    assert_eq!(client.push_key().await.unwrap(), json!({ "key": "vapid-pub" }));
    let sub = json!({ "endpoint": "https://push.example/1" });
    assert_eq!(
        client.push_subscription(&sub, false).await.unwrap(),
        json!({ "subscribed": true })
    );
    assert_eq!(
        client.push_subscription(&sub, true).await.unwrap(),
        json!({ "subscribed": false })
    );
    let req = OpsRepoRequest::default();
    assert_eq!(client.ops_housekeep().await.unwrap(), json!({ "op": "housekeep" }));
    assert_eq!(
        client.ops_mirror_sync(&req).await.unwrap(),
        json!({ "op": "mirror-sync" })
    );
    assert_eq!(
        client.ops_mirror_watch(&req).await.unwrap(),
        json!({ "op": "mirror-watch" })
    );
    assert_eq!(client.ops_jobs_run(&req).await.unwrap(), json!({ "op": "jobs-run" }));
}

#[tokio::test]
async fn events_send_a_kind_filter_only_when_kinds_are_given() {
    let (url, mock_state) = mock::start_mock().await;
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    client.events(&EventsQuery::default()).await.unwrap();
    let kinds = vec!["merged".to_owned(), "verdict".to_owned()];
    client
        .events(&EventsQuery {
            kinds,
            ..EventsQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(
        *mock_state.event_kinds.lock().await,
        [None, Some("merged,verdict".to_owned())]
    );
}

#[tokio::test]
async fn stale_closed_epics_fall_back_to_the_last_good_list_when_refetch_fails() {
    let (url, mock_state) = mock::start_mock().await;
    mock_state.epic_issues.store(true, Ordering::SeqCst);
    mock_state.preserve_board_tick.store(true, Ordering::SeqCst);
    let client = DroverClient::new(ClientConfig::new(&url)).unwrap();
    let first = client.fetch_board_snapshot(24, 10).await.unwrap();
    assert_eq!(
        first.closed_epic_issues.iter().map(|i| i.number).collect::<Vec<_>>(),
        [40]
    );
    mock_state.board_tick.store(1, Ordering::SeqCst);
    mock_state.closed_issues_fail.store(true, Ordering::SeqCst);
    let stale = client.fetch_board_snapshot(24, 10).await.unwrap();
    assert_eq!(mock_state.closed_issue_hits.load(Ordering::SeqCst), 2);
    assert_eq!(stale.closed_epic_issues, first.closed_epic_issues);
}

fn health_body(len: usize) -> String {
    let shell = r#"{"ok":true,"version":"","sha":"x"}"#;
    let pad = "v".repeat(len.saturating_sub(shell.len()));
    format!(r#"{{"ok":true,"version":"{pad}","sha":"x"}}"#)
}

fn chunked(body: String) -> Response {
    let chunks = stream::iter([Ok::<Bytes, Infallible>(Bytes::from(body))]);
    Response::builder()
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from_stream(chunks))
        .unwrap()
}

async fn serve_health(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    format!("http://{addr}")
}

fn sized_client(url: &str, cap: usize) -> DroverClient {
    let mut config = ClientConfig::new(url);
    config.timeout_secs = 3;
    DroverClient::new(config).unwrap().with_max_body(cap)
}

fn is_overflow(err: &ClientError) -> bool {
    matches!(err, ClientError::Decode { message } if message.contains("exceeds"))
}

#[tokio::test]
async fn bodies_exactly_at_the_cap_are_accepted_with_or_without_a_length() {
    let cap = 128;
    let app = Router::new()
        .route("/api/v1/health", get(move || async move { health_body(cap) }))
        .route("/api/v1/stats", get(move || async move { chunked(health_body(cap)) }));
    let url = serve_health(app).await;
    let client = sized_client(&url, cap);
    assert_eq!(health_body(cap).len(), cap);
    assert!(client.health().await.unwrap().ok);
    if let Err(streamed) = client.stats().await {
        assert!(!is_overflow(&streamed), "{streamed:?}");
    }
}

#[tokio::test]
async fn bodies_over_the_cap_are_refused_before_decoding() {
    let cap = 128;
    let app = Router::new()
        .route(
            "/api/v1/health",
            get(move || async move { chunked(health_body(cap + 40)) }),
        )
        .route(
            "/api/v1/stats",
            get(move || async move {
                Response::builder()
                    .header(CONTENT_LENGTH, cap + 1)
                    .body(Body::from_stream(stream::pending::<Result<Bytes, Infallible>>()))
                    .unwrap()
            }),
        );
    let url = serve_health(app).await;
    let client = sized_client(&url, cap);
    let chunk_overflow = client.health().await.unwrap_err();
    assert!(is_overflow(&chunk_overflow), "{chunk_overflow:?}");
    let declared_overflow = client.stats().await.unwrap_err();
    assert!(is_overflow(&declared_overflow), "{declared_overflow:?}");
}

async fn serve_cut_off(cut_replies: usize, sent: usize) -> (DroverClient, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let served = Arc::clone(&hits);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let read = socket.read(&mut [0; 4096]).await.unwrap_or_default();
            assert!(read > 0);
            let body = health_body(64);
            let reply = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{body}", body.len());
            let cut = served.fetch_add(1, Ordering::SeqCst) < cut_replies;
            let end = if cut { sent } else { reply.len() };
            socket.write_all(&reply.as_bytes()[..end]).await.ok();
            socket.shutdown().await.ok();
        }
    });
    (sized_client(&format!("http://{addr}"), 4096), hits)
}

const MID_BODY: usize = 50;

#[tokio::test]
async fn a_get_cut_off_before_or_during_the_reply_succeeds_after_one_retry() {
    for sent in [0, MID_BODY] {
        let (client, hits) = serve_cut_off(1, sent).await;
        assert!(client.health().await.unwrap().ok);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }
}

#[tokio::test]
async fn a_get_cut_off_twice_fails_with_the_root_cause() {
    let (client, hits) = serve_cut_off(usize::MAX, MID_BODY).await;
    let err = client.health().await.unwrap_err();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert!(matches!(err, ClientError::Network { offline: false, .. }), "{err:?}");
    let text = err.to_string();
    let cause = text.strip_prefix("error decoding response body: ").unwrap_or_default();
    assert!(cause.contains("end of file"), "{text}");
}

#[tokio::test]
async fn a_post_cut_off_before_or_during_the_reply_is_never_resent() {
    for sent in [0, MID_BODY] {
        let (client, hits) = serve_cut_off(1, sent).await;
        let err = client.ops_housekeep().await.unwrap_err();
        assert!(matches!(err, ClientError::Network { .. }), "{err:?}");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn a_get_that_times_out_is_not_retried() {
    let hits = Arc::new(AtomicUsize::new(0));
    let served = Arc::clone(&hits);
    let stall = get(move || async move {
        served.fetch_add(1, Ordering::SeqCst);
        tokio::time::pause();
        tokio::time::advance(Duration::from_millis(990)).await;
        tokio::time::resume();
        std::future::pending::<Response>().await
    });
    let url = serve_health(Router::new().route("/api/v1/health", stall)).await;
    let mut config = ClientConfig::new(url);
    config.timeout_secs = 1;
    let err = DroverClient::new(config).unwrap().health().await.unwrap_err();
    assert!(matches!(err, ClientError::Network { .. }), "{err:?}");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
}

async fn serve_one_cut(cut: Arc<AtomicUsize>) -> (DroverClient, Arc<AtomicUsize>, usize) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let served = Arc::clone(&hits);
    let body = health_body(40);
    let head = format!("HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}", body.len());
    let reply = format!("{head}\r\n\r\n{body}");
    let whole = reply.len();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            assert!(socket.read(&mut [0; 4096]).await.unwrap_or_default() > 0);
            served.fetch_add(1, Ordering::SeqCst);
            let end = cut.swap(whole, Ordering::SeqCst);
            socket.write_all(&reply.as_bytes()[..end]).await.ok();
            socket.shutdown().await.ok();
        }
    });
    (sized_client(&format!("http://{addr}"), 4096), hits, whole)
}

#[tokio::test]
async fn bug_121_one_drop_at_any_byte_is_retried_for_a_get_and_never_for_a_post() {
    let cut = Arc::new(AtomicUsize::new(0));
    let (client, hits, whole) = serve_one_cut(Arc::clone(&cut)).await;
    for sent in 0..=whole {
        let dropped = sent < whole;
        cut.store(sent, Ordering::SeqCst);
        hits.store(0, Ordering::SeqCst);
        let health = client.health().await;
        assert!(health.as_ref().is_ok_and(|health| health.ok), "{sent}: {health:?}");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            if dropped { 2 } else { 1 },
            "GET cut at {sent}"
        );

        cut.store(sent, Ordering::SeqCst);
        hits.store(0, Ordering::SeqCst);
        let posted = client.ops_housekeep().await;
        if dropped {
            let lost = matches!(posted, Err(ClientError::Network { offline: false, .. }));
            assert!(lost, "{sent}: {posted:?}");
        } else {
            assert_eq!(
                posted.unwrap(),
                serde_json::from_str::<Value>(&health_body(40)).unwrap()
            );
        }
        assert_eq!(hits.load(Ordering::SeqCst), 1, "POST cut at {sent}");
    }
}
