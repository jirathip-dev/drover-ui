use drover_protocol::{AccountInfo, AccountSummary, UsageWindow};
use serde_json::{Value, from_value, json};

use crate::*;

fn account(over: &Value) -> AccountInfo {
    let mut account = json!({ "name": "one", "state": "ok" });
    let fields = account.as_object_mut().unwrap();
    fields.extend(over.as_object().unwrap().clone());
    from_value(account).unwrap()
}

fn window(label: &str, used: u32, resets_at: Option<u64>) -> UsageWindow {
    from_value(json!({ "label": label, "used_pct": used, "resets_at": resets_at })).unwrap()
}

#[test]
fn an_age_uses_the_largest_whole_unit() {
    for (secs, label) in [
        (0, "just now"),
        (4, "just now"),
        (5, "5s"),
        (59, "59s"),
        (60, "1m"),
        (3599, "59m"),
        (3600, "1h"),
        (86_399, "23h"),
        (86_400, "1d"),
        (90 * 86_400 + 7, "90d"),
    ] {
        assert_eq!(fmt_age(1000, 1000 + secs), label, "{secs}");
    }
    assert_eq!(fmt_age(1000, 900), "just now");
    for unknown in [0, -1, i64::MIN] {
        assert_eq!(fmt_age(unknown, 1000), "", "{unknown}");
    }
}

#[test]
fn a_cadence_and_a_countdown_name_every_whole_part() {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    for (secs, cadence, countdown) in [
        (0, "", "soon"),
        (1, "1s", "in 1s"),
        (59, "59s", "in 59s"),
        (30 * MINUTE, "30m", "in 30m"),
        (MINUTE + 1, "1m1s", "in 1m"),
        (59 * MINUTE + 59, "59m59s", "in 59m"),
        (HOUR, "1h", "in 1h"),
        (HOUR + 59, "1h", "in 1h"),
        (HOUR + 30 * MINUTE, "1h30m", "in 1h 30m"),
        (23 * HOUR + 59 * MINUTE, "23h59m", "in 23h 59m"),
        (DAY, "24h", "in 1d"),
        (DAY + HOUR, "1d1h", "in 1d 1h"),
        (4 * DAY + 3 * HOUR + 50 * MINUTE, "4d3h", "in 4d 3h"),
        (7 * DAY, "7d", "in 7d"),
    ] {
        assert_eq!(fmt_cadence(secs), cadence, "{secs}");
        assert_eq!(
            fmt_reset_in(Some(500 + secs), 500).unwrap(),
            format!("resets {countdown}"),
            "{secs}"
        );
    }
    assert_eq!(fmt_reset_in(Some(1), 500).as_deref(), Some("resets soon"));
    assert_eq!(fmt_reset_in(None, 500), None);
    assert_eq!(fmt_reset_in(Some(u64::MAX), 500), None);
}

#[test]
fn a_size_uses_the_largest_unit_it_fills() {
    for (bytes, label) in [
        (0, "0B"),
        (1023, "1023B"),
        (1024, "1K"),
        (42 * 1024 + 1023, "42K"),
        ((1 << 20) - 1, "1023K"),
        (1 << 20, "1M"),
        ((1 << 30) - 1, "1023M"),
        (1 << 30, "1.0G"),
        ((5 << 30) / 4, "1.2G"),
        (25 << 30, "25.0G"),
    ] {
        assert_eq!(fmt_bytes(bytes), label, "{bytes}");
    }
}

#[test]
fn fixed_labels_and_keys() {
    assert_eq!([24, 72, 168, 0].map(done_window_label), ["24h", "72h", "7d", "24h"]);
    assert_eq!(fmt_tok_s(87), "87 tok/s");
    assert_eq!(queue_key("repo-a", 7), "repo-a#7");
    for (name, short) in [
        ("Claude", "claude"),
        ("anthropic", "claude"),
        ("CODEX", "codex"),
        ("OpenAI", "codex"),
        ("Gemini", "gemini"),
        ("google", "gemini"),
        ("Other", "Other"),
    ] {
        assert_eq!(provider_short(name), short);
    }
}

#[test]
fn a_repo_filter_is_empty_or_exact_and_words_have_no_punctuation() {
    assert!(in_repo("", "a") && in_repo("a", "a") && !in_repo("a", "b") && !in_repo("a", ""));
    assert_eq!(words("--signed-out,  x2!"), ["signed", "out", "x2"]);
    assert_eq!(words("-- "), Vec::<&str>::new());
}

#[test]
fn quota_left_is_what_was_not_used() {
    for used in 0..=101 {
        assert_eq!(window_left_pct(&window("5h", used, None)), 100_u32.saturating_sub(used));
    }
    let bad: Vec<u32> = (0..=100).filter(|left| quota_tone(*left) == Tone::Bad).collect();
    assert_eq!(bad, Vec::from_iter(0..15));
    assert_eq!(quota_tone(15), Tone::Muted);
}

