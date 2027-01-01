use drover_protocol::BoardSnapshot;
use serde_json::{Value, json};

use crate::Tone;
use crate::fleet;
use crate::signal;
use crate::test_board::{board, event, lane, queued, with};
use crate::work::*;

#[test]
fn a_phase_moves_in_the_rhythm_of_its_work() {
    for (names, rhythm, cycle_ms) in [
        ("checking check checks", Rhythm::Steps, 1350),
        (
            "review rev reviewer verify spike design arch architect",
            Rhythm::Breathe,
            1800,
        ),
        (
            "ready-to-merge merged waiting-ask parked queued closed unknown",
            Rhythm::Wave,
            0,
        ),
        ("impl fix job other", Rhythm::Wave, fleet::BAR_CYCLE_MS),
    ] {
        for name in names.split(' ') {
            let found = phase(name);
            let icon = signal::stage(name).icon;
            assert_eq!(
                found,
                Phase {
                    icon,
                    tone: signal::tone(icon),
                    rhythm,
                    cycle_ms
                },
                "{name}"
            );
        }
    }
}

#[test]
fn a_lane_shows_its_role_its_stage_or_its_job() {
    let s = board(json!({ "jobs": [{ "repo": "app", "job": "sync", "active_lane": "busy" }] }));
    let shown = |name: &str, over: Value, stage: Option<&str>| {
        let q = stage.map(|stage| queued(1, &json!({ "stage": stage })));
        let (signal, work) = lane_work(&s, &lane(name, &over), q.as_ref());
        assert_eq!(work.icon, signal.icon);
        signal.label
    };
    assert_eq!(shown("a", json!({ "role": "fix" }), Some("review")), "Fixing");
    assert_eq!(shown("a", json!({ "role": "" }), Some("review")), "In review");
    assert_eq!(shown("a", json!({}), None), "Job");
    let nightly = json!({ "issue": null, "role": "nightly-sweep" });
    assert_eq!(shown("busy", nightly.clone(), None), "Nightly sweep");
    assert_eq!(shown("drv-app-job-x", nightly, None), "Nightly sweep");
    let icon = |name: &str, over: Value| {
        lane_work(&s, &lane(name, &with(json!({ "role": "fix" }), &over)), None)
            .0
            .icon
    };
    let (job, fix) = (signal::stage("job").icon, signal::stage("fix").icon);
    assert_eq!(icon("a", json!({ "issue": 0 })), job);
    assert_eq!(icon("busy", json!({ "issue": 1 })), fix);
    assert_eq!(icon("a", json!({ "issue": null })), fix);
    assert_eq!(icon("drv-app-job-x", json!({ "issue": null, "repo": "web" })), fix);
}

#[test]
fn a_status_says_that_it_runs_and_a_long_list_is_cut() {
    let lanes = json!({ "lanes": [{ "name": "a", "repo": "app", "issue": 1, "state": "running", "role": "impl" }] });
    let q = queued(1, &json!({ "stage": "impl" }));
    let labels = [true, false].map(|fresh| queue_status(&board(lanes.clone()), &q, false, fresh).signal().label);
    assert_eq!(labels, ["Building, running", "Building"]);
    assert_eq!(
        [&[][..], &[1], &[1, 2], &[1, 2, 3, 4]].map(brief_refs),
        ["", "#1", "#1, #2", "#1, #2 +2"]
    );
}

fn why(over: &Value, parts: &Value) -> (Option<String>, Tone) {
    let found = queue_status(&board(parts.clone()), &queued(1, over), false, true);
    (found.reason, found.reason_tone)
}

#[test]
fn a_reason_names_the_first_thing_that_holds_an_issue() {
    let none = json!({});
    let said = |text: &str, tone: Tone| (Some(text.to_owned()), tone);
    let asked = json!({ "asks": [{ "id": "a", "repo": "app", "issue": 1, "question": "?", "status": "open" }] });
    let pending = json!({ "queue": [{ "repo": "app", "issue": 5 }] });
    let everything = json!({ "blocked_by": [5, 6], "waiting": "no slot", "pr_draft": true, "last_verdict": " fail " });
    assert_eq!(
        why(&with(everything.clone(), &json!({ "stage": "waiting-ask" })), &asked),
        (None, Tone::Need)
    );
    assert_eq!(
        why(&everything, &with(pending.clone(), &asked)),
        said("Needs you", Tone::Need)
    );
    assert_eq!(why(&everything, &pending), said("Blocked by #5", Tone::Muted));
    assert_eq!(why(&everything, &none), said("no slot", Tone::Muted));
    let quiet = with(everything, &json!({ "waiting": "Queued" }));
    assert_eq!(why(&quiet, &none), said("Draft", Tone::Muted));
    let ready = with(quiet, &json!({ "pr_draft": false }));
    assert_eq!(why(&ready, &none), said("Last review failed", Tone::Bad));
    assert_eq!(
        why(&with(ready, &json!({ "last_verdict": "pass" })), &none),
        said("Depends on #5, #6", Tone::Muted)
    );
    assert_eq!(why(&none, &none), (None, Tone::Muted));
}

