use drover_protocol::icons::Icon;
use drover_protocol::{BoardSnapshot, IssueStage};
use serde_json::{Value, json};

use crate::Tone;
use crate::board::LaneGroup;
use crate::fleet::*;
use crate::signal::{NEEDS_YOU, Signal};
use crate::test_board::{board, event, lane, queued, with};

fn ask(repo: &str, issue: u64, status: &str) -> Value {
    json!({ "id": "a", "repo": repo, "issue": issue, "question": "Ship it?", "status": status })
}

fn repo(over: &Value) -> BoardSnapshot {
    let app = with(json!({ "name": "app" }), over);
    board(json!({ "status": { "repos": [{ "name": "web", "paused": true }, app] } }))
}

#[test]
fn a_repo_is_paused_only_by_its_own_flag() {
    let s = repo(&json!({}));
    assert_eq!(
        ["web", "app", "none"].map(|name| repo_paused(&s, name)),
        [true, false, false]
    );
}

#[test]
fn an_ask_is_open_only_for_its_own_issue() {
    let s = board(json!({ "asks": [ask("app", 1, "open"), ask("app", 2, "answered")] }));
    let open = [("app", 1), ("app", 2), ("web", 1), ("app", 3)].map(|(repo, n)| open_ask(&s, repo, n).is_some());
    assert_eq!(open, [true, false, false, false]);
}

#[test]
fn parked_and_dependent_issues_are_blocked_until_they_end() {
    let s = board(json!({ "queue": [
        { "repo": "app", "issue": 1, "stage": "parked" },
        { "repo": "app", "issue": 2, "blocked_by": [1, 3] },
        { "repo": "app", "issue": 3 },
        { "repo": "app", "issue": 4, "stage": "merged", "blocked_by": [3] },
        { "repo": "app", "issue": 5 },
    ] }));
    assert_eq!(blocked_count(&s), 2);
}

#[test]
fn the_summary_counts_live_lanes_open_asks_waiting_and_merged_work() {
    let parts = json!({
        "lanes": [{ "name": "a", "state": "running" }, { "name": "b", "state": "exited" }],
        "asks": [ask("app", 1, "open"), ask("app", 2, "open"), ask("app", 3, "answered")],
        "queue": [
            { "repo": "app", "issue": 1 }, { "repo": "app", "issue": 2 }, { "repo": "app", "issue": 3 },
            { "repo": "app", "issue": 4, "lane": "a" }, { "repo": "app", "issue": 5, "stage": "impl" },
        ],
        "recent_done": [{ "repo": "app", "issue": 9, "merged_at": 0 }],
    });
    assert_eq!(summary(&board(parts.clone())), [1, 2, 3, 1]);
    assert_eq!(
        summary(&board(with(
            parts,
            &json!({ "stats": { "queued": 7, "done_today": 8 } })
        ))),
        [1, 2, 7, 8]
    );
}

#[test]
fn a_repo_has_work_when_any_one_source_says_so() {
    let has = |fields: Value, parts: Value| {
        let mut s = board(parts);
        s.status = repo(&fields).status;
        has_work(&s, &s.status.as_ref().unwrap().repos[1])
    };
    let issue = |over: Value| json!({ "issues": [with(json!({ "repo": "app", "number": 1, "title": "t", "state": "open", "pr_number": 2 }), &over)] });
    let queue = |over: Value| json!({ "queue": [with(json!({ "repo": "app", "issue": 1 }), &over)] });
    let lanes =
        |over: Value| json!({ "lanes": [with(json!({ "name": "a", "repo": "app", "state": "running" }), &over)] });
    let asks = |repo: &str, status: &str| json!({ "asks": [ask(repo, 1, status)] });
    for (fields, parts) in [
        (json!({ "queued": 1 }), json!({})),
        (json!({ "open_asks": 1 }), json!({})),
        (json!({ "external_prs": [{ "number": 1 }] }), json!({})),
        (json!({}), issue(json!({}))),
        (json!({}), issue(json!({ "stage": "impl" }))),
        (json!({}), queue(json!({}))),
        (json!({}), queue(json!({ "stage": "impl", "pr_number": 3 }))),
        (json!({}), lanes(json!({}))),
        (json!({}), asks("app", "open")),
    ] {
        assert!(has(fields.clone(), parts.clone()), "{fields} {parts}");
    }
    for parts in [
        json!({}),
        issue(json!({ "repo": "web" })),
        issue(json!({ "state": "closed" })),
        issue(json!({ "pr_number": null })),
        issue(json!({ "stage": "merged" })),
        queue(json!({ "repo": "web" })),
        queue(json!({ "stage": "impl" })),
        queue(json!({ "stage": "closed", "pr_number": 3 })),
        lanes(json!({ "repo": "web" })),
        lanes(json!({ "state": "exited" })),
        asks("web", "open"),
        asks("app", "answered"),
    ] {
        assert!(!has(json!({}), parts.clone()), "{parts}");
    }
}

