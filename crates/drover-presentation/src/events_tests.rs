use super::super::repos::RepoFilter;
use super::*;
use drover_protocol::BoardSnapshot;
use serde_json::json;

fn event(seq: i64, kind: &str) -> EventRecord {
    EventRecord {
        seq,
        ts: seq * 10,
        repo: if seq % 2 == 0 { "atlas" } else { "beta" }.to_owned(),
        issue: Some(7),
        kind: kind.to_owned(),
        actor: "drover".to_owned(),
        data: json!({"title": format!("Row {seq}")}),
    }
}

fn log(total: i64, every: i64, kind: &str) -> Vec<EventRecord> {
    (1..=total)
        .rev()
        .map(|seq| event(seq, if seq % every == 0 { kind } else { "update-failed-retry" }))
        .collect()
}

fn serve(log: &[EventRecord], query: &EventsQuery) -> Vec<EventRecord> {
    log.iter()
        .filter(|ev| query.before_seq.is_none_or(|before| ev.seq < before))
        .filter(|ev| query.repo.as_ref().is_none_or(|repo| *repo == ev.repo))
        .filter(|ev| query.kinds.is_empty() || query.kinds.contains(&ev.kind))
        .take(query.limit.unwrap_or(PAGE_MAX).min(PAGE_MAX))
        .cloned()
        .collect()
}

struct Run {
    rows: Vec<EventRecord>,
    queries: Vec<EventsQuery>,
    load: EventLoad,
}

fn run(log: &[EventRecord], scope: EventScope, before: i64) -> Run {
    let mut load = EventLoad::new(scope, Some(before), SCREENFUL);
    let (mut rows, mut queries) = (Vec::new(), Vec::new());
    while let Some(query) = load.request() {
        assert!(queries.len() < 20, "a load must stop");
        rows.extend(load.accept(serve(log, &query)));
        queries.push(query);
    }
    Run { rows, queries, load }
}

fn scope(repo: &str, group: &str, search: &str) -> EventScope {
    let filter = match repo {
        "" => RepoFilter::All,
        name => RepoFilter::One(name.to_owned()),
    };
    EventScope::new(filter.view(&BoardSnapshot::default()), group, search)
}

fn group(name: &str) -> EventScope {
    scope("", name, "")
}

#[test]
fn merges_among_a_thousand_other_events_fill_a_page_in_one_request() {
    let log = log(120_000, 1_200, "merged");
    let run = run(&log, group("merges"), 120_001);
    assert_eq!(run.rows.len(), SCREENFUL);
    assert!(run.rows.iter().all(|ev| ev.kind == "merged"));
    assert_eq!(run.queries.len(), 1);
    assert_eq!(run.queries[0].kinds, ["merged"]);
    assert_eq!(run.load.end(), Some(EventsEnd::More));
    assert_eq!(run.load.cursor(), run.rows.last().map(|ev| ev.seq));
}

#[test]
fn sparse_groups_read_larger_pages_until_a_screenful() {
    let log = log(20_000, 20, "queue-added");
    let run = run(&log, group("queue"), 20_001);
    assert!(run.rows.len() >= SCREENFUL);
    assert!(run.queries.iter().all(|query| query.kinds.is_empty()));
    let limits: Vec<_> = run.queries.iter().filter_map(|query| query.limit).collect();
    assert_eq!(limits, [100, 200, 400, 500]);
    assert_eq!(run.load.end(), Some(EventsEnd::More));
}

#[test]
fn sparse_groups_stop_at_the_end_of_history() {
    let log = log(900, 100, "queue-added");
    let run = run(&log, group("queue"), 901);
    assert_eq!(run.rows.len(), 9);
    assert_eq!(run.load.end(), Some(EventsEnd::History));
    assert_eq!(run.load.cursor(), Some(1));
}

#[test]
fn sparse_groups_stop_at_the_page_limit_and_continue_from_there() {
    let log = log(10_000, 5_000, "queue-added");
    let first = run(&log, group("queue"), 10_000);
    assert_eq!(first.queries.len(), PAGES_PER_LOAD);
    assert_eq!(first.rows, Vec::<EventRecord>::new());
    let reached = first.load.cursor().unwrap();
    assert_eq!(first.load.end(), Some(EventsEnd::PageLimit { reached: reached * 10 }));
    let next = run(&log, group("queue"), reached);
    assert_eq!(next.rows.iter().map(|ev| ev.seq).collect::<Vec<_>>(), [5_000]);
    assert_eq!(next.queries[0].before_seq, Some(reached));
}

#[test]
fn search_pages_on_and_keeps_the_kind_and_repo_filters() {
    let log = log(4_000, 2, "merged");
    let run = run(&log, scope("atlas", "merges", "  ROW 12\" "), 4_001);
    assert_eq!(run.rows.iter().map(|ev| ev.seq).collect::<Vec<_>>(), [12]);
    assert!(run.queries.len() > 1);
    assert!(run.queries.iter().all(|query| query.kinds == ["merged"]));
    assert!(run.queries.iter().all(|query| query.repo.as_deref() == Some("atlas")));
}

#[test]
fn the_whole_log_and_raw_kinds_take_one_page() {
    let log = log(400, 4, "housekeep");
    let all = run(&log, EventScope::default(), 401);
    assert_eq!((all.rows.len(), all.queries.len()), (SCREENFUL, 1));
    assert_eq!((&all.queries[0].repo, all.queries[0].kinds.len()), (&None, 0));
    let raw = run(&log, group("housekeep"), 401);
    assert_eq!((raw.rows.len(), raw.queries.len()), (SCREENFUL, 1));
    assert_eq!(raw.queries[0].kinds, ["housekeep"]);
}

