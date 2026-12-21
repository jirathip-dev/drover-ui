use super::*;
use crate::models::WorkflowState;

fn sample_entry(repo: &str, issue: u64, position: i64) -> QueueEntry {
    QueueEntry {
        repo: repo.into(),
        issue,
        position,
        stage: IssueStage::Queued,
        round: 0,
        blocked_by: Vec::new(),
        lane: None,
        pr_number: None,
        pr_url: None,
        pr_draft: false,
        issue_url: None,
        title: Some(format!("Issue #{issue}")),
        head_sha: None,
        failed_heads: Vec::new(),
        last_verdict: None,
        waiting: None,
        updated_at: 100,
        workflow: WorkflowState::default(),
    }
}

fn sample_event(seq: i64) -> EventRecord {
    EventRecord {
        seq,
        ts: seq * 10,
        repo: "drover-ui".into(),
        issue: Some(49),
        kind: "merged".into(),
        actor: "drover".into(),
        data: serde_json::Value::Null,
    }
}

#[test]
fn reducer_tracks_cache_sse_reconnect_and_snapshot_lifecycle() {
    let mut state = BoardState::default();
    let cached = BoardSnapshot {
        fetched_at: 100,
        events: vec![sample_event(5), sample_event(4)],
        ..BoardSnapshot::default()
    };
    let c1 = state.reduce(ReducerAction::CacheLoaded(cached));
    assert!(c1.changed && state.stale);

    let c_conn = state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
    assert!(c_conn.connection_changed && !c_conn.should_refresh && !state.refresh_needed);

    let c2 = state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
    assert!(c2.connection_changed && c2.should_refresh && state.refresh_needed);
    assert!(
        !state
            .reduce(ReducerAction::ConnectionChanged(ConnectionState::Live))
            .changed
    );

    let c3 = state.reduce(ReducerAction::SseEventReceived(SseEvent::Update {
        reason: "tick".into(),
        id: "ev-9".into(),
    }));
    assert!(c3.should_refresh);
    assert_eq!(state.last_event_id.as_deref(), Some("ev-9"));

    let fresh = BoardSnapshot {
        fetched_at: 200,
        events: vec![sample_event(6), sample_event(5)],
        ..BoardSnapshot::default()
    };
    state.reduce(ReducerAction::SnapshotReceived(fresh));
    assert!(!state.stale && !state.refresh_needed && state.last_error.is_none());
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![6, 5, 4]);

    state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Reconnecting));
    assert!(state.stale);
    assert_eq!(state.sse_reconnects, 1);
}

#[test]
fn optimistic_queue_and_ask_mutations_update_state() {
    let mut state = BoardState::default();
    state.snapshot.queue = vec![sample_entry("r", 10, 0), sample_entry("r", 20, 1)];
    assert_eq!(state.move_to_top_order("r", 20), vec![20, 10]);

    let reordered = state.reduce(ReducerAction::QueueReordered {
        repo: "r".into(),
        order: vec![20, 10],
    });
    assert!(reordered.changed);
    assert_eq!(state.repo_queue_order("r"), vec![20, 10]);

    state.reduce(ReducerAction::QueueItemParked {
        repo: "r".into(),
        issue: 10,
        parked: true,
    });
    assert_eq!(state.snapshot.queue[1].stage, IssueStage::Parked);

    state.reduce(ReducerAction::QueueItemRemoved {
        repo: "r".into(),
        issue: 20,
    });
    assert_eq!(state.repo_queue_order("r"), vec![10]);
}

#[test]
fn fold_live_events_replaces_history_on_sequence_gap() {
    let old = vec![sample_event(3), sample_event(2)];
    let gapped = vec![sample_event(10), sample_event(9)];
    let folded = fold_live_events(&old, &gapped);
    let seqs: Vec<i64> = folded.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![10, 9]);
}

#[test]
fn reducer_enforces_bounded_event_retention_across_overlapping_windows() {
    let mut state = BoardState::default().with_max_retained_events(100);
    for step in 0_i64..6 {
        let start = step * 40 + 1;
        let end = start + 79;
        let window: Vec<EventRecord> = (start..=end).rev().map(sample_event).collect();
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            fetched_at: end,
            events: window,
            ..BoardSnapshot::default()
        }));
        assert!(state.snapshot.events.len() <= 100);
    }

    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    let expected: Vec<i64> = (181..=280).rev().collect();
    assert_eq!(seqs, expected);

    // Lowering the retention cap trims existing retained history immediately.
    state.set_max_retained_events(25);
    let trimmed: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(trimmed, (256..=280).rev().collect::<Vec<i64>>());
}

