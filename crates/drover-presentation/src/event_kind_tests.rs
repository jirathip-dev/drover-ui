use super::signal::{event, event_kind, event_row, humanize, stage, tone};
use super::test_board;
use crate::Tone;
use drover_protocol::icons::Icon;
use serde_json::{Value, json};

#[test]
fn every_routine_kind_has_its_own_words_and_stays_quiet() {
    for (kinds, icon, label) in [
        ("merged", Icon::Merge, "Merged"),
        ("batch-landed", Icon::Merge, "Bundle merged"),
        ("checks-pass batch-checks-pass", Icon::Pass, "Checks passed"),
        ("checks-started batch-checks-started", Icon::Setup, "Checks started"),
        ("spawn-review review-start", Icon::Review, "Review started"),
        ("review review-verdict verdict", Icon::Review, "Review"),
        ("review-pass", Icon::Tick, "Review passed"),
        ("verify-pass", Icon::Tick, "Verify passed"),
        (
            "spawn-impl spawn-started spawned lane-started",
            Icon::Code,
            "Started building",
        ),
        ("spawn-fix", Icon::Fix, "Started fixing"),
        ("pr-opened", Icon::Pull, "Pull request opened"),
        ("queued queue-added", Icon::Queue, "Queued"),
        ("pure-update", Icon::Branch, "Branch updated"),
        ("lane-ended", Icon::Check, "Lane ended"),
        ("ask-answered", Icon::Talk, "Answered"),
    ] {
        for kind in kinds.split(' ') {
            let signal = event_kind(kind);
            assert_eq!((signal.icon, signal.label.as_str()), (icon, label), "{kind}");
            assert_eq!((signal.tone, signal.word), (tone(icon), None), "{kind}");
        }
    }
}

#[test]
fn every_rare_kind_has_a_fitting_icon_and_says_its_name() {
    for (kinds, icon) in [
        (
            "checks-stale checks-fallback checks-stopped checks-remote-pass",
            Icon::Setup,
        ),
        (
            "verify verify-verdict spawn-verify stage-revisions-requested",
            Icon::Review,
        ),
        ("stage-approved", Icon::Tick),
        ("spawn-job job-done", Icon::Jobs),
        ("conflict-predicted conflict-resumed update-noop", Icon::Branch),
        ("spawn-spike spike-done batch-split", Icon::Branch),
        ("owner-merge-requested pr-closed", Icon::Pull),
        ("dequeued queue-reordered blockers-updated", Icon::Queue),
        ("run-done stage-done", Icon::Check),
        ("parked repo-paused land-paused lane-stalled lane-stopped", Icon::Pause),
        ("rate-limited update-blocked rethink-blocked", Icon::Pause),
        ("repo-resumed land-resumed unparked amended drive-pass", Icon::Refresh),
        ("worktree-repaired stage-empty ui-synced", Icon::Refresh),
        (
            "webhook-skipped mirror-pushed outbound-sent release-published",
            Icon::Cloud,
        ),
        ("bench ratchet-moved", Icon::Ops),
        ("housekeep disk-reclaimed setup-scanned clean", Icon::Settings),
        ("heavy-bypass check-runners trust-added", Icon::Settings),
        (
            "claimed unclaimed claim-expired follow-up-folded gap-closed",
            Icon::Inbox,
        ),
        (
            "bundled har-finding signal-received bundle-returned triage-aged rethink-asked",
            Icon::Inbox,
        ),
        ("account-rotated", Icon::Provider),
        ("law-changed", Icon::Repo),
        ("push-sent apns-sent", Icon::Host),
        ("moon-landed", Icon::Dot),
    ] {
        for kind in kinds.split(' ') {
            let signal = event_kind(kind);
            assert_eq!((signal.icon, signal.word), (icon, Some(humanize(kind))), "{kind}");
        }
    }
}

#[test]
fn trouble_is_red_whatever_the_kind_is_called() {
    for kind in ["checks-fail", "batch-checks-fail"] {
        let signal = event_kind(kind);
        assert_eq!(
            (signal.icon, signal.word.as_deref()),
            (Icon::Fail, Some("Checks failed"))
        );
    }
    for kind in ["ask", "ask-opened", "needs-decision"] {
        let signal = event_kind(kind);
        assert_eq!((signal.icon, signal.word.as_deref()), (Icon::Alert, Some("Needs you")));
    }
    for kind in [
        "moon-fail",
        "moon-error",
        "moon-killed",
        "moon-warning",
        "moon-refused",
        "moon-mismatch",
        "conflict",
        "update-conflict",
        "mirror-ci-red",
        "leak-scan-blocked",
        "owner-merge-unconfirmed",
        "check-runners-invalid",
    ] {
        let signal = event_kind(kind);
        assert_eq!((signal.icon, signal.tone), (Icon::Cross, Tone::Bad), "{kind}");
        assert_eq!(signal.word, Some(humanize(kind)), "{kind}");
    }
}

#[test]
fn short_names_are_written_as_people_write_them() {
    for (name, want) in [
        ("pr-ci-ui-har-apns", "PR CI UI HAR APNs"),
        ("apns-sent", "APNs sent"),
        ("batch-fail", "Bundle failed"),
        ("a_b c--d", "A b c d"),
        ("éclair", "Éclair"),
        ("--", "Unknown"),
    ] {
        assert_eq!(humanize(name), want, "{name}");
    }
}

