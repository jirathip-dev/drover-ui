use std::path::PathBuf;

use serde_json::json;

use super::*;
use crate::models::{AskRecord, LaneInfo, QueueEntry, RepoStatus, StatusSnapshot};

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

fn pet(id: &str, needs: bool) -> FleetPet {
    FleetPet {
        id: id.into(),
        sheet: (id != "horse").then(|| format!("/api/v1/pets/{id}/sheet?v=1")),
        row: 7,
        icon: Icon::Code,
        needs,
    }
}

fn publish(scratch: &Scratch, board: &BoardState) -> FleetUpdate {
    FleetSnapshot::publish(Some(&scratch.file()), board, FleetCrew::default()).unwrap()
}

#[test]
fn counters_match_the_servers_activity_contract() {
    let wire = json!({ "open_asks": 1, "active_lanes": 3, "checking": 2, "disk_free_gb": 120, "alerts": 4 });
    let read: FleetCounters = parsed(wire);
    let shown = json!({ "open_asks": 1, "active_lanes": 3, "checking": 2, "alerts": 4 });
    assert_eq!(serde_json::to_value(read).unwrap(), shown);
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
fn a_tap_opens_the_oldest_loud_question_or_the_fleet() {
    let scratch = Scratch::new("link");
    let mut board = busy_board(NOW);
    assert_eq!(publish(&scratch, &board).snapshot.link().url(), "drover://asks/older");
    if let Some(oldest) = board.snapshot.asks.iter_mut().find(|ask| ask.id == "older") {
        oldest.repo = "resting".into();
    }
    assert_eq!(publish(&scratch, &board).snapshot.link().url(), "drover://asks/newer");
    assert_eq!(
        publish(&scratch, &quiet_board(NOW)).snapshot.link().url(),
        "drover://fleet"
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
        assert_eq!(FleetSnapshot::pushed(None, shown, NOW).headline(), text);
        assert_eq!(shown.needs_owner(), asks + alerts > 0, "{text}");
    }
}

#[test]
fn the_number_is_the_fleet_screens_and_a_push_only_moves_the_questions() {
    let scratch = Scratch::new("needs");
    let send = |other_needs, quiet| {
        let mut board = busy_board(NOW);
        for ask in board.snapshot.asks.iter_mut().take(quiet) {
            ask.repo = "resting".into();
        }
        let crew = FleetCrew {
            lanes: vec![pet("fox", true), pet("horse", false)],
            other_needs,
        };
        FleetSnapshot::publish(Some(&scratch.file()), &board, crew)
            .unwrap()
            .snapshot
    };
    let stuck = send(2, 1);
    assert_eq!((stuck.counters.open_asks, stuck.needs()), (2, 3));
    let after = |asks| FleetSnapshot::pushed(Some(stuck.clone()), counters(asks, 0, 4), NOW + 5);
    assert_eq!([after(0), after(1), after(4)].map(|s| s.needs()), [2, 3, 5]);
    assert_eq!(after(0).link(), DeepLink::Fleet);
    assert!(after(0).lanes[0].needs);

    let asked = send(0, 1);
    assert_eq!((asked.needs(), asked.link().url().as_str()), (1, "drover://asks/older"));
    let calm = FleetSnapshot::pushed(Some(asked), counters(0, 0, 1), NOW + 5);
    assert_eq!((calm.needs(), calm.lanes), (0, vec![pet("fox", false)]));
    let resting = send(1, 2);
    assert_eq!((resting.needs(), resting.link()), (1, DeepLink::Fleet));
}

#[test]
fn a_closed_quiet_question_never_hides_a_waiting_one() {
    let scratch = Scratch::new("closed");
    let save = |asks: &[(&str, &str)]| {
        let mut board = busy_board(NOW);
        let open = |&(id, repo): &(&str, &str)| AskRecord {
            repo: repo.into(),
            ..ask(id, "open", 5)
        };
        board.snapshot.asks = asks.iter().map(open).collect();
        publish(&scratch, &board).snapshot
    };
    let push = |open_asks, at| {
        FleetSnapshot::record_push(&scratch.file(), counters(open_asks, 0, 1), at).unwrap();
        let shared = FleetSnapshot::load(&scratch.file()).unwrap();
        (shared.needs(), shared.headline(), shared.link().url())
    };
    let shown = |needs, headline: &str, link: &str| (needs, headline.to_owned(), link.to_owned());

    assert_eq!(save(&[("calm", "resting")]).needs(), 0);
    assert_eq!(push(1, NOW + 1), shown(0, "1 live lane", "drover://fleet"));
    assert_eq!(push(0, NOW + 2), shown(0, "1 live lane", "drover://fleet"));
    assert_eq!(push(1, NOW + 3), shown(1, "1 needs you", "drover://fleet"));

    assert_eq!(save(&[("calm", "resting"), ("loud", "atlas")]).needs(), 1);
    assert_eq!(push(1, NOW + 1), shown(1, "1 needs you", "drover://asks/loud"));
    assert_eq!(push(1, NOW + 2), shown(1, "1 needs you", "drover://asks/loud"));
    assert_eq!(push(2, NOW + 3), shown(2, "2 need you", "drover://asks/loud"));
}

#[test]
fn only_a_paused_repo_or_a_listed_mirror_makes_a_question_quiet() {
    let shown = |kind: &str, listed: Option<(&str, &str)>, source: &str| {
        let mut board = busy_board(NOW);
        board.snapshot.asks = vec![ask("only", "open", 5)];
        board.snapshot.asks[0].kind = kind.into();
        let items: Vec<_> = listed
            .iter()
            .map(|(kind, repo)| json!({ "id": "listed", "kind": kind, "repo": repo }))
            .collect();
        let gaps: Vec<_> = [source]
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| json!({ "source": s }))
            .collect();
        board.snapshot.needs_you = parsed(json!({ "ok": false, "items": items, "unreadable": gaps }));
        let shown = FleetSnapshot::publish(None, &board, FleetCrew::default())
            .unwrap()
            .snapshot;
        (shown.needs(), shown.link())
    };
    let loud = || (1, DeepLink::Ask { id: "only".into() });
    let mirror = Some(("mirror", "secret-repo"));
    assert_eq!(shown(MIRROR_ASK, mirror, ""), (0, DeepLink::Fleet));
    assert_eq!(shown("question", mirror, ""), loud());
    assert_eq!(shown(MIRROR_ASK, Some(("mirror", "atlas")), ""), loud());
    assert_eq!(shown(MIRROR_ASK, Some(("stuck-lane", "secret-repo")), ""), loud());
    assert_eq!(shown(MIRROR_ASK, None, "mirrors"), loud());
    assert_eq!(shown("question", None, "asks"), loud());
}

