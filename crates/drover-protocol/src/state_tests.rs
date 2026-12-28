use super::*;
use crate::models::{NeedItem, Pet, Unreadable, WorkflowState};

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
        check: None,
        batch: None,
        checks_alone: None,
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
fn pet_changes_show_at_once_and_an_old_server_stays_without_pets() {
    let pet = |id: &str, name: &str| Pet {
        id: id.into(),
        name: name.into(),
        ..Pet::default()
    };
    let mut state = BoardState::default();
    assert!(!state.reduce(ReducerAction::PetAdded(pet("fox", "Fox"))).changed);
    assert_eq!(state.snapshot.pets, None);
    state.snapshot.pets_error = Some("busy".into());
    let list = PetList {
        pets: vec![pet("horse", "Horse")],
        agents: [("codex".into(), "horse".into())].into(),
        default: "horse".into(),
    };
    assert!(state.reduce(ReducerAction::PetsChanged(list.clone())).changed);
    assert!(!state.reduce(ReducerAction::PetsChanged(list)).changed);
    assert_eq!(state.snapshot.pets_error, None);
    assert!(state.reduce(ReducerAction::PetAdded(pet("fox", "Fox"))).changed);
    assert!(!state.reduce(ReducerAction::PetAdded(pet("fox", "Fox"))).changed);
    assert!(state.reduce(ReducerAction::PetAdded(pet("fox", "Red Fox"))).changed);
    let names: Vec<_> = state
        .snapshot
        .pets
        .iter()
        .flat_map(|list| &list.pets)
        .map(|pet| pet.name.as_str())
        .collect();
    assert_eq!(names, ["Horse", "Red Fox"]);
}

#[test]
fn clearing_a_pets_error_is_a_change() {
    let pets = PetList {
        pets: vec![Pet::default()],
        ..PetList::default()
    };
    let mut state = BoardState::default();
    state.reduce(ReducerAction::PetsChanged(pets.clone()));
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        pets_error: Some("boom".into()),
        ..BoardSnapshot::default()
    }));
    let before = state.revision;
    let change = state.reduce(ReducerAction::PetsChanged(pets.clone()));
    assert!(change.changed && state.revision == before + 1);
    assert_eq!(state.snapshot.pets_error, None);

    let settled = state.clone();
    assert_eq!(state.reduce(ReducerAction::PetsChanged(pets)), StateChange::default());
    assert_eq!(state, settled);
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

    let folded = fold_live_events(&initial, &rewound);
    let folded_seqs: Vec<i64> = folded.iter().map(|e| e.seq).collect();
    assert_eq!(folded_seqs, (1_i64..=20).rev().collect::<Vec<i64>>());

    let upper: Vec<EventRecord> = (50_i64..=100).rev().map(sample_event).collect();
    let partial_rewind: Vec<EventRecord> = (1_i64..=60).rev().map(sample_event).collect();
    let partial_seqs: Vec<i64> = fold_live_events(&upper, &partial_rewind)
        .iter()
        .map(|e| e.seq)
        .collect();
    assert_eq!(partial_seqs, (1_i64..=60).rev().collect::<Vec<i64>>());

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

    let disjoint_seqs: Vec<i64> = fold_live_events(&upper, &(1_i64..=10).rev().map(sample_event).collect::<Vec<_>>())
        .iter()
        .map(|e| e.seq)
        .collect();
    assert_eq!(disjoint_seqs, (1_i64..=10).rev().collect::<Vec<i64>>());
}

