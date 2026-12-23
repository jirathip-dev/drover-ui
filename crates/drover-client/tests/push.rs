use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::{Json, Router};
use drover_client::{ActivityToken, ApnsEnv, ApnsRegistration, ClientConfig, ClientError, DroverClient};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::Mutex;

#[derive(Clone)]
struct Relay {
    answer: (StatusCode, Value),
    seen: Arc<Mutex<Vec<(String, Value)>>>,
}

async fn answer(State(relay): State<Relay>, request: Request) -> (StatusCode, Json<Value>) {
    let line = format!("{} {}", request.method(), request.uri().path());
    let body = axum::body::to_bytes(request.into_body(), 4096).await.unwrap();
    relay
        .seen
        .lock()
        .await
        .push((line, serde_json::from_slice(&body).unwrap()));
    (relay.answer.0, Json(relay.answer.1))
}

async fn relay(status: StatusCode, body: Value) -> (DroverClient, Relay) {
    let relay = Relay {
        answer: (status, body),
        seen: Arc::default(),
    };
    let app = Router::new().fallback(answer).with_state(relay.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    (DroverClient::new(ClientConfig::new(url)).unwrap(), relay)
}

#[tokio::test]
async fn registrations_send_what_the_server_documents() {
    let (client, relay) = relay(StatusCode::OK, json!({ "registered": true, "enabled": true })).await;
    let running = ActivityToken::Update {
        activity_id: "A1".into(),
        pinned: true,
    };
    let accepted = ApnsRegistration {
        registered: true,
        enabled: true,
    };
    let alert = client.register_apns("ab", ApnsEnv::Production, "phone").await;
    let start = client
        .register_apns_activity("cd", ApnsEnv::Sandbox, "phone", &ActivityToken::Start)
        .await;
    let update = client
        .register_apns_activity("ef", ApnsEnv::Sandbox, "phone", &running)
        .await;
    assert_eq!((alert, start, update), (Ok(accepted), Ok(accepted), Ok(accepted)));
    let activity = "POST /api/v1/push/apns/activity".to_owned();
    assert_eq!(
        *relay.seen.lock().await,
        [
            (
                "POST /api/v1/push/apns".to_owned(),
                json!({ "token": "ab", "env": "production", "device_id": "phone" })
            ),
            (
                activity.clone(),
                json!({ "token": "cd", "env": "sandbox", "device_id": "phone", "kind": "start" })
            ),
            (
                activity,
                json!({ "token": "ef", "env": "sandbox", "device_id": "phone", "kind": "update", "activity_id": "A1", "pinned": true })
            ),
        ]
    );
}

#[tokio::test]
async fn removals_name_the_device_and_only_what_should_go() {
    let (client, relay) = relay(StatusCode::OK, json!({ "removed": true })).await;
    let running = ActivityToken::Update {
        activity_id: "A1".into(),
        pinned: false,
    };
    assert_eq!(client.unregister_apns("phone").await, Ok(true));
    for scope in [None, Some(&ActivityToken::Start), Some(&running)] {
        assert_eq!(client.unregister_apns_activity("phone", scope).await, Ok(true));
    }
    let activity = "DELETE /api/v1/push/apns/activity".to_owned();
    assert_eq!(
        *relay.seen.lock().await,
        [
            ("DELETE /api/v1/push/apns".to_owned(), json!({ "device_id": "phone" })),
            (activity.clone(), json!({ "device_id": "phone" })),
            (activity.clone(), json!({ "device_id": "phone", "kind": "start" })),
            (
                activity,
                json!({ "device_id": "phone", "kind": "update", "activity_id": "A1" })
            ),
        ]
    );
}

#[tokio::test]
async fn silence_and_refusals_never_read_as_enabled() {
    let (quiet, _) = relay(StatusCode::OK, json!({})).await;
    assert_eq!(
        quiet.register_apns("ab", ApnsEnv::Sandbox, "phone").await,
        Ok(ApnsRegistration::default())
    );
    assert_eq!(quiet.unregister_apns("phone").await, Ok(false));

    let (refusing, _) = relay(
        StatusCode::BAD_REQUEST,
        json!({ "error": "token must be an APNs token in hex" }),
    )
    .await;
    let refused = ClientError::Http {
        status: 400,
        message: "token must be an APNs token in hex".into(),
    };
    assert_eq!(
        refusing.register_apns("zz", ApnsEnv::Sandbox, "phone").await,
        Err(refused.clone())
    );
    assert_eq!(refusing.unregister_apns_activity("phone", None).await, Err(refused));
}
