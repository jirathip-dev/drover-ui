use super::*;
use crate::{bundles, fleet};
use serde_json::{Value, json};

fn board(lanes: impl Into<Value>, queue: impl Into<Value>) -> BoardSnapshot {
    let (lanes, queue) = (lanes.into(), queue.into());
    serde_json::from_value(json!({"fetched_at": 100, "lanes": lanes, "queue": queue})).unwrap()
}

fn worker(name: &str, issue: u64, agent: Option<&str>, state: &str) -> Value {
    json!({"name": name, "repo": "atlas", "issue": issue, "role": "impl", "state": state, "acp": agent})
}

fn lane_pets(s: &BoardSnapshot) -> Vec<Option<RowPet>> {
    let row = |l| fleet::lane_row(s, l, true);
    s.lanes.iter().map(|l| lane(s, l, &row(l))).collect()
}

fn queue_pet(s: &BoardSnapshot) -> Option<RowPet> {
    let q = s.queue.first().unwrap();
    queue(s, q, &bundles::row_status(s, q, false, true))
}

fn told(pet: Option<RowPet>) -> Option<(String, String, Act, bool)> {
    pet.map(|pet| (pet.agent, pet.picture.id, pet.act, pet.moving))
}

fn seen(agent: &str, id: &str, act: Act, moving: bool) -> Option<(String, String, Act, bool)> {
    Some(agent).map(|agent| (agent.into(), id.into(), act, moving))
}

#[test]
fn a_lane_shows_its_agent_and_one_without_an_agent_shows_none() {
    let mut account = worker("e", 5, None, "working");
    account["account"] = json!("codex/work");
    let lanes = json!([
        worker("a", 1, Some("claude-acp"), "working"),
        worker("b", 2, Some("antigravity-acp"), "working"),
        worker("c", 3, Some("new-agent"), "working"),
        worker("d", 4, None, "working"),
        account,
        worker("f", 6, Some(" "), "working"),
    ]);
    let s = board(lanes, json!([]));
    let pets: Vec<_> = lane_pets(&s).into_iter().map(told).collect();
    let expected = [
        seen("Claude", "horse", Act::Working, true),
        seen("Antigravity", "drop", Act::Working, true),
        seen("New agent", "horse", Act::Working, true),
        None,
        seen("Codex", "horse", Act::Working, true),
        None,
    ];
    assert_eq!(pets, expected);
    let ids: Vec<_> = pictures(&s).into_iter().map(|picture| picture.id).collect();
    assert_eq!(ids, ["drop", "horse", "horse", "horse"]);
}

#[test]
fn a_lane_pet_does_what_the_icon_of_its_row_says() {
    let mut lanes = Vec::new();
    for (n, role, state, exit) in [
        (1, "review", "working", None),
        (2, "checks", "working", None),
        (3, "impl", "waiting-approval", None),
        (4, "fix", "exited", Some(2)),
        (5, "impl", "done", Some(0)),
        (6, "impl", "stopped", None),
        (7, "something-new", "working", None),
        (8, "something-new", "gone", None),
    ] {
        let mut lane = worker(&format!("lane-{n}"), n, Some("codex"), state);
        lane["role"] = json!(role);
        lane["exit"] = json!(exit);
        lanes.push(lane);
    }
    let pets = lane_pets(&board(lanes, json!([])));
    let acts: Vec<_> = pets.into_iter().flatten().map(|pet| (pet.act, pet.moving)).collect();
    let expected = [
        (Act::Reviewing, true),
        (Act::Reviewing, true),
        (Act::Waiting, true),
        (Act::Failed, false),
        (Act::Idle, false),
        (Act::Idle, false),
        (Act::Working, true),
        (Act::Idle, false),
    ];
    assert_eq!(acts, expected);
}

#[test]
fn a_queue_row_shows_the_agent_that_works_on_it_now_or_did_last() {
    let entry = |stage: &str, lane: Option<&str>| json!([{"repo": "atlas", "issue": 7, "stage": stage, "lane": lane}]);
    let show = |lanes: Value, queue: Value| told(queue_pet(&board(lanes, queue)));
    let mut old = worker("old", 7, Some("claude"), "done");
    old["since"] = json!(10);
    let mut last = worker("last", 7, Some("antigravity"), "done");
    last["since"] = json!(20);
    let checks = worker("checks", 7, None, "working");
    let live = worker("live", 7, Some("codex"), "working");
    let other = worker("other", 8, Some("codex"), "working");

    assert_eq!(show(json!([other]), entry("queued", None)), None);
    assert_eq!(show(json!([checks, other]), entry("impl", Some("checks"))), None);
    assert_eq!(
        show(json!([old, last, checks]), entry("checking", None)),
        seen("Antigravity", "drop", Act::Reviewing, false)
    );
    assert_eq!(
        show(json!([old, last]), entry("ready-to-merge", Some("old"))),
        seen("Claude", "horse", Act::Idle, false)
    );
    assert_eq!(
        show(json!([old, live, last]), entry("impl", Some("old"))),
        seen("Codex", "horse", Act::Working, false)
    );
    assert_eq!(
        show(json!([live]), entry("impl", Some("live"))),
        seen("Codex", "horse", Act::Working, true)
    );
    assert_eq!(
        show(json!([live]), entry("waiting-ask", None)),
        seen("Codex", "horse", Act::Waiting, true)
    );
    let mut asked = board(json!([live]), entry("impl", None));
    asked.asks = vec![
        serde_json::from_value(json!({"id": "q", "repo": "atlas", "issue": 7, "question": "?", "status": "open"}))
            .unwrap(),
    ];
    assert_eq!(told(queue_pet(&asked)), seen("Codex", "horse", Act::Waiting, true));
}

#[test]
fn the_pet_replaces_the_agent_icon_of_a_lane_row() {
    let s = board(
        json!([
            worker("a", 1, Some("codex"), "working"),
            {"name": "b", "state": "working", "account": "guest"},
        ]),
        json!([]),
    );
    let marks: Vec<_> = s
        .lanes
        .iter()
        .flat_map(|l| fleet::lane_row(&s, l, true).details)
        .filter(|field| ["codex", "guest"].contains(&field.label.as_str()))
        .map(|field| (field.icon, field.agent))
        .collect();
    assert_eq!(marks, [(Some(Icon::Codex), true), (Some(Icon::Provider), false)]);
}