#[test]
fn default_fold_live_events_caps_at_default_max_retained_events() {
    let mut retained = Vec::new();
    for start in (1_i64..=5_401).step_by(200) {
        let window: Vec<EventRecord> = (start..start + 250).rev().map(sample_event).collect();
        retained = fold_live_events(&retained, &window);
        assert!(retained.len() <= DEFAULT_MAX_RETAINED_EVENTS);
    }
    assert_eq!(retained.len(), DEFAULT_MAX_RETAINED_EVENTS);
    assert_eq!(retained.first().map(|e| e.seq), Some(5_650));
    assert_eq!(retained.last().map(|e| e.seq), Some(651));
}

#[test]
fn fold_live_events_and_reducer_reset_on_overlapping_and_disjoint_rewinds() {
    let initial: Vec<EventRecord> = (1_i64..=100).rev().map(sample_event).collect();
    let rewound: Vec<EventRecord> = (1_i64..=20).rev().map(sample_event).collect();

    // Overlapping rewind (1..=100 -> 1..=20) must drop obsolete events 21..=100.
    let folded = fold_live_events(&initial, &rewound);
    let folded_seqs: Vec<i64> = folded.iter().map(|e| e.seq).collect();
    assert_eq!(folded_seqs, (1_i64..=20).rev().collect::<Vec<i64>>());

    // Partial overlapping rewind (50..=100 -> 1..=60) must drop obsolete events 61..=100.
    let upper: Vec<EventRecord> = (50_i64..=100).rev().map(sample_event).collect();
    let partial_rewind: Vec<EventRecord> = (1_i64..=60).rev().map(sample_event).collect();
    let partial_seqs: Vec<i64> = fold_live_events(&upper, &partial_rewind)
        .iter()
        .map(|e| e.seq)
        .collect();
    assert_eq!(partial_seqs, (1_i64..=60).rev().collect::<Vec<i64>>());

    // Same behavior through BoardState::reduce(SnapshotReceived).
    let mut state = BoardState::default();
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 100,
        events: initial,
        ..BoardSnapshot::default()
    }));
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 200,
        events: rewound,
        ..BoardSnapshot::default()
    }));
    let reduced_seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(reduced_seqs, (1_i64..=20).rev().collect::<Vec<i64>>());

    // Disjoint rewind (50..=100 -> 1..=10) also resets cleanly.
    let disjoint_seqs: Vec<i64> = fold_live_events(&upper, &(1_i64..=10).rev().map(sample_event).collect::<Vec<_>>())
        .iter()
        .map(|e| e.seq)
        .collect();
    assert_eq!(disjoint_seqs, (1_i64..=10).rev().collect::<Vec<i64>>());
}

#[test]
fn fold_live_events_and_reducer_clear_history_on_empty_fresh_window() {
    let initial: Vec<EventRecord> = (1_i64..=50).rev().map(sample_event).collect();

    // Direct fold with empty fresh window clears obsolete retained history.
    assert_eq!(fold_live_events(&initial, &[]), Vec::new());

    // Reducer SnapshotReceived with empty events clears retained history and resumes cleanly on new events.
    let mut state = BoardState::default();
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 100,
        events: initial,
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.snapshot.events.len(), 50);

    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 200,
        events: Vec::new(),
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.snapshot.events, Vec::new());

    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 300,
        events: (1_i64..=5).rev().map(sample_event).collect(),
        ..BoardSnapshot::default()
    }));
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![5, 4, 3, 2, 1]);
}

#[test]
fn connecting_to_live_always_requires_refresh_after_cold_warm_and_errored_states() {
    // Cold state: Disconnected -> Connecting -> Live must trigger refresh so silent SSE cannot leave board empty.
    let mut cold = BoardState::default();
    let c1 = cold.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
    assert!(!c1.should_refresh);
    let c2 = cold.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
    assert!(c2.should_refresh && cold.refresh_needed);

    // Warm state: even after a fresh initial snapshot, Connecting -> Live must still require a post-subscribe
    // refresh so changes between the initial HTTP snapshot and SSE connect are never lost on a quiet stream.
    let mut warm = BoardState::default();
    warm.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 100,
        ..BoardSnapshot::default()
    }));
    warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
    let c3 = warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
    assert!(c3.should_refresh && warm.refresh_needed);
    // Redundant Live -> Live transition remains a no-op.
    let c3_dup = warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
    assert!(!c3_dup.changed && !c3_dup.should_refresh);

    // After an ErrorOccurred (e.g., failed refresh on resume), Connecting -> Live must require refresh.
    let mut errored = BoardState::default();
    errored.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 100,
        ..BoardSnapshot::default()
    }));
    errored.reduce(ReducerAction::ErrorOccurred("503 unavailable".into()));
    errored.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
    let c4 = errored.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
    assert!(c4.should_refresh && errored.refresh_needed);
}

