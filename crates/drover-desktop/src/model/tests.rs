use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path, Query};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::response::sse::{Event, Sse};
use axum::routing::{delete, get, post};
use drover_client::{
    AccountInfo, AccountSummary, AskRecord, BoardSnapshot, BoardState, ClientConfig, ConnectionState, EventRecord,
    FleetIssue, HostIssue, HostPr, IssueCreateRequest, IssueStage, JobInfo, JobMetric, LaneInfo, QueueEntry,
    RecentDoneItem, ReducerAction, RepoSetupSnapshot, RepoStatus, SetupGap, SetupSnapshot, UsageWindow,
};
use drover_presentation::rails::{self, QueueLine};
use drover_presentation::repos::{RepoFilter, RepoView};
use drover_presentation::{events::EventScope, fleet, transcript};
use futures_util::stream;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::model::backend::{
    BackendEvent, DesktopBackend, FALLBACK_EVENTS_LIMIT_MAX, SessionEvent, next_fallback_events_limit,
    page_honours_before_seq,
};
use crate::model::config::{
    CLI_HELP, CliOutcome, LaunchOverrides, OriginToken, Prefs, Tab, corrupt_backup_path, load_prefs,
    load_prefs_checked, normalize_done_hours, parse_launch, save_prefs, save_prefs_if_allowed,
};
use crate::model::controller::{
    ASK_SNOOZE_SECS, ActiveSheet, BacklogSheetState, EventSheetState, InputTarget, IssueDiff, JOB_RUN_HOLD_TIMEOUT,
    LightboxState, LoadedDiff, Mutation, NewIssueState, QueueFilter, ToastPlace, UiState,
};
use crate::model::fmt::board::{
    DiffLineKind, EventFilter, IssueSheetActions, LaneGroup, StepState, classify_diff_lines, classify_lane,
    event_lane_name, event_matches_filter, event_pr_number, event_sha, filter_backlog_issues, group_lanes,
    issue_sheet_actions, issue_verdicts, partition_queue_sections, pick_queue_entry, queue_map_by_key, queue_ranks,
    recent_done_items, workflow_steps,
};
use crate::model::fmt::ops::{
    SetupFilter, effective_job_status, group_jobs_by_repo, job_events_for, job_open_issue, job_timing, job_tone_tag,
    metric_trend, normalize_setup,
};
use crate::model::fmt::{
    ApprovalVerb, AskOptionPick, Tone, account_is_signed_out, account_left_pct, approval_choice,
    approval_extra_options, approval_verb_label, ask_option_picks, day_bucket, epic_of, fmt_age, fmt_bytes,
    fmt_cadence, fmt_reset_in, is_approval_ask, ops_summary, pace_left_pct, parse_blockers, parse_host_health,
    parse_labels, provider_lead_account, quota_tone, window_left_pct,
};
use crate::model::keys::{KeyAction, KeyContext, KeyInput, apply_paste_text, map_key};
use crate::model::theme::{RgbaColor, SchemeId};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn unique_temp_path(name: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("drover-desktop-test-{}-{seq}-{name}", std::process::id()))
}

fn sample_queue_entry(now: i64) -> QueueEntry {
    QueueEntry {
        repo: "drover-ui".to_owned(),
        issue: 50,
        position: 0,
        round: 1,
        title: Some("Desktop app".to_owned()),
        stage: IssueStage::Review,
        lane: Some("drv-ui-50".to_owned()),
        pr_number: Some(99),
        pr_url: None,
        pr_draft: false,
        issue_url: None,
        head_sha: None,
        failed_heads: Vec::new(),
        blocked_by: Vec::new(),
        waiting: None,
        last_verdict: Some("approve".to_owned()),
        workflow: drover_client::WorkflowState::default(),
        check: None,
        batch: None,
        checks_alone: None,
        updated_at: now,
    }
}

#[test]
fn config_cli_env_and_prefs_roundtrip() {
    let path = unique_temp_path("prefs.json");
    let prefs = Prefs {
        server_url: "http://10.0.0.5:7780".to_owned(),
        actor: "alice".to_owned(),
        scheme: SchemeId::CleanDark,
        tab: Tab::Lanes,
        done_hours: 72,
        ..Prefs::default()
    };
    save_prefs(&path, &prefs).expect("save prefs");
    assert_eq!(load_prefs(&path), prefs);
    drop(std::fs::remove_file(&path));

    let args = vec![
        "--server".to_owned(),
        "http://127.0.0.1:9999".to_owned(),
        "--actor".to_owned(),
        "cli-bot".to_owned(),
    ];
    let CliOutcome::Run(cfg) =
        parse_launch(&args, None, Some("tok-env"), None, None, Prefs::default(), None, None).expect("parse launch")
    else {
        panic!("expected Run outcome");
    };
    assert_eq!(cfg.effective_server_url(), "http://127.0.0.1:9999");
    assert_eq!(cfg.effective_actor(), "cli-bot");
    assert_eq!(cfg.token_for_effective_url(), Some("tok-env"));

    assert!(matches!(
        parse_launch(
            &["--help".to_owned()],
            None,
            None,
            None,
            None,
            Prefs::default(),
            None,
            None
        )
        .expect("help"),
        CliOutcome::Help(_)
    ));
    assert!(
        parse_launch(
            &["--bogus".to_owned()],
            None,
            None,
            None,
            None,
            Prefs::default(),
            None,
            None
        )
        .is_err()
    );
    assert_eq!(normalize_done_hours(72), 72);
    assert_eq!(normalize_done_hours(168), 168);
    assert_eq!(normalize_done_hours(999), 24);
}

#[test]
fn appearance_choices_are_valid() {
    let mut ids = HashSet::new();
    let mut labels = HashSet::new();
    for s in SchemeId::ALL {
        assert!(ids.insert(s.id()), "duplicate scheme id {}", s.id());
        assert!(labels.insert(s.label()), "duplicate scheme label {}", s.label());
        let p = s.palette();
        assert_ne!(p.bg.packed_rgba(), p.fg.packed_rgba());
    }
    assert_eq!(ids.len(), 3);

    let c = RgbaColor::rgba(0x12_34_56, 0x80);
    assert_eq!(c.rgb_channels(), (0x12, 0x34, 0x56));
    assert_eq!(c.packed_rgba(), 0x12_34_56_80);
}

#[test]
fn keyboard_shortcuts_match_spec() {
    let plain = |k| KeyInput {
        key: k,
        ctrl: false,
        alt: false,
        meta: false,
    };
    let board = KeyContext::default();
    for (key, tab) in [
        ("1", Tab::Fleet),
        ("2", Tab::Queue),
        ("3", Tab::Events),
        ("4", Tab::Lanes),
    ] {
        assert_eq!(map_key(plain(key), board), Some(KeyAction::SwitchTab(tab)));
    }
    assert_eq!(map_key(plain("5"), board), Some(KeyAction::OpenJobs));
    assert_eq!(map_key(plain("s"), board), None);
    assert_eq!(map_key(plain("/"), board), Some(KeyAction::FocusFilter));
    assert_eq!(map_key(plain("r"), board), Some(KeyAction::Refresh));

    let lb = KeyContext {
        lightbox_open: true,
        sheet_open: true,
        ..board
    };
    assert_eq!(map_key(plain("left"), lb), Some(KeyAction::LightboxPrev));
    assert_eq!(map_key(plain("escape"), lb), Some(KeyAction::CloseLightbox));

    let typing = KeyContext {
        typing: true,
        sheet_open: true,
        ..board
    };
    assert_eq!(map_key(plain("s"), typing), None);
    assert_eq!(map_key(plain("escape"), typing), Some(KeyAction::CloseSheet));
    assert_eq!(
        map_key(plain("escape"), KeyContext { typing: true, ..board }),
        Some(KeyAction::BlurInput)
    );
    assert_eq!(serde_json::from_str::<Tab>(r#""jobs""#).unwrap(), Tab::Queue);
    assert_eq!((Tab::default(), Prefs::default().tab), (Tab::Fleet, Tab::Fleet));
}

#[test]
fn quota_and_account_helpers() {
    let now = 1_700_000_000_i64;
    let win = UsageWindow {
        label: "5h".to_owned(),
        used_pct: 40,
        resets_at: Some(u64::try_from(now + 9000).expect("pos")),
    };
    assert_eq!(window_left_pct(&win), 60);
    assert_eq!(pace_left_pct(&win, now), Some(50));
    assert_eq!(fmt_reset_in(win.resets_at, now).as_deref(), Some("resets in 2h 30m"));
    assert_eq!(quota_tone(100), Tone::Muted);
    assert_eq!(quota_tone(60), Tone::Muted);
    assert_eq!(quota_tone(50), Tone::Muted);
    assert_eq!(quota_tone(49), Tone::Muted);
    assert_eq!(quota_tone(40), Tone::Muted);
    assert_eq!(quota_tone(35), Tone::Muted);
    assert_eq!(quota_tone(20), Tone::Muted);
    assert_eq!(quota_tone(15), Tone::Muted);
    assert_eq!(quota_tone(14), Tone::Bad);
    assert_eq!(quota_tone(10), Tone::Bad);
    assert_eq!(quota_tone(0), Tone::Bad);

    let summary = AccountSummary {
        provider: "claude".to_owned(),
        active: Some("work".to_owned()),
        rotation: vec!["work".to_owned()],
        accounts: vec![
            AccountInfo {
                name: "old".to_owned(),
                state: "signed-out".to_owned(),
                runs: 0,
                ending: false,
                left_pct: None,
                max_used_pct: None,
                limited_until: None,
                windows: Vec::new(),
            },
            AccountInfo {
                name: "work".to_owned(),
                state: "ok".to_owned(),
                runs: 3,
                ending: false,
                left_pct: Some(72),
                max_used_pct: None,
                limited_until: None,
                windows: vec![win],
            },
        ],
    };
    assert!(account_is_signed_out(&summary.accounts[0]));
    let lead = provider_lead_account(&summary).expect("lead");
    assert_eq!(lead.name, "work");
    assert_eq!(account_left_pct(lead), Some(72));
}

#[test]
fn parsing_host_backup_and_ask_helpers() {
    let now = 1_700_000_000_i64;
    assert_eq!(fmt_age(950, 1000), "50s");
    assert_eq!(fmt_age(998, 1000), "just now");
    assert_eq!(fmt_cadence(5400), "1h30m");
    assert_eq!(fmt_bytes(1_500_000_000), "1.3G");
    assert_eq!(day_bucket(0), "earlier");
    assert_eq!(day_bucket(now), "2023-11-14");
    assert_eq!(parse_blockers("12, 18, 12, 5, #99", 5), vec![12, 18, 99]);
    assert_eq!(parse_labels(" feat , epic:desktop, "), vec!["feat", "epic:desktop"]);
    assert_eq!(epic_of(&["feat".to_owned(), "epic:native".to_owned()]), Some("native"));

    let ask = AskRecord {
        id: "a1".to_owned(),
        repo: "drover-ui".to_owned(),
        issue: Some(50),
        kind: "design-approval".to_owned(),
        question: "Approve?".to_owned(),
        options: vec![],
        images: vec![],
        status: "open".to_owned(),
        answer: None,
        answered_by: None,
        created_at: now,
        answered_at: None,
    };
    assert!(is_approval_ask(&ask));

    let hh = parse_host_health(
        Some(&json!({"name": "macmini", "os": "macOS"})),
        Some(&json!({"state": "streaming", "last_at": now - 30})),
    )
    .expect("host health");
    assert_eq!(hh.name, "macmini");
    assert_eq!(hh.backup.expect("bk").tone, Tone::Ok);
    assert_eq!(ops_summary("housekeep", &json!({"pruned": 3})), "housekeep: 3 pruned");
}

#[test]
fn board_lanes_and_workflow_helpers() {
    let now = 1_700_000_000_i64;
    let lane = LaneInfo {
        name: "drv-ui-50".to_owned(),
        repo: Some("drover-ui".to_owned()),
        issue: Some(50),
        role: Some("rev".to_owned()),
        state: "running".to_owned(),
        model: Some("claude".to_owned()),
        effort: Some("high".to_owned()),
        account: Some("work".to_owned()),
        since: Some(now - 120),
        exit: None,
        pr_number: Some(99),
        tok_s: Some(45),
        rss_bytes: Some(256 * 1024 * 1024),
        cpu_pct: Some(20),
        ..LaneInfo::default()
    };
    let q = sample_queue_entry(now);
    assert_eq!(classify_lane(&lane, Some(&q), false), LaneGroup::Gate);
    let grouped = group_lanes(std::slice::from_ref(&lane), std::slice::from_ref(&q), &[]);
    assert_eq!(grouped.gate.len(), 1);
    let snapshot = BoardSnapshot {
        queue: vec![q.clone()],
        ..BoardSnapshot::default()
    };
    let tags = fleet::lane_row(&snapshot, &lane, true).details;
    assert!(tags.iter().any(|t| t.label == "45 tok/s"));
    assert!(tags.iter().any(|t| t.label == "PR #99"));

    let steps = workflow_steps(&q);
    assert_eq!(steps[4].id, "review");
    assert_eq!(steps[4].state, StepState::Active);
    assert_eq!(issue_verdicts(Some(&q), &[], "drover-ui", 50).len(), 1);
}

#[test]
fn done_and_backlog_helpers() {
    let now = 1_700_000_000_i64;
    let q = sample_queue_entry(now);
    let done = recent_done_items(
        &[RecentDoneItem {
            repo: "drover-ui".to_owned(),
            issue: 49,
            title: Some("Wave 1".to_owned()),
            pr_number: Some(88),
            merge_sha: Some("abcdef123456".to_owned()),
            merged_at: now - 3600,
        }],
        None,
        &[],
        &RepoView::default(),
        "wave",
        24,
        now,
    );
    assert_eq!(done.len(), 1);

    let backlog_arr = [
        HostIssue {
            number: 50,
            title: "Already queued".to_owned(),
            body: String::new(),
            state: "open".to_owned(),
            labels: vec![],
            url: String::new(),
            created_at: now,
        },
        HostIssue {
            number: 51,
            title: "Backlog item".to_owned(),
            body: String::new(),
            state: "open".to_owned(),
            labels: vec!["feat".to_owned()],
            url: String::new(),
            created_at: now,
        },
    ];
    let bl = filter_backlog_issues(&backlog_arr, &[q], "drover-ui", "backlog");
    assert_eq!(bl.len(), 1);
    assert_eq!(bl[0].number, 51);
}

#[test]
fn events_diff_and_transcript_helpers() {
    let now = 1_700_000_000_i64;
    let ev = EventRecord {
        seq: 7,
        ts: now,
        repo: "drover-ui".to_owned(),
        issue: Some(50),
        kind: "merged".to_owned(),
        actor: "drover".to_owned(),
        data: json!({"pr_number": 99, "merge_sha": "deadbeef", "lane": "drv-ui-50"}),
    };
    assert!(event_matches_filter(&ev, EventFilter::Merges));
    assert_eq!(event_pr_number(&ev), Some(99));
    assert_eq!(event_sha(&ev), Some("deadbeef"));
    assert_eq!(event_lane_name(&ev), Some("drv-ui-50"));

    let diff = "diff --git a/a.rs b/a.rs\n@@ -1 +1 @@\n-old\n+new\n ctx\n";
    let classified = classify_diff_lines(diff);
    assert_eq!(classified[3], (DiffLineKind::Add, "+new"));
    let ds = transcript::patch(diff).summary.total;
    assert_eq!((ds.files, ds.additions, ds.deletions), (1, 1, 1));

    let kinds = |tail| transcript::parse(tail, true).iter().map(|b| b.kind).collect::<Vec<_>>();
    assert_eq!(kinds("```foo``` is a flag\n[tool] ls (completed)"), ["text", "tool"]);
    assert_eq!(
        kinds("# Plan\n[tool] cargo test (completed)\n```\nlet x = 1;\n```\nok"),
        ["heading", "tool", "code", "text"]
    );
}

#[test]
fn jobs_timing_ratchet_and_grouping_helpers() {
    let now = 1_700_000_000_i64;
    let job = JobInfo {
        repo: "drover-ui".to_owned(),
        job: "perf".to_owned(),
        kind: "ratchet".to_owned(),
        ratchet: true,
        builtin: false,
        enabled: true,
        repo_paused: false,
        interval_secs: 3600,
        status: "ok".to_owned(),
        last_run_at: Some(now - 600),
        next_run_at: Some(now + 3000),
        due: Some(false),
        active_lane: None,
        summary: None,
        error: None,
        open_issue: Some(json!({"number": 60, "title": "Perf drift"})),
        metrics: vec![JobMetric {
            name: "status-ms".to_owned(),
            unit: "ms".to_owned(),
            better: "lower".to_owned(),
            value: Some(json!(14)),
            prev_value: Some(json!(20)),
            slipped: false,
            ..JobMetric::default()
        }],
        ..JobInfo::default()
    };
    let eff = effective_job_status(&job, &[], &HashSet::new());
    assert_eq!(eff.status, "ok");
    assert!(!job_timing(&job, now, false).due);
    assert_eq!(job_open_issue(&job).expect("oi").number, 60);
    assert_eq!(metric_trend(&job.metrics[0]).tone, Tone::Ok);

    let repo_status: RepoStatus = serde_json::from_value(json!({
        "name": "drover-ui", "paused": false, "integration": "staging", "queued": 1
    }))
    .expect("repo status");
    let jobs = [job];
    let (act_g, _) = group_jobs_by_repo(&jobs, &[repo_status], &[], &HashSet::new(), now);
    assert_eq!(act_g.len(), 1);
    assert_eq!(job_events_for(&[], "drover-ui", "perf").len(), 0);
}

#[test]
fn setup_readiness_normalization_helper() {
    let now = 1_700_000_000_i64;
    let fleet_issue: FleetIssue = serde_json::from_value(json!({
        "repo": "drover-ui", "number": 53, "title": "Setup", "state": "open"
    }))
    .expect("fleet issue");
    let setup = normalize_setup(
        Some(&SetupSnapshot {
            repos: vec![RepoSetupSnapshot {
                repo: "drover-ui".to_owned(),
                scanned_at: Some(now),
                gaps: vec![SetupGap {
                    id: "g1".to_owned(),
                    gap: "missing clippy".to_owned(),
                    fix: "add clippy.toml".to_owned(),
                    feature: "lint".to_owned(),
                    scope: "repo".to_owned(),
                    required: true,
                    status: Some("open".to_owned()),
                    tool: None,
                    issue: Some(json!(53)),
                    issue_repo: None,
                    issue_url: None,
                }],
            }],
        }),
        &[fleet_issue],
    );
    assert_eq!(setup.total, 1);
    assert_eq!(setup.required, 1);
    assert_eq!(setup.groups[0].2[0].linked_issue, Some(("drover-ui".to_owned(), 53)));
}

#[test]
fn controller_state_and_lightbox_navigation() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.select_tab(Tab::Events);
    assert_eq!(ui.prefs.tab, Tab::Events);

    ui.snooze_ask("a1", 1000);
    assert!(ui.is_ask_snoozed("a1", 1500));
    assert!(!ui.is_ask_snoozed("a1", 2000));
    ui.unsnooze_all();
    assert!(!ui.is_ask_snoozed("a1", 1500));

    let mut lb = LightboxState {
        ask_id: "a1".to_owned(),
        images: vec!["one.png".to_owned(), "two.png".to_owned()],
        index: 0,
        loaded: HashMap::new(),
        loading: false,
        error: None,
    };
    lb.step(-1);
    assert_eq!(lb.current_image(), Some("two.png"));
    lb.step(1);
    assert_eq!(lb.current_image(), Some("one.png"));
}

pub(super) fn mock_board_routes() -> Router {
    Router::new()
        .route(
            "/api/v1/status",
            get(|| async {
                axum::Json(json!({
                    "repos": [{"name": "drover-ui", "paused": false, "integration": "staging", "queued": 1, "in_flight": 1}],
                    "heavy": {"active": 1, "max": 2, "holders": [{"repo": "drover-ui", "lane": "drv-ui-50", "role": "impl"}]},
                    "accounts": [{"provider": "claude", "active": "work", "accounts": [{"name": "work", "state": "ok", "left_pct": 80, "windows": [{"label": "5h", "used_pct": 20}]}]}],
                    "host": {"name": "macmini"},
                    "backup": {"state": "streaming"}
                }))
            }),
        )
        .route("/api/v1/stats", get(|| async { axum::Json(json!({"merged_7d": 5, "merged_daily": [0, 1, 1, 0, 1, 1, 1], "done_today": 1})) }))
        .route(
            "/api/v1/queue",
            get(|| async { axum::Json(json!([{"repo": "drover-ui", "issue": 50, "title": "Desktop", "stage": "impl"}])) })
                .post(|| async { axum::Json(json!({"repo": "drover-ui", "issue": 51, "stage": "queued"})) }),
        )
        .route("/api/v1/queue/{repo}/reorder", post(|| async { StatusCode::OK }))
        .route("/api/v1/queue/{repo}/{issue}/park", post(|| async { StatusCode::OK }))
        .route("/api/v1/queue/{repo}/{issue}/blockers", post(|| async { StatusCode::OK }))
        .route("/api/v1/queue/{repo}/{issue}", delete(|| async { StatusCode::OK }))
        .route("/api/v1/lanes", get(|| async { axum::Json(json!([{"name": "drv-ui-50", "repo": "drover-ui", "issue": 50, "state": "running"}])) }))
        .route("/api/v1/lanes/{name}/tail", get(|Path(name): Path<String>| async move { axum::Json(json!({"name": name, "tail": "[tool] cargo test (completed)\nall green"})) }))
        .route("/api/v1/lanes/{name}/stop", post(|| async { axum::Json(json!({"ok": true})) }))
        .route("/api/v1/lanes/{name}/kill", post(|| async { axum::Json(json!({"ok": true})) }))
        .route("/api/v1/asks", get(|| async { axum::Json(json!([{"id": "ask-1", "repo": "drover-ui", "issue": 50, "kind": "design-approval", "question": "Ship?", "status": "open", "images": ["mock.png"]}])) }))
        .route("/api/v1/asks/{id}/answer", post(|Path(id): Path<String>| async move { axum::Json(json!({"id": id, "repo": "drover-ui", "status": "answered", "answer": "Approve"})) }))
        .route("/api/v1/pets/fox/sheet", get(|| async { b"\x89PNG fox".to_vec() }))
        .route("/api/v1/asks/{id}/images/{name}", get(|| async { ([("content-type", "image/png")], b"\x89PNG\r\n\x1a\n".to_vec()) }))
}

pub(super) fn mock_ops_routes() -> Router {
    Router::new()
        .route("/api/v1/events", get(|| async { axum::Json(json!([{"seq": 10, "ts": 1_700_000_000, "repo": "drover-ui", "issue": 50, "kind": "pr-opened", "data": {"pr_number": 99}}])) }))
        .route("/api/v1/stream", get(|| async { ([("content-type", "text/event-stream")], ": keepalive\n\n").into_response() }))
        .route("/api/v1/issues", get(|| async { axum::Json(json!([{"repo": "drover-ui", "number": 50, "title": "Desktop", "state": "open"}])) }))
        .route(
            "/api/v1/repos/{repo}/issues",
            get(|| async { axum::Json(json!([{"number": 51, "title": "Backlog item", "state": "open"}])) })
                .post(|| async { axum::Json(json!({"number": 52, "title": "Created", "state": "open"})) }),
        )
        .route("/api/v1/repos/{repo}/prs", get(|| async { axum::Json(json!([{"number": 99, "title": "PR 99", "state": "open", "head": "feat", "base": "staging"}])) }))
        .route("/api/v1/repos/{repo}/prs/{number}/diff", get(|| async { axum::Json(json!({"diff": "diff --git a/x b/x\n+hello\n"})) }))
        .route("/api/v1/repos/{repo}/pause", post(|Path(repo): Path<String>| async move { axum::Json(json!({"name": repo, "paused": true})) }))
        .route("/api/v1/setup", get(|| async { axum::Json(json!({"repos": [{"repo": "drover-ui", "gaps": []}]})) }))
        .route("/api/v1/jobs", get(|| async { axum::Json(json!({"jobs": [{"repo": "drover-ui", "job": "perf", "enabled": true, "interval_secs": 3600, "status": "ok"}]})) }))
        .route("/api/v1/jobs/{repo}/{job}/run", post(|| async { axum::Json(json!({"started": true})) }))
        .route("/api/v1/ops/housekeep", post(|| async { axum::Json(json!({"pruned": 2})) }))
        .route("/api/v1/drive", post(|| async { axum::Json(json!([{"repo": "drover-ui", "actions": ["spawn"]}])) }))
}

static MOCK_SERVER_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

pub(super) struct TestRuntime {
    rt: tokio::runtime::Runtime,
    _slot: tokio::sync::SemaphorePermit<'static>,
}

impl std::ops::Deref for TestRuntime {
    type Target = tokio::runtime::Runtime;

    fn deref(&self) -> &Self::Target {
        &self.rt
    }
}

pub(super) fn test_rt() -> TestRuntime {
    let waiter = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("slot waiter");
    let slot = waiter.block_on(MOCK_SERVER_SLOTS.acquire()).expect("mock-server slot");
    TestRuntime {
        rt: tokio::runtime::Runtime::new().expect("rt"),
        _slot: slot,
    }
}

async fn start_mock_drover_server() -> String {
    let app = mock_board_routes().merge(mock_ops_routes());
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        drop(axum::serve(listener, app).await);
    });
    format!("http://{addr}")
}

async fn wait_for_initial_snapshot(rx: &mut UnboundedReceiver<SessionEvent>) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::BoardUpdated(st) = msg.event
                && st.snapshot.jobs.as_deref().is_some_and(|j| j.len() == 1)
                && st.snapshot.queue.len() == 1
            {
                return;
            }
        }
        panic!("backend channel closed before initial snapshot");
    })
    .await
    .expect("timed out waiting for initial snapshot with queue & jobs");
}

async fn verify_command_responses(rx: &mut UnboundedReceiver<SessionEvent>) {
    let mut seen = [false; 9];
    tokio::time::timeout(Duration::from_secs(15), async {
        while !seen.iter().all(|v| *v) {
            match rx.recv().await.map(|m| m.event) {
                Some(BackendEvent::LaneTailLoaded { result: Ok(t), .. }) => seen[0] = t.contains("cargo test"),
                Some(BackendEvent::BacklogLoaded { result: Ok(list), .. }) => seen[1] = list.len() == 1,
                Some(BackendEvent::EventPrLoaded {
                    result: Ok(Some(pr)), ..
                }) => seen[2] = pr.number == 99,
                Some(BackendEvent::EventDiffLoaded { result: Ok(d), .. }) => seen[3] = d.contains("+hello"),
                Some(BackendEvent::AskImageLoaded { result: Ok(b), .. }) => seen[4] = b.starts_with(b"\x89PNG"),
                Some(BackendEvent::MutationFinished {
                    mutation: Mutation::FleetOp(_),
                    tone: Tone::Ok,
                    ..
                }) => seen[5] = true,
                Some(BackendEvent::JobRunFinished { tone: Tone::Ok, .. }) => seen[6] = true,
                Some(BackendEvent::PetSheetLoaded { sheet, result }) if sheet.contains("fox") => {
                    seen[7] = result.is_ok_and(|bytes| bytes.ends_with(b"fox"));
                }
                Some(BackendEvent::PetSheetLoaded { result, .. }) => seen[8] = result.is_err(),
                Some(_) => {}
                None => break,
            }
        }
    })
    .await
    .expect("timed out waiting for command responses");
    assert_eq!(seen, [true; 9], "missing command responses: {seen:?}");
}

#[test]
fn desktop_backend_roundtrips_snapshot_and_commands_against_mock_server() {
    let rt = test_rt();
    let base_url = rt.block_on(start_mock_drover_server());
    let cache_path = unique_temp_path("cache.json");

    let backend =
        DesktopBackend::connect(ClientConfig::new(&base_url), Some(cache_path.clone()), 24).expect("connect backend");
    let mut rx = backend.take_event_receiver().expect("rx");

    rt.block_on(async {
        wait_for_initial_snapshot(&mut rx).await;
        backend.load_lane_tail(1, "drv-ui-50".to_owned(), 140);
        backend.load_backlog(2, "drover-ui".to_owned());
        backend.load_event_pr(3, 10, "drover-ui".to_owned(), 99);
        backend.load_event_diff(3, 10, "drover-ui".to_owned(), 99);
        backend.load_ask_image(1, "ask-1".to_owned(), "mock.png".to_owned());
        for sheet in ["fox", "lost"] {
            backend.load_pet_sheet(format!("/api/v1/pets/{sheet}/sheet?v=1"));
        }
        backend.run_fleet_op("housekeep".to_owned(), "housekeep".to_owned(), None);
        backend.run_job("drover-ui".to_owned(), "perf".to_owned());
        backend.answer_ask("ask-1".to_owned(), "Approve".to_owned(), "desktop".to_owned());
        backend.create_issue(
            "drover-ui".to_owned(),
            IssueCreateRequest {
                title: "Created".to_owned(),
                body: String::new(),
                labels: vec![],
                enqueue: false,
                actor: Some("desktop".to_owned()),
            },
            None,
        );
        verify_command_responses(&mut rx).await;
    });

    drop(std::fs::remove_file(&cache_path));
}

