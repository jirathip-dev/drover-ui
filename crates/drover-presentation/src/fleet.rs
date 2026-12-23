use super::board::{LaneGroup, classify_lane, pick_queue_entry};
use super::{Tone, fmt_bytes, fmt_tok_s, queue_key};
use drover_protocol::icons::{self, Icon};
use drover_protocol::{BoardSnapshot, IssueStage, LaneInfo, QueueEntry, RecentDoneItem, RepoStatus};

/// A feed can stay open even while snapshot refreshes fail.
pub const STALE_SECONDS: i64 = 45;
pub const BAR_CYCLE_MS: u64 = 900;
pub const INLINE_SPACE: f32 = 8.0;
pub const ROW_SPACE: f32 = 12.0;
pub const SHEET_SPACE: f32 = 16.0;

pub const SUMMARY_LABELS: [&str; 4] = ["Live lanes", "Needs you", "Queued", "Merged · 24h"];

/// Count each parked or blocked issue once regardless of how many dependencies it has.
#[must_use]
pub fn blocked_count(s: &BoardSnapshot) -> usize {
    s.queue
        .iter()
        .filter(|q| !q.stage.is_terminal() && (q.stage == IssueStage::Parked || !dependencies(s, q).pending.is_empty()))
        .count()
}

/// Counts are fleet-wide, including owner asks hidden by a local repository filter.
#[must_use]
pub fn summary(s: &BoardSnapshot) -> [usize; 4] {
    let live = s.lanes.iter().filter(|l| l.is_live()).count();
    let asks = s.asks.iter().filter(|a| a.is_open()).count();
    let queued = s.stats.as_ref().map_or_else(
        || {
            s.queue
                .iter()
                .filter(|q| q.stage == IssueStage::Queued && q.lane.is_none())
                .count()
        },
        |stats| stats.queued,
    );
    let merged = s.stats.as_ref().map_or_else(
        || {
            super::board::recent_done_items(&s.recent_done, s.status.as_ref(), &s.events, "", "", 24, s.fetched_at)
                .len()
        },
        |stats| stats.done_today,
    );
    [live, asks, queued, merged]
}

#[must_use]
pub fn has_work(s: &BoardSnapshot, r: &RepoStatus) -> bool {
    r.queued > 0
        || r.open_asks > 0
        || !r.external_prs.is_empty()
        || s.issues.iter().any(|i| {
            i.repo == r.name
                && i.state == "open"
                && i.pr_number.is_some()
                && !i.stage.is_some_and(IssueStage::is_terminal)
        })
        || s.queue.iter().any(|q| {
            q.repo == r.name && !q.stage.is_terminal() && (q.pr_number.is_some() || q.stage == IssueStage::Queued)
        })
        || s.lanes.iter().any(|l| l.repo.as_ref() == Some(&r.name) && l.is_live())
        || s.asks.iter().any(|a| a.repo == r.name && a.is_open())
}

/// Active prerequisites and scheduler-named blockers, split from `blocked_by` history.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Dependencies {
    pub pending: Vec<u64>,
    pub completed: Vec<u64>,
    pub unknown: Vec<u64>,
}

#[must_use]
pub fn dependencies(s: &BoardSnapshot, q: &QueueEntry) -> Dependencies {
    let mut result = Dependencies::default();
    let reported = q
        .waiting
        .as_deref()
        .unwrap_or("")
        .trim()
        .strip_prefix("blocked by ")
        .unwrap_or("")
        .split('#')
        .skip(1)
        .filter_map(|num| num.split(|c: char| !c.is_ascii_digit()).next()?.parse::<u64>().ok())
        .collect::<Vec<_>>();
    let extra = reported.iter().filter(|n| !q.blocked_by.contains(n));
    for &n in q.blocked_by.iter().chain(extra) {
        let item = pick_queue_entry(&s.queue, &q.repo, n);
        let bucket = if let Some(active) = item {
            if active.stage.is_terminal() {
                &mut result.completed
            } else {
                &mut result.pending
            }
        } else if done_record(s, &q.repo, n).is_some() {
            &mut result.completed
        } else if reported.contains(&n) {
            &mut result.pending
        } else {
            &mut result.unknown
        };
        if !bucket.contains(&n) {
            bucket.push(n);
        }
    }
    result
}

