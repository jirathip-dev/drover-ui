use std::collections::BTreeSet;

use drover_protocol::{BoardSnapshot, IssueStage, QueueEntry};
use proptest::prelude::*;

use super::board::{LaneGroup, group_lanes};
use super::overview::{Link, Overview};
use super::prop_boards::board;
use super::repos::RepoFilter;
use super::{Tone, fleet, signal, work};
use drover_protocol::icons::Icon;

fn terminal(stage: IssueStage) -> bool {
    matches!(stage, IssueStage::Merged | IssueStage::Closed)
}

fn finished(s: &BoardSnapshot, repo: &str, issue: u64) -> bool {
    match s.queue.iter().find(|q| q.repo == repo && q.issue == issue) {
        Some(entry) => terminal(entry.stage),
        None => s
            .recent_done
            .iter()
            .any(|done| done.repo == repo && done.issue == issue),
    }
}

fn named(q: &QueueEntry) -> BTreeSet<u64> {
    let reported: &[u64] = match q.waiting.as_deref() {
        Some("blocked by #1, #2") => &[1, 2],
        Some("blocked by #3") => &[3],
        _ => &[],
    };
    q.blocked_by.iter().chain(reported).copied().collect()
}

fn paused(s: &BoardSnapshot, repo: &str) -> bool {
    let mut repos = s.status.iter().flat_map(|status| &status.repos);
    repos.any(|status| status.name == repo && status.paused)
}

