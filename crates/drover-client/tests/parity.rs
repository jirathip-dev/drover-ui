use drover_client::{
    BoardSnapshot,
    presentation::{
        Tone,
        board::{self, EventFilter},
        fleet, transcript,
    },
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
        ("fix", Tone::Purple),
        ("gpt-6", Tone::Cyan),
        ("codex/test", Tone::Muted),
        ("42% CPU", Tone::Muted),
    ] {
        assert!(
            row.details.iter().any(|f| f.label == field && f.tone == tone),
            "missing {field}"
        );
    }
    assert!(s.lanes.iter().skip(1).all(|l| !fleet::lane_row(&s, l, true).moving));
    assert!(s.lanes.iter().all(|l| !fleet::lane_row(&s, l, false).moving));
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
