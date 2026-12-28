use super::super::row_pets::Mark;
use super::*;
use drover_protocol::icons::Icon;
use serde_json::{Value, json};

fn board(queue: &Value, rest: &Value) -> Result<BoardSnapshot, serde_json::Error> {
    let mut board = json!({"fetched_at": 1_000, "queue": queue});
    if let (Some(all), Some(more)) = (board.as_object_mut(), rest.as_object()) {
        all.extend(more.clone());
    }
    serde_json::from_value(board)
}

fn entry(issue: u64, stage: &str, waiting: Option<&str>) -> Value {
    json!({"repo": "atlas", "issue": issue, "stage": stage, "waiting": waiting, "pr_number": issue + 100,
        "title": format!("Issue {issue}"), "updated_at": 400})
}

fn listed(s: &BoardSnapshot) -> Vec<u64> {
    rows(s).iter().map(|row| row.issue).collect()
}

#[test]
fn only_a_check_that_runs_is_listed() -> Result<(), serde_json::Error> {
    for (stage, waiting, want) in [
        ("checking", Some("checks running"), true),
        ("checking", Some(" checks running "), true),
        ("checking", Some("checks running (in batch b7f3 with #10, #11)"), true),
        ("checking", Some("heavy build slot busy"), false),
        ("checking", Some("held behind #161 (both PRs change lib.rs)"), false),
        ("checking", Some("held behind #161; checks running there"), false),
        ("checking", Some("checks failed in batch b7f3"), false),
        ("checking", Some("checks passed"), false),
        ("checking", Some(""), false),
        ("checking", None, false),
        ("parked", Some("checks running"), false),
        ("parked", Some("stopped by the owner"), false),
        ("queued", Some("checks running"), false),
        ("review", Some("lane working (review)"), false),
        ("merged", Some("checks running"), false),
    ] {
        let s = board(&json!([entry(7, stage, waiting)]), &json!({}))?;
        assert_eq!(listed(&s) == [7], want, "{stage} {waiting:?}");
        assert_eq!(lanes_count(&s), usize::from(want), "{stage} {waiting:?}");
    }
    Ok(())
}

#[test]
fn a_retry_of_part_of_a_batch_lists_only_the_members_it_checks() -> Result<(), serde_json::Error> {
    let members = [9, 7, 12, 8];
    let place =
        json!({"id": "b7f3", "state": "checking", "members": members.map(|n| json!({"issue": n, "pr": n + 100}))});
    let retry =
        |count: usize| format!("checks running on {count} of 4 PRs to find the failing one (in batch b7f3 with #7)");
    let full = "checks running (in batch b7f3 with #7)".to_owned();
    for (waiting, want) in [
        (retry(1), &members[..1]),
        (retry(2), &members[..2]),
        (retry(3), &members[..3]),
        (full, &members[..]),
    ] {
        let mut queue = members.map(|n| entry(n, "checking", Some(&waiting)));
        let items = members.map(|n| json!({"repo": "atlas", "issue": n, "batch": place}));
        let feed = json!({"status": {"queue_items": items}, "lanes": [{"name": "a", "state": "running"}]});
        let from_feed = board(&json!(queue), &feed)?;
        for fields in queue.iter_mut().filter_map(Value::as_object_mut) {
            fields.insert("batch".into(), place.clone());
        }
        let from_queue = board(&json!(queue), &json!({"lanes": [{"name": "a", "state": "running"}]}))?;
        for s in [from_feed, from_queue] {
            assert_eq!(listed(&s), want, "{waiting}");
            assert_eq!(lanes_count(&s), want.len() + 1, "{waiting}");
        }
    }
    Ok(())
}

#[test]
fn a_retry_without_a_member_list_names_only_a_reported_check() -> Result<(), serde_json::Error> {
    let waiting = Some("checks running on 2 of 4 PRs to find the failing one (in batch b7f3 with #7)");
    let queue = json!([entry(7, "checking", waiting), entry(8, "checking", waiting)]);
    assert_eq!(listed(&board(&queue, &json!({}))?), Vec::<u64>::new());
    let feed = json!({"status": {"queue_items": [{"repo": "atlas", "issue": 7, "check": {"since": 300}}]}});
    assert_eq!(listed(&board(&queue, &feed)?), [7]);
    Ok(())
}

#[test]
fn the_new_fields_and_an_older_slot_list_also_name_a_running_check() -> Result<(), serde_json::Error> {
    let check = json!({"status": {"queue_items": [{"repo": "atlas", "issue": 7, "check": {"since": 300}}]}});
    let slot = json!({"status": {"heavy": {"active": 1, "max": 2, "holders": [
        {"repo": "atlas", "issue": 7, "role": "check", "lane": "c"}]}}});
    for rest in [check, slot] {
        assert_eq!(listed(&board(&json!([entry(7, "checking", None)]), &rest)?), [7]);
        for wait in ["heavy build slot busy", "held behind #161"] {
            let s = board(&json!([entry(7, "checking", Some(wait))]), &rest)?;
            assert_eq!(listed(&s), Vec::<u64>::new(), "{wait}");
        }
        assert_eq!(
            listed(&board(&json!([entry(7, "parked", None)]), &rest)?),
            Vec::<u64>::new()
        );
    }
    Ok(())
}