#[test]
fn dependencies_are_split_by_what_is_known_of_each_once() {
    let s = board(json!({
        "queue": [{ "repo": "app", "issue": 1 }, { "repo": "app", "issue": 2, "stage": "closed" }, { "repo": "web", "issue": 4 }],
        "status": { "recent_done": [{ "repo": "app", "issue": 3 }, { "repo": "web", "issue": 5 }] },
    }));
    let q = queued(
        9,
        &json!({ "blocked_by": [1, 2, 3, 4, 1, 5], "waiting": " blocked by #6 (soon), #7x9, #x, #1" }),
    );
    let found = dependencies(&s, &q);
    assert_eq!(
        (found.pending, found.completed, found.unknown),
        (vec![1, 6, 7], vec![2, 3], vec![4, 5])
    );
    let free = queued(9, &json!({ "waiting": "held behind #6" }));
    assert_eq!(dependencies(&s, &free), Dependencies::default());
}

#[test]
fn a_merged_record_comes_from_the_snapshot_the_status_then_the_event() {
    let mut s = board(json!({
        "recent_done": [{ "repo": "app", "issue": 2, "merged_at": 1 }],
        "status": { "recent_done": [{ "repo": "app", "issue": 2, "merged_at": 2 }, { "repo": "web", "issue": 1, "merged_at": 3 }] },
    }));
    let mut other_repo = event(7, "merged", &json!({}));
    other_repo.repo = "web".to_owned();
    let mut other_issue = event(8, "merged", &json!({}));
    other_issue.issue = Some(5);
    s.events = vec![
        other_repo,
        other_issue,
        event(5, "queued", &json!({})),
        event(6, "merged", &json!({})),
    ];
    let at = |repo: &str, n: u64| merged(&s, repo, n).map(|done| done.merged_at);
    assert_eq!(
        [at("app", 2), at("web", 1), at("app", 1), at("web", 2)],
        [Some(1), Some(3), Some(60), None]
    );
}

#[test]
fn a_title_and_a_pull_request_use_the_first_source_that_has_one() {
    let parts = json!({
        "issues": [
            { "repo": "web", "number": 1, "title": "other", "pr_number": 90 },
            { "repo": "app", "number": 1, "title": "fleet", "pr_number": 11 },
        ],
        "queue": [{ "repo": "app", "issue": 1, "title": "queue", "pr_number": 10 }, { "repo": "app", "issue": 2, "title": "queue" }],
        "recent_done": [{ "repo": "app", "issue": 2, "title": "done", "pr_number": 12 }, { "repo": "app", "issue": 3, "title": "done" }],
    });
    let s = board(parts);
    assert_eq!(
        [1, 2, 3, 4].map(|n| issue_title(&s, "app", n)),
        ["fleet", "queue", "done", "app#4"]
    );
    assert_eq!([1, 2, 3].map(|n| issue_pr(&s, "app", n)), [Some(10), Some(12), None]);
    assert_eq!(issue_pr(&s, "web", 1), Some(90));
    assert_eq!(refs(&[1, 22]), "#1, #22");
}

#[test]
fn a_wait_reason_is_a_hold_and_not_ordinary_progress() {
    let reason = |over: Value| wait_reason(&queued(1, &over)).map(str::to_owned);
    for (waiting, shown) in [
        (" no slot ", Some("no slot")),
        (" ", None),
        ("lane working on it", None),
        ("checks running", None),
        ("running checks", None),
        ("checks in progress", None),
        ("blocked by #2", Some("blocked by #2")),
    ] {
        assert_eq!(reason(json!({ "waiting": waiting })).as_deref(), shown, "{waiting}");
    }
    assert_eq!(reason(json!({ "waiting": "blocked by #2", "blocked_by": [2] })), None);
    assert_eq!(
        reason(json!({ "waiting": "no slot", "blocked_by": [2] })).as_deref(),
        Some("no slot")
    );
    assert_eq!(reason(json!({})), None);
}