/// Merged record for an issue from the snapshot or the status feed.
#[must_use]
pub fn done_record<'a>(s: &'a BoardSnapshot, repo: &str, n: u64) -> Option<&'a RecentDoneItem> {
    s.recent_done
        .iter()
        .chain(s.status.iter().flat_map(|st| &st.recent_done))
        .find(|done| done.repo == repo && done.issue == n)
}

/// Issue title from the fleet, the queue, then the merged record, falling back to its reference.
#[must_use]
pub fn issue_title(s: &BoardSnapshot, repo: &str, n: u64) -> String {
    s.issues
        .iter()
        .find(|i| i.repo == repo && i.number == n)
        .map(|i| i.title.clone())
        .or_else(|| pick_queue_entry(&s.queue, repo, n).and_then(|q| q.title.clone()))
        .or_else(|| done_record(s, repo, n).and_then(|d| d.title.clone()))
        .unwrap_or_else(|| queue_key(repo, n))
}

/// Pull request for an issue from the queue, the fleet, then the merged record.
#[must_use]
pub fn issue_pr(s: &BoardSnapshot, repo: &str, n: u64) -> Option<u64> {
    pick_queue_entry(&s.queue, repo, n)
        .and_then(|q| q.pr_number)
        .or_else(|| {
            s.issues
                .iter()
                .find(|i| i.repo == repo && i.number == n)
                .and_then(|i| i.pr_number)
        })
        .or_else(|| done_record(s, repo, n).and_then(|d| d.pr_number))
}

#[must_use]
pub fn refs(items: &[u64]) -> String {
    items.iter().map(|n| format!("#{n}")).collect::<Vec<_>>().join(", ")
}

/// Returns the hold reason for a waiting entry, or `None` for ordinary progress.
#[must_use]
pub fn wait_reason(q: &QueueEntry) -> Option<&str> {
    q.waiting.as_deref().map(str::trim).filter(|v| {
        !v.is_empty()
            && !v.starts_with("lane working")
            && !running_checks(v)
            && (q.blocked_by.is_empty() || !v.starts_with("blocked by "))
    })
}

#[must_use]
pub fn pr_wait(s: &BoardSnapshot, q: &QueueEntry) -> bool {
    q.pr_number.is_some()
        && !q.stage.is_terminal()
        && (q.pr_draft || wait_reason(q).is_some() || !dependencies(s, q).pending.is_empty())
}

pub(super) fn running_checks(text: &str) -> bool {
    matches!(text, "checks running" | "running checks" | "checks in progress")
}

