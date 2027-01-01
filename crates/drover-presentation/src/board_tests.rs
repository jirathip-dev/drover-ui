use std::collections::HashMap;

use drover_protocol::{AskRecord, HostIssue, IssueStage, QueueEntry, RecentDoneItem, StatusSnapshot};
use serde_json::{Value, from_value, json};

use crate::board::*;
use crate::repos::{RepoFilter, RepoView};
use crate::test_board::{event, lane, queued};
use crate::{Tone, queue_key};

fn stages() -> impl Iterator<Item = IssueStage> {
    let names = "queued spike design architect impl checking review verify fix ready-to-merge merged waiting-ask parked closed unknown";
    names.split(' ').map(|name| from_value(json!(name)).unwrap())
}

fn only(repo: &str) -> RepoView {
    RepoView::new(&RepoFilter::One(repo.to_owned()), [], &[])
}

#[test]
fn a_hold_is_a_wait_on_something_else() {
    for wait in [
        "held behind #4",
        "blocked by #2",
        "waiting on CI",
        "rate-limited until 9",
        "paused",
        "heavy build slot busy (2/2)",
        "in-flight cap 3",
    ] {
        assert_eq!(lane_hold(Some(&queued(1, &json!({ "waiting": wait })))), Some(wait));
    }
    for free in [
        json!({}),
        json!({ "waiting": "checks running" }),
        json!({ "waiting": "is paused" }),
    ] {
        assert_eq!(lane_hold(Some(&queued(1, &free))), None);
    }
    assert_eq!(lane_hold(None), None);
}

#[test]
fn a_lane_is_grouped_by_what_it_needs_then_by_where_it_is() {
    let group = |over: Value, q: Option<Value>, asked: bool| {
        let q = q.map(|over| queued(1, &over));
        classify_lane(&lane("a", &over), q.as_ref(), asked)
    };
    for state in ["blocked", "waiting-approval", "rate-limited"] {
        assert_eq!(group(json!({ "state": state }), None, false), LaneGroup::Needs);
    }
    assert_eq!(
        group(json!({ "state": "exited", "role": "rev" }), None, true),
        LaneGroup::Recent
    );
    assert_eq!(group(json!({}), None, true), LaneGroup::Needs);
    assert_eq!(
        group(json!({ "role": "rev" }), Some(json!({ "waiting": "paused" })), false),
        LaneGroup::Needs
    );
    for role in ["rev", "review", "verify", "architect", "design"] {
        assert_eq!(group(json!({ "role": role }), None, false), LaneGroup::Gate, "{role}");
    }
    for stage in stages() {
        let expected = match stage {
            IssueStage::WaitingAsk => LaneGroup::Needs,
            IssueStage::Checking | IssueStage::Review | IssueStage::Verify | IssueStage::ReadyToMerge => {
                LaneGroup::Gate
            }
            _ => LaneGroup::Working,
        };
        assert_eq!(
            group(json!({ "role": "impl" }), Some(json!({ "stage": stage })), false),
            expected,
            "{stage:?}"
        );
    }
    let groups = [LaneGroup::Needs, LaneGroup::Working, LaneGroup::Gate, LaneGroup::Recent];
    assert_eq!(
        groups.map(LaneGroup::label),
        ["needs attention", "working", "at the gate", "recent"]
    );
}

#[test]
fn lanes_are_grouped_with_their_own_issue() {
    let lanes = [
        lane("asked", &json!({ "issue": 1 })),
        lane("answered", &json!({ "issue": 2 })),
        lane("other-repo", &json!({ "issue": 1, "repo": "web" })),
        lane("checked", &json!({ "issue": 3 })),
        lane("ended", &json!({ "state": "exited" })),
        lane("loose", &json!({ "issue": null })),
    ];
    let ask = |issue: Option<u64>, status: &str| -> AskRecord {
        from_value(json!({ "id": "a", "repo": "app", "issue": issue, "question": "?", "status": status })).unwrap()
    };
    let asks = [ask(Some(1), "open"), ask(Some(2), "answered"), ask(None, "open")];
    let found = group_lanes(&lanes, &[queued(3, &json!({ "stage": "checking" }))], &asks);
    let names = |lanes: Vec<&drover_protocol::LaneInfo>| lanes.iter().map(|l| l.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(found.needs), ["asked"]);
    assert_eq!(names(found.working), ["answered", "other-repo", "loose"]);
    assert_eq!(names(found.gate), ["checked"]);
    assert_eq!(names(found.recent), ["ended"]);
}