#[test]
fn a_pull_request_waits_while_it_is_a_draft_held_or_blocked() {
    let s = board(json!({ "queue": [{ "repo": "app", "issue": 5 }] }));
    let waits = |over: Value| pr_wait(&s, &queued(1, &with(json!({ "pr_number": 3 }), &over)));
    assert!(waits(json!({ "pr_draft": true })));
    assert!(waits(json!({ "waiting": "no slot" })));
    assert!(waits(json!({ "blocked_by": [5] })));
    assert!(!waits(json!({})));
    assert!(!waits(json!({ "pr_draft": true, "stage": "merged" })));
    assert!(!waits(json!({ "pr_draft": true, "pr_number": null })));
}

#[test]
fn a_check_is_active_only_when_it_holds_a_runner() {
    let holder = |over: Value| {
        let slot = with(
            json!({ "repo": "app", "issue": 1, "lane": "a", "role": "check" }),
            &over,
        );
        json!({ "status": { "heavy": { "holders": [slot] } } })
    };
    let active = |parts: Value, over: Value, fresh: bool| {
        active_check(
            &board(parts),
            &queued(1, &with(json!({ "stage": "checking" }), &over)),
            fresh,
        )
    };
    for role in ["check", "checks", "checking"] {
        assert!(active(holder(json!({ "role": role })), json!({}), true), "{role}");
        assert!(
            active(holder(json!({ "role": role })), json!({ "waiting": " " }), true),
            "{role}"
        );
    }
    for other in [
        json!({ "role": "impl" }),
        json!({ "repo": "web" }),
        json!({ "issue": 2 }),
    ] {
        assert!(!active(holder(other.clone()), json!({}), true), "{other}");
    }
    let running = json!({ "waiting": " checks running " });
    assert!(active(json!({}), running.clone(), true));
    assert!(!active(json!({}), running.clone(), false));
    assert!(!active(
        json!({}),
        with(running.clone(), &json!({ "stage": "review" })),
        true
    ));
    assert!(!active(
        json!({}),
        with(running.clone(), &json!({ "pr_draft": true })),
        true
    ));
    assert!(!active(
        json!({ "asks": [ask("app", 1, "open")] }),
        running.clone(),
        true
    ));
    assert!(!active(
        json!({ "status": { "repos": [{ "name": "app", "paused": true }] } }),
        running,
        true
    ));
    assert!(!active(holder(json!({})), json!({ "waiting": "no slot" }), true));
}

#[test]
fn a_lane_signal_shows_the_worst_thing_first() {
    let signal = |over: Value, parts: Value| lane_row(&board(parts), &lane("a", &over), true).signal;
    for (over, icon, label, worded) in [
        (json!({ "state": "waiting-approval" }), Icon::Alert, NEEDS_YOU, true),
        (json!({ "state": "exited", "exit": 1 }), Icon::Cross, "Failed", true),
        (json!({ "state": "done", "exit": 1 }), Icon::Cross, "Failed", true),
        (json!({ "state": "ended", "exit": 1 }), Icon::Cross, "Failed", true),
        (json!({ "state": "killed" }), Icon::Cross, "Killed", true),
        (json!({ "state": "odd", "exit": 2 }), Icon::Cross, "Odd", true),
        (
            json!({ "state": "running", "exit": 2, "role": "impl" }),
            Icon::Code,
            "Building",
            false,
        ),
        (json!({ "state": "rate-limited" }), Icon::Pause, "Rate limited", true),
        (
            json!({ "state": "running", "role": "impl" }),
            Icon::Code,
            "Building",
            false,
        ),
        (json!({ "state": "stopped" }), Icon::Pause, "Stopped", true),
        (json!({ "state": "asleep" }), Icon::Pause, "Asleep", true),
        (json!({ "state": "exited", "exit": 0 }), Icon::Check, "Exited", false),
        (json!({ "state": "done", "exit": 143 }), Icon::Check, "Done", false),
        (json!({ "state": "ended" }), Icon::Check, "Ended", false),
        (json!({ "state": "odd" }), Icon::Dot, "Odd", true),
    ] {
        let expected = if worded {
            Signal::worded(icon, label)
        } else {
            Signal::quiet(icon, label)
        };
        assert_eq!(signal(over.clone(), json!({})), expected, "{over}");
    }
    let held = json!({ "queue": [{ "repo": "app", "issue": 1, "waiting": "paused" }] });
    assert_eq!(signal(json!({}), held), Signal::worded(Icon::Pause, "Waiting"));
}