/// "Checking" alone includes a backlog of PRs with completed checks or no available runner.
#[must_use]
pub fn active_check(s: &BoardSnapshot, q: &QueueEntry, fresh: bool) -> bool {
    if !fresh
        || q.stage != IssueStage::Checking
        || q.pr_draft
        || s.asks
            .iter()
            .any(|a| a.repo == q.repo && a.issue == Some(q.issue) && a.is_open())
        || s.status
            .iter()
            .flat_map(|status| &status.repos)
            .any(|r| r.paused && r.name == q.repo)
    {
        return false;
    }
    match q.waiting.as_deref().map(str::trim) {
        Some(text) if running_checks(text) => true,
        Some(reason) if !reason.is_empty() => false,
        _ => s.status.iter().flat_map(|status| &status.heavy.holders).any(|holder| {
            holder.repo == q.repo
                && holder.issue == Some(q.issue)
                && matches!(holder.role.as_str(), "check" | "checks" | "checking")
        }),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneField {
    pub label: String,
    pub tone: Tone,
    pub icon: Option<Icon>,
    pub detail_only: bool,
}
impl LaneField {
    fn new(label: String, tone: Tone, icon: Option<Icon>) -> Self {
        Self {
            label,
            tone,
            icon,
            detail_only: false,
        }
    }

    fn resource(label: String) -> Self {
        Self {
            detail_only: true,
            ..Self::new(label, Tone::Muted, None)
        }
    }
}

/// Names and tones are carried together. Output never depends on badge order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneRow {
    pub phase: super::work::Phase,
    pub title: String,
    pub reference: String,
    pub state: String,
    pub tone: Tone,
    pub group: LaneGroup,
    pub moving: bool,
    pub reason: Option<String>,
    pub details: Vec<LaneField>,
}

/// Optimistic runs and a waiting lane are both still, even when the job says "running".
#[must_use]
pub fn job_moving(s: &BoardSnapshot, active_lane: Option<&str>, fresh: bool) -> bool {
    active_lane
        .and_then(|name| s.lanes.iter().find(|lane| lane.name == name))
        .is_some_and(|lane| lane_row(s, lane, fresh).moving)
}

#[must_use]
pub fn lane_row(s: &BoardSnapshot, lane: &LaneInfo, fresh: bool) -> LaneRow {
    let target = lane.repo.as_deref().zip(lane.issue);
    let q = target.and_then(|(r, n)| pick_queue_entry(&s.queue, r, n));
    let issue = target.and_then(|(r, n)| s.issues.iter().find(|i| i.repo == r && i.number == n));
    let ask = target.and_then(|(r, n)| s.asks.iter().find(|a| a.is_open() && a.repo == r && a.issue == Some(n)));
    let paused = lane.repo.as_deref().is_some_and(|r| {
        s.status
            .iter()
            .flat_map(|st| &st.repos)
            .any(|rep| rep.name == r && rep.paused)
    });
    let group = classify_lane(lane, q, ask.is_some());
    let held = super::board::lane_hold(q);
    let reason = ask.map(|a| a.question.clone()).or_else(|| held.map(str::to_owned));
    let phase = super::work::lane_phase(lane, q);
    let moving = fresh
        && phase.cycle_ms > 0
        && !paused
        && lane.exit.is_none()
        && group != LaneGroup::Needs
        && reason.is_none()
        && matches!(lane.state.as_str(), "running" | "working")
        && q.is_none_or(|entry| !entry.stage.is_terminal() && entry.stage != IssueStage::Parked);
    let details = lane_details(lane, q);
    LaneRow {
        phase,
        title: issue
            .map(|i| i.title.as_str())
            .or_else(|| q.and_then(|entry| entry.title.as_deref()))
            .filter(|t| !t.is_empty())
            .or_else(|| {
                s.jobs
                    .iter()
                    .flatten()
                    .find(|j| j.active_lane.as_ref() == Some(&lane.name))
                    .map(|j| j.job.as_str())
            })
            .unwrap_or_else(|| if target.is_some() { "" } else { &lane.name })
            .to_owned(),
        reference: target.map_or_else(|| lane.repo.clone().unwrap_or_default(), |(r, n)| queue_key(r, n)),
        state: if group == LaneGroup::Needs && reason.is_some() {
            "Waiting".into()
        } else {
            lane.state.replace('-', " ")
        },
        tone: if group == LaneGroup::Needs {
            Tone::Warn
        } else {
            super::board::lane_state_tone(&lane.state)
        },
        group,
        moving,
        reason,
        details,
    }
}

/// The lane's PR number and the queue URL only when that URL belongs to the same PR.
#[must_use]
pub fn lane_pr<'a>(lane: &LaneInfo, q: Option<&'a QueueEntry>) -> Option<(u64, Option<&'a str>)> {
    let number = lane.pr_number.or_else(|| q.and_then(|entry| entry.pr_number))?;
    let url = q
        .filter(|entry| entry.pr_number == Some(number))
        .and_then(|entry| entry.pr_url.as_deref());
    Some((number, url))
}

