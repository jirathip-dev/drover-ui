use drover_protocol::BoardSnapshot;
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Value, json};

use super::test_board;

const STAGES: [&str; 13] = [
    "queued",
    "design",
    "architect",
    "impl",
    "checking",
    "review",
    "fix",
    "verify",
    "ready-to-merge",
    "merged",
    "closed",
    "parked",
    "waiting-ask",
];
const STATES: [&str; 10] = [
    "running",
    "working",
    "starting",
    "blocked",
    "waiting-approval",
    "rate-limited",
    "done",
    "failed",
    "stopped",
    "unknown",
];
const WAITS: [&str; 10] = [
    "",
    "blocked by #1, #2",
    "blocked by #3",
    "checks running",
    "held behind PR #9",
    "in-flight cap reached",
    "lane working",
    "repo paused",
    "paused",
    "no slot",
];

const BATCHES: [(&str, &str); 3] = [("b1", "checking"), ("b2", "forming"), ("b3", "landing")];

pub(crate) fn repo() -> impl Strategy<Value = &'static str> {
    select(vec!["a", "b"])
}

pub(crate) fn issue() -> impl Strategy<Value = u64> {
    1..6_u64
}

fn maybe<T: std::fmt::Debug + Clone>(some: impl Strategy<Value = T>) -> impl Strategy<Value = Option<T>> {
    prop::option::weighted(0.3, some)
}

fn queued() -> impl Strategy<Value = Value> {
    let work = (
        select(STAGES.to_vec()),
        maybe(select(WAITS.to_vec())),
        vec(issue(), 0..3),
    );
    let links = (
        maybe(1..9_u64),
        prop::bool::weighted(0.2),
        maybe(select(vec!["l1", "l2"])),
    );
    let order = (
        0..9_i64,
        0..3_i64,
        maybe(select(BATCHES.to_vec())),
        maybe(select(vec!["PASS", "FAIL"])),
    );
    (work, links, order, maybe(select(vec!["law", "conflict", "odd_code"]))).prop_map(
        |((stage, waiting, blocked_by), (pr, draft, lane), (position, updated_at, batch, verdict), alone)| {
            json!({
                "stage": stage, "waiting": waiting, "blocked_by": blocked_by, "pr_number": pr, "pr_draft": draft,
                "lane": lane, "position": position, "updated_at": updated_at, "last_verdict": verdict,
                "batch": batch.map(|(id, state)| json!({ "id": id, "state": state })),
                "checks_alone": alone.map(|code| json!({ "code": code, "reason": "" })),
            })
        },
    )
}

pub(crate) fn queue() -> impl Strategy<Value = Vec<Value>> {
    prop::collection::btree_map((repo(), issue()), queued(), 0..8).prop_map(|entries| {
        let named = |((repo, issue), entry)| test_board::with(entry, &json!({ "repo": repo, "issue": issue }));
        entries.into_iter().map(named).collect()
    })
}

fn lane(name: usize) -> impl Strategy<Value = Value> {
    let role = select(vec!["impl", "fix", "review", "rev", "verify", "architect", "job"]);
    let agent = select(vec!["claude", "codex-acp", "Gemini", "antigravity", " "]);
    let at = (maybe(repo()), maybe(0..6_u64), maybe(select(vec![0, 1, 137])));
    (at, select(STATES.to_vec()), maybe(role), maybe(agent), maybe(0..4_i64)).prop_map(
        move |((repo, issue, exit), state, role, acp, since)| {
            json!({
                "name": format!("l{name}"), "repo": repo.unwrap_or("a"), "issue": issue.or(Some(1)), "state": state,
                "role": role, "acp": acp, "exit": exit, "since": since,
            })
        },
    )
}

pub(crate) fn lanes() -> impl Strategy<Value = Vec<Value>> {
    (lane(1), lane(2), lane(3), 0..4_usize)
        .prop_map(|(one, two, three, count)| [one, two, three].into_iter().take(count).collect())
}

fn asks() -> impl Strategy<Value = Vec<Value>> {
    let ask = (repo(), maybe(issue()), any::<bool>()).prop_map(|(repo, issue, open)| {
        json!({
            "id": format!("q-{repo}"), "repo": repo, "issue": issue, "question": "Ship it?",
            "status": if open { "open" } else { "answered" }, "created_at": 1,
        })
    });
    vec(ask, 0..3)
}

fn issues() -> impl Strategy<Value = Vec<Value>> {
    let labels = select(vec![vec![], vec!["epic:one"], vec!["bug", "epic:two"]]);
    let issue = (repo(), issue(), labels).prop_map(|(repo, number, labels)| {
        json!({ "repo": repo, "number": number, "title": format!("title {number}"), "state": "open", "labels": labels })
    });
    vec(issue, 0..6)
}

fn done() -> impl Strategy<Value = Vec<Value>> {
    let item = (repo(), issue(), 0..200_i64)
        .prop_map(|(repo, issue, merged_at)| json!({ "repo": repo, "issue": issue, "merged_at": merged_at }));
    vec(item, 0..5)
}

fn repos() -> impl Strategy<Value = Value> {
    (any::<bool>(), any::<bool>())
        .prop_map(|(a, b)| json!({ "now": 100, "repos": [{ "name": "a", "paused": a }, { "name": "b", "paused": b }] }))
}

pub(crate) fn pets() -> impl Strategy<Value = Value> {
    let id = || select(vec!["horse", "sheepdog", "fox", "cat"]);
    let sheet = prop_oneof![
        3 => "[a-z]{1,3}".prop_map(|name| format!("/api/v1/pets/{name}/sheet")),
        1 => select(vec!["https://elsewhere.example/x.png".to_owned(), String::new()]),
    ];
    let pet = (sheet, select(vec!["", " ", "Fox"])).prop_map(|(sheet, name)| json!({ "sheet": sheet, "name": name }));
    let pets = prop::collection::btree_map(id(), pet, 0..4).prop_map(|pets| {
        let named = |(id, pet)| test_board::with(pet, &json!({ "id": id }));
        pets.into_iter().map(named).collect::<Vec<_>>()
    });
    let agents = prop::collection::btree_map(select(vec!["claude", "codex", "gemini", "drover"]), id(), 0..4);
    (pets, agents, id())
        .prop_map(|(pets, agents, default)| json!({ "pets": pets, "agents": agents, "default": default }))
}

pub(crate) fn board() -> impl Strategy<Value = BoardSnapshot> {
    let work = (queue(), lanes(), asks(), issues(), done());
    (work, prop::option::weighted(0.8, repos()), maybe(pets())).prop_map(
        |((queue, lanes, asks, issues, recent_done), status, pets)| {
            test_board::board(json!({
                "fetched_at": 100, "queue": queue, "lanes": lanes, "asks": asks, "issues": issues,
                "recent_done": recent_done, "status": status, "pets": pets,
            }))
        },
    )
}
