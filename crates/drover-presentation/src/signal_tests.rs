use std::collections::HashMap;

use drover_protocol::{BoardSnapshot, EventRecord, IssueStage, icons::Icon};
use serde_json::{Value, json};

use super::*;
use crate::{board, fleet};

fn kinds() -> Vec<String> {
    serde_json::from_str(include_str!("../../../design/event-kinds.json")).unwrap()
}

fn ev(kind: &str, data: Value) -> EventRecord {
    EventRecord {
        repo: "atlas".into(),
        issue: Some(7),
        kind: kind.into(),
        actor: "drover".into(),
        data,
        seq: 1,
        ts: 1,
    }
}

fn row(kind: &str, data: Value) -> EventRow {
    event_row(&ev(kind, data), None)
}

#[test]
fn every_stage_has_an_icon_and_a_label() {
    for stage in IssueStage::ALL {
        let signal = super::stage(stage.as_str());
        assert!(!signal.label.is_empty(), "{stage:?}");
        assert_eq!(signal.icon == Icon::Dot, stage == IssueStage::Unknown, "{stage:?}");
    }
    let quiet = IssueStage::ALL
        .into_iter()
        .filter(|s| super::stage(s.as_str()).word.is_none())
        .collect::<Vec<_>>();
    assert_eq!(
        quiet,
        [
            IssueStage::Queued,
            IssueStage::Impl,
            IssueStage::Checking,
            IssueStage::Review,
            IssueStage::Fix,
            IssueStage::Merged
        ]
    );
    let ask = super::stage("waiting-ask");
    assert_eq!((ask.icon, ask.word.as_deref()), (Icon::Alert, Some("Needs you")));
}

#[test]
fn every_event_kind_has_an_icon_and_a_label() {
    for kind in kinds() {
        let signal = event_kind(&kind);
        assert_ne!(signal.icon, Icon::Dot, "{kind}");
        assert!(!signal.label.is_empty(), "{kind}");
        assert!(
            signal.tone != Tone::Bad || signal.word.is_some(),
            "{kind} must say what failed"
        );
    }
}

#[test]
fn a_rare_server_event_has_a_fitting_icon_and_says_what_it_is() {
    let kinds = kinds();
    for (kind, icon, word) in [
        ("leak-scan-blocked", Icon::Cross, "Leak scan blocked"),
        ("owner-merge-unconfirmed", Icon::Cross, "Owner merge unconfirmed"),
        ("owner-merge-refused", Icon::Cross, "Owner merge refused"),
        ("check-runners-invalid", Icon::Cross, "Check runners invalid"),
        ("ui-sync-failed", Icon::Cross, "UI sync failed"),
        ("lane-progress-failed", Icon::Cross, "Lane progress failed"),
        ("needs-you-events-failed", Icon::Cross, "Needs you events failed"),
        ("stage-empty", Icon::Refresh, "Stage empty"),
        ("ui-synced", Icon::Refresh, "UI synced"),
        ("update-noop", Icon::Branch, "Update noop"),
        ("trust-added", Icon::Settings, "Trust added"),
        ("trust-removed", Icon::Settings, "Trust removed"),
        ("check-runners", Icon::Settings, "Check runners"),
        ("release-baseline", Icon::Cloud, "Release baseline"),
        ("release-create-attempt", Icon::Cloud, "Release create attempt"),
        ("release-published", Icon::Cloud, "Release published"),
        ("webhook-skipped", Icon::Cloud, "Webhook skipped"),
        ("checks-stopped", Icon::Setup, "Checks stopped"),
        ("checks-remote-pass", Icon::Setup, "Checks remote pass"),
        ("bundled", Icon::Inbox, "Bundled"),
        ("bundle-returned", Icon::Inbox, "Bundle returned"),
        ("triage-aged", Icon::Inbox, "Triage aged"),
        ("har-finding", Icon::Inbox, "HAR finding"),
        ("signal-received", Icon::Inbox, "Signal received"),
        ("spawn-verify", Icon::Review, "Spawn verify"),
    ] {
        assert!(
            kinds.iter().any(|k| k == kind),
            "{kind} is missing from event-kinds.json"
        );
        let signal = event_row(&ev(kind, json!({})), Some("Fix the login")).signal;
        assert_eq!(
            (signal.icon, signal.tone, signal.word.as_deref()),
            (icon, tone(icon), Some(word)),
            "{kind}"
        );
    }
    let blocked = row(
        "leak-scan-blocked",
        json!({"branch": "b", "findings": "1 key", "published": true}),
    );
    assert_eq!(
        (blocked.signal.tone, blocked.title.as_str()),
        (Tone::Bad, "Leak scan blocked")
    );
}