fn lane_details(lane: &LaneInfo, q: Option<&QueueEntry>) -> Vec<LaneField> {
    let mut details = Vec::new();
    let role = match lane.role.as_deref() {
        Some("arch") => "architect",
        Some("rev") => "review",
        Some(r) => r,
        None => "",
    };
    if !role.is_empty() {
        details.push(LaneField::new(role.into(), super::work::phase(role).tone, None));
    }
    if let Some(stage) = q.map(|v| v.stage.as_str()).filter(|stage| *stage != role) {
        details.push(LaneField {
            detail_only: !role.is_empty(),
            ..LaneField::new(stage.into(), super::work::phase(stage).tone, None)
        });
    }
    if let Some((pr, _)) = lane_pr(lane, q) {
        details.push(LaneField::new(format!("PR #{pr}"), Tone::Accent, Some(Icon::Pull)));
    }
    let account = lane.account.as_deref().unwrap_or_default().trim();
    let provider = super::provider_short(lane.acp.as_deref().unwrap_or_default().trim());
    let identity = match (provider, account) {
        (_, s) if s.contains('/') => s.to_owned(),
        ("", s) | (s, "") => s.to_owned(),
        (p, a) => format!("{p}/{a}"),
    };
    if !identity.is_empty() {
        let glyph = icons::provider(lane.acp.as_deref().filter(|p| !p.is_empty()).unwrap_or(&identity));
        details.push(LaneField::new(identity, Tone::Muted, Some(glyph)));
    }
    if let Some(model) = &lane.model {
        details.push(LaneField::new(model.clone(), Tone::Muted, None));
    }
    if let Some(effort) = lane.effort.as_ref().filter(|s| !s.is_empty()) {
        details.push(LaneField::new(effort.clone(), Tone::Muted, None));
    }
    if let Some(tok) = lane.tok_s.filter(|&tok| tok > 0) {
        details.push(LaneField::new(fmt_tok_s(tok), Tone::Muted, None));
    }
    if let Some(rss) = lane.rss_bytes.filter(|&rss| rss > 0) {
        details.push(LaneField::resource(fmt_bytes(rss)));
    }
    if let Some(cpu) = lane.cpu_pct {
        details.push(LaneField::resource(format!("{cpu}% CPU")));
    }
    if let Some(code) = lane.exit {
        details.push(LaneField::new(
            format!("Exit {code}"),
            if code == 0 { Tone::Ok } else { Tone::Bad },
            None,
        ));
    }
    details
}

/// Tracking and draft status are separate. A reference alone does not prove that linking is safe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRow {
    pub repo: String,
    pub number: u64,
    pub issue: Option<u64>,
    pub title: String,
    pub branch: String,
    pub url: String,
    pub draft: bool,
    pub tracked: bool,
    pub hold: Option<String>,
}
impl PullRow {
    #[must_use]
    pub fn link_target(&self) -> Option<u64> {
        self.issue.filter(|_| !self.tracked && self.hold.is_none())
    }
}

fn link_hold(s: &BoardSnapshot, repo: &str, issue: Option<u64>) -> Option<String> {
    let Some(n) = issue else {
        return Some("No linked issue".into());
    };
    if !s
        .issues
        .iter()
        .any(|i| i.repo == repo && i.number == n && i.state == "open")
    {
        return Some(format!("Issue #{n} closed or unavailable"));
    }
    if s.lanes
        .iter()
        .any(|l| l.repo.as_deref() == Some(repo) && l.issue == issue && l.is_live())
    {
        return Some(format!("Lane active for #{n}"));
    }
    let q = pick_queue_entry(&s.queue, repo, n)?;
    if let Some(wait) = &q.waiting {
        return Some(wait.clone());
    }
    if q.stage != IssueStage::Queued || q.lane.is_some() || q.pr_number.is_some() || !q.blocked_by.is_empty() {
        return Some(format!("Issue #{n} already assigned or held"));
    }
    None
}