#[test]
fn events_exhausted_clears_on_repo_filter_change_and_reconnect() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.select_repo("quiet-repo");
    assert!(ui.begin_load_older_events(100));
    ui.handle_older_events_loaded(Some("quiet-repo"), 50, true, false, Ok(Vec::new()));
    assert!(!ui.events_exhausted);
    assert!(ui.is_loading_older_events());

    ui.handle_older_events_loaded(Some("quiet-repo"), 100, true, false, Ok(Vec::new()));
    assert!(ui.events_exhausted);
    assert!(!ui.is_loading_older_events());

    ui.clear_repo_filter();
    assert!(!ui.events_exhausted);

    ui.select_repo("repo-a");
    assert!(ui.begin_load_older_events(80));
    ui.handle_older_events_loaded(Some("repo-a"), 80, true, false, Ok(Vec::new()));
    assert!(ui.events_exhausted);

    ui.select_repo("repo-b");
    assert!(!ui.events_exhausted);
    assert!(ui.begin_load_older_events(60));
    ui.handle_older_events_loaded(Some("repo-a"), 60, true, false, Ok(Vec::new()));
    assert!(!ui.events_exhausted);
    assert!(ui.is_loading_older_events());

    ui.handle_older_events_loaded(Some("repo-b"), 60, true, false, Ok(Vec::new()));
    assert!(ui.events_exhausted);
    ui.on_reconnect(2);
    assert!(!ui.events_exhausted);
    assert!(!ui.is_loading_older_events());
    assert_eq!(ui.session_id, 2);
}

#[test]
fn ask_draft_survives_failed_answer_and_clears_on_success() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.ask_drafts
        .insert("ask-1".to_owned(), "keep spacing tight".to_owned());
    ui.ask_feedback_open.insert("ask-1".to_owned());

    assert!(ui.begin_ask_answer("ask-1"));
    assert!(!ui.begin_ask_answer("ask-1"));
    assert_eq!(
        ui.ask_drafts.get("ask-1").map(String::as_str),
        Some("keep spacing tight")
    );

    assert!(!ui.finish_ask_answer("ask-1", Err("answer failed: timeout".to_owned())));
    assert_eq!(
        ui.ask_drafts.get("ask-1").map(String::as_str),
        Some("keep spacing tight")
    );
    assert!(ui.ask_feedback_open.contains("ask-1"));
    assert_eq!(ui.toast.current().map(|t| t.tone), Some(Tone::Bad));

    assert!(ui.begin_ask_answer("ask-1"));
    assert!(ui.finish_ask_answer("ask-1", Ok(())));
    assert!(!ui.ask_drafts.contains_key("ask-1"));
    assert!(!ui.ask_feedback_open.contains("ask-1"));
    assert_eq!(ui.toast.current().map(|t| t.tone), Some(Tone::Ok));
}

#[test]
fn a_failed_answer_shows_inside_the_open_requests_sheet() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let shown = |ui: &UiState, place| ui.toast_at(place).map(|t| (t.text.clone(), t.tone));
    ui.open_sheet(ActiveSheet::Requests);
    assert!(ui.begin_ask_answer("ask-1"));
    assert!(!ui.finish_ask_answer("ask-1", Err("answer failed: timeout".to_owned())));
    let failure = Some(("answer failed: timeout".to_owned(), Tone::Bad));
    assert_eq!(shown(&ui, ToastPlace::Sheet), failure);
    assert_eq!(shown(&ui, ToastPlace::Board), None);
    ui.close_sheet();
    assert_eq!(shown(&ui, ToastPlace::Sheet), None);
    assert_eq!(shown(&ui, ToastPlace::Board), failure);
}

#[test]
fn stale_mutation_feedback_does_not_close_later_sheet() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.open_issue_sheet_for("drover-ui", 50);
    let issue_sheet_id = ui.current_sheet_id();
    assert!(issue_sheet_id.is_some());

    ui.open_new_issue_sheet();
    let new_issue_sheet_id = ui.current_sheet_id();
    assert_ne!(issue_sheet_id, new_issue_sheet_id);
    if let Some(ActiveSheet::NewIssue(form)) = &mut ui.sheet {
        form.title = "Draft in progress".to_owned();
    }

    assert!(!ui.apply_mutation_feedback("parked drover-ui#50", Tone::Ok, issue_sheet_id));
    match &ui.sheet {
        Some(ActiveSheet::NewIssue(form)) => assert_eq!(form.title, "Draft in progress"),
        other => panic!("expected NewIssue sheet to remain open, got {other:?}"),
    }

    assert!(ui.apply_mutation_feedback("created drover-ui#99", Tone::Ok, new_issue_sheet_id));
    assert!(ui.sheet.is_none());
}

#[test]
fn lightbox_ignores_stale_image_error_and_spinner_clear_for_non_current_image() {
    let mut lb = LightboxState {
        ask_id: "a1".to_owned(),
        images: vec!["one.png".to_owned(), "two.png".to_owned()],
        index: 0,
        loaded: HashMap::new(),
        loading: true,
        error: None,
    };

    lb.step(1);
    lb.loading = true;
    lb.error = None;
    assert_eq!(lb.current_image(), Some("two.png"));

    lb.on_image_loaded("a1", "one.png", Err("404".to_owned()));
    assert!(lb.loading);
    assert!(lb.error.is_none());

    lb.on_image_loaded("a1", "one.png", Ok(vec![1, 2, 3]));
    assert_eq!(lb.loaded.get("one.png").map(Vec::as_slice), Some([1, 2, 3].as_slice()));
    assert!(lb.loading);
    assert!(lb.error.is_none());

    lb.on_image_loaded("a1", "two.png", Err("500".to_owned()));
    assert!(!lb.loading);
    assert_eq!(lb.error.as_deref(), Some("500"));

    lb.loading = true;
    lb.on_image_loaded("a1", "two.png", Ok(vec![4, 5, 6]));
    assert!(!lb.loading);
    assert!(lb.error.is_none());
    assert_eq!(lb.loaded.get("two.png").map(Vec::as_slice), Some([4, 5, 6].as_slice()));
}

async fn serve_router(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        drop(axum::serve(listener, app).await);
    });
    format!("http://{addr}")
}

fn with_empty_meta_routes(app: Router, keepalive_stream: bool) -> Router {
    let app = app
        .route("/api/v1/stats", get(|| async { axum::Json(json!({})) }))
        .route("/api/v1/issues", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/setup", get(|| async { axum::Json(json!({"repos": []})) }))
        .route("/api/v1/jobs", get(|| async { axum::Json(json!({"jobs": []})) }));
    if keepalive_stream {
        app.route(
            "/api/v1/stream",
            get(|| async { ([("content-type", "text/event-stream")], ": keepalive\n\n").into_response() }),
        )
    } else {
        app
    }
}

pub(super) async fn wait_for_session_board<F>(
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &UiState,
    mut pred: F,
    label: &str,
) -> drover_client::BoardState
where
    F: FnMut(&drover_client::BoardState) -> bool,
{
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if !ui.accepts_session(msg.session_id) {
                continue;
            }
            if let BackendEvent::BoardUpdated(st) = msg.event
                && pred(&st)
            {
                return *st;
            }
        }
        panic!("channel closed before {label}");
    })
    .await
    .expect(label)
}

async fn wait_for_post_release_server_b(rx: &mut UnboundedReceiver<SessionEvent>, ui: &UiState) {
    let mut saw_b = false;
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if !ui.accepts_session(msg.session_id) {
                continue;
            }
            match msg.event {
                BackendEvent::BoardUpdated(st) => {
                    assert_ne!(st.snapshot.queue.first().map(|q| q.issue), Some(101));
                    assert_ne!(st.snapshot.lanes.first().map(|l| l.name.as_str()), Some("lane-a"));
                    assert_ne!(st.snapshot.asks.first().map(|a| a.id.as_str()), Some("ask-a"));
                    if st.snapshot.queue.first().map(|q| q.issue) == Some(202) {
                        saw_b = true;
                    }
                }
                BackendEvent::RefreshDone if saw_b => return,
                _ => {}
            }
        }
        panic!("channel closed before post-release Server B RefreshDone");
    })
    .await
    .expect("post-release Server B RefreshDone");
}

async fn start_done_window_sse_server(stream_entered: Arc<Notify>, send_tick: Arc<Notify>) -> String {
    let tick_seq = Arc::new(AtomicU64::new(100));
    let status_seq = Arc::clone(&tick_seq);
    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(move || {
                    let seq = Arc::clone(&status_seq);
                    async move {
                        let now = seq.fetch_add(1, Ordering::SeqCst);
                        axum::Json(json!({"now": now, "repos": [{"name": "drover-ui", "paused": false}]}))
                    }
                }),
            )
            .route(
                "/api/v1/queue",
                get(|Query(q): Query<HashMap<String, String>>| async move {
                    let hours: u64 = q.get("done_hours").and_then(|v| v.parse().ok()).unwrap_or(24);
                    let recent = if hours >= 168 {
                        json!([
                            {"repo": "drover-ui", "issue": 1, "merged_at": 200},
                            {"repo": "drover-ui", "issue": 2, "merged_at": 150}
                        ])
                    } else {
                        json!([{"repo": "drover-ui", "issue": 1, "merged_at": 200}])
                    };
                    axum::Json(json!({"items": [], "recent_done": recent, "done_hours": hours}))
                }),
            )
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .route(
                "/api/v1/stream",
                get(move || {
                    let entered = Arc::clone(&stream_entered);
                    let tick = Arc::clone(&send_tick);
                    async move {
                        entered.notify_one();
                        tick.notified().await;
                        (
                            [("content-type", "text/event-stream")],
                            "id: 7\nevent: update\ndata: tick\n\n",
                        )
                            .into_response()
                    }
                }),
            ),
        false,
    );
    serve_router(app).await
}

#[test]
fn done_window_persists_across_live_sse_updates() {
    let rt = test_rt();
    let stream_entered = Arc::new(Notify::new());
    let send_tick = Arc::new(Notify::new());
    let base_url = rt.block_on(start_done_window_sse_server(
        Arc::clone(&stream_entered),
        Arc::clone(&send_tick),
    ));

    let backend = DesktopBackend::connect(ClientConfig::new(&base_url), None, 24).expect("connect");
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.session_id = backend.session_id();
    let mut rx = backend.take_event_receiver().expect("rx");

    rt.block_on(async {
        let _ = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.done_hours == 24 && st.snapshot.recent_done.len() == 1,
            "initial 24h snapshot",
        )
        .await;
        tokio::time::timeout(Duration::from_secs(15), stream_entered.notified())
            .await
            .expect("SSE stream connected");

        backend.set_done_hours(168);
        let fetched_7d = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.done_hours == 168 && st.snapshot.recent_done.len() == 2,
            "7d snapshot",
        )
        .await
        .snapshot
        .fetched_at;

        send_tick.notify_one();
        let after_sse = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.fetched_at > fetched_7d && st.last_event_id.as_deref() == Some("7"),
            "post-SSE snapshot",
        )
        .await;
        assert_eq!(after_sse.snapshot.done_hours, 168);
        assert_eq!(after_sse.snapshot.recent_done.len(), 2);
    });
}

async fn start_tagged_server(
    issue: u64,
    lane: &'static str,
    ask_id: &'static str,
    gate: Option<(Arc<Notify>, Arc<Notify>)>,
) -> String {
    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(|| async { axum::Json(json!({"now": 500, "repos": [{"name": "r", "paused": false}]})) }),
            )
            .route(
                "/api/v1/queue",
                get(move || {
                    let gate = gate.clone();
                    async move {
                        if let Some((entered, release)) = gate {
                            entered.notify_one();
                            release.notified().await;
                        }
                        axum::Json(json!([{"repo": "r", "issue": issue, "stage": "impl"}]))
                    }
                }),
            )
            .route(
                "/api/v1/lanes",
                get(move || async move { axum::Json(json!([{"name": lane, "repo": "r", "state": "running"}])) }),
            )
            .route(
                "/api/v1/asks",
                get(move || async move {
                    axum::Json(json!([{"id": ask_id, "repo": "r", "question": "q", "status": "open"}]))
                }),
            )
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) })),
        true,
    );
    serve_router(app).await
}

#[test]
fn reconnect_drops_in_flight_and_buffered_events_from_previous_server() {
    let rt = test_rt();
    let entered_a = Arc::new(Notify::new());
    let release_a = Arc::new(Notify::new());
    let url_a = rt.block_on(start_tagged_server(
        101,
        "lane-a",
        "ask-a",
        Some((Arc::clone(&entered_a), Arc::clone(&release_a))),
    ));
    let url_b = rt.block_on(start_tagged_server(202, "lane-b", "ask-b", None));

    let backend = DesktopBackend::connect(ClientConfig::new(&url_a), None, 24).expect("connect A");
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.session_id = backend.session_id();
    let mut rx = backend.take_event_receiver().expect("rx");

    rt.block_on(async {
        backend.refresh();
        tokio::time::timeout(Duration::from_secs(15), entered_a.notified())
            .await
            .expect("server A request in flight");

        let next_session = backend.reconnect(ClientConfig::new(&url_b)).expect("reconnect B");
        assert!(next_session > ui.session_id);
        ui.on_reconnect(next_session);
        assert!(!ui.accepts_session(1));
        assert!(ui.accepts_session(next_session));

        let b_state = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.queue.first().map(|q| q.issue) == Some(202),
            "server B snapshot",
        )
        .await;
        assert_eq!(b_state.snapshot.lanes.first().map(|l| l.name.as_str()), Some("lane-b"));
        assert_eq!(b_state.snapshot.asks.first().map(|a| a.id.as_str()), Some("ask-b"));

        release_a.notify_waiters();
        backend.refresh();
        wait_for_post_release_server_b(&mut rx, &ui).await;
    });
}

#[test]
fn disabled_job_run_refuses_live_lane_and_duplicate_optimistic_run() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let job = JobInfo {
        repo: "drover-ui".to_owned(),
        job: "perf".to_owned(),
        kind: "ratchet".to_owned(),
        ratchet: true,
        builtin: false,
        enabled: true,
        repo_paused: false,
        interval_secs: 3600,
        status: "running".to_owned(),
        last_run_at: None,
        next_run_at: None,
        due: None,
        active_lane: Some("drv-drover-ui-job-perf".to_owned()),
        summary: None,
        error: None,
        open_issue: None,
        metrics: Vec::new(),
        ..JobInfo::default()
    };
    ui.board.snapshot.jobs = Some(vec![job]);
    ui.board.snapshot.lanes = vec![LaneInfo {
        name: "drv-drover-ui-job-perf".to_owned(),
        repo: Some("drover-ui".to_owned()),
        state: "running".to_owned(),
        exit: None,
        ..LaneInfo::default()
    }];

    assert!(ui.job_running.is_empty());
    assert!(ui.is_job_running("drover-ui", "perf"));
    assert!(!ui.begin_job_run("drover-ui", "perf"));
    assert!(ui.job_running.is_empty());

    ui.board.snapshot.lanes[0].exit = Some(0);
    assert!(!ui.is_job_running("drover-ui", "perf"));
    assert!(ui.begin_job_run("drover-ui", "perf"));
    assert!(!ui.begin_job_run("drover-ui", "perf"));
}

fn mk_test_account(name: &str, state: &str, left: Option<u32>) -> AccountInfo {
    AccountInfo {
        name: name.to_owned(),
        state: state.to_owned(),
        runs: 1,
        ending: false,
        left_pct: left,
        max_used_pct: None,
        limited_until: None,
        windows: Vec::new(),
    }
}

#[test]
fn account_is_signed_out_handles_logged_in_and_timeout_correctly() {
    for state in "logged_in|logged-in|signed_in|timeout|timed_out|rate_limited|ok|".split('|') {
        assert!(
            !account_is_signed_out(&mk_test_account("a", state, Some(80))),
            "state {state:?}"
        );
    }
    let signed_out_cases = "signed-out|signed_out|signed out|signedout|logged-out|logged_out|logged out|loggedout|unauthorized|unauthenticated";
    for state in signed_out_cases.split('|') {
        assert!(
            account_is_signed_out(&mk_test_account("b", state, None)),
            "state {state:?}"
        );
    }

    let summary = AccountSummary {
        provider: "claude".to_owned(),
        active: Some("primary".to_owned()),
        rotation: vec!["primary".to_owned(), "backup".to_owned()],
        accounts: vec![
            mk_test_account("primary", "logged_in", Some(75)),
            mk_test_account("backup", "timeout", Some(90)),
            mk_test_account("stale", "logged_out", Some(99)),
        ],
    };
    assert_eq!(
        provider_lead_account(&summary).map(|a| a.name.as_str()),
        Some("primary")
    );

    let timeout_only = AccountSummary {
        provider: "codex".to_owned(),
        active: None,
        rotation: vec!["t1".to_owned()],
        accounts: vec![
            mk_test_account("t1", "timeout", Some(60)),
            mk_test_account("s1", "signed_out", Some(100)),
        ],
    };
    assert_eq!(
        provider_lead_account(&timeout_only).map(|a| a.name.as_str()),
        Some("t1")
    );
}

#[test]
fn pr_diff_classifier_is_hunk_aware_for_plusplus_and_minusminus() {
    let diff = concat!(
        "diff --git a/query.sql b/query.sql\n",
        "index 1111111..2222222 100644\n",
        "--- a/query.sql\n",
        "+++ b/query.sql\n",
        "@@ -1,4 +1,5 @@\n",
        "--- old sql comment\n",
        "----\n",
        "---\n",
        "+++i;\n",
        "++++\n",
        "+++\n",
        " SELECT 1;\n",
    );
    let rows = classify_diff_lines(diff);
    assert_eq!(rows[0].0, DiffLineKind::File);
    assert_eq!(rows[1].0, DiffLineKind::Meta);
    assert_eq!(rows[2].0, DiffLineKind::Meta);
    assert_eq!(rows[3].0, DiffLineKind::Meta);
    assert_eq!(rows[4].0, DiffLineKind::Hunk);
    assert_eq!(rows[5], (DiffLineKind::Del, "--- old sql comment"));
    assert_eq!(rows[6], (DiffLineKind::Del, "----"));
    assert_eq!(rows[7], (DiffLineKind::Del, "---"));
    assert_eq!(rows[8], (DiffLineKind::Add, "+++i;"));
    assert_eq!(rows[9], (DiffLineKind::Add, "++++"));
    assert_eq!(rows[10], (DiffLineKind::Add, "+++"));
    assert_eq!(rows[11], (DiffLineKind::Context, " SELECT 1;"));

    let stats = transcript::patch(diff).summary.total;
    assert_eq!((stats.files, stats.additions, stats.deletions), (1, 3, 3));
}

#[test]
fn active_input_clears_when_switching_or_closing_sheets_and_tabs() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);

    ui.open_issue_sheet_for("drover-ui", 50);
    ui.active_input = Some(InputTarget::IssueBlockers);
    ui.select_repo("drover-ui");
    ui.close_sheet();
    assert_eq!(ui.active_input, None);

    ui.open_settings_sheet();
    ui.active_input = Some(InputTarget::SettingsUrl);
    ui.open_sheet(ActiveSheet::Limits {
        signed_out_expanded: HashSet::new(),
    });
    assert_eq!(ui.active_input, None);

    ui.open_settings_sheet();
    ui.active_input = Some(InputTarget::SettingsToken);
    ui.open_sheet(ActiveSheet::Setup {
        filter: SetupFilter::All,
        busy: false,
    });
    assert_eq!(ui.active_input, None);

    ui.open_sheet(ActiveSheet::Backlog(BacklogSheetState {
        spike: false,
        repo: "drover-ui".to_owned(),
        search: "perf".to_owned(),
        loading: false,
        error: None,
        issues: Vec::new(),
        enqueuing: HashSet::new(),
        queued_now: HashSet::new(),
    }));
    ui.active_input = Some(InputTarget::BacklogSearch);
    ui.open_host_issue_sheet("drover-ui", &sample_host_issue(51, "Perf"));
    assert_eq!(ui.active_input, None);

    ui.close_sheet();
    ui.active_input = Some(InputTarget::Search);
    ui.select_tab(Tab::Events);
    assert_eq!(ui.active_input, None);

    ui.select_tab(Tab::Queue);
    ui.active_input = Some(InputTarget::Search);
    ui.open_sheet(ActiveSheet::Fleets);
    assert_eq!(ui.active_input, None);

    ui.open_issue_sheet_for("drover-ui", 50);
    if let Some(ActiveSheet::Issue(s)) = &mut ui.sheet {
        s.blockers_open = false;
    }
    ui.active_input = Some(InputTarget::IssueBlockers);
    ui.prune_stale_input();
    assert_eq!(ui.active_input, None);
}

async fn start_2000_events_server() -> String {
    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(|| async { axum::Json(json!({"now": 500, "repos": [{"name": "r", "paused": false}]})) }),
            )
            .route("/api/v1/queue", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route(
                "/api/v1/events",
                get(|Query(q): Query<HashMap<String, String>>| async move {
                    let before: Option<i64> = q.get("before_seq").and_then(|v| v.parse().ok());
                    let rows: Vec<serde_json::Value> = match before {
                        None => (101..=2100_i64)
                            .rev()
                            .map(|seq| json!({"seq": seq, "ts": seq, "repo": "r", "kind": "tick"}))
                            .collect(),
                        Some(b) if b > 50 => (51..b)
                            .rev()
                            .map(|seq| json!({"seq": seq, "ts": seq, "repo": "r", "kind": "tick"}))
                            .collect(),
                        Some(_) => Vec::new(),
                    };
                    axum::Json(serde_json::Value::Array(rows))
                }),
            ),
        true,
    );
    serve_router(app).await
}

pub(super) async fn wait_for_older_events_page(
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    label: &str,
) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if !ui.accepts_session(msg.session_id) {
                continue;
            }
            match msg.event {
                BackendEvent::BoardUpdated(st) => ui.apply_board_update(*st),
                BackendEvent::OlderEventsLoaded(resp) => {
                    ui.apply_older_events_response(resp);
                    return;
                }
                _ => {}
            }
        }
        panic!("channel closed before {label}");
    })
    .await
    .expect(label);
}

#[test]
fn load_older_events_works_at_2000_event_cap_and_exhausts_when_empty() {
    let rt = test_rt();
    let base_url = rt.block_on(start_2000_events_server());
    let backend = DesktopBackend::connect(ClientConfig::new(&base_url), None, 24).expect("connect");
    let mut rx = backend.take_event_receiver().expect("rx");
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.session_id = backend.session_id();

    rt.block_on(async {
        ui.board = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.events.len() == 2_000,
            "initial 2,000 events snapshot",
        )
        .await;
        assert_eq!(ui.board.snapshot.events.last().map(|e| e.seq), Some(101));

        assert!(ui.begin_load_older_events(101));
        backend.load_older_events(
            EventScope::default(),
            101,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.events_fallback_limit,
        );
        wait_for_older_events_page(&mut rx, &mut ui, "older page at 2,000 cap").await;
        assert_eq!(ui.board.snapshot.events.len(), 2_050);
        assert_eq!(ui.board.snapshot.events.last().map(|e| e.seq), Some(51));
        assert!(!ui.events_exhausted);

        assert!(ui.begin_load_older_events(51));
        backend.load_older_events(
            EventScope::default(),
            51,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.events_fallback_limit,
        );
        wait_for_older_events_page(&mut rx, &mut ui, "exhausted page").await;
        assert!(ui.events_exhausted);
    });
}

pub(super) fn connect_test_backend(base_url: &str) -> (DesktopBackend, UnboundedReceiver<SessionEvent>, UiState) {
    let backend = DesktopBackend::connect(ClientConfig::new(base_url), None, 24).expect("connect");
    let rx = backend.take_event_receiver().expect("rx");
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.session_id = backend.session_id();
    (backend, rx, ui)
}

fn park_race_stream_route(stream_entered: Arc<Notify>, send_tick: Arc<Notify>) -> Router {
    let stream_calls = Arc::new(AtomicU64::new(0));
    Router::new().route(
        "/api/v1/stream",
        get(move || {
            let calls = Arc::clone(&stream_calls);
            let entered = Arc::clone(&stream_entered);
            let tick = Arc::clone(&send_tick);
            async move {
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    entered.notify_one();
                    tick.notified().await;
                    (
                        [("content-type", "text/event-stream")],
                        "id: 1\nevent: update\ndata: tick\n\n",
                    )
                        .into_response()
                } else {
                    std::future::pending::<()>().await;
                    ([("content-type", "text/event-stream")], "").into_response()
                }
            }
        }),
    )
}

async fn start_park_race_server(
    stream_entered: Arc<Notify>,
    send_tick: Arc<Notify>,
    live_queue_entered: Arc<Notify>,
    release_live_queue: Arc<Notify>,
) -> String {
    let parked = Arc::new(AtomicBool::new(false));
    let status_seq = Arc::new(AtomicU64::new(100));
    let queue_calls = Arc::new(AtomicU64::new(0));
    let (q_parked, p_parked) = (Arc::clone(&parked), Arc::clone(&parked));
    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(move || {
                    let seq = Arc::clone(&status_seq);
                    async move {
                        let now = seq.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
                        axum::Json(json!({"now": now, "repos": [{"name": "r", "paused": false}]}))
                    }
                }),
            )
            .route(
                "/api/v1/queue",
                get(move || {
                    let (parked, calls) = (Arc::clone(&q_parked), Arc::clone(&queue_calls));
                    let (entered, release) = (Arc::clone(&live_queue_entered), Arc::clone(&release_live_queue));
                    async move {
                        if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                            let stale = if parked.load(Ordering::SeqCst) {
                                "parked"
                            } else {
                                "queued"
                            };
                            entered.notify_one();
                            release.notified().await;
                            return axum::Json(json!([{"repo": "r", "issue": 42, "stage": stale}]));
                        }
                        let stage = if parked.load(Ordering::SeqCst) {
                            "parked"
                        } else {
                            "queued"
                        };
                        axum::Json(json!([{"repo": "r", "issue": 42, "stage": stage}]))
                    }
                }),
            )
            .route(
                "/api/v1/queue/r/42/park",
                post(move || {
                    let parked = Arc::clone(&p_parked);
                    async move {
                        parked.store(true, Ordering::SeqCst);
                        axum::Json(json!({"ok": true, "parked": true, "changed": true}))
                    }
                }),
            )
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .merge(park_race_stream_route(stream_entered, send_tick)),
        false,
    );
    serve_router(app).await
}

async fn wait_for_park_and_post_park_snapshot(
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    initial_now: i64,
) {
    tokio::time::timeout(Duration::from_secs(15), async {
        let (mut saw_feedback, mut saw_snapshot) = (false, false);
        while !(saw_feedback && saw_snapshot) {
            let msg = rx.recv().await.expect("channel open");
            match msg.event {
                BackendEvent::BoardUpdated(st) => {
                    assert_eq!(st.snapshot.queue.first().map(|q| q.stage), Some(IssueStage::Parked));
                    if st.snapshot.fetched_at > initial_now {
                        saw_snapshot = true;
                    }
                    ui.apply_board_update(*st);
                }
                BackendEvent::MutationFinished {
                    mutation: Mutation::Issue(..),
                    tone: Tone::Ok,
                    ..
                } => saw_feedback = true,
                _ => {}
            }
        }
    })
    .await
    .expect("park mutation and post-park refresh");
}

async fn assert_parked_until_reconnecting_and_refresh(
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    backend: &DesktopBackend,
    post_park_now: i64,
) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::BoardUpdated(st) = msg.event {
                assert_eq!(st.snapshot.queue.first().map(|q| q.stage), Some(IssueStage::Parked));
                assert!(st.snapshot.fetched_at >= post_park_now);
                let reconnecting = st.connection == ConnectionState::Reconnecting;
                ui.apply_board_update(*st);
                if reconnecting {
                    return;
                }
            }
        }
        panic!("channel closed before Reconnecting");
    })
    .await
    .expect("stalled live refresh finished");

    backend.refresh();
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg.event {
                BackendEvent::BoardUpdated(st) => {
                    assert_eq!(st.snapshot.queue.first().map(|q| q.stage), Some(IssueStage::Parked));
                    assert!(st.snapshot.fetched_at >= post_park_now);
                    ui.apply_board_update(*st);
                }
                BackendEvent::RefreshDone => return,
                _ => {}
            }
        }
        panic!("channel closed before final RefreshDone");
    })
    .await
    .expect("final RefreshDone");
}