#[test]
fn work_moves_only_while_its_own_lane_does() {
    let lanes = |over: Value| {
        let own = json!({ "name": "a", "repo": "app", "issue": 1, "state": "running", "role": "impl" });
        json!({ "lanes": [with(own, &over)] })
    };
    let moving = |over: Value, parts: Value, checking: bool| {
        queue_status(
            &board(parts),
            &queued(1, &with(json!({ "stage": "impl" }), &over)),
            checking,
            true,
        )
        .moving
    };
    assert!(moving(json!({}), lanes(json!({})), false));
    assert!(moving(json!({ "lane": "a" }), lanes(json!({})), false));
    for (over, parts) in [
        (json!({ "lane": "b" }), lanes(json!({}))),
        (json!({}), lanes(json!({ "repo": "web" }))),
        (json!({}), lanes(json!({ "issue": 2 }))),
        (json!({}), lanes(json!({ "role": "review" }))),
        (json!({}), lanes(json!({ "state": "exited" }))),
        (json!({ "pr_draft": true }), lanes(json!({}))),
        (json!({ "waiting": "no slot" }), lanes(json!({}))),
        (
            json!({ "blocked_by": [5] }),
            with(lanes(json!({})), &json!({ "queue": [{ "repo": "app", "issue": 5 }] })),
        ),
        (json!({ "stage": "queued" }), lanes(json!({ "role": "queued" }))),
        (json!({ "stage": "unknown" }), lanes(json!({ "role": "other" }))),
    ] {
        assert!(!moving(over.clone(), parts, true), "{over}");
    }
    let checking = json!({ "stage": "checking" });
    assert!(moving(checking.clone(), json!({}), true));
    assert!(!moving(checking, lanes(json!({ "role": "check" })), false));
}

fn checked(kind: &str, seq: i64, head: &str) -> drover_protocol::EventRecord {
    event(
        seq,
        kind,
        &json!({ "head_sha": head, "tail": "ok rust/test (3s)\n1 gates passed" }),
    )
}

#[test]
fn a_check_starts_at_the_last_event_of_its_own_commit() {
    let started = |events: Vec<drover_protocol::EventRecord>, over: Value, checking: bool| {
        let s = BoardSnapshot {
            events,
            ..BoardSnapshot::default()
        };
        let q = queued(1, &with(json!({ "stage": "checking", "head_sha": "h1" }), &over));
        queue_status(&s, &q, checking, true).started
    };
    let start = || checked("checks-started", 5, "h1");
    assert_eq!(
        started(
            vec![
                checked("checks-pass", 3, "h1"),
                start(),
                checked("checks-started", 9, "h2")
            ],
            json!({}),
            true
        ),
        Some(50)
    );
    assert_eq!(
        started(
            vec![start(), event(8, "checks-odd", &json!({ "head_sha": "h1" }))],
            json!({}),
            true
        ),
        Some(50)
    );
    assert_eq!(started(vec![start()], json!({}), false), None);
    assert_eq!(started(vec![start()], json!({ "head_sha": "" }), true), None);
    assert_eq!(started(vec![start()], json!({ "pr_draft": true }), true), None);
    for ended in ["checks-pass", "checks-fail", "checks-error"] {
        assert_eq!(started(vec![start(), checked(ended, 6, "h1")], json!({}), true), None);
    }
    let mut undated = start();
    undated.ts = 0;
    let mut elsewhere = start();
    elsewhere.repo = "web".to_owned();
    let mut other = start();
    other.issue = Some(2);
    for wrong in [undated, elsewhere, other] {
        assert_eq!(started(vec![wrong], json!({}), true), None);
    }
}

#[test]
fn a_running_check_is_the_only_normal_stage_with_a_word() {
    let word = |over: Value| queue_status(&BoardSnapshot::default(), &queued(1, &over), true, true).word;
    assert_eq!(
        word(json!({ "stage": "checking", "waiting": "checks running" })).as_deref(),
        Some("Checking")
    );
    assert_eq!(word(json!({ "stage": "checking" })), None);
    assert_eq!(word(json!({ "stage": "parked" })).as_deref(), Some("Parked"));
    let blocked = board(json!({ "queue": [{ "repo": "app", "issue": 5 }] }));
    let q = queued(
        1,
        &json!({ "stage": "checking", "waiting": "checks running", "blocked_by": [5] }),
    );
    assert!(!checks_run(&blocked, &q) && checks_run(&BoardSnapshot::default(), &q));
}

#[test]
fn check_results_come_from_the_last_finished_run_and_say_when_they_are_old() {
    let events = [
        checked("checks-pass", 2, "0123456789abcdef"),
        checked("checks-fail", 1, "old"),
        checked("checks-started", 9, "new"),
    ];
    let heading = |q: Option<Value>| {
        let q = q.map(|over| queued(1, &over));
        checks(q.as_ref(), events.iter(), "app", 1).unwrap().heading
    };
    let head = "0123456789abcdef";
    assert_eq!(heading(None), "Checks · Passed 0123456789");
    assert_eq!(heading(Some(json!({ "head_sha": head }))), "Checks · Passed 0123456789");
    assert_eq!(heading(Some(json!({}))), "Checks · Passed 0123456789");
    assert_eq!(
        heading(Some(json!({ "head_sha": "other" }))),
        "Earlier checks · Passed 0123456789"
    );
    let again = json!({ "head_sha": head, "stage": "checking", "waiting": "checks running" });
    assert_eq!(heading(Some(again.clone())), "Earlier checks · Passed 0123456789");
    for over in [json!({ "stage": "review" }), json!({ "waiting": "no slot" })] {
        assert_eq!(heading(Some(with(again.clone(), &over))), "Checks · Passed 0123456789");
    }
    let found = checks(None, events[..1].iter(), "app", 1).unwrap();
    assert_eq!(
        (found.tone, found.summary.as_str(), found.gates.len()),
        (Tone::Ok, "1 gates passed", 1)
    );
    assert_eq!(found.tail, "ok rust/test (3s)\n1 gates passed");
    let failed = [event(1, "checks-fail", &json!({}))];
    let failed = checks(None, failed.iter(), "app", 1).unwrap();
    assert_eq!((failed.heading.as_str(), failed.tone), ("Checks · Failed", Tone::Bad));
    assert_eq!(checks(None, events.iter(), "web", 1), None);
    assert_eq!(checks(None, events.iter(), "app", 2), None);
}
