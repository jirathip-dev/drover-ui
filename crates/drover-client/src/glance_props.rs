use std::sync::atomic::{AtomicU64, Ordering};

use proptest::collection::vec;
use proptest::prelude::*;
use serde_json::json;

use super::*;
use crate::models::{LaneInfo, NeedItem, NeedsYou, QueueEntry, StatusSnapshot};

static DIRS: AtomicU64 = AtomicU64::new(0);

struct Shared(PathBuf);

impl Shared {
    fn new() -> Self {
        let seq = DIRS.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!("drover-glance-props-{}-{seq}", std::process::id())))
    }

    fn file(&self) -> PathBuf {
        self.0.join("fleet.json")
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn parsed<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn repo() -> impl Strategy<Value = String> {
    prop::sample::select(vec!["secret-a".to_owned(), "secret-b".to_owned()])
}

fn ask() -> impl Strategy<Value = AskRecord> {
    let kind = prop::sample::select(vec!["owner", MIRROR_ASK]);
    ("[a-d]", repo(), kind, prop::bool::weighted(0.8), 0..4_i64).prop_map(|(id, repo, kind, open, created_at)| {
        let status = if open { "open" } else { "answered" };
        parsed(json!({
            "id": id, "repo": repo, "kind": kind, "question": "secret question", "status": status,
            "created_at": created_at,
        }))
    })
}

fn lane() -> impl Strategy<Value = LaneInfo> {
    let state = prop::sample::select(vec!["running", "rate-limited", "done"]);
    (prop::option::of(repo()), state).prop_map(|(repo, state)| LaneInfo {
        name: "secret-lane".to_owned(),
        repo,
        state: state.to_owned(),
        ..LaneInfo::default()
    })
}

fn board() -> impl Strategy<Value = BoardSnapshot> {
    let paused = (any::<bool>(), any::<bool>(), any::<bool>());
    let status = paused.prop_map(|(a, b, recovery_active)| StatusSnapshot {
        repos: [("secret-a", a), ("secret-b", b)]
            .map(|(name, paused)| parsed(json!({ "name": name, "paused": paused, "recovery_active": recovery_active })))
            .to_vec(),
        ..StatusSnapshot::default()
    });
    let mirrors = vec(repo(), 0..2).prop_map(|repos| NeedsYou {
        ok: false,
        items: repos
            .into_iter()
            .map(|repo| NeedItem {
                kind: NeedKind::Mirror,
                repo,
                ..NeedItem::default()
            })
            .collect(),
        unreadable: Vec::new(),
    });
    let queue = (
        repo(),
        prop::sample::select(vec![IssueStage::Checking, IssueStage::Queued]),
    )
        .prop_map(|(repo, stage)| QueueEntry {
            repo,
            stage,
            ..QueueEntry::default()
        });
    (
        prop::option::of(status),
        vec(ask(), 0..5),
        vec(lane(), 0..5),
        vec(queue, 0..3),
        prop::option::of(mirrors),
    )
        .prop_map(|(status, asks, lanes, queue, needs_you)| BoardSnapshot {
            status,
            asks,
            lanes,
            queue,
            needs_you,
            ..BoardSnapshot::default()
        })
}

fn pet() -> impl Strategy<Value = FleetPet> {
    ("[xy]", prop::option::of("/[pq]"), 0..3_u32, any::<bool>()).prop_map(|(id, sheet, row, needs)| FleetPet {
        id,
        sheet,
        row,
        icon: Icon::Code,
        needs,
    })
}

fn crew() -> impl Strategy<Value = FleetCrew> {
    (vec(pet(), 0..=FLEET_PETS), 0..3_u64).prop_map(|(lanes, other_needs)| FleetCrew { lanes, other_needs })
}

fn counters() -> impl Strategy<Value = FleetCounters> {
    (0..5_u64, 0..5_u64, 0..3_u64, 0..3_u64).prop_map(|(open_asks, active_lanes, checking, alerts)| FleetCounters {
        open_asks,
        active_lanes,
        checking,
        alerts,
    })
}

#[derive(Debug, Clone)]
enum Step {
    Board {
        board: Box<BoardSnapshot>,
        crew: FleetCrew,
        at: i64,
        cached: bool,
    },
    Push {
        counters: FleetCounters,
        at: i64,
    },
    Clear,
}

fn at() -> impl Strategy<Value = i64> {
    prop_oneof![Just(0), 1..200_i64, 1..4000_i64]
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (board(), crew(), at(), any::<bool>())
            .prop_map(|(board, crew, at, cached)| Step::Board { board: Box::new(board), crew, at, cached }),
        4 => (counters(), at()).prop_map(|(counters, at)| Step::Push { counters, at }),
        1 => Just(Step::Clear),
    ]
}

