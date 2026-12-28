use crate::FfiError;
use crate::models::{FfiAskRecord, FfiIcon, FfiLaneInfo, FfiTone, to_u64};
use drover_client::{BoardSnapshot, LaneInfo, QueueEntry};
use drover_presentation::{board, bundles, fleet, machines, row_pets, testing, transcript, work};

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPresentation {
    pub active_repos: Vec<String>,
    pub summary: Vec<u64>,
    pub blocked: u64,
    pub lanes: Vec<FfiLaneRow>,
    pub entries: Vec<FfiQueueRow>,
    pub graph: Vec<FfiEdge>,
    pub pulls: Vec<FfiPullRow>,
    pub epics: Vec<FfiEpicProgress>,
    pub slots: Vec<crate::models::FfiSlotCount>,
    #[uniffi(default = [])]
    pub bundles: Vec<crate::bundles::FfiBundle>,
    #[uniffi(default = None)]
    pub overview: Option<crate::overview::FfiOverview>,
    #[uniffi(default = None)]
    pub pets: Option<crate::pet_settings::FfiPetSettings>,
    #[uniffi(default = [])]
    pub tests: Vec<FfiTestRow>,
    /// The number on the Lanes tab: live agents and running checks together.
    #[uniffi(default = 0)]
    pub lanes_count: u64,
}
/// Epic header count: members merged out of every known member, open or closed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiEpicProgress {
    pub slug: String,
    pub label: String,
}
pub type FfiEdge = fleet::Edge;

#[uniffi::remote(Record)]
pub struct FfiEdge {
    pub repo: String,
    pub prerequisite: u64,
    pub dependent: u64,
}

