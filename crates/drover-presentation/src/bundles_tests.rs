use super::*;
use crate::rails::{self, Nest, Placed, QueueLine, Slot};
use crate::repos::RepoView;
use serde_json::json;

type Checked = Result<(), Box<dyn std::error::Error>>;

fn board() -> Result<BoardSnapshot, serde_json::Error> {
    serde_json::from_str(include_str!("../../../design/bundles.json"))
}

fn entry(s: &BoardSnapshot, issue: u64) -> Result<&QueueEntry, String> {
    let found = s.queue.iter().find(|q| q.issue == issue);
    found.ok_or_else(|| format!("no #{issue}"))
}

fn item(s: &mut BoardSnapshot, issue: u64) -> Result<&mut CheckedIssue, String> {
    let mut items = s.status.iter_mut().flat_map(|st| &mut st.queue_items);
    items.find(|i| i.issue == issue).ok_or_else(|| format!("no #{issue}"))
}

fn restate(s: &mut BoardSnapshot, change: impl Fn(&mut Batch)) {
    let items = s.status.iter_mut().flat_map(|st| &mut st.queue_items);
    items.filter_map(|i| i.batch.as_mut()).for_each(change);
}

fn drawn(s: &BoardSnapshot, query: &str, only_queued: bool, epics: bool, folded: &str) -> Vec<String> {
    let lines = rails::lines(s, &RepoView::default(), query, only_queued, epics, |slug| {
        slug == folded
    });
    let line = |line: &QueueLine<'_>| match line {
        QueueLine::Section(title, count) => format!("{title} {count}"),
        QueueLine::Epic { slug, folded, .. } => format!("{slug}{}", if *folded { " folded" } else { "" }),
        QueueLine::Bundle {
            bundle,
            shown,
            indented,
        } => format!(
            "{}{}",
            if *indented { "> " } else { "" },
            bundle.heading(*shown, s.fetched_at).label
        ),
        QueueLine::Issue(item, nest) => format!(
            "{}{}#{}",
            if nest.epic { "> " } else { "" },
            if nest.bundle { "| " } else { "" },
            item.entry.issue
        ),
    };
    lines.iter().map(line).collect()
}

const FULL: &str = "Bundle of 3 · checking on Nimbus North · 12m";

#[test]
fn members_sit_together_where_the_first_one_would_be() -> Checked {
    let s = board()?;
    assert_eq!(
        drawn(&s, "", false, false, ""),
        [
            "In progress 5",
            "#1",
            FULL,
            "| #5",
            "| #10",
            "| #11",
            "#9",
            "Queued 1",
            "#12"
        ]
    );
    assert_eq!(bundles(&s).len(), 1);
    Ok(())
}

#[test]
fn a_filter_keeps_the_full_size_and_says_how_many_are_shown() -> Checked {
    let s = board()?;
    let one = "Bundle of 3 · 1 shown · checking on Nimbus North · 12m";
    assert_eq!(drawn(&s, "reading", false, false, ""), ["In progress 1", one, "| #10"]);
    assert_eq!(drawn(&s, "", true, false, ""), ["Queued 1", "#12"]);
    Ok(())
}

#[test]
fn a_bundle_across_sections_stays_whole() -> Checked {
    let mut s = board()?;
    s.queue
        .iter_mut()
        .filter(|q| q.issue == 10)
        .for_each(|q| q.stage = IssueStage::Parked);
    let lines = drawn(&s, "", false, false, "");
    assert_eq!(
        lines,
        [
            "In progress 5",
            "#1",
            FULL,
            "| #5",
            "| #11",
            "| #10",
            "#9",
            "Queued 1",
            "#12"
        ]
    );
    let queued = drawn(&s, "", true, false, "");
    assert_eq!(
        queued.get(1..3),
        Some(
            &[
                "Bundle of 3 · 1 shown · checking on Nimbus North · 12m".to_owned(),
                "| #10".to_owned()
            ][..]
        )
    );
    Ok(())
}

