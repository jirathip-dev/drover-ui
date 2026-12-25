#![allow(clippy::unwrap_used, reason = "integration test helpers fail tests loudly")]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use axum::{Json, Router};
use drover_ffi::push::{
    FfiActivityToken, FfiApnsEnv, FfiApnsRegistration, FfiDeepLink, FfiFleetCounters, apns_env, clear_fleet_snapshot,
    fleet_glance, fleet_needs_owner, fleet_watch_glance, parse_deep_link, parse_push_alert, push_status,
    record_fleet_push,
};
use drover_ffi::{DroverFfiClient, FfiError, FfiServerConfig};
use serde_json::{Value, json};
use tokio::net::TcpListener;

async fn echo(method: Method, body: String) -> (StatusCode, Json<Value>) {
    let sent: Value = serde_json::from_str(&body).unwrap();
    let field = |key: &str| sent.get(key).and_then(Value::as_str).unwrap_or_default();
    let known = matches!(field("token"), "" | "00ff");
    let reply = match (method, known) {
        (Method::POST, true) => json!({ "registered": true, "enabled": field("env") == "production" }),
        (Method::POST, false) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "bad token" }))),
        _ => json!({ "removed": field("kind") != "start" && field("device_id") == "phone" }),
    };
    (StatusCode::OK, Json(reply))
}

async fn client() -> Arc<DroverFfiClient> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, Router::new().fallback(echo)).await.ok() });
    DroverFfiClient::new(FfiServerConfig {
        base_url,
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 5,
        cache_path: None,
    })
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn token_bytes_cross_the_bridge_and_answers_come_back_typed() {
    let client = client().await;
    let (token, device) = (vec![0, 255], "phone".to_owned());
    let reply = |enabled| {
        Ok(FfiApnsRegistration {
            registered: true,
            enabled,
        })
    };
    let register = |env| client.register_apns(token.clone(), env, device.clone());
    assert_eq!(register(FfiApnsEnv::Production).await, reply(true));
    assert_eq!(register(FfiApnsEnv::Sandbox).await, reply(false));
    let start = Some(FfiActivityToken::Start);
    let activity =
        client.register_apns_activity(token, FfiApnsEnv::Production, device.clone(), FfiActivityToken::Start);
    assert_eq!(activity.await, reply(true));
    let refused = client.register_apns(vec![1], FfiApnsEnv::Sandbox, device.clone()).await;
    assert!(
        matches!(refused, Err(FfiError::Http { status: 400, .. })),
        "{refused:?}"
    );
    assert_eq!(client.unregister_apns(device.clone()).await, Ok(true));
    assert_eq!(client.unregister_apns("other".to_owned()).await, Ok(false));
    assert_eq!(client.unregister_apns_activity(device.clone(), None).await, Ok(true));
    assert_eq!(client.unregister_apns_activity(device, start).await, Ok(false));
}

#[tokio::test(flavor = "multi_thread")]
async fn widgets_read_back_what_the_app_shared() {
    let dir = std::env::temp_dir().join(format!("drover-ffi-fleet-{}", std::process::id()));
    let path = dir.join("fleet.json").display().to_string();
    let client = client().await;
    let unloaded = client.publish_fleet(Some(path.clone()), 100).await.unwrap();
    assert_eq!((unloaded.glance, unloaded.changed), (None, false));
    assert_eq!(fleet_glance(&path, 100), None);

    let counters = FfiFleetCounters {
        open_asks: 1,
        active_lanes: 2,
        ..FfiFleetCounters::default()
    };
    assert_eq!(record_fleet_push(&path, counters, 100), Ok(true));
    let shared = fleet_glance(&path, 200).unwrap();
    assert_eq!(
        (shared.counters, shared.updated_at, shared.stale),
        (counters, 100, false)
    );
    assert!(fleet_glance(&path, 100_000).unwrap().stale);
    assert_eq!((shared.needs, shared.more, shared.age.as_str()), (1, 2, "1m"));
    let drawn = fleet_watch_glance(None, counters, 100);
    assert_eq!((&drawn.headline, drawn.needs), (&shared.headline, shared.needs));
    assert_eq!((drawn.updated_at, drawn.stale, drawn.counters), (100, false, counters));
    let kept = client.publish_fleet(Some(path.clone()), 200).await.unwrap();
    assert_eq!((kept.glance, kept.changed), (Some(shared), false));

    assert!(fleet_needs_owner(counters) && !fleet_needs_owner(FfiFleetCounters::default()));
    assert_eq!(clear_fleet_snapshot(&path), Ok(()));
    assert_eq!(fleet_glance(&path, 200), None);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn links_alerts_and_status_are_decided_in_rust() {
    let ask = FfiDeepLink::Ask { id: "q1".into() };
    assert_eq!(parse_deep_link("drover://asks/q1"), Some(ask.clone()));
    assert_eq!(parse_deep_link("https://example.com"), None);
    let alert = parse_push_alert(r#"{"kind":"ask","ask_id":"q1","url":"drover://asks/q1"}"#).unwrap();
    assert_eq!((alert.link, alert.shown_in_app), (ask, true));
    assert_eq!(parse_push_alert("{}"), None);
    let debug = b"<key>aps-environment</key><string>development</string>".to_vec();
    assert_eq!(apns_env(Some(debug)), FfiApnsEnv::Sandbox);
    assert_eq!(apns_env(None), FfiApnsEnv::Production);
    let reply = FfiApnsRegistration {
        registered: true,
        enabled: true,
    };
    assert!(push_status(true, true, true, None, Some(reply), None).on);
    let refused = push_status(true, true, true, Some("denied".into()), Some(reply), None);
    assert_eq!(
        (refused.on, refused.note.as_str()),
        (false, "Apple refused this device: denied")
    );
    let offline = FfiError::Network {
        message: "x".into(),
        offline: true,
    };
    assert!(!push_status(true, true, true, None, Some(reply), Some(offline)).on);
}