#[test]
fn an_unknown_state_falls_back_to_its_text() {
    let kind = event_kind("moon-landed");
    assert_eq!((kind.icon, kind.tone), (Icon::Dot, Tone::Muted));
    assert_eq!(kind.word.as_deref(), Some("Moon landed"));
    let failed = event_kind("moon-failed");
    assert_eq!(
        (failed.icon, failed.word.as_deref()),
        (Icon::Cross, Some("Moon failed"))
    );
    let stage = super::stage("moon-walk");
    assert_eq!((stage.icon, stage.word.as_deref()), (Icon::Dot, Some("Moon walk")));
    assert_eq!(event_kind("").label, "Unknown");
    assert_eq!(humanize("pr-body-gate-fail"), "PR body gate failed");
}

#[test]
fn color_is_never_the_only_difference_between_two_icons() {
    let mut seen: HashMap<String, (Icon, Tone)> = HashMap::new();
    let stages = IssueStage::ALL.into_iter().map(|s| super::stage(s.as_str()));
    let events = kinds();
    for signal in stages.chain(events.iter().map(|kind| event_kind(kind))) {
        let path = drover_protocol::icons::named(signal.icon).to_owned();
        let (icon, tone) = *seen.entry(path).or_insert((signal.icon, signal.tone));
        assert_eq!((icon, tone), (signal.icon, signal.tone), "{}", signal.label);
    }
    let mut quiet: HashMap<String, Icon> = HashMap::new();
    for signal in events.iter().map(|kind| event_kind(kind)).filter(|s| s.word.is_none()) {
        assert_eq!(
            *quiet.entry(signal.label.clone()).or_insert(signal.icon),
            signal.icon,
            "{}",
            signal.label
        );
    }
}

#[test]
fn only_an_open_question_colors_an_event_amber() {
    for (kind, tone) in [
        ("merged", Tone::Ok),
        ("checks-pass", Tone::Ok),
        ("checks-fail", Tone::Bad),
        ("pr-opened", Tone::Blue),
        ("lane-started", Tone::Blue),
        ("ask-opened", Tone::Need),
        ("ask-answered", Tone::Ok),
        ("parked", Tone::Muted),
        ("rate-limited", Tone::Muted),
        ("repo-paused", Tone::Muted),
        ("disk-warning", Tone::Bad),
    ] {
        assert_eq!(event_kind(kind).tone, tone, "{kind}");
    }
}

#[test]
fn a_failure_in_the_payload_wins_over_the_kind() {
    let pass = event(&ev("review-verdict", json!({"verdict": "PASS"})));
    assert_eq!((pass.icon, pass.word), (Icon::Tick, None));
    assert_eq!(pass.label, "Review passed");
    for (kind, data, word) in [
        ("review-verdict", json!({"verdict": "FAIL"}), "Review failed"),
        ("verify", json!({"body": "FAIL: no tests"}), "Verify failed"),
        ("job-security", json!({"status": "error"}), "Job security failed"),
        (
            "mirror-nightly-run",
            json!({"conclusion": "failure"}),
            "Mirror nightly failed",
        ),
        (
            "mirror-nightly-run",
            json!({"conclusion": "timed_out"}),
            "Mirror nightly failed",
        ),
        (
            "mirror-nightly-run",
            json!({"conclusion": "startup_failure"}),
            "Mirror nightly failed",
        ),
        ("outbound-ci", json!({"passed": false}), "Outbound CI failed"),
        ("lane-ended", json!({"exit": 1}), "Lane failed"),
    ] {
        let signal = event(&ev(kind, data));
        assert_eq!(
            (signal.icon, signal.word.as_deref()),
            (Icon::Cross, Some(word)),
            "{kind}"
        );
    }
    for conclusion in ["success", "cancelled", "skipped"] {
        let run = event(&ev("mirror-nightly-run", json!({"conclusion": conclusion})));
        assert_eq!(run.icon, Icon::Cloud, "{conclusion}");
    }
}