#[test]
fn a_bundle_sits_in_an_epic_only_when_all_its_rows_do() -> Checked {
    let mut s = board()?;
    assert_eq!(
        drawn(&s, "", false, true, "board"),
        [
            "In progress 5",
            "board folded",
            FULL,
            "| #5",
            "| #10",
            "| #11",
            "delivery",
            "> #9",
            "Queued 1",
            "delivery",
            "> #12"
        ]
    );
    s.issues.iter_mut().for_each(|i| i.labels = vec!["epic:board".into()]);
    let nested = format!("> {FULL}");
    assert_eq!(
        drawn(&s, "", false, true, "").get(..7),
        Some(
            &[
                "In progress 5",
                "board",
                "> #1",
                &nested,
                "> | #5",
                "> | #10",
                "> | #11"
            ]
            .map(str::to_owned)[..]
        )
    );
    assert_eq!(drawn(&s, "", false, true, "board").len(), 4);
    Ok(())
}

#[test]
fn rows_leave_the_shared_status_to_the_heading() -> Checked {
    let mut s = board()?;
    let row = row_status(&s, entry(&s, 5)?, true, true);
    assert_eq!(
        (row.label.as_str(), row.word, row.reason, row.machine),
        ("Checking", None, None, None)
    );
    assert_eq!((row.moving, row.started), (false, None));
    let outside = row_status(&s, entry(&s, 9)?, false, true);
    assert_eq!(outside, work::queue_status(&s, entry(&s, 9)?, false, true));
    assert_eq!(
        (outside.label.as_str(), outside.reason.as_deref()),
        ("Checking", Some("heavy build slot busy"))
    );

    let member = s.queue.iter_mut().find(|q| q.issue == 5).ok_or("no #5")?;
    member.last_verdict = Some("FAIL".into());
    assert_eq!(
        row_status(&s, entry(&s, 5)?, true, true).reason.as_deref(),
        Some("Last review failed")
    );
    let member = s.queue.iter_mut().find(|q| q.issue == 5).ok_or("no #5")?;
    member.stage = IssueStage::Fix;
    assert_eq!(row_status(&s, entry(&s, 5)?, false, true).label, "Fixing");
    let member = s.queue.iter_mut().find(|q| q.issue == 5).ok_or("no #5")?;
    member.stage = IssueStage::ReadyToMerge;
    let landing = row_status(&s, entry(&s, 5)?, false, true);
    assert_eq!((landing.label.as_str(), landing.word), ("Ready to merge", None));
    Ok(())
}

#[test]
fn headings_read_aloud_in_full_words() -> Checked {
    let bundle = bundles(&board()?).pop().ok_or("no bundle")?;
    let spoken = |shown, now| bundle.heading(shown, now).spoken;
    let since = bundle.since.ok_or("no start")?;
    assert_eq!(
        spoken(3, since + 720),
        "Bundle of 3 pull requests, checking on Nimbus North, for 12 minutes"
    );
    assert_eq!(
        spoken(1, since + 60),
        "Bundle of 3 pull requests, 1 shown, checking on Nimbus North, for 1 minute"
    );
    for (age, text) in [(1, "1 second"), (7200, "2 hours"), (90_000, "1 day")] {
        assert!(spoken(3, since + age).ends_with(&format!("for {text}")));
    }
    Ok(())
}

#[test]
fn headings_follow_the_state_and_leave_out_what_is_missing() -> Checked {
    let mut s = board()?;
    for (state, label, icon, running) in [
        ("waiting", "Bundle of 3 · waiting · 12m", "queued", false),
        ("landing", "Bundle of 3 · landing · 12m", "ready-to-merge", false),
        ("rebasing_now", "Bundle of 3 · rebasing_now · 12m", "queued", false),
        ("checking", FULL, "checking", true),
        (" ", "Bundle of 3 · 12m", "queued", false),
    ] {
        restate(&mut s, |b| b.state = state.into());
        let bundle = bundles(&s).pop().ok_or("no bundle")?;
        let heading = bundle.heading(3, s.fetched_at);
        assert_eq!((heading.label.as_str(), bundle.running), (label, running));
        assert_eq!(heading.phase, work::phase(icon));
    }
    restate(&mut s, |b| (b.state, b.since) = ("checking".into(), None));
    item(&mut s, 5)?.check = None;
    let bundle = bundles(&s).pop().ok_or("no bundle")?;
    assert_eq!(bundle.heading(3, s.fetched_at).label, "Bundle of 3 · checking");
    restate(&mut s, |b| b.since = Some(0));
    let undated = bundles(&s).pop().ok_or("no bundle")?;
    assert_eq!(undated.heading(3, s.fetched_at).label, "Bundle of 3 · checking");
    assert_eq!(undated.heading(3, 60).spoken, "Bundle of 3 pull requests, checking");
    s.status
        .iter_mut()
        .flat_map(|st| &mut st.repos)
        .for_each(|r| r.paused = true);
    assert!(bundles(&s).iter().all(|b| !b.running));
    Ok(())
}