#[test]
fn an_older_files_number_is_still_shown() {
    let scratch = Scratch::new("older");
    fs::create_dir_all(scratch.0.join("shared")).unwrap();
    let old = json!({ "version": 1, "open_asks": 2, "active_lanes": 3, "disk_free_gb": 9, "updated_at": NOW,
        "rows": [{ "label": "Needs you", "value": "2", "url": "drover://asks/a", "urgent": true }], "disk_at": NOW });
    fs::write(scratch.file(), old.to_string()).unwrap();
    let read = FleetSnapshot::load(&scratch.file()).unwrap();
    assert_eq!((read.needs(), read.headline().as_str()), (2, "2 need you"));
    assert_eq!((read.shown_at(), read.lanes.len()), (NOW, 0));
}

#[test]
fn pictures_stay_small_and_leave_with_their_lane() {
    let scratch = Scratch::new("pictures");
    let path = scratch.file();
    let staff = |lanes: Vec<FleetPet>, at| {
        let crew = FleetCrew {
            lanes,
            ..FleetCrew::default()
        };
        FleetSnapshot::publish(Some(&path), &quiet_board(at), crew).unwrap()
    };
    let kept = |source: &str| fs::read(FleetSnapshot::picture(&path, source, 7)).ok();
    let sheet = "/api/v1/pets/fox/sheet?v=1";
    assert!(staff(vec![pet("fox", false), pet("horse", false)], NOW).changed);
    for source in [sheet, "fox", "horse", "gone"] {
        assert_eq!(FleetSnapshot::keep_picture(&path, source, 7, source.as_bytes()), Ok(()));
    }
    assert_eq!(FleetSnapshot::keep_picture(&path, "horse", 7, b"new"), Ok(()));
    assert_eq!([kept(sheet), kept("fox")], [Some(sheet.into()), Some(b"fox".to_vec())]);
    assert_eq!([kept("horse"), kept("gone")], [Some(b"new".to_vec()), None]);

    assert!(staff(vec![pet("horse", false)], NOW + 1).changed);
    assert_eq!(FleetSnapshot::keep_picture(&path, "horse", 6, b"other row"), Ok(()));
    assert_eq!(
        [kept(sheet), kept("fox"), kept("horse")],
        [None, None, Some(b"new".to_vec())]
    );

    let big = |size| FleetSnapshot::keep_picture(&path, "horse", 7, &vec![0; size]);
    assert!(big(FLEET_PICTURE_BYTES).is_ok());
    assert!(big(FLEET_PICTURE_BYTES + 1).is_err() && big(0).is_err());
    assert_eq!(FleetSnapshot::clear(&path), Ok(()));
    assert_eq!(kept("horse"), None);
}

#[test]
fn a_push_before_the_first_board_reaches_widgets() {
    let scratch = Scratch::new("first-push");
    let pushed = counters(1, 5, 6);
    assert_eq!(FleetSnapshot::record_push(&scratch.file(), pushed, NOW), Ok(true));
    let shared = FleetSnapshot::load(&scratch.file()).map(|shared| shared.counters);
    assert_eq!(shared, Some(pushed));
}