#[test]
fn a_running_check_stays_listed_whatever_else_the_issue_waits_for() -> Result<(), serde_json::Error> {
    let mut blocked = entry(7, "checking", Some("checks running"));
    if let Some(fields) = blocked.as_object_mut() {
        fields.insert("blocked_by".into(), json!([8]));
    }
    let s = board(&json!([blocked, entry(8, "queued", None)]), &json!({}))?;
    let all = rows(&s);
    assert_eq!(
        all.iter().map(|row| row.pet.mark).collect::<Vec<_>>(),
        [Some(Mark::Checking)]
    );
    Ok(())
}

#[test]
fn the_tab_counts_agents_and_tests_together() -> Result<(), serde_json::Error> {
    let queue: Vec<_> = (1..=5).map(|n| entry(n, "checking", Some("checks running"))).collect();
    let agents = json!({"lanes": [
        {"name": "a", "state": "running"}, {"name": "b", "state": "working"}, {"name": "c", "state": "exited"}
    ]});
    assert_eq!(lanes_count(&board(&json!(queue), &agents)?), 7);
    assert_eq!(lanes_count(&board(&json!(queue), &json!({}))?), 5);
    assert_eq!(lanes_count(&board(&json!([]), &agents)?), 2);
    assert_eq!(lanes_count(&BoardSnapshot::default()), 0);
    assert_eq!(count_label(7), "7 active");
    Ok(())
}

#[test]
fn the_start_of_the_check_wins_over_the_last_change() -> Result<(), serde_json::Error> {
    for (since, want) in [(json!(300), 300), (json!(0), 400), (Value::Null, 400)] {
        let feed = json!({"status": {"queue_items": [{"repo": "atlas", "issue": 7, "check": {"since": since}}]}});
        let s = board(&json!([entry(7, "checking", Some("checks running"))]), &feed)?;
        assert_eq!(rows(&s).iter().map(|row| row.since).collect::<Vec<_>>(), [want]);
    }
    let s = board(&json!([entry(7, "checking", Some("checks running"))]), &json!({}))?;
    assert_eq!(rows(&s).iter().map(|row| row.since).collect::<Vec<_>>(), [400]);
    Ok(())
}

#[test]
fn the_machine_shows_only_when_the_server_names_it() -> Result<(), serde_json::Error> {
    let agent = json!({"name": "a", "repo": "atlas", "issue": 7, "state": "running",
        "runs_on": {"place": "host", "name": "Elsewhere"}});
    let on = |check: Value| {
        let feed = json!({"lanes": [agent.clone()],
            "status": {"queue_items": [{"repo": "atlas", "issue": 7, "check": check}]}});
        let s = board(&json!([entry(7, "checking", Some("checks running"))]), &feed)?;
        let machines = rows(&s).into_iter().filter_map(|row| row.machine);
        Ok::<_, serde_json::Error>(machines.map(|on| (on.label, on.icon)).collect::<Vec<_>>())
    };
    assert_eq!(
        on(json!({"runs_on": {"place": "cloud", "name": "Nimbus"}}))?,
        [("Nimbus".to_owned(), Some(Icon::Cloud))]
    );
    for check in [
        Value::Null,
        json!({"since": 300}),
        json!({"runs_on": {"place": "host", "name": " "}}),
    ] {
        assert_eq!(on(check.clone())?, [], "{check}");
    }
    Ok(())
}

#[test]
fn a_row_says_what_runs_and_the_filter_finds_it() -> Result<(), serde_json::Error> {
    let feed = json!({"status": {"queue_items": [{"repo": "atlas", "issue": 7,
        "check": {"runs_on": {"place": "cloud", "name": "Nimbus"}}}]}});
    let s = board(&json!([entry(7, "checking", Some("checks running"))]), &feed)?;
    let all = rows(&s);
    let shown: Vec<_> = all
        .iter()
        .map(|row| {
            (
                row.reference.as_str(),
                row.title.as_str(),
                row.pr,
                row.signal.label.as_str(),
            )
        })
        .collect();
    assert_eq!(shown, [("atlas#7", "Issue 7", Some(107), "Checking, running")]);
    assert!(
        all.iter()
            .all(|row| row.signal.word.is_none() && row.pet.moving && row.phase.cycle_ms > 0)
    );
    for text in ["atlas#7", "issue 7", "pr #107", "nimbus", "testing"] {
        assert!(all.iter().all(|row| row.search.contains(text)), "{text}");
    }
    Ok(())
}