#[test]
fn slow_live_refresh_cannot_revert_parked_issue_after_park_action() {
    let rt = test_rt();
    let (stream_entered, send_tick) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (live_entered, release_live) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let base_url = rt.block_on(start_park_race_server(
        Arc::clone(&stream_entered),
        Arc::clone(&send_tick),
        Arc::clone(&live_entered),
        Arc::clone(&release_live),
    ));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let initial = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.queue.first().map(|q| q.stage) == Some(IssueStage::Queued),
            "initial queued issue",
        )
        .await;
        let initial_now = initial.snapshot.fetched_at;
        ui.apply_board_update(initial);

        tokio::time::timeout(Duration::from_secs(15), stream_entered.notified())
            .await
            .expect("stream connected");
        send_tick.notify_one();
        tokio::time::timeout(Duration::from_secs(15), live_entered.notified())
            .await
            .expect("live refresh stalled inside /queue");
        while rx.try_recv().is_ok() {}

        backend.queue_set_parked("r".to_owned(), 42, true, "desktop".to_owned(), None);
        wait_for_park_and_post_park_snapshot(&mut rx, &mut ui, initial_now).await;
        let post_park_now = ui.board.snapshot.fetched_at;

        release_live.notify_one();
        assert_parked_until_reconnecting_and_refresh(&mut rx, &mut ui, &backend, post_park_now).await;
        assert_eq!(
            ui.board.snapshot.queue.first().map(|q| q.stage),
            Some(IssueStage::Parked)
        );
    });
}

async fn start_new_issue_retry_server(post_count: Arc<AtomicU64>) -> String {
    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(|| async { axum::Json(json!({"now": 100, "repos": [{"name": "r", "paused": false}]})) }),
            )
            .route("/api/v1/queue", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .route(
                "/api/v1/repos/r/issues",
                post(move || {
                    let posts = Arc::clone(&post_count);
                    async move {
                        if posts.fetch_add(1, Ordering::SeqCst) == 0 {
                            (StatusCode::INTERNAL_SERVER_ERROR, "forge busy").into_response()
                        } else {
                            axum::Json(json!({"number": 77, "title": "Fix race", "state": "open"})).into_response()
                        }
                    }
                }),
            ),
        true,
    );
    serve_router(app).await
}

async fn recv_issue_create(
    rx: &mut UnboundedReceiver<SessionEvent>,
    label: &str,
) -> (Option<u64>, Result<String, String>) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::IssueCreateFinished { sheet_id, result } = msg.event {
                return (sheet_id, result);
            }
        }
        panic!("channel closed before {label}");
    })
    .await
    .expect(label)
}

#[test]
fn new_issue_submit_blocks_duplicates_while_in_flight_and_retries_after_error() {
    let rt = test_rt();
    let post_count = Arc::new(AtomicU64::new(0));
    let base_url = rt.block_on(start_new_issue_retry_server(Arc::clone(&post_count)));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);
    let initial = rt.block_on(wait_for_session_board(
        &mut rx,
        &ui,
        |st| st.snapshot.status.as_ref().is_some_and(|s| !s.repos.is_empty()),
        "initial status with repo r",
    ));
    ui.apply_board_update(initial);

    ui.open_new_issue_sheet();
    if let Some(ActiveSheet::NewIssue(form)) = &mut ui.sheet {
        assert_eq!(form.repo, "r");
        form.title = "Fix race".to_owned();
        form.body = "details".to_owned();
        form.labels = "bug, p1".to_owned();
    }

    let (repo, req, sheet_id) = ui.begin_new_issue_submit().expect("first submit allowed");
    assert!(ui.begin_new_issue_submit().is_none());

    rt.block_on(async {
        backend.create_issue(repo, req, Some(sheet_id));
        let (done_sheet, first_res) = recv_issue_create(&mut rx, "first IssueCreateFinished").await;
        assert!(!ui.finish_new_issue_submit(done_sheet, first_res));
        assert_eq!(post_count.load(Ordering::SeqCst), 1);
        assert_eq!(ui.toast.current().map(|t| t.tone), Some(Tone::Bad));
        match &ui.sheet {
            Some(ActiveSheet::NewIssue(form)) => {
                assert!(!form.submitting);
                assert_eq!(form.title, "Fix race");
            }
            other => panic!("expected NewIssue draft to stay open on error, got {other:?}"),
        }

        let (repo2, req2, sheet_id2) = ui.begin_new_issue_submit().expect("retry submit allowed");
        backend.create_issue(repo2, req2, Some(sheet_id2));
        let (done_sheet2, second_res) = recv_issue_create(&mut rx, "second IssueCreateFinished").await;
        assert!(ui.finish_new_issue_submit(done_sheet2, second_res));
        assert_eq!(post_count.load(Ordering::SeqCst), 2);
        assert!(ui.sheet.is_none());
        assert_eq!(ui.toast.current().map(|t| t.tone), Some(Tone::Ok));
    });
}

fn make_event(seq: i64, repo: &str) -> EventRecord {
    EventRecord {
        seq,
        ts: seq,
        repo: repo.to_owned(),
        issue: None,
        kind: "tick".to_owned(),
        actor: String::new(),
        data: serde_json::Value::Null,
    }
}

#[test]
fn events_exhausted_clears_when_snapshot_replaces_history_after_gap() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let mut board = BoardState::default();

    let initial_events: Vec<EventRecord> = (1..=20).rev().map(|s| make_event(s, "r")).collect();
    let _ = board.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: initial_events,
        ..BoardSnapshot::default()
    }));
    ui.apply_board_update(board.clone());

    assert!(ui.begin_load_older_events(1));
    ui.handle_older_events_loaded(None, 1, true, false, Ok(Vec::new()));
    assert!(ui.events_exhausted);

    let overlapping: Vec<EventRecord> = (18..=22).rev().map(|s| make_event(s, "r")).collect();
    let _ = board.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: overlapping,
        ..BoardSnapshot::default()
    }));
    ui.apply_board_update(board.clone());
    assert!(ui.events_exhausted);
    assert_eq!(ui.oldest_events_seq(), Some(1));

    ui.repo_older_events.push(make_event(1, "r"));

    let gapped: Vec<EventRecord> = (151..=200).rev().map(|s| make_event(s, "r")).collect();
    let _ = board.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
        events: gapped,
        ..BoardSnapshot::default()
    }));
    ui.apply_board_update(board);

    assert!(!ui.events_exhausted);
    assert!(!ui.is_loading_older_events());
    assert_eq!(ui.repo_older_events.len(), 0);
    assert_eq!(ui.oldest_events_seq(), Some(151));
    assert!(ui.begin_load_older_events(151));
}

async fn start_interleaved_events_server() -> String {
    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(|| async {
                    axum::Json(json!({
                        "now": 200,
                        "repos": [
                            {"name": "repo-a", "paused": false},
                            {"name": "repo-b", "paused": false}
                        ]
                    }))
                }),
            )
            .route("/api/v1/queue", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route(
                "/api/v1/events",
                get(|Query(q): Query<HashMap<String, String>>| async move {
                    let all = [
                        (100_i64, "repo-a"),
                        (99, "repo-b"),
                        (98, "repo-a"),
                        (97, "repo-b"),
                        (96, "repo-a"),
                        (95, "repo-b"),
                        (94, "repo-a"),
                        (93, "repo-b"),
                        (92, "repo-a"),
                    ];
                    let before: Option<i64> = q.get("before_seq").and_then(|v| v.parse().ok());
                    let repo = q.get("repo").map(String::as_str);
                    let rows: Vec<serde_json::Value> = match before {
                        None => all
                            .iter()
                            .take(4)
                            .map(|(seq, r)| json!({"seq": seq, "ts": seq, "repo": r, "kind": "tick"}))
                            .collect(),
                        Some(b) => all
                            .iter()
                            .filter(|(seq, r)| *seq < b && repo.is_none_or(|want| want == *r))
                            .map(|(seq, r)| json!({"seq": seq, "ts": seq, "repo": r, "kind": "tick"}))
                            .collect(),
                    };
                    axum::Json(serde_json::Value::Array(rows))
                }),
            ),
        true,
    );
    serve_router(app).await
}

#[test]
fn repo_filtered_load_older_does_not_leave_holes_in_all_repos_logbook() {
    let rt = test_rt();
    let base_url = rt.block_on(start_interleaved_events_server());
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let initial = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.events.len() == 4,
            "initial interleaved events",
        )
        .await;
        ui.apply_board_update(initial);

        ui.select_repo("repo-a");
        let cursor = ui.oldest_events_seq().expect("cursor");
        assert_eq!(cursor, 97);
        assert!(ui.begin_load_older_events(cursor));
        backend.load_older_events(
            repo_scope("repo-a"),
            cursor,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.events_fallback_limit,
        );
        wait_for_older_events_page(&mut rx, &mut ui, "repo-a older events").await;

        let filtered_seqs: Vec<i64> = ui.events_in_view().iter().map(|e| e.seq).collect();
        assert_eq!(filtered_seqs, vec![100, 98, 96, 94, 92]);
        let shared_seqs: Vec<i64> = ui.board.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(shared_seqs, vec![100, 99, 98, 97]);

        ui.clear_repo_filter();
        assert_eq!(ui.oldest_events_seq(), Some(97));
        assert!(ui.begin_load_older_events(97));
        backend.load_older_events(
            EventScope::default(),
            97,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.events_fallback_limit,
        );
        wait_for_older_events_page(&mut rx, &mut ui, "all-repos older events").await;

        let all_seqs: Vec<i64> = ui.events_in_view().iter().map(|e| e.seq).collect();
        assert_eq!(all_seqs, vec![100, 99, 98, 97, 96, 95, 94, 93, 92]);
    });
}

#[test]
fn effective_job_status_uses_finished_lane_exit_code_and_custom_kind_tag() {
    let base_job = JobInfo {
        repo: "drover-ui".to_owned(),
        job: "nightly".to_owned(),
        kind: "backup".to_owned(),
        enabled: true,
        interval_secs: 3600,
        status: "running".to_owned(),
        active_lane: Some("drv-drover-ui-job-nightly".to_owned()),
        ..JobInfo::default()
    };
    let lane_with = |state: &str, exit: Option<i32>| LaneInfo {
        name: "drv-drover-ui-job-nightly".to_owned(),
        repo: Some("drover-ui".to_owned()),
        state: state.to_owned(),
        exit,
        ..LaneInfo::default()
    };
    let running_set = HashSet::new();

    let ok_named = effective_job_status(&base_job, &[lane_with("exited", Some(0))], &running_set);
    assert_eq!(
        (ok_named.status, ok_named.tone, ok_named.is_running),
        ("ok", Tone::Ok, false)
    );

    let mut unnamed = base_job.clone();
    unnamed.active_lane = None;
    let ok_expected = effective_job_status(&unnamed, &[lane_with("done", Some(0))], &running_set);
    assert_eq!(
        (ok_expected.status, ok_expected.tone, ok_expected.is_running),
        ("ok", Tone::Ok, false)
    );

    let bad_exit = effective_job_status(&base_job, &[lane_with("exited", Some(1))], &running_set);
    assert_eq!((bad_exit.status, bad_exit.tone), ("error", Tone::Bad));
    let failed_state = effective_job_status(&base_job, &[lane_with("failed", Some(0))], &running_set);
    assert_eq!((failed_state.status, failed_state.tone), ("error", Tone::Bad));
    let no_exit = effective_job_status(&base_job, &[lane_with("stopped", None)], &running_set);
    assert_eq!((no_exit.status, no_exit.tone), ("error", Tone::Bad));

    let missing_lane = effective_job_status(&base_job, &[], &running_set);
    assert_eq!((missing_lane.status, missing_lane.tone), ("error", Tone::Bad));
    let live_lane = effective_job_status(&base_job, &[lane_with("running", None)], &running_set);
    assert_eq!(
        (live_lane.status, live_lane.tone, live_lane.is_running),
        ("running", Tone::Ok, true)
    );
    let mut saved_ok = base_job.clone();
    saved_ok.status = "ok".to_owned();
    saved_ok.active_lane = None;
    let dormant = effective_job_status(&saved_ok, &[lane_with("idle", None)], &running_set);
    assert_eq!((dormant.status, dormant.tone), ("ok", Tone::Ok));

    assert_eq!(job_tone_tag(&base_job), Some(("backup".to_owned(), Tone::Muted)));
    for (kind, want) in [
        ("ratchet", Some(("ratchet".to_owned(), Tone::Accent))),
        ("builtin", Some(("built-in".to_owned(), Tone::Accent))),
        ("agent", None),
        ("scheduled", None),
        ("", None),
    ] {
        let mut j = base_job.clone();
        j.kind = kind.to_owned();
        assert_eq!(job_tone_tag(&j), want);
    }
}

async fn start_backlog_retry_server(enqueue_calls: Arc<AtomicU64>) -> String {
    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(|| async { axum::Json(json!({"now": 100, "repos": [{"name": "drover-ui", "paused": false}]})) }),
            )
            .route(
                "/api/v1/queue",
                get(|| async { axum::Json(json!([])) }).post(move || {
                    let calls = Arc::clone(&enqueue_calls);
                    async move {
                        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                            (StatusCode::CONFLICT, "already queued").into_response()
                        } else {
                            axum::Json(json!({"repo": "drover-ui", "issue": 55, "stage": "queued"})).into_response()
                        }
                    }
                }),
            )
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .route(
                "/api/v1/jobs/drover-ui/nightly/run",
                post(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "runner offline").into_response() }),
            ),
        true,
    );
    serve_router(app).await
}

async fn recv_queue_add(
    rx: &mut UnboundedReceiver<SessionEvent>,
    label: &str,
) -> (String, u64, Option<u64>, Result<String, String>) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::QueueAddFinished {
                repo,
                issue,
                close_sheet,
                result,
            } = msg.event
            {
                return (repo, issue, close_sheet, result);
            }
        }
        panic!("channel closed before {label}");
    })
    .await
    .expect(label)
}

fn sample_host_issue(number: u64, title: &str) -> HostIssue {
    HostIssue {
        number,
        title: title.to_owned(),
        body: String::new(),
        state: "open".to_owned(),
        labels: Vec::new(),
        url: String::new(),
        created_at: 100,
    }
}

#[test]
fn backlog_enqueue_failure_rolls_back_row_for_retry_and_run_job_error_includes_repo() {
    let rt = test_rt();
    let enqueue_calls = Arc::new(AtomicU64::new(0));
    let base_url = rt.block_on(start_backlog_retry_server(Arc::clone(&enqueue_calls)));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    ui.open_sheet(ActiveSheet::Backlog(BacklogSheetState {
        spike: false,
        repo: "drover-ui".to_owned(),
        search: String::new(),
        loading: false,
        error: None,
        issues: vec![sample_host_issue(55, "Retryable backlog item")],
        enqueuing: HashSet::new(),
        queued_now: HashSet::new(),
    }));
    assert!(ui.begin_backlog_enqueue("drover-ui", 55));
    assert!(!ui.begin_backlog_enqueue("drover-ui", 55));

    rt.block_on(async {
        backend.queue_add("drover-ui".to_owned(), 55, "desktop".to_owned(), None);
        let first = recv_queue_add(&mut rx, "first QueueAddFinished").await;
        assert!(!ui.finish_queue_add(&first.0, first.1, first.2, first.3));
        assert_eq!(ui.toast.current().map(|t| t.tone), Some(Tone::Bad));
        let Some(ActiveSheet::Backlog(bl)) = &ui.sheet else {
            panic!("expected Backlog sheet to stay open");
        };
        assert!(!bl.enqueuing.contains(&55) && !bl.queued_now.contains(&55));

        assert!(ui.begin_backlog_enqueue("drover-ui", 55));
        backend.queue_add("drover-ui".to_owned(), 55, "desktop".to_owned(), None);
        let second = recv_queue_add(&mut rx, "second QueueAddFinished").await;
        assert!(ui.finish_queue_add(&second.0, second.1, second.2, second.3));
        assert_eq!(enqueue_calls.load(Ordering::SeqCst), 2);
        let Some(ActiveSheet::Backlog(bl)) = &ui.sheet else {
            panic!("expected Backlog sheet to stay open");
        };
        assert!(!bl.enqueuing.contains(&55) && bl.queued_now.contains(&55));

        backend.run_job("drover-ui".to_owned(), "nightly".to_owned());
        let (msg, tone) = tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(msg) = rx.recv().await {
                if let BackendEvent::JobRunFinished { message, tone, .. } = msg.event {
                    return (message, tone);
                }
            }
            panic!("channel closed before JobRunFinished");
        })
        .await
        .expect("JobRunFinished");
        assert_eq!(tone, Tone::Bad);
        assert!(msg.starts_with("run drover-ui/nightly failed:"));
    });
}

#[test]
fn ask_reply_input_remains_valid_and_prunes_on_overlay() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.board.snapshot.asks.push(make_test_ask("ask-42", "open", None));
    let ask_target = InputTarget::AskReply("ask-42".to_owned());

    assert!(ui.is_input_valid(&ask_target));
    ui.active_input = Some(ask_target.clone());
    ui.prune_stale_input();
    assert_eq!(ui.active_input, Some(ask_target.clone()));

    ui.open_issue_sheet_for("drover-ui", 50);
    assert!(!ui.is_input_valid(&ask_target));
    ui.active_input = Some(ask_target.clone());
    ui.prune_stale_input();
    assert_eq!(ui.active_input, None);

    ui.close_sheet();
    assert!(ui.is_input_valid(&ask_target));
    ui.active_input = Some(ask_target.clone());
    ui.lightbox = Some(LightboxState {
        ask_id: "ask-42".to_owned(),
        images: vec!["shot.png".to_owned()],
        index: 0,
        loaded: HashMap::new(),
        loading: false,
        error: None,
    });
    assert!(!ui.is_input_valid(&ask_target));
    ui.prune_stale_input();
    assert_eq!(ui.active_input, None);
}

fn repo_scope(repo: &str) -> EventScope {
    let view = RepoFilter::One(repo.to_owned()).view(&BoardSnapshot::default());
    EventScope::new(view, "all", "")
}

fn make_seq_event(seq: i64, repo: &str) -> EventRecord {
    EventRecord {
        seq,
        ts: 1_700_000_000 + seq,
        repo: repo.to_owned(),
        issue: Some(50),
        kind: "stage_changed".to_owned(),
        actor: String::new(),
        data: json!({}),
    }
}

#[test]
fn rolling_2000_event_window_preserves_older_events_and_inflight_pagination() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let make_window = |start: i64, end: i64| -> BoardState {
        let mut board = BoardState::default();
        board.snapshot.events = (start..=end)
            .rev()
            .map(|seq| make_seq_event(seq, if seq % 2 == 1 { "drover-ui" } else { "other" }))
            .collect();
        board
    };

    ui.apply_board_update(make_window(101, 2100));
    ui.select_repo("drover-ui");
    assert_eq!(ui.oldest_events_seq(), Some(101));

    assert!(ui.begin_load_older_events(101));
    assert!(ui.is_loading_older_events());

    ui.apply_board_update(make_window(102, 2101));
    assert_eq!(
        ui.events_loading_before,
        Some(101),
        "rolling cap trim must not drop an in-flight older-events request"
    );
    assert!(
        ui.repo_older_events.iter().any(|ev| ev.seq == 101),
        "trimmed event for active repo filter must roll into repo_older_events to avoid gaps"
    );

    ui.handle_older_events_loaded(
        Some("drover-ui"),
        101,
        false,
        false,
        Ok(vec![make_seq_event(99, "drover-ui"), make_seq_event(97, "drover-ui")]),
    );
    assert!(!ui.is_loading_older_events());
    let older_seqs: Vec<i64> = ui.repo_older_events.iter().map(|ev| ev.seq).collect();
    assert_eq!(older_seqs, vec![101, 99, 97]);

    ui.apply_board_update(make_window(103, 2102));
    ui.apply_board_update(make_window(104, 2103));
    let older_seqs_after: Vec<i64> = ui.repo_older_events.iter().map(|ev| ev.seq).collect();
    assert_eq!(older_seqs_after, vec![103, 101, 99, 97]);

    ui.events_exhausted = true;
    ui.events_loading_before = Some(97);
    ui.apply_board_update(make_window(5000, 5050));
    assert!(!ui.events_exhausted);
    assert_eq!(ui.events_loading_before, None);
    assert_eq!(ui.repo_older_events, Vec::new());
}

#[test]
fn issue_enqueue_dedups_in_flight_clicks_and_resets_on_finish_or_reconnect() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    assert!(!ui.is_issue_enqueuing("drover-ui", 42));
    assert!(ui.begin_issue_enqueue("drover-ui", 42));
    assert!(ui.is_issue_enqueuing("drover-ui", 42));
    assert!(
        !ui.begin_issue_enqueue("drover-ui", 42),
        "duplicate enqueue click while in flight must be rejected"
    );

    assert!(!ui.finish_queue_add("drover-ui", 42, None, Err("conflict".to_owned())));
    assert!(!ui.is_issue_enqueuing("drover-ui", 42));
    assert!(ui.begin_issue_enqueue("drover-ui", 42));

    ui.on_reconnect(2);
    assert!(!ui.is_issue_enqueuing("drover-ui", 42));

    ui.board.snapshot.queue.push(sample_queue_entry(100));
    assert!(!ui.begin_issue_enqueue("drover-ui", 50));
}

#[test]
fn apply_paste_text_handles_tokens_newlines_and_control_chars() {
    let mut token = String::new();
    assert!(apply_paste_text(&mut token, "drv_tok_abc123\r\n", false));
    assert_eq!(token, "drv_tok_abc123");

    let mut single = "prefix ".to_owned();
    assert!(apply_paste_text(&mut single, "line1\r\nline2\t\x07\n", false));
    assert_eq!(single, "prefix line1 line2");

    let mut body = String::new();
    assert!(apply_paste_text(&mut body, "a\r\nb\tc\x00\rd", true));
    assert_eq!(body, "a\nb\tc\nd");

    let mut unchanged = "keep".to_owned();
    assert!(!apply_paste_text(&mut unchanged, "\x00\x07", false));
    assert_eq!(unchanged, "keep");
}

#[test]
fn multi_file_plain_diff_u_classifies_second_file_headers_as_meta() {
    let diff = "\
--- a/first.txt\t2026-01-01
+++ b/first.txt\t2026-01-01
@@ -1,2 +1,2 @@
--- divider
+++ updated
 context
\\ No newline at end of file
--- a/second.txt\t2026-01-01
+++ b/second.txt\t2026-01-01
@@ -1 +1,2 @@
 keep
+added
";
    let classified = classify_diff_lines(diff);
    assert_eq!(
        classified,
        vec![
            (DiffLineKind::Meta, "--- a/first.txt\t2026-01-01"),
            (DiffLineKind::Meta, "+++ b/first.txt\t2026-01-01"),
            (DiffLineKind::Hunk, "@@ -1,2 +1,2 @@"),
            (DiffLineKind::Del, "--- divider"),
            (DiffLineKind::Add, "+++ updated"),
            (DiffLineKind::Context, " context"),
            (DiffLineKind::Context, "\\ No newline at end of file"),
            (DiffLineKind::Meta, "--- a/second.txt\t2026-01-01"),
            (DiffLineKind::Meta, "+++ b/second.txt\t2026-01-01"),
            (DiffLineKind::Hunk, "@@ -1 +1,2 @@"),
            (DiffLineKind::Context, " keep"),
            (DiffLineKind::Add, "+added"),
        ]
    );
    let stats = transcript::patch(diff).summary.total;
    assert_eq!((stats.files, stats.additions, stats.deletions), (2, 2, 1));
}

#[test]
fn issue_events_load_failure_sets_sheet_error_and_clears_on_success() {
    let rt = test_rt();
    let app = with_empty_meta_routes(
        empty_board_routes("drover-ui").route(
            "/api/v1/events",
            get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, "events db locked").into_response() }),
        ),
        true,
    );
    let (mut ui, sheet_id, events, error) = open_issue_sheet_and_load_events(&rt, app, "drover-ui", 50);
    assert_eq!(events.len(), 0);
    assert!(error.is_some());
    ui.handle_issue_events_loaded(sheet_id, "drover-ui", 50, events, error);
    let Some(ActiveSheet::Issue(sheet)) = &ui.sheet else {
        panic!("expected Issue sheet to remain open");
    };
    assert!(
        sheet
            .extra_events_error
            .as_deref()
            .is_some_and(|e| e.contains("500") || e.contains("events db locked")),
        "expected issue sheet error, got {:?}",
        sheet.extra_events_error
    );

    ui.handle_issue_events_loaded(sheet_id, "drover-ui", 50, vec![make_seq_event(7, "drover-ui")], None);
    let Some(ActiveSheet::Issue(sheet)) = &ui.sheet else {
        panic!("expected Issue sheet");
    };
    assert_eq!(sheet.extra_events_error, None);
    assert_eq!(sheet.extra_events.len(), 1);
}

#[test]
fn repo_filtered_last_page_merges_events_before_marking_exhausted() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let mut board = BoardState::default();
    board.snapshot.events = vec![make_seq_event(100, "repo-a"), make_seq_event(99, "repo-b")];
    ui.apply_board_update(board);
    ui.select_repo("repo-a");

    assert!(ui.begin_load_older_events(99));
    ui.handle_older_events_loaded(
        Some("repo-a"),
        99,
        true,
        false,
        Ok(vec![
            make_seq_event(90, "repo-a"),
            make_seq_event(89, "repo-b"),
            make_seq_event(88, "repo-a"),
        ]),
    );
    let seqs: Vec<i64> = ui.events_in_view().iter().map(|ev| ev.seq).collect();
    assert_eq!(seqs, vec![100, 90, 88]);
    assert!(ui.events_exhausted);
    assert!(!ui.events_cap_reached);
    assert_eq!(ui.load_older_label(), "all older events loaded");
}

#[test]
fn older_events_limit_is_configurable_and_distinguishes_cap_from_exhaustion() {
    let prefs = Prefs {
        max_paginated_events: 3,
        ..Prefs::default()
    };
    let mut ui = UiState::new(prefs, LaunchOverrides::default(), None);
    ui.select_repo("repo-a");
    assert!(ui.begin_load_older_events(100));
    let page: Vec<EventRecord> = (91..=95).rev().map(|s| make_seq_event(s, "repo-a")).collect();
    ui.handle_older_events_loaded(Some("repo-a"), 100, false, false, Ok(page));
    assert_eq!(ui.repo_older_events.len(), 3);
    assert!(ui.events_exhausted);
    assert!(ui.events_cap_reached);
    assert_eq!(ui.load_older_label(), "event limit reached (3)");

    let mut capped = BoardState::with_max_events(2_000);
    capped.snapshot.events = (101..=2_100).rev().map(|s| make_seq_event(s, "r")).collect();
    let older_ten: Vec<EventRecord> = (91..=100).rev().map(|s| make_seq_event(s, "r")).collect();
    let cap_out = capped.apply_older_events_page(&older_ten, 2_005);
    assert_eq!(cap_out.retained, 2_005);
    assert!(cap_out.exhausted);
    assert!(cap_out.cap_reached);

    let mut ui_all = UiState::new(
        Prefs {
            max_paginated_events: 2_005,
            ..Prefs::default()
        },
        LaunchOverrides::default(),
        None,
    );
    ui_all.apply_board_update(capped);
    assert!(ui_all.begin_load_older_events(101));
    ui_all.handle_older_events_loaded(None, 101, cap_out.exhausted, cap_out.cap_reached, Ok(older_ten.clone()));
    assert_eq!(ui_all.load_older_label(), "event limit reached (2005)");

    let mut unlimited = BoardState::with_max_events(2_000);
    unlimited.snapshot.events = (101..=2_100).rev().map(|s| make_seq_event(s, "r")).collect();
    let unlim_out = unlimited.apply_older_events_page(&older_ten, 0);
    assert_eq!(unlim_out.retained, 2_010);
    assert!(!unlim_out.exhausted);
    assert!(!unlim_out.cap_reached);
}

#[test]
fn settings_reconnect_with_blank_actor_preserves_cli_env_actor_override() {
    let prefs = Prefs {
        actor: "saved-user".to_owned(),
        ..Prefs::default()
    };
    let overrides = LaunchOverrides {
        server_url: Some("http://cli-host:7780".to_owned()),
        actor: Some("env-actor".to_owned()),
    };
    let mut ui = UiState::new(prefs, overrides, None);
    assert_eq!(ui.effective_actor(), "env-actor");

    ui.apply_settings_reconnect("http://new-host:7780".to_owned(), String::new(), None, 2);
    assert_eq!(ui.effective_server_url(), "http://new-host:7780");
    assert_eq!(ui.overrides.server_url, None);
    assert_eq!(ui.overrides.actor.as_deref(), Some("env-actor"));
    assert_eq!(ui.effective_actor(), "env-actor");
    assert_eq!(ui.prefs.actor, "saved-user");

    ui.apply_settings_reconnect("http://new-host:7780".to_owned(), "explicit-actor".to_owned(), None, 3);
    assert_eq!(ui.overrides.actor, None);
    assert_eq!(ui.effective_actor(), "explicit-actor");
    assert_eq!(ui.prefs.actor, "explicit-actor");
}

