macro_rules! named_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident;
        $(#[$doc:meta])*
        pub const fn $text:ident;
        $($(#[$attr:meta])* $variant:ident => $value:literal,)+
    ) => {
        $(#[$meta])*
        pub enum $name {
            $($(#[$attr])* $variant,)+
        }

        impl $name {
            /// Every variant in declaration order.
            pub const ALL: [Self; [$($value),+].len()] = [$(Self::$variant),+];

            $(#[$doc])*
            #[must_use]
            pub const fn $text(self) -> &'static str {
                match self {
                    $(Self::$variant => $value,)+
                }
            }
        }
    };
}

pub mod icons;
pub mod models;
pub mod run;
pub mod sse;
pub mod state;

pub use models::{
    AccountInfo, AccountSummary, AskRecord, Batch, BatchMember, CheckRun, CheckSlots, CheckedIssue, ChecksAlone,
    DEFAULT_DONE_HOURS, DEFAULT_EVENTS_LIMIT, DashboardStats, DriveReport, EventRecord, EventsQuery, ExternalPrInfo,
    FleetIssue, HealthResponse, HeavyHolder, HeavySlots, HostIssue, HostPr, IssueCreateRequest, IssueStage, JobInfo,
    JobMetric, JobOpenIssue, LaneActionResult, LaneInfo, LaneTail, NeedItem, NeedKind, NeedsYou, OkResult,
    OpsRepoRequest, Pet, PetList, Place, PrDiff, QueueAddRequest, QueueEntry, QueueParkResult, QueueRemoveResult,
    QueueResponse, RecentDoneItem, RepoSetupSnapshot, RepoStatus, RunsOn, SetupGap, SetupSnapshot, SpikeDecision,
    SpikeState, StageVerdict, StatusSnapshot, Unreadable, UpdateConflict, UsageWindow, WorkflowState,
};
pub use sse::{MAX_FRAME, SseEvent, SseFrame, SseParser};
pub use state::{
    BoardSnapshot, BoardState, ConnectionState, DEFAULT_MAX_EVENTS, DEFAULT_MAX_PAGINATED_EVENTS,
    DEFAULT_MAX_RETAINED_EVENTS, EventsPageOutcome, ReducerAction, StateChange, fold_live_events, merge_events,
    merge_events_bounded,
};

/// Extracts the `epic:<slug>` label value from an issue's labels, if present (case-insensitive prefix).
#[must_use]
pub fn epic_of(labels: &[String]) -> Option<&str> {
    labels
        .iter()
        .filter_map(|label| label.trim().split_at_checked(5))
        .filter(|(prefix, _)| prefix.eq_ignore_ascii_case("epic:"))
        .map(|(_, slug)| slug.trim())
        .find(|slug| !slug.is_empty())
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

/// The kinds that make up `group` exactly, or `None` when a new kind could still join it.
#[must_use]
pub fn event_group_kinds(group: &str) -> Option<Vec<String>> {
    match group {
        "all" => Some(Vec::new()),
        "merges" => Some(vec!["merged".to_owned()]),
        "important" | "asks" | "checks" | "lanes" | "queue" => None,
        kind => Some(vec![kind.to_owned()]),
    }
}

#[cfg(test)]
#[allow(dead_code, reason = "shared harness: each test module uses a subset")]
mod sim;

#[cfg(test)]
mod label_tests;

#[cfg(test)]
mod parity {
    #[test]
    fn exact_groups_name_every_kind_they_match() {
        let cases: Vec<(String, String, Vec<String>)> =
            serde_json::from_str(include_str!("../../../scripts/event-cases.json")).expect("valid event fixtures");
        for group in [
            "all",
            "important",
            "asks",
            "merges",
            "checks",
            "lanes",
            "queue",
            "housekeep",
        ] {
            let Some(kinds) = super::event_group_kinds(group) else {
                continue;
            };
            for (kind, body, _) in &cases {
                assert_eq!(
                    kinds.is_empty() || kinds.contains(kind),
                    super::event_in_group(kind, body, group),
                    "{kind} in {group}"
                );
            }
        }
        for group in ["important", "asks", "checks", "lanes", "queue"] {
            assert_eq!(
                super::event_group_kinds(group),
                None,
                "{group} must stay open to new kinds"
            );
        }
    }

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