#[test]
fn a_lane_closed_by_a_signal_did_not_fail() {
    for code in [0, 129, 130, 137, 141, 143] {
        let ended = event(&ev("lane-ended", json!({"exit": code})));
        assert_eq!(
            (ended.icon, ended.label.as_str(), ended.word),
            (Icon::Check, "Lane ended", None),
            "{code}"
        );
        for (state, icon) in [
            ("gone", Icon::Dot),
            ("exited", Icon::Check),
            ("stopped", Icon::Pause),
            ("failed", Icon::Cross),
            ("killed", Icon::Cross),
        ] {
            let row = lane(state, "review", &json!({"exit": code}));
            assert_eq!(row.signal.icon, icon, "{state} {code}");
            assert_eq!(row.signal.label, humanize(state), "{state} {code}");
            let exit = row.details.iter().find(|f| f.label == format!("Exit {code}"));
            let expected = if code == 0 { Tone::Ok } else { Tone::Muted };
            assert_eq!(exit.map(|f| f.tone), Some(expected), "{state} {code}");
        }
    }
    for state in ["gone", "exited", "stopped"] {
        let row = lane(state, "review", &json!({"exit": 1}));
        assert_eq!(row.signal.icon, Icon::Cross, "{state}");
        assert!(row.details.iter().any(|f| f.label == "Exit 1" && f.tone == Tone::Bad));
    }
}

#[test]
fn an_event_row_names_the_event_and_leaves_the_rest_to_its_detail() {
    let merged = row(
        "merged",
        json!({"title": "Align the refresh", "pr": 69, "merge_sha": "abc"}),
    );
    assert_eq!(
        (merged.title.as_str(), merged.reference.as_str(), merged.pr),
        ("Align the refresh", "atlas#7", Some(69))
    );
    assert_eq!(merged.signal.word, None);
    let failed = event_row(&ev("checks-fail", json!({"lane": "drv-7"})), Some("Fix the login"));
    assert_eq!(
        (failed.title.as_str(), failed.signal.word.as_deref()),
        ("Fix the login", Some("Checks failed"))
    );
    assert_eq!(
        event_row(&ev("lane-started", json!({"lane": "drv-7"})), Some("atlas#7")).title,
        "drv-7"
    );
    let bare = row("moon-landed", json!({}));
    assert_eq!((bare.title.as_str(), bare.signal.word), ("Moon landed", None));
    let long = row("update-failed", json!({"error": "one\ntwo"}));
    assert_eq!((long.title.as_str(), long.text.as_str()), ("one", "one\ntwo"));
}

fn lane(state: &str, role: &str, extra: &Value) -> fleet::LaneRow {
    let mut lane = json!({"name": "drv-7", "repo": "atlas", "issue": 7, "state": state, "role": role});
    let fields = lane.as_object_mut().unwrap();
    fields.extend(extra.as_object().cloned().unwrap_or_default());
    let s: BoardSnapshot = serde_json::from_value(json!({
        "fetched_at": 1,
        "lanes": [lane],
        "queue": [{"repo": "atlas", "issue": 7, "stage": "impl"}]
    }))
    .unwrap();
    fleet::lane_row(&s, &s.lanes[0], true)
}

#[test]
fn a_lane_row_keeps_words_only_for_what_is_not_normal() {
    for (state, role, extra, icon, label, word) in [
        ("running", "impl", json!({}), Icon::Code, "Building", None),
        ("working", "review", json!({}), Icon::Review, "In review", None),
        ("done", "fix", json!({"exit": 0}), Icon::Check, "Done", None),
        ("done", "fix", json!({"exit": 2}), Icon::Cross, "Failed", Some("Failed")),
        ("failed", "fix", json!({}), Icon::Cross, "Failed", Some("Failed")),
        (
            "waiting-approval",
            "impl",
            json!({}),
            Icon::Alert,
            "Needs you",
            Some("Needs you"),
        ),
        (
            "rate-limited",
            "impl",
            json!({}),
            Icon::Pause,
            "Rate limited",
            Some("Rate limited"),
        ),
        ("gone", "review", json!({}), Icon::Dot, "Gone", Some("Gone")),
        (
            "running",
            "gardener",
            json!({}),
            Icon::Dot,
            "Gardener",
            Some("Gardener"),
        ),
    ] {
        let row = lane(state, role, &extra);
        let signal = &row.signal;
        assert_eq!(
            (signal.icon, signal.label.as_str(), signal.word.as_deref()),
            (icon, label, word),
            "{state} {role}"
        );
        let shown = row
            .details
            .iter()
            .find(|f| f.label == role)
            .is_some_and(|f| !f.detail_only);
        assert_eq!(
            shown,
            *signal != super::stage(role),
            "{state} {role} keeps its role somewhere"
        );
    }
}

