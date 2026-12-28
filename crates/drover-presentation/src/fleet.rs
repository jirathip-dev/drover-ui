use super::board::{self, LaneGroup, classify_lane, is_active, pick_queue_entry};
use super::machines::{self, Badge};
use super::pets;
use super::repos::RepoView;
use super::signal::{self, Signal, humanize};
use super::work::{self, Phase};
use super::{Tone, filled, fmt_bytes, fmt_tok_s, in_repo, queue_key};
use drover_protocol::icons::{self, Icon};
use drover_protocol::{
    AskRecord, BoardSnapshot, EventRecord, FleetIssue, IssueStage, LaneInfo, QueueEntry, RecentDoneItem, RepoStatus,
};

/// A feed can stay open even while snapshot refreshes fail.
pub const STALE_SECONDS: i64 = 45;
pub(super) const BAR_CYCLE_MS: u64 = 900;
pub const INLINE_SPACE: f32 = 8.0;
pub const ROW_SPACE: f32 = 12.0;
pub const SHEET_SPACE: f32 = 16.0;

pub(super) const REPO_PAUSED: &str = "Repo paused";

pub const SUMMARY_LABELS: [&str; 4] = ["Live lanes", "Needs you", "Queued", "Merged · 24h"];

pub(super) fn repos(s: &BoardSnapshot) -> impl Iterator<Item = &RepoStatus> {
    s.status.iter().flat_map(|status| &status.repos)
}

pub(super) fn repo_paused(s: &BoardSnapshot, repo: &str) -> bool {
    repos(s).any(|r| r.name == repo && r.paused)
}

pub(super) fn open_ask<'a>(s: &'a BoardSnapshot, repo: &str, n: u64) -> Option<&'a AskRecord> {
    s.asks
        .iter()
        .find(|a| a.is_open() && a.repo == repo && a.issue == Some(n))
}

fn fleet_issue<'a>(s: &'a BoardSnapshot, repo: &str, n: u64) -> Option<&'a FleetIssue> {
    s.issues.iter().find(|i| i.repo == repo && i.number == n)
}

fn blocked(s: &BoardSnapshot, q: &QueueEntry) -> bool {
    !dependencies(s, q).pending.is_empty()
}

/// Count each parked or blocked issue once regardless of how many dependencies it has.
#[must_use]
pub fn blocked_count(s: &BoardSnapshot) -> usize {
    s.queue
        .iter()
        .filter(|q| is_active(q) && (q.stage == IssueStage::Parked || blocked(s, q)))
        .count()
}

