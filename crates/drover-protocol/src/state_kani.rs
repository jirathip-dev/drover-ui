use super::*;

fn any_connection_state() -> ConnectionState {
    let idx: u8 = kani::any();
    kani::assume(idx < 5);
    match idx {
        0 => ConnectionState::Disconnected,
        1 => ConnectionState::Connecting,
        2 => ConnectionState::Live,
        3 => ConnectionState::Reconnecting,
        _ => ConnectionState::Offline,
    }
}

fn any_issue_stage() -> IssueStage {
    let idx: u8 = kani::any();
    kani::assume(idx < 15);
    match idx {
        0 => IssueStage::Queued,
        1 => IssueStage::Spike,
        2 => IssueStage::Design,
        3 => IssueStage::Architect,
        4 => IssueStage::Impl,
        5 => IssueStage::Checking,
        6 => IssueStage::Review,
        7 => IssueStage::Verify,
        8 => IssueStage::Fix,
        9 => IssueStage::ReadyToMerge,
        10 => IssueStage::Merged,
        11 => IssueStage::WaitingAsk,
        12 => IssueStage::Parked,
        13 => IssueStage::Closed,
        _ => IssueStage::Unknown,
    }
}

fn make_event(seq: i64) -> EventRecord {
    EventRecord {
        seq,
        ts: 0,
        repo: String::new(),
        issue: None,
        kind: String::new(),
        actor: String::new(),
        data: serde_json::Value::Null,
    }
}