#[test]
fn revision_increments_monotonically_on_every_state_change() {
    let mut state = BoardState::default();
    assert_eq!(state.revision, 0);

    state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
        fetched_at: 10,
        events: vec![sample_event(1), sample_event(2)],
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.revision, 1);

    // No-op transition leaves revision unchanged.
    state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Disconnected));
    assert_eq!(state.revision, 1);

    state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
    assert_eq!(state.revision, 2);

    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 20,
        events: vec![sample_event(3), sample_event(2)],
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.revision, 3);

    // Trimming retained events increments revision.
    state.set_max_retained_events(1);
    assert_eq!(state.revision, 4);

    // Setting a larger cap without trimming leaves revision unchanged.
    state.set_max_retained_events(10);
    assert_eq!(state.revision, 4);
}

#[test]
fn snapshot_and_pagination_trim_events_to_configurable_cap() {
    let mut state = BoardState::with_max_events(3);
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 100,
        events: vec![sample_event(3), sample_event(2), sample_event(1)],
        ..BoardSnapshot::default()
    }));
    // Merging a newer overlapping window trims the oldest events to stay at max_events=3.
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 200,
        events: vec![sample_event(5), sample_event(4), sample_event(3)],
        ..BoardSnapshot::default()
    }));
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![5, 4, 3]);

    // Loading an older page cannot grow past max_events either.
    let change = state.reduce(ReducerAction::EventsPageLoaded(vec![sample_event(2), sample_event(1)]));
    assert!(!change.changed);
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![5, 4, 3]);

    // Raising the cap allows older pages; lowering trims immediately.
    state.set_max_events(5);
    let change = state.reduce(ReducerAction::EventsPageLoaded(vec![sample_event(2), sample_event(1)]));
    assert!(change.changed);
    assert_eq!(state.snapshot.events.len(), 5);
    state.set_max_events(2);
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![5, 4]);

    // Default cap is DEFAULT_MAX_EVENTS, and legacy JSON without max_events deserializes with it.
    assert_eq!(BoardState::default().max_events, DEFAULT_MAX_EVENTS);
    let decoded: BoardState = serde_json::from_str(
        r#"{"connection":"disconnected","snapshot":{},"stale":false,"refresh_needed":false,"last_error":null,"sse_reconnects":0,"last_event_id":null}"#,
    )
    .expect("decode legacy BoardState");
    assert_eq!(decoded.max_events, DEFAULT_MAX_EVENTS);

    // Zero disables trimming.
    let mut uncapped = BoardState::with_max_events(0);
    uncapped.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: vec![sample_event(2), sample_event(1)],
        ..BoardSnapshot::default()
    }));
    uncapped.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: vec![sample_event(4), sample_event(3), sample_event(2)],
        ..BoardSnapshot::default()
    }));
    assert_eq!(uncapped.snapshot.events.len(), 4);
}