#[test]
fn corrupt_prefs_is_backed_up_with_warning_and_save_prefs_writes_atomically() {
    let dir = unique_temp_path("prefs-dir");
    std::fs::create_dir_all(&dir).expect("create dir");
    let path = dir.join("prefs.json");
    let broken = "{not valid json";
    std::fs::write(&path, broken).expect("write broken prefs");

    let loaded = load_prefs_checked(&path);
    assert_eq!(loaded.prefs, Prefs::default());
    assert!(loaded.can_persist);
    assert!(loaded.warning.as_deref().is_some_and(|w| w.contains("corrupt")));
    let backup = corrupt_backup_path(&path);
    assert_eq!(std::fs::read_to_string(&backup).expect("read backup"), broken);

    let updated = Prefs {
        actor: "carol".to_owned(),
        max_paginated_events: 25_000,
        ..Prefs::default()
    };
    save_prefs(&path, &updated).expect("atomic save");
    let reloaded = load_prefs_checked(&path);
    assert_eq!(reloaded.prefs, updated);
    assert_eq!(reloaded.warning, None);
    assert!(reloaded.can_persist);
    assert_eq!(std::fs::read_to_string(&backup).expect("backup preserved"), broken);
    let leftover_tmps: Vec<_> = std::fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftover_tmps.is_empty(), "leftover temp files: {leftover_tmps:?}");
    drop(std::fs::remove_dir_all(&dir));
}

#[test]
fn prefs_unknown_field_value_keeps_other_settings_without_corrupt_backup() {
    let dir = unique_temp_path("prefs-unknown");
    std::fs::create_dir_all(&dir).expect("create dir");
    let path = dir.join("prefs.json");
    let raw = r#"{
        "server_url": "http://drover.example.com:7780",
        "actor": "alice",
        "scheme": "future-neon-2027",
        "pack": "space-station",
        "done_hours": 72,
        "epic_group": false,
        "future_unknown_key": true
    }"#;
    std::fs::write(&path, raw).expect("write forward-compat prefs");

    let loaded = load_prefs_checked(&path);
    assert_eq!(loaded.prefs.server_url, "http://drover.example.com:7780");
    assert_eq!(loaded.prefs.actor, "alice");
    assert_eq!(loaded.prefs.done_hours, 72);
    assert!(!loaded.prefs.epic_group);
    assert_eq!(loaded.prefs.scheme, SchemeId::System);
    assert!(loaded.can_persist);
    assert!(loaded.warning.as_deref().is_some_and(|w| w.contains("scheme")));
    assert!(
        !corrupt_backup_path(&path).exists(),
        "unknown enum value must not rename prefs.json to .corrupt"
    );
    assert!(path.exists(), "prefs.json must remain in place");
    drop(std::fs::remove_dir_all(&dir));
}

#[test]
fn prefs_read_or_backup_failure_pauses_autosave_to_avoid_overwriting() {
    let dir = unique_temp_path("prefs-no-clobber");
    std::fs::create_dir_all(&dir).expect("create dir");

    let dir_as_prefs = dir.join("unreadable-prefs");
    std::fs::create_dir_all(&dir_as_prefs).expect("create dir at prefs path");
    let unreadable = load_prefs_checked(&dir_as_prefs);
    assert!(!unreadable.can_persist);
    assert!(unreadable.warning.is_some());
    assert!(!save_prefs_if_allowed(&dir_as_prefs, &Prefs::default(), unreadable.can_persist).expect("skip save"));

    let path = dir.join("prefs.json");
    let original = "{damaged json";
    std::fs::write(&path, original).expect("write damaged prefs");
    std::fs::create_dir_all(corrupt_backup_path(&path)).expect("block backup target");

    let unbacked = load_prefs_checked(&path);
    assert!(!unbacked.can_persist);
    assert!(unbacked.warning.as_deref().is_some_and(|w| w.contains("paused")));
    assert!(!save_prefs_if_allowed(&path, &Prefs::default(), unbacked.can_persist).expect("skip save"));
    assert_eq!(
        std::fs::read_to_string(&path).expect("original file preserved"),
        original
    );
    drop(std::fs::remove_dir_all(&dir));
}

#[test]
fn queue_and_lane_mutations_guard_against_double_clicks_and_release_on_finish() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);

    assert!(!ui.is_issue_action_busy("drover-ui", 50));
    assert!(ui.begin_issue_action("drover-ui", 50));
    assert!(ui.is_issue_action_busy("drover-ui", 50));
    assert!(!ui.begin_issue_action("drover-ui", 50));
    ui.finish_mutation(
        &Mutation::Issue("drover-ui".to_owned(), 50),
        "park failed".to_owned(),
        Tone::Bad,
        None,
    );
    assert!(!ui.is_issue_action_busy("drover-ui", 50));
    assert!(ui.begin_issue_action("drover-ui", 50));

    assert!(!ui.is_lane_action_busy("drv-ui-50"));
    assert!(ui.begin_lane_action("drv-ui-50"));
    assert!(ui.is_lane_action_busy("drv-ui-50"));
    assert!(!ui.begin_lane_action("drv-ui-50"));
    ui.finish_mutation(
        &Mutation::Lane("drv-ui-50".to_owned()),
        "stopped lane drv-ui-50".to_owned(),
        Tone::Ok,
        None,
    );
    assert!(!ui.is_lane_action_busy("drv-ui-50"));
    assert!(ui.begin_lane_action("drv-ui-50"));

    ui.on_reconnect(2);
    assert!(!ui.is_issue_action_busy("drover-ui", 50));
    assert!(!ui.is_lane_action_busy("drv-ui-50"));
}

fn empty_board_routes(repo: &'static str) -> Router {
    Router::new()
        .route(
            "/api/v1/status",
            get(move || async move { axum::Json(json!({"now": 100, "repos": [{"name": repo, "paused": false}]})) }),
        )
        .route("/api/v1/queue", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
}

fn setup_race_meta_routes_with_queue(queue_moved: Arc<AtomicBool>) -> Router {
    Router::new()
        .route(
            "/api/v1/status",
            get(|| async { axum::Json(json!({"now": 100, "repos": [{"name": "r", "paused": false}]})) }),
        )
        .route(
            "/api/v1/queue",
            get(move || {
                let moved = Arc::clone(&queue_moved);
                async move {
                    if moved.load(Ordering::SeqCst) {
                        axum::Json(json!([{"repo": "r", "issue": 42, "position": 0, "stage": "queued", "round": 0}]))
                    } else {
                        axum::Json(json!([]))
                    }
                }
            }),
        )
        .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/stats", get(|| async { axum::Json(json!({})) }))
        .route("/api/v1/issues", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
        .route(
            "/api/v1/stream",
            get(|| async {
                std::future::pending::<()>().await;
                ([("content-type", "text/event-stream")], "").into_response()
            }),
        )
}

async fn start_setup_race_server(
    queue_moved: Arc<AtomicBool>,
    setup_fresh: Arc<AtomicBool>,
    stale_jobs_entered: Arc<Notify>,
    stale_setup_served: Arc<Notify>,
    release_stale_jobs: Arc<Notify>,
) -> String {
    let jobs_calls = Arc::new(AtomicU64::new(0));
    let setup_calls = Arc::new(AtomicU64::new(0));
    let app = setup_race_meta_routes_with_queue(queue_moved)
        .route(
            "/api/v1/jobs",
            get(move || {
                let calls = Arc::clone(&jobs_calls);
                let entered = Arc::clone(&stale_jobs_entered);
                let release = Arc::clone(&release_stale_jobs);
                async move {
                    if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                        entered.notify_one();
                        release.notified().await;
                    }
                    axum::Json(json!({"jobs": []}))
                }
            }),
        )
        .route(
            "/api/v1/setup",
            get(move || {
                let fresh = Arc::clone(&setup_fresh);
                let calls = Arc::clone(&setup_calls);
                let served = Arc::clone(&stale_setup_served);
                async move {
                    let gap_id = if fresh.load(Ordering::SeqCst) { "fresh-gap" } else { "old-gap" };
                    if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                        served.notify_one();
                    }
                    axum::Json(json!({"repos": [{"repo": "r", "gaps": [{"id": gap_id, "gap": gap_id, "fix": "fix", "feature": "f", "scope": "repo", "required": true}]}]}))
                }
            }),
        );
    serve_router(app).await
}

fn first_setup_gap_id(st: &BoardState) -> Option<&str> {
    st.snapshot
        .setup
        .as_ref()
        .and_then(|s| s.repos.first())
        .and_then(|r| r.gaps.first())
        .map(|g| g.id.as_str())
}

async fn wait_for_setup_refreshed(rx: &mut UnboundedReceiver<SessionEvent>, ui: &mut UiState) -> bool {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg.event {
                BackendEvent::BoardUpdated(st) => ui.apply_board_update(*st),
                BackendEvent::SetupRefreshed {
                    sheet_id,
                    applied,
                    result,
                } => {
                    assert!(result.is_ok(), "expected Ok SetupRefreshed, got {result:?}");
                    ui.finish_setup_refresh(sheet_id, applied, result);
                    return applied;
                }
                _ => {}
            }
        }
        panic!("channel closed before SetupRefreshed");
    })
    .await
    .expect("SetupRefreshed")
}

async fn assert_no_old_gap_until_refresh_done(rx: &mut UnboundedReceiver<SessionEvent>, ui: &mut UiState) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg.event {
                BackendEvent::BoardUpdated(st) => {
                    assert_ne!(first_setup_gap_id(&st), Some("old-gap"));
                    ui.apply_board_update(*st);
                }
                BackendEvent::RefreshDone => return,
                _ => {}
            }
        }
        panic!("channel closed before RefreshDone");
    })
    .await
    .expect("RefreshDone");
}

#[test]
fn refresh_setup_preserves_in_flight_board_refresh_while_keeping_fresh_gaps() {
    let rt = test_rt();
    let queue_moved = Arc::new(AtomicBool::new(false));
    let setup_fresh = Arc::new(AtomicBool::new(false));
    let (stale_jobs_entered, stale_setup_served, release_stale_jobs) = (
        Arc::new(Notify::new()),
        Arc::new(Notify::new()),
        Arc::new(Notify::new()),
    );
    let base_url = rt.block_on(start_setup_race_server(
        Arc::clone(&queue_moved),
        Arc::clone(&setup_fresh),
        Arc::clone(&stale_jobs_entered),
        Arc::clone(&stale_setup_served),
        Arc::clone(&release_stale_jobs),
    ));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let initial = wait_for_session_board(
            &mut rx,
            &ui,
            |st| first_setup_gap_id(st) == Some("old-gap"),
            "initial old-gap snapshot",
        )
        .await;
        ui.apply_board_update(initial);
        assert_eq!(ui.board.snapshot.queue.len(), 0);

        queue_moved.store(true, Ordering::SeqCst);
        backend.refresh();
        tokio::time::timeout(Duration::from_secs(15), stale_jobs_entered.notified())
            .await
            .expect("stale refresh reached /jobs");
        tokio::time::timeout(Duration::from_secs(15), stale_setup_served.notified())
            .await
            .expect("stale refresh fetched old-gap");

        setup_fresh.store(true, Ordering::SeqCst);
        backend.refresh_setup(None);
        assert!(wait_for_setup_refreshed(&mut rx, &mut ui).await);
        assert_eq!(first_setup_gap_id(&ui.board), Some("fresh-gap"));
        assert_eq!(
            ui.toast.current().map(|t| t.text.as_str()),
            Some("setup gaps refreshed")
        );

        release_stale_jobs.notify_one();
        assert_no_old_gap_until_refresh_done(&mut rx, &mut ui).await;
        assert_eq!(first_setup_gap_id(&ui.board), Some("fresh-gap"));
        assert_eq!(
            ui.board.snapshot.queue.iter().map(|q| q.issue).collect::<Vec<_>>(),
            vec![42],
            "refresh_setup must not discard an in-flight board refresh's queue update"
        );
    });
}

async fn start_slow_setup_server(slow_entered: Arc<Notify>, release_slow: Arc<Notify>) -> String {
    let setup_calls = Arc::new(AtomicU64::new(0));
    let app = setup_race_meta_routes_with_queue(Arc::new(AtomicBool::new(false)))
        .route("/api/v1/jobs", get(|| async { axum::Json(json!({"jobs": []})) }))
        .route(
            "/api/v1/setup",
            get(move || {
                let calls = Arc::clone(&setup_calls);
                let entered = Arc::clone(&slow_entered);
                let release = Arc::clone(&release_slow);
                async move {
                    let gap_id = match calls.fetch_add(1, Ordering::SeqCst) {
                        0 => "initial-gap",
                        1 => {
                            entered.notify_one();
                            release.notified().await;
                            "stale-setup-gap"
                        }
                        _ => "newer-board-gap",
                    };
                    axum::Json(json!({"repos": [{"repo": "r", "gaps": [{"id": gap_id, "gap": gap_id, "fix": "fix", "feature": "f", "scope": "repo", "required": true}]}]}))
                }
            }),
        );
    serve_router(app).await
}

#[test]
fn slow_refresh_setup_cannot_overwrite_newer_board_refresh_setup() {
    let rt = test_rt();
    let slow_entered = Arc::new(Notify::new());
    let release_slow = Arc::new(Notify::new());
    let base_url = rt.block_on(start_slow_setup_server(
        Arc::clone(&slow_entered),
        Arc::clone(&release_slow),
    ));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let initial = wait_for_session_board(
            &mut rx,
            &ui,
            |st| first_setup_gap_id(st) == Some("initial-gap"),
            "initial-gap snapshot",
        )
        .await;
        ui.apply_board_update(initial);
        let sheet_id = ui.open_sheet(ActiveSheet::Setup {
            filter: SetupFilter::All,
            busy: true,
        });
        ui.toast.dismiss();

        backend.refresh_setup(Some(sheet_id));
        tokio::time::timeout(Duration::from_secs(15), slow_entered.notified())
            .await
            .expect("slow setup entered");

        backend.refresh();
        let newer = wait_for_session_board(
            &mut rx,
            &ui,
            |st| first_setup_gap_id(st) == Some("newer-board-gap"),
            "newer-board-gap snapshot",
        )
        .await;
        ui.apply_board_update(newer);
        assert_eq!(first_setup_gap_id(&ui.board), Some("newer-board-gap"));

        release_slow.notify_one();
        assert!(
            !wait_for_setup_refreshed(&mut rx, &mut ui).await,
            "discarded stale refresh_setup must report applied=false"
        );
        assert_eq!(first_setup_gap_id(&ui.board), Some("newer-board-gap"));
        assert!(
            ui.toast.current().is_none(),
            "discarded stale refresh_setup must not display 'setup gaps refreshed' toast"
        );
        assert!(matches!(ui.sheet, Some(ActiveSheet::Setup { busy: false, .. })));
    });
}

fn busy_repo_events_page(before: Option<i64>) -> Vec<serde_json::Value> {
    match before {
        None => (1001..=1500_i64)
            .rev()
            .map(|seq| {
                json!({
                    "seq": seq,
                    "ts": seq,
                    "repo": "drover-ui",
                    "issue": 99,
                    "kind": "check-passed",
                    "data": {"gate": "fmt"}
                })
            })
            .collect(),
        Some(1001) => vec![
            json!({"seq": 500, "ts": 500, "repo": "drover-ui", "issue": 50, "kind": "review-verdict", "data": {"verdict": "PASS", "reason": "looks good"}}),
            json!({"seq": 499, "ts": 499, "repo": "drover-ui", "issue": 50, "kind": "check-passed", "data": {"gate": "clippy"}}),
            json!({"seq": 498, "ts": 498, "repo": "drover-ui", "issue": 50, "kind": "spawn-impl", "data": {"lane": "drv-1"}}),
        ],
        Some(_) => Vec::new(),
    }
}

async fn wait_for_issue_events_loaded(
    rx: &mut UnboundedReceiver<SessionEvent>,
    expected_repo: &str,
    expected_issue: u64,
) -> (u64, Vec<EventRecord>, Option<String>) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::IssueEventsLoaded {
                sheet_id,
                repo,
                issue,
                events,
                error,
            } = msg.event
                && repo == expected_repo
                && issue == expected_issue
            {
                return (sheet_id, events, error);
            }
        }
        panic!("channel closed before IssueEventsLoaded");
    })
    .await
    .expect("IssueEventsLoaded")
}

fn open_issue_sheet_and_load_events(
    rt: &tokio::runtime::Runtime,
    app: Router,
    repo: &str,
    issue: u64,
) -> (UiState, u64, Vec<EventRecord>, Option<String>) {
    let base_url = rt.block_on(serve_router(app));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);
    let sheet_id = ui.open_issue_sheet_for(repo, issue);
    backend.load_issue_events(sheet_id, repo.to_owned(), issue);
    let (resp_sheet_id, events, error) = rt.block_on(wait_for_issue_events_loaded(&mut rx, repo, issue));
    assert_eq!(resp_sheet_id, sheet_id);
    (ui, sheet_id, events, error)
}

#[test]
fn load_issue_events_fetches_all_check_gate_verdict_kinds_without_server_kind_filter() {
    let rt = test_rt();
    let saw_kind_param = Arc::new(AtomicBool::new(false));
    let saw_kind_clone = Arc::clone(&saw_kind_param);
    let app = with_empty_meta_routes(
        empty_board_routes("drover-ui").route(
            "/api/v1/events",
            get(move |Query(q): Query<HashMap<String, String>>| {
                let flag = Arc::clone(&saw_kind_clone);
                async move {
                    if q.contains_key("kind") {
                        flag.store(true, Ordering::SeqCst);
                    }
                    let before: Option<i64> = q.get("before_seq").and_then(|v| v.parse().ok());
                    axum::Json(serde_json::Value::Array(busy_repo_events_page(before)))
                }
            }),
        ),
        true,
    );
    let base_url = rt.block_on(serve_router(app));
    let (backend, mut rx, _ui) = connect_test_backend(&base_url);

    backend.load_issue_events(1, "drover-ui".to_owned(), 50);
    rt.block_on(async {
        let (sheet_id, events, error) = wait_for_issue_events_loaded(&mut rx, "drover-ui", 50).await;
        assert_eq!(sheet_id, 1);

        assert!(
            !saw_kind_param.load(Ordering::SeqCst),
            "issue events query must not restrict server-side kind param so check-passed and custom gate* kinds are fetched"
        );
        assert_eq!(error, None);
        let seqs: Vec<i64> = events.iter().map(|e| e.seq).collect();
        assert_eq!(
            seqs,
            vec![500, 499],
            "non-check/verdict noise like spawn-impl is filtered client-side"
        );
        let verdicts = issue_verdicts(None, &events, "drover-ui", 50);
        assert_eq!(verdicts.len(), 1);
        assert_eq!(verdicts[0].kind, "review-verdict");
        assert_eq!(verdicts[0].verdict, "PASS");
        assert_eq!(verdicts[0].tone, Tone::Ok);
        assert_eq!(verdicts[0].body, "looks good");
    });
}

#[test]
fn load_issue_events_reports_warning_when_later_page_fails_with_partial_history() {
    let rt = test_rt();
    let app = with_empty_meta_routes(
        empty_board_routes("drover-ui").route(
            "/api/v1/events",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                let before: Option<i64> = q.get("before_seq").and_then(|v| v.parse().ok());
                if before.is_some() {
                    return (StatusCode::INTERNAL_SERVER_ERROR, "page 2 timeout").into_response();
                }
                let mut page = busy_repo_events_page(None);
                page[0] = json!({"seq": 1500, "ts": 1500, "repo": "drover-ui", "issue": 50, "kind": "check-passed", "data": {"gate": "fmt"}});
                axum::Json(serde_json::Value::Array(page)).into_response()
            }),
        ),
        true,
    );
    let (mut ui, sheet_id, events, error) = open_issue_sheet_and_load_events(&rt, app, "drover-ui", 50);
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].seq, 1500);
    assert!(
        error.as_deref().is_some_and(|e| e.contains("incomplete")),
        "expected partial-history warning, got {error:?}"
    );
    ui.handle_issue_events_loaded(sheet_id, "drover-ui", 50, events, error);
    let Some(ActiveSheet::Issue(sheet)) = &ui.sheet else {
        panic!("expected Issue sheet");
    };
    assert_eq!(sheet.extra_events.len(), 1);
    assert!(
        sheet
            .extra_events_error
            .as_deref()
            .is_some_and(|e| e.contains("incomplete"))
    );
}

#[test]
fn issue_verdicts_matches_web_extract_verdict_and_supports_chained_iterators() {
    let mk = |seq: i64, kind: &str, data: serde_json::Value| EventRecord {
        seq,
        ts: seq,
        repo: "drover-ui".to_owned(),
        issue: Some(50),
        kind: kind.to_owned(),
        actor: "reviewer".to_owned(),
        data,
    };
    let board_events = [
        mk(
            10,
            "review-verdict",
            json!({"verdict": "PASS (2 nits)", "body": "minor nits"}),
        ),
        mk(9, "verdict", json!({"body": "Checked diff.\n\nVERDICT: PASS"})),
        mk(
            8,
            "review",
            json!({"body": "Earlier VERDICT: FAIL\nNow fixed.\nVERDICT: PASS"}),
        ),
    ];
    let extra_events = [
        mk(
            7,
            "review-verdict",
            json!({"status": "FAIL (blocking)", "reason": "missing test"}),
        ),
        mk(6, "review", json!({"body": "PASS with minor notes"})),
        mk(5, "review", json!({"body": "just a comment with no pass or fail"})),
    ];

    let verdicts = issue_verdicts(None, board_events.iter().chain(extra_events.iter()), "drover-ui", 50);
    let summary: Vec<(&str, bool, Tone)> = verdicts.iter().map(|v| (v.verdict.as_str(), v.pass, v.tone)).collect();
    assert_eq!(
        summary,
        [
            ("PASS (2 nits)", true, Tone::Ok),
            ("PASS", true, Tone::Ok),
            ("PASS", true, Tone::Ok),
            ("FAIL (blocking)", false, Tone::Bad),
            ("PASS", true, Tone::Ok),
            ("REVIEW", false, Tone::Muted),
        ]
    );

    let mut q = sample_queue_entry(1_000);
    q.last_verdict = Some("PASS (2 nits)".to_owned());
    let fallback = issue_verdicts(Some(&q), &[], "drover-ui", 50);
    assert_eq!(fallback.len(), 1);
    assert!(fallback[0].pass);
    assert_eq!(fallback[0].tone, Tone::Ok);
}

#[test]
fn cli_help_points_to_drover_token_env_var_instead_of_token_flag() {
    assert!(!CLI_HELP.contains("--token"));
    assert!(CLI_HELP.contains("DROVER_TOKEN"));
    assert!(CLI_HELP.contains("DROVER_TOKEN_ORIGIN"));

    for argv in [
        vec!["--token".to_owned(), "secret-tok".to_owned()],
        vec!["--token=secret-tok".to_owned()],
    ] {
        let err = parse_launch(&argv, None, None, None, None, Prefs::default(), None, None)
            .expect_err("passing --token via argv must be rejected");
        assert!(
            err.contains("DROVER_TOKEN"),
            "error should direct caller to DROVER_TOKEN, got: {err}"
        );
    }
}

#[test]
fn unfiltered_event_limit_reached_persists_across_live_trims_while_at_ceiling() {
    let ceiling = 2_005;
    let mut board = BoardState::with_max_events(2_000);
    board.snapshot.events = (101..=2_100).rev().map(|s| make_seq_event(s, "r")).collect();

    let mut ui = UiState::new(
        Prefs {
            max_paginated_events: ceiling,
            ..Prefs::default()
        },
        LaunchOverrides::default(),
        None,
    );
    ui.apply_board_update(board.clone());

    let older_page: Vec<EventRecord> = (91..=100).rev().map(|s| make_seq_event(s, "r")).collect();
    let outcome = board.apply_older_events_page(&older_page, ceiling);
    assert_eq!(outcome.retained, ceiling);
    assert!(outcome.exhausted);
    assert!(outcome.cap_reached);
    assert!(ui.begin_load_older_events(101));
    ui.apply_board_update(board.clone());
    ui.handle_older_events_loaded(None, 101, outcome.exhausted, outcome.cap_reached, Ok(older_page));
    assert!(ui.events_exhausted);
    assert!(ui.events_cap_reached);
    assert_eq!(ui.load_older_label(), "event limit reached (2005)");
    assert!(!ui.begin_load_older_events(96));

    for live_seq in 2_101..=2_103 {
        let live_snap = BoardSnapshot {
            events: vec![make_seq_event(live_seq, "r")],
            ..BoardSnapshot::default()
        };
        board.reduce(ReducerAction::SnapshotReceived(live_snap));
        assert_eq!(board.snapshot.events.len(), ceiling);
        ui.apply_board_update(board.clone());
        assert!(
            ui.events_exhausted && ui.events_cap_reached,
            "limit-reached flags must persist after live event {live_seq} trimmed oldest event"
        );
        assert_eq!(ui.load_older_label(), "event limit reached (2005)");
        assert!(!ui.begin_load_older_events(board.snapshot.events.last().expect("oldest").seq));
    }

    let mut below_cap_board = BoardState::with_max_events(2_000);
    below_cap_board.snapshot.events = (1..=2_000).rev().map(|s| make_seq_event(s, "r")).collect();
    let mut ui_below = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui_below.apply_board_update(below_cap_board.clone());
    assert!(ui_below.begin_load_older_events(1));
    ui_below.handle_older_events_loaded(None, 1, true, false, Ok(Vec::new()));
    assert!(ui_below.events_exhausted && !ui_below.events_cap_reached);

    let next_live = BoardSnapshot {
        events: vec![make_seq_event(2_001, "r")],
        ..BoardSnapshot::default()
    };
    below_cap_board.reduce(ReducerAction::SnapshotReceived(next_live));
    ui_below.apply_board_update(below_cap_board);
    assert!(!ui_below.events_exhausted);
    assert!(!ui_below.events_cap_reached);
    assert_eq!(ui_below.load_older_label(), "load older");
}

fn job_run_test_base_router() -> Router {
    Router::new()
        .route(
            "/api/v1/status",
            get(|| async { axum::Json(json!({"now": 100, "repos": [{"name": "drover-ui", "paused": false}]})) }),
        )
        .route("/api/v1/queue", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/stats", get(|| async { axum::Json(json!({})) }))
        .route("/api/v1/issues", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/setup", get(|| async { axum::Json(json!({"repos": []})) }))
        .route(
            "/api/v1/stream",
            get(|| async {
                std::future::pending::<()>().await;
                ([("content-type", "text/event-stream")], "").into_response()
            }),
        )
}

async fn start_job_run_lock_server(
    run_started: Arc<AtomicBool>,
    fail_run: Arc<AtomicBool>,
    lanes_entered: Arc<Notify>,
    release_lanes: Arc<Notify>,
) -> String {
    let run_started_for_post = Arc::clone(&run_started);
    let jobs_body = json!({
        "jobs": [{"repo": "drover-ui", "job": "perf", "enabled": true, "interval_secs": 3600, "status": "ok"}]
    });
    let app = job_run_test_base_router()
        .route(
            "/api/v1/jobs",
            get(move || {
                let b = jobs_body.clone();
                async move { axum::Json(b) }
            }),
        )
        .route(
            "/api/v1/lanes",
            get(move || {
                let (started, entered, release) = (
                    Arc::clone(&run_started),
                    Arc::clone(&lanes_entered),
                    Arc::clone(&release_lanes),
                );
                async move {
                    if started.load(Ordering::SeqCst) {
                        entered.notify_one();
                        release.notified().await;
                        return axum::Json(json!([{
                            "name": "drv-drover-ui-job-perf",
                            "state": "running",
                            "repo": "drover-ui",
                            "since": 1_700_000_010
                        }]));
                    }
                    axum::Json(json!([]))
                }
            }),
        )
        .route(
            "/api/v1/jobs/drover-ui/perf/run",
            post(move || {
                let (started, should_fail) = (Arc::clone(&run_started_for_post), Arc::clone(&fail_run));
                async move {
                    if should_fail.load(Ordering::SeqCst) {
                        return (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({"error": "boom"})))
                            .into_response();
                    }
                    started.store(true, Ordering::SeqCst);
                    axum::Json(json!({"started": true})).into_response()
                }
            }),
        );
    serve_router(app).await
}

async fn wait_for_job_run_finished(
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
) -> (Tone, bool, Option<u64>) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::JobRunFinished {
                repo,
                job,
                message,
                tone,
                hold_id,
            } = msg.event
            {
                ui.finish_job_run(&repo, &job, message, tone, hold_id);
                return (tone, hold_id.is_some(), hold_id);
            }
        }
        panic!("channel closed before JobRunFinished");
    })
    .await
    .expect("JobRunFinished")
}

