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
    let queued = board(json!([]), json!([{"repo": "atlas", "issue": 7}]));
    assert_eq!(pictures(&queued), [pets::drover(&queued)]);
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

fn entry(stage: &str) -> Value {
    json!({"repo": "atlas", "issue": 7, "stage": stage})
}

fn with(stage: &str, more: &Value) -> Value {
    let mut entry = entry(stage);
    entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    entry
}

fn ask(s: &mut BoardSnapshot) {
    let ask = json!({"id": "q", "repo": "atlas", "issue": 7, "question": "?", "status": "open"});
    s.asks = vec![serde_json::from_value(ask).unwrap()];
}

#[test]
fn a_queue_row_shows_the_agent_that_works_on_it_now() {
    let show = |lanes: Value, entry: Value| queue_pet(&board(lanes, json!([entry])));
    let live = || worker("live", 7, Some("codex"), "working");
    let mut late = worker("late", 7, Some("antigravity"), "working");
    late["since"] = json!(20);

    for (lanes, entry, expected) in [
        (
            json!([live()]),
            with("impl", &json!({"lane": "live"})),
            seen("Codex", "horse", Act::Working, true),
        ),
        (
            json!([live()]),
            with("impl", &json!({"lane": "old"})),
            seen("Codex", "horse", Act::Working, false),
        ),
        (
            json!([live(), late.clone()]),
            entry("impl"),
            seen("Antigravity", "drop", Act::Working, true),
        ),
        (
            json!([late, live()]),
            with("impl", &json!({"lane": "live"})),
            seen("Codex", "horse", Act::Working, true),
        ),
        (
            json!([live()]),
            entry("waiting-ask"),
            seen("Codex", "horse", Act::Waiting, true),
        ),
        (
            json!([live()]),
            entry("queued"),
            seen("Codex", "horse", Act::Idle, false),
        ),
    ] {
        let pet = show(lanes, entry);
        assert_eq!(
            pet.as_ref().and_then(|pet| pet.mark),
            None,
            "the pet of an agent has no badge"
        );
        assert_eq!(told(pet), expected);
    }
    let mut asked = board(json!([live()]), json!([entry("impl")]));
    ask(&mut asked);
    assert_eq!(told(queue_pet(&asked)), seen("Codex", "horse", Act::Waiting, true));
}

type Shown = Option<(Act, bool, Mark)>;
type Row<'a> = (&'a str, Value, Shown, Option<&'a str>, Option<&'a str>);

fn wait(stage: &str, waiting: &str) -> Value {
    with(stage, &json!({"waiting": waiting}))
}

fn check_rows<'a>(rows: impl IntoIterator<Item = Row<'a>>) {
    for (row, entry, expected, word, reason) in rows {
        for fresh in [true, false] {
            let other = json!({"repo": "atlas", "issue": 8, "stage": "queued"});
            let gone = worker("gone", 7, Some("claude"), "done");
            let s = board(
                json!([gone, worker("near", 8, Some("codex"), "working")]),
                json!([entry, other]),
            );
            let q = s.queue.first().unwrap();
            let status = bundles::row_status(&s, q, fleet::active_check(&s, q, fresh), fresh);
            let pet = queue(&s, q, &status);
            assert_eq!(
                pet.as_ref().and_then(|pet| Some((pet.act, pet.moving, pet.mark?))),
                expected,
                "{row}"
            );
            assert!(pet.is_none_or(|pet| pet.picture.id == "sheepdog"), "{row}");
            assert_eq!(
                (status.word.as_deref(), status.reason.as_deref()),
                (word, reason),
                "{row}"
            );
        }
    }
}

#[test]
fn drovers_pet_tells_what_a_moving_issue_without_an_agent_does() {
    let checking = Some((Act::Reviewing, true, Mark::Checking));
    let waiting = Some((Act::Idle, false, Mark::Waiting));
    let needs = Some((Act::Waiting, true, Mark::NeedsYou));
    check_rows([
        (
            "checks run",
            wait("checking", "checks running"),
            checking,
            Some("Checking"),
            None,
        ),
        (
            "no check slot",
            wait("checking", "heavy build slot busy"),
            waiting,
            None,
            Some("heavy build slot busy"),
        ),
        ("between steps", entry("review"), waiting, None, None),
        ("ready", entry("ready-to-merge"), waiting, Some("Ready to merge"), None),
        (
            "failed review",
            with("fix", &json!({"last_verdict": "FAIL"})),
            waiting,
            None,
            Some("Last review failed"),
        ),
        ("needs Guy", entry("waiting-ask"), needs, Some("Needs you"), None),
    ]);
}

#[test]
fn drovers_pet_sleeps_while_an_issue_is_held() {
    let held = Some((Act::Idle, false, Mark::Held));
    check_rows([
        (
            "held",
            wait("checking", "held behind #8 (both change a.rs)"),
            held,
            None,
            Some("held behind #8 (both change a.rs)"),
        ),
        (
            "landing paused",
            wait("ready-to-merge", "landing paused fleet-wide"),
            held,
            Some("Ready to merge"),
            Some("landing paused fleet-wide"),
        ),
        (
            "parked",
            wait("parked", "parked by guy"),
            held,
            Some("Parked"),
            Some("parked by guy"),
        ),
        (
            "blocked",
            with("impl", &json!({"blocked_by": [8]})),
            held,
            None,
            Some("Blocked by #8"),
        ),
        (
            "blocked checks",
            with("checking", &json!({"blocked_by": [8], "waiting": "checks running"})),
            held,
            None,
            Some("Blocked by #8"),
        ),
        (
            "draft",
            with("review", &json!({"pr_draft": true})),
            held,
            None,
            Some("Draft"),
        ),
    ]);
}

