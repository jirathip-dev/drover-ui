use super::*;

#[test]
fn issue_stage_as_str_and_lifecycle_predicates() {
    let cases = [
        (IssueStage::Queued, "queued", false, false),
        (IssueStage::Spike, "spike", true, false),
        (IssueStage::Design, "design", true, false),
        (IssueStage::Architect, "architect", true, false),
        (IssueStage::Impl, "impl", true, false),
        (IssueStage::Checking, "checking", true, false),
        (IssueStage::Review, "review", true, false),
        (IssueStage::Verify, "verify", true, false),
        (IssueStage::Fix, "fix", true, false),
        (IssueStage::ReadyToMerge, "ready-to-merge", true, false),
        (IssueStage::Merged, "merged", false, true),
        (IssueStage::WaitingAsk, "waiting-ask", false, false),
        (IssueStage::Parked, "parked", false, false),
        (IssueStage::Closed, "closed", false, true),
        (IssueStage::Unknown, "unknown", false, false),
    ];
    for (stage, expected_str, expected_in_flight, expected_terminal) in cases {
        assert_eq!(stage.as_str(), expected_str);
        assert_eq!(stage.is_in_flight(), expected_in_flight, "{expected_str}");
        assert_eq!(stage.is_terminal(), expected_terminal, "{expected_str}");
    }
}

#[test]
fn a_lane_decodes_with_and_without_a_model_name() {
    let older = serde_json::json!({"name": "a", "state": "running", "model": "opus"});
    let lane: LaneInfo = serde_json::from_value(older).unwrap();
    assert_eq!(
        (lane.model.as_deref(), lane.model_name.as_deref()),
        (Some("opus"), None)
    );
    assert!(serde_json::to_value(&lane).unwrap().get("model_name").is_none());
    let newer = serde_json::json!({"name": "a", "model": "opus", "model_name": "Opus 5.6"});
    let lane: LaneInfo = serde_json::from_value(newer).unwrap();
    assert_eq!(lane.model_name.as_deref(), Some("Opus 5.6"));
}

#[test]
fn lane_ask_event_and_job_defaults_match_wire_contract() {
    for live in [
        "starting",
        "running",
        "working",
        "blocked",
        "waiting-approval",
        "rate-limited",
    ] {
        let lane = LaneInfo {
            state: live.into(),
            ..LaneInfo::default()
        };
        assert!(lane.is_live(), "{live} must be live");
    }
    for inactive in ["done", "dead", "failed", "idle", ""] {
        let lane = LaneInfo {
            state: inactive.into(),
            ..LaneInfo::default()
        };
        assert!(!lane.is_live(), "{inactive} must not be live");
    }

    let open_ask = AskRecord {
        id: "a1".into(),
        repo: "r".into(),
        issue: None,
        kind: "owner".into(),
        question: "?".into(),
        options: Vec::new(),
        status: "open".into(),
        answer: None,
        answered_by: None,
        created_at: 0,
        answered_at: None,
        images: Vec::new(),
    };
    let mut closed_ask = open_ask.clone();
    closed_ask.status = "answered".into();
    assert!(open_ask.is_open());
    assert!(!closed_ask.is_open());

    let ev = EventRecord {
        seq: 1,
        ts: 10,
        repo: "r".into(),
        issue: None,
        kind: "k".into(),
        actor: "a".into(),
        data: serde_json::json!({ "ok": true }),
    };
    assert_eq!(ev.data_json(), r#"{"ok":true}"#);

    let job: JobInfo = serde_json::from_str(r#"{"repo":"drover-ui","job":"bug-tests"}"#).unwrap();
    assert!(job.enabled, "JobInfo::enabled must default to true when omitted");
}

#[test]
fn ask_images_decode_to_servable_basenames() {
    let wire = serde_json::json!({
        "id": "a1", "repo": "r", "question": "?",
        "images": ["/work/docs/design/home.png", "C:\\shots\\diff.jpg", "plain.webp", "/tmp/.env", "/tmp/", "/w/a b.png", "/w/หน้าแรก.png"]
    });
    let ask: AskRecord = serde_json::from_value(wire).unwrap();
    assert_eq!(
        ask.images,
        ["home.png", "diff.jpg", "plain.webp", "a b.png", "หน้าแรก.png"]
    );
    let again: AskRecord = serde_json::from_value(serde_json::to_value(&ask).unwrap()).unwrap();
    assert_eq!(again.images, ask.images);
    let null: AskRecord =
        serde_json::from_value(serde_json::json!({"id": "a", "repo": "r", "question": "?", "images": null})).unwrap();
    assert_eq!(null.images, Vec::<String>::new());
}

#[test]
fn queue_wire_keeps_every_field_from_wrapped_and_bare_payloads() {
    let item = serde_json::json!({"repo": "r", "issue": 7, "position": 1, "stage": "impl"});
    let wrapped: QueueWire = serde_json::from_value(serde_json::json!({
        "items": [item], "recent_done": [{"repo": "r", "issue": 6}], "done_hours": 48
    }))
    .unwrap();
    let queue = QueueResponse::from(wrapped);
    assert_eq!(queue.items.iter().map(|q| q.issue).collect::<Vec<_>>(), [7]);
    assert_eq!(queue.recent_done.iter().map(|d| d.issue).collect::<Vec<_>>(), [6]);
    assert_eq!(queue.done_hours, Some(48));

    let bare: QueueWire = serde_json::from_value(serde_json::json!([item])).unwrap();
    let queue = QueueResponse::from(bare);
    assert_eq!(queue.items.iter().map(|q| q.issue).collect::<Vec<_>>(), [7]);
    assert_eq!(queue.recent_done, []);
    assert_eq!(queue.done_hours, None);
}
