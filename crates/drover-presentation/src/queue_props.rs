use std::collections::{BTreeMap, BTreeSet, HashMap};

use drover_protocol::{FleetIssue, HostIssue, IssueStage, QueueEntry};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{from_value, json};

use super::board::{self, StepState, partition_queue_sections};
use super::fleet::Edge;
use super::prop_boards::{board, issue, repo};
use super::queue_key;
use super::rails::{Placed, QueueLine, Slot, Stroke, arrange, layout, lines};
use super::repos::RepoFilter;

fn keys(rows: &[board::RankedQueueEntry<'_>]) -> Vec<String> {
    rows.iter()
        .map(|row| queue_key(&row.entry.repo, row.entry.issue))
        .collect()
}

fn filter() -> impl Strategy<Value = RepoFilter> {
    select(vec![
        RepoFilter::All,
        RepoFilter::Active,
        RepoFilter::One("a".to_owned()),
    ])
}

fn members() -> impl Strategy<Value = Vec<FleetIssue>> {
    let member = (
        repo(),
        issue(),
        select(vec!["epic:one", "epic:two", "bug"]),
        any::<bool>(),
    );
    let member = member.prop_map(|(repo, number, label, open)| {
        let state = if open { "open" } else { "CLOSED" };
        from_value(json!({ "repo": repo, "number": number, "title": "t", "state": state, "labels": [label] })).unwrap()
    });
    vec(member, 0..8)
}

fn slots() -> impl Strategy<Value = Vec<Slot>> {
    let slot = (
        prop::option::of("[ef]"),
        prop::option::of(select(vec!["x", "y"])),
        any::<bool>(),
    );
    vec(slot, 0..12).prop_map(|slots| {
        let mut slots: Vec<Slot> = slots
            .into_iter()
            .map(|(epic, bundle, in_progress)| Slot {
                in_progress,
                epic,
                bundle: bundle.map(str::to_owned),
            })
            .collect();
        slots.sort_by_key(|slot| !slot.in_progress);
        slots
    })
}

proptest! {
    #[test]
    fn prop_every_active_issue_in_view_has_one_row_and_only_waiting_ones_a_rank(s in board(), filter in filter()) {
        let view = filter.view(&s);
        let (active, queued) = partition_queue_sections(&s.queue, &HashMap::new(), &view, "");
        let listed: BTreeSet<String> = keys(&active).into_iter().chain(keys(&queued)).collect();
        let wanted: BTreeSet<String> = s
            .queue
            .iter()
            .filter(|q| !q.stage.is_terminal() && view.shows(&q.repo))
            .map(|q| queue_key(&q.repo, q.issue))
            .collect();
        prop_assert_eq!(listed.len(), active.len() + queued.len());
        prop_assert_eq!(listed, wanted);
        prop_assert!(active.iter().all(|row| row.rank.is_none()));
        for row in &queued {
            prop_assert!(row.entry.lane.is_none());
            prop_assert!(matches!(row.entry.stage, IssueStage::Queued | IssueStage::Parked));
        }
        let ranks: Vec<usize> = queued.iter().filter_map(|row| row.rank).collect();
        prop_assert_eq!(ranks.len(), queued.len());
        prop_assert!(ranks.windows(2).all(|pair| pair[0] < pair[1]));
        prop_assert!(queued.windows(2).all(|pair| pair[0].entry.position <= pair[1].entry.position));
        if !view.hides_paused() {
            prop_assert_eq!(ranks, (1..=queued.len()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn prop_a_search_only_hides_rows_and_keeps_their_rank(s in board(), query in select(vec!["a#", "#3", "draft", "blocked", "REVIEW", "zzz"])) {
        let view = RepoFilter::All.view(&s);
        let whole = partition_queue_sections(&s.queue, &HashMap::new(), &view, "");
        let found = partition_queue_sections(&s.queue, &HashMap::new(), &view, query);
        for (found, whole) in [(&found.0, &whole.0), (&found.1, &whole.1)] {
            let matches = |q: &QueueEntry| board::queue_search_text(q, &[]).contains(&query.to_lowercase());
            let kept: Vec<_> = whole.iter().filter(|row| matches(row.entry)).cloned().collect();
            prop_assert_eq!(found, &kept);
        }
    }

    #[test]
    fn prop_an_epic_counts_each_member_once(open in members(), closed in members()) {
        let progress = board::epic_progress(&open, &closed, &[]);
        let mut first: BTreeMap<String, (&str, bool)> = BTreeMap::new();
        for issue in open.iter().chain(&closed) {
            if let Some(slug) = issue.labels[0].strip_prefix("epic:") {
                let key = queue_key(&issue.repo, issue.number);
                first.entry(key).or_insert((slug, issue.state == "CLOSED"));
            }
        }
        for slug in ["one", "two"] {
            let own = || first.values().filter(|(epic, _)| *epic == slug);
            let counted = progress.get(slug).copied().unwrap_or_default();
            prop_assert_eq!(counted.total, own().count());
            prop_assert_eq!(counted.merged, own().filter(|(_, closed)| *closed).count());
        }
    }

    #[test]
    fn prop_merged_work_is_listed_once_newest_first_within_its_window(s in board(), hours in 0..3_u64, now in 0..9000_i64) {
        let view = RepoFilter::All.view(&s);
        let items = board::recent_done_items(&s.recent_done, None, &[], &view, "", hours, now);
        let keys: BTreeSet<String> = items.iter().map(|item| queue_key(&item.repo, item.issue)).collect();
        prop_assert_eq!(keys.len(), items.len());
        prop_assert!(items.windows(2).all(|pair| pair[0].merged_at >= pair[1].merged_at));
        let cutoff = now - i64::try_from(hours).unwrap() * 3600;
        let fresh = |at: i64| at == 0 || at >= cutoff;
        prop_assert!(items.iter().all(|item| fresh(item.merged_at)));
        for done in s.recent_done.iter().filter(|done| fresh(done.merged_at)) {
            let newest = items.iter().find(|item| item.repo == done.repo && item.issue == done.issue);
            prop_assert!(newest.is_some_and(|item| item.merged_at >= done.merged_at));
        }
    }

    #[test]
    fn prop_the_backlog_is_the_open_issues_that_are_not_queued(s in board(), states in vec(select(vec!["open", "", "OPEN", "closed"]), 8)) {
        let issues: Vec<HostIssue> = (1..)
            .zip(states)
            .map(|(number, state): (u64, _)| from_value(json!({ "number": number, "title": "t", "state": state })).unwrap())
            .collect();
        let listed = board::filter_backlog_issues(&issues, &s.queue, "a", "");
        for issue in &issues {
            let queued = s.queue.iter().any(|q| q.repo == "a" && q.issue == issue.number);
            let shown = listed.iter().any(|item| item.number == issue.number);
            prop_assert_eq!(shown, !queued && issue.state != "closed");
        }
    }

    #[test]
    fn prop_an_issue_offers_to_join_the_queue_or_to_leave_it_but_never_both(
        s in board(),
        state in select(vec!["open", "closed", "CLOSED"]),
        stage in prop::option::of(select(IssueStage::ALL.to_vec())),
    ) {
        for entry in s.queue.iter().map(Some).chain([None]) {
            let actions = board::issue_sheet_actions(entry, state, stage);
            prop_assert!(!(actions.can_enqueue && actions.can_remove));
            prop_assert!(!actions.can_queue_act || actions.can_remove);
            prop_assert!(state == "open" || !actions.can_enqueue && !actions.can_queue_act);
            prop_assert_eq!(actions.can_remove, entry.is_some_and(|q| !q.stage.is_terminal()));
        }
    }

    #[test]
    fn prop_a_workflow_has_at_most_one_active_step_after_finished_ones(
        stage in select(IssueStage::ALL.to_vec()),
        done in vec(select(vec!["Design", "architect", "impl", "review"]), 0..3),
    ) {
        let mut q = QueueEntry { stage, ..QueueEntry::default() };
        q.workflow.done = done.into_iter().map(str::to_owned).collect();
        let steps = board::workflow_steps(&q);
        let active: Vec<usize> = (0..steps.len()).filter(|at| steps[*at].state == StepState::Active).collect();
        prop_assert!(active.len() <= 1);
        if stage != IssueStage::Fix && let Some(at) = active.first() {
            prop_assert!(steps[..*at].iter().all(|step| step.state == StepState::Done));
        }
        for step in &steps {
            let said = q.workflow.done.iter().any(|name| name.eq_ignore_ascii_case(step.id));
            prop_assert!(step.state == StepState::Done || !(said || stage == IssueStage::Merged));
        }
    }

    #[test]
    fn prop_headings_add_up_and_a_folded_epic_hides_exactly_its_rows(slots in slots(), folds in any::<bool>()) {
        let placed = arrange(&slots, |slug| folds && slug == "e");
        let mut rows = BTreeSet::new();
        let (mut counted, mut hidden) = (0, 0);
        for (at, line) in placed.iter().enumerate() {
            match line {
                Placed::Section { count, .. } => counted += count,
                Placed::Epic { visible, folded, slug } => {
                    prop_assert_eq!(*folded, folds && slug == "e");
                    hidden += if *folded { *visible } else { 0 };
                }
                Placed::Bundle { key, shown, .. } => {
                    let own = &placed[at + 1..=at + shown];
                    let inside = |line: &Placed| matches!(line, Placed::Row { index, nest } if nest.bundle && slots[*index].bundle.as_ref() == Some(key));
                    prop_assert!(own.iter().all(inside));
                    prop_assert_eq!(slots.iter().filter(|slot| slot.bundle.as_ref() == Some(key)).count(), *shown);
                }
                Placed::Row { index, nest } => {
                    prop_assert!(rows.insert(*index));
                    prop_assert_eq!(nest.bundle, slots[*index].bundle.is_some());
                }
            }
        }
        prop_assert_eq!(counted, slots.len());
        prop_assert_eq!(rows.len() + hidden, slots.len());
    }

    #[test]
    fn prop_grouping_moves_rows_but_never_loses_one(s in board(), epics in any::<bool>(), only_queued in any::<bool>()) {
        let view = RepoFilter::All.view(&s);
        let drawn = |group| {
            let lines = lines(&s, &view, "", only_queued, group, |_| false);
            let keys = lines.iter().map(QueueLine::key).filter(|key| !key.is_empty());
            keys.collect::<Vec<_>>()
        };
        let (mut grouped, mut plain) = (drawn(epics), drawn(false));
        let unique: BTreeSet<_> = grouped.iter().cloned().collect();
        prop_assert_eq!(unique.len(), grouped.len());
        grouped.sort_unstable();
        plain.sort_unstable();
        prop_assert_eq!(grouped, plain);
    }

    #[test]
    fn prop_rails_stay_in_their_gutter_and_mark_who_is_blocked(
        count in 1..14_usize,
        pairs in vec((0..14_u64, 0..14_u64), 0..24),
        focus in prop::option::of(0..14_usize),
        compact in any::<bool>(),
    ) {
        let keys: Vec<String> = (0_u64..).take(count).map(|issue| queue_key("a", issue)).collect();
        let edges: Vec<Edge> = pairs
            .iter()
            .map(|&(prerequisite, dependent)| Edge { repo: "a".to_owned(), prerequisite, dependent })
            .collect();
        let focus = focus.map(|issue| format!("a#{issue}"));
        let rows = layout(&keys, &edges, focus.as_deref(), compact);
        prop_assert_eq!(rows.len(), count);
        let listed = |issue: u64| usize::try_from(issue).unwrap() < count;
        let drawn: Vec<_> = pairs.iter().filter(|(a, b)| a != b && listed(*a) && listed(*b)).collect();
        for (issue, row) in (0_u64..).zip(&rows) {
            prop_assert_eq!(row.blocked, drawn.iter().any(|(_, to)| *to == issue));
            prop_assert_eq!(row.has_node(), drawn.iter().any(|(from, to)| *from == issue || *to == issue));
            prop_assert!(row.tracks.iter().all(|track| track.x < row.width));
            let widest = if compact { 50 } else { 135 };
            prop_assert!(row.width <= widest);
            for track in &row.tracks {
                let shared: Vec<Stroke> = row.tracks.iter().filter(|other| other.x == track.x).map(|other| other.stroke).collect();
                let meets = shared.len() == 2 && shared.contains(&Stroke::Up) && shared.contains(&Stroke::Down);
                prop_assert!(shared.len() == 1 || meets, "{shared:?}");
            }
        }
    }
}