async fn wait_for_next_board_update(rx: &mut UnboundedReceiver<SessionEvent>, ui: &mut UiState, label: &str) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::BoardUpdated(st) = msg.event {
                ui.apply_board_update(*st);
                return;
            }
        }
        panic!("channel closed before {label}");
    })
    .await
    .expect(label);
}

async fn wait_for_initial_jobs_board(rx: &mut UnboundedReceiver<SessionEvent>, ui: &mut UiState) {
    let initial = wait_for_session_board(
        rx,
        ui,
        |st| st.snapshot.jobs.as_deref().is_some_and(|j| !j.is_empty()),
        "initial jobs snapshot",
    )
    .await;
    ui.apply_board_update(initial);
}

#[test]
fn job_run_keeps_running_lock_until_post_run_board_refresh_lands() {
    let rt = test_rt();
    let run_started = Arc::new(AtomicBool::new(false));
    let fail_run = Arc::new(AtomicBool::new(false));
    let lanes_entered = Arc::new(Notify::new());
    let release_lanes = Arc::new(Notify::new());
    let base_url = rt.block_on(start_job_run_lock_server(
        Arc::clone(&run_started),
        Arc::clone(&fail_run),
        Arc::clone(&lanes_entered),
        Arc::clone(&release_lanes),
    ));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        wait_for_initial_jobs_board(&mut rx, &mut ui).await;
        assert!(ui.begin_job_run("drover-ui", "perf"));
        backend.run_job("drover-ui".to_owned(), "perf".to_owned());

        let (tone, keep_running, hold_id) = wait_for_job_run_finished(&mut rx, &mut ui).await;
        assert_eq!(tone, Tone::Ok);
        assert!(keep_running);
        assert!(hold_id.is_some());
        tokio::time::timeout(Duration::from_secs(15), lanes_entered.notified())
            .await
            .expect("post-run refresh entered /lanes");

        assert!(ui.is_job_running("drover-ui", "perf"));
        assert!(!ui.begin_job_run("drover-ui", "perf"));

        release_lanes.notify_one();
        let live_board = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.lanes.iter().any(|l| l.name == "drv-drover-ui-job-perf"),
            "post-run live job lane",
        )
        .await;
        ui.apply_board_update(live_board);
        assert!(ui.job_running.is_empty());
        assert!(ui.is_job_running("drover-ui", "perf"));

        run_started.store(false, Ordering::SeqCst);
        fail_run.store(true, Ordering::SeqCst);
        let mut idle_board = ui.board.clone();
        idle_board.snapshot.lanes.clear();
        ui.apply_board_update(idle_board);
        assert!(ui.begin_job_run("drover-ui", "perf"));
        backend.run_job("drover-ui".to_owned(), "perf".to_owned());
        let (err_tone, err_keep, err_hold) = wait_for_job_run_finished(&mut rx, &mut ui).await;
        assert_eq!(err_tone, Tone::Bad);
        assert!(!err_keep);
        assert!(err_hold.is_none());
        assert!(!ui.is_job_running("drover-ui", "perf"));
    });
}

#[derive(Default)]
struct DelayedJobRunServerState {
    post_status: StatusCode,
    job_status: String,
    last_run_at: i64,
    report_live_lane: bool,
}

async fn start_delayed_job_run_server(state: Arc<std::sync::Mutex<DelayedJobRunServerState>>) -> String {
    let (st_jobs, st_lanes, st_post) = (Arc::clone(&state), Arc::clone(&state), Arc::clone(&state));
    let app = job_run_test_base_router()
        .route(
            "/api/v1/jobs",
            get(move || {
                let st = Arc::clone(&st_jobs);
                async move {
                    let g = st.lock().unwrap();
                    axum::Json(json!({"jobs": [{
                        "repo": "drover-ui", "job": "perf", "enabled": true,
                        "interval_secs": 3600, "status": g.job_status, "last_run_at": g.last_run_at
                    }]}))
                }
            }),
        )
        .route(
            "/api/v1/lanes",
            get(move || {
                let st = Arc::clone(&st_lanes);
                async move {
                    if st.lock().unwrap().report_live_lane {
                        axum::Json(json!([{
                            "name": "drv-drover-ui-job-perf", "state": "running",
                            "repo": "drover-ui", "since": 1_700_000_010
                        }]))
                    } else {
                        axum::Json(json!([]))
                    }
                }
            }),
        )
        .route(
            "/api/v1/jobs/drover-ui/perf/run",
            post(move || {
                let st = Arc::clone(&st_post);
                async move {
                    let status = st.lock().unwrap().post_status;
                    let body = if status == StatusCode::CONFLICT {
                        json!({"error": "already running"})
                    } else {
                        json!({"started": true})
                    };
                    (status, axum::Json(body)).into_response()
                }
            }),
        );
    spawn_test_router(app).await
}

#[test]
fn job_run_retains_lock_across_unchanged_refresh_until_lane_or_completion() {
    let rt = test_rt();
    let srv = Arc::new(std::sync::Mutex::new(DelayedJobRunServerState {
        post_status: StatusCode::OK,
        job_status: "ok".to_owned(),
        last_run_at: 100,
        report_live_lane: false,
    }));
    let base_url = rt.block_on(start_delayed_job_run_server(Arc::clone(&srv)));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        wait_for_initial_jobs_board(&mut rx, &mut ui).await;

        assert!(ui.begin_job_run("drover-ui", "perf"));
        backend.run_job("drover-ui".to_owned(), "perf".to_owned());
        let (tone, keep_running, _) = wait_for_job_run_finished(&mut rx, &mut ui).await;
        assert_eq!((tone, keep_running), (Tone::Ok, true));
        wait_for_next_board_update(&mut rx, &mut ui, "unchanged post-run refresh").await;
        assert!(ui.is_job_running("drover-ui", "perf"));
        assert!(!ui.begin_job_run("drover-ui", "perf"));

        {
            let mut g = srv.lock().unwrap();
            g.job_status = "running".to_owned();
            g.last_run_at = 101;
        }
        backend.refresh();
        wait_for_next_board_update(&mut rx, &mut ui, "non-terminal running refresh").await;
        assert!(ui.is_job_running("drover-ui", "perf"));

        srv.lock().unwrap().report_live_lane = true;
        backend.refresh();
        let live = wait_for_session_board(&mut rx, &ui, |st| !st.snapshot.lanes.is_empty(), "live lane").await;
        ui.apply_board_update(live);
        assert!(ui.job_running.is_empty());
        assert!(ui.is_job_running("drover-ui", "perf"));

        {
            let mut g = srv.lock().unwrap();
            g.report_live_lane = false;
            g.job_status = "ok".to_owned();
            g.last_run_at = 105;
        }
        backend.refresh();
        let idle = wait_for_session_board(&mut rx, &ui, |st| st.snapshot.lanes.is_empty(), "lane ended").await;
        ui.apply_board_update(idle);
        assert!(ui.begin_job_run("drover-ui", "perf"));
        srv.lock().unwrap().last_run_at = 200;
        backend.run_job("drover-ui".to_owned(), "perf".to_owned());
        assert_eq!(wait_for_job_run_finished(&mut rx, &mut ui).await.0, Tone::Ok);
        wait_for_next_board_update(&mut rx, &mut ui, "completed post-run refresh").await;
        assert!(ui.job_running.is_empty());
        assert!(!ui.is_job_running("drover-ui", "perf"));
    });
}

#[test]
fn job_run_409_conflict_retains_lock_until_hold_timeout_expires() {
    let rt = test_rt();
    let srv = Arc::new(std::sync::Mutex::new(DelayedJobRunServerState {
        post_status: StatusCode::CONFLICT,
        job_status: "ok".to_owned(),
        last_run_at: 200,
        report_live_lane: false,
    }));
    let base_url = rt.block_on(start_delayed_job_run_server(Arc::clone(&srv)));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);
    ui.job_run_hold_timeout = Duration::from_secs(60);
    backend.set_job_run_hold_timeout(Duration::from_millis(20));

    rt.block_on(async {
        wait_for_initial_jobs_board(&mut rx, &mut ui).await;
        assert!(ui.begin_job_run("drover-ui", "perf"));
        backend.run_job("drover-ui".to_owned(), "perf".to_owned());
        let (tone, keep_running, hold_id) = wait_for_job_run_finished(&mut rx, &mut ui).await;
        assert_eq!((tone, keep_running), (Tone::Muted, true));
        let expected_hold = hold_id.expect("409 hold_id");

        tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(msg) = rx.recv().await {
                match msg.event {
                    BackendEvent::BoardUpdated(st) => {
                        ui.apply_board_update(*st);
                        assert!(ui.is_job_running("drover-ui", "perf"));
                    }
                    BackendEvent::JobRunHoldExpired { repo, job, hold_id } => {
                        assert_eq!(hold_id, expected_hold);
                        assert!(ui.expire_job_run_hold(&repo, &job, hold_id));
                        return;
                    }
                    _ => {}
                }
            }
            panic!("channel closed before JobRunHoldExpired");
        })
        .await
        .expect("JobRunHoldExpired");
        assert!(ui.job_running.is_empty());
        assert!(!ui.is_job_running("drover-ui", "perf"));
    });
}

#[test]
fn job_run_hold_expiry_ignores_stale_hold_ids_and_respects_deadline() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let mut board = BoardState::default();
    board.snapshot.jobs = Some(vec![JobInfo {
        repo: "drover-ui".to_owned(),
        job: "perf".to_owned(),
        enabled: true,
        status: "ok".to_owned(),
        last_run_at: Some(100),
        ..JobInfo::default()
    }]);
    ui.apply_board_update(board);

    assert!(ui.begin_job_run("drover-ui", "perf"));
    ui.finish_job_run("drover-ui", "perf", "started".to_owned(), Tone::Ok, Some(7));
    assert!(ui.is_job_running("drover-ui", "perf"));

    assert!(!ui.expire_job_run_hold("drover-ui", "perf", 6));
    assert!(ui.is_job_running("drover-ui", "perf"));

    assert_eq!(ui.job_run_hold_timeout, JOB_RUN_HOLD_TIMEOUT);
    let deadline = ui
        .job_run_hold_expires_at("drover-ui", "perf")
        .expect("recorded hold deadline");
    let before_deadline = deadline.checked_sub(Duration::from_secs(1)).expect("before deadline");
    assert!(!ui.reconcile_job_running_at(before_deadline));
    assert!(ui.is_job_running("drover-ui", "perf"));

    let after_deadline = deadline + Duration::from_secs(1);
    assert!(ui.reconcile_job_running_at(after_deadline));
    assert!(!ui.is_job_running("drover-ui", "perf"));

    assert!(ui.begin_job_run("drover-ui", "perf"));
    assert!(!ui.expire_job_run_hold("drover-ui", "perf", 7));
    assert!(ui.is_job_running("drover-ui", "perf"));
}

async fn wait_for_fleet_op(rx: &mut UnboundedReceiver<SessionEvent>, target: &str) -> (String, Tone) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::MutationFinished {
                mutation: Mutation::FleetOp(op_id),
                message,
                tone,
                ..
            } = msg.event
                && op_id == target
            {
                return (message, tone);
            }
        }
        panic!("channel closed before {target} finished");
    })
    .await
    .expect("fleet op finished")
}

#[test]
fn unknown_fleet_op_is_rejected_without_triggering_run_due() {
    let rt = test_rt();
    let jobs_run_hits = Arc::new(AtomicU64::new(0));
    let hits_srv = Arc::clone(&jobs_run_hits);
    let app = setup_race_meta_routes_with_queue(Arc::new(AtomicBool::new(false)))
        .route("/api/v1/setup", get(|| async { axum::Json(json!({"repos": []})) }))
        .route("/api/v1/jobs", get(|| async { axum::Json(json!({"jobs": []})) }))
        .route(
            "/api/v1/ops/jobs-run",
            post(move || {
                let hits = Arc::clone(&hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    axum::Json(json!({"ok": true, "triggered": 1}))
                }
            }),
        );
    let base_url = rt.block_on(serve_router(app));
    let (backend, mut rx, _ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        backend.run_fleet_op("unknown-op".to_owned(), "unknown".to_owned(), None);
        let (message, tone) = wait_for_fleet_op(&mut rx, "unknown-op").await;
        assert_eq!(tone, Tone::Bad);
        assert!(message.contains("unknown fleet op"));
        assert_eq!(
            jobs_run_hits.load(Ordering::SeqCst),
            0,
            "unknown fleet op must not fall through to /api/v1/ops/jobs-run"
        );

        backend.run_fleet_op("run-due".to_owned(), "run due".to_owned(), None);
        let (_, tone) = wait_for_fleet_op(&mut rx, "run-due").await;
        assert_eq!(tone, Tone::Ok);
        assert_eq!(jobs_run_hits.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn drive_guard_blocks_repeat_clicks_until_drive_finished_or_reconnect() {
    let rt = test_rt();
    let drive_hits = Arc::new(AtomicU64::new(0));
    let hits_srv = Arc::clone(&drive_hits);
    let app = setup_race_meta_routes_with_queue(Arc::new(AtomicBool::new(false)))
        .route("/api/v1/setup", get(|| async { axum::Json(json!({"repos": []})) }))
        .route("/api/v1/jobs", get(|| async { axum::Json(json!({"jobs": []})) }))
        .route(
            "/api/v1/drive",
            post(move || {
                let hits = Arc::clone(&hits_srv);
                async move {
                    hits.fetch_add(1, Ordering::SeqCst);
                    axum::Json(json!([{"repo": "drover-ui", "actions": ["tick"]}]))
                }
            }),
        );
    let base_url = rt.block_on(serve_router(app));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    assert!(!ui.drive_busy);
    assert!(ui.begin_drive());
    assert!(ui.drive_busy);
    assert!(!ui.begin_drive());

    rt.block_on(async {
        backend.drive(None);
        tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(msg) = rx.recv().await {
                if let BackendEvent::MutationFinished {
                    mutation: Mutation::Drive,
                    message,
                    tone,
                    ..
                } = msg.event
                {
                    assert_eq!(tone, Tone::Ok);
                    assert!(message.contains("1 actions"));
                    ui.finish_mutation(&Mutation::Drive, message, tone, None);
                    return;
                }
            }
            panic!("channel closed before DriveFinished");
        })
        .await
        .expect("DriveFinished");
    });

    assert_eq!(drive_hits.load(Ordering::SeqCst), 1);
    assert!(!ui.drive_busy);
    assert!(ui.begin_drive());
    ui.on_reconnect(2);
    assert!(!ui.drive_busy, "on_reconnect must clear drive_busy");
}

#[test]
fn settings_submission_isolates_bearer_token_across_server_origins() {
    let prefs = Prefs {
        server_url: "https://server-a.example".to_owned(),
        actor: "alice".to_owned(),
        ..Prefs::default()
    };
    let mut ui = UiState::new(
        prefs,
        LaunchOverrides::default(),
        OriginToken::bind("https://server-a.example", "secret-a"),
    );

    ui.open_settings_sheet();
    let Some(ActiveSheet::Settings(st)) = &ui.sheet else {
        panic!("expected Settings sheet");
    };
    assert_eq!(st.url, "https://server-a.example");
    assert!(st.token.is_empty(), "settings token input must not be prefilled");
    assert!(!st.clear_token);

    let sub_same = ui.prepare_settings_submission().expect("submission");
    assert_eq!(sub_same.bearer_token(), Some("secret-a"));

    if let Some(ActiveSheet::Settings(st)) = &mut ui.sheet {
        st.url = "https://SERVER-A.EXAMPLE:443/".to_owned();
    }
    let sub_canon = ui.prepare_settings_submission().expect("submission");
    assert_eq!(sub_canon.bearer_token(), Some("secret-a"));

    if let Some(ActiveSheet::Settings(st)) = &mut ui.sheet {
        st.clear_token = true;
    }
    let sub_cleared = ui.prepare_settings_submission().expect("submission");
    assert_eq!(sub_cleared.bearer_token(), None);

    if let Some(ActiveSheet::Settings(st)) = &mut ui.sheet {
        st.token = "secret-a2".to_owned();
    }
    let sub_replaced = ui.prepare_settings_submission().expect("submission");
    assert_eq!(sub_replaced.bearer_token(), Some("secret-a2"));

    for other_url in [
        "https://server-b.example",
        "https://server-a.example:8443",
        "http://server-a.example",
    ] {
        ui.open_settings_sheet();
        if let Some(ActiveSheet::Settings(st)) = &mut ui.sheet {
            st.url = other_url.to_owned();
        }
        let sub = ui.prepare_settings_submission().expect("submission");
        assert_eq!(
            sub.bearer_token(),
            None,
            "existing bearer token must not be forwarded to {other_url}"
        );
    }

    ui.open_settings_sheet();
    if let Some(ActiveSheet::Settings(st)) = &mut ui.sheet {
        st.url = "https://server-b.example".to_owned();
        st.token = "secret-b".to_owned();
    }
    let sub_explicit = ui.prepare_settings_submission().expect("submission");
    assert_eq!(sub_explicit.url, "https://server-b.example");
    assert_eq!(sub_explicit.bearer_token(), Some("secret-b"));
}

fn auth_capturing_board_routes(seen: Arc<std::sync::Mutex<Vec<Option<String>>>>, repo: &'static str) -> Router {
    Router::new()
        .route(
            "/api/v1/status",
            get(move |headers: axum::http::HeaderMap| {
                let seen = Arc::clone(&seen);
                async move {
                    let auth = headers
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned);
                    seen.lock().expect("lock").push(auth);
                    axum::Json(json!({"now": 100, "repos": [{"name": repo, "paused": false}]}))
                }
            }),
        )
        .route("/api/v1/queue", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/stats", get(|| async { axum::Json(json!({})) }))
        .route("/api/v1/issues", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
        .route("/api/v1/setup", get(|| async { axum::Json(json!({"repos": []})) }))
        .route("/api/v1/jobs", get(|| async { axum::Json(json!({"jobs": []})) }))
        .route(
            "/api/v1/stream",
            get(|| async { ([("content-type", "text/event-stream")], ": keepalive\n\n").into_response() }),
        )
}

async fn wait_for_repo_snapshot(rx: &mut UnboundedReceiver<SessionEvent>, ui: &UiState, repo: &str, label: &str) {
    let _ = wait_for_session_board(
        rx,
        ui,
        |st| {
            st.snapshot
                .status
                .as_ref()
                .and_then(|s| s.repos.first())
                .map(|r| r.name.as_str())
                == Some(repo)
        },
        label,
    )
    .await;
}

fn apply_settings_reconnect_via_backend(
    backend: &DesktopBackend,
    ui: &mut UiState,
    url: &str,
    entered_token: &str,
) -> Option<String> {
    ui.open_settings_sheet();
    if let Some(ActiveSheet::Settings(st)) = &mut ui.sheet {
        url.clone_into(&mut st.url);
        entered_token.clone_into(&mut st.token);
    }
    let sub = ui.prepare_settings_submission().expect("submission");
    let mut cfg = ClientConfig::new(&sub.url);
    let resolved_token = sub.bearer_token().map(str::to_owned);
    cfg.bearer_token.clone_from(&resolved_token);
    let next_session = backend.reconnect(cfg).expect("reconnect");
    ui.apply_settings_reconnect(sub.url, sub.actor, sub.credential, next_session);
    resolved_token
}

#[test]
fn settings_reconnect_does_not_forward_bearer_token_to_different_origin_server() {
    let rt = test_rt();
    let seen_a: Arc<std::sync::Mutex<Vec<Option<String>>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_b: Arc<std::sync::Mutex<Vec<Option<String>>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let url_a = rt.block_on(serve_router(auth_capturing_board_routes(Arc::clone(&seen_a), "repo-a")));
    let url_b = rt.block_on(serve_router(auth_capturing_board_routes(Arc::clone(&seen_b), "repo-b")));

    let mut cfg_a = ClientConfig::new(&url_a);
    cfg_a.bearer_token = Some("tok-server-a".to_owned());
    let backend = DesktopBackend::connect(cfg_a, None, 24).expect("connect A");
    let mut rx = backend.take_event_receiver().expect("rx");
    let mut ui = UiState::new(
        Prefs {
            server_url: url_a.clone(),
            ..Prefs::default()
        },
        LaunchOverrides::default(),
        OriginToken::bind(&url_a, "tok-server-a"),
    );
    ui.session_id = backend.session_id();

    rt.block_on(async {
        wait_for_repo_snapshot(&mut rx, &ui, "repo-a", "server A snapshot").await;
        assert!(
            seen_a
                .lock()
                .expect("lock")
                .iter()
                .any(|h| h.as_deref() == Some("Bearer tok-server-a"))
        );

        assert_eq!(
            apply_settings_reconnect_via_backend(&backend, &mut ui, &url_b, ""),
            None
        );
        assert_eq!(ui.active_token(), None);
        wait_for_repo_snapshot(&mut rx, &ui, "repo-b", "server B snapshot without token").await;
        let b_headers = seen_b.lock().expect("lock").clone();
        assert_ne!(b_headers.len(), 0);
        assert!(
            b_headers.iter().all(Option::is_none),
            "server B must never receive server A's bearer token: {b_headers:?}"
        );

        seen_b.lock().expect("lock").clear();
        assert_eq!(
            apply_settings_reconnect_via_backend(&backend, &mut ui, &url_b, "tok-server-b").as_deref(),
            Some("tok-server-b")
        );
        wait_for_repo_snapshot(&mut rx, &ui, "repo-b", "server B snapshot with explicit token").await;
        assert!(
            seen_b
                .lock()
                .expect("lock")
                .iter()
                .any(|h| h.as_deref() == Some("Bearer tok-server-b"))
        );
    });
}

#[test]
fn reconnect_clears_ask_drafts_feedback_open_and_snoozed_asks() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.ask_drafts
        .insert("ask-1".to_owned(), "server A draft reply".to_owned());
    ui.ask_feedback_open.insert("ask-1".to_owned());
    ui.snooze_ask("ask-1", 1000);
    ui.active_input = Some(InputTarget::AskReply("ask-1".to_owned()));

    assert!(ui.is_ask_snoozed("ask-1", 1500));

    ui.apply_settings_reconnect("http://127.0.0.1:7781".to_owned(), String::new(), None, 2);

    assert!(
        ui.ask_drafts.is_empty(),
        "reconnect must clear ask_drafts so matching ask IDs on another server do not inherit old replies"
    );
    assert!(
        ui.ask_feedback_open.is_empty(),
        "reconnect must clear ask_feedback_open across sessions"
    );
    assert!(
        ui.snoozed_asks.is_empty(),
        "reconnect must clear snoozed_asks across sessions"
    );
    assert!(!ui.is_ask_snoozed("ask-1", 1500));
    assert_eq!(ui.active_input, None);
}

fn run_launch(
    args: &[String],
    env_url: Option<&str>,
    env_token: Option<&str>,
    env_token_origin: Option<&str>,
    saved: Prefs,
) -> crate::model::config::LaunchConfig {
    let CliOutcome::Run(cfg) =
        parse_launch(args, env_url, env_token, env_token_origin, None, saved, None, None).expect("parse launch")
    else {
        panic!("expected Run outcome");
    };
    *cfg
}

#[test]
fn launch_credential_binding_prevents_cross_origin_env_token_leak() {
    let saved_b = Prefs {
        server_url: "https://server-b.example".to_owned(),
        ..Prefs::default()
    };

    let unbound = run_launch(&[], None, Some("secret-a"), None, saved_b.clone());
    assert_eq!(unbound.token_for_effective_url(), None);
    assert_eq!(unbound.client_config().bearer_token, None);
    assert!(
        unbound
            .token_warning
            .as_deref()
            .is_some_and(|w| w.contains("DROVER_TOKEN_ORIGIN"))
    );

    let saved_a = Prefs {
        server_url: "https://SERVER-A.EXAMPLE:443/".to_owned(),
        ..Prefs::default()
    };
    let matched = run_launch(&[], None, Some("secret-a"), Some("https://server-a.example"), saved_a);
    assert_eq!(matched.token_for_effective_url(), Some("secret-a"));
    assert_eq!(matched.token_warning, None);
    let dbg = format!("{:?}", matched.credential);
    assert!(!dbg.contains("secret-a"), "OriginToken Debug must redact secret: {dbg}");

    let mismatched = run_launch(&[], None, Some("secret-a"), Some("https://server-a.example"), saved_b);
    assert_eq!(mismatched.token_for_effective_url(), None);
    assert_eq!(mismatched.client_config().bearer_token, None);
    assert!(
        mismatched
            .token_warning
            .as_deref()
            .is_some_and(|w| w.contains("does not match"))
    );

    let cli_other = vec!["--url".to_owned(), "https://server-b.example".to_owned()];
    let cli_override = run_launch(
        &cli_other,
        Some("https://server-a.example"),
        Some("secret-a"),
        None,
        Prefs::default(),
    );
    assert_eq!(cli_override.effective_server_url(), "https://server-b.example");
    assert_eq!(cli_override.token_for_effective_url(), None);
    assert!(cli_override.token_warning.is_some());
}

fn assert_restart_drops_token_for_server_b(
    rt: &tokio::runtime::Runtime,
    prefs_path: &std::path::Path,
    expected_url: &str,
    env_token_origin: Option<&str>,
    seen_b: &Arc<std::sync::Mutex<Vec<Option<String>>>>,
    label: &str,
) {
    seen_b.lock().expect("lock").clear();
    let cfg = run_launch(
        &[],
        None,
        Some("tok-server-a"),
        env_token_origin,
        load_prefs(prefs_path),
    );
    assert_eq!(cfg.effective_server_url(), expected_url);
    assert_eq!(cfg.token_for_effective_url(), None);
    assert!(cfg.startup_warning().is_some());

    let backend = DesktopBackend::connect(cfg.client_config(), None, 24).expect("connect restart");
    let mut rx = backend.take_event_receiver().expect("rx restart");
    let mut ui = UiState::new(cfg.saved_prefs, cfg.overrides, cfg.credential);
    ui.session_id = backend.session_id();

    rt.block_on(async {
        wait_for_repo_snapshot(&mut rx, &ui, "repo-b", label).await;
        let headers = seen_b.lock().expect("lock").clone();
        assert_ne!(headers.len(), 0);
        assert!(
            headers.iter().all(Option::is_none),
            "{label}: must not leak Server A's env token to Server B: {headers:?}"
        );
    });
}

#[test]
fn settings_server_switch_and_restart_never_sends_env_token_to_new_server() {
    let rt = test_rt();
    let seen_a: Arc<std::sync::Mutex<Vec<Option<String>>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_b: Arc<std::sync::Mutex<Vec<Option<String>>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let url_a = rt.block_on(serve_router(auth_capturing_board_routes(Arc::clone(&seen_a), "repo-a")));
    let url_b = rt.block_on(serve_router(auth_capturing_board_routes(Arc::clone(&seen_b), "repo-b")));
    let prefs_path = unique_temp_path("restart-prefs.json");

    save_prefs(
        &prefs_path,
        &Prefs {
            server_url: url_a.clone(),
            ..Prefs::default()
        },
    )
    .expect("save initial prefs");
    let first = run_launch(&[], None, Some("tok-server-a"), Some(&url_a), load_prefs(&prefs_path));
    assert_eq!(first.token_for_effective_url(), Some("tok-server-a"));

    let backend = DesktopBackend::connect(first.client_config(), None, 24).expect("connect 1");
    let mut rx = backend.take_event_receiver().expect("rx 1");
    let mut ui = UiState::new(first.saved_prefs, first.overrides, first.credential);
    ui.session_id = backend.session_id();

    rt.block_on(async {
        wait_for_repo_snapshot(&mut rx, &ui, "repo-a", "launch 1 server A").await;
        assert!(
            seen_a
                .lock()
                .expect("lock")
                .iter()
                .any(|h| h.as_deref() == Some("Bearer tok-server-a"))
        );

        assert_eq!(
            apply_settings_reconnect_via_backend(&backend, &mut ui, &url_b, ""),
            None
        );
        save_prefs(&prefs_path, &ui.prefs).expect("save switched prefs");
        wait_for_repo_snapshot(&mut rx, &ui, "repo-b", "live switch to server B").await;
    });
    drop(backend);

    assert_restart_drops_token_for_server_b(&rt, &prefs_path, &url_b, Some(&url_a), &seen_b, "restart bound");
    assert_restart_drops_token_for_server_b(&rt, &prefs_path, &url_b, None, &seen_b, "restart unbound");
    drop(std::fs::remove_file(&prefs_path));
}

#[test]
fn approval_ask_preserves_options_and_matches_web_approval_choice_contract() {
    let standard = vec![
        "Approve and continue".to_owned(),
        "Request revisions".to_owned(),
        "Park issue".to_owned(),
    ];
    assert_eq!(
        approval_choice(&standard, ApprovalVerb::Approve, "").as_deref(),
        Some("1")
    );
    assert_eq!(approval_choice(&standard, ApprovalVerb::Park, "").as_deref(), Some("3"));
    assert_eq!(approval_choice(&standard, ApprovalVerb::Revise, "   "), None);
    assert_eq!(
        approval_choice(&standard, ApprovalVerb::Revise, " tighten spacing ").as_deref(),
        Some("Request revisions: tighten spacing")
    );
    assert_eq!(approval_extra_options(&standard), Vec::new());

    assert_eq!(
        approval_choice(&[], ApprovalVerb::Approve, "").as_deref(),
        Some("Approve and continue")
    );
    assert_eq!(
        approval_choice(&[], ApprovalVerb::Park, "").as_deref(),
        Some("Park issue")
    );
    assert_eq!(
        approval_choice(&[], ApprovalVerb::Revise, "fix typo").as_deref(),
        Some("Request revisions: fix typo")
    );
    assert_eq!(
        ask_option_picks(&["Use SQLite".to_owned(), "Use Postgres".to_owned()]),
        vec![
            AskOptionPick {
                number: 1,
                label: "Use SQLite".to_owned(),
                answer: "1".to_owned()
            },
            AskOptionPick {
                number: 2,
                label: "Use Postgres".to_owned(),
                answer: "2".to_owned()
            },
        ]
    );
}

#[test]
fn approval_ask_custom_ordering_and_extra_options_keep_original_indices() {
    let custom = vec![
        "Park for later".to_owned(),
        "Revise copy".to_owned(),
        "Approve design".to_owned(),
        "Split into two issues".to_owned(),
        "Approve with follow-up".to_owned(),
    ];
    assert_eq!(approval_verb_label(&custom, ApprovalVerb::Approve), "Approve design");
    assert_eq!(approval_verb_label(&custom, ApprovalVerb::Revise), "Revise copy");
    assert_eq!(approval_verb_label(&custom, ApprovalVerb::Park), "Park for later");
    assert_eq!(
        approval_choice(&custom, ApprovalVerb::Approve, "").as_deref(),
        Some("3")
    );
    assert_eq!(approval_choice(&custom, ApprovalVerb::Park, "").as_deref(), Some("1"));
    assert_eq!(
        approval_choice(&custom, ApprovalVerb::Revise, "clarify header").as_deref(),
        Some("Revise copy: clarify header")
    );
    assert_eq!(
        approval_extra_options(&custom),
        vec![
            AskOptionPick {
                number: 4,
                label: "Split into two issues".to_owned(),
                answer: "4".to_owned(),
            },
            AskOptionPick {
                number: 5,
                label: "Approve with follow-up".to_owned(),
                answer: "5".to_owned(),
            },
        ]
    );
}

#[test]
fn ui_state_resolves_ask_text_reply_for_approval_and_regular_asks() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.board.snapshot.asks = vec![
        AskRecord {
            id: "appr-1".to_owned(),
            repo: "drover-ui".to_owned(),
            issue: Some(50),
            kind: "design".to_owned(),
            question: "Approve design?".to_owned(),
            options: vec![
                "Park for later".to_owned(),
                "Revise copy".to_owned(),
                "Approve".to_owned(),
            ],
            images: vec![],
            status: "open".to_owned(),
            answer: None,
            answered_by: None,
            created_at: 100,
            answered_at: None,
        },
        AskRecord {
            id: "q-1".to_owned(),
            repo: "drover-ui".to_owned(),
            issue: Some(51),
            kind: "question".to_owned(),
            question: "Which DB?".to_owned(),
            options: vec!["SQLite".to_owned(), "Postgres".to_owned()],
            images: vec![],
            status: "open".to_owned(),
            answer: None,
            answered_by: None,
            created_at: 100,
            answered_at: None,
        },
    ];
    assert_eq!(ui.resolve_ask_text_reply("appr-1"), Err("say what to revise first"));
    ui.ask_drafts
        .insert("appr-1".to_owned(), "  use higher contrast  ".to_owned());
    assert_eq!(
        ui.resolve_ask_text_reply("appr-1"),
        Ok(Some("Revise copy: use higher contrast".to_owned()))
    );
    assert_eq!(ui.resolve_ask_text_reply("q-1"), Ok(None));
    ui.ask_drafts.insert("q-1".to_owned(), "  DuckDB  ".to_owned());
    assert_eq!(ui.resolve_ask_text_reply("q-1"), Ok(Some("DuckDB".to_owned())));
}

