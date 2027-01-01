use drover_client::{LaneInfo, QueueEntry};
use drover_presentation::fleet::Edge;
use drover_presentation::row_pets::Mark;
use serde_json::{Value, json};

use crate::links::lane_infos;
use crate::models::{FfiLaneInfo, FfiRailRow};
use crate::overview::{overview_sample, pet_stance, queue_pet_sample, row_pet_sample};
use crate::presentation::{lane_model, queue_rails};

fn lanes(rows: Value) -> Vec<FfiLaneInfo> {
    let lanes: Vec<LaneInfo> = serde_json::from_value(rows).expect("lanes");
    lanes.into_iter().map(Into::into).collect()
}

fn entry(over: Value) -> QueueEntry {
    let mut row = json!({ "repo": "app", "issue": 1, "stage": "impl" });
    let Value::Object(over) = over else { panic!("an object") };
    row.as_object_mut().expect("an object").extend(over);
    serde_json::from_value(row).expect("entry")
}

#[test]
fn a_sample_lane_shows_its_agent() {
    let shown = |rows: Value| row_pet_sample(lanes(rows).remove(0)).map(|pet| (pet.agent, pet.moving));
    let codex = json!([{ "name": "a", "state": "running", "role": "impl", "acp": "codex" }]);
    assert_eq!(shown(codex), Some(("Codex".to_owned(), true)));
    assert_eq!(shown(json!([{ "name": "a", "state": "running" }])), None);
}

#[test]
fn a_sample_issue_shows_the_agent_of_its_own_lane() {
    let shown = |over: Value, rows: Value| queue_pet_sample(entry(over).into(), lanes(rows)).map(|pet| pet.agent);
    let lane = |name: &str, issue: u64, agent: &str, since: u64| json!({ "name": name, "repo": "app", "issue": issue, "state": "running", "acp": agent, "since": since });
    let two = || json!([lane("old", 1, "codex", 1), lane("new", 1, "claude", 2)]);
    assert_eq!(shown(json!({}), two()).as_deref(), Some("Claude"));
    assert_eq!(shown(json!({ "lane": "old" }), two()).as_deref(), Some("Codex"));
    let other = json!([lane("old", 2, "codex", 1)]);
    assert_eq!(shown(json!({}), other).as_deref(), Some("Drover, waiting"));
}

#[test]
fn a_sample_issue_without_an_agent_shows_what_holds_it() {
    let shown = |over: Value| queue_pet_sample(entry(over).into(), Vec::new()).map(|pet| (pet.agent, pet.mark));
    let drover = |mark: Mark| Some(("Drover".to_owned(), Some(mark)));
    for (over, pet) in [
        (json!({}), Some(("Drover, waiting".to_owned(), Some(Mark::Waiting)))),
        (json!({ "blocked_by": [5] }), drover(Mark::Waiting)),
        (json!({ "last_verdict": "FAIL" }), drover(Mark::Waiting)),
        (json!({ "pr_draft": true }), drover(Mark::Held)),
        (json!({ "waiting": "held for a slot" }), drover(Mark::Held)),
        (json!({ "stage": "queued" }), None),
    ] {
        assert_eq!(shown(over.clone()), pet, "{over}");
    }
}

#[test]
fn a_sample_board_is_loaded_and_keeps_its_time() {
    let screen = |now: i64| overview_sample(Vec::new(), Vec::new(), now);
    assert_eq!((screen(9).loaded, screen(9).fetched_at), (true, 9));
    assert_eq!(
        (screen(0).loaded, screen(0).quiet.as_deref()),
        (true, Some("No lanes working"))
    );
}

#[test]
fn a_drawing_in_the_nap_cell_is_found() {
    assert!(pet_stance(&[], &[0, 0, 0, 255]).naps);
    assert!(!pet_stance(&[], &[0, 0, 0, 0]).naps);
}

#[test]
fn rails_focus_on_a_named_row_only() {
    let keys = ["app#1", "", "app#2", "app#3"].map(str::to_owned);
    let edge = |prerequisite, dependent| Edge {
        repo: "app".to_owned(),
        prerequisite,
        dependent,
    };
    let edges = [edge(1, 2), edge(2, 3)];
    let shared = |focus: Option<&str>| -> Vec<FfiRailRow> {
        let rows = drover_presentation::rails::layout(&keys, &edges, focus, false);
        rows.into_iter().map(Into::into).collect()
    };
    let native = |focus: Option<&str>| {
        let focus = focus.map(str::to_owned);
        queue_rails(&keys, &edges, focus, false)
    };
    assert_eq!(native(Some("app#3")), shared(Some("app#3")));
    assert_ne!(native(Some("app#3")), native(None));
    assert_eq!(native(Some("")), shared(None));
    assert_eq!(native(None).len(), keys.len());
}

#[test]
fn a_lane_names_its_model() {
    let label = |row: Value| lane_model(&lanes(json!([row])).remove(0)).map(|field| field.label);
    let named = json!({ "name": "a", "state": "running", "model": "vendor-model-5", "model_name": "Model" });
    assert_eq!(label(named).as_deref(), Some("vendor-model-5"));
    assert_eq!(label(json!({ "name": "a", "state": "running" })), None);
}

#[test]
fn a_lane_crosses_the_bridge_and_back_whole() {
    let lane: LaneInfo = serde_json::from_value(json!({
        "name": "a", "repo": "app", "issue": 1, "role": "impl", "state": "exited", "cwd": "/w/1", "exit": 2,
        "since": 3, "acp": "codex", "model": "vendor-model-5", "model_name": "Model",
    }))
    .expect("lane");
    assert_eq!(lane_infos(vec![lane.clone().into()]), [lane]);
}