#[test]
fn pushed_counters_reach_widgets_and_outlive_a_board_that_lacks_them() {
    let scratch = Scratch::new("pushed");
    publish(&scratch, &busy_board(NOW));
    let pushed = counters(1, 5, 6);
    assert_eq!(FleetSnapshot::record_push(&scratch.file(), pushed, NOW - 1), Ok(false));
    assert_eq!(FleetSnapshot::record_push(&scratch.file(), pushed, NOW + 10), Ok(true));
    assert_eq!(FleetSnapshot::record_push(&scratch.file(), pushed, NOW + 10), Ok(false));
    let shared = FleetSnapshot::load(&scratch.file()).unwrap();
    assert_eq!((shared.counters, shared.updated_at), (pushed, NOW + 10));
    assert_eq!(shared.link().url(), "drover://asks/older");

    let merged = publish(&scratch, &quiet_board(NOW + 20)).snapshot.counters;
    assert_eq!((merged.open_asks, merged.alerts), (0, 5));
    let edge = NOW + 10 + PUSHED_ALERTS_TTL_SECS;
    assert_eq!(publish(&scratch, &quiet_board(edge - 1)).snapshot.counters.alerts, 5);
    let later = publish(&scratch, &quiet_board(edge)).snapshot.counters;
    assert_eq!(later.alerts, 0);

    assert_eq!(
        FleetSnapshot::record_push(&scratch.file(), counters(0, 0, 1), edge + 1),
        Ok(true)
    );
    let last = FleetSnapshot::load(&scratch.file()).unwrap();
    assert_eq!(last.link(), DeepLink::Fleet);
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
        (shared.counters, shared.link().url().as_str()),
        (counters(0, 0, 1), "drover://fleet")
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
    let crew = FleetCrew {
        lanes: vec![pet("horse", false)],
        ..FleetCrew::default()
    };
    let staffed = || {
        FleetSnapshot::publish(
            Some(&scratch.file()),
            &quiet_board(NOW + REWRITE_SECS + 1),
            crew.clone(),
        )
    };
    assert_eq!(
        [staffed(), staffed()].map(|update| update.unwrap().changed),
        [true, false]
    );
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
    let with_lanes = |lanes_at| FleetSnapshot {
        lanes: vec![pet("horse", false)],
        lanes_at,
        ..snapshot.clone()
    };
    assert_eq!([NOW - 9, NOW + 9].map(|at| with_lanes(at).shown_at()), [NOW - 9, NOW]);
    assert!(with_lanes(NOW - FLEET_STALE_SECS).is_stale(NOW));
}

#[test]
fn a_push_does_not_make_older_needs_look_new() {
    let read = |other_needs| {
        let crew = FleetCrew {
            other_needs,
            ..FleetCrew::default()
        };
        FleetSnapshot::publish(None, &quiet_board(NOW), crew).unwrap().snapshot
    };
    let at = NOW + FLEET_STALE_SECS;
    let pushed = |before| FleetSnapshot::pushed(Some(before), counters(1, 0, 0), at);
    let stuck = pushed(read(2));
    assert_eq!((stuck.needs(), stuck.keeps_board(), stuck.shown_at()), (3, true, NOW));
    assert!(stuck.is_stale(at));
    let asked = pushed(read(0));
    assert_eq!((asked.needs(), asked.keeps_board(), asked.shown_at()), (1, false, at));
    assert!(!asked.is_stale(at));
}

#[test]
fn the_same_board_after_a_push_makes_the_lanes_current_again() {
    let scratch = Scratch::new("resumed");
    let resumed = NOW + 7_200;
    let send = |at| {
        let mut board = quiet_board(at);
        board.snapshot.lanes = vec![lane("atlas", "running")];
        let crew = FleetCrew {
            lanes: vec![pet("horse", false)],
            ..FleetCrew::default()
        };
        FleetSnapshot::publish(Some(&scratch.file()), &board, crew).unwrap()
    };
    let shared = || FleetSnapshot::load(&scratch.file()).unwrap();
    let same = send(NOW).snapshot.counters;
    assert_eq!(same, counters(0, 0, 1));
    assert_eq!(FleetSnapshot::record_push(&scratch.file(), same, resumed), Ok(true));
    assert_eq!((shared().shown_at(), shared().is_stale(resumed)), (NOW, true));

    let read = send(resumed + 2);
    assert!(read.changed);
    assert_eq!(shared(), read.snapshot);
    assert_eq!(shared().shown_at(), resumed + 2);
    assert!(!send(resumed + 3).changed);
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
    let refused = FleetSnapshot::publish(Some(&scratch.file()), &busy_board(NOW), FleetCrew::default());
    assert!(matches!(refused, Err(ClientError::Cache { .. })), "{refused:?}");
    assert!(FleetSnapshot::clear(&scratch.file()).is_err());
    let unshared = FleetSnapshot::publish(None, &busy_board(NOW), FleetCrew::default()).unwrap();
    assert_eq!(unshared.snapshot.counters.open_asks, 2);
}
