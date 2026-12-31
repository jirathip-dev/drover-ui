use std::error::Error;

use drover_presentation::{bundles, fleet};
use drover_protocol::BoardSnapshot;
use serde_json::{Value, json};

const REPOS: u64 = 6;
const QUEUED: u64 = 120;
const LANES: u64 = 40;
const EXTERNAL: u64 = 8;
const DRAFT_EVERY: u64 = 5;
const MEMBERS: u64 = 4;
const BATCHED_REPOS: u64 = 2;
const STAGES: [&str; 6] = ["queued", "impl", "checking", "review", "ready-to-merge", "waiting-ask"];
const KINDS: [&str; 5] = ["merged", "pr-opened", "verdict", "lane-started", "needs-decision"];

fn pick(names: &[&'static str], n: u64) -> &'static str {
    names
        .iter()
        .cycle()
        .nth(usize::try_from(n).unwrap_or_default())
        .copied()
        .unwrap_or_default()
}

pub fn repo(n: u64) -> String {
    format!("repo-{}", n % REPOS)
}

fn events(newest: u64, count: u64) -> Vec<Value> {
    (0..count)
        .map(|back| {
            let seq = newest - back;
            json!({
                "seq": seq, "ts": 1_790_000_000 + seq, "repo": repo(seq), "issue": seq % QUEUED,
                "kind": pick(&KINDS, seq), "actor": "drover",
                "data": { "pr": seq, "sha": format!("{seq:040x}"), "body": "PASS: every check is green" },
            })
        })
        .collect()
}

fn batch(n: u64) -> Option<Value> {
    let state = match pick(&STAGES, n) {
        "checking" => "checking",
        "ready-to-merge" => "landing",
        _ => return None,
    };
    let id = n / REPOS / MEMBERS;
    let members: Vec<Value> = (0..MEMBERS)
        .map(|member| n % REPOS + (id * MEMBERS + member) * REPOS)
        .map(|issue| json!({ "issue": issue, "pr": 1_000 + issue }))
        .collect();
    Some(json!({ "id": format!("batch-{id}"), "state": state, "since": 1_790_000_000, "members": members }))
}

fn external_prs(repo: u64) -> Vec<Value> {
    (0..EXTERNAL)
        .map(|n| {
            json!({
                "number": 5_000 + n, "title": format!("Keep pull request {n} readable"), "head_branch": format!("fix-{n}"),
                "base_branch": "staging", "draft": n % 2 == 0, "url": format!("https://example.com/{n}"),
                "issue": (n % 4 != 3).then_some(repo + n * REPOS),
            })
        })
        .collect()
}

pub fn board_json(newest: u64, count: u64) -> Value {
    let queue: Vec<Value> = (0..QUEUED)
        .map(|n| {
            json!({
                "repo": repo(n), "issue": n, "position": QUEUED - n, "stage": pick(&STAGES, n),
                "title": format!("Keep row {n} readable"), "pr_number": 1_000 + n, "updated_at": 1_790_000_000,
                "blocked_by": if n % 4 == 0 { vec![n + 1] } else { vec![] },
                "pr_draft": n % DRAFT_EVERY == 0, "batch": batch(n),
            })
        })
        .collect();
    let lanes: Vec<Value> = (0..LANES)
        .map(|n| {
            json!({
                "name": format!("lane-{n}"), "repo": repo(n), "issue": n, "role": "impl", "state": "working",
                "cwd": "/work", "model": "model-id", "effort": "high", "since": 1_790_000_000, "tok_s": 40 + n,
            })
        })
        .collect();
    let issues: Vec<Value> = (0..QUEUED)
        .map(|n| json!({ "repo": repo(n), "number": n, "title": format!("Keep row {n} readable"), "labels": [], "state": "open" }))
        .collect();
    let repos: Vec<Value> = (0..REPOS)
        .map(|n| json!({ "name": repo(n), "integration": "staging", "external_prs": external_prs(n) }))
        .collect();
    json!({ "status": { "repos": repos }, "queue": queue, "lanes": lanes, "issues": issues, "events": events(newest, count) })
}

pub fn draws(s: &BoardSnapshot) -> Result<(), Box<dyn Error>> {
    let (drafts, external): (Vec<_>, Vec<_>) = fleet::pull_rows(s).into_iter().partition(|row| row.tracked);
    let bundles = bundles::bundles(s);
    let whole = bundles.iter().filter(|bundle| bundle.size == MEMBERS).count();
    let drawn = [drafts.len(), external.len(), bundles.len(), whole];
    let wanted = [
        QUEUED / DRAFT_EVERY,
        REPOS * EXTERNAL,
        BATCHED_REPOS * QUEUED / REPOS / MEMBERS,
        BATCHED_REPOS * QUEUED / REPOS / MEMBERS,
    ];
    if drawn.iter().map(|&n| u64::try_from(n).ok()).eq(wanted.map(Some)) {
        return Ok(());
    }
    Err(
        format!("the board draws {drawn:?} drafts, external pull requests, bundles and whole bundles, not {wanted:?}")
            .into(),
    )
}
