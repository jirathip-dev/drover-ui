#![allow(clippy::unwrap_used, reason = "integration test helpers fail tests loudly")]

use std::sync::Arc;

use axum::extract::Path;
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use drover_ffi::links::{FfiRunPhase, run_bind_lane};
use drover_ffi::models::FfiIssueStage;
use drover_ffi::overview::built_in_pet;
use drover_ffi::pet_settings::{FfiOffer, pet_agent, pet_offer_text, pet_removal, pet_words, read_pet_file};
use drover_ffi::{DroverFfiClient, FfiError, FfiServerConfig};
use serde_json::{Value, json};
use tokio::net::TcpListener;

fn queue_items() -> Value {
    json!([
        { "repo": "atlas", "issue": 7, "position": 0, "stage": "queued" },
        { "repo": "atlas", "issue": 8, "position": 1, "stage": "impl" },
        { "repo": "atlas", "issue": 9, "position": 2, "stage": "queued" }
    ])
}

fn lane_json() -> Value {
    json!({ "name": "drv-atlas-7-impl", "repo": "atlas", "issue": 7, "role": "impl", "state": "running", "cwd": "/w", "since": 100 })
}

fn fixed(path: &'static str, body: Value) -> (&'static str, Value) {
    (path, body)
}

fn read_routes() -> Vec<(&'static str, Value)> {
    vec![
        fixed(
            "/api/v1/health",
            json!({ "ok": true, "version": "9.9.9", "sha": "cafe" }),
        ),
        fixed(
            "/api/v1/status",
            json!({ "now": 777, "repos": [{ "name": "atlas", "paused": false, "queued": 3 }] }),
        ),
        fixed("/api/v1/stats", json!({ "merged_7d": 42, "queued": 3 })),
        fixed(
            "/api/v1/queue",
            json!({ "items": queue_items(), "recent_done": [], "done_hours": 24 }),
        ),
        fixed("/api/v1/lanes", json!([lane_json()])),
        fixed(
            "/api/v1/lanes/{name}/tail",
            json!({ "name": "drv-atlas-7-impl", "tail": "cargo build\n" }),
        ),
        fixed(
            "/api/v1/asks",
            json!([{ "id": "a1", "repo": "atlas", "question": "Ship?", "options": ["Yes"], "status": "open" }]),
        ),
        fixed(
            "/api/v1/events",
            json!([{ "seq": 12, "ts": 5, "repo": "atlas", "kind": "merged", "actor": "drover", "data": {} }]),
        ),
        fixed(
            "/api/v1/issues",
            json!([{ "repo": "atlas", "number": 7, "title": "Login", "state": "open" }]),
        ),
        fixed(
            "/api/v1/repos/{repo}/prs",
            json!([{ "number": 61, "title": "Login", "state": "open", "head_branch": "drover/issue-7", "base_branch": "staging" }]),
        ),
        fixed(
            "/api/v1/repos/{repo}/prs/{number}/diff",
            json!({ "diff": "+fn login()\n" }),
        ),
        fixed(
            "/api/v1/setup",
            json!({ "repos": [{ "repo": "atlas", "scanned_at": 3, "gaps": [] }] }),
        ),
        fixed(
            "/api/v1/jobs",
            json!({ "jobs": [{ "repo": "atlas", "job": "speed-app", "kind": "ratchet", "status": "ok" }] }),
        ),
    ]
}

