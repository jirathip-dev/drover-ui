use std::collections::BTreeMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header::CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, put};
use axum::{Json, Router};
use serde_json::{Value, json};

#[path = "../../drover-presentation/src/pet_fixtures.rs"]
mod fixtures;
pub use fixtures::{pet_zip, zip};

pub const NOT_TWO_FILES: &str = "the zip must hold exactly 2 files, and holds 1";
pub const NO_FILE: &str = "the link did not answer with a file";

#[derive(Default)]
struct Shelf {
    added: Vec<(String, String)>,
    agents: BTreeMap<String, String>,
    writes: Vec<String>,
}

#[derive(Default)]
pub struct PetServer {
    shelf: Mutex<Shelf>,
    pub cut_off: AtomicBool,
    pub lose_it: AtomicBool,
}

impl PetServer {
    fn shelf(&self) -> MutexGuard<'_, Shelf> {
        self.shelf.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn list(&self) -> Value {
        let held = self.shelf();
        let own = ["horse", "drop"].map(|id| (id.to_owned(), id.to_uppercase()));
        let pets: Vec<Value> = own.iter().chain(&held.added).map(|(id, name)| pet(id, name)).collect();
        let mut agents = BTreeMap::from([("antigravity", "drop"), ("claude", "horse"), ("codex", "horse")]);
        agents.extend(held.agents.iter().map(|(agent, pet)| (agent.as_str(), pet.as_str())));
        json!({ "pets": pets, "agents": agents, "default": "horse" })
    }

    pub fn writes(&self) -> Vec<String> {
        self.shelf().writes.clone()
    }

    pub fn router(self: &Arc<Self>) -> Router {
        Router::new()
            .route("/api/v1/pets", get(list).post(add))
            .route("/api/v1/pets/agents/{agent}", put(choose))
            .route("/api/v1/pets/{id}", delete(remove))
            .with_state(Arc::clone(self))
    }
}

type Server = State<Arc<PetServer>>;

fn pet(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name, "rows": 9, "sheet": format!("/api/v1/pets/{id}/sheet?v=1") })
}

fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(json!({ "error": why }))).into_response()
}

async fn list(State(server): Server) -> Json<Value> {
    Json(server.list())
}

async fn choose(State(server): Server, Path(agent): Path<String>, Json(body): Json<Value>) -> Response {
    let wanted = body.get("pet").and_then(Value::as_str).unwrap_or_default().to_owned();
    let known = server.list().to_string().contains(&format!("\"id\":\"{wanted}\""));
    if !known {
        return refuse(StatusCode::NOT_FOUND, &format!("no pet `{wanted}`"));
    }
    server.shelf().writes.push(format!("choose {agent} {wanted}"));
    server.shelf().agents.insert(agent, wanted);
    Json(server.list()).into_response()
}

async fn add(State(server): Server, headers: HeaderMap, body: Bytes) -> Response {
    let kind = headers
        .get(CONTENT_TYPE)
        .and_then(|kind| kind.to_str().ok())
        .unwrap_or_default();
    let (id, name) = if kind == "application/zip" {
        server.shelf().writes.push(format!("file {}", body.len()));
        let Some(file) = drover_presentation::pet_file::read(&body) else {
            return refuse(StatusCode::BAD_REQUEST, NOT_TWO_FILES);
        };
        (file.id, file.name)
    } else {
        let sent: Value = serde_json::from_slice(&body).unwrap_or_default();
        let link = sent.get("url").and_then(Value::as_str).unwrap_or_default();
        server.shelf().writes.push(format!("link {link}"));
        let Some(id) = link.strip_prefix("https://pets.example/") else {
            return refuse(StatusCode::BAD_GATEWAY, NO_FILE);
        };
        (id.to_owned(), id.to_uppercase())
    };
    if server.shelf().added.iter().any(|(known, _)| *known == id) {
        return refuse(StatusCode::CONFLICT, &format!("a pet `{id}` is already there"));
    }
    if !server.lose_it.load(Ordering::SeqCst) {
        server.shelf().added.push((id.clone(), name.clone()));
    }
    if server.cut_off.load(Ordering::SeqCst) {
        let start = futures_util::stream::iter([Ok::<_, Infallible>(Bytes::from_static(b"{"))]);
        return ([("content-length", "99")], Body::from_stream(start)).into_response();
    }
    Json(pet(&id, &name)).into_response()
}

async fn remove(State(server): Server, Path(id): Path<String>) -> Response {
    let before = server.shelf().added.len();
    server.shelf().added.retain(|(known, _)| *known != id);
    if server.shelf().added.len() == before {
        return refuse(StatusCode::CONFLICT, &format!("`{id}` comes with Drover"));
    }
    server.shelf().writes.push(format!("remove {id}"));
    server.shelf().agents.retain(|_, pet| *pet != id);
    Json(server.list()).into_response()
}
