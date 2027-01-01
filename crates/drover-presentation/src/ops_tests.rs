use std::collections::HashSet;

use drover_protocol::{FleetIssue, JobInfo, JobMetric, RepoStatus, SetupSnapshot};
use serde_json::{Value, from_value, json};

use crate::Tone;
use crate::ops::*;
use crate::test_board::{event, lane, with};

const NOW: i64 = 1_000_000;

fn job(over: &Value) -> JobInfo {
    from_value(with(json!({ "repo": "app", "job": "sync", "enabled": true }), over)).unwrap()
}

#[test]
fn a_saved_status_is_read_from_every_spelling() {
    for (words, status) in [
        ("ok pass success", Some("ok")),
        ("error err fail failed", Some("error")),
        ("skipped skip", Some("skipped")),
        ("running never", None),
    ] {
        assert!(words.split(' ').all(|raw| saved_job_status(raw) == status), "{words}");
    }
}

#[test]
fn a_job_lane_is_live_until_it_exits() {
    let live =
        |name: &str, over: Value, active: Option<&str>| has_live_job_lane("app", "sync", active, &[lane(name, &over)]);
    for state in "starting running WORKING blocked needs waiting-ask waiting-approval rate-limited".split(' ') {
        assert!(
            live("drv-app-job-sync", json!({ "state": format!(" {state} ") }), None),
            "{state}"
        );
        assert!(live(" other ", json!({ "state": state }), Some("other ")), "{state}");
    }
    assert!(!live("drv-app-job-sync", json!({ "exit": 0 }), None));
    assert!(!live("drv-app-job-sync", json!({ "state": "done" }), None));
    assert!(!live("drv-app-job-other", json!({}), None));
    assert!(!live(" ", json!({}), Some("")));
}

#[test]
fn a_job_status_comes_from_its_lane_then_its_record() {
    let own = "drv-app-job-sync";
    let state = |state: &str, exit: Option<i32>| json!({ "state": state, "exit": exit });
    let status = |over: Value, lanes: &[(&str, Value)]| {
        let lanes: Vec<_> = lanes.iter().map(|(name, over)| lane(name, over)).collect();
        let found = effective_job_status(&job(&over), &lanes, &HashSet::<String>::new());
        assert_eq!(found.active_lane.is_some(), found.is_running);
        (found.status, found.tone)
    };
    let named = |raw: &str| json!({ "status": raw, "active_lane": "named" });
    let (ok, bad, never) = (("ok", Tone::Ok), ("error", Tone::Bad), ("never", Tone::Muted));
    assert_eq!(
        status(json!({}), &[(own, state("running", None))]),
        ("running", Tone::Ok)
    );
    assert_eq!(status(json!({}), &[]), never);
    assert_eq!(status(json!({ "status": " Running " }), &[]), bad);
    assert_eq!(status(json!({ "status": " SKIP " }), &[]), ("skipped", Tone::Muted));
    for word in ["failed", "dead", "Error", "crashed", "killed"] {
        assert_eq!(status(named("ok"), &[("named", state(word, Some(0)))]), bad, "{word}");
    }
    for (state, expected) in [
        (state("stopped", Some(0)), ok),
        (state("done", None), ok),
        (state("completed", None), ok),
        (state("done", Some(1)), bad),
        (state("stopped", None), bad),
        (state("idle", Some(2)), bad),
    ] {
        assert_eq!(status(named(""), &[("named", state.clone())]), expected, "{state}");
    }
    for still in ["idle", "asleep"] {
        assert_eq!(status(named("fail"), &[("named", state(still, None))]), bad);
        assert_eq!(status(json!({}), &[(own, state(still, None))]), ok);
    }
    assert_eq!(status(json!({ "status": "ok" }), &[(own, state("failed", None))]), ok);
    assert_eq!(status(json!({}), &[(own, state("failed", None))]), bad);
}