fn write_routes() -> Vec<(&'static str, Value)> {
    vec![
        fixed(
            "/api/v1/asks/{id}/answer",
            json!({ "id": "a1", "repo": "atlas", "question": "Ship?", "options": ["Yes"], "status": "answered", "answer": "Yes" }),
        ),
        fixed(
            "/api/v1/queue",
            json!({ "repo": "atlas", "issue": 11, "position": 3, "stage": "queued" }),
        ),
        fixed("/api/v1/queue/{repo}/reorder", json!({ "ok": true })),
        fixed(
            "/api/v1/queue/{repo}/{issue}/park",
            json!({ "ok": true, "parked": true, "changed": true }),
        ),
        fixed(
            "/api/v1/lanes/{name}/stop",
            json!({ "ok": true, "name": "drv-atlas-7-impl", "action": "stop" }),
        ),
        fixed(
            "/api/v1/lanes/{name}/kill",
            json!({ "ok": true, "name": "drv-atlas-7-impl", "action": "kill" }),
        ),
        fixed("/api/v1/repos/{repo}/pause", json!({ "name": "atlas", "paused": true })),
        fixed(
            "/api/v1/drive",
            json!([{ "repo": "atlas", "actions": ["spawned impl"], "recovery_active": false, "effective_cap": 2, "in_flight": 1 }]),
        ),
        fixed(
            "/api/v1/repos/{repo}/issues",
            json!({ "number": 12, "title": "New", "state": "open", "created_at": 9 }),
        ),
        fixed("/api/v1/ops/housekeep", json!({ "pruned": 2 })),
        fixed("/api/v1/ops/mirror-sync", json!({ "synced": 3 })),
        fixed("/api/v1/ops/mirror-watch", json!({ "checked": 4 })),
        fixed("/api/v1/ops/jobs-run", json!({ "ran": 5 })),
        fixed("/api/v1/jobs/{repo}/{job}/run", json!({ "started": 6 })),
    ]
}