#[test]
fn members_the_server_leaves_out_still_count_once() -> Checked {
    let mut s = board()?;
    restate(&mut s, |b| b.members.clear());
    assert_eq!(bundles(&s).pop().map(|b| b.size), Some(3));
    restate(&mut s, |b| b.id.clear());
    assert_eq!(bundles(&s), []);
    assert_eq!(drawn(&s, "", false, false, "").len(), 8);
    Ok(())
}

#[test]
fn one_member_repositories_and_finished_work_make_no_bundle() -> Checked {
    let mut s = board()?;
    s.queue
        .iter_mut()
        .filter(|q| q.issue == 10)
        .for_each(|q| q.repo = "ledger".into());
    s.status
        .iter_mut()
        .flat_map(|st| &mut st.queue_items)
        .filter(|i| i.issue == 10)
        .for_each(|i| i.repo = "ledger".into());
    restate(&mut s, |b| b.members.clear());
    let keys: Vec<_> = bundles(&s).into_iter().map(|b| (b.key, b.size)).collect();
    assert_eq!(keys, [("atlas/b7f3".to_owned(), 2)]);
    let alone = entry(&s, 10)?;
    assert_eq!((bundle(&s, alone), companions(&s, alone)), (None, vec![]));
    let mut done = entry(&s, 5)?.clone();
    done.stage = IssueStage::Merged;
    assert_eq!(bundle(&s, &done), None);
    Ok(())
}

#[test]
fn issue_detail_names_the_other_pull_requests() -> Checked {
    let mut s = board()?;
    assert_eq!(
        companions(&s, entry(&s, 10)?),
        [
            "PR #19 · Follow the selected lane",
            "PR #26 · Show the merge window in local time"
        ]
    );
    restate(&mut s, |b| {
        b.members.iter_mut().for_each(|m| m.pr = None);
        b.members.push(BatchMember { issue: 40, pr: None });
        b.members.push(BatchMember {
            issue: 41,
            pr: Some(60),
        });
    });
    let listed = companions(&s, entry(&s, 10)?);
    assert_eq!(
        listed.first().map(String::as_str),
        Some("PR #19 · Follow the selected lane")
    );
    assert_eq!(
        listed.get(2..),
        Some(&["atlas#40".to_owned(), "PR #60 · atlas#41".to_owned()][..])
    );
    assert_eq!(companions(&s, entry(&s, 9)?), Vec::<String>::new());
    let member = s.queue.iter_mut().find(|q| q.issue == 5).ok_or("no #5")?;
    member.pr_number = None;
    let mut named = companions(&s, entry(&s, 10)?).into_iter();
    assert_eq!(named.next().as_deref(), Some("#5 · Follow the selected lane"));
    Ok(())
}

#[test]
fn each_reason_has_words_that_are_true_whenever_drover_sends_it() -> Checked {
    let mut s = board()?;
    for (code, reason, note, full) in [
        (
            "law",
            "it changes the `[law]` gate list",
            "changes the law gates",
            "it changes the `[law]` gate list",
        ),
        (
            "ratchet",
            "",
            "needs its own ratchet check",
            "needs its own ratchet check",
        ),
        (
            "failed_check",
            " ",
            "failed a check at this commit",
            "failed a check at this commit",
        ),
        (
            "failed_check",
            "its own check failed at this head",
            "failed a check at this commit",
            "its own check failed at this head",
        ),
        ("error", "host lost", "could not join a bundle", "host lost"),
        (
            "ci_edit",
            "it edits a workflow",
            "changes CI or policy files",
            "it edits a workflow",
        ),
        ("new_rule", "", "new rule", "new rule"),
    ] {
        item(&mut s, 9)?.checks_alone = serde_json::from_value(json!({"code": code, "reason": reason}))?;
        let shown = alone(&s, entry(&s, 9)?).ok_or("no note")?;
        assert_eq!(shown.note, format!("Checks alone: {note}"));
        assert_eq!(shown.reason, format!("Checks alone: {full}"));
    }
    Ok(())
}

