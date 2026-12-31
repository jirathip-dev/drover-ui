use super::*;
use crate::sim::SplitMix64;

#[cfg(not(target_arch = "wasm32"))]
#[path = "state_traces.rs"]
mod traces;

const CONNECTIONS: [ConnectionState; 5] = [
    ConnectionState::Disconnected,
    ConnectionState::Connecting,
    ConnectionState::Live,
    ConnectionState::Reconnecting,
    ConnectionState::Offline,
];

fn text(rng: &mut SplitMix64, choices: &[&str]) -> String {
    (*rng.pick(choices).unwrap()).to_owned()
}

fn issue(rng: &mut SplitMix64) -> u64 {
    rng.next_u64() % 4
}

fn events(rng: &mut SplitMix64) -> Vec<EventRecord> {
    let event = |seq| EventRecord {
        seq,
        ts: seq,
        repo: "a".into(),
        issue: None,
        kind: "merged".into(),
        actor: String::new(),
        data: serde_json::Value::Null,
    };
    (0..rng.below(5)).map(|_| event(rng.range_i64(1, 12))).collect()
}

fn queue(rng: &mut SplitMix64) -> Vec<QueueEntry> {
    (0..rng.below(5))
        .map(|_| QueueEntry {
            repo: text(rng, &["a", "b"]),
            issue: issue(rng),
            position: rng.range_i64(0, 3),
            stage: *rng.pick(&IssueStage::ALL).unwrap(),
            ..QueueEntry::default()
        })
        .collect()
}

fn pet(rng: &mut SplitMix64) -> Pet {
    Pet {
        id: text(rng, &["x", "y"]),
        name: text(rng, &["A", "B"]),
        ..Pet::default()
    }
}

fn pets(rng: &mut SplitMix64) -> PetList {
    PetList {
        pets: (0..rng.below(2)).map(|_| pet(rng)).collect(),
        ..PetList::default()
    }
}

fn snapshot(rng: &mut SplitMix64) -> BoardSnapshot {
    let pets_error = rng.chance(1, 2).then(|| "boom".to_owned());
    BoardSnapshot {
        events: events(rng),
        queue: queue(rng),
        pets: (pets_error.is_none() && rng.chance(2, 3)).then(|| pets(rng)),
        pets_error,
        ..BoardSnapshot::default()
    }
}

fn action(rng: &mut SplitMix64) -> ReducerAction {
    let repo = text(rng, &["a", "b"]);
    match rng.below(14) {
        0 => ReducerAction::CacheLoaded(snapshot(rng)),
        1 | 2 => ReducerAction::SnapshotReceived(snapshot(rng)),
        3 => ReducerAction::EventsPageLoaded(events(rng)),
        4 => ReducerAction::ConnectionChanged(*rng.pick(&CONNECTIONS).unwrap()),
        5 => ReducerAction::SseEventReceived(SseEvent::Other {
            event: "note".into(),
            data: String::new(),
            id: text(rng, &["", "1", "2"]),
        }),
        6 => ReducerAction::QueueItemRemoved {
            repo,
            issue: issue(rng),
        },
        7 => ReducerAction::QueueItemParked {
            repo,
            issue: issue(rng),
            parked: rng.chance(1, 2),
        },
        8 => ReducerAction::QueueReordered {
            repo,
            order: (0..rng.below(4)).map(|_| issue(rng)).collect(),
        },
        9 | 10 => ReducerAction::PetsChanged(pets(rng)),
        11 => ReducerAction::PetAdded(pet(rng)),
        12 => ReducerAction::ErrorOccurred(text(rng, &["a", "b"])),
        _ => ReducerAction::ErrorCleared,
    }
}

#[test]
fn bug_191_an_action_that_reports_no_change_leaves_the_state_as_it_was() {
    let (mut quiet, mut errors_cleared) = (0, 0);
    crate::sim::cases(0x5EED_0191_0001, 400, |case, rng| {
        let mut state = BoardState::with_max_events(rng.below(8));
        for step in 0..24 {
            let action = action(rng);
            let at = format!("case {case} step {step}: {action:?}");
            let cleared = matches!(action, ReducerAction::PetsChanged(_)) && state.snapshot.pets_error.is_some();
            let before = state.clone();
            if state.reduce(action).changed {
                assert_eq!(state.revision, before.revision + 1, "{at}");
            } else {
                quiet += 1;
                assert_eq!(state, before, "{at}");
            }
            errors_cleared += usize::from(cleared && state.snapshot.pets == before.snapshot.pets);
        }
    });
    assert!(
        quiet > 0 && errors_cleared > 0,
        "{quiet} quiet, {errors_cleared} cleared"
    );
}