fn ask_answer_capturing_router(recorded: Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>) -> Router {
    with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(|| async { axum::Json(json!({"now": 100, "repos": []})) }),
            )
            .route("/api/v1/queue", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .route(
                "/api/v1/asks/{id}/answer",
                post(
                    move |Path(id): Path<String>, axum::Json(body): axum::Json<serde_json::Value>| {
                        let recorded = Arc::clone(&recorded);
                        async move {
                            recorded.lock().expect("lock").push((id.clone(), body.clone()));
                            axum::Json(json!({
                                "id": id,
                                "repo": "drover-ui",
                                "question": "mock",
                                "status": "answered",
                                "answer": body.get("choice").and_then(|v| v.as_str()).unwrap_or("")
                            }))
                        }
                    },
                ),
            ),
        true,
    )
}

async fn send_and_await_ask_answers(
    backend: &DesktopBackend,
    rx: &mut UnboundedReceiver<SessionEvent>,
    answers: &[(&str, String)],
) {
    for (id, choice) in answers {
        backend.answer_ask((*id).to_owned(), choice.clone(), "owner".to_owned());
    }
    let mut done = 0_usize;
    tokio::time::timeout(Duration::from_secs(15), async {
        while done < answers.len() {
            if let Some(msg) = rx.recv().await
                && let BackendEvent::AskAnswerFinished { result, .. } = msg.event
            {
                assert!(result.is_ok(), "ask answer failed: {result:?}");
                done += 1;
            }
        }
    })
    .await
    .expect("all ask answers finished");
}

#[test]
fn ask_answer_posts_exact_choice_contract_to_mock_server() {
    let rt = test_rt();
    let recorded: Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let base_url = rt.block_on(serve_router(ask_answer_capturing_router(Arc::clone(&recorded))));
    let (backend, mut rx, _ui) = connect_test_backend(&base_url);

    let opts = vec![
        "Approve and continue".to_owned(),
        "Request revisions".to_owned(),
        "Park issue".to_owned(),
        "Split issue".to_owned(),
    ];
    let expected = [
        (
            "ask-approve",
            approval_choice(&opts, ApprovalVerb::Approve, "").expect("approve"),
        ),
        (
            "ask-park",
            approval_choice(&opts, ApprovalVerb::Park, "").expect("park"),
        ),
        ("ask-extra", approval_extra_options(&opts)[0].answer.clone()),
        (
            "ask-revise",
            approval_choice(&opts, ApprovalVerb::Revise, "tighten padding").expect("revise"),
        ),
        (
            "ask-fallback",
            approval_choice(&[], ApprovalVerb::Approve, "").expect("fallback"),
        ),
        (
            "ask-regular-opt",
            ask_option_picks(&["One".to_owned(), "Two".to_owned()])[1]
                .answer
                .clone(),
        ),
    ];

    rt.block_on(send_and_await_ask_answers(&backend, &mut rx, &expected));

    let posted: HashMap<String, (String, String)> = recorded
        .lock()
        .expect("lock")
        .iter()
        .map(|(id, body)| {
            let choice = body["choice"].as_str().unwrap_or_default().to_owned();
            let actor = body["actor"].as_str().unwrap_or_default().to_owned();
            (id.clone(), (choice, actor))
        })
        .collect();
    for (id, want) in [
        ("ask-approve", "1"),
        ("ask-park", "3"),
        ("ask-extra", "4"),
        ("ask-revise", "Request revisions: tighten padding"),
        ("ask-fallback", "Approve and continue"),
        ("ask-regular-opt", "2"),
    ] {
        assert_eq!(posted.get(id), Some(&(want.to_owned(), "owner".to_owned())));
    }
}

fn make_queue_entry(repo: &str, issue: u64, position: i64, stage: IssueStage, title: &str) -> QueueEntry {
    QueueEntry {
        repo: repo.to_owned(),
        issue,
        position,
        round: 0,
        title: Some(title.to_owned()),
        stage,
        lane: None,
        pr_number: None,
        pr_url: None,
        pr_draft: false,
        issue_url: None,
        head_sha: None,
        failed_heads: Vec::new(),
        blocked_by: Vec::new(),
        waiting: None,
        last_verdict: None,
        workflow: drover_client::WorkflowState::default(),
        check: None,
        batch: None,
        checks_alone: None,
        updated_at: 100,
    }
}

type RankedGroup = (String, Vec<(u64, Option<usize>)>);

fn grouped_ranks(snapshot: &BoardSnapshot, epics: bool) -> Vec<RankedGroup> {
    let mut groups = Vec::new();
    for line in rails::lines(snapshot, &RepoView::default(), "", true, epics, |_| false) {
        match line {
            QueueLine::Epic { slug, .. } => groups.push((slug, Vec::new())),
            QueueLine::Issue(item, nest) => {
                if !nest.epic {
                    groups.push(("single".to_owned(), Vec::new()));
                }
                groups.last_mut().unwrap().1.push((item.entry.issue, item.rank));
            }
            QueueLine::Section(..) | QueueLine::Bundle { .. } => {}
        }
    }
    groups
}

fn epic_snapshot(queue: &[QueueEntry]) -> BoardSnapshot {
    let issue = |(number, label): (u64, &str)| -> FleetIssue {
        serde_json::from_value(serde_json::json!({
            "repo": "r", "number": number, "title": "", "labels": [label]
        }))
        .unwrap()
    };
    let labels = [
        (11, "EPIC:zebra"),
        (13, "epic:alpha"),
        (14, "epic:zebra"),
        (15, "epic:alpha"),
    ];
    BoardSnapshot {
        queue: queue.to_vec(),
        issues: labels.map(issue).to_vec(),
        ..BoardSnapshot::default()
    }
}

#[test]
fn queue_grouping_preserves_first_occurrence_priority_and_ranks() {
    let mut queue = vec![
        make_queue_entry("r", 9, 0, IssueStage::Impl, "Currently running"),
        make_queue_entry("r", 10, 1, IssueStage::Queued, "Top priority solo"),
        make_queue_entry("r", 11, 2, IssueStage::Queued, "Zebra first"),
        make_queue_entry("r", 12, 3, IssueStage::Queued, "Middle solo"),
        make_queue_entry("r", 13, 4, IssueStage::Queued, "Alpha first"),
        make_queue_entry("r", 14, 5, IssueStage::Queued, "Zebra second"),
        make_queue_entry("r", 15, 6, IssueStage::Queued, "Alpha second"),
        make_queue_entry("r", 16, 7, IssueStage::Merged, "Already merged"),
    ];
    let zebra_upper = vec!["EPIC:zebra".to_owned()];
    let zebra_lower = vec!["epic:zebra".to_owned()];
    let alpha_lower = vec!["epic:alpha".to_owned()];
    let labels_by_key: HashMap<String, &[String]> = HashMap::from([
        ("r#11".to_owned(), zebra_upper.as_slice()),
        ("r#13".to_owned(), alpha_lower.as_slice()),
        ("r#14".to_owned(), zebra_lower.as_slice()),
        ("r#15".to_owned(), alpha_lower.as_slice()),
    ]);

    let ranks = queue_ranks(&queue, "");
    assert_eq!(ranks.get("r#9"), None);
    assert_eq!(ranks.get("r#16"), None);
    assert_eq!(ranks.get("r#10"), Some(&1));
    assert_eq!(ranks.get("r#15"), Some(&6));

    let (active, queued) = partition_queue_sections(&queue, &labels_by_key, &RepoView::default(), "");
    assert_eq!(active.len(), 1);
    assert_eq!((active[0].entry.issue, active[0].rank), (9, None));

    assert_eq!(queued.len(), 6);
    let snapshot = epic_snapshot(&queue);
    let single = |issue, rank| ("single".to_owned(), vec![(issue, Some(rank))]);
    assert_eq!(
        grouped_ranks(&snapshot, true),
        vec![
            single(10, 1),
            ("zebra".to_owned(), vec![(11, Some(2)), (14, Some(5))]),
            single(12, 3),
            ("alpha".to_owned(), vec![(13, Some(4)), (15, Some(6))]),
        ]
    );
    let flat = (10..=15).zip(1..).map(|(issue, rank)| single(issue, rank));
    assert_eq!(grouped_ranks(&snapshot, false), flat.collect::<Vec<_>>());

    let (_, filtered) = partition_queue_sections(&queue, &labels_by_key, &RepoView::default(), "alpha");
    assert_eq!(
        filtered.iter().map(|i| (i.entry.issue, i.rank)).collect::<Vec<_>>(),
        vec![(13, Some(4)), (15, Some(6))]
    );
    queue.push(make_queue_entry("other", 1, 0, IssueStage::Queued, "Other repo item"));
    let other_ranks = queue_ranks(&queue, "other");
    assert_eq!(other_ranks.get("other#1"), Some(&1));
    assert_eq!(other_ranks.get("r#10"), None);
}

#[test]
fn issue_sheet_actions_match_web_48_eligibility_and_entry_precedence() {
    let active = make_queue_entry("r", 10, 0, IssueStage::Queued, "Queued issue");
    let merged = make_queue_entry("r", 11, 1, IssueStage::Merged, "Merged issue");
    let closed = make_queue_entry("r", 12, 2, IssueStage::Closed, "Closed issue");
    let none = IssueSheetActions {
        can_queue_act: false,
        can_remove: false,
        can_enqueue: false,
    };

    assert_eq!(
        issue_sheet_actions(Some(&active), "open", None),
        IssueSheetActions {
            can_queue_act: true,
            can_remove: true,
            can_enqueue: false,
        }
    );
    assert_eq!(
        issue_sheet_actions(Some(&active), "closed", None),
        IssueSheetActions {
            can_queue_act: false,
            can_remove: true,
            can_enqueue: false,
        }
    );
    for terminal in [&merged, &closed] {
        for state in ["open", "closed"] {
            assert_eq!(issue_sheet_actions(Some(terminal), state, None), none);
        }
    }
    assert_eq!(
        issue_sheet_actions(None, "open", None),
        IssueSheetActions {
            can_queue_act: false,
            can_remove: false,
            can_enqueue: true,
        }
    );
    assert_eq!(issue_sheet_actions(None, "open", Some(IssueStage::Merged)), none);
    assert_eq!(issue_sheet_actions(None, "closed", None), none);

    let mut stale_merged = make_queue_entry("r", 50, 0, IssueStage::Merged, "Old merged");
    stale_merged.updated_at = 200;
    let mut active_requeued = make_queue_entry("r", 50, 1, IssueStage::Impl, "Requeued");
    active_requeued.updated_at = 100;
    let mixed = vec![stale_merged, active_requeued];
    assert_eq!(
        pick_queue_entry(&mixed, "r", 50).map(|q| q.stage),
        Some(IssueStage::Impl)
    );
    assert_eq!(
        queue_map_by_key(&mixed).get("r#50").map(|q| q.stage),
        Some(IssueStage::Impl)
    );
}

#[test]
fn terminal_queue_entries_block_enqueue_and_prune_blockers_focus() {
    let active = make_queue_entry("r", 10, 0, IssueStage::Queued, "Queued issue");
    let mut merged = make_queue_entry("r", 11, 1, IssueStage::Merged, "Merged issue");
    merged.blocked_by = vec![99];

    let mk_host = |number: u64, title: &str| HostIssue {
        number,
        title: title.to_owned(),
        state: "open".to_owned(),
        labels: Vec::new(),
        body: String::new(),
        url: String::new(),
        created_at: 100,
    };
    let host_issues = [mk_host(11, "Merged open"), mk_host(13, "Unqueued")];
    let backlog = filter_backlog_issues(&host_issues, &[merged.clone()], "r", "");
    assert_eq!(backlog.iter().map(|i| i.number).collect::<Vec<_>>(), vec![13]);

    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.board.snapshot.queue = vec![merged, active];
    ui.board.snapshot.issues = vec![
        serde_json::from_value::<FleetIssue>(json!({
            "repo": "r", "number": 11, "title": "Merged", "state": "open",
            "labels": [], "body": "", "paused": false
        }))
        .expect("fleet issue"),
    ];
    assert!(!ui.begin_issue_enqueue("r", 11));

    ui.open_issue_sheet_for("r", 11);
    let Some(ActiveSheet::Issue(sheet)) = &ui.sheet else {
        panic!("expected issue sheet");
    };
    assert!(!sheet.blockers_open);
    assert!(!ui.is_input_valid(&InputTarget::IssueBlockers));

    ui.open_done_issue_sheet(&RecentDoneItem {
        repo: "r".to_owned(),
        issue: 77,
        title: Some("Recently merged".to_owned()),
        pr_number: Some(88),
        merge_sha: Some("abcdef1234".to_owned()),
        merged_at: 500,
    });
    let Some(ActiveSheet::Issue(done_sheet)) = &ui.sheet else {
        panic!("expected done issue sheet");
    };
    assert_eq!(done_sheet.stage, Some(IssueStage::Merged));
    assert!(!ui.issue_sheet_actions(done_sheet).can_enqueue);

    ui.open_issue_sheet_for("r", 10);
    if let Some(ActiveSheet::Issue(s)) = &mut ui.sheet {
        s.blockers_open = true;
    }
    ui.active_input = Some(InputTarget::IssueBlockers);
    assert!(ui.is_input_valid(&InputTarget::IssueBlockers));
    let mut next_board = ui.board.clone();
    next_board.snapshot.queue[1].stage = IssueStage::Merged;
    ui.apply_board_update(next_board);
    assert_eq!(ui.active_input, None);
}

fn with_quiet_stream(app: Router) -> Router {
    with_empty_meta_routes(app, false).route(
        "/api/v1/stream",
        get(|| async {
            std::future::pending::<()>().await;
            ([("content-type", "text/event-stream")], ": keepalive\n\n").into_response()
        }),
    )
}

pub(super) fn empty_quiet_board_router() -> Router {
    quiet_board_router(&json!([]))
}

pub(super) fn quiet_board_router(repos: &serde_json::Value) -> Router {
    let status = json!({"now": 1_700_000_000, "repos": repos});
    with_quiet_stream(
        Router::new()
            .route("/api/v1/status", get(|| async { axum::Json(status) }))
            .route("/api/v1/queue", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/done", get(|| async { axum::Json(json!([])) })),
    )
}

pub(super) async fn spawn_test_router(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        drop(axum::serve(listener, app).await);
    });
    format!("http://{addr}")
}

fn tick_event_rows(range: std::ops::RangeInclusive<i64>, repo: &str) -> Vec<serde_json::Value> {
    range
        .rev()
        .map(|seq| json!({"seq": seq, "ts": seq * 10, "repo": repo, "kind": "tick", "actor": "drover"}))
        .collect()
}

async fn wait_for_issue_action(
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    target_issue: u64,
    label: &str,
) -> Tone {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let BackendEvent::MutationFinished {
                mutation: mutation @ Mutation::Issue(_, issue),
                message,
                tone,
                close_sheet,
            } = msg.event
                && issue == target_issue
            {
                ui.finish_mutation(&mutation, message, tone, close_sheet);
                return tone;
            }
        }
        panic!("channel closed before {label}");
    })
    .await
    .expect(label)
}

async fn start_reorder_filter_server() -> (String, Arc<std::sync::Mutex<Vec<Vec<u64>>>>) {
    let reorders: Arc<std::sync::Mutex<Vec<Vec<u64>>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
    let reorders_post = Arc::clone(&reorders);
    let app = with_quiet_stream(
        Router::new()
            .route(
                "/api/v1/status",
                get(|| async { axum::Json(json!({"now": 1_700_000_000, "repos": []})) }),
            )
            .route(
                "/api/v1/queue",
                get(|| async {
                    axum::Json(json!([
                        {"repo": "r", "issue": 10, "position": 0, "stage": "merged", "title": "Merged #10"},
                        {"repo": "r", "issue": 11, "position": 1, "stage": "closed", "title": "Closed #11"},
                        {"repo": "r", "issue": 20, "position": 2, "stage": "queued", "title": "Active #20"},
                        {"repo": "r", "issue": 30, "position": 3, "stage": "queued", "title": "Active #30"}
                    ]))
                }),
            )
            .route(
                "/api/v1/queue/{repo}/reorder",
                post(move |axum::Json(body): axum::Json<serde_json::Value>| {
                    let log = Arc::clone(&reorders_post);
                    async move {
                        let order: Vec<u64> = body
                            .get("order")
                            .and_then(|v| v.as_array())
                            .map_or_default(|arr| arr.iter().filter_map(serde_json::Value::as_u64).collect());
                        log.lock().unwrap().push(order);
                        (StatusCode::OK, axum::Json(json!({"ok": true})))
                    }
                }),
            )
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/done", get(|| async { axum::Json(json!([])) })),
    );
    (spawn_test_router(app).await, reorders)
}

#[test]
fn queue_move_top_excludes_terminal_entries_and_rejects_non_active_targets() {
    let rt = test_rt();
    let (base_url, reorders) = rt.block_on(start_reorder_filter_server());
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let initial = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.queue.len() == 4,
            "initial mixed queue snapshot",
        )
        .await;
        ui.apply_board_update(initial);

        assert!(ui.begin_issue_action("r", 30));
        backend.queue_move_top("r".to_owned(), 30, "desktop".to_owned(), None);
        assert_eq!(
            wait_for_issue_action(&mut rx, &mut ui, 30, "reorder #30").await,
            Tone::Ok
        );
        assert_eq!(*reorders.lock().unwrap(), vec![vec![30, 20]]);

        for terminal_issue in [10_u64, 11] {
            assert!(ui.begin_issue_action("r", terminal_issue));
            backend.queue_move_top("r".to_owned(), terminal_issue, "desktop".to_owned(), None);
            let tone = wait_for_issue_action(&mut rx, &mut ui, terminal_issue, "terminal reorder").await;
            assert_eq!(tone, Tone::Bad);
            assert!(!ui.is_issue_action_busy("r", terminal_issue));
        }
        assert_eq!(
            reorders.lock().unwrap().len(),
            1,
            "terminal move-to-top must not issue HTTP reorder requests"
        );
    });
}

async fn start_gap_race_server() -> (String, Arc<AtomicBool>, Arc<Notify>, Arc<Notify>) {
    let gapped = Arc::new(AtomicBool::new(false));
    let page_entered = Arc::new(Notify::new());
    let release_page = Arc::new(Notify::new());

    let gapped_events = Arc::clone(&gapped);
    let entered_events = Arc::clone(&page_entered);
    let release_events = Arc::clone(&release_page);

    let app = empty_quiet_board_router().route(
        "/api/v1/events",
        get(move |Query(params): Query<HashMap<String, String>>| {
            let gapped = Arc::clone(&gapped_events);
            let entered = Arc::clone(&entered_events);
            let release = Arc::clone(&release_events);
            async move {
                let repo = params.get("repo").map_or("repo-a", String::as_str);
                let before_seq = params.get("before_seq").and_then(|s| s.parse::<i64>().ok());
                let rows = if before_seq == Some(96) {
                    entered.notify_one();
                    release.notified().await;
                    tick_event_rows(91..=95, repo)
                } else if before_seq == Some(496) {
                    tick_event_rows(491..=495, "repo-a")
                } else if gapped.load(Ordering::SeqCst) {
                    tick_event_rows(496..=500, "repo-a")
                } else {
                    tick_event_rows(96..=100, "repo-a")
                };
                axum::Json(serde_json::Value::Array(rows))
            }
        }),
    );
    (spawn_test_router(app).await, gapped, page_entered, release_page)
}

async fn wait_for_stale_older_events(
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    min_seq: i64,
    expected_gen: u64,
) {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            match msg.event {
                BackendEvent::BoardUpdated(st) => {
                    assert!(
                        st.snapshot.events.iter().all(|e| e.seq >= min_seq),
                        "stale pre-gap page must never be merged into BoardState"
                    );
                    ui.apply_board_update(*st);
                }
                BackendEvent::OlderEventsLoaded(resp) => {
                    assert!(resp.stale, "delayed pre-gap response must be marked stale");
                    assert_eq!(resp.history_gen, expected_gen);
                    ui.apply_older_events_response(resp);
                    return;
                }
                _ => {}
            }
        }
        panic!("channel closed before stale OlderEventsLoaded");
    })
    .await
    .expect("stale OlderEventsLoaded");
}

#[test]
fn stale_older_events_page_is_dropped_after_sequence_gap_refresh() {
    let rt = test_rt();
    let (base_url, gapped, page_entered, release_page) = rt.block_on(start_gap_race_server());
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let initial = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.events.first().map(|e| e.seq) == Some(100),
            "initial pre-gap snapshot",
        )
        .await;
        ui.apply_board_update(initial);
        let gen_before_gap = ui.board.events_history_gen;
        assert_eq!(gen_before_gap, 1);

        assert!(ui.begin_load_older_events(96));
        backend.load_older_events(
            EventScope::default(),
            96,
            ui.prefs.max_paginated_events,
            gen_before_gap,
            ui.events_fallback_limit,
        );
        tokio::time::timeout(Duration::from_secs(15), page_entered.notified())
            .await
            .expect("older page entered server");

        gapped.store(true, Ordering::SeqCst);
        backend.refresh();
        let after_gap = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.events.first().map(|e| e.seq) == Some(500),
            "post-gap snapshot",
        )
        .await;
        ui.apply_board_update(after_gap);
        assert_eq!(ui.board.events_history_gen, gen_before_gap + 1);
        assert!(!ui.is_loading_older_events());

        release_page.notify_one();
        wait_for_stale_older_events(&mut rx, &mut ui, 496, gen_before_gap).await;
        let seqs_after_stale: Vec<i64> = ui.board.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs_after_stale, vec![500, 499, 498, 497, 496]);

        assert!(ui.begin_load_older_events(496));
        backend.load_older_events(
            EventScope::default(),
            496,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.events_fallback_limit,
        );
        wait_for_older_events_page(&mut rx, &mut ui, "post-gap older page").await;
        let seqs_after_next: Vec<i64> = ui.board.snapshot.events.iter().map(|e| e.seq).collect();
        assert_eq!(seqs_after_next, (491..=500).rev().collect::<Vec<_>>());
    });
}

type RecordedEventQueries = Arc<std::sync::Mutex<Vec<(Option<String>, Option<usize>, Option<i64>)>>>;

async fn start_older_server_ignoring_before_seq(total_events: i64) -> (String, RecordedEventQueries) {
    let seen_queries: RecordedEventQueries = Arc::new(std::sync::Mutex::new(Vec::new()));
    let queries_get = Arc::clone(&seen_queries);

    let app = empty_quiet_board_router().route(
        "/api/v1/events",
        get(move |Query(params): Query<HashMap<String, String>>| {
            let log = Arc::clone(&queries_get);
            async move {
                let repo = params.get("repo").cloned();
                let limit = params.get("limit").and_then(|s| s.parse::<usize>().ok());
                let before_seq = params.get("before_seq").and_then(|s| s.parse::<i64>().ok());
                log.lock().unwrap().push((repo.clone(), limit, before_seq));

                let take = limit.unwrap_or(150).min(500);
                let rows: Vec<_> = (1..=total_events)
                    .rev()
                    .filter(|seq| {
                        let ev_repo = if seq % 2 == 0 { "repo-a" } else { "repo-b" };
                        repo.as_deref().is_none_or(|r| r == ev_repo)
                    })
                    .take(take)
                    .map(|seq| {
                        let ev_repo = if seq % 2 == 0 { "repo-a" } else { "repo-b" };
                        json!({"seq": seq, "ts": seq * 10, "repo": ev_repo, "kind": "tick", "actor": "drover"})
                    })
                    .collect();
                axum::Json(serde_json::Value::Array(rows))
            }
        }),
    );
    (spawn_test_router(app).await, seen_queries)
}

fn setup_older_server_ignoring_before_seq(
    rt: &tokio::runtime::Runtime,
    total_events: i64,
) -> (
    DesktopBackend,
    UnboundedReceiver<SessionEvent>,
    UiState,
    RecordedEventQueries,
) {
    let (base_url, seen_queries) = rt.block_on(start_older_server_ignoring_before_seq(total_events));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);
    let initial = rt.block_on(wait_for_session_board(
        &mut rx,
        &ui,
        |st| st.snapshot.events.len() == 150,
        "initial 150 events from older server",
    ));
    ui.apply_board_update(initial);
    seen_queries.lock().unwrap().clear();
    (backend, rx, ui, seen_queries)
}

