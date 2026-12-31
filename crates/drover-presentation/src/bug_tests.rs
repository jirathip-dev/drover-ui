use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use drover_protocol::{BoardSnapshot, BoardState, ConnectionState, EventRecord, EventsQuery};
use serde_json::json;

use crate::Tone;
use crate::board::DIFF_LINE_LIMIT;
use crate::events::{EventLoad, EventScope, EventsEnd, PAGE_MAX, PAGES_PER_LOAD, SCREENFUL};
use crate::repos::RepoFilter;
use crate::sim::{SplitMix64, cases, check_all};
use crate::toast::{ToastCause, ToastSlot};
use crate::transcript::{Block, Line, parse, patch};

#[derive(Default)]
struct WrittenDiff {
    from_git: bool,
    text: String,
    lines: usize,
    file_starts: Vec<usize>,
    additions: usize,
    deletions: usize,
    ends_in_payload: bool,
}

impl WrittenDiff {
    fn line(&mut self, line: &str) {
        self.ends_in_payload = false;
        writeln!(self.text, "{line}").unwrap();
        self.lines += 1;
    }

    fn hunk(&mut self, rng: &mut SplitMix64) {
        const TEXTS: [&str; 8] = [
            "",
            "let x = 1;",
            "++ b/fake.rs",
            "-- a/fake.rs",
            "diff --git a/x b/x",
            "@@ -1 +1 @@",
            "index 0000000..1111111",
            "Binary files differ",
        ];
        let mut body: Vec<(char, &str)> = (0..=rng.below(60))
            .map(|_| {
                let sign = *rng.pick(&['+', '-', ' ']).unwrap();
                (sign, *rng.pick(&TEXTS).unwrap())
            })
            .collect();
        if rng.chance(1, 4) {
            let end_of_old_file = [('-', "last"), ('\\', " No newline at end of file")];
            body.extend(end_of_old_file);
            body.push(('+', *rng.pick(&TEXTS).unwrap()));
        }
        let bare_blanks = rng.chance(1, 4);
        if bare_blanks && rng.chance(3, 4) {
            body.push((' ', ""));
        }
        let count = |sign| body.iter().filter(|(s, _)| *s == sign).count();
        let (added, removed, kept) = (count('+'), count('-'), count(' '));
        self.line(&format!("@@ -1,{} +1,{} @@ fn main()", removed + kept, added + kept));
        for (sign, text) in &body {
            if bare_blanks && (*sign, *text) == (' ', "") {
                self.line("");
            } else {
                self.line(&format!("{sign}{text}"));
            }
        }
        if rng.chance(1, 4) {
            self.line("\\ No newline at end of file");
        }
        self.additions += added;
        self.deletions += removed;
    }

    fn payload(&mut self, rng: &mut SplitMix64) {
        self.line(&format!(
            "{} {}",
            rng.pick(&["literal", "delta"]).unwrap(),
            rng.below(900)
        ));
        for _ in 0..rng.below(3) {
            self.line(&format!("z{}", "+-@ab".repeat(13)));
        }
        self.line(rng.pick(&["HcmV?d00001", "ScmZQzWMWRr%u^^S&j$bs!UDPg"]).unwrap());
        self.line("");
        self.ends_in_payload = true;
    }

    fn file(&mut self, rng: &mut SplitMix64) {
        let n = self.file_starts.len();
        let form = rng.below(8);
        let spaced = rng.chance(1, 4);
        let old = if spaced {
            format!("{n} and b.rs")
        } else {
            format!("{n}.rs")
        };
        let new = if matches!(form, 0 | 5) {
            format!("new {old}")
        } else {
            old.clone()
        };
        if self.from_git {
            self.file_starts.push(self.lines);
            self.line(&format!("diff --git a/{old} b/{new}"));
        } else {
            self.file_starts.push(self.lines + 1);
        }
        if self.header(form, &old, &new, rng) {
            for _ in 0..=rng.below(3) {
                self.hunk(rng);
            }
        }
    }