#[test]
fn a_sheet_offers_only_what_the_issue_can_do() {
    let actions = |q: Option<&QueueEntry>, state: &str, stage: Option<IssueStage>| {
        let found = issue_sheet_actions(q, state, stage);
        (found.can_queue_act, found.can_remove, found.can_enqueue)
    };
    for stage in stages() {
        let ended = matches!(stage, IssueStage::Merged | IssueStage::Closed);
        let q = queued(1, &json!({ "stage": stage }));
        assert_eq!(actions(Some(&q), "open", None), (!ended, !ended, false), "{stage:?}");
        assert_eq!(actions(Some(&q), "CLOSED", None), (false, !ended, false), "{stage:?}");
        assert_eq!(actions(None, "open", Some(stage)), (false, false, !ended), "{stage:?}");
        assert_eq!(actions(None, "closed", Some(stage)), (false, false, false), "{stage:?}");
    }
    assert_eq!(actions(None, "", None), (false, false, true));
}

#[test]
fn an_active_record_beats_a_newer_ended_one() {
    let queue = [
        queued(1, &json!({ "stage": "impl", "updated_at": 5, "round": 1 })),
        queued(1, &json!({ "stage": "impl", "updated_at": 7, "round": 2 })),
        queued(1, &json!({ "stage": "merged", "updated_at": 9, "round": 3 })),
        queued(1, &json!({ "repo": "web", "updated_at": 10, "round": 4 })),
        queued(2, &json!({ "updated_at": 11, "round": 5 })),
    ];
    let round = |repo: &str, issue: u64| pick_queue_entry(&queue, repo, issue).map(|q| q.round);
    let map = queue_map_by_key(&queue);
    for (repo, issue, expected) in [
        ("app", 1, Some(2)),
        ("web", 1, Some(4)),
        ("app", 2, Some(5)),
        ("web", 2, None),
    ] {
        assert_eq!(round(repo, issue), expected);
        assert_eq!(map.get(&queue_key(repo, issue)).map(|q| q.round), expected);
    }
}

#[test]
fn a_lane_state_has_the_tone_of_its_outcome() {
    for (states, tone) in [
        ("running working starting", Tone::Ok),
        ("failed dead killed error", Tone::Bad),
        ("exited blocked", Tone::Muted),
    ] {
        assert!(
            states.split(' ').all(|state| lane_state_tone(state) == tone),
            "{states}"
        );
    }
}

fn done(issue: u64, merged_at: i64, title: &str) -> RecentDoneItem {
    from_value(json!({ "repo": "app", "issue": issue, "merged_at": merged_at, "title": title })).unwrap()
}

#[test]
fn done_work_is_the_newest_record_of_each_issue_inside_the_window() {
    let hour = 3600;
    let now = 100 * hour;
    let reported = [
        done(1, now - 24 * hour, "edge"),
        done(2, now - 24 * hour - 1, "late"),
        done(3, 0, "undated"),
    ];
    let status = StatusSnapshot {
        recent_done: vec![done(4, now, "first"), done(5, now - 1, "newer")],
        ..StatusSnapshot::default()
    };
    let merged = |issue: u64, ts: i64, title: &str| {
        let mut ev = event(1, "merged", &json!({ "title": title, "pr": 8, "sha": "abc" }));
        (ev.issue, ev.ts) = (Some(issue), ts);
        ev
    };
    let mut other = merged(6, now, "not merged");
    other.kind = "queued".to_owned();
    let events = [merged(4, now, "same time"), merged(5, now - 2, "older"), other];
    let titles = |view: &RepoView, search: &str, hours: u64| {
        let items = recent_done_items(&reported, Some(&status), &events, view, search, hours, now);
        items.into_iter().map(|item| item.title.unwrap()).collect::<Vec<_>>()
    };
    let all = RepoView::default();
    assert_eq!(titles(&all, "", 24), ["same time", "newer", "edge", "undated"]);
    assert_eq!(titles(&all, "", 25), ["same time", "newer", "edge", "late", "undated"]);
    assert_eq!(titles(&all, " SAME ", 24), ["same time"]);
    assert_eq!(titles(&all, "app#5", 24), ["newer"]);
    assert_eq!(titles(&all, "ABC", 24), ["same time"]);
    assert_eq!(titles(&only("app"), "", 24).len(), 4);
    assert_eq!(titles(&only("web"), "", 24).len(), 0);
}