#[test]
fn load_older_events_falls_back_when_older_server_ignores_before_seq() {
    assert!(page_honours_before_seq(&[], 100));
    assert!(page_honours_before_seq(&[make_seq_event(99, "r")], 100));
    assert!(!page_honours_before_seq(&[make_seq_event(100, "r")], 100));
    assert_eq!(next_fallback_events_limit(0), 300);
    assert_eq!(next_fallback_events_limit(300), 450);
    assert_eq!(next_fallback_events_limit(450), FALLBACK_EVENTS_LIMIT_MAX);

    let rt = test_rt();
    let (backend, mut rx, mut ui, seen_queries) = setup_older_server_ignoring_before_seq(&rt, 400);

    rt.block_on(async {
        assert_eq!(ui.oldest_events_seq(), Some(251));

        assert!(ui.begin_load_older_events(251));
        backend.load_older_events(
            EventScope::default(),
            251,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.events_fallback_limit,
        );
        wait_for_older_events_page(&mut rx, &mut ui, "older-server fallback page 1").await;
        assert_eq!(ui.board.snapshot.events.len(), 300);
        assert_eq!(ui.oldest_events_seq(), Some(101));
        assert_eq!(ui.events_fallback_limit, 300);
        assert!(!ui.events_exhausted);
        assert_eq!(
            *seen_queries.lock().unwrap(),
            vec![(None, Some(150), Some(251)), (None, Some(300), None)]
        );
        seen_queries.lock().unwrap().clear();

        assert!(ui.begin_load_older_events(101));
        backend.load_older_events(
            EventScope::default(),
            101,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.events_fallback_limit,
        );
        wait_for_older_events_page(&mut rx, &mut ui, "older-server fallback page 2").await;
        assert_eq!(ui.board.snapshot.events.len(), 400);
        assert_eq!(ui.oldest_events_seq(), Some(1));
        assert!(ui.events_exhausted);
        assert!(!ui.events_cap_reached);
        assert_eq!(*seen_queries.lock().unwrap(), vec![(None, Some(450), None)]);
    });
}

#[test]
fn repo_filtered_load_older_events_falls_back_on_older_server_and_caps_at_500() {
    let rt = test_rt();
    let (backend, mut rx, mut ui, seen_queries) = setup_older_server_ignoring_before_seq(&rt, 1_200);

    rt.block_on(async {
        ui.select_repo("repo-a");
        assert_eq!(ui.events_in_view().len(), 75);

        let cursor = ui.oldest_events_seq().expect("cursor");
        assert!(ui.begin_load_older_events(cursor));
        backend.load_older_events(
            repo_scope("repo-a"),
            cursor,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.events_fallback_limit,
        );
        wait_for_older_events_page(&mut rx, &mut ui, "repo-a fallback page 1").await;
        assert_eq!(ui.events_in_view().len(), 300);
        assert!(!ui.events_exhausted);
        assert_eq!(ui.events_fallback_limit, 300);

        for (expected_len, expected_exhausted) in [(450, false), (500, true)] {
            let next_cursor = ui.oldest_events_seq().expect("cursor");
            assert!(ui.begin_load_older_events(next_cursor));
            backend.load_older_events(
                repo_scope("repo-a"),
                next_cursor,
                ui.prefs.max_paginated_events,
                ui.board.events_history_gen,
                ui.events_fallback_limit,
            );
            wait_for_older_events_page(&mut rx, &mut ui, "repo-a fallback widen").await;
            assert_eq!(ui.events_in_view().len(), expected_len);
            assert_eq!(ui.events_exhausted, expected_exhausted);
        }
        assert_eq!(
            seen_queries
                .lock()
                .unwrap()
                .iter()
                .map(|(_, lim, before)| (*lim, before.is_some()))
                .collect::<Vec<_>>(),
            vec![
                (Some(150), true),
                (Some(300), false),
                (Some(450), false),
                (Some(500), false)
            ]
        );
    });
}

#[test]
fn older_server_fallback_pagination_survives_repo_filter_round_trip() {
    let rt = test_rt();
    let (backend, mut rx, mut ui, seen_queries) = setup_older_server_ignoring_before_seq(&rt, 400);

    rt.block_on(async {
        assert!(ui.begin_load_older_events(251));
        backend.load_older_events(
            EventScope::default(),
            251,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.effective_events_fallback_limit(),
        );
        wait_for_older_events_page(&mut rx, &mut ui, "all-repos fallback page 1").await;
        assert_eq!(ui.board.snapshot.events.len(), 300);
        assert_eq!(ui.events_fallback_limit, 300);
        assert!(!ui.events_exhausted);

        ui.select_repo("repo-a");
        assert_eq!(ui.events_fallback_limit, 0);
        ui.clear_repo_filter();
        assert_eq!(ui.events_fallback_limit, 300);
        assert_eq!(ui.effective_events_fallback_limit(), 300);
        seen_queries.lock().unwrap().clear();

        assert!(ui.begin_load_older_events(101));
        backend.load_older_events(
            EventScope::default(),
            101,
            ui.prefs.max_paginated_events,
            ui.board.events_history_gen,
            ui.effective_events_fallback_limit(),
        );
        wait_for_older_events_page(&mut rx, &mut ui, "all-repos fallback page 2 after filter switch").await;
        assert_eq!(ui.board.snapshot.events.len(), 400);
        assert_eq!(ui.oldest_events_seq(), Some(1));
        assert!(ui.events_exhausted);
        assert_eq!(*seen_queries.lock().unwrap(), vec![(None, Some(450), None)]);

        ui.select_repo("repo-a");
        assert_eq!(ui.events_in_view().len(), 200);
        assert_eq!(ui.events_fallback_limit, 200);
        assert_eq!(ui.effective_events_fallback_limit(), 200);

        ui.on_reconnect(ui.session_id + 1);
        assert_eq!(ui.events_fallback_limit, 0);
        ui.clear_repo_filter();
        assert_eq!(ui.events_fallback_limit, 0);
        assert_eq!(ui.effective_events_fallback_limit(), 0);
    });
}

fn make_test_ask(id: &str, status: &str, answered_at: Option<i64>) -> AskRecord {
    AskRecord {
        id: id.to_owned(),
        repo: "drover-ui".to_owned(),
        issue: Some(50),
        kind: "question".to_owned(),
        question: "Proceed?".to_owned(),
        options: vec![],
        images: vec![],
        status: status.to_owned(),
        answer: answered_at.map(|_| "yes".to_owned()),
        answered_by: answered_at.map(|_| "other-client".to_owned()),
        created_at: 100,
        answered_at,
    }
}

fn board_with_repos(names: &[&str]) -> BoardState {
    let repos: Vec<_> = names
        .iter()
        .map(|name| json!({"name": name, "paused": false}))
        .collect();
    let mut board = BoardState::default();
    board.snapshot.status =
        Some(serde_json::from_value(json!({"now": 100, "repos": repos})).expect("valid status snapshot"));
    board
}

fn new_issue_form(ui: &UiState) -> &NewIssueState {
    match &ui.sheet {
        Some(ActiveSheet::NewIssue(form)) => form,
        other => panic!("expected NewIssue sheet, got {other:?}"),
    }
}

fn new_issue_form_mut(ui: &mut UiState) -> &mut NewIssueState {
    match &mut ui.sheet {
        Some(ActiveSheet::NewIssue(form)) => form,
        other => panic!("expected NewIssue sheet, got {other:?}"),
    }
}

#[test]
fn reconnect_clears_server_filters_and_selections() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.apply_board_update(board_with_repos(&["alpha", "shared"]));
    ui.select_repo("alpha");
    ui.queue_filter = QueueFilter::Queued;
    ui.search = "old-search".to_owned();
    ui.event_filter = EventFilter::Merges;
    ui.epic_collapsed.insert("legacy-epic".to_owned());

    ui.open_new_issue_sheet();
    let form = new_issue_form_mut(&mut ui);
    assert_eq!(form.repo, "alpha");
    form.title = "Server A issue".to_owned();
    assert!(ui.can_submit_new_issue(new_issue_form(&ui)));

    ui.apply_settings_reconnect("http://127.0.0.1:7781".to_owned(), String::new(), None, 2);
    assert_eq!(ui.repo_filter, RepoFilter::Active);
    assert_eq!(ui.queue_filter, QueueFilter::All);
    assert_eq!(ui.search, "");
    assert_eq!(ui.event_filter, EventFilter::All);
    assert!(ui.epic_collapsed.is_empty());
    assert_eq!(ui.default_repo(), None);
}

#[test]
fn new_issue_validates_repo_across_reconnect() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.apply_board_update(board_with_repos(&["alpha", "shared"]));
    ui.select_repo("alpha");
    ui.apply_settings_reconnect("http://127.0.0.1:7781".to_owned(), String::new(), None, 2);

    ui.open_new_issue_sheet();
    {
        let form = new_issue_form_mut(&mut ui);
        assert_eq!(form.repo, "");
        form.title = "Early draft".to_owned();
    }
    assert!(!ui.can_submit_new_issue(new_issue_form(&ui)));
    assert!(ui.begin_new_issue_submit().is_none());
    assert_eq!(ui.toast.current().map(|t| t.tone), Some(Tone::Bad));

    ui.apply_board_update(board_with_repos(&["beta"]));
    assert_eq!(new_issue_form(&ui).repo, "beta");
    assert!(ui.can_submit_new_issue(new_issue_form(&ui)));

    new_issue_form_mut(&mut ui).repo = "alpha".to_owned();
    assert!(!ui.can_submit_new_issue(new_issue_form(&ui)));
    ui.toast.dismiss();
    assert!(ui.begin_new_issue_submit().is_none());
    assert_eq!(ui.toast.current().map(|t| t.tone), Some(Tone::Bad));

    ui.select_repo("alpha");
    assert_eq!(ui.default_repo().as_deref(), Some("beta"));

    {
        let form = new_issue_form_mut(&mut ui);
        assert!(!form.submitting);
        form.repo = "beta".to_owned();
    }
    assert!(ui.can_submit_new_issue(new_issue_form(&ui)));
    let (repo, req, _) = ui.begin_new_issue_submit().expect("valid Server B repo allowed");
    assert_eq!(repo, "beta");
    assert_eq!(req.title, "Early draft");
}

#[test]
fn closed_or_removed_ask_prunes_ask_reply_keyboard_focus() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let mut board = BoardState::default();
    board.snapshot.asks = vec![
        make_test_ask("ask-1", "open", None),
        make_test_ask("ask-2", "open", None),
    ];
    ui.apply_board_update(board);

    let ask1_target = InputTarget::AskReply("ask-1".to_owned());
    assert!(ui.is_input_valid(&ask1_target));
    assert!(!ui.is_input_valid(&InputTarget::AskReply("ask-unknown".to_owned())));
    ui.active_input = Some(ask1_target.clone());

    let mut unrelated_closed = BoardState::default();
    unrelated_closed.snapshot.asks = vec![
        make_test_ask("ask-1", "open", None),
        make_test_ask("ask-2", "answered", Some(200)),
    ];
    ui.apply_board_update(unrelated_closed);
    assert_eq!(ui.active_input, Some(ask1_target.clone()));

    let mut ask1_answered = BoardState::default();
    ask1_answered.snapshot.asks = vec![make_test_ask("ask-1", "answered", Some(201))];
    ui.apply_board_update(ask1_answered);
    assert!(!ui.is_input_valid(&ask1_target));
    assert_eq!(ui.active_input, None);

    let mut ask3_open = BoardState::default();
    ask3_open.snapshot.asks = vec![make_test_ask("ask-3", "open", None)];
    ui.apply_board_update(ask3_open);
    let ask3_target = InputTarget::AskReply("ask-3".to_owned());
    ui.active_input = Some(ask3_target.clone());
    assert!(ui.is_input_valid(&ask3_target));

    ui.apply_board_update(BoardState::default());
    assert!(!ui.is_input_valid(&ask3_target));
    assert_eq!(ui.active_input, None);
}

#[test]
fn snoozed_ask_schedules_expiry_delay_and_triggers_redraw_on_quiet_board() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    assert_eq!(ui.next_snooze_expiry_delay(1_000), None);
    assert!(!ui.needs_periodic_redraw(1_000));

    ui.snooze_ask("ask-a", 1_000);
    ui.snooze_ask("ask-b", 1_200);
    assert_eq!(
        ui.next_snooze_expiry_delay(1_000),
        Some(Duration::from_secs(u64::try_from(ASK_SNOOZE_SECS).expect("positive")))
    );
    assert_eq!(ui.next_snooze_expiry_delay(1_500), Some(Duration::from_secs(400)));
    assert!(!ui.needs_periodic_redraw(1_500));
    assert!(!ui.needs_periodic_redraw(1_899));
    assert_eq!(ui.next_snooze_expiry_delay(1_899), Some(Duration::from_secs(1)));

    assert!(ui.needs_periodic_redraw(1_900));
    assert!(!ui.is_ask_snoozed("ask-a", 1_900));
    assert!(ui.is_ask_snoozed("ask-b", 1_900));
    assert_eq!(ui.next_snooze_expiry_delay(1_900), Some(Duration::from_secs(200)));
    assert!(!ui.needs_periodic_redraw(1_900));

    assert!(ui.needs_periodic_redraw(2_100));
    assert!(!ui.is_ask_snoozed("ask-b", 2_100));
    assert_eq!(ui.next_snooze_expiry_delay(2_100), None);
    assert!(!ui.needs_periodic_redraw(2_100));

    ui.snooze_ask("ask-c", 3_000);
    assert!(ui.next_snooze_expiry_delay(3_000).is_some());
    ui.unsnooze_all();
    assert_eq!(ui.next_snooze_expiry_delay(3_000), None);
}

#[test]
fn job_countdown_and_due_changes_trigger_periodic_redraw_on_quiet_board() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let mut board = BoardState::default();
    board.snapshot.jobs = Some(vec![JobInfo {
        repo: "drover-ui".to_owned(),
        job: "nightly".to_owned(),
        enabled: true,
        interval_secs: 3600,
        last_run_at: Some(9_000),
        next_run_at: Some(13_600),
        ..JobInfo::default()
    }]);
    ui.apply_board_update(board.clone());

    assert!(ui.needs_periodic_redraw(10_000));
    assert!(ui.needs_periodic_redraw(10_020));
    assert!(!ui.needs_periodic_redraw(10_030));
    assert!(ui.needs_periodic_redraw(10_080));
    assert!(!ui.needs_periodic_redraw(10_081));
    assert!(ui.needs_periodic_redraw(13_600));
    assert!(!ui.needs_periodic_redraw(13_610));

    ui.apply_board_update(board);
    assert!(ui.needs_periodic_redraw(13_610));
    assert!(!ui.needs_periodic_redraw(13_615));

    ui.apply_board_update(BoardState::default());
    assert!(!ui.needs_periodic_redraw(14_000));
}

#[test]
fn overlapping_sequence_reset_invalidates_outstanding_pagination_and_drops_obsolete_events() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let make_board = |start: i64, end: i64, history_gen: u64| -> BoardState {
        let mut board = BoardState {
            events_history_gen: history_gen,
            ..BoardState::default()
        };
        board.snapshot.events = (start..=end)
            .rev()
            .map(|seq| make_seq_event(seq, "drover-ui"))
            .collect();
        board
    };

    ui.apply_board_update(make_board(1, 100, 0));
    ui.select_repo("drover-ui");
    ui.repo_older_events.push(make_seq_event(0, "drover-ui"));
    assert!(ui.begin_load_older_events(1));
    assert_eq!(ui.events_loading_before, Some(1));

    ui.apply_board_update(make_board(1, 10, 1));
    assert_eq!(ui.events_loading_before, None);
    assert_eq!(ui.repo_older_events, Vec::new());
    assert!(!ui.events_exhausted);
    let seqs: Vec<i64> = ui.board.snapshot.events.iter().map(|ev| ev.seq).collect();
    assert_eq!(seqs, (1..=10).rev().collect::<Vec<_>>());

    ui.apply_older_events_response(crate::model::controller::OlderEventsResponse {
        scope: repo_scope("drover-ui"),
        before_seq: 1,
        history_gen: 0,
        stale: false,
        exhausted: false,
        cap_reached: false,
        next_fallback_limit: None,
        cursor: None,
        reached: None,
        page: vec![make_seq_event(0, "drover-ui")],
        failed: None,
    });
    assert_eq!(ui.repo_older_events, Vec::new());

    assert!(ui.begin_load_older_events(1));
    ui.repo_older_events.push(make_seq_event(0, "drover-ui"));
    ui.apply_board_update(make_board(1, 4, 1));
    assert_eq!(ui.events_loading_before, None);
    assert_eq!(ui.repo_older_events, Vec::new());
}

#[test]
fn new_issue_and_inflight_forms_disable_editing_and_focus_while_submitting() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let mut board = BoardState::default();
    board.snapshot.status = Some(
        serde_json::from_value(json!({
            "repos": [{ "name": "drover-ui" }]
        }))
        .expect("status snapshot"),
    );
    board.snapshot.asks = vec![make_test_ask("ask-1", "open", None)];
    ui.apply_board_update(board);

    ui.open_new_issue_sheet();
    if let Some(ActiveSheet::NewIssue(form)) = &mut ui.sheet {
        form.title = "Trackpad scene navigation".to_owned();
        form.labels = "feat".to_owned();
        form.body = "Full body".to_owned();
    }
    assert!(ui.focus_input(InputTarget::NewIssueTitle));
    assert_eq!(ui.active_input, Some(InputTarget::NewIssueTitle));

    let (_repo, _req, sheet_id) = ui.begin_new_issue_submit().expect("valid submission");
    assert_eq!(ui.active_input, None);
    assert!(!ui.focus_input(InputTarget::NewIssueTitle));
    assert!(!ui.focus_input(InputTarget::NewIssueLabels));
    assert!(!ui.focus_input(InputTarget::NewIssueBody));
    assert!(!ui.is_input_valid(&InputTarget::NewIssueTitle));
    assert!(!ui.is_input_valid(&InputTarget::NewIssueLabels));
    assert!(!ui.is_input_valid(&InputTarget::NewIssueBody));
    assert_eq!(ui.active_input, None);

    ui.finish_new_issue_submit(Some(sheet_id), Err("500 error".to_owned()));
    assert!(ui.focus_input(InputTarget::NewIssueTitle));
    assert!(ui.focus_input(InputTarget::NewIssueLabels));
    assert!(ui.focus_input(InputTarget::NewIssueBody));

    ui.close_sheet();
    let ask_target = InputTarget::AskReply("ask-1".to_owned());
    assert!(ui.focus_input(ask_target.clone()));
    assert!(ui.begin_ask_answer("ask-1"));
    assert_eq!(ui.active_input, None);
    assert!(!ui.focus_input(ask_target.clone()));
    ui.finish_ask_answer("ask-1", Err("offline".to_owned()));
    assert!(ui.focus_input(ask_target));
}

fn silent_sse_route(stream_hits: Arc<AtomicU64>, on_connect: Option<Arc<AtomicBool>>) -> Router {
    Router::new().route(
        "/api/v1/stream",
        get(move || {
            let hits = Arc::clone(&stream_hits);
            let flag = on_connect.clone();
            async move {
                hits.fetch_add(1, Ordering::SeqCst);
                if let Some(f) = flag {
                    f.store(true, Ordering::SeqCst);
                }
                Sse::new(stream::pending::<Result<Event, Infallible>>()).into_response()
            }
        }),
    )
}

#[test]
fn startup_silent_sse_stream_recovers_after_failed_initial_fetch() {
    let rt = test_rt();
    let status_hits = Arc::new(AtomicU64::new(0));
    let stream_hits = Arc::new(AtomicU64::new(0));
    let status_hits_route = Arc::clone(&status_hits);

    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(move || {
                    let hits = Arc::clone(&status_hits_route);
                    async move {
                        if hits.fetch_add(1, Ordering::SeqCst) == 0 {
                            return (StatusCode::INTERNAL_SERVER_ERROR, "transient startup error").into_response();
                        }
                        axum::Json(json!({"now": 200, "repos": [{"name": "drover-ui", "paused": false}]}))
                            .into_response()
                    }
                }),
            )
            .route(
                "/api/v1/queue",
                get(|| async {
                    axum::Json(json!({
                        "items": [{"repo": "drover-ui", "issue": 77, "position": 0, "stage": "queued", "round": 0}],
                        "recent_done": [],
                        "done_hours": 24
                    }))
                }),
            )
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .merge(silent_sse_route(Arc::clone(&stream_hits), None)),
        false,
    );
    let base_url = rt.block_on(serve_router(app));
    let (_backend, mut rx, ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let board = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.connection == ConnectionState::Live && st.snapshot.queue.iter().any(|q| q.issue == 77),
            "post-subscribe recovery snapshot on silent stream",
        )
        .await;
        assert_eq!(
            board.snapshot.queue.iter().map(|q| q.issue).collect::<Vec<_>>(),
            vec![77]
        );
        assert_eq!(stream_hits.load(Ordering::SeqCst), 1);
        assert!(status_hits.load(Ordering::SeqCst) >= 2);
    });
}

#[test]
fn startup_silent_sse_stream_catches_update_during_initial_fetch_to_subscribe_gap() {
    let rt = test_rt();
    let stream_hits = Arc::new(AtomicU64::new(0));
    let subscribed = Arc::new(AtomicBool::new(false));
    let subscribed_queue = Arc::clone(&subscribed);
    let subscribed_status = Arc::clone(&subscribed);

    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(move || {
                    let sub = Arc::clone(&subscribed_status);
                    async move {
                        let now = if sub.load(Ordering::SeqCst) { 250 } else { 150 };
                        axum::Json(json!({"now": now, "repos": [{"name": "drover-ui", "paused": false}]}))
                    }
                }),
            )
            .route(
                "/api/v1/queue",
                get(move || {
                    let sub = Arc::clone(&subscribed_queue);
                    async move {
                        let issue = if sub.load(Ordering::SeqCst) { 20 } else { 10 };
                        axum::Json(json!({
                            "items": [{"repo": "drover-ui", "issue": issue, "position": 0, "stage": "queued", "round": 0}],
                            "recent_done": [],
                            "done_hours": 24
                        }))
                    }
                }),
            )
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .merge(silent_sse_route(Arc::clone(&stream_hits), Some(subscribed))),
        false,
    );
    let base_url = rt.block_on(serve_router(app));
    let (_backend, mut rx, ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let board = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.connection == ConnectionState::Live && st.snapshot.queue.iter().any(|q| q.issue == 20),
            "post-subscribe gap update on silent stream",
        )
        .await;
        assert_eq!(
            board.snapshot.queue.iter().map(|q| q.issue).collect::<Vec<_>>(),
            vec![20]
        );
        assert_eq!(stream_hits.load(Ordering::SeqCst), 1);
    });
}

fn open_test_lane_tail(ui: &mut UiState, name: &str) -> u64 {
    ui.open_lane_tail(name.to_owned())
}

#[test]
fn lane_sheet_asks_for_renewed_confirmation_after_a_state_change() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let first = LaneInfo {
        name: "drv-1".to_owned(),
        state: "running".to_owned(),
        since: Some(100),
        ..LaneInfo::default()
    };
    ui.board.snapshot.lanes = vec![first.clone()];
    open_test_lane_tail(&mut ui, "drv-1");
    assert!(!ui.review_lane_tail_change());
    let mut next = ui.board.clone();
    next.snapshot.lanes = vec![LaneInfo {
        state: "blocked".to_owned(),
        since: Some(150),
        ..first
    }];
    ui.apply_board_update(next);
    if let Some(ActiveSheet::LaneTail(lt)) = &mut ui.sheet {
        lt.kill_confirm = true;
    }
    assert!(ui.review_lane_tail_change());
    assert!(ui.toast.current().is_some_and(|t| t.text.contains("blocked")));
    assert!(matches!(&ui.sheet, Some(ActiveSheet::LaneTail(lt)) if !lt.kill_confirm
        && lt.run.controllable_as_seen(&ui.board.snapshot.lanes)));
    assert!(!ui.review_lane_tail_change());
}

fn open_test_backlog(ui: &mut UiState, repo: &str) -> u64 {
    ui.open_sheet(ActiveSheet::Backlog(BacklogSheetState {
        spike: false,
        repo: repo.to_owned(),
        search: String::new(),
        loading: true,
        error: None,
        issues: Vec::new(),
        enqueuing: HashSet::new(),
        queued_now: HashSet::new(),
    }))
}

fn open_test_event_sheet(ui: &mut UiState, seq: i64) -> u64 {
    ui.open_sheet(ActiveSheet::Event(Box::new(EventSheetState {
        event: make_seq_event(seq, "drover-ui"),
        pr_loading: true,
        pr: None,
        pr_error: None,
        diff_expanded: true,
        diff_loading: true,
        diff: None,
        diff_error: None,
        raw_json_expanded: false,
    })))
}

fn make_test_host_issue(number: u64, title: &str) -> HostIssue {
    HostIssue {
        number,
        title: title.to_owned(),
        state: "open".to_owned(),
        body: String::new(),
        labels: Vec::new(),
        url: String::new(),
        created_at: 0,
    }
}

fn make_test_host_pr(number: u64, title: &str) -> HostPr {
    HostPr {
        number,
        issue: None,
        title: title.to_owned(),
        state: "open".to_owned(),
        draft: false,
        mergeable: true,
        url: String::new(),
        head_branch: "feat".to_owned(),
        base_branch: "staging".to_owned(),
        head_sha: "abc".to_owned(),
        body: String::new(),
    }
}

fn verify_reopened_lightbox_and_setup(ui: &mut UiState) {
    let (lb1, _) = ui.open_lightbox("ask-1".to_owned(), vec!["img.png".to_owned()], 0);
    ui.lightbox = None;
    let (lb2, _) = ui.open_lightbox("ask-1".to_owned(), vec!["img.png".to_owned()], 0);
    assert!(ui.handle_ask_image_loaded(lb2, "ask-1", "img.png", Ok(b"fresh-png".to_vec())));
    assert!(!ui.handle_ask_image_loaded(lb1, "ask-1", "img.png", Ok(b"stale-png".to_vec())));
    assert_eq!(
        ui.lightbox
            .as_ref()
            .and_then(|lb| lb.loaded.get("img.png"))
            .map(Vec::as_slice),
        Some(b"fresh-png".as_slice())
    );

    let setup1 = ui.open_sheet(ActiveSheet::Setup {
        filter: SetupFilter::All,
        busy: true,
    });
    ui.close_sheet();
    let _setup2 = ui.open_sheet(ActiveSheet::Setup {
        filter: SetupFilter::All,
        busy: true,
    });
    ui.finish_setup_refresh(Some(setup1), false, Ok(SetupSnapshot::default()));
    assert!(matches!(ui.sheet, Some(ActiveSheet::Setup { busy: true, .. })));
}

fn verify_reopened_lane_tail_and_backlog(ui: &mut UiState) {
    let gen1 = open_test_lane_tail(ui, "drv-1");
    ui.close_sheet();
    let gen2 = open_test_lane_tail(ui, "drv-1");
    assert!(!ui.handle_lane_tail_loaded(gen1, "drv-1", Ok("stale tail".to_owned())));
    assert!(matches!(&ui.sheet, Some(ActiveSheet::LaneTail(lt)) if lt.loading && lt.tail.is_none()));
    assert!(ui.handle_lane_tail_loaded(gen2, "drv-1", Ok("fresh tail".to_owned())));
    assert!(!ui.handle_lane_tail_loaded(gen1, "drv-1", Err("stale error".to_owned())));
    assert!(
        matches!(&ui.sheet, Some(ActiveSheet::LaneTail(lt)) if lt.tail.as_deref() == Some("fresh tail") && lt.error.is_none())
    );

    let gen1 = open_test_backlog(ui, "drover-ui");
    ui.close_sheet();
    let gen2 = open_test_backlog(ui, "drover-ui");
    assert!(ui.handle_backlog_loaded(gen2, "drover-ui", Ok(vec![make_test_host_issue(2, "fresh")])));
    assert!(!ui.handle_backlog_loaded(gen1, "drover-ui", Ok(vec![make_test_host_issue(1, "stale")])));
    assert!(
        matches!(&ui.sheet, Some(ActiveSheet::Backlog(bl)) if bl.issues.len() == 1 && bl.issues[0].title == "fresh")
    );
}

fn verify_reopened_event_and_issue(ui: &mut UiState) {
    let gen1 = open_test_event_sheet(ui, 42);
    ui.close_sheet();
    let gen2 = open_test_event_sheet(ui, 42);
    assert!(ui.handle_event_pr_loaded(gen2, 42, Ok(Some(make_test_host_pr(99, "fresh PR")))));
    assert!(!ui.handle_event_pr_loaded(gen1, 42, Ok(Some(make_test_host_pr(99, "stale PR")))));
    assert!(ui.handle_event_diff_loaded(gen2, 42, Ok("+fresh diff".to_owned())));
    assert!(!ui.handle_event_diff_loaded(gen1, 42, Ok("+stale diff".to_owned())));
    assert!(matches!(
        &ui.sheet,
        Some(ActiveSheet::Event(ev))
            if ev.pr.as_ref().map(|p| p.title.as_str()) == Some("fresh PR")
                && ev.diff.as_ref().map(|d| d.raw.as_str()) == Some("+fresh diff")
    ));

    let gen1 = ui.open_issue_sheet_for("drover-ui", 50);
    ui.close_sheet();
    let gen2 = ui.open_issue_sheet_for("drover-ui", 50);
    assert!(ui.handle_issue_events_loaded(gen2, "drover-ui", 50, vec![make_seq_event(99, "drover-ui")], None));
    assert!(!ui.handle_issue_events_loaded(
        gen1,
        "drover-ui",
        50,
        vec![make_seq_event(1, "drover-ui")],
        Some("stale err".to_owned())
    ));
    assert!(matches!(
        &ui.sheet,
        Some(ActiveSheet::Issue(s)) if s.extra_events.len() == 1 && s.extra_events[0].seq == 99 && s.extra_events_error.is_none()
    ));
}