#[test]
fn a_job_uses_its_named_lane_then_the_newest_one() {
    let own = "drv-app-job-sync";
    let started = |name: &str, since: i64, cwd: &str| lane(name, &json!({ "since": since, "cwd": cwd }));
    let active = |over: Value, lanes: &[drover_protocol::LaneInfo]| {
        effective_job_status(&job(&over), lanes, &HashSet::<String>::new()).active_lane
    };
    let lanes = [started("named", 1, ""), started(own, 9, "")];
    assert_eq!(
        active(json!({ "active_lane": "named" }), &lanes).as_deref(),
        Some("named")
    );
    assert_eq!(active(json!({}), &lanes).as_deref(), Some(own));
    let ended = [
        lane(own, &json!({ "since": 5, "state": "failed" })),
        lane(own, &json!({ "since": 6, "state": "done" })),
    ];
    assert_eq!(
        effective_job_status(&job(&json!({})), &ended, &HashSet::<String>::new()).status,
        "ok"
    );
    let started_here = HashSet::from(["app/sync".to_owned()]);
    let optimistic = effective_job_status(&job(&json!({})), &[], &started_here);
    assert_eq!(
        (optimistic.status, optimistic.is_running, optimistic.active_lane),
        ("running", true, None)
    );
}

#[test]
fn a_job_says_when_it_ran_and_when_it_runs_next() {
    let timing = |over: Value, running: bool| {
        let found = job_timing(&job(&over), NOW, running);
        (found.last_text, found.next_text, found.due)
    };
    let next = |over: Value| timing(over, false).1;
    let ran = |over: Value| with(json!({ "last_run_at": NOW - 120, "interval_secs": 3600 }), &over);
    assert_eq!(
        timing(ran(json!({})), false),
        ("last 2m".to_owned(), "next 58m".to_owned(), false)
    );
    assert_eq!(
        timing(json!({ "last_run_at": 0 }), false),
        ("never run".to_owned(), "manual".to_owned(), false)
    );
    assert_eq!(timing(ran(json!({})), true).1, "running now");
    for (over, text) in [
        (json!({ "enabled": false, "repo_paused": true }), "disabled"),
        (json!({ "repo_paused": true, "due": true }), "paused"),
        (json!({ "due": true }), "due now"),
        (json!({ "next_run_at": NOW + 5 }), "next 5s"),
        (json!({ "next_run_at": NOW }), "due now"),
        (json!({ "next_run_at": 0 }), "next 58m"),
        (json!({ "interval_secs": 60 }), "due now"),
        (json!({ "interval_secs": u64::MAX }), "next 106751991167289d"),
    ] {
        let (_, found, due) = timing(ran(over.clone()), false);
        assert_eq!((found.as_str(), due), (text, text == "due now"), "{over}");
    }
    assert_eq!(next(json!({ "last_run_at": NOW - 5 })), "manual");
    assert_eq!(next(json!({ "interval_secs": 60 })), "due now");
    assert_eq!(next(json!({ "interval_secs": 60, "due": false })), "scheduled");
}

#[test]
fn a_job_tag_names_an_unusual_kind() {
    let tag = |over: Value| job_tone_tag(&job(&over));
    let named = |text: &str, tone: Tone| Some((text.to_owned(), tone));
    for over in [
        json!({ "ratchet": true, "builtin": true }),
        json!({ "kind": "ratchet" }),
    ] {
        assert_eq!(tag(over), named("ratchet", Tone::Accent));
    }
    for over in [json!({ "builtin": true }), json!({ "kind": "builtin" })] {
        assert_eq!(tag(over), named("built-in", Tone::Accent));
    }
    assert_eq!(tag(json!({ "kind": " hook " })), named("hook", Tone::Muted));
    for kind in ["", " ", "agent", "scheduled"] {
        assert_eq!(tag(json!({ "kind": kind })), None);
    }
    let linked = job(&json!({ "open_issue": 12 }));
    assert_eq!(job_open_issue(&linked), linked.parsed_open_issue());
    assert!(job_open_issue(&linked).is_some());
}

fn trend(over: &Value) -> (String, String, Tone) {
    let metric: JobMetric = from_value(with(json!({ "name": "size", "better": "lower" }), over)).unwrap();
    let found = metric_trend(&metric);
    (found.label, found.prev_text, found.tone)
}

