//! Zero-dependency deterministic property & bug-class tests for `drover-client` and repo assets.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests assert loudly on broken invariants"
)]

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use drover_client::{
    BoardSnapshot, BoardState, ClientConfig, ClientError, DroverClient, EventRecord, IssueStage, MIN_RETRY_MS,
    QueueEntry, ReducerAction, SseFrame, SseParser, WorkflowState,
};

/// Minimal deterministic `SplitMix64` generator for reproducible property tests without external crates.
struct SplitMix64(u64);

impl SplitMix64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    const fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        let Ok(bound_u64) = u64::try_from(bound) else {
            return 0;
        };
        usize::try_from(self.next_u64() % bound_u64).unwrap_or_default()
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates dir")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn parse_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const PNG_SIG: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if bytes.get(..8) != Some(PNG_SIG.as_slice()) {
        return None;
    }
    let w = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
    Some((w, h))
}

#[test]
fn bug_1_pwa_manifest_and_horse_icons() {
    let root = repo_root();
    let html = fs::read_to_string(root.join("dist/index.html")).expect("read dist/index.html");
    for link in [
        r#"<link rel="manifest" href="/manifest.webmanifest">"#,
        r#"<link rel="icon" href="/icon-192.png">"#,
        r#"<link rel="apple-touch-icon" href="/icon-180.png">"#,
    ] {
        assert!(html.contains(link), "dist/index.html missing {link}");
    }
    assert!(
        !html.contains(r#"href="/packs/"#),
        "dist/index.html must never link a sprite-pack icon as the PWA app icon"
    );

    let manifest_raw = fs::read_to_string(root.join("dist/manifest.webmanifest")).expect("read manifest");
    let manifest: serde_json::Value = serde_json::from_str(&manifest_raw).expect("parse manifest JSON");
    let icons = manifest
        .get("icons")
        .and_then(serde_json::Value::as_array)
        .expect("manifest icons array");
    assert!(!icons.is_empty(), "manifest must declare at least one horse icon");

    for icon in icons {
        let src = icon
            .get("src")
            .and_then(serde_json::Value::as_str)
            .expect("icon src")
            .trim_start_matches('/');
        let sizes = icon
            .get("sizes")
            .and_then(serde_json::Value::as_str)
            .expect("icon sizes");
        let (exp_w, exp_h) = sizes.split_once('x').expect("WxH sizes");
        let exp_dims = (exp_w.parse::<u32>().unwrap(), exp_h.parse::<u32>().unwrap());
        let bytes = fs::read(root.join("dist").join(src)).expect("read manifest icon PNG");
        assert_eq!(
            parse_png_dimensions(&bytes),
            Some(exp_dims),
            "icon {src} PNG IHDR mismatch"
        );
    }
}

fn make_queue_entry(repo: &str, issue: u64, position: i64, stage: IssueStage) -> QueueEntry {
    QueueEntry {
        repo: repo.to_owned(),
        issue,
        position,
        stage,
        round: 0,
        blocked_by: Vec::new(),
        lane: None,
        pr_number: None,
        pr_url: None,
        pr_draft: false,
        issue_url: None,
        title: None,
        head_sha: None,
        failed_heads: Vec::new(),
        last_verdict: None,
        waiting: None,
        updated_at: 0,
        workflow: WorkflowState::default(),
    }
}

#[test]
fn bug_36_repo_queue_order_excludes_terminal_and_other_repos() {
    let stages = [
        IssueStage::Queued,
        IssueStage::Impl,
        IssueStage::Review,
        IssueStage::WaitingAsk,
        IssueStage::Parked,
        IssueStage::Merged,
        IssueStage::Closed,
    ];
    let repos = ["drover-ui", "drover", "anvil"];
    let mut rng = SplitMix64::new(0x0036_D0C0_0001);

    for _ in 0..200 {
        let mut board = BoardState::default();
        let count = rng.range_usize(18);
        for _ in 0..count {
            let repo = repos.get(rng.range_usize(repos.len())).copied().unwrap_or("drover-ui");
            let issue = u64::try_from(rng.range_usize(9) + 1).unwrap();
            let pos = i64::try_from(rng.range_usize(11)).unwrap() - 3;
            let stage = stages
                .get(rng.range_usize(stages.len()))
                .copied()
                .unwrap_or(IssueStage::Queued);
            board.snapshot.queue.push(make_queue_entry(repo, issue, pos, stage));
        }

        let target = "drover-ui";
        let order = board.repo_queue_order(target);
        let expected_active: HashSet<u64> = board
            .snapshot
            .queue
            .iter()
            .filter(|q| q.repo == target && !q.stage.is_terminal())
            .map(|q| q.issue)
            .collect();
        let actual_set: HashSet<u64> = order.iter().copied().collect();
        assert_eq!(
            order.len(),
            actual_set.len(),
            "repo_queue_order must deduplicate issues"
        );
        assert_eq!(
            actual_set, expected_active,
            "must include only active target-repo issues"
        );

        for issue in 1..=10 {
            let moved = board.move_to_top_order(target, issue);
            if expected_active.contains(&issue) {
                assert_eq!(moved.first().copied(), Some(issue));
                assert_eq!(moved.len(), order.len());
                assert_eq!(moved.iter().copied().collect::<HashSet<_>>(), expected_active);
            } else {
                assert!(
                    moved.is_empty(),
                    "terminal or absent issue #{issue} must not produce reorder"
                );
            }
        }
    }
}

fn gen_sse_stream(rng: &mut SplitMix64, initial_id: &str) -> (Vec<u8>, Vec<SseFrame>, String) {
    let eols = ["\n", "\r\n", "\r"];
    let mut raw = Vec::new();
    let mut expected = Vec::new();
    let mut last_id = initial_id.to_owned();
    let frames = rng.range_usize(5) + 1;
    for f in 0..frames {
        let eol = eols.get(rng.range_usize(eols.len())).copied().unwrap_or("\n");
        if rng.range_usize(3) == 0 {
            raw.extend_from_slice(b": keepalive");
            raw.extend_from_slice(eol.as_bytes());
        }
        match rng.range_usize(3) {
            0 => {
                raw.extend_from_slice(format!("id: {f}{eol}").as_bytes());
                last_id = f.to_string();
            }
            1 => raw.extend_from_slice(format!("id:{eol}").as_bytes()),
            _ => {}
        }
        let event = if rng.range_usize(2) == 0 {
            let ev = if rng.range_usize(2) == 0 { "update" } else { "custom" };
            raw.extend_from_slice(format!("event: {ev}{eol}").as_bytes());
            ev
        } else {
            "message"
        };
        let lines = rng.range_usize(3) + 1;
        let mut data_lines = Vec::with_capacity(lines);
        let mut last_eol = eol;
        for l in 0..lines {
            let leol = eols.get(rng.range_usize(eols.len())).copied().unwrap_or("\n");
            let line = format!("f{f}-l{l}");
            raw.extend_from_slice(format!("data: {line}{leol}").as_bytes());
            data_lines.push(line);
            last_eol = leol;
        }
        // Avoid emitting bare `\r` immediately followed by `\n`, which WHATWG SSE parses as one CRLF.
        let blank_eol = if last_eol == "\r" && eol == "\n" { "\r" } else { eol };
        raw.extend_from_slice(blank_eol.as_bytes());
        expected.push(SseFrame {
            id: last_id.clone(),
            event: event.to_owned(),
            data: data_lines.join("\n"),
        });
    }
    (raw, expected, last_id)
}

#[test]
fn prop_sse_parser_chunk_split_invariance_nonempty() {
    let mut rng = SplitMix64::new(0x55E0_C0DE_0049);
    for _ in 0..200 {
        let (payload, expected_frames, expected_id) = gen_sse_stream(&mut rng, "init");
        let mut whole = SseParser::new("init");
        let whole_frames = whole.feed(&payload);
        assert_eq!(whole_frames, expected_frames);
        assert_eq!(whole.last_id(), expected_id);

        let mut split = SseParser::new("init");
        let mut actual_frames = Vec::new();
        let mut offset = 0;
        while offset < payload.len() {
            let step = (rng.range_usize(7) + 1).min(payload.len() - offset);
            if let Some(chunk) = payload.get(offset..offset + step) {
                actual_frames.extend(split.feed(chunk));
            }
            offset += step;
        }
        assert_eq!(actual_frames, expected_frames);
        assert_eq!(split.last_id(), expected_id);
    }
}

fn make_event(seq: i64) -> EventRecord {
    EventRecord {
        seq,
        ts: seq * 10,
        repo: "drover-ui".into(),
        issue: Some(75),
        kind: "tick".into(),
        actor: "drover".into(),
        data: serde_json::Value::Null,
    }
}

fn assert_strictly_descending_seqs(events: &[EventRecord]) {
    for pair in events.windows(2) {
        if let (Some(a), Some(b)) = (pair.first(), pair.get(1)) {
            assert!(
                a.seq > b.seq,
                "events must be strictly descending by seq: {} <= {}",
                a.seq,
                b.seq
            );
        }
    }
}

#[test]
fn prop_board_state_event_folding_and_cap_invariants() {
    let mut rng = SplitMix64::new(0xB0AD_57A7_0001);
    for _ in 0..150 {
        let cap = rng.range_usize(6);
        let mut state = BoardState::with_max_events(cap);
        let mut head = 20_i64;
        let initial: Vec<EventRecord> = (16..=head).rev().map(make_event).collect();
        state.reduce(ReducerAction::CacheLoaded(BoardSnapshot {
            events: initial,
            ..BoardSnapshot::default()
        }));

        for _ in 0..12 {
            let prev_gen = state.events_history_gen;
            let op = rng.range_usize(4);
            match op {
                0 => {
                    // Contiguous or overlapping live advance: must preserve history generation.
                    let advance = i64::try_from(rng.range_usize(3) + 1).unwrap();
                    let next_head = head + advance;
                    let fresh: Vec<EventRecord> = (head..=next_head).rev().map(make_event).collect();
                    head = next_head;
                    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
                        events: fresh,
                        ..BoardSnapshot::default()
                    }));
                    assert_eq!(state.events_history_gen, prev_gen);
                }
                1 => {
                    // Sequence gap (> newest + 1): must replace history and bump generation.
                    let start = head + 5;
                    let fresh = vec![make_event(start + 1), make_event(start)];
                    head = start + 1;
                    state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
                        events: fresh,
                        ..BoardSnapshot::default()
                    }));
                    assert_eq!(state.events_history_gen, prev_gen.wrapping_add(1));
                }
                2 => {
                    // Older pagination page preserves generation.
                    let oldest = state.snapshot.events.last().map_or(10, |e| e.seq);
                    let older = vec![make_event(oldest - 1), make_event(oldest - 2)];
                    let _ = state.apply_older_events_page(&older, 12);
                    assert_eq!(state.events_history_gen, prev_gen);
                }
                _ => {
                    // Backwards reset replaces history and bumps generation.
                    let reset_head = (head - 3).max(2);
                    let fresh = vec![make_event(reset_head), make_event(reset_head - 1)];
                    if reset_head < head {
                        head = reset_head;
                        state.reduce(ReducerAction::SnapshotReceived(BoardSnapshot {
                            events: fresh,
                            ..BoardSnapshot::default()
                        }));
                        assert_eq!(state.events_history_gen, prev_gen.wrapping_add(1));
                    }
                }
            }
            assert_strictly_descending_seqs(&state.snapshot.events);
            if state.max_events > 0 {
                assert!(state.snapshot.events.len() <= state.max_events);
            }
        }
    }
}

#[test]
fn prop_client_timeout_and_retryable_error_partition() {
    for retry_ms in [0, 1, 50, MIN_RETRY_MS, 500, 5_000] {
        let mut cfg = ClientConfig::new("http://127.0.0.1:7780");
        cfg.retry_ms = retry_ms;
        cfg.timeout_secs = 0;
        let client = DroverClient::new(cfg).expect("valid config with clamped floor");
        assert_eq!(client.retry_delay(), Duration::from_millis(retry_ms.max(MIN_RETRY_MS)));
    }
    for status in 100_u16..=599 {
        let err = ClientError::Http {
            status,
            message: String::new(),
        };
        assert_eq!(err.retryable(), status == 429 || status >= 500, "HTTP {status}");
        assert_eq!(err.stops_stream(), matches!(status, 401 | 403 | 404), "HTTP {status}");
    }
}