#[test]
fn apply_older_events_page_expands_past_live_cap_and_marks_exhausted_at_ceiling() {
    // Fill BoardState to the default 2,000 live cap (seqs 1001..=3000).
    let mut state = BoardState::default();
    let initial: Vec<EventRecord> = (1001..=3000).rev().map(sample_event).collect();
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 100,
        events: initial,
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.snapshot.events.len(), DEFAULT_MAX_EVENTS);
    assert_eq!(state.max_events, DEFAULT_MAX_EVENTS);

    // Loading an older page expands retention past 2,000 and keeps the older events.
    let older_page: Vec<EventRecord> = (901..=1000).rev().map(sample_event).collect();
    let outcome = state.apply_older_events_page(&older_page, 2_200);
    assert!(outcome.changed);
    assert!(!outcome.exhausted);
    assert!(!outcome.cap_reached);
    assert_eq!(outcome.retained, 2_100);
    assert_eq!(state.max_events, 2_100);
    assert_eq!(state.snapshot.events.last().map(|ev| ev.seq), Some(901));

    // A subsequent live snapshot keeps the expanded cap instead of dropping back to 2,000.
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 200,
        events: vec![sample_event(3002), sample_event(3001), sample_event(3000)],
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.snapshot.events.len(), 2_100);
    assert_eq!(state.snapshot.events.first().map(|ev| ev.seq), Some(3002));
    assert_eq!(state.snapshot.events.last().map(|ev| ev.seq), Some(903));

    // Duplicate-only page reports unchanged + exhausted without cap_reached.
    let dup = state.apply_older_events_page(&[sample_event(903), sample_event(904)], 2_200);
    assert!(!dup.changed);
    assert!(dup.exhausted);
    assert!(!dup.cap_reached);

    // Hitting max_ceiling retains up to the ceiling and sets exhausted + cap_reached.
    let past_ceiling: Vec<EventRecord> = (700..=902).rev().map(sample_event).collect();
    let capped = state.apply_older_events_page(&past_ceiling, 2_200);
    assert!(capped.changed);
    assert!(capped.exhausted);
    assert!(capped.cap_reached);
    assert_eq!(capped.retained, 2_200);
    assert_eq!(state.max_events, 2_200);

    // Empty page is always exhausted and not cap_reached.
    let empty = state.apply_older_events_page(&[], 2_200);
    assert!(!empty.changed && empty.exhausted && !empty.cap_reached);
}

#[test]
fn repo_queue_order_and_mutations_ignore_terminal_entries() {
    let mut merged = sample_entry("r", 10, 0);
    merged.stage = IssueStage::Merged;
    let mut closed = sample_entry("r", 11, 1);
    closed.stage = IssueStage::Closed;
    let active_a = sample_entry("r", 20, 2);
    let active_b = sample_entry("r", 30, 3);

    let mut state = BoardState::default();
    state.snapshot.queue = vec![merged, closed, active_a, active_b];

    assert_eq!(state.repo_queue_order("r"), vec![20, 30]);
    assert_eq!(state.move_to_top_order("r", 30), vec![30, 20]);
    assert!(
        state.move_to_top_order("r", 10).is_empty(),
        "merged entries must not produce a reorder payload"
    );
    assert!(
        state.move_to_top_order("r", 11).is_empty(),
        "closed entries must not produce a reorder payload"
    );

    // Optimistic park/remove/reorder must leave terminal entries untouched.
    assert!(
        !state
            .reduce(ReducerAction::QueueItemParked {
                repo: "r".into(),
                issue: 10,
                parked: true,
            })
            .changed
    );
    assert!(
        !state
            .reduce(ReducerAction::QueueItemRemoved {
                repo: "r".into(),
                issue: 11,
            })
            .changed
    );
    assert_eq!(state.snapshot.queue[0].stage, IssueStage::Merged);
    assert_eq!(state.snapshot.queue[1].stage, IssueStage::Closed);
}

#[test]
fn events_history_gen_advances_only_when_history_is_replaced() {
    let mut state = BoardState::default();
    assert_eq!(state.events_history_gen, 0);

    // CacheLoaded replaces history.
    state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
        events: vec![sample_event(5), sample_event(4)],
        ..BoardSnapshot::default()
    }));
    let gen_cache = state.events_history_gen;
    assert_eq!(gen_cache, 1);

    // Overlapping live snapshot preserves generation.
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: vec![sample_event(7), sample_event(6), sample_event(5)],
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.events_history_gen, gen_cache);

    // Paginating older pages preserves generation.
    let outcome = state.apply_older_events_page(&[sample_event(3), sample_event(2)], 100);
    assert!(outcome.changed);
    assert_eq!(state.events_history_gen, gen_cache);

    // Sequence gap replaces history and advances generation.
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: vec![sample_event(50), sample_event(49)],
        ..BoardSnapshot::default()
    }));
    let gen_gap = state.events_history_gen;
    assert_eq!(gen_gap, gen_cache + 1);
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![50, 49]);

    // Backwards sequence reset also replaces history and advances generation.
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: vec![sample_event(3), sample_event(2)],
        ..BoardSnapshot::default()
    }));
    let gen_reset = state.events_history_gen;
    assert_eq!(gen_reset, gen_gap + 1);
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![3, 2]);

    // Emptying history advances generation, while empty -> empty does not.
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot::default()));
    assert_eq!(state.events_history_gen, gen_reset + 1);
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot::default()));
    assert_eq!(state.events_history_gen, gen_reset + 1);
}

