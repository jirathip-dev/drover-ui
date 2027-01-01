use drover_protocol::{BoardSnapshot, BoardState, ConnectionState, EventRecord, EventsQuery};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::json;

use super::bug_tests::serve;
use super::events::{EventLoad, EventScope, EventsEnd, PAGE_MAX, PAGES_PER_LOAD, SCREENFUL};
use super::repos::{RepoFilter, is_active};
use super::toast::{ToastCause, ToastSlot};
use super::{Tone, prop_boards, test_board};

const KINDS: [&str; 5] = ["merged", "checks-fail", "ask", "tick", "spawn-impl"];

fn log() -> impl Strategy<Value = Vec<EventRecord>> {
    let row = (1..4_i64, select(vec!["a", "b", "c"]), select(KINDS.to_vec()));
    (0..1_400_usize, vec(row, 1..40)).prop_map(|(total, pattern)| {
        let mut seq = 0;
        let rows = pattern.iter().cycle().take(total).map(|(step, repo, kind)| {
            seq += step;
            let row = json!({ "seq": seq, "ts": seq * 10, "repo": repo, "issue": seq % 7, "kind": kind });
            serde_json::from_value(row).unwrap()
        });
        let mut rows: Vec<EventRecord> = rows.collect();
        rows.reverse();
        rows
    })
}

fn filter() -> impl Strategy<Value = RepoFilter> {
    prop_oneof![
        Just(RepoFilter::Active),
        Just(RepoFilter::All),
        select(vec!["a", "b", "gone"]).prop_map(|name| RepoFilter::One(name.to_owned())),
    ]
}

fn scope() -> impl Strategy<Value = EventScope> {
    let group = select(vec![
        "all",
        "important",
        "asks",
        "merges",
        "checks",
        "lanes",
        "queue",
        "tick",
    ]);
    let search = select(vec!["", "", "b#3", "MERGED", "nothing says this"]);
    (filter(), group, search, any::<bool>()).prop_map(|(filter, group, search, paused)| {
        let repos = json!([{ "name": "a", "paused": paused }, { "name": "b", "paused": false }]);
        let board: BoardSnapshot = test_board::board(json!({ "status": { "now": 1, "repos": repos } }));
        EventScope::new(filter.view(&board), group, search)
    })
}

fn run(load: &mut EventLoad, server: impl Fn(&EventsQuery) -> Vec<EventRecord>) -> (Vec<EventRecord>, usize) {
    let (mut rows, mut asked) = (Vec::new(), 0);
    while let Some(query) = load.request().filter(|_| asked <= PAGES_PER_LOAD + 2) {
        assert!(query.limit.is_some_and(|limit| (1..=PAGE_MAX).contains(&limit)));
        rows.extend(load.accept(server(&query)));
        asked += 1;
    }
    (rows, asked)
}