#[test]
fn a_metric_is_good_when_it_moves_the_better_way() {
    let own = |label: &str, prev: &str, tone: Tone| (label.to_owned(), prev.to_owned(), tone);
    let moved = |value: f64, prev: f64, better: &str, slipped: bool| {
        trend(&json!({ "value": value, "prev_value": prev, "better": better, "slipped": slipped }))
    };
    assert_eq!(moved(1.0, 2.0, "lower", false), own("size 1 ↓", "2", Tone::Ok));
    assert_eq!(moved(2.0, 1.0, "lower", false), own("size 2 slipped ↑", "1", Tone::Bad));
    for better in ["Higher", "up", "more", "max"] {
        assert_eq!(moved(2.0, 1.0, better, false), own("size 2 ↑", "1", Tone::Ok));
        assert_eq!(moved(1.0, 2.0, better, false), own("size 1 slipped ↓", "2", Tone::Bad));
        assert_eq!(moved(1.0, 1.0, better, true), own("size 1 slipped ↓", "1", Tone::Bad));
    }
    assert_eq!(moved(1.0, 1.0, "lower", false), own("size 1", "1", Tone::Muted));
    assert_eq!(moved(1.0, 1.0, "lower", true), own("size 1 slipped ↑", "1", Tone::Bad));
    assert_eq!(moved(1.0, 2.0, "lower", true), own("size 1 slipped ↓", "2", Tone::Bad));
    let step = 1.0 + f64::EPSILON;
    assert_eq!(moved(step, 1.0, "up", false).2, Tone::Muted);
}

#[test]
fn a_metric_value_keeps_short_units_tight_and_drops_empty_decimals() {
    let label = |value: Value, unit: &str| trend(&json!({ "value": value, "unit": unit })).0;
    for unit in ["%", "ms", "s", "us", "ns", "B", "KB", "mb", "gb", "KiB", "mib"] {
        assert_eq!(label(json!(5), unit), format!("size 5{unit}"));
    }
    assert_eq!(label(json!(5), " mutants "), "size 5 mutants");
    for (value, text) in [
        (json!(1.5), "1.5"),
        (json!(1.256), "1.26"),
        (json!(100.0), "100"),
        (json!("many"), "many"),
        (json!(-3), "-3"),
    ] {
        assert_eq!(label(value, ""), format!("size {text}"));
    }
    assert_eq!(trend(&json!({})), ("size".to_owned(), String::new(), Tone::Muted));
}

#[test]
fn jobs_are_grouped_by_repo_with_paused_repos_apart() {
    let named = |repo: &str, name: &str, over: Value| job(&with(json!({ "repo": repo, "job": name }), &over));
    let due = json!({ "due": true });
    let jobs = [
        named("zeta", "a", due.clone()),
        named("app", "sync", due.clone()),
        named("app", "b", due.clone()),
        named("app", "c", json!({})),
        named("off", "a", json!({})),
        named("stopped", "a", json!({ "enabled": false })),
        named("stopped", "b", json!({ "repo_paused": true })),
        named("disabled", "a", json!({ "enabled": false })),
        named("held", "a", json!({ "repo_paused": true })),
        named("", "a", json!({})),
    ];
    let repo =
        |name: &str, paused: bool| -> RepoStatus { from_value(json!({ "name": name, "paused": paused })).unwrap() };
    let repos = [repo("off", true), repo("empty", false), repo("app", false)];
    let lanes = [lane("drv-app-job-sync", &json!({}))];
    let (active, paused) = group_jobs_by_repo(&jobs, &repos, &lanes, &HashSet::<String>::new(), NOW);
    let shown = |groups: Vec<RepoJobGroup>| {
        groups
            .into_iter()
            .map(|group| (group.repo, group.jobs.len(), group.running, group.due))
            .collect::<Vec<_>>()
    };
    let row = |name: &str, jobs: usize, running: usize, due: usize| (name.to_owned(), jobs, running, due);
    assert_eq!(
        shown(active),
        [row("app", 3, 1, 1), row("stopped", 2, 0, 0), row("zeta", 1, 0, 1)]
    );
    assert_eq!(
        shown(paused),
        [row("off", 1, 0, 0), row("disabled", 1, 0, 0), row("held", 1, 0, 0)]
    );
}

#[test]
fn a_job_lists_its_own_events_newest_first() {
    let mut elsewhere = event(4, "job-sync", &json!({}));
    elsewhere.repo = "web".to_owned();
    let mut same_time = event(2, "job-sync", &json!({}));
    same_time.ts = 10;
    let events = [
        event(1, "job-sync", &json!({})),
        event(3, "job-sync", &json!({})),
        same_time,
        event(5, "job-other", &json!({})),
        elsewhere,
    ];
    let seqs: Vec<_> = job_events_for(&events, "app", "sync")
        .into_iter()
        .map(|ev| ev.seq)
        .collect();
    assert_eq!(seqs, [3, 2, 1]);
}

