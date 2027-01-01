use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::controller::UiState;
use super::fmt::{Tone, now_unix_secs};
use super::test_kit::{board, desk, toast};

const HOLD: Duration = Duration::from_secs(15);

fn job(last: i64, status: &str) -> Value {
    json!({"jobs": [
        {"repo": "beta", "job": "perf", "kind": "check", "status": "ok", "last_run_at": 9_000, "enabled": true},
        {"repo": "atlas", "job": "lint", "kind": "check", "status": "ok", "last_run_at": 9_000, "enabled": true},
        {"repo": "atlas", "job": "perf", "kind": "check", "status": status, "last_run_at": last, "enabled": true}
    ]})
}

fn started(snapshot: &Value) -> UiState {
    let mut ui = desk(snapshot);
    assert!(ui.begin_job_run("atlas", "perf"));
    ui
}

fn held(snapshot: &Value) -> UiState {
    let mut ui = started(snapshot);
    ui.finish_job_run("atlas", "perf", "started atlas/perf".to_owned(), Tone::Ok, Some(3));
    ui
}

fn running(ui: &UiState) -> bool {
    ui.is_job_running("atlas", "perf")
}

#[test]
fn a_job_is_found_by_repo_and_name() {
    let ui = desk(&job(100, "never"));
    let last = |repo: &str, name: &str| ui.find_job(repo, name).map(|job| job.last_run_at);
    assert_eq!(last("atlas", "perf"), Some(Some(100)));
    assert_eq!(last("beta", "lint"), None);
    assert_eq!(last("gamma", "perf"), None);
}

#[test]
fn a_started_job_stays_running_until_the_board_shows_a_newer_result() {
    for (label, last, status, still) in [
        ("the same run", 100, "ok", true),
        ("an older run", 90, "ok", true),
        ("a newer run without a result", 101, "running", true),
        ("a newer result", 101, " OK ", false),
        ("a newer failure", 101, "failed", false),
    ] {
        let mut ui = held(&job(100, "ok"));
        assert!(running(&ui), "{label}");
        assert_eq!(toast(&ui), Some("started atlas/perf"));
        ui.apply_board_update(board(&job(last, status)));
        assert_eq!(running(&ui), still, "{label}");
        assert_eq!(ui.job_run_pending.is_empty(), !still);
    }
}

#[test]
fn a_job_that_is_still_being_sent_ignores_every_other_sign() {
    let mut ui = started(&job(100, "ok"));
    ui.apply_board_update(board(&job(101, "ok")));
    let later = Instant::now() + HOLD * 2;
    assert!(!ui.reconcile_job_running_at(later));
    assert!(running(&ui) && !ui.begin_job_run("atlas", "perf"));
    assert!(!ui.expire_job_run_hold("atlas", "perf", 3));
    ui.finish_job_run("atlas", "perf", "refused".to_owned(), Tone::Bad, None);
    assert!(!running(&ui) && ui.job_run_pending.is_empty());
    assert_eq!(toast(&ui), Some("refused"));
}

#[test]
fn a_hold_ends_at_its_deadline_or_when_its_own_timer_fires() {
    let mut ui = held(&job(100, "ok"));
    let deadline = ui.job_run_hold_expires_at("atlas", "perf").expect("a deadline");
    assert!(!ui.reconcile_job_running_at(deadline.checked_sub(Duration::from_nanos(1)).expect("before")));
    assert!(running(&ui));
    assert!(ui.reconcile_job_running_at(deadline));
    assert!(!running(&ui) && !ui.reconcile_job_running_at(deadline));

    let mut timed = held(&job(100, "ok"));
    assert!(!timed.expire_job_run_hold("atlas", "perf", 2) && running(&timed));
    assert!(!timed.expire_job_run_hold("beta", "perf", 3) && running(&timed));
    assert!(timed.expire_job_run_hold("atlas", "perf", 3) && !running(&timed));
}

#[test]
fn a_live_lane_takes_over_from_the_hold() {
    let lane = json!({"name": "atlas-job-perf", "repo": "atlas", "role": "job:perf", "state": "running"});
    let mut snapshot = job(100, "ok");
    snapshot["lanes"] = json!([lane]);
    snapshot["jobs"][2]["active_lane"] = json!("atlas-job-perf");
    let mut ui = held(&job(100, "ok"));
    ui.apply_board_update(board(&snapshot));
    assert!(ui.job_run_pending.is_empty() && running(&ui));
    assert!(!ui.begin_job_run("atlas", "perf"));

    snapshot["jobs"] = json!([]);
    let unlisted = desk(&snapshot);
    assert!(!unlisted.is_job_running("atlas", "lint"));
}

#[test]
fn a_snooze_lasts_fifteen_minutes_to_the_second() {
    let mut ui = desk(&json!({}));
    assert_eq!(ui.next_snooze_expiry_delay(0), None);
    ui.snooze_ask("q1", 1_000);
    ui.snooze_ask("q2", 1_100);
    let snoozed = |ui: &UiState, now| ["q1", "q2", "q3"].map(|id| ui.is_ask_snoozed(id, now));
    assert_eq!(snoozed(&ui, 1_899), [true, true, false]);
    assert_eq!(snoozed(&ui, 1_900), [false, true, false]);
    assert_eq!(snoozed(&ui, 1_901), [false, true, false]);
    assert_eq!(ui.next_snooze_expiry_delay(1_000), Some(Duration::from_mins(15)));
    assert_eq!(ui.next_snooze_expiry_delay(5_000), Some(Duration::ZERO));
    assert!(!ui.prune_expired_snoozes(1_899) && ui.snoozed_asks.len() == 2);
    assert!(ui.prune_expired_snoozes(1_900) && ui.snoozed_asks.len() == 1);
    assert!(!ui.prune_expired_snoozes(1_999) && ui.prune_expired_snoozes(2_001));
    ui.snooze_ask("q1", 1_000);
    ui.unsnooze_all();
    assert!(ui.snoozed_asks.is_empty());
}

#[test]
fn a_quiet_board_redraws_only_when_a_snooze_ends_or_a_job_time_changes() {
    let mut idle = desk(&json!({}));
    assert!(!idle.needs_periodic_redraw(1_000) && !idle.needs_periodic_redraw(9_000));
    idle.snooze_ask("q1", 1_000);
    assert!(!idle.needs_periodic_redraw(1_899));
    assert!(idle.needs_periodic_redraw(1_900) && !idle.needs_periodic_redraw(1_900));

    let mut jobs = desk(&job(1_000, "ok"));
    assert!(jobs.needs_periodic_redraw(1_060), "the first look has times to show");
    assert!(!jobs.needs_periodic_redraw(1_060));
    assert!(jobs.needs_periodic_redraw(4_700) && !jobs.needs_periodic_redraw(4_700));
}

#[test]
fn the_clock_reads_seconds_since_1970() {
    assert!((1_700_000_000..32_503_680_000).contains(&now_unix_secs()));
}