    fn header(&mut self, form: usize, old: &str, new: &str, rng: &mut SplitMix64) -> bool {
        let tab = |path: &str| if path.contains(' ') { "\t" } else { "" };
        let (old_tab, new_tab) = (tab(old), tab(new));
        match form {
            _ if !self.from_git => {
                self.line(&format!("--- a/{old}\t2026-12-23"));
                self.line(&format!("+++ b/{new}\t2026-12-23"));
            }
            0 => {
                self.line("similarity index 100%");
                self.line(&format!("rename from {old}"));
                self.line(&format!("rename to {new}"));
                return false;
            }
            1 => {
                self.line("index 1111111..2222222 100644");
                self.line(&format!("Binary files a/{old} and b/{new} differ"));
                return false;
            }
            2 => {
                self.line("new file mode 100644");
                self.line("index 0000000..1111111");
                self.line("--- /dev/null");
                self.line(&format!("+++ b/{new}{new_tab}"));
            }
            3 => {
                self.line("deleted file mode 100644");
                self.line("index 1111111..0000000");
                self.line(&format!("--- a/{old}{old_tab}"));
                self.line("+++ /dev/null");
            }
            4 => {
                self.line("old mode 100644");
                self.line("new mode 100755");
                return false;
            }
            5 => {
                self.line("similarity index 90%");
                self.line(&format!("copy from {old}"));
                self.line(&format!("copy to {new}"));
                if rng.chance(1, 2) {
                    return false;
                }
                self.line("index 1111111..2222222 100644");
                self.line(&format!("--- a/{old}{old_tab}"));
                self.line(&format!("+++ b/{new}{new_tab}"));
            }
            6 => {
                self.line("index 1111111..2222222 100644");
                self.line("GIT binary patch");
                self.payload(rng);
                self.payload(rng);
                return false;
            }
            _ => {
                self.line(&format!("--- a/{old}{old_tab}"));
                self.line(&format!("+++ b/{new}{new_tab}"));
            }
        }
        true
    }
}

#[test]
fn bug_116_totals_describe_the_whole_patch_whatever_part_is_drawn() {
    let mut diffs = Vec::new();
    cases(0x0116_D1FF, 40, |_, rng| {
        let mut diff = WrittenDiff {
            from_git: rng.chance(2, 3),
            ..WrittenDiff::default()
        };
        for _ in 0..=rng.below(40) {
            diff.file(rng);
        }
        diffs.push(diff);
    });
    let whole = diffs.iter().filter(|diff| diff.lines <= DIFF_LINE_LIMIT).count();
    let shortened = diffs.len() - whole;
    check_all(&diffs, |case, diff| {
        let shown = patch(&diff.text);
        let files = diff.file_starts.len();
        let noun = if files == 1 { "file" } else { "files" };
        let totals = format!("{files} {noun} · +{} −{}", diff.additions, diff.deletions);
        assert_eq!(shown.summary.totals(), totals, "case {case}");

        let drawn: Vec<&str> = diff.text.lines().take(DIFF_LINE_LIMIT).collect();
        let lines: Vec<String> = shown.block.lines.iter().map(Line::text).collect();
        assert_eq!(lines, drawn, "case {case}");

        let files_drawn = diff.file_starts.iter().filter(|&&at| at < drawn.len()).count();
        let notice = shown.summary.notice();
        if diff.lines <= DIFF_LINE_LIMIT {
            assert_eq!(notice, None, "case {case}");
            return;
        }
        let of_lines = format!("{} of {} lines", drawn.len(), diff.lines);
        let expected = if files_drawn < files {
            format!("Showing {files_drawn} of {files} files, {of_lines}")
        } else {
            format!("Showing {of_lines}")
        };
        assert_eq!(notice, Some(expected), "case {case}");
    });
    assert!(whole > 5 && shortened > 5, "{whole} whole, {shortened} shortened");
}