#[must_use]
pub fn pull_rows(s: &BoardSnapshot) -> Vec<PullRow> {
    let mut rows = Vec::new();
    for r in s.status.iter().flat_map(|status| &status.repos) {
        for pr in &r.external_prs {
            if s.queue
                .iter()
                .any(|q| q.repo == r.name && q.pr_number == Some(pr.number) && !q.stage.is_terminal())
            {
                continue;
            }
            rows.push(PullRow {
                repo: r.name.clone(),
                number: pr.number,
                issue: pr.issue,
                title: pr.title.clone(),
                branch: pr.head_branch.clone(),
                url: pr.url.clone(),
                draft: pr.draft,
                tracked: false,
                hold: link_hold(s, &r.name, pr.issue),
            });
        }
    }
    for q in s.queue.iter().filter(|q| q.pr_draft && !q.stage.is_terminal()) {
        if let Some(number) = q.pr_number {
            rows.push(PullRow {
                repo: q.repo.clone(),
                number,
                issue: Some(q.issue),
                title: q.title.clone().unwrap_or_default(),
                branch: String::new(),
                url: q.pr_url.clone().unwrap_or_default(),
                draft: true,
                tracked: true,
                hold: q.waiting.clone(),
            });
        }
    }
    rows
}

/// Directed prerequisite → dependent edges, scoped by repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub repo: String,
    pub prerequisite: u64,
    pub dependent: u64,
}
#[must_use]
pub fn edges(s: &BoardSnapshot, repo: &str) -> Vec<Edge> {
    s.queue
        .iter()
        .filter(|q| !q.stage.is_terminal() && (repo.is_empty() || repo == q.repo))
        .flat_map(|q| {
            dependencies(s, q)
                .pending
                .into_iter()
                .filter(|n| *n != q.issue)
                .map(move |prerequisite| Edge {
                    repo: q.repo.clone(),
                    prerequisite,
                    dependent: q.issue,
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_and_resources_are_visible_without_repeated_role() {
        let lane = LaneInfo {
            acp: Some("anthropic".into()),
            account: Some("primary".into()),
            model: Some("model".into()),
            effort: Some("high".into()),
            role: Some("fix".into()),
            tok_s: Some(33),
            rss_bytes: Some(1_048_576),
            cpu_pct: Some(0),
            ..LaneInfo::default()
        };
        let q = QueueEntry {
            stage: IssueStage::Fix,
            pr_number: Some(11),
            ..QueueEntry::default()
        };
        let tags = lane_details(&lane, Some(&q));
        assert_eq!(tags.iter().filter(|v| v.label == "fix").count(), 1);
        for value in ["claude/primary", "model", "high", "PR #11", "0% CPU"] {
            assert!(tags.iter().any(|v| v.label == value));
        }
        assert!(tags.iter().any(|v| v.label == "1M"));
        assert!(tags.iter().any(|v| v.label.contains("tok/s")));
    }
    #[test]
    fn lane_pr_label_and_url_name_the_same_pr() {
        let q = QueueEntry {
            pr_number: Some(42),
            pr_url: Some("https://forge/app/pulls/42".into()),
            ..QueueEntry::default()
        };
        let own = LaneInfo {
            pr_number: Some(14),
            ..LaneInfo::default()
        };
        assert_eq!(lane_pr(&own, Some(&q)), Some((14, None)));
        assert!(lane_details(&own, Some(&q)).iter().any(|v| v.label == "PR #14"));
        let same = LaneInfo {
            pr_number: Some(42),
            ..LaneInfo::default()
        };
        assert_eq!(lane_pr(&same, Some(&q)), Some((42, Some("https://forge/app/pulls/42"))));
        assert_eq!(
            lane_pr(&LaneInfo::default(), Some(&q)),
            Some((42, Some("https://forge/app/pulls/42")))
        );
        assert_eq!(lane_pr(&LaneInfo::default(), None), None);
    }
    #[test]
    fn only_current_work_moves() {
        let mut lane = LaneInfo {
            repo: Some("app".into()),
            issue: Some(42),
            ..LaneInfo::default()
        };
        let mut s = BoardSnapshot::default();
        for state in [
            "running",
            "working",
            "waiting-approval",
            "rate-limited",
            "blocked",
            "failed",
            "starting",
            "done",
            "unknown",
        ] {
            lane.state = state.into();
            assert_eq!(lane_row(&s, &lane, true).moving, matches!(state, "running" | "working"));
            assert!(!lane_row(&s, &lane, false).moving);
        }
        lane.state = "working".into();
        s.queue.push(QueueEntry {
            repo: "app".into(),
            issue: 42,
            stage: IssueStage::WaitingAsk,
            ..QueueEntry::default()
        });
        assert!(!lane_row(&s, &lane, true).moving);
    }
    #[test]
    fn completion_and_capacity_do_not_imply_a_blocker() {
        let mut s = BoardSnapshot::default();
        let mut q = QueueEntry {
            repo: "app".into(),
            issue: 80,
            blocked_by: vec![50, 100, 6],
            waiting: Some("in-flight cap reached".into()),
            ..QueueEntry::default()
        };
        s.recent_done.push(drover_protocol::RecentDoneItem {
            repo: "app".into(),
            issue: 50,
            title: None,
            pr_number: None,
            merge_sha: None,
            merged_at: 1,
        });
        s.queue.push(QueueEntry {
            repo: "app".into(),
            issue: 100,
            ..QueueEntry::default()
        });
        assert_eq!(
            dependencies(&s, &q),
            Dependencies {
                pending: vec![100],
                completed: vec![50],
                unknown: vec![6]
            }
        );
        s.queue.push(q.clone());
        assert_eq!(
            edges(&s, "app"),
            vec![Edge {
                repo: "app".into(),
                prerequisite: 100,
                dependent: 80
            }]
        );
        assert_eq!(edges(&s, "other"), Vec::<Edge>::new());
        q.waiting = Some("blocked by #60".into());
        assert_eq!(dependencies(&s, &q).unknown, vec![6]);
        q.waiting = Some("blocked by #6".into());
        assert_eq!(dependencies(&s, &q).pending, vec![100, 6]);
    }
    #[test]
    fn scheduler_blockers_survive_completed_history() {
        let mut s = BoardSnapshot::default();
        s.recent_done.push(drover_protocol::RecentDoneItem {
            repo: "app".into(),
            issue: 50,
            title: None,
            pr_number: None,
            merge_sha: None,
            merged_at: 1,
        });
        let q = QueueEntry {
            repo: "app".into(),
            issue: 80,
            blocked_by: vec![50],
            waiting: Some("blocked by #1".into()),
            ..QueueEntry::default()
        };
        s.queue.push(q.clone());
        assert_eq!(
            dependencies(&s, &q),
            Dependencies {
                pending: vec![1],
                completed: vec![50],
                unknown: vec![]
            }
        );
        assert_eq!(blocked_count(&s), 1);
        assert_eq!(
            edges(&s, "app"),
            vec![Edge {
                repo: "app".into(),
                prerequisite: 1,
                dependent: 80
            }]
        );
    }
    #[test]
    fn merged_issue_details_fall_back_to_the_done_record() -> Result<(), serde_json::Error> {
        let s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/board.json"))?;
        assert_eq!(issue_title(&s, "atlas", 50), "Align the last refresh");
        assert_eq!(issue_pr(&s, "atlas", 50), Some(69));
        assert_eq!(done_record(&s, "atlas", 50).map(|d| d.pr_number), Some(Some(69)));
        assert_eq!(issue_title(&s, "atlas", 9999), "atlas#9999");
        assert_eq!(issue_pr(&s, "atlas", 9999), None);
        Ok(())
    }
}