#[test]
fn fold_live_events_and_reducer_clear_history_on_empty_fresh_window() {
    let initial: Vec<EventRecord> = (1_i64..=50).rev().map(sample_event).collect();

    assert_eq!(fold_live_events(&initial, &[]), Vec::new());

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
    let mut cold = BoardState::default();
    let c1 = cold.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
    assert!(!c1.should_refresh);
    let c2 = cold.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
    assert!(c2.should_refresh && cold.refresh_needed);

    let mut warm = BoardState::default();
    warm.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 100,
        ..BoardSnapshot::default()
    }));
    warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Connecting));
    let c3 = warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
    assert!(c3.should_refresh && warm.refresh_needed);
    let c3_dup = warm.reduce(ReducerAction::ConnectionChanged(ConnectionState::Live));
    assert!(!c3_dup.changed && !c3_dup.should_refresh);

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

    state.set_max_retained_events(1);
    assert_eq!(state.revision, 4);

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
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 200,
        events: vec![sample_event(5), sample_event(4), sample_event(3)],
        ..BoardSnapshot::default()
    }));
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![5, 4, 3]);

    let change = state.reduce(ReducerAction::EventsPageLoaded(vec![sample_event(2), sample_event(1)]));
    assert!(!change.changed);
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![5, 4, 3]);

    state.set_max_events(5);
    let change = state.reduce(ReducerAction::EventsPageLoaded(vec![sample_event(2), sample_event(1)]));
    assert!(change.changed);
    assert_eq!(state.snapshot.events.len(), 5);
    state.set_max_events(2);
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![5, 4]);

    assert_eq!(BoardState::default().max_events, DEFAULT_MAX_EVENTS);
    let decoded: BoardState = serde_json::from_str(
        r#"{"connection":"disconnected","snapshot":{},"stale":false,"refresh_needed":false,"last_error":null,"sse_reconnects":0,"last_event_id":null}"#,
    )
    .expect("decode legacy BoardState");
    assert_eq!(decoded.max_events, DEFAULT_MAX_EVENTS);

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
    let mut state = BoardState::default();
    let initial: Vec<EventRecord> = (1001..=3000).rev().map(sample_event).collect();
    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 100,
        events: initial,
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.snapshot.events.len(), DEFAULT_MAX_EVENTS);
    assert_eq!(state.max_events, DEFAULT_MAX_EVENTS);

    let older_page: Vec<EventRecord> = (901..=1000).rev().map(sample_event).collect();
    let outcome = state.apply_older_events_page(&older_page, 2_200);
    assert!(outcome.changed);
    assert!(!outcome.exhausted);
    assert!(!outcome.cap_reached);
    assert_eq!(outcome.retained, 2_100);
    assert_eq!(state.max_events, 2_100);
    assert_eq!(state.snapshot.events.last().map(|ev| ev.seq), Some(901));

    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        fetched_at: 200,
        events: vec![sample_event(3002), sample_event(3001), sample_event(3000)],
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.snapshot.events.len(), 2_100);
    assert_eq!(state.snapshot.events.first().map(|ev| ev.seq), Some(3002));
    assert_eq!(state.snapshot.events.last().map(|ev| ev.seq), Some(903));

    let dup = state.apply_older_events_page(&[sample_event(903), sample_event(904)], 2_200);
    assert!(!dup.changed);
    assert!(dup.exhausted);
    assert!(!dup.cap_reached);

    let past_ceiling: Vec<EventRecord> = (700..=902).rev().map(sample_event).collect();
    let capped = state.apply_older_events_page(&past_ceiling, 2_200);
    assert!(capped.changed);
    assert!(capped.exhausted);
    assert!(capped.cap_reached);
    assert_eq!(capped.retained, 2_200);
    assert_eq!(state.max_events, 2_200);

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

    state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
        events: vec![sample_event(5), sample_event(4)],
        ..BoardSnapshot::default()
    }));
    let gen_cache = state.events_history_gen;
    assert_eq!(gen_cache, 1);

    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: vec![sample_event(7), sample_event(6), sample_event(5)],
        ..BoardSnapshot::default()
    }));
    assert_eq!(state.events_history_gen, gen_cache);

    let outcome = state.apply_older_events_page(&[sample_event(3), sample_event(2)], 100);
    assert!(outcome.changed);
    assert_eq!(state.events_history_gen, gen_cache);

    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: vec![sample_event(50), sample_event(49)],
        ..BoardSnapshot::default()
    }));
    let gen_gap = state.events_history_gen;
    assert_eq!(gen_gap, gen_cache + 1);
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![50, 49]);

    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: vec![sample_event(3), sample_event(2)],
        ..BoardSnapshot::default()
    }));
    let gen_reset = state.events_history_gen;
    assert_eq!(gen_reset, gen_gap + 1);
    let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, vec![3, 2]);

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

    let mut uncapped = BoardState::with_max_events(0);
    let outcome = uncapped.apply_older_events_page(&[sample_event(3), sample_event(2), sample_event(1)], 2);
    assert!(outcome.changed && !outcome.exhausted && !outcome.cap_reached);
    assert_eq!(outcome.retained, 3);
    assert_eq!(uncapped.max_events, 0);

    let page_change = uncapped.reduce(ReducerAction::EventsPageLoaded(vec![sample_event(4)]));
    assert!(page_change.changed);
    assert_eq!(uncapped.snapshot.events.len(), 4);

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

    assert!(
        state
            .reduce(ReducerAction::ConnectionChanged(ConnectionState::Live))
            .should_refresh
    );
    let reconnecting = state.reduce(ReducerAction::ConnectionChanged(ConnectionState::Reconnecting));
    assert!(reconnecting.connection_changed && !reconnecting.should_refresh);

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

    let mut still_open = a1.clone();
    still_open.question = "Updated?".into();
    assert!(state.reduce(ReducerAction::AskAnswered(still_open)).changed);
    assert_eq!(state.snapshot.asks.len(), 3);
    assert_eq!(state.snapshot.asks[0].question, "Updated?");
    assert_eq!(state.snapshot.asks[1].question, "Proceed?");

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

    assert!(
        !state
            .reduce(ReducerAction::AskAnswered(sample_ask("a99", "answered")))
            .changed
    );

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

    let (contiguous, replaced_c) =
        fold_live_events_checked(&[sample_event(3), sample_event(2)], &[sample_event(5), sample_event(4)]);
    assert!(!replaced_c);
    assert_eq!(contiguous.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![5, 4, 3, 2]);

    let (same_head, replaced_s) = fold_live_events_checked(
        &[sample_event(5), sample_event(4), sample_event(3)],
        &[sample_event(5), sample_event(4)],
    );
    assert!(!replaced_s);
    assert_eq!(same_head.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![5, 4, 3]);
}