const PROSE_AFTER_A_DIFF: [&str; 21] = [
    "Done, see above.",
    "index the table next",
    "new file added for the parser",
    "old mode was fine",
    "rename it later",
    "rename from the old name",
    "copy to the new folder",
    "similarity is high",
    "Binary files stay as they are",
    "Binary files can look identical and still differ",
    "diff --git explained",
    "diff --git a/x b/x explained",
    "diff --git compares and/or shows b/x",
    "literal values stay",
    "--- and more",
    "+1 from me",
    "@@ marks a hunk",
    "@@ opens and @@ closes it",
    "@@ -1 +1 opens it",
    "\\ No newline means the file ends there",
    "- Verify the result",
];

fn check_a_git_diff_is_one_block_between_prose(lane: bool) {
    let (mut after_hunk, mut after_header, mut after_blank) = (0, 0, 0);
    let mut messages = Vec::new();
    cases(0x0199_D1FF, 300, |_, rng| {
        let mut raw = String::from("before\n");
        let mut expected = vec![("text", "before".to_owned())];
        for _ in 0..=rng.below(2) {
            let mut diff = WrittenDiff {
                from_git: true,
                ..WrittenDiff::default()
            };
            for _ in 0..=rng.below(4) {
                diff.file(rng);
            }
            let mut last_file = diff.text.lines().skip(*diff.file_starts.last().unwrap());
            if last_file.any(|line| line.starts_with("@@")) {
                after_hunk += 1;
            } else {
                after_header += 1;
            }
            let prose = *rng.pick(&PROSE_AFTER_A_DIFF).unwrap();
            let (kind, shown) = prose
                .strip_prefix("- ")
                .map_or(("text", prose), |item| ("bullet", item));
            writeln!(raw, "{}{prose}", diff.text).unwrap();
            let end = if diff.ends_in_payload { "\n\n" } else { "\n" };
            let drawn = diff.text.strip_suffix(end).unwrap();
            after_blank += usize::from(drawn.ends_with('\n'));
            expected.push(("diff", drawn.to_owned()));
            expected.push((kind, shown.to_owned()));
        }
        messages.push((raw, expected));
    });
    check_all(&messages, |case, (raw, expected)| {
        let blocks: Vec<_> = parse(raw, lane).iter().map(|b| (b.kind, b.text())).collect();
        assert_eq!(&blocks, expected, "case {case} lane {lane}");
    });
    assert!(
        after_hunk > 20 && after_header > 20 && after_blank > 20,
        "{after_hunk} after a hunk, {after_header} after a header, {after_blank} after a blank line"
    );
}

#[test]
fn bug_199_a_git_diff_in_lane_activity_is_one_block_and_the_prose_around_it_stays_prose() {
    check_a_git_diff_is_one_block_between_prose(true);
}

#[test]
fn bug_199_a_git_diff_in_issue_text_is_one_block_and_the_prose_around_it_stays_prose() {
    check_a_git_diff_is_one_block_between_prose(false);
}