proptest! {
    #[test]
    fn prop_every_named_blocker_is_pending_finished_or_unknown_and_never_two(s in board()) {
        let mut blocked = 0;
        for q in &s.queue {
            let deps = fleet::dependencies(&s, q);
            let all = [&deps.pending[..], &deps.completed, &deps.unknown].concat();
            let unique: BTreeSet<u64> = all.iter().copied().collect();
            prop_assert_eq!(unique.len(), all.len());
            prop_assert_eq!(unique, named(q));
            for issue in &deps.completed {
                prop_assert!(finished(&s, &q.repo, *issue));
            }
            for issue in deps.pending.iter().chain(&deps.unknown) {
                prop_assert!(!finished(&s, &q.repo, *issue));
            }
            for issue in &deps.unknown {
                prop_assert!(!s.queue.iter().any(|other| other.repo == q.repo && other.issue == *issue));
            }
            let waits = q.stage == IssueStage::Parked || !deps.pending.is_empty();
            blocked += usize::from(!terminal(q.stage) && waits);
        }
        prop_assert_eq!(fleet::blocked_count(&s), blocked);
    }

    #[test]
    fn prop_an_edge_joins_active_work_to_another_issue_that_still_blocks_it(s in board()) {
        let edges = fleet::edges(&s, "");
        for edge in &edges {
            prop_assert_ne!(edge.prerequisite, edge.dependent);
            prop_assert!(!finished(&s, &edge.repo, edge.dependent) && !finished(&s, &edge.repo, edge.prerequisite));
        }
        for repo in ["a", "b"] {
            let own: Vec<_> = edges.iter().filter(|edge| edge.repo == repo).cloned().collect();
            prop_assert_eq!(fleet::edges(&s, repo), own);
        }
    }

    #[test]
    fn prop_only_a_fresh_running_lane_without_a_hold_moves(s in board()) {
        for lane in &s.lanes {
            let row = fleet::lane_row(&s, lane, true);
            let old = fleet::lane_row(&s, lane, false);
            prop_assert!(!old.moving);
            prop_assert_eq!(&fleet::LaneRow { moving: false, ..row.clone() }, &old);
            if row.moving {
                prop_assert!(matches!(lane.state.as_str(), "running" | "working") && lane.exit.is_none());
                prop_assert!(row.group != LaneGroup::Needs && row.reason.is_none());
                prop_assert!(!paused(&s, lane.repo.as_deref().unwrap_or_default()));
            }
            prop_assert_eq!(row.tone == Tone::Need, row.signal.icon == Icon::Alert);
            prop_assert!(row.tone != Tone::Need || row.group == LaneGroup::Needs);
            prop_assert_eq!(row.signal.tone, signal::tone(row.signal.icon));
        }
    }

    #[test]
    fn prop_every_lane_is_in_the_one_group_its_row_says(s in board()) {
        let groups = group_lanes(&s.lanes, &s.queue, &s.asks);
        let sorted = [
            (LaneGroup::Needs, &groups.needs),
            (LaneGroup::Working, &groups.working),
            (LaneGroup::Gate, &groups.gate),
            (LaneGroup::Recent, &groups.recent),
        ];
        prop_assert_eq!(sorted.iter().map(|(_, lanes)| lanes.len()).sum::<usize>(), s.lanes.len());
        for (group, lanes) in sorted {
            for lane in lanes {
                prop_assert_eq!(fleet::lane_row(&s, lane, true).group, group, "{}", lane.name);
            }
        }
    }

    #[test]
    fn prop_a_queue_row_moves_only_while_fresh_unblocked_work_goes_on(s in board(), checking in any::<bool>()) {
        for q in &s.queue {
            let status = work::queue_status(&s, q, checking, true);
            prop_assert!(!work::queue_status(&s, q, checking, false).moving);
            if status.moving {
                prop_assert!(!terminal(q.stage) && !q.pr_draft);
                prop_assert!(fleet::dependencies(&s, q).pending.is_empty());
                prop_assert!(q.stage != IssueStage::Checking || checking);
            }
            let asked = s.asks.iter().any(|ask| ask.is_open() && ask.repo == q.repo && ask.issue == Some(q.issue));
            let needs = q.stage == IssueStage::WaitingAsk || asked;
            prop_assert!(status.reason_tone != Tone::Need || needs);
            if needs && !(q.stage == IssueStage::WaitingAsk && paused(&s, &q.repo)) {
                prop_assert_eq!(status.reason_tone, Tone::Need);
            }
            if paused(&s, &q.repo) {
                let reason = status.reason.unwrap_or_default();
                prop_assert!(reason.to_lowercase().contains("paused"), "{reason}");
            }
        }
    }

    #[test]
    fn prop_a_repo_is_shown_or_counted_as_hidden(s in board(), name in "[abc]") {
        let view = RepoFilter::Active.view(&s);
        let repos: Vec<_> = s.status.iter().flat_map(|status| &status.repos).collect();
        let hidden: Vec<_> = repos.iter().filter(|repo| !view.shows(&repo.name)).collect();
        for repo in &hidden {
            prop_assert!(repo.paused);
            prop_assert!(!s.lanes.iter().any(|lane| lane.is_live() && lane.repo.as_ref() == Some(&repo.name)));
        }
        prop_assert_eq!(view.notice().is_some(), !hidden.is_empty());
        if let Some(notice) = view.notice() {
            let counted = format!("{} paused", hidden.len());
            prop_assert!(notice.text.contains(&counted));
            prop_assert_eq!(notice.none_active, hidden.len() == repos.len());
        }
        let all = RepoFilter::All.view(&s);
        prop_assert!(all.shows(&name) && all.shows_all() && all.notice().is_none());
        let one = RepoFilter::One("a".to_owned()).view(&s);
        prop_assert_eq!(one.shows(&name), name == "a");
    }

    #[test]
    fn prop_the_fleet_is_good_only_when_live_and_nothing_waits(
        s in board(),
        link in prop::sample::select(vec![Link::Live, Link::Stale, Link::Offline]),
        failed in any::<bool>(),
    ) {
        let s = BoardSnapshot { needs_you_error: failed.then(|| "boom".to_owned()), ..s };
        let fleet = Overview::new(&s);
        let live = s.lanes.iter().filter(|lane| lane.is_live()).count();
        prop_assert_eq!(fleet.lanes.len() + usize::try_from(fleet.more).unwrap(), live);
        let good = fleet.headline(link, 200).title == "All good";
        prop_assert_eq!(good, link == Link::Live && fleet.items.is_empty() && !failed);
        let loud = s.asks.iter().filter(|ask| ask.is_open() && !paused(&s, &ask.repo)).count();
        prop_assert!(fleet.items.len() >= loud);
        prop_assert_eq!(fleet.quiet.is_some(), live == 0);
    }
}