#[test]
fn a_pull_request_left_out_says_why() -> Checked {
    let mut s = board()?;
    let shown = alone(&s, entry(&s, 9)?).ok_or("no note")?;
    assert_eq!(shown.note, "Checks alone: conflicts with staging");
    assert_eq!(
        shown.reason,
        "Checks alone: it does not merge into the integration branch"
    );
    item(&mut s, 9)?.checks_alone = Some(ChecksAlone::default());
    let shown = alone(&s, entry(&s, 9)?).ok_or("no note")?;
    assert_eq!(
        (shown.note.as_str(), shown.reason.as_str()),
        ("Checks alone", "Checks alone")
    );

    s.status
        .iter_mut()
        .flat_map(|st| &mut st.repos)
        .for_each(|r| r.integration.clear());
    let why: ChecksAlone = serde_json::from_value(json!({"code": "conflict"}))?;
    item(&mut s, 9)?.checks_alone = Some(why.clone());
    let note = alone(&s, entry(&s, 9)?).map(|a| a.note);
    assert_eq!(note.as_deref(), Some("Checks alone: conflicts with the target branch"));
    item(&mut s, 5)?.checks_alone = Some(why);
    assert_eq!(alone(&s, entry(&s, 5)?), None);
    let mut done = entry(&s, 9)?.clone();
    done.stage = IssueStage::Closed;
    assert_eq!(alone(&s, &done), None);
    Ok(())
}

#[test]
fn issue_detail_does_not_repeat_the_batch_in_its_hold_reason() -> Checked {
    let mut s = board()?;
    assert_eq!(detail_wait(&s, entry(&s, 5)?), None);
    assert_eq!(detail_wait(&s, entry(&s, 9)?), Some("heavy build slot busy"));
    let member = s.queue.iter_mut().find(|q| q.issue == 5).ok_or("no #5")?;
    member.waiting = Some("hit a host error, retrying (in batch b7f3 with #10, #11)".into());
    assert_eq!(detail_wait(&s, entry(&s, 5)?), Some("hit a host error, retrying"));
    Ok(())
}

#[test]
fn an_older_server_changes_nothing() -> Checked {
    let mut s = board()?;
    let checks = s.status.iter_mut().flat_map(|st| &mut st.queue_items);
    checks.for_each(|i| (i.batch, i.checks_alone) = (None, None));
    assert_eq!(
        drawn(&s, "", false, false, ""),
        ["In progress 5", "#1", "#5", "#9", "#10", "#11", "Queued 1", "#12"]
    );
    for q in &s.queue {
        assert_eq!((bundle(&s, q), alone(&s, q)), (None, None));
        assert_eq!(row_status(&s, q, false, true), work::queue_status(&s, q, false, true));
        assert_eq!(detail_wait(&s, q), fleet::wait_reason(q));
    }
    Ok(())
}

#[test]
fn arrange_points_back_at_the_rows_it_was_given() {
    let slot = |in_progress, bundle: Option<&str>| Slot {
        in_progress,
        epic: None,
        bundle: bundle.map(str::to_owned),
    };
    let slots = [slot(true, Some("a/1")), slot(false, None), slot(false, Some("a/1"))];
    let nest = Nest {
        epic: false,
        bundle: true,
    };
    assert_eq!(
        rails::arrange(&slots, |_| false),
        [
            Placed::Section {
                title: "In progress",
                count: 2
            },
            Placed::Bundle {
                key: "a/1".into(),
                shown: 2,
                indented: false
            },
            Placed::Row { index: 0, nest },
            Placed::Row { index: 2, nest },
            Placed::Section {
                title: "Queued",
                count: 1
            },
            Placed::Row {
                index: 1,
                nest: Nest::default()
            },
        ]
    );
    assert_eq!(rails::arrange(&[], |_| false), []);
}