fn setup(gaps: &Value, issues: &Value) -> NormalizedSetup {
    let snapshot: SetupSnapshot = from_value(json!({ "repos": [
        { "repo": "app", "scanned_at": 5, "gaps": gaps }, { "repo": "web", "scanned_at": 9 },
    ] }))
    .unwrap();
    let issues: Vec<FleetIssue> = from_value(issues.clone()).unwrap();
    normalize_setup(Some(&snapshot), &issues)
}

fn gap(over: &Value) -> Option<NormalizedGap> {
    let gap = with(
        json!({ "id": "g1", "gap": "No tool", "fix": "add it", "required": true }),
        over,
    );
    setup(&json!([gap]), &json!([]))
        .groups
        .pop()
        .map(|(_, _, mut gaps)| gaps.remove(0))
}

#[test]
fn a_setup_snapshot_counts_its_open_gaps() {
    let gaps = json!([
        { "id": "a", "gap": "x", "required": true, "scope": "Tool" },
        { "id": "b", "gap": "x", "tool": "git" },
        { "id": "c", "gap": "x" },
        { "id": "d", "gap": "x", "status": "done" },
    ]);
    let found = setup(&gaps, &json!([]));
    assert!(found.available);
    assert_eq!((found.scanned_repos, found.scanned_at), (2, Some(9)));
    assert_eq!(
        (found.total, found.required, found.optional, found.tool_count),
        (3, 1, 2, 2)
    );
    assert_eq!(found.groups.len(), 1);
    assert_eq!(
        (found.groups[0].0.as_str(), found.groups[0].1, found.groups[0].2.len()),
        ("app", Some(5), 3)
    );
    assert_eq!(normalize_setup(None, &[]), NormalizedSetup::default());
}

#[test]
fn a_gap_is_left_out_optional_filed_or_open() {
    for status in "closed resolved fixed OK pass passed done absent".split(' ') {
        assert_eq!(gap(&json!({ "status": format!(" {status} ") })), None, "{status}");
    }
    let state = |over: Value| gap(&over).map(|found| (found.required, found.status));
    for status in ["optional", "info", "Advisory", "listed"] {
        assert_eq!(
            state(json!({ "status": status, "issue": 4 })),
            Some((false, "optional")),
            "{status}"
        );
    }
    assert_eq!(state(json!({ "required": false })), Some((false, "optional")));
    assert_eq!(state(json!({ "status": "filed" })), Some((true, "filed")));
    assert_eq!(state(json!({ "issue": 4 })), Some((true, "filed")));
    assert_eq!(state(json!({})), Some((true, "open")));
    let found = gap(&json!({ "tool": "git", "scope": "x" })).unwrap();
    assert_eq!(
        (
            found.id.as_str(),
            found.repo.as_str(),
            found.gap.as_str(),
            found.fix.as_str()
        ),
        ("g1", "app", "No tool", "add it")
    );
    assert_eq!((found.feature.as_str(), found.scope.as_str()), ("git", "tool"));
    let found = gap(&json!({ "tool": "git", "feature": "hooks" })).unwrap();
    assert_eq!(found.feature, "hooks");
    assert_eq!(gap(&json!({})).unwrap().scope, "repo");
}

#[test]
fn a_gap_links_its_issue_or_the_one_filed_under_its_title() {
    let linked = |over: Value| gap(&over).unwrap().linked_issue;
    let at = |repo: &str, number: u64| Some((repo.to_owned(), number));
    assert_eq!(linked(json!({ "issue": 4 })), at("app", 4));
    assert_eq!(linked(json!({ "issue": 4, "issue_repo": "ops" })), at("ops", 4));
    assert_eq!(
        linked(json!({ "issue": { "number": 5, "repo": "web" }, "issue_repo": "ops" })),
        at("web", 5)
    );
    assert_eq!(linked(json!({ "issue": { "issue": 6 } })), at("app", 6));
    for none in [json!(0), json!("x"), json!({})] {
        assert_eq!(linked(json!({ "issue": none })), None);
    }
    let issues = json!([
        { "repo": "web", "number": 1, "title": "setup: app g1" },
        { "repo": "app", "number": 2, "title": "setup: app g2" },
        { "repo": "app", "number": 3, "title": " Setup: App G1 " },
    ]);
    let found = setup(
        &json!([{ "id": "g1", "gap": "x" }, { "id": "g9", "gap": "x" }]),
        &issues,
    );
    let links: Vec<_> = found.groups[0].2.iter().map(|gap| gap.linked_issue.clone()).collect();
    assert_eq!(links, [at("app", 3), None]);
}