fn told(kind: &str, data: &Value) -> (Icon, String, bool) {
    let signal = event(&test_board::event(1, kind, data));
    (signal.icon, signal.label, signal.word.is_some())
}

#[test]
fn only_a_payload_that_reports_failure_turns_an_event_red() {
    for data in [
        json!({"status": "error"}),
        json!({"status": "fail"}),
        json!({"status": "failed"}),
        json!({"conclusion": "failure"}),
        json!({"passed": false}),
        json!({"ok": false}),
        json!({"exit": 2}),
    ] {
        for (kind, label) in [
            ("run-done", "Run failed"),
            ("lane-ended", "Lane failed"),
            ("checks-started", "Checks failed"),
            ("mirror-run", "Mirror failed"),
            ("bench", "Bench failed"),
        ] {
            assert_eq!(told(kind, &data), (Icon::Cross, label.into(), true), "{kind} {data}");
        }
    }
    for data in [json!({}), json!({"ok": true, "exit": 0}), json!({"status": "done"})] {
        assert_eq!(told("bench", &data), (Icon::Ops, "Bench".into(), true), "{data}");
    }
}

#[test]
fn a_kind_that_already_says_the_outcome_ignores_the_payload() {
    let bad = json!({"ok": false, "verdict": "PASS"});
    for (kind, icon, label) in [
        ("ask-opened", Icon::Alert, "Needs you"),
        ("ask-answered", Icon::Talk, "Answered"),
        ("checks-fail", Icon::Fail, "Checks failed"),
        ("moon-refused", Icon::Cross, "Moon refused"),
    ] {
        let (shown, said, _) = told(kind, &bad);
        assert_eq!((shown, said.as_str()), (icon, label), "{kind}");
    }
    for (kind, verdict, icon, label, worded) in [
        ("review", "PASS", Icon::Tick, "Review passed", false),
        ("verify", "PASS", Icon::Tick, "Verify passed", false),
        ("verify-verdict", "FAIL", Icon::Cross, "Verify failed", true),
        ("review", "waiting", Icon::Review, "Review", false),
    ] {
        let data = json!({"ok": false, "verdict": verdict});
        assert_eq!(told(kind, &data), (icon, label.into(), worded), "{kind} {verdict}");
    }
}

#[test]
fn an_event_row_takes_the_first_text_that_is_there() {
    let row = |data: Value, issue_title| event_row(&test_board::event(1, "bench", &data), issue_title);
    let keys = [
        "summary", "title", "message", "question", "answer", "error", "reason", "detail",
    ];
    for (at, key) in keys.iter().enumerate() {
        let mut data = json!({"lane": "lane-1"});
        keys.iter()
            .skip(at)
            .for_each(|key| data[*key] = json!(format!(" {key} ")));
        assert_eq!(row(data, Some("Issue")).title, *key);
    }
    let blank = row(json!({"summary": " ", "title": 4, "pr_number": 9}), Some("Issue"));
    assert_eq!(
        (blank.title.as_str(), blank.text.as_str(), blank.pr),
        ("Issue", "", Some(9))
    );
    let lane = row(json!({"lane": "lane-1"}), None);
    assert_eq!(
        (lane.title.as_str(), lane.signal.word.as_deref()),
        ("lane-1", Some("Bench"))
    );
    let mut fleet_wide = test_board::event(1, "bench", &json!({}));
    fleet_wide.issue = None;
    let bare = event_row(&fleet_wide, Some("app"));
    assert_eq!((bare.reference.as_str(), bare.title.as_str()), ("app", "Bench"));
    assert_eq!(bare.signal.word, None);
}

#[test]
fn every_stage_and_role_has_its_icon_and_words() {
    for (names, icon, label, worded) in [
        ("impl build", Icon::Code, "Building", false),
        ("fix", Icon::Fix, "Fixing", false),
        ("checking check checks", Icon::Setup, "Checking", false),
        ("review rev reviewer", Icon::Review, "In review", false),
        ("verify", Icon::Review, "Verifying", true),
        ("spike", Icon::Branch, "Spike", true),
        ("design", Icon::Branch, "Design", true),
        ("arch architect", Icon::Branch, "Architect", true),
        ("update", Icon::Branch, "Updating", true),
        ("ready-to-merge", Icon::Merge, "Ready to merge", true),
        ("merged", Icon::Merge, "Merged", false),
        ("waiting-ask", Icon::Alert, "Needs you", true),
        ("parked", Icon::Pause, "Parked", true),
        ("queued", Icon::Queue, "Queued", false),
        ("closed", Icon::Check, "Closed", true),
        ("job", Icon::Jobs, "Job", true),
        ("moon-walk", Icon::Dot, "Moon walk", true),
    ] {
        for name in names.split(' ') {
            let signal = stage(name);
            assert_eq!((signal.icon, signal.label.as_str()), (icon, label), "{name}");
            assert_eq!((signal.tone, signal.word.is_some()), (tone(icon), worded), "{name}");
        }
    }
}