#[test]
fn a_row_names_its_issue_job_or_lane() {
    let parts = json!({
        "issues": [{ "repo": "app", "number": 1, "title": "Fleet title" }],
        "queue": [{ "repo": "app", "issue": 1, "title": "Queue title" }, { "repo": "app", "issue": 2, "title": "Queue title" }],
        "jobs": [{ "repo": "app", "job": "nightly", "active_lane": "job-lane" }],
    });
    let s = board(parts);
    let named = |name: &str, over: Value| {
        let row = lane_row(&s, &lane(name, &over), true);
        (row.title, row.reference)
    };
    let pair = |title: &str, reference: &str| (title.to_owned(), reference.to_owned());
    assert_eq!(named("a", json!({})), pair("Fleet title", "app#1"));
    assert_eq!(named("a", json!({ "issue": 2 })), pair("Queue title", "app#2"));
    assert_eq!(named("a", json!({ "issue": 3 })), pair("", "app#3"));
    assert_eq!(named("job-lane", json!({ "issue": null })), pair("nightly", "app"));
    assert_eq!(named("a", json!({ "issue": null })), pair("a", "app"));
    assert_eq!(named("a", json!({ "repo": null })), pair("a", ""));
}

#[test]
fn a_row_says_why_a_lane_waits_and_stops_moving() {
    let row = |over: Value, parts: Value, fresh: bool| lane_row(&board(parts), &lane("a", &over), fresh);
    let queue = |over: Value| json!({ "queue": [with(json!({ "repo": "app", "issue": 1 }), &over)] });
    let moving = |over: Value, parts: Value| row(over, parts, true).moving;
    let asked = row(json!({}), json!({ "asks": [ask("app", 1, "open")] }), true);
    assert_eq!(
        (asked.state.as_str(), asked.reason.as_deref(), asked.tone),
        ("Waiting", Some("Ship it?"), Tone::Need)
    );
    assert_eq!((asked.group, asked.moving), (LaneGroup::Needs, false));
    let held = row(json!({}), queue(json!({ "waiting": "paused" })), true);
    assert_eq!(
        (held.state.as_str(), held.reason.as_deref(), held.tone),
        ("Waiting", Some("paused"), Tone::Muted)
    );
    let limited = row(json!({ "state": "rate-limited" }), json!({}), true);
    assert_eq!((limited.state.as_str(), limited.reason), ("rate limited", None));
    let ended = row(
        json!({ "state": "exited" }),
        queue(json!({ "waiting": "paused" })),
        true,
    );
    assert_eq!((ended.state.as_str(), ended.group), ("exited", LaneGroup::Recent));
    let owner = row(json!({}), queue(json!({ "stage": "waiting-ask" })), true);
    assert_eq!(
        (owner.state.as_str(), owner.tone, owner.moving),
        ("running", Tone::Need, false)
    );

    assert!(moving(json!({}), json!({})) && moving(json!({}), queue(json!({ "stage": "impl" }))));
    assert!(!row(json!({}), json!({}), false).moving);
    assert!(!moving(json!({ "exit": 0 }), json!({})));
    assert!(!moving(json!({ "role": "queued" }), json!({})));
    assert!(!moving(
        json!({}),
        json!({ "status": { "repos": [{ "name": "app", "paused": true }] } })
    ));
    for stage in [IssueStage::Parked, IssueStage::Merged, IssueStage::Closed] {
        assert!(
            !moving(json!({ "role": "impl" }), queue(json!({ "stage": stage }))),
            "{stage:?}"
        );
    }
}

#[test]
fn a_job_moves_with_its_own_lane() {
    let s = board(json!({ "lanes": [{ "name": "a", "state": "running" }, { "name": "b", "state": "exited" }] }));
    assert_eq!(
        [Some("a"), Some("b"), Some("c"), None].map(|name| job_moving(&s, name, true)),
        [true, false, false, false]
    );
    assert!(!job_moving(&s, Some("a"), false));
}