#[test]
fn an_issue_that_has_not_started_or_is_finished_has_no_pet() {
    check_rows([
        (
            "queued",
            wait("queued", "in-flight cap reached"),
            None,
            None,
            Some("in-flight cap reached"),
        ),
        (
            "queued and blocked",
            with("queued", &json!({"blocked_by": [8]})),
            None,
            None,
            Some("Blocked by #8"),
        ),
        ("finished", entry("merged"), None, None, None),
    ]);
}

#[test]
fn an_open_question_and_a_paused_repo_win_over_the_stage() {
    let mark = |s: &BoardSnapshot| queue_pet(s).and_then(|pet| pet.mark);
    let row = json!([with("checking", &json!({"waiting": "checks running"}))]);
    let mut s = board(json!([]), row);
    s.status = Some(serde_json::from_value(json!({"repos": [{"name": "atlas", "paused": true}]})).unwrap());
    assert_eq!(mark(&s), Some(Mark::Held));
    ask(&mut s);
    assert_eq!(mark(&s), Some(Mark::NeedsYou));
}

#[test]
fn a_bundle_member_checks_with_its_bundle() {
    let s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/bundles.json")).unwrap();
    let pet = |issue| {
        let q = s.queue.iter().find(|q| q.issue == issue).unwrap();
        queue(&s, q, &bundles::row_status(&s, q, false, true)).unwrap()
    };
    assert_eq!((pet(5).mark, pet(5).agent.as_str()), (Some(Mark::Checking), "Drover"));
    assert_eq!((pet(9).mark, pet(9).agent.as_str()), (Some(Mark::Waiting), "Drover"));
}

#[test]
fn a_held_bundle_member_says_so_because_its_row_does_not() {
    let mut s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/bundles.json")).unwrap();
    let items = s.status.iter_mut().flat_map(|status| &mut status.queue_items);
    items
        .filter_map(|item| item.batch.as_mut())
        .for_each(|batch| batch.state = "waiting".into());
    for q in &mut s.queue {
        q.waiting = Some("held behind #8".into());
    }
    for (issue, agent) in [(5, "Drover, held"), (9, "Drover")] {
        let q = s.queue.iter().find(|q| q.issue == issue).unwrap();
        let pet = queue(&s, q, &bundles::row_status(&s, q, false, true)).unwrap();
        assert_eq!((pet.mark, pet.agent.as_str()), (Some(Mark::Held), agent), "{issue}");
    }
}

#[test]
fn the_pet_says_a_state_only_when_the_row_does_not() {
    let name = |entry: Value| queue_pet(&board(json!([]), json!([entry]))).unwrap().agent;
    assert_eq!(name(entry("review")), "Drover, waiting");
    assert_eq!(name(entry("ready-to-merge")), "Drover");
    assert_eq!(
        name(with("review", &json!({"waiting": "heavy build slot busy"}))),
        "Drover"
    );
    assert_eq!(name(with("checking", &json!({"waiting": "checks running"}))), "Drover");
}

#[test]
fn badges_differ_when_everyone_has_the_same_pet() {
    let pets = json!({
        "pets": [{"id": "clawd", "name": "Clawd", "rows": 9, "sheet": "/api/v1/pets/clawd/sheet?v=1"}],
        "agents": {"claude": "clawd", "codex": "clawd", "drover": "clawd"}, "default": "horse",
    });
    let show = |lanes: Value, entry: Value| {
        let mut s = board(lanes, json!([entry]));
        s.pets = Some(serde_json::from_value(pets.clone()).unwrap());
        let pet = queue_pet(&s).unwrap();
        assert_eq!(pet.picture.id, "clawd");
        pet.mark.map(|mark| (mark.icon(), mark.tone(), mark.dim()))
    };
    let shown = [
        show(json!([worker("a", 7, Some("claude"), "working")]), entry("impl")),
        show(json!([]), with("checking", &json!({"waiting": "checks running"}))),
        show(json!([]), entry("review")),
        show(json!([]), entry("parked")),
        show(json!([]), entry("waiting-ask")),
    ];
    let expected = [
        None,
        Some((Icon::Setup, Tone::Cyan, false)),
        Some((Icon::Jobs, Tone::Muted, true)),
        Some((Icon::Pause, Tone::Muted, true)),
        Some((Icon::Alert, Tone::Need, false)),
    ];
    assert_eq!(shown, expected);
}

#[test]
fn a_held_pet_sleeps_and_a_checking_one_moves_slowly() {
    assert_eq!(pose(Act::Idle, Some(Mark::Held), false, 0), pets::NAP);
    assert_eq!(pose(Act::Idle, Some(Mark::Waiting), false, 900).column, 0);
    let column = |mark, ms| pose(Act::Reviewing, mark, true, ms).column;
    assert_eq!(
        [250, 270, 1300, 1320, 1810].map(|ms| column(Some(Mark::Checking), ms)),
        [0, 1, 4, 5, 0]
    );
    assert_eq!([140, 160].map(|ms| column(None, ms)), [0, 1]);
    assert_eq!(pose(Act::Reviewing, Some(Mark::Checking), false, 900).column, 0);
    let hop = pose(Act::Waiting, Some(Mark::NeedsYou), true, 250);
    assert_eq!(hop, pets::pose(Act::Waiting, true, 250));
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