#[test]
fn issues_merged_at_once_are_listed_by_number() {
    let reported = [done(1, 50, "a"), done(3, 50, "b"), done(2, 50, "c")];
    let items = recent_done_items(&reported, None, &[], &RepoView::default(), "", 24, 60);
    assert_eq!(items.iter().map(|item| item.issue).collect::<Vec<_>>(), [3, 2, 1]);
}

#[test]
fn a_merged_event_carries_its_pull_request() {
    let found = merged_event_to_done(&event(
        4,
        "merged",
        &json!({ "title": "T", "pr_number": 9, "merge_sha": "abc" }),
    ))
    .unwrap();
    assert_eq!((found.repo.as_str(), found.issue, found.merged_at), ("app", 1, 40));
    assert_eq!(
        (found.title.as_deref(), found.pr_number, found.merge_sha.as_deref()),
        (Some("T"), Some(9), Some("abc"))
    );
    assert_eq!(merged_event_to_done(&event(4, "closed", &json!({}))), None);
}

#[test]
fn the_backlog_is_open_issues_without_a_queue_record() {
    let issue = |number: u64, title: &str, state: &str| -> HostIssue {
        from_value(json!({ "number": number, "title": title, "state": state, "labels": ["bug", "P1"] })).unwrap()
    };
    let issues = [
        issue(1, "Queued", "open"),
        issue(2, "Crash", "OPEN"),
        issue(3, "Old", "closed"),
        issue(4, "New", ""),
    ];
    let queue = [queued(1, &json!({})), queued(2, &json!({ "repo": "web" }))];
    let found = |search: &str| {
        let found = filter_backlog_issues(&issues, &queue, "app", search);
        found.iter().map(|issue| issue.number).collect::<Vec<_>>()
    };
    assert_eq!(found(""), [2, 4]);
    assert_eq!(found(" CRASH "), [2]);
    assert_eq!(found("#4"), [4]);
    assert_eq!(found("bug p1"), [2, 4]);
    assert_eq!(found("bugp1"), Vec::<u64>::new());
}

#[test]
fn a_stepper_marks_everything_before_the_current_step_done() {
    let ids = ["design", "architect", "impl", "checking", "review", "verify", "merge"];
    let states = |over: Value| {
        let steps = workflow_steps(&queued(1, &over));
        assert_eq!(steps.iter().map(|step| step.id).collect::<Vec<_>>(), ids);
        let letter = |state| match state {
            StepState::Done => 'd',
            StepState::Active => 'a',
            StepState::Fail => 'f',
            StepState::Todo => '-',
        };
        steps.iter().map(|step| letter(step.state)).collect::<String>()
    };
    for (stage, expected) in [
        ("queued", "-------"),
        ("design", "a------"),
        ("architect", "da-----"),
        ("impl", "dda----"),
        ("fix", "--a----"),
        ("checking", "ddda---"),
        ("review", "dddda--"),
        ("verify", "ddddda-"),
        ("ready-to-merge", "dddddda"),
        ("merged", "ddddddd"),
    ] {
        assert_eq!(states(json!({ "stage": stage })), expected, "{stage}");
    }
    assert_eq!(
        states(json!({ "stage": "fix", "workflow": { "done": ["Checking", "design"] } })),
        "d-ad---"
    );
}

