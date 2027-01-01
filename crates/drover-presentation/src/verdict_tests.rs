use serde_json::{Value, json};

use crate::Tone;
use crate::board::*;
use crate::test_board::{event, queued};

fn verdict(kind: &str, data: &Value) -> (String, Tone) {
    let found = event_verdict(&event(3, kind, data));
    assert_eq!(
        (found.kind.as_str(), found.ts, found.pass),
        (kind, 30, found.tone == Tone::Ok)
    );
    (found.verdict, found.tone)
}

fn pass() -> (String, Tone) {
    ("PASS".to_owned(), Tone::Ok)
}

fn fail() -> (String, Tone) {
    ("FAIL".to_owned(), Tone::Bad)
}

#[test]
fn verdict_kinds_are_the_review_and_verify_events() {
    for kind in "review review-pass review-fail verify verify-pass verify-fail x-verdict verdict".split(' ') {
        assert!(is_verdict_event_kind(kind), "{kind}");
    }
    for kind in ["", "reviewer", "checks-pass", "review-started"] {
        assert!(!is_verdict_event_kind(kind), "{kind}");
    }
}

#[test]
fn the_kind_decides_when_the_text_says_nothing() {
    assert_eq!(verdict("review-pass", &json!({})), pass());
    assert_eq!(verdict("review-fail", &json!({ "body": "nothing" })), fail());
    assert_eq!(verdict("review", &json!({})), ("REVIEW".to_owned(), Tone::Muted));
}

#[test]
fn the_body_decides_by_its_first_word_before_any_marker() {
    for (body, expected) in [
        (" pass: fine", pass()),
        ("Approve", pass()),
        ("REJECT, no", fail()),
        ("fail\nverdict: pass", fail()),
        ("passing\nverdict: fail", fail()),
        ("approve_all", ("REVIEW".to_owned(), Tone::Muted)),
        ("pas", ("REVIEW".to_owned(), Tone::Muted)),
    ] {
        assert_eq!(verdict("review", &json!({ "body": body })), expected, "{body}");
    }
}

#[test]
fn the_last_real_marker_decides() {
    for (text, expected) in [
        ("Verdict: PASS", pass()),
        ("x verdict: pass then verdict:\n fail.", fail()),
        ("verdict: fail; my_verdict: pass", fail()),
        ("verdict: fail; verdict: maybe", fail()),
        ("verdict: fail; verdict: approve", fail()),
        ("verdict: pass; verdict: failing", pass()),
    ] {
        assert_eq!(verdict("review", &json!({ "summary": text })), expected, "{text}");
    }
    let several = json!({ "summary": "verdict: pass", "reason": "verdict: fail", "body": "see below" });
    assert_eq!(verdict("review", &several), fail());
}

#[test]
fn a_verdict_field_is_shown_as_written_and_sets_the_tone_it_names() {
    for (field, expected) in [
        (json!({ "verdict": " passed ", "body": "fail" }), ("passed", Tone::Ok)),
        (json!({ "status": "failing" }), ("failing", Tone::Bad)),
        (json!({ "result": "maybe", "body": "fail" }), ("maybe", Tone::Bad)),
        (
            json!({ "verdict": " ", "result": "fail", "body": "pass" }),
            ("PASS", Tone::Ok),
        ),
    ] {
        assert_eq!(
            verdict("review", &field),
            (expected.0.to_owned(), expected.1),
            "{field}"
        );
    }
}

#[test]
fn a_verdict_body_is_the_first_text_field() {
    let body = |data: Value| event_verdict(&event(1, "review", &data)).body;
    assert_eq!(body(json!({ "reason": "r", "summary": "s" })), "s");
    assert_eq!(body(json!({ "reason": "r", "body": "b" })), "b");
    assert_eq!(body(json!({})), "");
}

#[test]
fn an_issue_lists_each_of_its_verdicts_once_newest_first() {
    let mut elsewhere = event(5, "review", &json!({}));
    elsewhere.repo = "web".to_owned();
    let mut other_issue = event(6, "review", &json!({}));
    other_issue.issue = Some(2);
    let events = [
        event(1, "review-fail", &json!({})),
        event(3, "review-pass", &json!({})),
        event(3, "review-pass", &json!({})),
        event(2, "queued", &json!({})),
        elsewhere,
        other_issue,
    ];
    let q = queued(1, &json!({ "last_verdict": "FAIL", "updated_at": 99 }));
    let found = issue_verdicts(Some(&q), &events, "app", 1);
    assert_eq!(
        found.iter().map(|v| (v.ts, v.pass)).collect::<Vec<_>>(),
        [(30, true), (10, false)]
    );
}

#[test]
fn an_issue_without_verdict_events_shows_the_one_on_its_queue_record() {
    for (last, tone) in [
        (" passed ", Tone::Ok),
        ("FAIL", Tone::Bad),
        ("see verdict: fail", Tone::Bad),
        ("unsure", Tone::Muted),
    ] {
        let q = queued(1, &json!({ "last_verdict": last, "updated_at": 99 }));
        let found = issue_verdicts(Some(&q), &[], "app", 1);
        let [only] = found.as_slice() else { panic!("{found:?}") };
        assert_eq!(
            (only.kind.as_str(), only.verdict.as_str(), only.tone),
            ("review", last.trim(), tone)
        );
        assert_eq!((only.body.as_str(), only.ts), ("", 99));
    }
    let blank = queued(1, &json!({ "last_verdict": " " }));
    for q in [None, Some(&blank)] {
        assert_eq!(issue_verdicts(q, &[], "app", 1), []);
    }
}

#[test]
fn a_patch_line_is_read_from_what_the_hunk_still_expects() {
    use DiffLineKind::{Add, Context, Del, File, Hunk, Meta};
    let patch = "diff --git a/x b/x\nindex 1..2\n--- a/x\n+++ b/x\n@@ -1,2 +1,2 @@\n--- old\n+++ new\n same\n\\ No newline at end of file\n--- a/y\n@@\n+++ added\n--- gone\n";
    let kinds: Vec<_> = classify_diff_lines(patch).into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(
        kinds,
        [
            File, Meta, Meta, Meta, Hunk, Del, Add, Context, Context, Meta, Hunk, Add, Del
        ]
    );
    let uneven = "@@ -1 +1,2 @@\n+a\n--- b\n+++ c\n--- d\n";
    let kinds: Vec<_> = classify_diff_lines(uneven).into_iter().map(|(kind, _)| kind).collect();
    assert_eq!(kinds, [Hunk, Add, Del, Add, Meta]);
}

#[test]
fn a_shortened_patch_says_how_much_it_leaves_out() {
    let plain = |files: usize, lines: usize| {
        let mut patch = String::from("diff --git a/a b/a\n") + &"+x\n".repeat(lines);
        patch += &"diff --git a/b b/b\n-y\n".repeat(files - 1);
        DiffSummary::new(&classify_diff_lines(&patch))
    };
    let whole = plain(1, 799);
    assert_eq!((whole.totals().as_str(), whole.notice()), ("1 file · +799 −0", None));
    let cut = plain(1, 800);
    assert_eq!(cut.notice().as_deref(), Some("Showing 800 of 801 lines"));
    let cut = plain(3, 798);
    assert_eq!(cut.totals(), "3 files · +798 −2");
    assert_eq!(cut.notice().as_deref(), Some("Showing 2 of 3 files, 800 of 803 lines"));
    let bare = DiffSummary::new(&classify_diff_lines(
        "--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n--- a/y\n+++ b/y\n",
    ));
    assert_eq!(bare.totals(), "2 files · +1 −1");
}