#[test]
fn overlapping_backwards_sequence_reset_replaces_obsolete_events_and_bumps_generation() {
    let mut state = BoardState::default();
    let cached_events: Vec<EventRecord> = (1..=100).rev().map(sample_event).collect();
    state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
        fetched_at: 100,
        events: cached_events,
        ..BoardSnapshot::default()
    }));
    let gen_before = state.events_history_gen;
    assert_eq!(state.snapshot.events.len(), 100);

    // Server restarts/resets sequence to 1..=10 (overlapping the cached 1..=100 range).
    let reset_events: Vec<EventRecord> = (1..=10).rev().map(sample_event).collect();
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 200,
        events: reset_events,
        ..BoardSnapshot::default()
    }));

    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    let expected: Vec<i64> = (1..=10).rev().collect();
    assert_eq!(
        seqs, expected,
        "obsolete events 11..=100 must be dropped on overlapping backwards reset"
    );
    assert_eq!(
        state.events_history_gen,
        gen_before + 1,
        "overlapping backwards reset must bump events_history_gen to invalidate outstanding pagination"
    );
}

#[test]
fn snapshot_default_done_hours_and_uncapped_pagination_boundaries() {
    let decoded: BoardSnapshot = serde_json::from_str("{}").expect("decode empty BoardSnapshot");
    assert_eq!(decoded.done_hours, DEFAULT_DONE_HOURS);

    // Uncapped BoardState (max_events == 0) must stay uncapped even when max_ceiling > 0.
    let mut uncapped = BoardState::with_max_events(0);
    let outcome = uncapped.apply_older_events_page(&[sample_event(3), sample_event(2), sample_event(1)], 2);
    assert!(outcome.changed && !outcome.exhausted && !outcome.cap_reached);
    assert_eq!(outcome.retained, 3);
    assert_eq!(uncapped.max_events, 0);

    // EventsPageLoaded on uncapped state must keep all merged events instead of truncating to 0.
    let page_change = uncapped.reduce(ReducerAction::EventsPageLoaded(vec![sample_event(4)]));
    assert!(page_change.changed);
    assert_eq!(uncapped.snapshot.events.len(), 4);

    // max_ceiling == 0 disables ceiling clamping while expanding max_events.
    let mut capped = BoardState::with_max_events(2);
    let expanded = capped.apply_older_events_page(&[sample_event(3), sample_event(2), sample_event(1)], 0);
    assert!(expanded.changed && !expanded.exhausted && !expanded.cap_reached);
    assert_eq!(expanded.retained, 3);
    assert_eq!(capped.max_events, 3);
}

#[test]
fn error_state_queries_sse_ids_and_connection_should_refresh() {
    let mut state = BoardState::default();
    assert!(state.reduce(ReducerAction::ErrorOccurred("e1".into())).changed);
    assert!(!state.reduce(ReducerAction::ErrorOccurred("e1".into())).changed);
    assert!(state.reduce(ReducerAction::ErrorOccurred("e2".into())).changed);
    assert!(state.reduce(ReducerAction::ErrorCleared).changed);
    assert!(!state.reduce(ReducerAction::ErrorCleared).changed);

    // Non-Live connection transition must not request refresh even when refresh_needed is already true.
    assert!(
        state
            .reduce(ReducerAction::ConnectionChanged(ConnectionState::Live))
            .should_refresh
    );
    let reconnecting = state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Reconnecting));
    assert!(reconnecting.connection_changed && !reconnecting.should_refresh);

    // Empty SSE id does not populate last_event_id; repeated non-empty id reports unchanged.
    let empty_id = state.reduce(ReducerAction::SseEventReceived(SseEvent::Other {
        event: "ping".into(),
        data: String::new(),
        id: String::new(),
    }));
    assert!(!empty_id.changed && state.last_event_id.is_none());
    let first_id = state.reduce(ReducerAction::SseEventReceived(SseEvent::Other {
        event: "ping".into(),
        data: String::new(),
        id: "7".into(),
    }));
    assert!(first_id.changed && state.last_event_id.as_deref() == Some("7"));
    let dup_id = state.reduce(ReducerAction::SseEventReceived(SseEvent::Other {
        event: "ping".into(),
        data: String::new(),
        id: "7".into(),
    }));
    assert!(!dup_id.changed);

    state.snapshot.lanes = vec![
        LaneInfo {
            name: "live-1".into(),
            state: "working".into(),
            ..LaneInfo::default()
        },
        LaneInfo {
            name: "done-1".into(),
            state: "done".into(),
            ..LaneInfo::default()
        },
    ];
    let live: Vec<&str> = state.live_lanes().into_iter().map(|l| l.name.as_str()).collect();
    assert_eq!(live, vec!["live-1"]);
}