#[test]
fn reopened_sheets_ignore_delayed_read_responses() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    verify_reopened_lane_tail_and_backlog(&mut ui);
    verify_reopened_event_and_issue(&mut ui);
    verify_reopened_lightbox_and_setup(&mut ui);
}

struct RequestGate {
    entered: Arc<Notify>,
    release: Arc<Notify>,
    hits: Arc<AtomicU64>,
}

impl RequestGate {
    fn new() -> Self {
        Self {
            entered: Arc::new(Notify::new()),
            release: Arc::new(Notify::new()),
            hits: Arc::new(AtomicU64::new(0)),
        }
    }

    async fn pick(&self, stale: &'static str, fresh: &'static str) -> &'static str {
        if self.hits.fetch_add(1, Ordering::SeqCst) == 0 {
            self.entered.notify_one();
            self.release.notified().await;
            stale
        } else {
            fresh
        }
    }
}

struct ReversedOrderGates {
    tail: Arc<RequestGate>,
    backlog: Arc<RequestGate>,
    pr: Arc<RequestGate>,
    diff: Arc<RequestGate>,
}

async fn start_reversed_sheet_order_server() -> (String, ReversedOrderGates) {
    let gates = ReversedOrderGates {
        tail: Arc::new(RequestGate::new()),
        backlog: Arc::new(RequestGate::new()),
        pr: Arc::new(RequestGate::new()),
        diff: Arc::new(RequestGate::new()),
    };
    let (tail_g, bl_g, pr_g, diff_g) = (
        Arc::clone(&gates.tail),
        Arc::clone(&gates.backlog),
        Arc::clone(&gates.pr),
        Arc::clone(&gates.diff),
    );
    let app = with_empty_meta_routes(
        empty_board_routes("drover-ui")
            .route("/api/v1/events", get(|| async { axum::Json(json!([])) }))
            .route(
                "/api/v1/lanes/{name}/tail",
                get(move |Path(name): Path<String>| {
                    let g = Arc::clone(&tail_g);
                    async move {
                        let tail = g.pick("stale-tail", "fresh-tail").await;
                        axum::Json(json!({"name": name, "tail": tail}))
                    }
                }),
            )
            .route(
                "/api/v1/repos/{repo}/issues",
                get(move || {
                    let g = Arc::clone(&bl_g);
                    async move {
                        let title = g.pick("stale-backlog", "fresh-backlog").await;
                        axum::Json(json!([{"number": 51, "title": title, "state": "open"}]))
                    }
                }),
            )
            .route(
                "/api/v1/repos/{repo}/prs",
                get(move || {
                    let g = Arc::clone(&pr_g);
                    async move {
                        let title = g.pick("stale-pr", "fresh-pr").await;
                        axum::Json(json!([{"number": 99, "title": title, "state": "open"}]))
                    }
                }),
            )
            .route(
                "/api/v1/repos/{repo}/prs/{num}/diff",
                get(move || {
                    let g = Arc::clone(&diff_g);
                    async move {
                        let diff = g.pick("+stale-diff", "+fresh-diff").await;
                        axum::Json(json!({"diff": diff}))
                    }
                }),
            ),
        true,
    );
    (serve_router(app).await, gates)
}

async fn recv_matching_event<T>(
    rx: &mut UnboundedReceiver<SessionEvent>,
    mut pick: impl FnMut(BackendEvent) -> Option<T>,
    label: &str,
) -> T {
    tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(msg) = rx.recv().await {
            if let Some(val) = pick(msg.event) {
                return val;
            }
        }
        panic!("channel closed before {label}");
    })
    .await
    .expect(label)
}

async fn verify_reversed_lane_tail(
    backend: &DesktopBackend,
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    gate: &RequestGate,
) {
    let gen1 = open_test_lane_tail(ui, "drv-50");
    backend.load_lane_tail(gen1, "drv-50".to_owned(), 140);
    tokio::time::timeout(Duration::from_secs(15), gate.entered.notified())
        .await
        .expect("tail req1 entered");
    ui.close_sheet();
    let gen2 = open_test_lane_tail(ui, "drv-50");
    backend.load_lane_tail(gen2, "drv-50".to_owned(), 140);
    let (id2, name2, res2) = recv_matching_event(
        rx,
        |ev| match ev {
            BackendEvent::LaneTailLoaded { sheet_id, name, result } => Some((sheet_id, name, result)),
            _ => None,
        },
        "gen2 LaneTailLoaded",
    )
    .await;
    assert_eq!(id2, gen2);
    assert!(ui.handle_lane_tail_loaded(id2, &name2, res2));
    gate.release.notify_one();
    let (id1, name1, res1) = recv_matching_event(
        rx,
        |ev| match ev {
            BackendEvent::LaneTailLoaded { sheet_id, name, result } => Some((sheet_id, name, result)),
            _ => None,
        },
        "gen1 LaneTailLoaded",
    )
    .await;
    assert_eq!(id1, gen1);
    assert!(!ui.handle_lane_tail_loaded(id1, &name1, res1));
    assert!(matches!(&ui.sheet, Some(ActiveSheet::LaneTail(lt)) if lt.tail.as_deref() == Some("fresh-tail")));
}

async fn verify_reversed_backlog(
    backend: &DesktopBackend,
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    gate: &RequestGate,
) {
    let gen1 = open_test_backlog(ui, "drover-ui");
    backend.load_backlog(gen1, "drover-ui".to_owned());
    tokio::time::timeout(Duration::from_secs(15), gate.entered.notified())
        .await
        .expect("backlog req1 entered");
    ui.close_sheet();
    let gen2 = open_test_backlog(ui, "drover-ui");
    backend.load_backlog(gen2, "drover-ui".to_owned());
    let (id2, repo2, res2) = recv_matching_event(
        rx,
        |ev| match ev {
            BackendEvent::BacklogLoaded { sheet_id, repo, result } => Some((sheet_id, repo, result)),
            _ => None,
        },
        "gen2 BacklogLoaded",
    )
    .await;
    assert_eq!(id2, gen2);
    assert!(ui.handle_backlog_loaded(id2, &repo2, res2));
    gate.release.notify_one();
    let (id1, repo1, res1) = recv_matching_event(
        rx,
        |ev| match ev {
            BackendEvent::BacklogLoaded { sheet_id, repo, result } => Some((sheet_id, repo, result)),
            _ => None,
        },
        "gen1 BacklogLoaded",
    )
    .await;
    assert_eq!(id1, gen1);
    assert!(!ui.handle_backlog_loaded(id1, &repo1, res1));
    assert!(matches!(
        &ui.sheet,
        Some(ActiveSheet::Backlog(bl)) if bl.issues.first().map(|i| i.title.as_str()) == Some("fresh-backlog")
    ));
}

async fn apply_event_pr_and_diff_pair(
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    expected_gen: u64,
    expect_applied: bool,
    label: &str,
) {
    let (mut got_pr, mut got_diff) = (false, false);
    while !(got_pr && got_diff) {
        let ev = recv_matching_event(
            rx,
            |e| {
                matches!(
                    e,
                    BackendEvent::EventPrLoaded { .. } | BackendEvent::EventDiffLoaded { .. }
                )
                .then_some(e)
            },
            label,
        )
        .await;
        match ev {
            BackendEvent::EventPrLoaded { sheet_id, seq, result } => {
                assert_eq!(sheet_id, expected_gen);
                assert_eq!(ui.handle_event_pr_loaded(sheet_id, seq, result), expect_applied);
                got_pr = true;
            }
            BackendEvent::EventDiffLoaded { sheet_id, seq, result } => {
                assert_eq!(sheet_id, expected_gen);
                assert_eq!(ui.handle_event_diff_loaded(sheet_id, seq, result), expect_applied);
                got_diff = true;
            }
            _ => {}
        }
    }
}

async fn verify_reversed_event_pr_and_diff(
    backend: &DesktopBackend,
    rx: &mut UnboundedReceiver<SessionEvent>,
    ui: &mut UiState,
    pr_gate: &RequestGate,
    diff_gate: &RequestGate,
) {
    let gen1 = open_test_event_sheet(ui, 10);
    backend.load_event_pr(gen1, 10, "drover-ui".to_owned(), 99);
    backend.load_event_diff(gen1, 10, "drover-ui".to_owned(), 99);
    tokio::time::timeout(Duration::from_secs(15), pr_gate.entered.notified())
        .await
        .expect("pr req1 entered");
    tokio::time::timeout(Duration::from_secs(15), diff_gate.entered.notified())
        .await
        .expect("diff req1 entered");
    ui.close_sheet();
    let gen2 = open_test_event_sheet(ui, 10);
    backend.load_event_pr(gen2, 10, "drover-ui".to_owned(), 99);
    backend.load_event_diff(gen2, 10, "drover-ui".to_owned(), 99);

    apply_event_pr_and_diff_pair(rx, ui, gen2, true, "gen2 EventPr/DiffLoaded").await;
    pr_gate.release.notify_one();
    diff_gate.release.notify_one();
    apply_event_pr_and_diff_pair(rx, ui, gen1, false, "gen1 EventPr/DiffLoaded").await;
    assert!(matches!(
        &ui.sheet,
        Some(ActiveSheet::Event(ev))
            if ev.pr.as_ref().map(|p| p.title.as_str()) == Some("fresh-pr")
                && ev.diff.as_ref().map(|d| d.raw.as_str()) == Some("+fresh-diff")
    ));
}

#[test]
fn backend_reopened_sheets_drop_delayed_responses_in_reversed_order() {
    let rt = test_rt();
    let (base_url, gates) = rt.block_on(start_reversed_sheet_order_server());
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        verify_reversed_lane_tail(&backend, &mut rx, &mut ui, &gates.tail).await;
        verify_reversed_backlog(&backend, &mut rx, &mut ui, &gates.backlog).await;
        verify_reversed_event_pr_and_diff(&backend, &mut rx, &mut ui, &gates.pr, &gates.diff).await;
    });
}

async fn start_gated_lookback_server(
    gate_enabled: Arc<AtomicBool>,
    slow_entered: Arc<Notify>,
    release_slow: Arc<Notify>,
) -> String {
    let app = with_empty_meta_routes(
        Router::new()
            .route(
                "/api/v1/status",
                get(|| async { axum::Json(json!({"now": 300, "repos": [{"name": "drover-ui", "paused": false}]})) }),
            )
            .route(
                "/api/v1/queue",
                get(|Query(q): Query<HashMap<String, String>>| async move {
                    let hours: u64 = q.get("done_hours").and_then(|v| v.parse().ok()).unwrap_or(24);
                    axum::Json(json!({"items": [], "recent_done": [], "done_hours": hours}))
                }),
            )
            .route("/api/v1/lanes", get(|| async { axum::Json(json!([])) }))
            .route("/api/v1/asks", get(|| async { axum::Json(json!([])) }))
            .route(
                "/api/v1/events",
                get(move || {
                    let flag = Arc::clone(&gate_enabled);
                    let entered = Arc::clone(&slow_entered);
                    let release = Arc::clone(&release_slow);
                    async move {
                        if flag.swap(false, Ordering::SeqCst) {
                            entered.notify_one();
                            release.notified().await;
                        }
                        axum::Json(json!([]))
                    }
                }),
            )
            .merge(silent_sse_route(Arc::new(AtomicU64::new(0)), None)),
        false,
    );
    serve_router(app).await
}

#[test]
fn concurrent_backend_refresh_and_done_hours_change_applies_latest_lookback() {
    let rt = test_rt();
    let gate_enabled = Arc::new(AtomicBool::new(false));
    let slow_entered = Arc::new(Notify::new());
    let release_slow = Arc::new(Notify::new());
    let base_url = rt.block_on(start_gated_lookback_server(
        Arc::clone(&gate_enabled),
        Arc::clone(&slow_entered),
        Arc::clone(&release_slow),
    ));
    let (backend, mut rx, mut ui) = connect_test_backend(&base_url);

    rt.block_on(async {
        let initial = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.connection == ConnectionState::Live && st.snapshot.done_hours == 24,
            "initial live 24h snapshot",
        )
        .await;
        ui.apply_board_update(initial);

        gate_enabled.store(true, Ordering::SeqCst);
        backend.refresh();
        tokio::time::timeout(Duration::from_secs(15), slow_entered.notified())
            .await
            .expect("24h refresh stalled in /events");

        backend.set_done_hours(168);
        let updated = wait_for_session_board(
            &mut rx,
            &ui,
            |st| st.snapshot.done_hours == 168,
            "168h lookback snapshot",
        )
        .await;
        ui.apply_board_update(updated);

        release_slow.notify_one();
        tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(msg) = rx.recv().await {
                match msg.event {
                    BackendEvent::BoardUpdated(st) => {
                        assert_eq!(st.snapshot.done_hours, 168, "stale 24h refresh must not overwrite 168h");
                        ui.apply_board_update(*st);
                    }
                    BackendEvent::RefreshDone => return,
                    _ => {}
                }
            }
            panic!("channel closed before RefreshDone");
        })
        .await
        .expect("RefreshDone after releasing stalled 24h refresh");
        assert_eq!(ui.board.snapshot.done_hours, 168);
    });
}

#[test]
fn lane_sheet_stays_bound_to_the_run_it_opened() {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    let first = LaneInfo {
        name: "drv-1".to_owned(),
        state: "running".to_owned(),
        since: Some(100),
        ..LaneInfo::default()
    };
    ui.board.snapshot.lanes = vec![first.clone()];
    let id = open_test_lane_tail(&mut ui, "drv-1");
    assert_eq!(ui.lane_tail_run(), Some(&first));
    assert!(ui.handle_lane_tail_loaded(id, "drv-1", Ok("first run".to_owned())));
    let done = LaneInfo {
        state: "done".to_owned(),
        exit: Some(0),
        since: Some(160),
        ..first.clone()
    };
    let mut next = ui.board.clone();
    next.snapshot.lanes = vec![done.clone()];
    ui.apply_board_update(next);
    assert_eq!(ui.lane_tail_run(), Some(&done), "completion is the same run");
    assert!(!ui.lane_tail_replaced());
    assert!(ui.handle_lane_tail_loaded(id, "drv-1", Ok("final output".to_owned())));
    ui.board.snapshot.lanes = vec![LaneInfo {
        since: Some(200),
        ..first
    }];
    assert_eq!(ui.lane_tail_run(), None);
    assert!(ui.lane_tail_replaced());
    assert!(!ui.handle_lane_tail_loaded(id, "drv-1", Ok("second run".to_owned())));
    assert!(
        matches!(&ui.sheet, Some(ActiveSheet::LaneTail(lt)) if lt.tail.as_deref() == Some("final output") && !lt.loading)
    );
}

fn lane_board(ui: &UiState, state: &str, since: i64) -> BoardState {
    let mut board = ui.board.clone();
    board.snapshot.lanes = vec![LaneInfo {
        name: "drv-1".to_owned(),
        state: state.to_owned(),
        since: Some(since),
        ..LaneInfo::default()
    }];
    board
}

fn open_covered_lane(state: &str) -> (UiState, u64) {
    let mut ui = UiState::default();
    ui.board = lane_board(&ui, state, 100);
    let id = open_test_lane_tail(&mut ui, "drv-1");
    assert!(ui.handle_lane_tail_loaded(id, "drv-1", Ok("first run".to_owned())));
    if let Some(ActiveSheet::LaneTail(lt)) = &mut ui.sheet {
        lt.loading = true;
    }
    ui.open_issue_sheet_for("drover-ui", 50);
    (ui, id)
}

#[test]
fn lane_under_an_issue_follows_its_run_through_state_changes() {
    let (mut ui, id) = open_covered_lane("working");
    for (state, since) in [("waiting-approval", 120), ("working", 140)] {
        ui.apply_board_update(lane_board(&ui, state, since));
    }
    assert!(ui.handle_lane_tail_loaded(id, "drv-1", Ok("newer output".to_owned())));
    assert!(matches!(&ui.sheet, Some(ActiveSheet::Issue(_))));
    ui.dismiss();
    assert_eq!(ui.current_sheet_id(), Some(id));
    assert!(!ui.lane_tail_replaced());
    assert_eq!(ui.lane_tail_run().and_then(|lane| lane.since), Some(140));
    assert!(matches!(
        &ui.sheet,
        Some(ActiveSheet::LaneTail(lt)) if !lt.loading
            && lt.tail.as_deref() == Some("newer output")
            && lt.run.controllable(&ui.board.snapshot.lanes)
    ));
}

#[test]
fn lane_under_an_issue_rejects_output_from_a_restarted_run() {
    let (mut ui, id) = open_covered_lane("working");
    ui.apply_board_update(lane_board(&ui, "working", 200));
    assert!(!ui.handle_lane_tail_loaded(id, "drv-1", Ok("second run".to_owned())));
    ui.dismiss();
    assert_eq!(ui.current_sheet_id(), Some(id));
    assert!(ui.lane_tail_replaced());
    assert!(matches!(
        &ui.sheet,
        Some(ActiveSheet::LaneTail(lt)) if !lt.loading && lt.tail.as_deref() == Some("first run")
    ));
}

#[test]
fn covering_lane_replacement_does_not_reject_its_parents_output() {
    let (mut ui, id) = open_covered_lane("working");
    let mut board = lane_board(&ui, "working", 100);
    let review = |since| LaneInfo {
        name: "drv-2".to_owned(),
        state: "working".to_owned(),
        since: Some(since),
        ..LaneInfo::default()
    };
    board.snapshot.lanes.push(review(100));
    ui.apply_board_update(board.clone());
    let child = open_test_lane_tail(&mut ui, "drv-2");
    board.snapshot.lanes[1] = review(200);
    ui.apply_board_update(board);
    assert!(ui.lane_tail_replaced());
    assert!(!ui.handle_lane_tail_loaded(child, "drv-2", Ok("other run".to_owned())));
    assert!(ui.handle_lane_tail_loaded(id, "drv-1", Ok("newer output".to_owned())));
}

#[test]
fn filtering_the_queue_from_a_nested_issue_closes_every_sheet() {
    let mut ui = UiState::default();
    ui.select_tab(Tab::Lanes);
    ui.queue_filter = QueueFilter::Queued;
    ui.open_sheet(ActiveSheet::Jobs);
    ui.open_sheet(ActiveSheet::JobDetail {
        repo: "atlas".into(),
        job: "triage".into(),
    });
    let issue = ui.open_issue_sheet_for("atlas", 7);
    assert_eq!(ui.sheet_parents.len(), 2);
    ui.show_repo_queue("atlas");
    assert!(ui.sheet.is_none() && ui.sheet_parents.is_empty());
    assert!(!ui.is_sheet_open(issue));
    assert_eq!(ui.selected_repo(), Some("atlas"));
    assert_eq!(ui.prefs.tab, Tab::Queue);
    assert_eq!(ui.queue_filter, QueueFilter::All);
}

#[test]
fn filtering_the_queue_stops_at_a_covered_sheet_with_unsaved_edits() {
    let mut ui = UiState::default();
    ui.open_settings_sheet();
    if let Some(ActiveSheet::Settings(settings)) = &mut ui.sheet {
        settings.clear_token = true;
    }
    ui.open_sheet(ActiveSheet::Setup {
        filter: SetupFilter::All,
        busy: false,
    });
    ui.open_issue_sheet_for("atlas", 7);
    ui.show_repo_queue("atlas");
    assert!(ui.confirm_discard && ui.sheet_parents.is_empty());
    assert!(matches!(&ui.sheet, Some(ActiveSheet::Settings(s)) if s.clear_token));
    assert_eq!(ui.repo_filter, RepoFilter::Active);
    ui.close_sheet();
    ui.show_repo_queue("atlas");
    assert!(ui.sheet.is_none());
    assert_eq!(ui.selected_repo(), Some("atlas"));
}

#[test]
fn sheet_dismissal_keeps_filter_and_closes_only_the_top_layer() {
    let mut ui = UiState::default();
    ui.select_repo("atlas");
    ui.search = "cache".into();
    ui.open_sheet(ActiveSheet::Jobs);
    ui.sheet_search = "triage".into();
    ui.open_sheet(ActiveSheet::JobDetail {
        repo: "atlas".into(),
        job: "triage".into(),
    });
    ui.dismiss();
    assert!(matches!(ui.sheet, Some(ActiveSheet::Jobs)));
    assert_eq!(ui.sheet_search, "triage");
    ui.dismiss();
    assert!(ui.sheet.is_none());
    assert_eq!((ui.selected_repo(), ui.search.as_str()), (Some("atlas"), "cache"));
}

#[test]
fn dismiss_requires_discard_and_keeps_pending_submissions() {
    let mut ui = UiState::default();
    ui.open_new_issue_sheet();
    new_issue_form_mut(&mut ui).body = "draft".into();
    ui.dismiss();
    assert!(ui.confirm_discard);
    ui.dismiss();
    assert!(!ui.confirm_discard);
    assert_eq!(new_issue_form_mut(&mut ui).body, "draft");
    new_issue_form_mut(&mut ui).submitting = true;
    ui.dismiss();
    assert!(ui.submitted() && !ui.confirm_discard);
    ui.close_sheet();
    ui.open_issue_sheet_for("atlas", 1);
    if let Some(ActiveSheet::Issue(issue)) = &mut ui.sheet {
        issue.blockers_input = "29".into();
    }
    ui.dismiss();
    assert!(ui.confirm_discard);
    ui.close_sheet();
    ui.open_settings_sheet();
    assert!(!ui.has_edits());
    if let Some(ActiveSheet::Settings(settings)) = &mut ui.sheet {
        settings.clear_token = true;
    }
    ui.dismiss();
    assert!(ui.confirm_discard);
}

#[test]
fn backlog_under_an_issue_receives_its_enqueue_result() {
    for (result, queued) in [(Ok("queued".to_owned()), true), (Err("offline".to_owned()), false)] {
        let mut ui = UiState::default();
        open_test_backlog(&mut ui, "drover-ui");
        assert!(ui.begin_backlog_enqueue("drover-ui", 55));
        ui.open_issue_sheet_for("drover-ui", 56);
        ui.finish_queue_add("drover-ui", 55, None, result);
        assert!(matches!(&ui.sheet, Some(ActiveSheet::Issue(s)) if s.number == 56));
        ui.dismiss();
        assert!(!ui.submitted());
        assert!(matches!(
            &ui.sheet,
            Some(ActiveSheet::Backlog(bl)) if bl.enqueuing.is_empty() && bl.queued_now.contains(&55) == queued
        ));
        ui.dismiss();
        assert!(ui.sheet.is_none());
    }
}

#[test]
fn issue_under_requests_receives_history_and_diff() {
    let mut ui = UiState::default();
    let id = ui.open_issue_sheet_for("drover-ui", 50);
    if let Some(ActiveSheet::Issue(s)) = &mut ui.sheet {
        s.diff = Some(IssueDiff {
            number: 7,
            response: None,
        });
    }
    let child = ui.open_sheet(ActiveSheet::Requests);
    assert_ne!(child, id);
    assert!(ui.handle_issue_events_loaded(
        id,
        "drover-ui",
        50,
        vec![make_seq_event(9, "drover-ui")],
        Some("partial history".to_owned())
    ));
    assert!(ui.handle_issue_diff_loaded(id, 7, Ok("+late".to_owned())));
    assert!(!ui.handle_issue_diff_loaded(id, 8, Ok("+other".to_owned())));
    assert!(matches!(ui.sheet, Some(ActiveSheet::Requests)));
    ui.dismiss();
    assert_eq!(ui.current_sheet_id(), Some(id));
    assert!(matches!(
        &ui.sheet,
        Some(ActiveSheet::Issue(s)) if s.extra_events.len() == 1
            && s.extra_events_error.as_deref() == Some("partial history")
            && matches!(&s.diff, Some(IssueDiff { response: Some(Ok(diff)), .. }) if diff.raw == "+late")
    ));
    assert_ne!(ui.open_sheet(ActiveSheet::Requests), child);
}

#[test]
fn a_large_diff_shows_full_totals_a_notice_and_a_link() {
    let mut ui = UiState::default();
    ui.prefs.server_url = "http://mini.example.com:7780".to_owned();
    ui.board.snapshot.status =
        serde_json::from_value(json!({"now": 1, "repos": [{"name": "drover-ui", "provider": "anvil"}]})).ok();
    assert!(ui.board.snapshot.status.is_some());
    let id = open_test_event_sheet(&mut ui, 42);
    let file = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,1 +1,98 @@\n--- old\n".to_owned() + &"+++ new\n".repeat(98);
    let raw = file.repeat(100);
    assert!(ui.handle_event_diff_loaded(id, 42, Ok(raw.clone())));
    let Some(ActiveSheet::Event(sheet)) = &ui.sheet else {
        panic!("event sheet is missing");
    };
    let diff = sheet.diff.as_ref().unwrap();
    assert_eq!(diff.raw, raw);
    assert_eq!(diff.patch.summary.totals(), "100 files · +9800 −100");
    assert_eq!(
        diff.patch.summary.notice().as_deref(),
        Some("Showing 8 of 100 files, 800 of 10300 lines")
    );
    assert_eq!(diff.patch.block.lines.len(), 800);
    assert_eq!(
        ui.full_diff_url("drover-ui", 99).as_deref(),
        Some("https://mini.example.com:3443/drover-ui/pulls/99/files")
    );
    assert_eq!(LoadedDiff::from(file).patch.summary.notice(), None);
}

#[test]
fn nested_event_receives_responses_before_and_after_back() {
    let mut ui = UiState::default();
    let id = open_test_event_sheet(&mut ui, 42);
    ui.open_issue_sheet_for("drover-ui", 50);
    ui.open_lane_tail("drv-1".to_owned());
    assert!(ui.handle_event_pr_loaded(id, 42, Ok(Some(make_test_host_pr(99, "late PR")))));
    ui.dismiss();
    ui.dismiss();
    assert!(ui.handle_event_diff_loaded(id, 42, Ok("+late".to_owned())));
    assert!(matches!(
        &ui.sheet,
        Some(ActiveSheet::Event(ev)) if !ev.pr_loading && !ev.diff_loading
            && ev.pr.as_ref().is_some_and(|pr| pr.title == "late PR")
            && ev.diff.as_ref().map(|d| d.raw.as_str()) == Some("+late")
    ));
    ui.dismiss();
    assert!(!ui.handle_event_pr_loaded(id, 42, Ok(None)));
}

#[test]
fn finished_action_closes_its_sheet_under_a_child() {
    let mut ui = UiState::default();
    open_test_event_sheet(&mut ui, 42);
    let id = ui.open_issue_sheet_for("drover-ui", 50);
    let child = ui.open_sheet(ActiveSheet::Requests);
    assert!(ui.apply_mutation_feedback("parked drover-ui#50", Tone::Ok, Some(id)));
    assert_eq!(ui.current_sheet_id(), Some(child));
    ui.dismiss();
    assert!(matches!(ui.sheet, Some(ActiveSheet::Event(_))));
}

#[test]
fn issue_returns_to_the_sheet_that_opened_it() {
    let opens: [fn(&mut UiState) -> u64; 4] = [
        |ui| ui.open_sheet(ActiveSheet::Jobs),
        |ui| {
            ui.open_sheet(ActiveSheet::Setup {
                filter: SetupFilter::All,
                busy: false,
            })
        },
        |ui| open_test_backlog(ui, "drover-ui"),
        |ui| ui.open_lane_tail("drv-1".to_owned()),
    ];
    for open in opens {
        let mut ui = UiState::default();
        let id = open(&mut ui);
        let kind = ui.sheet.as_ref().map(std::mem::discriminant);
        ui.open_issue_sheet_for("drover-ui", 50);
        assert!(ui.is_sheet_open(id));
        ui.dismiss();
        assert_eq!(ui.sheet.as_ref().map(std::mem::discriminant), kind);
        assert_eq!(ui.current_sheet_id(), Some(id));
        ui.dismiss();
        assert!(ui.sheet.is_none() && !ui.is_sheet_open(id));
    }
}

#[test]
fn switching_backlog_repo_keeps_the_view_sheet_underneath() {
    let mut ui = UiState::default();
    let view = ui.open_sheet(ActiveSheet::View);
    open_test_backlog(&mut ui, "drover-ui");
    open_test_backlog(&mut ui, "drover");
    ui.dismiss();
    assert_eq!(ui.current_sheet_id(), Some(view));
    assert!(matches!(ui.sheet, Some(ActiveSheet::View)));
}