type Shown = (FleetCounters, u64, String, DeepLink, Vec<FleetPet>);

fn shown(snapshot: &FleetSnapshot) -> Shown {
    let lanes = snapshot.lanes.clone();
    (
        snapshot.counters,
        snapshot.needs(),
        snapshot.headline(),
        snapshot.link(),
        lanes,
    )
}

fn loud(board: &BoardSnapshot) -> Vec<&AskRecord> {
    let paused = |repo: &str| repos(board).any(|status| status.name == repo && status.paused);
    let listed = |repo: &str| {
        let items = board.needs_you.as_ref().map(|needs| needs.items.as_slice());
        items.unwrap_or_default().iter().any(|item| item.repo == repo)
    };
    let asks = board
        .asks
        .iter()
        .filter(|ask| ask.status == "open" && !paused(&ask.repo));
    asks.filter(|ask| ask.kind != MIRROR_ASK || !listed(&ask.repo))
        .collect()
}

fn check_board(board: &BoardSnapshot, crew: &FleetCrew, shown: &FleetSnapshot) -> Result<(), TestCaseError> {
    let loud = loud(board);
    let open = board.asks.iter().filter(|ask| ask.status == "open").count();
    prop_assert_eq!(shown.counters.open_asks, u64::try_from(open).unwrap());
    prop_assert_eq!(shown.needs(), u64::try_from(loud.len()).unwrap() + crew.other_needs);
    prop_assert_eq!(&shown.lanes, &crew.lanes);
    match (loud.iter().map(|ask| ask.created_at).min(), shown.link()) {
        (None, link) => prop_assert_eq!(link, DeepLink::Fleet),
        (Some(oldest), DeepLink::Ask { id }) => {
            prop_assert!(loud.iter().any(|ask| ask.id == id && ask.created_at == oldest));
        }
        (Some(_), link) => prop_assert!(false, "{link:?} hides a question"),
    }
    Ok(())
}

fn check_push(
    before: Option<&FleetSnapshot>,
    counters: FleetCounters,
    next: &FleetSnapshot,
) -> Result<(), TestCaseError> {
    let old = before.cloned().unwrap_or_default();
    prop_assert_eq!(next.counters, counters);
    prop_assert!(u64::try_from(next.lanes.len()).unwrap() <= counters.active_lanes);
    prop_assert!(next.needs() <= counters.open_asks + old.other_needs);
    prop_assert!(next.needs() > 0 || next.lanes.iter().all(|lane| !lane.needs));
    prop_assert!(counters.open_asks > 0 || next.link() == DeepLink::Fleet);
    prop_assert_eq!(next.lanes_at, old.lanes_at);
    Ok(())
}

