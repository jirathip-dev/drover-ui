use crate::FfiError;
use crate::models::{FfiAskRecord, FfiIcon, FfiTone};
use drover_client::presentation::{board, fleet, transcript, work};
use drover_client::{AskRecord, BoardSnapshot, LaneInfo, QueueEntry};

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
}
/// Epic header count: members merged out of every known member, open or closed.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiEpicProgress {
    pub slug: String,
    pub label: String,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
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
    edges: Vec<FfiEdge>,
    focus: Option<String>,
    compact: bool,
) -> Vec<crate::models::FfiRailRow> {
    let focus = focus.filter(|key| !key.is_empty());
    let edges = edges
        .into_iter()
        .map(|e| fleet::Edge {
            repo: e.repo,
            prerequisite: e.prerequisite,
            dependent: e.dependent,
        })
        .collect::<Vec<_>>();
    drover_client::presentation::rails::layout(keys, &edges, focus.as_deref(), compact)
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
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiWorkflowStep {
    pub label: String,
    pub state: crate::models::FfiWorkflowStateKind,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLaneField {
    pub label: String,
    pub tone: FfiTone,
    pub icon: Option<FfiIcon>,
    pub detail_only: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiLaneRow {
    pub phase: crate::models::FfiPhase,
    pub name: String,
    pub title: String,
    pub reference: String,
    pub state: String,
    pub tone: FfiTone,
    pub section: String,
    pub moving: bool,
    pub reason: Option<String>,
    pub details: Vec<FfiLaneField>,
}

fn lane(s: &BoardSnapshot, l: &LaneInfo) -> FfiLaneRow {
    let row = fleet::lane_row(s, l, true);
    FfiLaneRow {
        phase: row.phase.into(),
        name: l.name.clone(),
        title: row.title,
        reference: row.reference,
        state: row.state,
        tone: row.tone.into(),
        section: row.group.label().into(),
        moving: row.moving,
        reason: row.reason,
        details: row
            .details
            .into_iter()
            .map(|field| FfiLaneField {
                label: field.label,
                tone: field.tone.into(),
                icon: field.icon.map(Into::into),
                detail_only: field.detail_only,
            })
            .collect(),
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
    FfiQueueRow {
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
        wait_reason: fleet::wait_reason(q).map(str::to_owned),
        pr_wait: fleet::pr_wait(s, q),
        tone: board::stage_tone(q.stage).into(),
        verdicts: board::issue_verdicts(Some(q), &s.events, &q.repo, q.issue)
            .into_iter()
            .take(6)
            .map(Into::into)
            .collect(),
        steps: board::workflow_steps(q)
            .into_iter()
            .map(|step| FfiWorkflowStep {
                label: step.id.into(),
                state: step.state.into(),
            })
            .collect(),
        search: board::queue_search_text(q, labels),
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
            blocked: u64::try_from(fleet::blocked_count(s)).unwrap_or(u64::MAX),
            summary: fleet::summary(s)
                .into_iter()
                .map(|n| u64::try_from(n).unwrap_or(u64::MAX))
                .collect(),
            lanes: s.lanes.iter().map(|l| lane(s, l)).collect(),
            entries: ranked_entries(s),
            pulls: fleet::pull_rows(s).into_iter().map(Into::into).collect(),
            graph: fleet::edges(s, "")
                .into_iter()
                .map(|e| FfiEdge {
                    repo: e.repo,
                    prerequisite: e.prerequisite,
                    dependent: e.dependent,
                })
                .collect(),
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
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiActivitySpan {
    pub text: String,
    pub ink: String,
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    pub link: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiActivityLine {
    pub kind: String,
    pub spans: Vec<FfiActivitySpan>,
}
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiActivityBlock {
    pub kind: String,
    pub label: String,
    pub status: String,
    pub command: String,
    pub folds: bool,
    pub lines: Vec<FfiActivityLine>,
    pub marker: String,
    pub indent: u8,
    pub quoted: u8,
    pub columns: Vec<String>,
}

impl From<transcript::Block> for FfiActivityBlock {
    fn from(block: transcript::Block) -> Self {
        let (command, folds) = block.command();
        Self {
            command,
            folds,
            kind: block.kind.into(),
            label: block.label,
            status: block.status,
            marker: block.marker,
            indent: block.indent,
            quoted: block.quoted,
            columns: block.columns.into_iter().map(str::to_owned).collect(),
            lines: block
                .lines
                .into_iter()
                .map(|line| FfiActivityLine {
                    kind: line.kind.into(),
                    spans: line
                        .spans
                        .into_iter()
                        .map(|span| FfiActivitySpan {
                            text: span.text,
                            ink: span.ink.into(),
                            strong: span.strong,
                            emphasis: span.emphasis,
                            strike: span.strike,
                            link: span.link,
                        })
                        .collect(),
                })
                .collect(),
        }
    }
}
/// Activity, structured prose and patches share the same syntax colors.
#[uniffi::export]
#[must_use]
pub fn activity_blocks(raw: &str, lane: bool, diff: bool) -> Vec<FfiActivityBlock> {
    if diff {
        return vec![transcript::diff(raw).into()];
    }
    transcript::parse(raw, lane).into_iter().map(Into::into).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiAskButton {
    pub label: String,
    pub answer: String,
}
fn ask_record(ask: FfiAskRecord) -> AskRecord {
    AskRecord {
        id: ask.id,
        repo: ask.repo,
        issue: ask.issue,
        kind: ask.kind,
        question: ask.question,
        options: ask.options,
        status: ask.status,
        answer: ask.answer,
        answered_by: ask.answered_by,
        created_at: ask.created_at,
        answered_at: ask.answered_at,
        images: ask.images,
    }
}
/// Answer buttons with the same outgoing choices as the Web and desktop ask cards.
#[uniffi::export]
#[must_use]
pub fn ask_buttons(ask: FfiAskRecord) -> Vec<FfiAskButton> {
    drover_client::presentation::ask_buttons(&ask_record(ask))
        .into_iter()
        .map(|pick| FfiAskButton {
            label: pick.label,
            answer: pick.answer,
        })
        .collect()
}
/// True when `ask` is an approval card whose typed reply is revision feedback.
#[uniffi::export]
#[must_use]
pub fn ask_is_approval(ask: FfiAskRecord) -> bool {
    drover_client::presentation::is_approval_ask(&ask_record(ask))
}
/// Resolves a typed reply with the shared revision prefix, or `None` when there is nothing to send.
#[uniffi::export]
pub fn ask_text_answer(ask: FfiAskRecord, draft: &str) -> Result<Option<String>, FfiError> {
    drover_client::presentation::resolve_ask_text_reply(Some(&ask_record(ask)), draft).map_err(|message| {
        FfiError::Local {
            message: message.to_owned(),
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPullRow {
    pub repo: String,
    pub number: u64,
    pub issue: Option<u64>,
    pub title: String,
    pub branch: String,
    pub url: String,
    pub draft: bool,
    pub tracked: bool,
    pub hold: Option<String>,
    pub link_target: Option<u64>,
}

impl From<fleet::PullRow> for FfiPullRow {
    fn from(p: fleet::PullRow) -> Self {
        let link_target = p.link_target();
        Self {
            repo: p.repo,
            number: p.number,
            issue: p.issue,
            title: p.title,
            branch: p.branch,
            url: p.url,
            draft: p.draft,
            tracked: p.tracked,
            hold: p.hold,
            link_target,
        }
    }
}
#[cfg(test)]
mod tests {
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
        let blocks = activity_blocks(include_str!("../../../design/output.txt"), true, false);
        assert!(blocks.iter().any(|b| b.kind == "tool" && b.status == "failed"));
        assert!(blocks.iter().flat_map(|b| &b.lines).any(|l| l.kind == "add"));
        Ok(())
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
        use drover_client::presentation::{
            ApprovalVerb, approval_choice, approval_extra_options, ask_option_picks, resolve_ask_text_reply,
        };
        let approval = ask(
            "design-approval",
            &["Approve design", "Request revisions", "Park", "Split it"],
        );
        let native = ask_buttons(approval.clone().into());
        let mut shared = [ApprovalVerb::Approve, ApprovalVerb::Park]
            .map(|verb| approval_choice(&approval.options, verb, "").unwrap_or_default())
            .to_vec();
        shared.extend(approval_extra_options(&approval.options).into_iter().map(|p| p.answer));
        assert_eq!(native.iter().map(|b| b.answer.clone()).collect::<Vec<_>>(), shared);
        assert_eq!(shared, ["1", "3", "4"]);
        assert!(ask_is_approval(approval.clone().into()));
        let feedback = ask_text_answer(approval.clone().into(), "  tighten scope ")?;
        assert_eq!(
            feedback,
            resolve_ask_text_reply(Some(&approval), "  tighten scope ")
                .ok()
                .flatten()
        );
        assert_eq!(feedback.as_deref(), Some("Request revisions: tighten scope"));
        assert!(ask_text_answer(approval.into(), " ").is_err());
        let plain = ask("question", &["Yes", "No"]);
        assert!(!ask_is_approval(plain.clone().into()));
        let picks = ask_option_picks(&plain.options);
        let native = ask_buttons(plain.clone().into());
        assert_eq!(
            native
                .iter()
                .map(|b| (b.label.clone(), b.answer.clone()))
                .collect::<Vec<_>>(),
            picks.into_iter().map(|p| (p.label, p.answer)).collect::<Vec<_>>()
        );
        assert_eq!(
            ask_text_answer(plain.into(), " free text ")?.as_deref(),
            Some("free text")
        );
        Ok(())
    }
}