#[test]
fn the_pace_falls_evenly_from_full_to_empty_across_the_window() {
    for (label, span) in [("5h", 18_000), ("7D", 604_800), ("30d", 2_592_000)] {
        for pct in 0..=100 {
            let left = span / 100 * u64::from(pct);
            assert_eq!(
                pace_left_pct(&window(label, 0, Some(1000 + left)), 1000),
                Some(pct),
                "{label}"
            );
        }
        assert_eq!(pace_left_pct(&window(label, 0, Some(1000 + 2 * span)), 1000), Some(100));
        assert_eq!(pace_left_pct(&window(label, 0, None), 1000), None);
    }
    assert_eq!(pace_left_pct(&window("1h", 0, Some(2000)), 1000), None);
}

#[test]
fn an_account_shows_its_own_quota_before_one_derived_from_its_windows() {
    let windows = json!([{ "label": "5h", "used_pct": 30 }, { "label": "7d", "used_pct": 80 }]);
    for (fields, left) in [
        (
            json!({ "left_pct": 40, "max_used_pct": 10, "windows": windows }),
            Some(40),
        ),
        (json!({ "left_pct": 140 }), Some(100)),
        (json!({ "max_used_pct": 10, "windows": windows }), Some(90)),
        (json!({ "windows": windows }), Some(20)),
        (json!({}), None),
    ] {
        assert_eq!(account_left_pct(&account(&fields)), left, "{fields}");
    }
}

#[test]
fn an_account_is_signed_out_only_when_its_state_says_so() {
    for state in [
        "signed_out",
        "Signed-Out",
        "logged out",
        "loggedout",
        "signedout",
        "unauthorized",
        "x unauthenticated",
    ] {
        assert!(account_is_signed_out(&account(&json!({ "state": state }))), "{state}");
    }
    for state in [
        "",
        "ok",
        "signed_in",
        "out",
        "out signed",
        "timed out",
        "signed",
        "signed in out",
    ] {
        assert!(!account_is_signed_out(&account(&json!({ "state": state }))), "{state}");
    }
}

#[test]
fn the_lead_account_is_the_active_one_then_the_one_with_most_left() {
    let lead = |active: Option<&str>, accounts: Value| {
        let group = json!({ "provider": "claude", "active": active, "accounts": accounts });
        let group: AccountSummary = from_value(group).unwrap();
        provider_lead_account(&group).map(|lead| lead.name.clone())
    };
    let accounts = json!([
        { "name": "gone", "state": "signed_out", "left_pct": 99, "runs": 9 },
        { "name": "low", "state": "ok", "left_pct": 10, "runs": 9 },
        { "name": "idle", "state": "ok", "left_pct": 60, "runs": 1 },
        { "name": "busy", "state": "ok", "left_pct": 60, "runs": 2 },
        { "name": "unknown", "state": "ok", "runs": 3 },
    ]);
    assert_eq!(lead(Some("low"), accounts.clone()).as_deref(), Some("low"));
    for active in [None, Some("gone"), Some("nobody")] {
        assert_eq!(lead(active, accounts.clone()).as_deref(), Some("busy"));
    }
    assert_eq!(
        lead(Some("gone"), json!([{ "name": "gone", "state": "signed_out" }])),
        None
    );
}

#[test]
fn blockers_are_other_issues_once_each_in_order() {
    assert_eq!(parse_blockers("#12, #7 12;0 9 #3", 9), [12, 7, 3]);
    assert_eq!(parse_blockers("none", 9), Vec::<u64>::new());
    assert_eq!(parse_labels(" bug ,, P1,"), ["bug", "P1"]);
}

#[test]
fn a_day_label_is_the_calendar_day_in_utc() {
    let leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let mut start = 0;
    for year in 1970..2402 {
        let february = if leap(year) { 29 } else { 28 };
        for (month, days) in (1..).zip([31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]) {
            for day in 1..=days {
                let label = day_bucket(start + 86_399);
                assert_eq!(label, format!("{year}-{month:02}-{day:02}"));
                start += 86_400;
            }
            assert!(day_bucket(start).ends_with("-01"), "{start}");
        }
    }
    assert_eq!(
        [i64::MIN, -1, 0, 1].map(day_bucket),
        ["earlier", "earlier", "earlier", "1970-01-01"]
    );
}

#[test]
fn a_summary_prefers_the_server_text_and_else_counts_what_changed() {
    for (response, text) in [
        (json!({ "summary": " all good ", "message": "other" }), "all good"),
        (
            json!({ "summary": " ", "message": "from message", "ran": 1 }),
            "from message",
        ),
        (
            json!({ "ran": 2, "started": ["a", "b", "c"], "filed": 0, "pushed": "no" }),
            "3 started, 2 ran, 0 filed",
        ),
        (json!({ "other": 2 }), "done"),
        (json!({}), "done"),
    ] {
        assert_eq!(ops_summary("Sync", &response), format!("Sync: {text}"));
    }
}