/// Counts are fleet-wide, including owner asks hidden by a local repository filter.
#[must_use]
pub fn summary(s: &BoardSnapshot) -> [usize; 4] {
    let live = s.lanes.iter().filter(|l| l.is_live()).count();
    let asks = s.asks.iter().filter(|a| a.is_open()).count();
    let (queued, merged) = s.stats.as_ref().map_or_else(
        || {
            let waiting = |q: &&QueueEntry| q.stage == IssueStage::Queued && q.lane.is_none();
            let all = RepoView::default();
            let done =
                board::recent_done_items(&s.recent_done, s.status.as_ref(), &s.events, &all, "", 24, s.fetched_at);
            (s.queue.iter().filter(waiting).count(), done.len())
        },
        |stats| (stats.queued, stats.done_today),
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
        || s.queue
            .iter()
            .any(|q| q.repo == r.name && is_active(q) && (q.pr_number.is_some() || q.stage == IssueStage::Queued))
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
    let reported: Vec<u64> = q
        .waiting
        .as_deref()
        .and_then(|wait| wait.trim().strip_prefix("blocked by "))
        .unwrap_or_default()
        .split('#')
        .skip(1)
        .filter_map(|num| num.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
        .collect();
    for &n in q.blocked_by.iter().chain(&reported) {
        let entry = pick_queue_entry(&s.queue, &q.repo, n);
        let done = entry.map_or_else(|| done_record(s, &q.repo, n).is_some(), |active| !is_active(active));
        let bucket = if done {
            &mut result.completed
        } else if entry.is_some() || reported.contains(&n) {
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

/// Merged record for issue detail, falling back to the merge event that also fills the Merged list.
#[must_use]
pub fn merged(s: &BoardSnapshot, repo: &str, n: u64) -> Option<RecentDoneItem> {
    let event = || {
        let of_issue = |e: &&EventRecord| e.repo == repo && e.issue == Some(n);
        s.events.iter().filter(of_issue).find_map(board::merged_event_to_done)
    };
    done_record(s, repo, n).cloned().or_else(event)
}

/// Issue title from the fleet, the queue, then the merged record, falling back to its reference.
#[must_use]
pub fn issue_title(s: &BoardSnapshot, repo: &str, n: u64) -> String {
    fleet_issue(s, repo, n)
        .map(|i| i.title.clone())
        .or_else(|| pick_queue_entry(&s.queue, repo, n)?.title.clone())
        .or_else(|| done_record(s, repo, n)?.title.clone())
        .unwrap_or_else(|| queue_key(repo, n))
}

/// Pull request for an issue from the queue, the fleet, then the merged record.
#[must_use]
pub fn issue_pr(s: &BoardSnapshot, repo: &str, n: u64) -> Option<u64> {
    pick_queue_entry(&s.queue, repo, n)
        .and_then(|q| q.pr_number)
        .or_else(|| fleet_issue(s, repo, n)?.pr_number)
        .or_else(|| done_record(s, repo, n)?.pr_number)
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
    q.pr_number.is_some() && is_active(q) && (q.pr_draft || wait_reason(q).is_some() || blocked(s, q))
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
        || open_ask(s, &q.repo, q.issue).is_some()
        || repo_paused(s, &q.repo)
    {
        return false;
    }
    match q.waiting.as_deref().map(str::trim) {
        Some(text) if running_checks(text) => true,
        Some(reason) if !reason.is_empty() => false,
        _ => holds_check_slot(s, q),
    }
}

pub(super) fn holds_check_slot(s: &BoardSnapshot, q: &QueueEntry) -> bool {
    s.status.iter().flat_map(|status| &status.heavy.holders).any(|holder| {
        holder.repo == q.repo
            && holder.issue == Some(q.issue)
            && matches!(holder.role.as_str(), "check" | "checks" | "checking")
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneField {
    pub label: String,
    pub tone: Tone,
    pub icon: Option<Icon>,
    pub detail_only: bool,
    /// What a screen reader says instead of the icon and label. Only the machine field sets it.
    pub spoken: Option<String>,
    /// The pet at the left of the row already shows this agent, so the row leaves out the icon.
    pub agent: bool,
    /// The model's name and id when they differ. Lane detail, tooltips and the lane filter use it instead of the label.
    pub full: Option<String>,
}
impl LaneField {
    fn new(label: String, tone: Tone, icon: Option<Icon>) -> Self {
        Self {
            label,
            tone,
            icon,
            detail_only: false,
            spoken: None,
            agent: false,
            full: None,
        }
    }

    /// The longest text of the field. It always contains the label, so a filter needs only this.
    #[must_use]
    pub fn full_text(&self) -> &str {
        self.full.as_deref().unwrap_or(&self.label)
    }

    fn muted(label: String) -> Self {
        Self::new(label, Tone::Muted, None)
    }

    fn resource(label: String) -> Self {
        Self {
            detail_only: true,
            ..Self::muted(label)
        }
    }
}

/// The model of a lane: an id with a digit already gives a version, so only an id without one gives way to the name.
#[must_use]
pub fn model_field(id: Option<&str>, name: Option<&str>) -> Option<LaneField> {
    let present = |text: Option<&str>| filled(text.map(str::trim)).map(str::to_owned);
    let id = present(id)?;
    let versioned = id.contains(|c: char| c.is_ascii_digit());
    let (label, other) = match present(name).filter(|name| *name != id) {
        Some(name) if versioned => (id, Some(name)),
        Some(name) => (name, Some(id)),
        None => (id, None),
    };
    Some(LaneField {
        full: other.map(|other| format!("{label} · {other}")),
        ..LaneField::muted(label)
    })
}

/// Names and tones are carried together. Output never depends on badge order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaneRow {
    pub phase: Phase,
    /// What the row shows. Lane detail shows `state` and every field of `details`.
    pub signal: Signal,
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

fn lane_tone(lane: &LaneInfo, q: Option<&QueueEntry>, group: LaneGroup, asked: bool) -> Tone {
    if group != LaneGroup::Needs {
        return board::lane_state_tone(&lane.state);
    }
    let waits =
        asked || lane.state == "waiting-approval" || q.is_some_and(|entry| entry.stage == IssueStage::WaitingAsk);
    if waits { Tone::Need } else { Tone::Muted }
}

fn lane_signal(lane: &LaneInfo, row_state: &str, tone: Tone, needs: bool, work: &Signal) -> Signal {
    let state = humanize(row_state);
    let failed = tone == Tone::Bad || !lane.is_live() && lane.exit.is_some_and(|code| signal::exit_failed(code.into()));
    match lane.state.as_str() {
        _ if tone == Tone::Need => Signal::worded(Icon::Alert, signal::NEEDS_YOU),
        "done" | "ended" | "exited" if failed => Signal::worded(Icon::Cross, "Failed"),
        _ if failed => Signal::worded(Icon::Cross, &state),
        _ if needs => Signal::worded(Icon::Pause, &state),
        _ if lane.is_live() => work.clone(),
        "stopped" | "asleep" => Signal::worded(Icon::Pause, &state),
        "done" | "ended" | "exited" => Signal::quiet(Icon::Check, &state),
        _ => Signal::worded(Icon::Dot, &state),
    }
}

#[must_use]
pub fn lane_row(s: &BoardSnapshot, lane: &LaneInfo, fresh: bool) -> LaneRow {
    let target = lane.repo.as_deref().zip(lane.issue);
    let q = target.and_then(|(r, n)| pick_queue_entry(&s.queue, r, n));
    let issue = target.and_then(|(r, n)| fleet_issue(s, r, n));
    let ask = target.and_then(|(r, n)| open_ask(s, r, n));
    let group = classify_lane(lane, q, ask.is_some());
    let reason = ask
        .map(|a| a.question.as_str())
        .or_else(|| board::lane_hold(q))
        .map(str::to_owned);
    let (work, phase) = work::lane_work(s, lane, q);
    let needs = group == LaneGroup::Needs;
    let job = || {
        s.jobs
            .iter()
            .flatten()
            .find(|j| j.active_lane.as_ref() == Some(&lane.name))
    };
    let title = filled(
        issue
            .map(|i| i.title.as_str())
            .or_else(|| q.and_then(|entry| entry.title.as_deref())),
    );
    let state = if needs && reason.is_some() {
        "Waiting".into()
    } else {
        lane.state.replace('-', " ")
    };
    let tone = lane_tone(lane, q, group, ask.is_some());
    let signal = lane_signal(lane, &state, tone, needs, &work);
    let named = signal == work;
    let machine = machines::lane_machine(s, lane);
    LaneRow {
        phase,
        signal,
        title: title
            .or_else(|| job().map(|j| j.job.as_str()))
            .unwrap_or(if target.is_some() { "" } else { &lane.name })
            .to_owned(),
        reference: target.map_or_else(|| lane.repo.clone().unwrap_or_default(), |(r, n)| queue_key(r, n)),
        state,
        tone,
        group,
        moving: fresh
            && phase.cycle_ms > 0
            && !lane.repo.as_deref().is_some_and(|r| repo_paused(s, r))
            && lane.exit.is_none()
            && !needs
            && reason.is_none()
            && matches!(lane.state.as_str(), "running" | "working")
            && q.is_none_or(|entry| is_active(entry) && entry.stage != IssueStage::Parked),
        reason,
        details: {
            let paused = lane.repo.as_deref().is_some_and(|r| repo_paused(s, r));
            let mark = paused.then(|| LaneField::new(REPO_PAUSED.into(), Tone::Accent, None));
            mark.into_iter()
                .chain(lane_details(lane, q, machine, named, phase.tone))
                .collect()
        },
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

fn lane_details(
    lane: &LaneInfo,
    q: Option<&QueueEntry>,
    machine: Option<Badge>,
    named: bool,
    role_tone: Tone,
) -> Vec<LaneField> {
    let role = match lane.role.as_deref().unwrap_or_default() {
        "arch" => "architect",
        "rev" => "review",
        role => role,
    };
    let stage = q.map(|entry| entry.stage.as_str()).filter(|stage| *stage != role);
    let account = lane.account.as_deref().unwrap_or_default().trim();
    let acp = lane.acp.as_deref().unwrap_or_default();
    let identity = match (super::provider_short(acp.trim()), account) {
        (_, s) if s.contains('/') => s.to_owned(),
        ("", s) | (s, "") => s.to_owned(),
        (p, a) => format!("{p}/{a}"),
    };
    let glyph = icons::provider(if acp.is_empty() { &identity } else { acp });
    [
        (!role.is_empty()).then(|| LaneField {
            detail_only: named,
            ..LaneField::new(role.to_owned(), role_tone, None)
        }),
        stage.map(|stage| LaneField {
            detail_only: named || !role.is_empty(),
            ..LaneField::new(stage.to_owned(), work::phase(stage).tone, None)
        }),
        lane_pr(lane, q).map(|(pr, _)| LaneField::new(format!("PR #{pr}"), Tone::Accent, Some(Icon::Pull))),
        machine.map(|on| LaneField {
            spoken: Some(on.spoken),
            ..LaneField::new(on.label, Tone::Muted, on.icon)
        }),
        (!identity.is_empty()).then(|| LaneField {
            agent: pets::agent(lane).is_some(),
            ..LaneField::new(identity, Tone::Muted, Some(glyph))
        }),
        model_field(lane.model.as_deref(), lane.model_name.as_deref()),
        filled(lane.effort.as_deref()).map(|effort| LaneField::muted(effort.to_owned())),
        lane.tok_s
            .filter(|&tok| tok > 0)
            .map(|tok| LaneField::muted(fmt_tok_s(tok))),
        lane.rss_bytes
            .filter(|&rss| rss > 0)
            .map(|rss| LaneField::resource(fmt_bytes(rss))),
        lane.cpu_pct.map(|cpu| LaneField::resource(format!("{cpu}% CPU"))),
        lane.exit.map(|code| {
            let tone = match code {
                0 => Tone::Ok,
                _ if signal::exit_failed(code.into()) => Tone::Bad,
                _ => Tone::Muted,
            };
            LaneField::new(format!("Exit {code}"), tone, None)
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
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
    let taken = q.stage != IssueStage::Queued || q.lane.is_some() || q.pr_number.is_some() || !q.blocked_by.is_empty();
    q.waiting
        .clone()
        .or_else(|| taken.then(|| format!("Issue #{n} already assigned or held")))
}

#[must_use]
pub fn pull_rows(s: &BoardSnapshot) -> Vec<PullRow> {
    let queued = || s.queue.iter().filter(|q| is_active(q));
    let external = repos(s).flat_map(|r| {
        let untracked = move |number| !queued().any(|q| q.repo == r.name && q.pr_number == Some(number));
        let prs = r.external_prs.iter().filter(move |pr| untracked(pr.number));
        prs.map(move |pr| PullRow {
            repo: r.name.clone(),
            number: pr.number,
            issue: pr.issue,
            title: pr.title.clone(),
            branch: pr.head_branch.clone(),
            url: pr.url.clone(),
            draft: pr.draft,
            tracked: false,
            hold: link_hold(s, &r.name, pr.issue),
        })
    });
    let drafts = queued().filter(|q| q.pr_draft).filter_map(|q| {
        Some(PullRow {
            repo: q.repo.clone(),
            number: q.pr_number?,
            issue: Some(q.issue),
            title: q.title.clone().unwrap_or_default(),
            branch: String::new(),
            url: q.pr_url.clone().unwrap_or_default(),
            draft: true,
            tracked: true,
            hold: q.waiting.clone(),
        })
    });
    external.chain(drafts).collect()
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
        .filter(|q| is_active(q) && in_repo(repo, &q.repo))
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
    fn a_waiting_lane_is_amber_only_when_it_needs_the_owner() {
        let lane = |state: &str| -> LaneInfo {
            serde_json::from_value(serde_json::json!({"name": "a", "repo": "app", "issue": 1, "state": state})).unwrap()
        };
        let mut board = BoardSnapshot::default();
        for (state, tone) in [
            ("waiting-approval", Tone::Need),
            ("blocked", Tone::Muted),
            ("rate-limited", Tone::Muted),
        ] {
            assert_eq!(lane_row(&board, &lane(state), true).tone, tone, "{state}");
        }
        let ask = serde_json::json!({
            "id": "q", "repo": "app", "issue": 1, "question": "Ship it?", "status": "open", "created_at": 1,
        });
        board.asks.push(serde_json::from_value(ask).unwrap());
        assert_eq!(lane_row(&board, &lane("blocked"), true).tone, Tone::Need);
    }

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
        let tags = lane_details(&lane, Some(&q), None, false, Tone::Muted);
        assert_eq!(tags.iter().filter(|v| v.label == "fix").count(), 1);
        for value in ["claude/primary", "model", "high", "PR #11", "0% CPU"] {
            assert!(tags.iter().any(|v| v.label == value));
        }
        assert!(tags.iter().any(|v| v.label == "1M"));
        assert!(tags.iter().any(|v| v.label.contains("tok/s")));
    }
    #[test]
    fn a_lane_names_its_model_by_one_rule_for_every_provider() {
        let both = |label, full| Some((label, Some(full)));
        for (acp, model, name, shown) in [
            (
                "claude",
                Some("opus"),
                Some("Opus 5.6"),
                both("Opus 5.6", "Opus 5.6 · opus"),
            ),
            (
                "claude",
                Some("claude-opus-5-5"),
                Some("Opus 5.5"),
                both("claude-opus-5-5", "claude-opus-5-5 · Opus 5.5"),
            ),
            (
                "codex",
                Some("gpt-6-luna"),
                Some("6 Luna"),
                both("gpt-6-luna", "gpt-6-luna · 6 Luna"),
            ),
            (
                "antigravity",
                Some("gemini-4-neon"),
                Some("Gemini Neon"),
                both("gemini-4-neon", "gemini-4-neon · Gemini Neon"),
            ),
            ("claude", Some("opus"), None, Some(("opus", None))),
            ("claude", None, None, None),
            (
                "made-up",
                Some("zephyr"),
                Some("Zephyr 12"),
                both("Zephyr 12", "Zephyr 12 · zephyr"),
            ),
            (
                "made-up",
                Some("zephyr-12"),
                Some("Zephyr"),
                both("zephyr-12", "zephyr-12 · Zephyr"),
            ),
            ("made-up", Some("zephyr"), Some("zephyr"), Some(("zephyr", None))),
            ("made-up", Some("zephyr"), Some(" "), Some(("zephyr", None))),
            ("made-up", Some(""), Some("Zephyr 12"), None),
            ("made-up", None, Some("Zephyr 12"), None),
        ] {
            let lane = LaneInfo {
                acp: Some(acp.into()),
                model: model.map(str::to_owned),
                model_name: name.map(str::to_owned),
                ..LaneInfo::default()
            };
            let details = lane_row(&BoardSnapshot::default(), &lane, true).details;
            let models: Vec<_> = details.iter().filter(|f| f.icon.is_none()).collect();
            let found: Vec<_> = models.iter().map(|f| (f.label.as_str(), f.full.as_deref())).collect();
            assert_eq!(found, shown.into_iter().collect::<Vec<_>>(), "{acp} {model:?} {name:?}");
            for field in models {
                assert!(field.full_text().contains(&field.label));
                assert!(!field.detail_only);
            }
        }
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
        assert!(
            lane_details(&own, Some(&q), None, false, Tone::Muted)
                .iter()
                .any(|v| v.label == "PR #14")
        );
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