fn check_lane_work(name: &str, issue: Option<u64>, role: &str, (icon, word): (Icon, &str)) {
    for state in ["running", "working"] {
        let s: BoardSnapshot = serde_json::from_value(json!({
            "fetched_at": 1,
            "lanes": [{"name": name, "repo": "atlas", "issue": issue, "state": state, "role": role}],
            "jobs": [{"repo": "atlas", "job": "security", "active_lane": "custom-lane"}]
        }))
        .unwrap();
        let row = fleet::lane_row(&s, &s.lanes[0], true);
        assert_eq!(
            (row.signal.icon, row.signal.tone, row.signal.word.as_deref()),
            (icon, tone(icon), Some(word)),
            "{name}"
        );
        assert_eq!((row.phase.icon, row.phase.tone), (icon, tone(icon)), "{name}");
        assert!(row.moving, "{name} is running");
        let field = row.details.iter().find(|f| f.label == role).unwrap();
        assert_eq!((field.tone, field.detail_only), (tone(icon), true), "{name}");
    }
}

#[test]
fn a_job_lane_shows_the_jobs_icon_and_its_own_name() {
    for (name, issue, role, word) in [
        ("drv-atlas-job-security", Some(0), "security", "Security"),
        ("drv-atlas-job-nightly", Some(0), "nightly", "Nightly"),
        ("drv-atlas-job-bug-tests", None, "bug-tests", "Bug tests"),
        ("drv-atlas-job-review", Some(0), "review", "Review"),
        ("drv-atlas-job-parked", Some(0), "parked", "Parked"),
        ("renamed-lane", Some(0), "security", "Security"),
        ("custom-lane", None, "security", "Security"),
    ] {
        check_lane_work(name, issue, role, (Icon::Jobs, word));
    }
    assert_eq!(event_kind("job-security").icon, Icon::Jobs);
}

#[test]
fn only_an_unknown_role_shows_the_dot() {
    for (name, issue) in [
        ("drv-atlas-7-gardener", Some(7)),
        ("drv-atlas-job-gardener", Some(7)),
        ("drv-atlas-gardener", None),
        ("drv-other-job-gardener", None),
    ] {
        check_lane_work(name, issue, "gardener", (Icon::Dot, "Gardener"));
    }
}

#[test]
fn stage_colors_follow_their_icons() {
    for stage in IssueStage::ALL {
        assert_eq!(board::stage_tone(stage), super::stage(stage.as_str()).tone, "{stage:?}");
    }
}

#[test]
fn a_widget_names_the_kind_of_work_only() {
    let said = |icon| (widget(icon).icon, widget(icon).tone, widget(icon).label);
    for (icon, tone, label) in [
        (Icon::Alert, Tone::Need, "Needs you"),
        (Icon::Code, Tone::Blue, "Building"),
        (Icon::Fix, Tone::Pink, "Fixing"),
        (Icon::Setup, Tone::Cyan, "Checking"),
        (Icon::Review, Tone::Purple, "In review"),
        (Icon::Merge, Tone::Ok, "Ready to merge"),
        (Icon::Jobs, Tone::Accent, "Job"),
        (Icon::Pause, Tone::Muted, "Paused"),
        (Icon::Cross, Tone::Bad, "Failed"),
        (Icon::Fail, Tone::Bad, "Failed"),
        (Icon::Branch, Tone::Accent, "Working"),
        (Icon::Dot, Tone::Muted, "Working"),
    ] {
        assert_eq!(said(icon), (icon, tone, label.to_owned()));
    }
}