proptest! {
    #[test]
    fn prop_loads_in_a_row_show_every_matching_event_once(
        log in log(), scope in scope(), page in 0..600_usize, skip in 0..50_usize,
    ) {
        let start = log.get(skip).map_or(1, |ev| ev.seq);
        let older: Vec<_> = log.iter().filter(|ev| ev.seq < start && scope.matches(ev)).cloned().collect();
        let (mut before, mut shown) = (start, Vec::new());
        for _ in 0..=log.len() {
            let mut load = EventLoad::new(scope.clone(), Some(before), page);
            let (rows, asked) = run(&mut load, |query| serve(&log, query));
            prop_assert!(asked <= PAGES_PER_LOAD + 1, "one load read {asked} pages");
            shown.extend(rows);
            let reached = load.cursor().unwrap_or(before);
            let looked_at: Vec<_> = older.iter().filter(|ev| ev.seq >= reached).cloned().collect();
            prop_assert_eq!(&shown, &looked_at, "a load skipped or repeated an event");
            let end = load.end();
            prop_assert!(end.is_some());
            if let Some(EventsEnd::PageLimit { reached: ts }) = end {
                prop_assert_eq!(ts, reached * 10);
            }
            if end == Some(EventsEnd::History) {
                break;
            }
            prop_assert!(reached < before, "a load that goes on must get further");
            before = reached;
        }
        prop_assert_eq!(shown, older);
    }

    #[test]
    fn prop_a_server_that_ignores_the_cursor_still_gives_no_wrong_rows(
        log in log(), scope in scope(), skip in 0..700_usize,
    ) {
        let start = log.get(skip).map_or(1, |ev| ev.seq);
        let mut load = EventLoad::new(scope.clone(), Some(start), SCREENFUL);
        let (rows, asked) = run(&mut load, |query| serve(&log, &EventsQuery { before_seq: None, ..query.clone() }));
        prop_assert!(asked <= PAGES_PER_LOAD + 2);
        prop_assert!(load.end().is_some());
        prop_assert!(rows.iter().all(|ev| ev.seq < start && scope.matches(ev)));
        prop_assert!(rows.windows(2).all(|pair| pair[0].seq > pair[1].seq));
    }

    #[test]
    fn prop_a_list_never_loads_by_itself_once_it_stopped(shown in 0..200_usize, near in any::<bool>(), ts in 1..90_i64) {
        let all = [
            EventsEnd::More, EventsEnd::PageLimit { reached: ts }, EventsEnd::Failed, EventsEnd::History, EventsEnd::Full,
        ];
        for end in all {
            let loads = end.loads_by_itself(shown, near);
            prop_assert!(!loads || (end == EventsEnd::More && (near || shown < SCREENFUL)));
            prop_assert_eq!(end.note(100).is_some(), end != EventsEnd::More);
            prop_assert!(end.can_load() || !loads);
        }
    }

    #[test]
    fn prop_only_a_paused_repo_without_a_live_lane_is_hidden(board in prop_boards::board(), filter in filter()) {
        let view = filter.view(&board);
        let repos = board.status.as_ref().map_or(&[][..], |status| &status.repos);
        for repo in repos {
            let live = board.lanes.iter().any(|lane| lane.repo.as_deref() == Some(&repo.name) && lane.is_live());
            prop_assert_eq!(is_active(repo, &board.lanes), live || !repo.paused);
            let shown = match &filter {
                RepoFilter::Active => live || !repo.paused,
                RepoFilter::All => true,
                RepoFilter::One(name) => *name == repo.name,
            };
            prop_assert_eq!(view.shows(&repo.name), shown);
        }
        let hidden = repos.iter().filter(|repo| !view.shows(&repo.name)).count();
        prop_assert_eq!(view.notice().is_some(), filter == RepoFilter::Active && hidden > 0);
        prop_assert_eq!(view.none_active(), filter == RepoFilter::Active && hidden > 0 && hidden == repos.len());
    }

    #[test]
    fn prop_a_toast_goes_only_when_its_own_time_is_up_or_the_board_recovers(
        trace in vec((0..4_u8, any::<bool>(), any::<bool>(), any::<bool>(), 0..6_u64), 1..30),
    ) {
        let (mut slot, mut seen) = (ToastSlot::default(), 0);
        for (act, read, live, stale, back) in trace {
            let held = slot.current().cloned();
            let gone = match act {
                0 => {
                    let cause = if read { ToastCause::BoardRead } else { ToastCause::Notice };
                    let id = slot.show("text", Tone::Ok, cause);
                    prop_assert!(id > seen, "a new toast reused an id");
                    seen = id;
                    prop_assert_eq!(slot.current().map(|toast| toast.id), Some(id));
                    continue;
                }
                1 => {
                    let id = seen.saturating_sub(back);
                    prop_assert_eq!(slot.expire(id), held.as_ref().is_some_and(|toast| toast.id == id));
                    held.as_ref().is_some_and(|toast| toast.id == id)
                }
                2 => {
                    let connection = if live { ConnectionState::Live } else { ConnectionState::default() };
                    let board = BoardState { connection, stale, ..BoardState::default() };
                    slot.recover(&board);
                    live && !stale && held.as_ref().is_some_and(|toast| toast.cause == ToastCause::BoardRead)
                }
                _ => slot.dismiss(),
            };
            prop_assert_eq!(slot.current().cloned(), held.filter(|_| !gone));
        }
    }
}