#[derive(Debug, Default)]
struct EventModel {
    seqs: Vec<i64>,
    max_events: usize,
    history_gen: u64,
    revision: u64,
}

fn model_union(existing: &[i64], incoming: &[i64]) -> Vec<i64> {
    let set: std::collections::BTreeSet<i64> = existing.iter().chain(incoming).copied().collect();
    set.into_iter().rev().collect()
}

impl EventModel {
    fn trim(&mut self) -> bool {
        if self.max_events > 0 && self.seqs.len() > self.max_events {
            self.seqs.truncate(self.max_events);
            true
        } else {
            false
        }
    }

    fn cache_loaded(&mut self, seqs: &[i64]) {
        self.seqs = model_union(&[], seqs);
        self.trim();
        self.history_gen += 1;
        self.revision += 1;
    }

    fn snapshot(&mut self, fresh: &[i64]) {
        let replaced = match (fresh.iter().min(), fresh.iter().max(), self.seqs.iter().max()) {
            (None, _, _) | (_, None, _) => {
                let replaced = !self.seqs.is_empty();
                self.seqs.clear();
                replaced
            }
            (Some(_), Some(_), None) => {
                self.seqs = model_union(&[], fresh);
                true
            }
            (Some(&oldest), Some(&newest), Some(&head)) => {
                if oldest > head + 1 || newest < head {
                    self.seqs = model_union(&[], fresh);
                    true
                } else {
                    self.seqs = model_union(&self.seqs, fresh);
                    false
                }
            }
        };
        if replaced {
            self.history_gen += 1;
        }
        self.trim();
        self.revision += 1;
    }

    fn page_loaded(&mut self, page: &[i64]) {
        let mut merged = model_union(&self.seqs, page);
        if self.max_events > 0 {
            merged.truncate(self.max_events);
        }
        if merged != self.seqs {
            self.revision += 1;
        }
        self.seqs = merged;
    }

    fn older_page(&mut self, page: &[i64], max_ceiling: usize) -> EventsPageOutcome {
        if page.is_empty() {
            return EventsPageOutcome {
                changed: false,
                retained: self.seqs.len(),
                exhausted: true,
                cap_reached: false,
            };
        }
        let mut merged = model_union(&self.seqs, page);
        let ceiling = (self.max_events != 0 && max_ceiling != 0).then(|| max_ceiling.max(self.max_events));
        if let Some(limit) = ceiling {
            merged.truncate(limit);
        }
        if self.max_events > 0 && merged.len() > self.max_events {
            self.max_events = merged.len();
        }
        let changed = merged != self.seqs;
        if changed {
            self.revision += 1;
        }
        self.seqs = merged;
        let hit = ceiling.is_some_and(|limit| self.seqs.len() >= limit);
        EventsPageOutcome {
            changed,
            retained: self.seqs.len(),
            exhausted: !changed || hit,
            cap_reached: hit,
        }
    }

