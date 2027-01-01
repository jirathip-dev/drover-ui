use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Bytes, to_bytes};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use drover_client::{ClientConfig, EventRecord};
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;

use super::super::{BackendEvent, DesktopBackend, SessionEvent};
use crate::model::tests::{TestRuntime, spawn_test_router, test_rt};

pub(super) const WAIT: Duration = Duration::from_secs(3);

const BOARD: [&str; 12] = [
    "status",
    "stats",
    "queue",
    "lanes",
    "asks",
    "events",
    "issues",
    "setup",
    "jobs",
    "needs-you",
    "pets",
    "stream",
];

type Reply = (u16, Vec<u8>);

#[derive(Clone, Default)]
pub(super) struct Server {
    replies: Arc<Mutex<HashMap<String, Reply>>>,
    calls: Arc<Mutex<Vec<(String, Value)>>>,
    held: Arc<Mutex<Option<String>>>,
    pub entered: Arc<Notify>,
    release: Arc<Notify>,
}

impl Server {
    pub(super) fn reply(&self, call: &str, status: u16, body: impl Into<Vec<u8>>) {
        self.replies
            .lock()
            .unwrap()
            .insert(call.to_owned(), (status, body.into()));
    }

    pub(super) fn json(&self, call: &str, body: &Value) {
        self.reply(call, 200, body.to_string());
    }

    pub(super) fn hold(&self, call: &str) {
        *self.held.lock().unwrap() = Some(call.to_owned());
    }

    pub(super) fn let_go(&self) {
        *self.held.lock().unwrap() = None;
        self.release.notify_one();
    }

    pub(super) fn take_calls(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }

    fn known(&self, call: &str) -> Option<Reply> {
        self.replies.lock().unwrap().get(call).cloned()
    }

    fn answer(&self, call: &str, bytes: &Bytes) -> Response {
        let reply = self.known(call);
        let board = call
            .strip_prefix("GET /")
            .map(|rest| rest.split('?').next().unwrap_or_default())
            .filter(|path| BOARD.contains(path));
        let Some(path) = board else {
            let body = serde_json::from_slice(bytes).unwrap_or(Value::Null);
            self.calls.lock().unwrap().push((call.to_owned(), body));
            let (status, body) = reply.unwrap_or_else(|| (500, json!({"error": "no"}).to_string().into()));
            return (StatusCode::from_u16(status).unwrap(), body).into_response();
        };
        let reply = reply.or_else(|| self.known(&format!("GET /{path}")));
        let default = match path {
            "status" => json!({"now": 1_700_000_000, "repos": []}),
            "stats" => json!({}),
            "setup" => json!({"repos": []}),
            "jobs" => json!({"jobs": []}),
            _ => json!([]),
        };
        let absent = matches!(path, "needs-you" | "pets");
        let (status, body) = reply.unwrap_or_else(|| (if absent { 404 } else { 200 }, default.to_string().into()));
        (StatusCode::from_u16(status).unwrap(), body).into_response()
    }
}

async fn serve(State(server): State<Server>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path_and_query().map_or("", |path| path.as_str());
    let call = format!("{} {}", parts.method, path.trim_start_matches("/api/v1"));
    let bytes = to_bytes(body, usize::MAX).await.unwrap();
    if call == "GET /stream" {
        std::future::pending::<()>().await;
    }
    let held = server.held.lock().unwrap().as_ref() == Some(&call);
    if held {
        server.entered.notify_one();
        server.release.notified().await;
    }
    server.answer(&call, &bytes)
}

pub(super) struct Bench {
    pub rt: TestRuntime,
    pub server: Server,
    pub url: String,
    pub backend: DesktopBackend,
    pub rx: UnboundedReceiver<SessionEvent>,
}

impl Bench {
    pub(super) fn open(server: Server) -> Self {
        let rt = test_rt();
        let app = Router::new().fallback(serve).with_state(server.clone());
        let url = rt.block_on(spawn_test_router(app));
        let backend = DesktopBackend::connect(ClientConfig::new(&url), None, 24).unwrap();
        let rx = backend.take_event_receiver().unwrap();
        let mut bench = Self {
            rt,
            server,
            url,
            backend,
            rx,
        };
        bench.refreshed();
        bench
    }

    pub(super) fn within<T>(&self, work: impl Future<Output = T>) -> T {
        self.rt
            .block_on(async { tokio::time::timeout(WAIT, work).await })
            .expect("in time")
    }

    pub(super) fn next(&mut self) -> SessionEvent {
        let next = async { tokio::time::timeout(WAIT, self.rx.recv()).await };
        self.rt.block_on(next).expect("in time").expect("open")
    }

    pub(super) fn refreshed(&mut self) {
        while !matches!(self.next().event, BackendEvent::RefreshDone) {}
    }

    pub(super) fn reported(&mut self) -> BackendEvent {
        loop {
            let event = self.next().event;
            if !matches!(event, BackendEvent::RefreshDone | BackendEvent::BoardUpdated(_)) {
                return event;
            }
        }
    }

    pub(super) fn pending(&mut self) -> Vec<SessionEvent> {
        std::iter::from_fn(|| self.rx.try_recv().ok()).collect()
    }
}

pub(super) fn event(seq: i64) -> EventRecord {
    serde_json::from_value(json!({"seq": seq, "ts": seq * 10, "repo": "atlas", "kind": "tick"})).unwrap()
}