#[test]
fn a_patch_in_a_message_is_one_block_between_the_prose() {
    let file = |name: &str| {
        format!(
            "diff --git a/{name} b/{name}\nindex 1..2 100644\n--- a/{name}\n+++ b/{name}\n@@ -1,2 +1,2 @@\n same\n-old\n\\ No newline at end of file\n+new"
        )
    };
    let patch = format!("{}\n{}", file("a.rs"), file("b.rs"));
    let raw = format!("before\n{patch}\nafter\n[tool] ls (completed)\n```rust\nlet x = 1;\n```");
    let blocks = parse(&raw, true);
    assert_eq!(
        blocks.iter().map(|b| (b.kind, b.label.as_str())).collect::<Vec<_>>(),
        [
            ("text", ""),
            ("diff", "Diff"),
            ("text", ""),
            ("tool", "Command"),
            ("code", "rust")
        ]
    );
    assert_eq!(blocks.get(1).map(Block::text), Some(patch));
    let fenced = parse("```diff\n+a\n```", true);
    assert_eq!(
        fenced.first().map(|b| (b.kind, b.label.as_str())),
        Some(("diff", "Diff"))
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    text: &'static str,
    until: Duration,
    cause: ToastCause,
}

#[derive(Default)]
struct ToastClient {
    slot: ToastSlot,
    timers: Vec<(Duration, u64)>,
    now: Duration,
    expected: Option<Shown>,
}

impl ToastClient {
    fn show(&mut self, rng: &mut SplitMix64) {
        let (tone, secs) = *rng
            .pick(&[
                (Tone::Ok, 4),
                (Tone::Muted, 4),
                (Tone::Accent, 4),
                (Tone::Need, 7),
                (Tone::Bad, 7),
            ])
            .unwrap();
        let text = *rng.pick(&["Copied", "connection refused"]).unwrap();
        let cause = *rng.pick(&[ToastCause::Notice, ToastCause::BoardRead]).unwrap();
        let id = self.slot.show(text, tone, cause);
        let timeout = self.slot.current().unwrap().timeout();
        self.timers.push((self.now + timeout, id));
        self.expected = Some(Shown {
            text,
            until: self.now + Duration::from_secs(secs),
            cause,
        });
    }

    fn wait(&mut self, time: Duration) {
        self.now += time;
        self.timers.sort_unstable();
        let due = self.timers.partition_point(|(at, _)| *at <= self.now);
        for (_, id) in self.timers.drain(..due) {
            self.slot.expire(id);
        }
        self.expected.take_if(|toast| toast.until <= self.now);
    }

    fn board(&mut self, rng: &mut SplitMix64) {
        let board = BoardState {
            connection: *rng
                .pick(&[
                    ConnectionState::Live,
                    ConnectionState::Live,
                    ConnectionState::Reconnecting,
                ])
                .unwrap(),
            stale: rng.chance(1, 4),
            last_error: rng.chance(1, 4).then(|| "refused".to_owned()),
            ..BoardState::default()
        };
        let recovered = board.connection == ConnectionState::Live && !board.stale && board.last_error.is_none();
        let cleared = self
            .expected
            .take_if(|toast| recovered && toast.cause == ToastCause::BoardRead);
        assert_eq!(self.slot.recover(&board), cleared.is_some());
    }
}

#[test]
fn bug_120_every_toast_leaves_on_its_own_time_and_never_early() {
    cases(0x0120_70A5, 300, |case, rng| {
        let mut client = ToastClient::default();
        for step in 0..60 {
            match rng.below(8) {
                0 | 1 => client.show(rng),
                2 => assert_eq!(client.slot.dismiss(), client.expected.take().is_some()),
                3 => client.board(rng),
                _ => client.wait(Duration::from_millis(500 * u64::try_from(rng.below(6)).unwrap())),
            }
            assert_eq!(
                client.slot.current().map(|toast| (toast.text.as_str(), toast.cause)),
                client.expected.as_ref().map(|toast| (toast.text, toast.cause)),
                "case {case} step {step}"
            );
        }
        client.wait(Duration::from_secs(7));
        assert_eq!(client.slot.current(), None, "case {case}");
    });
}

const REPOS: [&str; 3] = ["atlas", "beta", "gamma"];

fn event_log(rng: &mut SplitMix64) -> Vec<EventRecord> {
    const KINDS: [&str; 7] = [
        "merged",
        "queue-added",
        "verdict",
        "ask-opened",
        "lane-spawned",
        "housekeep",
        "update-failed",
    ];
    let noise = rng.below(400) + 1;
    let mut seq = 0;
    let mut log: Vec<EventRecord> = (0..rng.below(6_000))
        .map(|_| {
            seq += rng.range_i64(1, 3);
            let kind = if rng.chance(1, noise) {
                *rng.pick(&KINDS).unwrap()
            } else {
                "tick"
            };
            EventRecord {
                seq,
                ts: seq * 10,
                repo: (*rng.pick(&REPOS).unwrap()).to_owned(),
                issue: Some(7),
                kind: kind.to_owned(),
                actor: "drover".to_owned(),
                data: json!({ "body": if rng.chance(1, 2) { "FAIL needle" } else { "PASS" } }),
            }
        })
        .collect();
    log.reverse();
    log
}

fn event_scope(rng: &mut SplitMix64) -> (EventScope, RepoFilter, &'static str, &'static str) {
    let filter = match rng.below(3) {
        0 => RepoFilter::All,
        1 => RepoFilter::Active,
        _ => RepoFilter::One((*rng.pick(&REPOS).unwrap()).to_owned()),
    };
    let repos: Vec<_> = REPOS
        .iter()
        .map(|name| json!({"name": name, "paused": *name == "beta"}))
        .collect();
    let board: BoardSnapshot = serde_json::from_value(json!({"status": {"now": 0, "repos": repos}})).unwrap();
    let group = *rng
        .pick(&[
            "all",
            "merges",
            "merges",
            "important",
            "asks",
            "checks",
            "lanes",
            "queue",
            "housekeep",
        ])
        .unwrap();
    let search = *rng.pick(&["", "", "NEEDLE"]).unwrap();
    (
        EventScope::new(filter.view(&board), group, search),
        filter,
        group,
        search,
    )
}

pub(crate) fn serve(log: &[EventRecord], query: &EventsQuery) -> Vec<EventRecord> {
    log.iter()
        .filter(|ev| query.before_seq.is_none_or(|before| ev.seq < before))
        .filter(|ev| query.repo.as_ref().is_none_or(|repo| *repo == ev.repo))
        .filter(|ev| query.kinds.is_empty() || query.kinds.contains(&ev.kind))
        .take(query.limit.unwrap_or(PAGE_MAX).min(PAGE_MAX))
        .cloned()
        .collect()
}

fn load_older(log: &[EventRecord], load: &mut EventLoad, check: impl Fn(&EventsQuery)) -> Vec<EventRecord> {
    let mut rows = Vec::new();
    let mut pages = 0;
    while let Some(query) = load.request() {
        check(&query);
        pages += 1;
        assert!(pages <= PAGES_PER_LOAD + 1, "a load must stop");
        let page = serve(log, &query);
        let log_ended = page.is_empty();
        rows.extend(load.accept(page));
        assert!(!log_ended || load.end() == Some(EventsEnd::History));
    }
    rows
}

#[test]
fn bug_129_each_load_adds_a_screenful_or_says_why_and_skips_no_match() {
    let limited = AtomicUsize::new(0);
    let mut loads = Vec::new();
    cases(0x0129_E7E7, 60, |_, rng| {
        let log = event_log(rng);
        let scope = event_scope(rng);
        let cursor = rng.chance(1, 2).then(|| log.first().map_or(1, |ev| ev.seq + 1));
        loads.push((log, scope, cursor));
    });
    check_all(&loads, |case, (log, (scope, filter, group, search), cursor)| {
        let mut cursor = *cursor;
        let matching: Vec<i64> = log.iter().filter(|ev| scope.matches(ev)).map(|ev| ev.seq).collect();
        let label = format!("case {case}: {filter:?} {group} {search}");
        assert_eq!(scope.is_search(), !search.is_empty(), "{label}");
        let mut seen: Vec<i64> = Vec::new();
        loop {
            let mut load = EventLoad::new(scope.clone(), cursor, SCREENFUL);
            let rows = load_older(log, &mut load, |query| {
                assert_eq!(query.repo.as_deref(), filter.repo(), "{label}");
                let kinds: &[&str] = match *group {
                    "merges" => &["merged"],
                    "housekeep" => &["housekeep"],
                    _ => &[],
                };
                assert_eq!(query.kinds, kinds, "{label}");
            });
            let left = matching.len() - seen.len();
            seen.extend(rows.iter().map(|ev| ev.seq));
            match load.end().unwrap() {
                EventsEnd::History => break,
                EventsEnd::PageLimit { reached } => {
                    limited.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(Some(reached), load.cursor().map(|seq| seq * 10), "{label}");
                }
                end => {
                    assert_eq!(end, EventsEnd::More, "{label}");
                    assert!(rows.len() >= SCREENFUL.min(left), "{label}: {} of {left}", rows.len());
                }
            }
            assert!(cursor.is_none_or(|before| load.cursor() < Some(before)), "{label}");
            cursor = load.cursor();
        }
        assert_eq!(seen, matching, "{label}");
    });
    let limited = limited.into_inner();
    assert!(limited > 5, "{limited} loads reached the page limit");
}