async fn spawn_fleet() -> String {
    let mut app = Router::new()
        .route(
            "/api/v1/queue/{repo}/{issue}",
            delete(|| async { Json(json!({ "removed": true })) }),
        )
        .route(
            "/api/v1/queue/{repo}/{issue}/blockers",
            post(|Path((_, issue)): Path<(String, u64)>| async move { Json(json!({ "ok": issue != 404 })) }),
        )
        .route(
            "/api/v1/repos/{repo}/pulls/{number}/ready",
            post(|Path((_, number)): Path<(String, u64)>| async move {
                if number == 404 {
                    (StatusCode::NOT_FOUND, Json(json!({ "error": "no such pull" })))
                } else {
                    (StatusCode::OK, Json(json!({ "ok": true })))
                }
            }),
        )
        .route("/api/v1/pets/{id}/sheet", get(|| async { [80_u8, 69, 84] }))
        .route(
            "/api/v1/asks/{id}/images/{name}",
            get(|| async { ([("content-type", "image/png")], vec![137_u8, 80, 78, 71]) }),
        );
    let writes = write_routes();
    for (path, body) in read_routes() {
        let get_body = body.clone();
        let mut route = get(move || async move { Json(get_body) });
        if let Some((_, post_body)) = writes.iter().find(|(p, _)| *p == path) {
            let post_body = post_body.clone();
            route = route.post(move || async move { Json(post_body) });
        }
        app = app.route(path, route);
    }
    for (path, body) in writes {
        if read_routes().iter().all(|(p, _)| *p != path) {
            app = app.route(path, post(move || async move { Json(body) }));
        }
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    format!("http://{addr}")
}

fn client(url: &str) -> Arc<DroverFfiClient> {
    DroverFfiClient::new(FfiServerConfig {
        base_url: format!("{url}/"),
        bearer_token: None,
        retry_ms: 100,
        timeout_secs: 5,
        cache_path: None,
    })
    .unwrap()
}

fn queue_order(c: &DroverFfiClient) -> Vec<(u64, i64, FfiIssueStage)> {
    let mut rows: Vec<_> = c
        .state()
        .snapshot
        .queue
        .iter()
        .map(|q| (q.issue, q.position, q.stage))
        .collect();
    rows.sort_by_key(|r| r.1);
    rows
}

#[tokio::test(flavor = "multi_thread")]
async fn ffi_read_endpoints_return_server_payloads() -> Result<(), FfiError> {
    let url = spawn_fleet().await;
    let c = client(&url);
    assert_eq!(c.base_url(), url);
    assert_eq!(c.health().await?.version, "9.9.9");
    assert_eq!(c.status(Some(24)).await?.now, 777);
    assert_eq!(c.stats().await?.merged_7d, 42);
    assert_eq!(c.queue(None, true, Some(24)).await?.items.len(), 3);
    assert_eq!(c.lanes(None).await?.first().map(|l| l.issue), Some(Some(7)));
    assert_eq!(
        c.lane_tail("drv-atlas-7-impl".into(), Some(5)).await?.tail,
        "cargo build\n"
    );
    assert_eq!(
        c.asks(None, true).await?.first().map(|a| a.id.clone()),
        Some("a1".into())
    );
    assert_eq!(c.ask_image("a1".into(), "m.png".into()).await?, [137, 80, 78, 71]);
    assert_eq!(c.pet_sheet("/api/v1/pets/drop/sheet?v=1".into()).await?, [80, 69, 84]);
    assert!(c.pet_sheet("https://example.com/sheet".into()).await.is_err());
    let events = c.events(None, Some(5), None, vec![]).await?;
    assert_eq!(events.iter().map(|e| e.seq).collect::<Vec<_>>(), [12]);
    assert_eq!(c.issues(None, true).await?.first().map(|i| i.number), Some(7));
    assert_eq!(
        c.repo_prs("atlas".into(), true).await?.first().map(|p| p.number),
        Some(61)
    );
    assert_eq!(c.pr_diff("atlas".into(), 61).await?, "+fn login()\n");
    assert_eq!(c.setup(None).await?.repos.first().and_then(|r| r.scanned_at), Some(3));
    assert_eq!(
        c.jobs(None).await?.first().map(|j| j.job.clone()),
        Some("speed-app".into())
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn ffi_write_endpoints_return_results_and_update_reduced_state() -> Result<(), FfiError> {
    let url = spawn_fleet().await;
    let c = client(&url);
    c.refresh(24, 10).await?;
    assert_eq!(c.move_to_top_order("atlas".into(), 9), [9, 7, 8]);
    assert_eq!(c.move_to_top_order("atlas".into(), 99), Vec::<u64>::new());

    assert!(c.queue_reorder("atlas".into(), vec![9, 7, 8], None).await?);
    assert_eq!(queue_order(&c).iter().map(|r| r.0).collect::<Vec<_>>(), [9, 7, 8]);
    let parked = c.queue_set_parked("atlas".into(), 7, true, None).await?;
    assert!(parked.ok && parked.parked && parked.changed);
    assert!(queue_order(&c).contains(&(7, 1, FfiIssueStage::Parked)));
    assert!(c.queue_remove("atlas".into(), 8).await?);
    assert_eq!(queue_order(&c).iter().map(|r| r.0).collect::<Vec<_>>(), [9, 7]);

    let paused = c.set_repo_paused("atlas".into(), true, None).await?;
    assert!(paused.paused);
    let status = c.state().snapshot.status.unwrap();
    assert!(status.repos.iter().any(|r| r.name == "atlas" && r.paused));
    let answered = c.answer_ask("a1".into(), "Yes".into(), None).await?;
    assert_eq!(answered.answer.as_deref(), Some("Yes"));

    c.mark_pr_ready("atlas".into(), 61).await?;
    assert!(matches!(
        c.mark_pr_ready("atlas".into(), 404).await,
        Err(FfiError::Http { status: 404, .. })
    ));
    assert_eq!(
        c.queue_add("atlas".into(), 11, false, None, None, None).await?.issue,
        11
    );
    assert!(c.queue_set_blockers("atlas".into(), 9, vec![7], None).await?);
    assert!(!c.queue_set_blockers("atlas".into(), 404, vec![7], None).await?);
    assert_eq!(c.lane_stop("drv-atlas-7-impl".into(), None).await?.action, "stop");
    assert_eq!(c.lane_kill("drv-atlas-7-impl".into(), None).await?.action, "kill");
    let lane = c.lanes(None).await?.remove(0);
    let run = run_bind_lane(lane);
    assert_eq!(run.phase, FfiRunPhase::Seen);
    assert_eq!(c.lane_control_bound(run.clone(), true, None).await?.action, "kill");
    assert_eq!(c.lane_control_bound(run, false, None).await?.action, "stop");
    assert_eq!(c.drive(None).await?.first().map(|d| d.in_flight), Some(1));
    let issue = c
        .create_issue("atlas".into(), "New".into(), String::new(), vec![], false, None)
        .await?;
    assert_eq!(issue.number, 12);
    assert_eq!(c.ops_housekeep().await?, r#"{"pruned":2}"#);
    assert_eq!(c.ops_mirror_sync(None, None).await?, r#"{"synced":3}"#);
    assert_eq!(c.ops_mirror_watch(None, None).await?, r#"{"checked":4}"#);
    assert_eq!(c.ops_jobs_run(None, None).await?, r#"{"ran":5}"#);
    assert_eq!(
        c.run_job("atlas".into(), "speed-app".into(), true).await?,
        r#"{"started":6}"#
    );
    Ok(())
}

#[path = "../../drover-client/tests/pet_server.rs"]
#[allow(dead_code, reason = "shared harness: each test target uses a subset")]
mod pet_server;

#[tokio::test(flavor = "multi_thread")]
async fn ffi_pets_change_the_reduced_state_at_once() -> Result<(), FfiError> {
    let server = Arc::new(pet_server::PetServer::default());
    let mut app = server.router();
    for (path, body) in read_routes() {
        app = app.route(path, get(move || async move { Json(body) }));
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.ok() });
    let c = client(&url);
    assert_eq!(c.state().snapshot.presentation.unwrap().pets, None);
    let pets = |state: drover_ffi::FfiBoardState| state.snapshot.presentation.unwrap().pets.unwrap();
    let before = pets(c.refresh(24, 10).await?);
    assert_eq!(before.shelf.len(), 2);

    let zip = pet_server::pet_zip("fox", "Fox", &built_in_pet("horse"));
    let file = read_pet_file(&zip).unwrap();
    assert_eq!(
        (file.name.as_str(), file.picture.len()),
        ("Fox", built_in_pet("horse").len())
    );
    assert_eq!(server.writes(), Vec::<String>::new());
    c.add_pet_file(Some(file.id), zip).await?;
    c.choose_pet("codex".into(), "fox".into()).await?;
    let now = pets(c.state());
    assert_eq!(pet_agent(&now, "codex").map(|card| card.pet), Some("Fox".into()));
    let asked = pet_removal(&now, "fox").unwrap();
    assert!(asked.detail.starts_with("Codex uses it now"), "{}", asked.detail);
    c.remove_pet("fox".into()).await?;
    assert_eq!(
        pet_agent(&pets(c.state()), "codex").map(|card| card.pet),
        Some("HORSE".into())
    );

    let owl = c.add_pet_link("https://pets.example/owl".into()).await?;
    assert!(owl.removable && owl.picture.sheet.is_some());
    assert_eq!(
        pets(c.state()).shelf.len(),
        2,
        "a link is only on show until it is kept"
    );
    let offer = |in_drover| FfiOffer {
        id: owl.id.clone(),
        name: owl.name.clone(),
        in_drover,
    };
    assert_ne!(pet_offer_text(&offer(true)), pet_offer_text(&offer(false)));
    let refused = c.add_pet_link("https://example.com".into()).await.unwrap_err();
    assert_eq!(refused.to_string(), pet_server::NO_FILE);
    let refused = c.add_pet_file(None, pet_server::zip(&[("a", b"a")])).await.unwrap_err();
    assert_eq!(refused.to_string(), pet_server::NOT_TWO_FILES);
    assert_eq!(pet_words().max_bytes, 16 << 20);
    Ok(())
}
