pub mod icons;
pub mod models;
pub mod run;
pub mod sse;
pub mod state;

pub use models::{
    AccountInfo, AccountSummary, AskAnswerRequest, AskCreateRequest, AskRecord, DEFAULT_DONE_HOURS,
    DEFAULT_EVENTS_LIMIT, DashboardStats, DriveReport, DriveRequest, EventRecord, EventsQuery, ExternalPrInfo,
    FleetIssue, HealthResponse, HeavyHolder, HeavySlots, HostIssue, HostPr, IssueCreateRequest, IssueStage, JobInfo,
    JobMetric, JobOpenIssue, JobRecord, LaneActionResult, LaneControlRequest, LaneInfo, LaneTail, OkResult,
    OpsRepoRequest, PrDiff, QueueAddRequest, QueueBlockersRequest, QueueEntry, QueueParkRequest, QueueParkResult,
    QueueRemoveResult, QueueReorderRequest, QueueResponse, RecentDoneItem, RepoPauseRequest, RepoSetupSnapshot,
    RepoStatus, SetupGap, SetupSnapshot, SpikeDecision, SpikeState, StageVerdict, StatusSnapshot, UpdateConflict,
    UsageWindow, WorkflowState,
};
pub use sse::{MAX_FRAME, SseEvent, SseFrame, SseParser};
pub use state::{
    BoardSnapshot, BoardState, ConnectionState, DEFAULT_MAX_EVENTS, DEFAULT_MAX_PAGINATED_EVENTS,
    DEFAULT_MAX_RETAINED_EVENTS, EventsPageOutcome, ReducerAction, StateChange, fold_live_events,
    fold_live_events_bounded, merge_events, merge_events_bounded,
};

/// Extracts the `epic:<slug>` label value from an issue's labels, if present (case-insensitive prefix).
#[must_use]
pub fn epic_of(labels: &[String]) -> Option<&str> {
    for label in labels {
        let trimmed = label.trim();
        if trimmed.len() >= 5 && trimmed.is_char_boundary(5) && trimmed[..5].eq_ignore_ascii_case("epic:") {
            let slug = trimmed[5..].trim();
            if !slug.is_empty() {
                return Some(slug);
            }
        }
    }
    None
}

/// Event chips shared by desktop and Apple. A failure also appears in Important.
#[must_use]
pub fn event_in_group(kind: &str, body: &str, group: &str) -> bool {
    let ask = kind.starts_with("ask") || kind == "needs-decision";
    match group {
        "all" => true,
        "important" => {
            ask || matches!(kind, "merged" | "pr-opened" | "conflict")
                || kind.contains("fail")
                || kind.contains("error")
                || (kind == "verdict" && body.starts_with("FAIL"))
        }
        "asks" => ask,
        "merges" => kind == "merged",
        "checks" => {
            kind == "verdict"
                || ["check", "gate", "review", "verify"]
                    .iter()
                    .any(|p| kind.starts_with(p))
        }
        "lanes" => kind.contains("lane") || kind.contains("spawn") || kind == "run-done",
        "queue" => ["issue", "stage", "queue", "pr-"].iter().any(|p| kind.starts_with(p)),
        _ => kind == group,
    }
}

#[cfg(test)]
#[allow(dead_code, reason = "shared harness: each test module uses a subset")]
mod sim;

#[cfg(test)]
mod parity {
    #[test]
    fn shared_event_cases() {
        let cases: Vec<(String, String, Vec<String>)> =
            serde_json::from_str(include_str!("../../../scripts/event-cases.json")).expect("valid event fixtures");
        for (kind, body, expected) in cases {
            for group in ["important", "asks", "merges", "checks", "lanes", "queue"] {
                assert_eq!(
                    super::event_in_group(&kind, &body, group),
                    expected.iter().any(|g| g == group),
                    "{kind} in {group}"
                );
            }
        }
    }
}