/// Resolve the rail against the displayed order, including blank keys for headings.
#[uniffi::export]
#[must_use]
pub fn queue_rails(
    keys: &[String],
    edges: &[FfiEdge],
    focus: Option<String>,
    compact: bool,
) -> Vec<crate::models::FfiRailRow> {
    let focus = focus.filter(|key| !key.is_empty());
    drover_presentation::rails::layout(keys, edges, focus.as_deref(), compact)
        .into_iter()
        .map(Into::into)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiQueueRow {
    pub repo: String,
    pub issue: u64,
    pub in_progress: bool,
    pub rank: Option<u64>,
    pub repo_rank: Option<u64>,
    pub pending: Vec<u64>,
    pub completed: Vec<u64>,
    pub unknown: Vec<u64>,
    pub checks_running: bool,
    pub status: crate::models::FfiQueueStatus,
    pub checks: Option<crate::models::FfiChecks>,
    pub wait_reason: Option<String>,
    pub pr_wait: bool,
    pub tone: FfiTone,
    pub steps: Vec<FfiWorkflowStep>,
    pub search: String,
    pub verdicts: Vec<crate::models::FfiVerdict>,
    /// What the row shows: `status` without the parts its bundle heading already says.
    pub row_status: crate::models::FfiQueueStatus,
    #[uniffi(default = None)]
    pub bundle: Option<String>,
    #[uniffi(default = [])]
    pub companions: Vec<String>,
    #[uniffi(default = None)]
    pub alone_note: Option<String>,
    #[uniffi(default = None)]
    pub alone_reason: Option<String>,
    #[uniffi(default = None)]
    pub pet: Option<crate::overview::FfiRowPet>,
}
ffi_record! {
    FfiWorkflowStep from |v: board::WorkflowStep| {
        label: String = v.id.into(),
        state: crate::models::FfiWorkflowStateKind => into,
    }
}
ffi_record! {
    FfiLaneField from fleet::LaneField {
        label: String,
        tone: FfiTone => into,
        icon: Option<FfiIcon> => opt,
        detail_only: bool,
        spoken: Option<String>,
        agent: bool,
        #[uniffi(default = None)] full: Option<String>,
    }
}
ffi_record! {
    FfiTestRow from testing::TestRow {
        repo: String,
        issue: u64,
        reference: String,
        title: String,
        pr: Option<u64>,
        since: i64,
        machine: Option<crate::models::FfiBadge> => opt,
        signal: crate::models::FfiSignal => into,
        phase: crate::models::FfiPhase => into,
        pet: crate::overview::FfiRowPet,
        search: String,
    }
}
/// Heading of the section for running checks on Lanes, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn testing_label() -> String {
    testing::LABEL.to_owned()
}
/// The model of a lane without a presentation record, by the same rule as the row.
#[uniffi::export]
#[must_use]
pub fn lane_model(lane: &FfiLaneInfo) -> Option<FfiLaneField> {
    fleet::model_field(lane.model.as_deref(), lane.model_name.as_deref()).map(Into::into)
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLaneRow {
    pub phase: crate::models::FfiPhase,
    pub signal: crate::models::FfiSignal,
    pub name: String,
    pub title: String,
    pub reference: String,
    pub state: String,
    pub tone: FfiTone,
    pub section: String,
    pub moving: bool,
    pub reason: Option<String>,
    pub details: Vec<FfiLaneField>,
    pub pet: Option<crate::overview::FfiRowPet>,
    pub pr: Option<u64>,
    pub pr_url: Option<String>,
}

fn lane(s: &BoardSnapshot, l: &LaneInfo) -> FfiLaneRow {
    let row = fleet::lane_row(s, l, true);
    let target = l.repo.as_deref().zip(l.issue);
    let queued = target.and_then(|(repo, issue)| board::pick_queue_entry(&s.queue, repo, issue));
    let (pr, pr_url) = fleet::lane_pr(l, queued).unzip();
    FfiLaneRow {
        pet: row_pets::lane(s, l, &row),
        phase: row.phase.into(),
        signal: row.signal.into(),
        name: l.name.clone(),
        title: row.title,
        reference: row.reference,
        state: row.state,
        tone: row.tone.into(),
        section: row.group.label().into(),
        moving: row.moving,
        reason: row.reason,
        details: row.details.into_iter().map(Into::into).collect(),
        pr,
        pr_url: pr_url.flatten().map(str::to_owned),
    }
}
fn queue_entry(s: &BoardSnapshot, q: &QueueEntry) -> FfiQueueRow {
    let deps = fleet::dependencies(s, q);
    let labels = s
        .issues
        .iter()
        .find(|i| i.repo == q.repo && i.number == q.issue)
        .map_or(&[][..], |i| i.labels.as_slice());
    let checks_running = fleet::active_check(s, q, true);
    let (alone_note, alone_reason) = bundles::alone(s, q).map(|why| (why.note, why.reason)).unzip();
    let row_status = bundles::row_status(s, q, checks_running, true);
    FfiQueueRow {
        pet: row_pets::queue(s, q, &row_status),
        repo: q.repo.clone(),
        issue: q.issue,
        in_progress: board::is_queue_entry_in_progress(q),
        rank: None,
        repo_rank: None,
        pending: deps.pending,
        completed: deps.completed,
        unknown: deps.unknown,
        checks_running,
        status: work::queue_status(s, q, checks_running, true).into(),
        checks: work::checks(Some(q), s.events.iter(), &q.repo, q.issue).map(Into::into),
        wait_reason: bundles::detail_wait(s, q).map(str::to_owned),
        pr_wait: fleet::pr_wait(s, q),
        tone: board::stage_tone(q.stage).into(),
        verdicts: board::issue_verdicts(Some(q), &s.events, &q.repo, q.issue)
            .into_iter()
            .take(6)
            .map(Into::into)
            .collect(),
        steps: board::workflow_steps(q).into_iter().map(Into::into).collect(),
        search: board::queue_search_text(q, labels),
        row_status: row_status.into(),
        bundle: bundles::bundle(s, q).map(|found| found.key),
        companions: bundles::companions(s, q),
        alone_note,
        alone_reason,
    }
}

fn ranked_entries(s: &BoardSnapshot) -> Vec<FfiQueueRow> {
    let mut entries: Vec<_> = s.queue.iter().map(|q| queue_entry(s, q)).collect();
    let mut counts = std::collections::HashMap::new();
    for (position, index) in board::queue_order(&s.queue, "").into_iter().enumerate() {
        if let Some(row) = entries.get_mut(index) {
            row.rank = u64::try_from(position + 1).ok();
            let count = counts.entry(row.repo.clone()).or_insert(0_u64);
            *count += 1;
            row.repo_rank = Some(*count);
        }
    }
    entries
}

impl From<&BoardSnapshot> for FfiPresentation {
    fn from(s: &BoardSnapshot) -> Self {
        Self {
            active_repos: s
                .status
                .iter()
                .flat_map(|st| &st.repos)
                .filter(|r| !r.paused && fleet::has_work(s, r))
                .map(|r| r.name.clone())
                .collect(),
            blocked: to_u64(fleet::blocked_count(s)),
            summary: fleet::summary(s).into_iter().map(to_u64).collect(),
            lanes: s.lanes.iter().map(|l| lane(s, l)).collect(),
            entries: ranked_entries(s),
            tests: testing::rows(s).into_iter().map(Into::into).collect(),
            lanes_count: to_u64(testing::lanes_count(s)),
            pulls: fleet::pull_rows(s).into_iter().map(Into::into).collect(),
            graph: fleet::edges(s, ""),
            slots: s
                .status
                .iter()
                .flat_map(machines::slot_counts)
                .map(Into::into)
                .collect(),
            bundles: bundles::bundles(s),
            overview: Some(drover_presentation::overview::Overview::new(s)),
            pets: drover_presentation::pet_settings::PetSettings::new(s),
            epics: {
                let progress = board::epic_progress(&s.issues, &s.closed_epic_issues, &s.queue);
                let mut epics = progress
                    .keys()
                    .map(|slug| FfiEpicProgress {
                        slug: slug.clone(),
                        label: board::epic_progress_label(&progress, slug, 0),
                    })
                    .collect::<Vec<_>>();
                epics.sort_by(|a, b| a.slug.cmp(&b.slug));
                epics
            },
        }
    }
}
ffi_record! {
    FfiActivitySpan from transcript::Span {
        text: String,
        ink: String => into,
        strong: bool,
        emphasis: bool,
        strike: bool,
        link: Option<String>,
    }
}
ffi_record! {
    FfiActivityLine from transcript::Line {
        kind: String => into,
        spans: Vec<FfiActivitySpan> => vec,
    }
}
ffi_record! {
    FfiActivityBlock from |v: transcript::Block| pre { let command = v.command(); } {
        kind: String => into,
        label: String,
        status: String,
        command: String = command.0,
        folds: bool = command.1,
        lines: Vec<FfiActivityLine> => vec,
        marker: String,
        indent: u8,
        quoted: u8,
        columns: Vec<String> => vec,
    }
}

ffi_record! {
    FfiPatch from |v: transcript::Patch| pre { let s = v.summary; } {
        files: u64 = to_u64(s.total.files),
        additions: u64 = to_u64(s.total.additions),
        deletions: u64 = to_u64(s.total.deletions),
        files_shown: u64 = to_u64(s.files_shown),
        lines: u64 = to_u64(s.lines),
        lines_shown: u64 = to_u64(s.lines_shown),
        totals: String = s.totals(),
        notice: Option<String> = s.notice(),
        block: FfiActivityBlock => into,
    }
}

/// Shorten a pull request patch to the limit shared with the Web and desktop clients.
#[uniffi::export]
#[must_use]
pub fn patch_view(raw: &str) -> FfiPatch {
    transcript::patch(raw).into()
}

/// Activity and structured prose share the same syntax colors as patches.
#[uniffi::export]
#[must_use]
pub fn activity_blocks(raw: &str, lane: bool) -> Vec<FfiActivityBlock> {
    transcript::parse(raw, lane).into_iter().map(Into::into).collect()
}

/// Name and icon of a repository host, or `None` when the server names none.
#[uniffi::export]
#[must_use]
pub fn repo_host(provider: &str) -> Option<crate::models::FfiBadge> {
    machines::repo_host(provider).map(Into::into)
}

ffi_record! {
    FfiAskButton from drover_presentation::AskOptionPick {
        label: String,
        answer: String,
    }
}

/// Answer buttons with the same outgoing choices as the Web and desktop ask cards.
#[uniffi::export]
#[must_use]
pub fn ask_buttons(ask: &FfiAskRecord) -> Vec<FfiAskButton> {
    let picks = drover_presentation::ask_buttons(ask);
    picks.into_iter().map(Into::into).collect()
}
/// True when `ask` is an approval card whose typed reply is revision feedback.
#[uniffi::export]
#[must_use]
pub fn ask_is_approval(ask: &FfiAskRecord) -> bool {
    drover_presentation::is_approval_ask(ask)
}
/// Resolves a typed reply with the shared revision prefix, or `None` when there is nothing to send.
#[uniffi::export]
pub fn ask_text_answer(ask: &FfiAskRecord, draft: &str) -> Result<Option<String>, FfiError> {
    let reply = drover_presentation::resolve_ask_text_reply(Some(ask), draft);
    reply.map_err(|message| FfiError::Local {
        message: message.to_owned(),
    })
}

ffi_record! {
    FfiPullRow from |v: fleet::PullRow| pre { let link_target = v.link_target(); } {
        repo: String,
        number: u64,
        issue: Option<u64>,
        title: String,
        branch: String,
        url: String,
        draft: bool,
        tracked: bool,
        hold: Option<String>,
        link_target: Option<u64> = link_target,
    }
}

#[cfg(test)]
mod tests {
    use drover_client::AskRecord;

    use super::*;
    #[test]
    fn native_board_uses_shared_fixture() -> Result<(), Box<dyn std::error::Error>> {
        let s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/board.json"))?;
        let ui = FfiPresentation::from(&s);
        assert_eq!(ui.summary, [3, 1, 2, 20]);
        assert_eq!(ui.active_repos, ["atlas", "ledger"]);
        assert_eq!(ui.graph.len(), 2);
        assert_eq!(ui.entries.iter().filter(|e| e.checks_running).count(), 1);
        assert_eq!(ui.lanes.iter().filter(|l| l.moving).count(), 1);
        let worker = ui.lanes.first().ok_or("no lane")?;
        assert!(worker.details.iter().any(|v| v.icon == Some(FfiIcon::Pull)));
        assert!(worker.details.iter().any(|v| v.icon == Some(FfiIcon::Codex)));
        assert_eq!(worker.pr, Some(14));
        assert_eq!(worker.pr_url.as_deref(), Some("https://example.org/pulls/14"));
        let other = ui.lanes.get(1).ok_or("no second lane")?;
        assert_eq!((other.pr, other.pr_url.as_deref()), (Some(15), None));
        let blocks = activity_blocks(include_str!("../../../design/output.txt"), true);
        assert!(blocks.iter().any(|b| b.kind == "tool" && b.status == "failed"));
        assert!(blocks.iter().flat_map(|b| &b.lines).any(|l| l.kind == "add"));
        Ok(())
    }
    #[test]
    fn native_rows_carry_machines_slots_and_hosts() -> Result<(), Box<dyn std::error::Error>> {
        let s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/board.json"))?;
        let ui = FfiPresentation::from(&s);
        let spoken = |row: &FfiLaneRow| row.details.iter().find_map(|f| f.spoken.clone());
        let lanes: Vec<_> = ui.lanes.iter().map(spoken).collect();
        let cloud = Some("Runs on Nimbus North, cloud machine".to_owned());
        assert_eq!(
            lanes,
            [Some("Runs on Mini, host machine".to_owned()), cloud.clone(), None, None]
        );
        let check = ui.entries.iter().find(|e| e.issue == 5).ok_or("no check")?;
        assert_eq!(check.status.machine.as_ref().map(|m| m.spoken.clone()), cloud);
        assert_eq!(ui.slots.len(), 4);
        assert_eq!(repo_host("github").and_then(|h| h.icon), Some(FfiIcon::Github));
        assert_eq!(repo_host("new-forge").and_then(|h| h.icon), None);
        assert_eq!(repo_host(""), None);
        Ok(())
    }
    #[test]
    fn native_lanes_list_running_checks_and_count_them_with_agents() -> Result<(), Box<dyn std::error::Error>> {
        let s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/board.json"))?;
        let ui = FfiPresentation::from(&s);
        let [test] = ui.tests.as_slice() else {
            return Err("one running check".into());
        };
        assert_eq!((test.reference.as_str(), test.pr), ("atlas#5", Some(19)));
        assert_eq!(
            test.machine.as_ref().map(|on| on.spoken.as_str()),
            Some("Runs on Nimbus North, cloud machine")
        );
        assert_eq!(ui.lanes_count, 4);
        assert_eq!(testing_label(), "testing");
        let idle = FfiPresentation::from(&BoardSnapshot::default());
        assert_eq!((idle.tests.len(), idle.lanes_count), (0, 0));
        Ok(())
    }
    #[test]
    fn native_patches_keep_full_totals_when_shortened() {
        let raw = "diff --git a/x b/x\n@@ -0,0 +1,900 @@\n".to_owned() + &"+++ x\n".repeat(900);
        let long = patch_view(&raw);
        assert_eq!((long.files, long.additions, long.deletions), (1, 900, 0));
        assert_eq!((long.files_shown, long.lines, long.lines_shown), (1, 902, 800));
        assert_eq!(long.totals, "1 file · +900 −0");
        assert_eq!(long.notice.as_deref(), Some("Showing 800 of 902 lines"));
        assert_eq!(long.block.lines.len(), 800);
        assert_eq!(patch_view("diff --git a/x b/x\n+one\n").notice, None);
    }
    #[test]
    fn native_queue_rows_carry_shared_search_and_epic_progress() -> Result<(), Box<dyn std::error::Error>> {
        let s: BoardSnapshot = serde_json::from_value(serde_json::json!({
            "fetched_at": 1,
            "queue": [{"repo": "atlas", "issue": 7, "stage": "queued", "waiting": "held behind PR #999", "pr_draft": true}],
            "issues": [{"repo": "atlas", "number": 7, "title": "Login", "state": "open", "labels": ["epic:auth"]}],
            "closed_epic_issues": [{"repo": "atlas", "number": 3, "title": "Tokens", "state": "closed", "labels": ["epic:auth"]}]
        }))?;
        let ui = FfiPresentation::from(&s);
        let row = ui.entries.first().ok_or("no row")?;
        assert!(row.search.contains("held behind pr #999") && row.search.contains("draft"));
        assert_eq!(
            ui.epics,
            [FfiEpicProgress {
                slug: "auth".into(),
                label: "1/2 merged".into()
            }]
        );
        Ok(())
    }
    #[test]
    fn queue_rows_search_only_their_own_issue_labels() -> Result<(), Box<dyn std::error::Error>> {
        let s: BoardSnapshot = serde_json::from_value(serde_json::json!({
            "fetched_at": 1,
            "queue": [{"repo": "atlas", "issue": 7, "stage": "queued"}],
            "issues": [
                {"repo": "ledger", "number": 7, "title": "Other repo", "state": "open", "labels": ["otherrepo"]},
                {"repo": "atlas", "number": 8, "title": "Other issue", "state": "open", "labels": ["othernum"]},
                {"repo": "atlas", "number": 7, "title": "Login", "state": "open", "labels": ["mine"]}
            ]
        }))?;
        let ui = FfiPresentation::from(&s);
        let search = &ui.entries.first().ok_or("no row")?.search;
        assert!(search.contains("mine"));
        assert!(!search.contains("otherrepo") && !search.contains("othernum"));
        Ok(())
    }
    fn ask(kind: &str, options: &[&str]) -> AskRecord {
        AskRecord {
            id: "a1".into(),
            repo: "atlas".into(),
            issue: Some(7),
            kind: kind.into(),
            question: "Ship it?".into(),
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            status: "open".into(),
            answer: None,
            answered_by: None,
            created_at: 1,
            answered_at: None,
            images: vec![],
        }
    }
    #[test]
    fn apple_ask_payloads_match_web_and_desktop() -> Result<(), FfiError> {
        use drover_presentation::{
            ApprovalVerb, approval_choice, approval_extra_options, ask_option_picks, resolve_ask_text_reply,
        };
        let approval = ask(
            "design-approval",
            &["Approve design", "Request revisions", "Park", "Split it"],
        );
        let native = ask_buttons(&approval);
        let mut shared = [ApprovalVerb::Approve, ApprovalVerb::Park]
            .map(|verb| approval_choice(&approval.options, verb, "").unwrap_or_default())
            .to_vec();
        shared.extend(approval_extra_options(&approval.options).into_iter().map(|p| p.answer));
        assert_eq!(native.iter().map(|b| b.answer.clone()).collect::<Vec<_>>(), shared);
        assert_eq!(shared, ["1", "3", "4"]);
        assert!(ask_is_approval(&approval));
        let feedback = ask_text_answer(&approval, "  tighten scope ")?;
        assert_eq!(
            feedback,
            resolve_ask_text_reply(Some(&approval), "  tighten scope ")
                .ok()
                .flatten()
        );
        assert_eq!(feedback.as_deref(), Some("Request revisions: tighten scope"));
        assert!(ask_text_answer(&approval, " ").is_err());
        let plain = ask("question", &["Yes", "No"]);
        assert!(!ask_is_approval(&plain));
        let picks = ask_option_picks(&plain.options);
        let native = ask_buttons(&plain);
        assert_eq!(
            native
                .iter()
                .map(|b| (b.label.clone(), b.answer.clone()))
                .collect::<Vec<_>>(),
            picks.into_iter().map(|p| (p.label, p.answer)).collect::<Vec<_>>()
        );
        assert_eq!(ask_text_answer(&plain, " free text ")?.as_deref(), Some("free text"));
        Ok(())
    }
}
