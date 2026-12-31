#[path = "bench/fixture.rs"]
mod fixture;
#[path = "bench/retained.rs"]
mod retained;

use std::error::Error;

use drover_protocol::{BoardSnapshot, BoardState, ReducerAction};
use fixture::{board_json, draws};
use retained::holds;
use serde_json::{Value, json};

type Removal = (&'static str, fn(&mut BoardSnapshot));

fn refreshed(seqs: &[i64]) -> Result<BoardState, Box<dyn Error>> {
    let events: Vec<Value> = seqs
        .iter()
        .map(|seq| json!({ "seq": seq, "ts": seq, "repo": "repo", "kind": "merged" }))
        .collect();
    let snapshot: BoardSnapshot = serde_json::from_value(json!({ "events": events }))?;
    let mut state = BoardState::default();
    state.reduce(ReducerAction::SnapshotReceived(snapshot));
    Ok(state)
}

#[test]
fn a_refresh_that_keeps_every_event_once_is_accepted() -> Result<(), Box<dyn Error>> {
    holds(&refreshed(&[9, 8, 7, 6, 5])?, 9, 5)
}

#[test]
fn a_refresh_that_loses_repeats_or_reorders_an_event_is_refused() -> Result<(), Box<dyn Error>> {
    for (case, seqs) in [
        ("missing", vec![9, 8, 6, 5]),
        ("duplicate", vec![9, 8, 7, 7, 6, 5]),
        ("one missing and one duplicate", vec![9, 8, 8, 6, 5]),
        ("out of order", vec![9, 7, 8, 6, 5]),
        ("newest missing", vec![8, 7, 6, 5]),
        ("oldest missing", vec![9, 8, 7, 6]),
        ("empty", vec![]),
    ] {
        let mut state = refreshed(&[9, 8, 7, 6, 5])?;
        let kept = state.snapshot.events.clone();
        state.snapshot.events = seqs
            .iter()
            .filter_map(|seq| kept.iter().find(|event| event.seq == *seq).cloned())
            .collect();
        assert_eq!(state.snapshot.events.len(), seqs.len(), "{case}");
        assert!(holds(&state, 9, 5).is_err(), "{case} events must be refused");
    }
    Ok(())
}

#[test]
fn a_board_without_drafts_external_pull_requests_or_whole_batches_is_refused() -> Result<(), Box<dyn Error>> {
    let full: BoardSnapshot = serde_json::from_value(board_json(20, 20))?;
    draws(&full)?;
    let without: [Removal; 4] = [
        ("drafts", |s| s.queue.iter_mut().for_each(|q| q.pr_draft = false)),
        ("external pull requests", |s| s.status = None),
        ("batches", |s| s.queue.iter_mut().for_each(|q| q.batch = None)),
        ("a batch member", |s| {
            s.queue.retain(|q| q.issue != 2);
            s.queue
                .iter_mut()
                .filter_map(|q| q.batch.as_mut())
                .for_each(|b| b.members.retain(|m| m.issue != 2));
        }),
    ];
    for (case, remove) in without {
        let mut board = full.clone();
        remove(&mut board);
        assert!(draws(&board).is_err(), "a board without {case} must be refused");
    }
    Ok(())
}