fn check_line(snapshot: &FleetSnapshot) -> Result<(), TestCaseError> {
    let FleetCounters {
        alerts, active_lanes, ..
    } = snapshot.counters;
    let (line, needs) = (snapshot.headline(), snapshot.needs());
    let named = [(needs, "need"), (alerts, "warning"), (active_lanes, "live lane")];
    let first = named.iter().find(|(count, _)| *count > 0);
    let wanted = first.map_or_else(|| "All quiet".to_owned(), |(count, word)| format!("{count} {word}"));
    prop_assert!(line.starts_with(&wanted), "{line} for {named:?}");
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn prop_every_trace_of_boards_and_pushes_keeps_the_newest_facts(trace in vec(step(), 1..12)) {
        let shared = Shared::new();
        let file = shared.file();
        for step in trace {
            let before = FleetSnapshot::load(&file);
            let was = before.as_ref().map_or(i64::MIN, |old| old.updated_at);
            let changed = match step {
                Step::Clear => {
                    FleetSnapshot::clear(&file).unwrap();
                    prop_assert!(FleetSnapshot::load(&file).is_none() && !pictures(&file).exists());
                    continue;
                }
                Step::Board { board, crew, at, cached } => {
                    let snapshot = BoardSnapshot { fetched_at: at, ..*board };
                    let state = BoardState { snapshot, stale: cached, ..BoardState::default() };
                    let update = FleetSnapshot::publish(Some(&file), &state, crew.clone()).unwrap();
                    if at == 0 || (cached && was >= at) {
                        prop_assert_eq!((update.changed, &update.snapshot), (false, &before.clone().unwrap_or_default()));
                    } else {
                        check_board(&state.snapshot, &crew, &update.snapshot)?;
                        prop_assert_eq!(update.snapshot.updated_at, at);
                    }
                    prop_assert!(!update.changed || FleetSnapshot::load(&file) == Some(update.snapshot));
                    update.changed
                }
                Step::Push { counters, at } => {
                    let changed = FleetSnapshot::record_push(&file, counters, at).unwrap();
                    if was > at {
                        prop_assert!(!changed);
                        prop_assert_eq!(FleetSnapshot::load(&file), before);
                        continue;
                    }
                    check_push(before.as_ref(), counters, &FleetSnapshot::load(&file).unwrap())?;
                    changed
                }
            };
            let after = FleetSnapshot::load(&file);
            if !changed {
                prop_assert_eq!(after.as_ref().map(shown), before.as_ref().map(shown));
            }
            if let Some(after) = after {
                check_line(&after)?;
                prop_assert!(after.shown_at() <= after.updated_at);
                let text = fs::read_to_string(&file).unwrap();
                prop_assert!(!text.contains("secret"), "{text}");
            }
        }
    }

    #[test]
    fn prop_a_pushed_warning_outlives_a_board_only_for_its_time(
        alerts in 1..4_u64,
        since in 0..2 * PUSHED_ALERTS_TTL_SECS,
    ) {
        let counters = FleetCounters { alerts, ..FleetCounters::default() };
        let pushed = FleetSnapshot::pushed(None, counters, 100);
        let board = BoardSnapshot { fetched_at: 100 + since, ..BoardSnapshot::default() };
        let next = FleetSnapshot::of(&board, FleetCrew::default(), Some(&pushed));
        prop_assert_eq!(next.counters.alerts, if since < PUSHED_ALERTS_TTL_SECS { alerts } else { 0 });
    }

    #[test]
    fn prop_the_picture_folder_holds_only_shown_pets_and_the_last_one_kept(
        lanes in vec(pet(), 0..4),
        kept in vec((pet(), 0..2 * FLEET_PICTURE_BYTES), 1..8),
    ) {
        let shared = Shared::new();
        let file = shared.file();
        let snapshot = FleetSnapshot { version: VERSION, lanes: lanes.clone(), ..FleetSnapshot::default() };
        snapshot.save(&file).unwrap();
        let mut files: Vec<PathBuf> = Vec::new();
        let used: Vec<PathBuf> = lanes
            .iter()
            .flat_map(|pet| [pet.source(), &pet.id].map(|source| FleetSnapshot::picture(&file, source, pet.row)))
            .collect();
        for (pet, size) in kept {
            let saved = FleetSnapshot::keep_picture(&file, pet.source(), pet.row, &vec![7; size]);
            prop_assert_eq!(saved.is_ok(), (1..=FLEET_PICTURE_BYTES).contains(&size));
            if saved.is_ok() {
                files.retain(|old| used.contains(old));
                files.push(FleetSnapshot::picture(&file, pet.source(), pet.row));
            }
            files.sort_unstable();
            files.dedup();
            let listed = fs::read_dir(pictures(&file)).into_iter().flatten().flatten();
            let mut listed: Vec<PathBuf> = listed.map(|entry| entry.path()).collect();
            listed.sort_unstable();
            prop_assert_eq!(&listed, &files);
        }
    }
}