fn details(over: &Value, parts: Value) -> Vec<LaneField> {
    lane_row(&board(parts), &lane("a", over), true).details
}

#[test]
fn a_row_carries_every_detail_in_order() {
    let over = json!({
        "role": "rev", "acp": " anthropic ", "account": " main ", "model": "m1", "effort": "high", "tok_s": 5,
        "rss_bytes": 2048, "cpu_pct": 0, "exit": 1, "runs_on": { "name": "Mini", "place": "host" },
    });
    let parts = json!({
        "queue": [{ "repo": "app", "issue": 1, "stage": "impl", "pr_number": 3 }],
        "status": { "repos": [{ "name": "app", "paused": true }] },
    });
    let labels = |fields: &[LaneField]| fields.iter().map(|field| field.label.clone()).collect::<Vec<_>>();
    let found = details(&over, parts);
    assert_eq!(
        labels(&found),
        [
            "Repo paused",
            "review",
            "impl",
            "PR #3",
            "claude/main",
            "m1",
            "high",
            "5 tok/s",
            "2K",
            "0% CPU",
            "Exit 1"
        ]
    );
    let detail_only: Vec<_> = found
        .iter()
        .filter(|field| field.detail_only)
        .map(|field| field.label.as_str())
        .collect();
    assert_eq!(detail_only, ["review", "impl", "2K", "0% CPU"]);
    let on = details(&json!({ "runs_on": { "name": "Mini", "place": "host" } }), json!({}));
    assert_eq!(
        (labels(&on), on[0].spoken.as_deref()),
        (vec!["Mini".to_owned()], Some("Runs on Mini, host machine"))
    );
    assert_eq!(on[0].icon, Some(Icon::Host));
}

#[test]
fn a_zero_rate_or_size_is_left_out_and_an_exit_has_the_tone_of_its_code() {
    assert_eq!(
        details(&json!({ "tok_s": 0, "rss_bytes": 0, "effort": "" }), json!({})),
        []
    );
    for (code, tone) in [(0, Tone::Ok), (1, Tone::Bad), (143, Tone::Muted)] {
        assert_eq!(details(&json!({ "exit": code }), json!({}))[0].tone, tone, "{code}");
    }
}

#[test]
fn an_identity_joins_the_provider_and_the_account_without_repeating_either() {
    for (acp, account, label, glyph) in [
        ("claude", "", "claude", Icon::Claude),
        ("", "main", "main", drover_protocol::icons::provider("main")),
        ("codex", "main", "codex/main", drover_protocol::icons::provider("codex")),
        (
            "codex",
            "claude/main",
            "claude/main",
            drover_protocol::icons::provider("codex"),
        ),
        (
            "",
            "claude/main",
            "claude/main",
            drover_protocol::icons::provider("claude/main"),
        ),
    ] {
        let found = details(&json!({ "acp": acp, "account": account }), json!({}));
        assert_eq!(
            (found[0].label.as_str(), found[0].icon),
            (label, Some(glyph)),
            "{acp} {account}"
        );
    }
}

#[test]
fn a_role_and_a_stage_are_shown_only_when_the_icon_does_not_say_them() {
    let shown = |over: Value, stage: &str, state: &str| {
        let parts = json!({ "queue": [{ "repo": "app", "issue": 1, "stage": stage }] });
        let found = details(&with(over, &json!({ "state": state })), parts);
        found
            .into_iter()
            .map(|field| (field.label, field.detail_only))
            .collect::<Vec<_>>()
    };
    let pair = |label: &str, hidden: bool| (label.to_owned(), hidden);
    assert_eq!(
        shown(json!({ "role": "arch" }), "architect", "running"),
        [pair("architect", true)]
    );
    assert_eq!(
        shown(json!({ "role": "arch" }), "impl", "exited"),
        [pair("architect", false), pair("impl", true)]
    );
    assert_eq!(shown(json!({}), "impl", "running"), [pair("impl", true)]);
    assert_eq!(shown(json!({}), "impl", "exited"), [pair("impl", false)]);
}

