use drover_client::{BoardSnapshot, icons::Icon};
use drover_presentation::{
    Tone,
    board::{self, EventFilter},
    fleet, transcript,
};
use std::error::Error;

fn board() -> Result<BoardSnapshot, serde_json::Error> {
    serde_json::from_str(include_str!("../../../design/board.json"))
}

#[test]
fn cross_client_summary_filters_and_graph() -> Result<(), Box<dyn Error>> {
    let s = board()?;
    assert_eq!(fleet::summary(&s), [3, 1, 2, 20]);
    assert_eq!(fleet::blocked_count(&s), 3);
    let chips = s
        .status
        .iter()
        .flat_map(|st| &st.repos)
        .filter(|r| !r.paused && fleet::has_work(&s, r))
        .map(|r| r.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(chips, ["atlas", "ledger"]);
    let edges = fleet::edges(&s, "atlas");
    assert_eq!(
        edges.iter().map(|e| (e.prerequisite, e.dependent)).collect::<Vec<_>>(),
        [(1, 2), (2, 3)]
    );
    assert_eq!(fleet::edges(&s, "beta"), Vec::<fleet::Edge>::new());
    let second = board::pick_queue_entry(&s.queue, "atlas", 2).ok_or("missing fixture")?;
    let d = fleet::dependencies(&s, second);
    assert_eq!(d.pending, [1]);
    assert_eq!(d.completed, [50]);
    assert_eq!(d.unknown, Vec::<u64>::new());
    Ok(())
}
#[test]
fn cross_client_lane_states() -> Result<(), Box<dyn Error>> {
    let s = board()?;
    let lane = s.lanes.first().ok_or("missing worker")?;
    let row = fleet::lane_row(&s, lane, true);
    assert_eq!(row.title, "Serialize offline cache writes");
    assert!(row.moving);
    assert!(fleet::job_moving(&s, Some(lane.name.as_str()), true));
    assert!(!fleet::job_moving(&s, None, true));
    assert!(!fleet::job_moving(&s, Some(lane.name.as_str()), false));
    assert!(
        s.lanes
            .iter()
            .skip(1)
            .all(|l| !fleet::job_moving(&s, Some(&l.name), true))
    );
    for (field, tone) in [
        ("PR #14", Tone::Accent),
        ("fix", Tone::Pink),
        ("gpt-6", Tone::Muted),
        ("codex/test", Tone::Muted),
        ("42% CPU", Tone::Muted),
    ] {
        assert!(
            row.details.iter().any(|f| f.label == field && f.tone == tone),
            "missing {field}"
        );
    }
    assert!(row.details.iter().any(|f| f.label == "42% CPU" && f.detail_only));
    assert!(row.details.iter().any(|f| f.label == "PR #14" && !f.detail_only));
    let summary: Vec<_> = row
        .details
        .iter()
        .filter(|f| !f.detail_only)
        .take(2)
        .map(|f| f.label.as_str())
        .collect();
    assert_eq!(summary, ["PR #14", "Mini"]);
    assert!(s.lanes.iter().skip(1).all(|l| !fleet::lane_row(&s, l, true).moving));
    assert!(s.lanes.iter().all(|l| !fleet::lane_row(&s, l, false).moving));
    Ok(())
}
#[test]
fn cross_client_machines_slots_and_hosts() -> Result<(), Box<dyn Error>> {
    use drover_presentation::{machines, work};
    let s = board()?;
    let lanes: Vec<_> = s
        .lanes
        .iter()
        .map(|l| machines::lane_machine(&s, l).map(|m| (m.label, m.icon)))
        .collect();
    let mini = Some(("Mini".to_owned(), Some(Icon::Host)));
    let cloud = Some(("Nimbus North".to_owned(), Some(Icon::Cloud)));
    assert_eq!(lanes, [mini.clone(), cloud.clone(), None, None]);
    let queue: Vec<_> = s
        .queue
        .iter()
        .map(|q| {
            work::queue_status(&s, q, false, true)
                .machine
                .map(|m| (m.label, m.icon))
        })
        .collect();
    assert_eq!(queue, [mini, None, None, None, cloud, None]);
    let status = s.status.as_ref().ok_or("no status")?;
    let slots: Vec<_> = machines::slot_counts(status).into_iter().map(|c| c.label).collect();
    assert_eq!(
        slots,
        [
            "heavy 1/4",
            "checks Mini 2/3",
            "checks Nimbus North 1/3",
            "checks Rack 9 2/2"
        ]
    );
    let hosts: Vec<_> = status
        .repos
        .iter()
        .map(|r| machines::repo_host(&r.provider).map(|h| (h.label, h.icon)))
        .collect();
    assert_eq!(
        hosts,
        [
            Some(("Anvil".to_owned(), Some(Icon::Anvil))),
            Some(("GitHub".to_owned(), Some(Icon::Github))),
            None,
            Some(("new-forge".to_owned(), None)),
        ]
    );
    Ok(())
}
#[test]
fn cross_client_bundles_and_pull_requests_left_out() -> Result<(), Box<dyn Error>> {
    use drover_presentation::{
        bundles,
        rails::{self, QueueLine},
        repos::RepoView,
    };
    let s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/bundles.json"))?;
    let lines = rails::lines(&s, &RepoView::default(), "", false, false, |_| false);
    let mut headings = Vec::new();
    let mut bundled = Vec::new();
    for line in &lines {
        match line {
            QueueLine::Bundle { bundle, shown, .. } => headings.push(bundle.heading(*shown, s.fetched_at).label),
            QueueLine::Issue(item, nest) if nest.bundle => bundled.push(item.entry.issue),
            _ => {}
        }
    }
    assert_eq!(headings, ["Bundle of 3 · checking on Nimbus North · 12m"]);
    assert_eq!(bundled, [5, 10, 11]);
    let notes: Vec<_> = s
        .queue
        .iter()
        .filter_map(|q| Some((q.issue, bundles::alone(&s, q)?.note)))
        .collect();
    assert_eq!(notes, [(9, "Checks alone: conflicts with staging".to_owned())]);
    let older = board()?;
    assert_eq!(bundles::bundles(&older), []);
    assert!(older.queue.iter().all(|q| bundles::alone(&older, q).is_none()));
    Ok(())
}
#[test]
fn cross_client_transcript_and_event_groups() -> Result<(), Box<dyn Error>> {
    let s = board()?;
    let raw = include_str!("../../../design/output.txt");
    let blocks = transcript::parse(raw, true);
    assert!(blocks.iter().any(|v| v.kind == "prompt"));
    assert!(blocks.iter().any(|v| v.kind == "tool" && v.status == "failed"));
    assert!(blocks.iter().any(|v| v.kind == "error"));
    assert!(blocks.iter().flat_map(|v| &v.lines).any(|line| line.kind == "add"));
    assert!(
        blocks
            .iter()
            .flat_map(|v| &v.lines)
            .flat_map(|v| &v.spans)
            .any(|span| span.ink == "keyword" && span.text == "fn")
    );
    for group in EventFilter::ALL {
        assert!(
            s.events.iter().any(|e| board::event_matches_filter(e, group)),
            "no {group:?} fixture"
        );
    }
    Ok(())
}

#[test]
fn only_active_checks_move() -> Result<(), Box<dyn Error>> {
    let s = board()?;
    let mut q = s
        .queue
        .iter()
        .find(|q| q.waiting.as_deref() == Some("checks running"))
        .cloned()
        .ok_or("missing check fixture")?;
    assert!(fleet::active_check(&s, &q, true));
    assert!(!fleet::active_check(&s, &q, false));
    for wait in [
        None,
        Some("heavy build slot busy"),
        Some("checks passed"),
        Some("checks failed"),
        Some("checks pending"),
    ] {
        q.waiting = wait.map(str::to_owned);
        assert!(!fleet::active_check(&s, &q, true));
    }
    Ok(())
}

#[test]
fn only_open_unassigned_prs_offer_a_link() -> Result<(), Box<dyn Error>> {
    let mut s = board()?;
    let rows = fleet::pull_rows(&s);
    assert_eq!(rows.len(), 4);
    let external = rows.iter().find(|p| p.number == 20).ok_or("missing PR")?;
    assert_eq!(external.link_target(), Some(7));
    assert!(rows.iter().any(|p| p.tracked && p.draft && p.link_target().is_none()));
    s.issues.retain(|i| i.repo != "atlas" || i.number != 7);
    let retired = fleet::pull_rows(&s);
    let closed = retired.iter().find(|p| p.number == 20).ok_or("missing closed PR")?;
    assert_eq!(closed.link_target(), None);
    assert_eq!(closed.hold.as_deref(), Some("Issue #7 closed or unavailable"));
    Ok(())
}

#[test]
fn progress_and_holds_are_distinct() {
    use drover_client::{BoardSnapshot, QueueEntry};
    let s = BoardSnapshot::default();
    let mut q = QueueEntry {
        pr_number: Some(7),
        ..QueueEntry::default()
    };
    for status in [
        "lane working (fix)",
        "running checks",
        "checks in progress",
        "checks running",
        "",
    ] {
        q.waiting = Some(status.into());
        assert!(fleet::wait_reason(&q).is_none());
        assert!(!fleet::pr_wait(&s, &q));
    }
    q.waiting = Some("heavy build slot busy".into());
    assert!(fleet::pr_wait(&s, &q));
    q.waiting = None;
    q.pr_draft = true;
    assert!(fleet::pr_wait(&s, &q));
}

#[test]
fn spike_requires_explicit_opt_in() {
    for spike in [true, false] {
        let request = drover_client::QueueAddRequest::backlog("atlas".to_owned(), 77, "ui".to_owned(), spike);
        assert_eq!(request.spike, spike);
        assert_eq!(request.spike_timebox_secs, if spike { Some(1800) } else { None });
        assert_eq!(request.from_pr, None);
    }
}

#[test]
fn rail_follows_visible_rows_across_headers_and_ignores_hidden_and_completed_issues() -> Result<(), Box<dyn Error>> {
    use drover_presentation::rails::{self, QueueLine};
    use drover_presentation::repos::RepoFilter;
    let s = board()?;
    let edges = fleet::edges(&s, "");
    let atlas = RepoFilter::One("atlas".into()).view(&s);
    let render = |only, fold| {
        let list = rails::lines(&s, &atlas, "", only, true, |_| fold);
        let keys = list.iter().map(QueueLine::key).collect::<Vec<_>>();
        let plan = rails::layout(&keys, &edges, Some("atlas#1"), false);
        keys.into_iter().zip(plan).collect::<Vec<_>>()
    };
    let rows = render(false, false);
    assert_eq!(
        rows.iter()
            .filter(|(_, r)| r.has_node())
            .map(|(k, r)| (k.as_str(), r.blocked))
            .collect::<Vec<_>>(),
        [("atlas#1", false), ("atlas#2", true), ("atlas#3", true)]
    );
    assert!(
        rows.iter()
            .any(|(k, r)| k.is_empty() && !r.tracks.is_empty() && !r.has_node())
    );
    assert!(rows.iter().any(|(k, r)| k == "atlas#1" && r.focused));
    for filtered in [render(true, false), render(false, true)] {
        assert!(
            filtered
                .iter()
                .all(|(_, r)| !r.focused && r.tracks.iter().all(|t| !t.dim))
        );
    }
    Ok(())
}

#[test]
fn branching_reverse_and_parallel_chains_reuse_tracks_without_crossing_repositories() {
    use drover_presentation::rails::{self, Stroke};
    let keys = ["a#1", "b#1", "a#2", "b#2", "a#3", "a#4", "a#4"].map(String::from);
    let edge = |repo: &str, prerequisite, dependent| fleet::Edge {
        repo: repo.into(),
        prerequisite,
        dependent,
    };
    let edges = [
        edge("a", 1, 2),
        edge("a", 1, 3),
        edge("b", 2, 1),
        edge("a", 3, 4),
        edge("a", 4, 4),
        edge("a", 1, 2),
    ];
    let rows = rails::layout(&keys, &edges, None, false);
    assert_eq!(rows.get(2).map(|r| r.tracks.len()), Some(2));
    assert_eq!(
        rows.get(2).and_then(|r| r.tracks.first()).map(|a| a.stroke),
        Some(Stroke::Fork)
    );
    assert!(rows.get(1).is_some_and(|r| r.blocked));
    assert!(rows.get(3).is_some_and(|r| !r.blocked));
    assert_eq!(
        rows.first().and_then(|r| r.tracks.first()).map(|t| t.x),
        rows.get(5).and_then(|r| r.tracks.first()).map(|t| t.x)
    );
    assert!(!rows.last().is_some_and(rails::RailRow::has_node));
    let hidden = rails::layout(&["a#1".into(), "b#2".into()], &edges, None, true);
    assert!(hidden.iter().all(|r| r.width == 0 && !r.has_node()));
    let dense = (1..=30).map(|n| format!("a#{n}")).collect::<Vec<_>>();
    let parallel = (1..=15).map(|n| edge("a", n, 15 + n)).collect::<Vec<_>>();
    let phone = rails::layout(&dense, &parallel, None, true);
    assert!(
        phone
            .iter()
            .all(|r| r.width <= 50 && r.has_node() && r.tracks.iter().all(|t| t.x < r.width))
    );
}

#[test]
fn dense_rails_keep_independent_branches_apart_and_promote_a_selected_edge() -> Result<(), Box<dyn Error>> {
    use drover_presentation::rails::{self, Stroke};
    let keys = (1..=60).map(|n| format!("a#{n}")).collect::<Vec<_>>();
    let edges = (1..=30)
        .map(|n| fleet::Edge {
            repo: "a".into(),
            prerequisite: n,
            dependent: 30 + n,
        })
        .collect::<Vec<_>>();
    for focus in [None, Some("a#60")] {
        let plan = rails::layout(&keys, &edges, focus, true);
        assert!(plan.iter().all(|row| row.has_node() && row.width <= 50));
        let middle = plan.get(29).ok_or("missing middle row")?;
        let positions = middle
            .tracks
            .iter()
            .map(|t| t.x)
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(positions.len(), middle.tracks.len());
        assert_eq!(positions.len(), 15);
        if focus.is_some() {
            assert!(middle.tracks.iter().any(|t| !t.dim && t.stroke == Stroke::Down));
            assert!(
                plan.last().is_some_and(|r| r.focused
                    && r.blocked
                    && r.tracks.iter().any(|t| !t.dim && t.stroke == Stroke::Up))
            );
        }
    }
    Ok(())
}

#[test]
fn only_fresh_confirmed_work_moves_and_elapsed_time_follows_the_head() -> Result<(), Box<dyn Error>> {
    use drover_presentation::work::{self, Rhythm};
    let mut s = board()?;
    let fix = board::pick_queue_entry(&s.queue, "atlas", 1).ok_or("missing fix")?;
    let active = work::queue_status(&s, fix, false, true);
    assert!(active.moving);
    assert_eq!(active.phase.rhythm, Rhythm::Wave);
    assert!(!work::queue_status(&s, fix, false, false).moving);
    let ask = board::pick_queue_entry(&s.queue, "atlas", 4).ok_or("missing request")?;
    let waiting = work::queue_status(&s, ask, false, true);
    assert_eq!(waiting.label, "Needs you");
    assert_eq!(waiting.reason, None);
    assert!(!waiting.moving);
    assert_eq!(work::phase("review").rhythm, Rhythm::Breathe);
    assert_eq!(work::phase("merged").cycle_ms, 0);
    assert_eq!(work::brief_refs(&[10, 11, 12, 13]), "#10, #11 +2");
    let mut q = s
        .queue
        .iter()
        .find(|q| q.waiting.as_deref() == Some("checks running"))
        .ok_or("no check")?
        .clone();
    q.head_sha = Some("current".into());
    let mut ev = s.events.first().ok_or("no event")?.clone();
    ev.repo = q.repo.clone();
    ev.issue = Some(q.issue);
    ev.kind = "checks-started".into();
    ev.data = serde_json::json!({"head_sha":"other"});
    s.events = vec![ev.clone()];
    assert_eq!(work::queue_status(&s, &q, true, true).started, None);
    ev.seq += 1;
    ev.data = serde_json::json!({"head_sha":"current"});
    s.events.push(ev.clone());
    let active = work::queue_status(&s, &q, true, true);
    assert_eq!(active.phase.rhythm, Rhythm::Steps);
    assert_eq!(active.started, Some(ev.ts));
    ev.kind = "checks-pass".into();
    ev.seq += 1;
    s.events.push(ev);
    assert_eq!(work::queue_status(&s, &q, true, true).started, None);
    assert_eq!(work::queue_status(&s, &q, true, false).started, None);
    Ok(())
}
