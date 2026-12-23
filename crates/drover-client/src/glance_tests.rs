use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::models::{AskRecord, EventRecord, LaneInfo, QueueEntry, RepoStatus, StatusSnapshot};

const NOW: i64 = 1_800_000_000;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("drover-glance-{name}-{}", std::process::id()));
        fs::remove_dir_all(&dir).ok();
        Self(dir)
    }

    fn file(&self) -> PathBuf {
        self.0.join("shared/fleet.json")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn parsed<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn ask(id: &str, status: &str, created_at: i64) -> AskRecord {
    parsed(
        json!({ "id": id, "repo": "secret-repo", "question": "Ship the secret?", "status": status, "created_at": created_at }),
    )
}

fn lane(repo: &str, state: &str) -> LaneInfo {
    parsed(json!({ "name": format!("drv-{repo}-{state}"), "repo": repo, "state": state }))
}

fn queued(repo: &str, stage: &str) -> QueueEntry {
    parsed(json!({ "repo": repo, "issue": 7, "position": 0, "stage": stage, "title": "secret title" }))
}

fn repo(name: &str, paused: bool, recovery: bool) -> RepoStatus {
    parsed(json!({ "name": name, "paused": paused, "recovery_active": recovery }))
}

fn disk_event(ts: i64, gib: u64) -> EventRecord {
    parsed(
        json!({ "seq": ts, "ts": ts, "repo": "drover", "kind": "disk-warning", "data": { "available_bytes": gib << 30 } }),
    )
}

fn busy_board(at: i64) -> BoardState {
    BoardState {
        snapshot: BoardSnapshot {
            fetched_at: at,
            status: Some(StatusSnapshot {
                now: at,
                repos: vec![
                    repo("atlas", false, true),
                    repo("ledger", false, true),
                    repo("resting", true, true),
                ],
                ..StatusSnapshot::default()
            }),
            asks: vec![
                ask("newer", "open", 20),
                ask("older", "open", 10),
                ask("done", "answered", 1),
            ],
            lanes: vec![
                lane("atlas", "running"),
                lane("ledger", "rate-limited"),
                lane("ledger", "running"),
                lane("resting", "rate-limited"),
                lane("atlas", "done"),
            ],
            queue: vec![
                queued("atlas", "checking"),
                queued("ledger", "checking"),
                queued("resting", "checking"),
                queued("atlas", "impl"),
            ],
            ..BoardSnapshot::default()
        },
        ..BoardState::default()
    }
}

fn quiet_board(at: i64) -> BoardState {
    BoardState {
        snapshot: BoardSnapshot {
            fetched_at: at,
            ..BoardSnapshot::default()
        },
        ..BoardState::default()
    }
}

fn counters(open_asks: u64, alerts: u64, active_lanes: u64) -> FleetCounters {
    FleetCounters {
        open_asks,
        active_lanes,
        alerts,
        ..FleetCounters::default()
    }
}

fn publish(scratch: &Scratch, board: &BoardState) -> FleetUpdate {
    FleetSnapshot::publish(Some(&scratch.file()), board).unwrap()
}

#[test]
fn counters_match_the_servers_activity_contract() {
    let wire = json!({ "open_asks": 1, "active_lanes": 3, "checking": 2, "disk_free_gb": 120, "alerts": 4 });
    let read: FleetCounters = parsed(wire.clone());
    assert_eq!(serde_json::to_value(read).unwrap(), wire);
}

#[test]
fn a_board_becomes_counters_like_the_servers() {
    let scratch = Scratch::new("counts");
    let update = publish(&scratch, &busy_board(NOW));
    assert!(update.changed);
    let expected = FleetCounters {
        open_asks: 2,
        active_lanes: 4,
        checking: 2,
        disk_free_gb: 0,
        alerts: 3,
    };
    assert_eq!(update.snapshot.counters, expected);
    assert_eq!(FleetSnapshot::load(&scratch.file()), Some(update.snapshot));
}

#[test]
fn the_shared_file_names_no_repo_title_or_question() {
    let scratch = Scratch::new("private");
    publish(&scratch, &busy_board(NOW));
    let text = fs::read_to_string(scratch.file()).unwrap();
    for private in ["secret", "atlas", "ledger", "drv-"] {
        assert!(!text.contains(private), "{private} in {text}");
    }
}

#[test]
fn rows_put_the_owner_first_and_open_the_oldest_ask() {
    let scratch = Scratch::new("rows");
    let rows = publish(&scratch, &busy_board(NOW)).snapshot.rows;
    let seen: Vec<_> = rows
        .iter()
        .map(|row| (row.label.as_str(), row.value.as_str(), row.url.as_str(), row.urgent))
        .collect();
    assert_eq!(
        seen,
        [
            ("Needs you", "2", "drover://asks/older", true),
            ("Warnings", "3", "drover://status", true),
            ("Live lanes", "4", "drover://lanes", false),
            ("Checking", "2", "drover://lanes", false),
            ("Disk free", "—", "drover://status", false),
        ]
    );
    let calm = FleetCounters {
        disk_free_gb: 120,
        ..FleetCounters::default()
    };
    let calm: Vec<_> = calm
        .rows()
        .into_iter()
        .map(|row| (row.label, row.value, row.urgent))
        .collect();
    let row = |label: &str, value: &str| (label.to_owned(), value.to_owned(), false);
    assert_eq!(
        calm,
        [
            row("Needs you", "0"),
            row("Live lanes", "0"),
            row("Checking", "0"),
            row("Disk free", "120 GB"),
        ]
    );
}

#[test]
fn headlines_lead_with_what_needs_the_owner() {
    for (asks, alerts, lanes, text) in [
        (1, 3, 4, "1 needs you"),
        (2, 0, 0, "2 need you"),
        (0, 1, 4, "1 warning"),
        (0, 2, 4, "2 warnings"),
        (0, 0, 1, "1 live lane"),
        (0, 0, 5, "5 live lanes"),
        (0, 0, 0, "All quiet"),
    ] {
        let shown = counters(asks, alerts, lanes);
        assert_eq!(shown.headline(), text);
        assert_eq!(shown.needs_owner(), asks + alerts > 0, "{text}");
    }
}

#[test]
fn disk_comes_from_the_newest_fresh_report() {
    let scratch = Scratch::new("disk");
    let free = |board: &BoardState| publish(&scratch, board).snapshot.counters.disk_free_gb;
    let mut board = quiet_board(NOW);
    board.snapshot.events = vec![disk_event(NOW - 90, 40), disk_event(NOW - 30, 41)];
    assert_eq!(free(&board), 41);
    assert_eq!(free(&quiet_board(NOW + 100)), 41);
    assert_eq!(free(&quiet_board(NOW - 30 + DISK_TTL_SECS - 1)), 41);
    assert_eq!(free(&quiet_board(NOW - 30 + DISK_TTL_SECS)), 0);
    board = quiet_board(NOW + DISK_TTL_SECS);
    board.snapshot.status = Some(StatusSnapshot {
        host: Some(json!({ "disk_free_gb": 77 })),
        ..StatusSnapshot::default()
    });
    assert_eq!(free(&board), 77);
}

#[test]
fn pushed_counters_reach_widgets_and_outlive_a_board_that_lacks_them() {
    let scratch = Scratch::new("pushed");
    publish(&scratch, &busy_board(NOW));
    let pushed = FleetCounters {
        disk_free_gb: 99,
        ..counters(1, 5, 6)
    };
    assert_eq!(FleetSnapshot::record_push(&scratch.file(), pushed, NOW - 1), Ok(false));
    assert_eq!(FleetSnapshot::record_push(&scratch.file(), pushed, NOW + 10), Ok(true));
    assert_eq!(FleetSnapshot::record_push(&scratch.file(), pushed, NOW + 10), Ok(false));
    let shared = FleetSnapshot::load(&scratch.file()).unwrap();
    assert_eq!((shared.counters, shared.updated_at), (pushed, NOW + 10));
    assert_eq!(shared.rows[0].url, "drover://asks/older");

    let merged = publish(&scratch, &quiet_board(NOW + 20)).snapshot.counters;
    assert_eq!((merged.open_asks, merged.alerts, merged.disk_free_gb), (0, 5, 99));
    let edge = NOW + 10 + PUSHED_ALERTS_TTL_SECS;
    assert_eq!(publish(&scratch, &quiet_board(edge - 1)).snapshot.counters.alerts, 5);
    let later = publish(&scratch, &quiet_board(edge)).snapshot.counters;
    assert_eq!((later.alerts, later.disk_free_gb), (0, 99));

    assert_eq!(
        FleetSnapshot::record_push(&scratch.file(), counters(0, 0, 1), edge + 1),
        Ok(true)
    );
    assert_eq!(
        FleetSnapshot::load(&scratch.file()).unwrap().rows[0].url,
        "drover://status"
    );
}

#[test]
fn a_push_in_the_same_second_wins_and_drops_an_answered_ask() {
    let scratch = Scratch::new("same-second");
    publish(&scratch, &busy_board(NOW));
    assert_eq!(
        FleetSnapshot::record_push(&scratch.file(), counters(0, 0, 1), NOW),
        Ok(true)
    );
    let shared = FleetSnapshot::load(&scratch.file()).unwrap();
    assert_eq!(
        (shared.counters, shared.rows[0].url.as_str()),
        (counters(0, 0, 1), "drover://status")
    );
}

#[test]
fn cached_or_unloaded_boards_never_replace_newer_numbers() {
    let scratch = Scratch::new("cached");
    let empty = publish(&scratch, &BoardState::default());
    assert!(!empty.changed && !scratch.file().exists());

    let kept = publish(&scratch, &busy_board(NOW)).snapshot;
    let cached = |at| BoardState {
        stale: true,
        ..quiet_board(at)
    };
    for board in [BoardState::default(), cached(NOW - 1), cached(NOW)] {
        let update = publish(&scratch, &board);
        assert_eq!((update.snapshot, update.changed), (kept.clone(), false));
    }
    assert!(publish(&scratch, &cached(NOW + 1)).changed);
    let live = publish(&scratch, &busy_board(NOW - 5));
    assert_eq!((live.changed, live.snapshot.updated_at), (true, NOW - 5));
}

#[test]
fn widgets_reload_on_new_numbers_or_after_a_minute() {
    let scratch = Scratch::new("reload");
    let changed = |board: &BoardState| publish(&scratch, board).changed;
    assert!(changed(&busy_board(NOW)));
    assert!(!changed(&busy_board(NOW + REWRITE_SECS - 1)));
    assert!(changed(&busy_board(NOW + REWRITE_SECS)));
    assert!(changed(&quiet_board(NOW + REWRITE_SECS + 1)));
}

#[test]
fn numbers_age_into_stale_ones() {
    let snapshot = FleetSnapshot {
        updated_at: NOW,
        ..FleetSnapshot::default()
    };
    assert!(!snapshot.is_stale(NOW + FLEET_STALE_SECS - 1));
    assert!(snapshot.is_stale(NOW + FLEET_STALE_SECS));
    assert!(!snapshot.is_stale(NOW - 5));
}

#[test]
fn damaged_foreign_and_cleared_files_read_as_absent() {
    let scratch = Scratch::new("damaged");
    let path = scratch.file();
    assert_eq!(FleetSnapshot::load(&path), None);
    assert_eq!(FleetSnapshot::clear(&path), Ok(()));
    let written = publish(&scratch, &busy_board(NOW)).snapshot;
    for damaged in ["{\"version\":1,", "[]", "{\"version\":2}"] {
        fs::write(&path, damaged).unwrap();
        assert_eq!(FleetSnapshot::load(&path), None, "{damaged}");
    }
    assert_eq!(publish(&scratch, &busy_board(NOW)).snapshot, written);
    assert_eq!(FleetSnapshot::clear(&path), Ok(()));
    assert!(!path.exists());
}

#[test]
fn an_unwritable_group_reports_the_failure() {
    let scratch = Scratch::new("unwritable");
    fs::create_dir_all(&scratch.0).unwrap();
    fs::write(scratch.0.join("shared"), "a file, not a folder").unwrap();
    let refused = FleetSnapshot::publish(Some(&scratch.file()), &busy_board(NOW));
    assert!(matches!(refused, Err(ClientError::Cache { .. })), "{refused:?}");
    assert!(FleetSnapshot::clear(&scratch.file()).is_err());
    let unshared = FleetSnapshot::publish(None, &busy_board(NOW)).unwrap();
    assert_eq!(unshared.snapshot.counters.open_asks, 2);
}