    fn set_max(&mut self, max_events: usize) {
        self.max_events = max_events;
        if self.trim() {
            self.revision += 1;
        }
    }
}

fn gen_seqs(rng: &mut crate::sim::SplitMix64, lo: i64, hi: i64) -> Vec<i64> {
    let mut seqs: Vec<i64> = (lo..=hi).filter(|_| rng.chance(1, 2)).collect();
    match rng.below(4) {
        0 => seqs.reverse(),
        1 => {
            seqs.sort_unstable_by(|a, b| b.cmp(a));
            if let Some(&first) = seqs.first() {
                seqs.push(first);
            }
        }
        2 => {
            for i in (1..seqs.len()).rev() {
                seqs.swap(i, rng.below(i + 1));
            }
        }
        _ => seqs.sort_unstable_by(|a, b| b.cmp(a)),
    }
    seqs
}

fn records(seqs: &[i64]) -> Vec<EventRecord> {
    seqs.iter().copied().map(sample_event).collect()
}

fn step_event_model(rng: &mut crate::sim::SplitMix64, state: &mut BoardState, model: &mut EventModel, at: &str) {
    let head = model.seqs.first().copied().unwrap_or(10);
    match rng.below(7) {
        0 => {
            let seqs = gen_seqs(rng, 1, 30);
            state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
                events: records(&seqs),
                ..BoardSnapshot::default()
            }));
            model.cache_loaded(&seqs);
            assert!(state.stale, "{at}: cache load marks stale");
        }
        1 | 2 => {
            let lo = rng.range_i64(head - 6, head + 3).max(1);
            let hi = lo + rng.range_i64(-1, 6);
            let seqs = gen_seqs(rng, lo, hi);
            state.last_error = Some("boom".into());
            state.refresh_needed = true;
            state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
                events: records(&seqs),
                ..BoardSnapshot::default()
            }));
            model.snapshot(&seqs);
            assert!(
                !state.stale && !state.refresh_needed && state.last_error.is_none(),
                "{at}"
            );
        }
        3 => {
            let seqs = gen_seqs(rng, 1, 30);
            state.reduce(ReducerAction::EventsPageLoaded(records(&seqs)));
            model.page_loaded(&seqs);
        }
        4 => {
            let oldest = model.seqs.last().copied().unwrap_or(10);
            let seqs = gen_seqs(rng, (oldest - 5).max(1), oldest + 1);
            let ceiling = rng.below(12);
            let got = state.apply_older_events_page(&records(&seqs), ceiling);
            assert_eq!(got, model.older_page(&seqs, ceiling), "{at}: older page outcome");
        }
        5 => {
            let max = rng.below(8);
            state.set_max_events(max);
            model.set_max(max);
        }
        _ => {
            let max = rng.below(8);
            state.set_max_retained_events(max);
            model.set_max(max.max(1));
        }
    }
}

#[test]
fn prop_event_reducer_matches_reference_model() {
    crate::sim::cases(0x5EED_0082_0001, 400, |case, rng| {
        let initial_max = rng.below(8);
        let mut state = BoardState::with_max_events(initial_max);
        let mut model = EventModel {
            max_events: initial_max,
            ..EventModel::default()
        };
        for step in 0..16 {
            let at = format!("case {case} step {step}");
            step_event_model(rng, &mut state, &mut model, &at);
            let seqs: Vec<i64> = state.snapshot.events.iter().map(|e| e.seq).collect();
            assert_eq!(seqs, model.seqs, "{at}: retained events");
            assert_eq!(state.max_events, model.max_events, "{at}: cap");
            assert_eq!(state.max_retained_events(), model.max_events, "{at}: retained cap");
            assert_eq!(state.events_history_gen, model.history_gen, "{at}: gen");
            assert_eq!(state.revision, model.revision, "{at}: revision");
        }
    });
}

