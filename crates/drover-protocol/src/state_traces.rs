use proptest::collection::vec;
use proptest::prelude::*;

use super::super::*;

fn repo() -> impl Strategy<Value = String> {
    prop_oneof![Just("a".to_owned()), Just("b".to_owned())]
}

fn stage() -> impl Strategy<Value = IssueStage> {
    prop::sample::select(IssueStage::ALL.to_vec())
}

fn connection() -> impl Strategy<Value = ConnectionState> {
    prop::sample::select(vec![
        ConnectionState::Disconnected,
        ConnectionState::Connecting,
        ConnectionState::Live,
        ConnectionState::Reconnecting,
        ConnectionState::Offline,
    ])
}

fn events() -> impl Strategy<Value = Vec<EventRecord>> {
    vec(0..24_i64, 0..10).prop_map(|seqs| {
        seqs.into_iter()
            .map(|seq| EventRecord {
                seq,
                ts: seq,
                repo: "a".to_owned(),
                issue: None,
                kind: "merged".to_owned(),
                actor: String::new(),
                data: serde_json::Value::Null,
            })
            .collect()
    })
}

fn queue() -> impl Strategy<Value = Vec<QueueEntry>> {
    let entry = (repo(), 1..6_u64, 0..6_i64, stage()).prop_map(|(repo, issue, position, stage)| QueueEntry {
        repo,
        issue,
        position,
        stage,
        ..QueueEntry::default()
    });
    vec(entry, 0..8)
}

fn pet() -> impl Strategy<Value = Pet> {
    ("[xyz]", "[A-B]").prop_map(|(id, name)| Pet {
        id,
        name,
        ..Pet::default()
    })
}

fn pets() -> impl Strategy<Value = PetList> {
    vec(pet(), 0..3).prop_map(|pets| PetList {
        pets,
        ..PetList::default()
    })
}

fn snapshot() -> impl Strategy<Value = BoardSnapshot> {
    let pets_or_error = prop_oneof![
        prop::option::of(pets()).prop_map(|pets| (pets, None)),
        Just((None, Some("boom".to_owned()))),
    ];
    (events(), queue(), pets_or_error).prop_map(|(events, queue, (pets, pets_error))| BoardSnapshot {
        queue,
        events,
        pets,
        pets_error,
        ..BoardSnapshot::default()
    })
}

fn action() -> impl Strategy<Value = ReducerAction> {
    prop_oneof![
        snapshot().prop_map(ReducerAction::CacheLoaded),
        snapshot().prop_map(ReducerAction::SnapshotReceived),
        events().prop_map(ReducerAction::EventsPageLoaded),
        connection().prop_map(ReducerAction::ConnectionChanged),
        "[0-2]?".prop_map(|id| ReducerAction::SseEventReceived(SseEvent::Update {
            reason: String::new(),
            id
        })),
        "[0-2]?".prop_map(|id| ReducerAction::SseEventReceived(SseEvent::Other {
            event: "note".to_owned(),
            data: String::new(),
            id
        })),
        quiet_action(),
        quiet_action(),
    ]
}

fn quiet_action() -> impl Strategy<Value = ReducerAction> {
    prop_oneof![
        (repo(), 1..6_u64).prop_map(|(repo, issue)| ReducerAction::QueueItemRemoved { repo, issue }),
        (repo(), 1..6_u64, any::<bool>()).prop_map(|(repo, issue, parked)| ReducerAction::QueueItemParked {
            repo,
            issue,
            parked
        }),
        (repo(), vec(1..6_u64, 0..6)).prop_map(|(repo, order)| ReducerAction::QueueReordered { repo, order }),
        connection().prop_map(ReducerAction::ConnectionChanged),
        pets().prop_map(ReducerAction::PetsChanged),
        pet().prop_map(ReducerAction::PetAdded),
        "[ab]".prop_map(ReducerAction::ErrorOccurred),
        Just(ReducerAction::ErrorCleared),
    ]
}

fn finished(state: &BoardState) -> Vec<(String, u64, IssueStage)> {
    let mut done: Vec<_> = state
        .snapshot
        .queue
        .iter()
        .filter(|item| item.stage.is_terminal())
        .map(|item| (item.repo.clone(), item.issue, item.stage))
        .collect();
    done.sort_unstable_by_key(|(repo, issue, stage)| (repo.clone(), *issue, stage.as_str()));
    done
}

fn board() -> impl Strategy<Value = BoardState> {
    (0..12_usize, snapshot()).prop_map(|(max_events, snapshot)| {
        let mut state = BoardState::with_max_events(max_events);
        state.reduce(ReducerAction::SnapshotReceived(snapshot));
        state
    })
}

proptest! {
    #[test]
    fn prop_every_trace_keeps_the_board_laws(max_events in 0..12_usize, trace in vec(action(), 1..24)) {
        let mut state = BoardState::with_max_events(max_events);
        for action in trace {
            let before = state.clone();
            let replaces = matches!(action, ReducerAction::CacheLoaded(_) | ReducerAction::SnapshotReceived(_));
            let change = state.reduce(action);

            if change.changed {
                prop_assert_eq!(state.revision, before.revision + 1);
            } else {
                prop_assert_eq!(&state, &before);
            }
            prop_assert_eq!(change.connection_changed, state.connection != before.connection);
            prop_assert!(!change.should_refresh || state.refresh_needed);
            prop_assert!(state.sse_reconnects >= before.sse_reconnects);
            prop_assert!(state.snapshot.events.windows(2).all(|pair| pair[0].seq > pair[1].seq));
            prop_assert!(max_events == 0 || state.snapshot.events.len() <= max_events);
            if !replaces {
                prop_assert_eq!(state.events_history_gen, before.events_history_gen);
                prop_assert_eq!(finished(&state), finished(&before));
            }
        }
    }

    #[test]
    fn prop_repeating_an_optimistic_action_changes_nothing(mut state in board(), action in quiet_action()) {
        state.reduce(action.clone());
        let once = state.clone();
        prop_assert_eq!(state.reduce(action), StateChange::default());
        prop_assert_eq!(state, once);
    }

    #[test]
    fn prop_move_to_top_keeps_every_active_issue(mut state in board(), repo in repo(), issue in 1..6_u64) {
        let before = state.repo_queue_order(&repo);
        let wanted = state.move_to_top_order(&repo, issue);
        if !before.contains(&issue) {
            prop_assert!(wanted.is_empty());
            return Ok(());
        }
        let rest: Vec<u64> = before.iter().copied().filter(|&other| other != issue).collect();
        prop_assert_eq!(&wanted, &[vec![issue], rest].concat());

        let other = if repo == "a" { "b" } else { "a" };
        let untouched = state.repo_queue_order(other);
        state.reduce(ReducerAction::QueueReordered { repo: repo.clone(), order: wanted.clone() });
        prop_assert_eq!(state.repo_queue_order(&repo), wanted);
        prop_assert_eq!(state.repo_queue_order(other), untouched);
    }

    #[test]
    fn prop_merging_a_page_twice_is_the_same_as_once(existing in events(), page in events(), cap in 1..16_usize) {
        let once = merge_events_bounded(&existing, &page, cap);
        prop_assert_eq!(merge_events_bounded(&once, &page, cap), once);
    }
}