fn make_queue_entry(repo: &str, issue: u64, position: i64, stage: IssueStage) -> QueueEntry {
    QueueEntry {
        repo: repo.to_owned(),
        issue,
        position,
        stage,
        ..QueueEntry::default()
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn verify_event_seq_bounds_exact() {
    let s0: i64 = kani::any();
    let s1: i64 = kani::any();
    let s2: i64 = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= 3);
    let events = [make_event(s0), make_event(s1), make_event(s2)];
    let slice = &events[..len];

    match event_seq_bounds(slice) {
        None => assert_eq!(len, 0),
        Some((min_seq, max_seq)) => {
            assert!(len > 0);
            assert!(min_seq <= max_seq);
            let mut saw_min = false;
            let mut saw_max = false;
            for ev in slice {
                assert!(ev.seq >= min_seq && ev.seq <= max_seq);
                if ev.seq == min_seq {
                    saw_min = true;
                }
                if ev.seq == max_seq {
                    saw_max = true;
                }
            }
            assert!(saw_min && saw_max);
        }
    }
}

#[kani::proof]
fn verify_connection_state_machine_laws() {
    let prev = any_connection_state();
    let next = any_connection_state();
    let init_rev: u64 = kani::any();
    let init_reconnects: u64 = kani::any();
    let init_stale: bool = kani::any();
    let init_refresh: bool = kani::any();

    let mut state = BoardState {
        revision: init_rev,
        connection: prev,
        stale: init_stale,
        refresh_needed: init_refresh,
        sse_reconnects: init_reconnects,
        ..BoardState::default()
    };

    let change = state.reduce(ReducerAction::ConnectionChanged(next));
    if prev == next {
        assert_eq!(change, StateChange::default());
        assert_eq!(state.revision, init_rev);
        assert_eq!(state.sse_reconnects, init_reconnects);
        assert_eq!(state.stale, init_stale);
        assert_eq!(state.refresh_needed, init_refresh);
    } else {
        assert!(change.changed && change.connection_changed);
        assert_eq!(state.connection, next);
        assert_eq!(state.revision, init_rev.saturating_add(1));
        match next {
            ConnectionState::Reconnecting => {
                assert!(state.stale);
                assert_eq!(state.sse_reconnects, init_reconnects.saturating_add(1));
                assert!(!change.should_refresh);
            }
            ConnectionState::Offline | ConnectionState::Disconnected => {
                assert!(state.stale);
                assert_eq!(state.sse_reconnects, init_reconnects);
                assert!(!change.should_refresh);
            }
            ConnectionState::Live => {
                assert!(state.refresh_needed);
                assert!(change.should_refresh);
                assert_eq!(state.sse_reconnects, init_reconnects);
            }
            ConnectionState::Connecting => {
                assert_eq!(state.stale, init_stale);
                assert_eq!(state.sse_reconnects, init_reconnects);
                assert!(!change.should_refresh);
            }
        }
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn verify_board_state_error_clear_bumps_revision_once() {
    let had_error: bool = kani::any();
    let init_rev: u64 = kani::any();
    let mut state = BoardState {
        revision: init_rev,
        last_error: had_error.then(|| "err".to_owned()),
        ..BoardState::default()
    };

    let clear = state.reduce(ReducerAction::ErrorCleared);
    assert_eq!(clear.changed, had_error);
    assert!(state.last_error.is_none());
    assert_eq!(state.revision, init_rev.saturating_add(u64::from(had_error)));
    std::mem::forget(state);
}

#[kani::proof]
#[kani::unwind(2)]
fn verify_board_state_retention_cap_is_never_zero() {
    let init_rev: u64 = kani::any();
    let requested: usize = kani::any();
    let mut state = BoardState {
        revision: init_rev,
        ..BoardState::default()
    };
    state.set_max_retained_events(requested);
    assert_eq!(state.max_retained_events(), requested.max(1));
    assert_eq!(state.revision, init_rev);
    std::mem::forget(state);
}

#[kani::proof]
fn verify_live_event_history_gap_and_rewind_predicate() {
    let newest_existing: i64 = kani::any();
    let oldest_fresh: i64 = kani::any();
    let newest_fresh: i64 = kani::any();
    kani::assume(oldest_fresh <= newest_fresh);

    let replace = should_replace_live_history(newest_existing, oldest_fresh, newest_fresh);
    let is_rewind = newest_fresh < newest_existing;
    let is_gap = oldest_fresh > newest_existing.saturating_add(1);
    assert_eq!(replace, is_rewind || is_gap);

    if !is_rewind && !is_gap {
        assert!(!replace);
        assert!(newest_fresh >= newest_existing);
        assert!(oldest_fresh <= newest_existing.saturating_add(1));
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn verify_queue_parked_ignores_terminal_items() {
    let stage = any_issue_stage();
    let issue: u64 = kani::any();
    let target: u64 = kani::any();
    let parked: bool = kani::any();

    let mut state = BoardState::default();
    state.snapshot.queue = vec![make_queue_entry("", issue, 0, stage)];
    let change = state.apply_queue_parked("", target, parked);
    if stage.is_terminal() || issue != target {
        assert!(!change.changed);
        assert_eq!(state.snapshot.queue[0].stage, stage);
    } else {
        let want = if parked { IssueStage::Parked } else { IssueStage::Queued };
        assert_eq!(state.snapshot.queue[0].stage, want);
        assert_eq!(change.changed, stage != want);
    }
}

#[kani::proof]
fn verify_queue_removed_ignores_terminal_items() {
    let stage = any_issue_stage();
    let issue: u64 = kani::any();
    let target: u64 = kani::any();

    let entry = make_queue_entry("", issue, 0, stage);
    let retained = should_retain_queue_item(&entry, "", target);
    if stage.is_terminal() || issue != target {
        assert!(retained);
    } else {
        assert!(!retained);
    }
}

#[kani::proof]
#[kani::unwind(5)]
fn verify_newest_first_unique_is_strictly_descending_and_complete() {
    let seqs: [i64; 3] = kani::any();
    let events = [make_event(seqs[0]), make_event(seqs[1]), make_event(seqs[2])];

    let ordered = newest_first_unique(&events);
    for pair in ordered.windows(2) {
        assert!(pair[0].seq > pair[1].seq);
    }
    for seq in seqs {
        assert!(ordered.iter().any(|ev| ev.seq == seq));
    }
    for ev in &ordered {
        assert!(seqs.contains(&ev.seq));
    }
    std::mem::forget(events);
}

fn assert_merged(events: &[EventRecord; 3], limit: usize) {
    let [a0, a1, b0] = events;
    let merged = merge_descending_bounded(&[a0, a1], &[b0], limit);
    let unique = if b0.seq == a0.seq || b0.seq == a1.seq { 2 } else { 3 };
    assert_eq!(merged.len(), limit.min(unique));
    for pair in merged.windows(2) {
        assert!(pair[0].seq > pair[1].seq);
    }
    if let Some(newest) = merged.first() {
        assert_eq!(newest.seq, a0.seq.max(b0.seq));
    }
    for ev in &merged {
        assert!(events.iter().any(|source| source.seq == ev.seq));
    }
}

fn assert_merge_law(limit: usize) {
    let (a0, a1, b0): (i64, i64, i64) = (kani::any(), kani::any(), kani::any());
    kani::assume(a0 > a1);
    let events = [make_event(a0), make_event(a1), make_event(b0)];
    assert_merged(&events, limit);
    std::mem::forget(events);
}

#[kani::proof]
#[kani::unwind(5)]
fn verify_merge_descending_bounded_truncates_to_newest() {
    assert_merge_law(0);
    assert_merge_law(1);
}

#[kani::proof]
#[kani::unwind(5)]
fn verify_merge_descending_bounded_truncates_to_newest_two() {
    assert_merge_law(2);
}

#[kani::proof]
#[kani::unwind(4)]
fn verify_unique_issues_by_position_sorts_and_dedupes() {
    let (p0, p1): (i64, i64) = (kani::any(), kani::any());
    let (i0, i1): (u64, u64) = (kani::any(), kani::any());

    let order = unique_issues_by_position(vec![(p0, i0), (p1, i1)]);
    let first = if (p0, i0) <= (p1, i1) { i0 } else { i1 };
    assert_eq!(order[0], first);
    if i0 == i1 {
        assert_eq!(order.len(), 1);
    } else {
        assert_eq!(order.len(), 2);
        assert_eq!(order[1], if first == i0 { i1 } else { i0 });
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn verify_promote_issue_moves_target_first() {
    let current: [u64; 2] = kani::any();
    kani::assume(current[0] != current[1]);

    let moved = promote_issue(&current, current[1]);
    assert!(moved.len() == 2 && moved[0] == current[1] && moved[1] == current[0]);
}

#[kani::proof]
#[kani::unwind(4)]
fn verify_promote_issue_ignores_unqueued_target() {
    let current: [u64; 2] = kani::any();
    let target: u64 = kani::any();
    kani::assume(current[0] != target && current[1] != target);
    assert!(promote_issue(&current, target).is_empty());
}

#[kani::proof]
#[kani::unwind(3)]
fn verify_queue_order_only_admits_active_entries_of_the_repo() {
    let stage = any_issue_stage();
    let entry = make_queue_entry("r", kani::any(), kani::any(), stage);
    assert_eq!(is_active_in(&entry, "r"), !stage.is_terminal());
    assert!(!is_active_in(&entry, "q"));
    std::mem::forget(entry);
}