#[test]
fn answering_an_ask_listed_only_in_status_still_reports_a_change() {
    let mut state = BoardState::default();
    let listed = sample_ask("s1", "open");
    state.snapshot.status = Some(StatusSnapshot {
        open_asks: vec![listed.clone(), sample_ask("s2", "open")],
        ..StatusSnapshot::default()
    });
    let mut answered = listed;
    answered.status = "answered".into();
    let before = state.revision;
    assert!(state.reduce(ReducerAction::AskAnswered(answered.clone())).changed);
    assert_eq!(state.revision, before + 1);
    let open: Vec<&str> = state
        .snapshot
        .status
        .as_ref()
        .unwrap()
        .open_asks
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    assert_eq!(open, vec!["s2"]);
    assert!(!state.reduce(ReducerAction::AskAnswered(answered)).changed);
}

#[test]
fn merge_events_keeps_the_last_duplicate_and_incoming_over_existing() {
    let tagged = |seq: i64, tag: &str| EventRecord {
        kind: tag.into(),
        ..sample_event(seq)
    };
    let existing = vec![tagged(3, "old"), tagged(1, "first"), tagged(1, "second")];
    let incoming = vec![tagged(2, "new"), tagged(3, "fresh")];
    let merged = merge_events(&existing, &incoming);
    let got: Vec<(i64, &str)> = merged.iter().map(|e| (e.seq, e.kind.as_str())).collect();
    assert_eq!(got, vec![(3, "fresh"), (2, "new"), (1, "second")]);
    let bounded = merge_events_bounded(&existing, &incoming, 0);
    assert_eq!(bounded.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3]);
}

#[test]
fn snapshots_keep_prior_optional_answers_only_when_the_new_fetch_failed() {
    let setup = |repos: usize| SetupSnapshot {
        repos: vec![serde_json::from_value(serde_json::json!({"repo": "r"})).unwrap(); repos],
    };
    let needs = |items: usize| NeedsYou {
        items: vec![NeedItem::default(); items],
        ..NeedsYou::default()
    };
    let pets = |count: usize| PetList {
        pets: vec![Pet::default(); count],
        ..PetList::default()
    };
    let failed = || Some("fetch failed".to_owned());
    let cases = [
        (None, failed(), Some(1)),
        (None, None, None),
        (Some(2), failed(), Some(2)),
        (Some(2), None, Some(2)),
    ];
    for (incoming, error, kept) in cases {
        let mut state = BoardState::default();
        state.snapshot.setup = Some(setup(1));
        state.snapshot.jobs = Some(vec![JobInfo::default()]);
        state.snapshot.needs_you = Some(needs(1));
        state.snapshot.pets = Some(pets(1));
        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
            setup: incoming.map(setup),
            setup_error: error.clone(),
            jobs: incoming.map(|n| vec![JobInfo::default(); n]),
            jobs_error: error.clone(),
            needs_you: incoming.map(needs),
            needs_you_error: error.clone(),
            pets: incoming.map(pets),
            pets_error: error.clone(),
            ..BoardSnapshot::default()
        }));
        let at = format!("incoming {incoming:?}, error {error:?}");
        assert_eq!(state.snapshot.setup.map(|s| s.repos.len()), kept, "{at}: setup");
        assert_eq!(state.snapshot.jobs.map(|j| j.len()), kept, "{at}: jobs");
        assert_eq!(state.snapshot.needs_you.map(|n| n.items.len()), kept, "{at}: needs you");
        assert_eq!(state.snapshot.pets.map(|p| p.pets.len()), kept, "{at}: pets");
    }
}

#[test]
fn an_answered_question_leaves_what_needs_you_at_once() {
    let ask: AskRecord = serde_json::from_value(serde_json::json!({
        "id": "q1", "repo": "atlas", "question": "Ship it?", "status": "answered"
    }))
    .unwrap();
    let item = |id: &str| NeedItem {
        id: id.into(),
        ..NeedItem::default()
    };
    for (ids, unreadable, ok) in [
        (&["ask:q1"][..], 0, true),
        (&["ask:q1"], 1, false),
        (&["ask:q1", "ask:q12"], 0, false),
    ] {
        let mut state = BoardState::default();
        assert!(!state.reduce(ReducerAction::AskAnswered(ask.clone())).changed);
        state.snapshot.needs_you = Some(NeedsYou {
            ok: false,
            items: ids.iter().map(|id| item(id)).collect(),
            unreadable: vec![Unreadable::default(); unreadable],
        });
        assert!(state.reduce(ReducerAction::AskAnswered(ask.clone())).changed);
        let needs = state.snapshot.needs_you.unwrap();
        assert_eq!((needs.items.len(), needs.ok), (ids.len() - 1, ok), "{ids:?}");
    }
}