#[test]
fn a_pull_request_can_be_linked_only_to_a_free_open_issue() {
    let hold = |parts: Value, issue: Option<u64>| {
        let prs = json!([{ "number": 7, "title": "T", "head_branch": "b", "url": "u", "draft": true, "issue": issue }]);
        let mut s = board(parts);
        s.status = repo(&json!({ "external_prs": prs })).status;
        let rows = pull_rows(&s);
        let row = rows.iter().find(|row| row.number == 7).unwrap();
        assert_eq!(
            (
                row.repo.as_str(),
                row.title.as_str(),
                row.branch.as_str(),
                row.url.as_str()
            ),
            ("app", "T", "b", "u")
        );
        assert!(row.draft && !row.tracked);
        assert_eq!(row.link_target(), issue.filter(|_| row.hold.is_none()));
        row.hold.clone()
    };
    let open = json!({ "issues": [{ "repo": "app", "number": 1, "title": "t", "state": "open" }] });
    let and = |extra: Value| with(open.clone(), &extra);
    let queue = |over: Value| and(json!({ "queue": [with(json!({ "repo": "app", "issue": 1 }), &over)] }));
    let live = |over: Value| {
        and(json!({ "lanes": [with(json!({ "name": "a", "repo": "app", "issue": 1, "state": "running" }), &over)] }))
    };
    assert_eq!(hold(json!({}), None).as_deref(), Some("No linked issue"));
    for (field, value) in [("state", json!("closed")), ("repo", json!("web")), ("number", json!(2))] {
        let mut parts = open.clone();
        parts["issues"][0][field] = value;
        assert_eq!(
            hold(parts, Some(1)).as_deref(),
            Some("Issue #1 closed or unavailable"),
            "{field}"
        );
    }
    assert_eq!(hold(live(json!({})), Some(1)).as_deref(), Some("Lane active for #1"));
    for free in [
        open.clone(),
        queue(json!({})),
        live(json!({ "repo": "web" })),
        live(json!({ "issue": 2 })),
        live(json!({ "state": "exited" })),
    ] {
        assert_eq!(hold(free, Some(1)), None);
    }
    assert_eq!(
        hold(queue(json!({ "waiting": "no slot" })), Some(1)).as_deref(),
        Some("no slot")
    );
    for taken in [
        json!({ "stage": "impl" }),
        json!({ "lane": "x" }),
        json!({ "pr_number": 9 }),
        json!({ "blocked_by": [2] }),
    ] {
        assert_eq!(
            hold(queue(taken), Some(1)).as_deref(),
            Some("Issue #1 already assigned or held")
        );
    }
}

#[test]
fn a_tracked_draft_is_listed_once_from_the_queue() {
    let mut s = board(json!({ "queue": [
        { "repo": "app", "issue": 1, "pr_number": 7, "pr_draft": true, "title": "T", "pr_url": "u", "waiting": "w" },
        { "repo": "app", "issue": 2, "pr_number": 8 },
        { "repo": "app", "issue": 3, "pr_number": 9, "pr_draft": true, "stage": "closed" },
        { "repo": "app", "issue": 4, "pr_draft": true },
        { "repo": "web", "issue": 5, "pr_number": 10 },
    ] }));
    s.status =
        repo(&json!({ "external_prs": [{ "number": 7 }, { "number": 8 }, { "number": 9 }, { "number": 10 }] })).status;
    let rows = pull_rows(&s);
    let shown: Vec<_> = rows.iter().map(|row| (row.number, row.tracked)).collect();
    assert_eq!(shown, [(9, false), (10, false), (7, true)]);
    let draft = &rows[2];
    assert_eq!(
        (
            draft.issue,
            draft.title.as_str(),
            draft.url.as_str(),
            draft.hold.as_deref()
        ),
        (Some(1), "T", "u", Some("w"))
    );
    assert_eq!(draft.link_target(), None);
    let mut free = draft.clone();
    free.hold = None;
    assert_eq!(free.link_target(), None);
}

#[test]
fn an_edge_leads_from_each_pending_prerequisite_of_active_work() {
    let s = board(json!({ "queue": [
        { "repo": "app", "issue": 1 },
        { "repo": "app", "issue": 2, "blocked_by": [1, 2] },
        { "repo": "app", "issue": 3, "blocked_by": [1], "stage": "merged" },
        { "repo": "web", "issue": 4, "waiting": "blocked by #5" },
    ] }));
    let shown = |repo: &str| {
        edges(&s, repo)
            .into_iter()
            .map(|e| (e.repo, e.prerequisite, e.dependent))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown(""), [("app".to_owned(), 1, 2), ("web".to_owned(), 5, 4)]);
    assert_eq!(shown("web"), [("web".to_owned(), 5, 4)]);
}