#[test]
fn an_event_carries_its_references() {
    let ev = event(1, "x", &json!({ "pr": 3, "sha": "s", "head_sha": "h", "name": "n" }));
    assert_eq!(
        (event_pr_number(&ev), event_sha(&ev), event_lane_name(&ev)),
        (Some(3), Some("h"), Some("n"))
    );
    let ev = event(
        1,
        "x",
        &json!({ "pr_number": 4, "pr": 3, "merge_sha": "m", "head_sha": "h", "lane": "l", "name": "n" }),
    );
    assert_eq!(
        (event_pr_number(&ev), event_sha(&ev), event_lane_name(&ev)),
        (Some(4), Some("m"), Some("l"))
    );
    let ev = event(1, "x", &json!({ "merge_sha": "", "lane": "" }));
    assert_eq!(
        (event_pr_number(&ev), event_sha(&ev), event_lane_name(&ev)),
        (None, None, None)
    );
}

#[test]
fn a_filter_chip_keeps_its_own_kind_of_event() {
    let labels = ["all", "important", "asks", "merges", "checks", "lanes", "queue"];
    assert_eq!(EventFilter::ALL.map(EventFilter::label), labels);
    let merged = event(1, "merged", &json!({}));
    assert!(event_matches_filter(&merged, EventFilter::All) && event_matches_filter(&merged, EventFilter::Merges));
    assert!(!event_matches_filter(&merged, EventFilter::Checks));
    for body in ["", "text"] {
        for filter in EventFilter::ALL {
            let ev = event(1, "review", &json!({ "body": body }));
            let expected = drover_protocol::event_in_group("review", body, filter.label());
            assert_eq!(event_matches_filter(&ev, filter), expected);
        }
    }
}

#[test]
fn an_entry_waits_only_while_it_is_queued_or_parked_without_a_lane() {
    for stage in stages() {
        let waits = matches!(stage, IssueStage::Queued | IssueStage::Parked);
        assert_eq!(
            is_queue_entry_in_progress(&queued(1, &json!({ "stage": stage }))),
            !waits,
            "{stage:?}"
        );
        assert!(is_queue_entry_in_progress(&queued(
            1,
            &json!({ "stage": stage, "lane": "a" })
        )));
    }
}

#[test]
fn waiting_work_is_ranked_by_position_inside_the_chosen_repo() {
    let queue = [
        queued(1, &json!({ "position": 9 })),
        queued(2, &json!({ "position": 3 })),
        queued(3, &json!({ "position": 1, "stage": "impl" })),
        queued(4, &json!({ "position": 2, "repo": "web", "stage": "parked" })),
        queued(5, &json!({ "position": 0, "stage": "closed" })),
    ];
    assert_eq!(queue_order(&queue, ""), [3, 1, 0]);
    assert_eq!(queue_order(&queue, "app"), [1, 0]);
    let expected = [("app#1", 2), ("app#2", 1)].map(|(key, rank)| (key.to_owned(), rank));
    assert_eq!(queue_ranks(&queue, "app"), HashMap::from(expected));
    let sections = |view: &RepoView, search: &str| {
        let labels = [("app#1".to_owned(), &["urgent".to_owned()][..])];
        let (active, queued) = partition_queue_sections(&queue, &HashMap::from(labels), view, search);
        assert!(active.iter().all(|item| item.rank.is_none()));
        let ranked = |item: &RankedQueueEntry| (item.entry.issue, item.rank.unwrap());
        (
            active.iter().map(|item| item.entry.issue).collect::<Vec<_>>(),
            queued.iter().map(ranked).collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        sections(&RepoView::default(), " "),
        (vec![3], vec![(4, 1), (2, 2), (1, 3)])
    );
    assert_eq!(sections(&only("app"), ""), (vec![3], vec![(2, 1), (1, 2)]));
    assert_eq!(sections(&RepoView::default(), "URGENT"), (vec![], vec![(1, 3)]));
}

#[test]
fn a_queue_entry_is_found_by_every_text_it_shows() {
    let q = queued(
        7,
        &json!({ "title": "Fix Me", "stage": "impl", "lane": "lane-a", "waiting": " Blocked on #5 and #7 ", "blocked_by": [4], "pr_draft": true }),
    );
    let labels = ["P1".to_owned(), "bug".to_owned()];
    assert_eq!(
        queue_search_text(&q, &labels),
        "app#7 fix me impl p1 bug lane-a blocked on #5 and #7 blocked by #4, #5 draft"
    );
    let free = queued(7, &json!({ "waiting": "after #5" }));
    assert_eq!(queue_search_text(&free, &[]), "app#7  queued   after #5  ");
}