fn sample_ask(id: &str, status: &str) -> AskRecord {
    AskRecord {
        id: id.into(),
        repo: "r".into(),
        issue: Some(1),
        kind: "owner".into(),
        question: "Proceed?".into(),
        options: vec!["Yes".into()],
        status: status.into(),
        answer: None,
        answered_by: None,
        created_at: 10,
        answered_at: None,
        images: Vec::new(),
    }
}

fn sample_repo(name: &str, paused: bool) -> RepoStatus {
    RepoStatus {
        name: name.into(),
        provider: "anvil".into(),
        slug: name.into(),
        integration: "staging".into(),
        paused,
        auto_recovery: true,
        recovery_active: false,
        in_flight: 0,
        effective_cap: 2,
        configured_cap: 2,
        queued: 0,
        open_asks: 0,
        web_url: String::new(),
        max_rounds: 3,
        heavy: false,
        external_prs: Vec::new(),
    }
}

#[test]
fn ask_answered_open_asks_and_repo_pause_optimistic_updates() {
    let mut state = BoardState::default();
    let a1 = sample_ask("a1", "open");
    let a2 = sample_ask("a2", "open");
    let a3 = sample_ask("a3", "answered");
    state.snapshot.asks = vec![a1.clone(), a2.clone(), a3];
    state.snapshot.status = Some(StatusSnapshot {
        open_asks: vec![a1.clone(), a2.clone()],
        repos: vec![sample_repo("r1", false), sample_repo("r2", false)],
        ..StatusSnapshot::default()
    });
    assert_eq!(
        state.open_asks().into_iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        vec!["a1", "a2"]
    );

    // Updating an ask that remains open updates it in place without dropping it or touching a2.
    let mut still_open = a1.clone();
    still_open.question = "Updated?".into();
    assert!(state.reduce(ReducerAction::AskAnswered(still_open)).changed);
    assert_eq!(state.snapshot.asks.len(), 3);
    assert_eq!(state.snapshot.asks[0].question, "Updated?");
    assert_eq!(state.snapshot.asks[1].question, "Proceed?");

    // Answering a1 removes ONLY a1 from snapshot.asks (preserving open a2 and unrelated answered a3) and status.open_asks.
    let mut answered = a1;
    answered.status = "answered".into();
    assert!(state.reduce(ReducerAction::AskAnswered(answered)).changed);
    assert_eq!(
        state.snapshot.asks.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        vec!["a2", "a3"]
    );
    assert_eq!(
        state.open_asks().into_iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
        vec!["a2"]
    );
    assert_eq!(state.snapshot.status.as_ref().unwrap().open_asks.len(), 1);
    assert_eq!(state.snapshot.status.as_ref().unwrap().open_asks[0].id, "a2");

    // Answering an unknown ask reports unchanged.
    assert!(
        !state
            .reduce(ReducerAction::AskAnswered(sample_ask("a99", "answered")))
            .changed
    );

    // Pausing r1 updates ONLY r1; unknown repo reports unchanged.
    assert!(
        state
            .reduce(ReducerAction::RepoPauseUpdated(sample_repo("r1", true)))
            .changed
    );
    let repos = &state.snapshot.status.as_ref().unwrap().repos;
    assert!(repos[0].paused && !repos[1].paused);
    assert!(
        !state
            .reduce(ReducerAction::RepoPauseUpdated(sample_repo("r99", true)))
            .changed
    );
}

#[test]
fn fold_live_events_checked_exact_boundaries() {
    assert_eq!(fold_live_events_checked(&[], &[]), (Vec::new(), false));
    let (seeded, replaced) = fold_live_events_checked(&[], &[sample_event(1)]);
    assert!(replaced && seeded.len() == 1);

    // Contiguous non-overlapping live advance (`oldest_fresh == newest_existing + 1`) merges without replacement.
    let (contiguous, replaced_c) =
        fold_live_events_checked(&[sample_event(3), sample_event(2)], &[sample_event(5), sample_event(4)]);
    assert!(!replaced_c);
    assert_eq!(contiguous.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![5, 4, 3, 2]);

    // Equal newest sequence (`newest_fresh == newest_existing`) preserves older history without replacement.
    let (same_head, replaced_s) = fold_live_events_checked(
        &[sample_event(5), sample_event(4), sample_event(3)],
        &[sample_event(5), sample_event(4)],
    );
    assert!(!replaced_s);
    assert_eq!(same_head.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![5, 4, 3]);
}
