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