#[test]
fn a_short_page_is_not_the_end_but_an_empty_one_is() {
    let log = log(10, 1, "merged");
    let short = run(&log, group("merges"), 11);
    assert_eq!(short.load.end(), Some(EventsEnd::More));
    let empty = run(&log, group("merges"), 1);
    assert_eq!(empty.load.end(), Some(EventsEnd::History));
    assert_eq!(empty.load.cursor(), Some(1));
}

#[test]
fn a_server_that_ignores_the_kind_still_meets_the_page_limit() {
    let log = log(20_000, 6_000, "merged");
    let mut load = EventLoad::new(group("merges"), Some(20_001), SCREENFUL);
    let mut pages = 0;
    while let Some(mut query) = load.request() {
        query.kinds.clear();
        assert!(load.accept(serve(&log, &query)).iter().all(|ev| ev.kind == "merged"));
        pages += 1;
    }
    assert_eq!(pages, PAGES_PER_LOAD);
    assert!(matches!(load.end(), Some(EventsEnd::PageLimit { .. })));
}

#[test]
fn a_server_that_ignores_the_cursor_gets_one_wide_page() {
    let log = log(1_000, 1, "tick");
    let mut load = EventLoad::new(EventScope::default(), Some(751), SCREENFUL);
    let mut asked = Vec::new();
    let mut rows = Vec::new();
    while let Some(mut query) = load.request() {
        asked.push((query.limit, query.before_seq));
        query.before_seq = None;
        rows.extend(load.accept(serve(&log, &query)));
    }
    assert_eq!(asked, [(Some(50), Some(751)), (Some(500), None)]);
    assert_eq!((rows.first().unwrap().seq, rows.last().unwrap().seq), (750, 501));
    assert_eq!(load.end(), Some(EventsEnd::History));
}

#[test]
fn only_an_unfinished_list_loads_by_itself() {
    let more = EventsEnd::More;
    assert!(more.loads_by_itself(SCREENFUL - 1, false));
    assert!(!more.loads_by_itself(SCREENFUL, false));
    assert!(more.loads_by_itself(SCREENFUL, true));
    let limit = EventsEnd::PageLimit { reached: 1_000 };
    for end in [limit, EventsEnd::Failed, EventsEnd::History, EventsEnd::Full] {
        assert!(!end.loads_by_itself(0, true), "{end:?}");
    }
    assert!(limit.can_load() && EventsEnd::Failed.can_load());
    assert!(!EventsEnd::History.can_load() && !EventsEnd::Full.can_load());
}

#[test]
fn the_page_limit_says_how_far_back_it_looked() {
    let limit = EventsEnd::PageLimit { reached: 1_000 };
    let note = limit.note(1_000 + 7_200).unwrap();
    assert_eq!(note, "Searched back 2h. Older events may match.");
    assert!(!note.contains("No older events"));
    assert_eq!(limit.button(), "Search further back");
    assert_eq!(EventsEnd::More.note(0), None);
    let unknown = EventsEnd::PageLimit { reached: 0 };
    assert_eq!(unknown.note(9).as_deref(), Some("Older events may match."));
}

#[test]
fn text_search_covers_every_field_and_both_issue_forms() {
    let ev = event(8, "merged");
    for needle in ["atlas#7", "atlas #7", "#7", "MERGED", "drover", "row 8", ""] {
        assert!(scope("", "all", needle).matches(&ev), "{needle}");
    }
    assert!(!scope("", "all", "absent").matches(&ev));
    assert!(!scope("beta", "all", "").matches(&ev));
}

fn hiding(repo: &str, group: &str) -> EventScope {
    let status = json!({"now": 0, "repos": [{"name": "atlas"}, {"name": "beta"}]});
    let mut board: BoardSnapshot = serde_json::from_value(json!({"status": status})).unwrap();
    for listed in board.status.iter_mut().flat_map(|status| &mut status.repos) {
        listed.paused = listed.name == repo;
    }
    EventScope::new(RepoFilter::Active.view(&board), group, "")
}

#[test]
fn hidden_repos_do_not_fill_a_load_or_count_as_the_whole_log() {
    let log = log(4_000, 4, "merged");
    let active = hiding("atlas", "all");
    assert!(!active.is_everything());
    let all = run(&log, active, 4_001);
    assert!(all.rows.len() >= SCREENFUL);
    assert!(all.rows.iter().all(|ev| ev.repo == "beta"));
    assert_eq!((&all.queries[0].repo, all.queries[0].limit), (&None, Some(100)));
    assert_eq!(all.load.end(), Some(EventsEnd::More));

    let merges = run(&log, hiding("atlas", "merges"), 4_001);
    assert_eq!(merges.rows, Vec::<EventRecord>::new());
    assert!(merges.queries.len() > 1);
    assert!(merges.queries.iter().all(|query| query.kinds == ["merged"]));
    assert_eq!(merges.load.end(), Some(EventsEnd::History));
}

#[test]
fn an_active_view_that_hides_nothing_is_the_whole_log() {
    assert_eq!(hiding("absent", "all"), EventScope::default());
    assert!(hiding("absent", "all").is_everything());
}
