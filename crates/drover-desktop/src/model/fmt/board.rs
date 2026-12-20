//! Board-level view helpers: lane grouping, telemetry, `done 24h`, backlog, workflow stepper, verdicts, events, diffs, and transcripts.

use std::collections::{HashMap, HashSet};

use drover_client::{
    AskRecord, EventRecord, HostIssue, IssueStage, LaneInfo, QueueEntry, RecentDoneItem, StatusSnapshot,
};
use serde_json::Value;

use super::{Tone, epic_of, fmt_age, fmt_bytes, fmt_tok_s, queue_key};

/// Board lane grouping bucket matching `LANE_GROUPS` in `web/src/app.js`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LaneGroup {
    Needs,
    Working,
    Gate,
    Recent,
}

impl LaneGroup {
    /// Section header label.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Needs => "needs attention",
            Self::Working => "working",
            Self::Gate => "at the gate",
            Self::Recent => "recent",
        }
    }

    /// Section header tone.
    #[must_use]
    pub(crate) const fn tone(self) -> Tone {
        match self {
            Self::Needs => Tone::Warn,
            Self::Working => Tone::Ok,
            Self::Gate => Tone::Purple,
            Self::Recent => Tone::Muted,
        }
    }
}

/// Classifies one lane into its board section (`needs`, `working`, `gate`, `recent`).
#[must_use]
pub(crate) fn classify_lane(lane: &LaneInfo, q: Option<&QueueEntry>, has_open_ask: bool) -> LaneGroup {
    let st = lane.state.as_str();
    if matches!(st, "blocked" | "waiting-approval" | "rate-limited") {
        return LaneGroup::Needs;
    }
    if !lane.is_live() {
        return LaneGroup::Recent;
    }
    let stage = q.map(|item| item.stage);
    let blocked_wait = q
        .and_then(|item| item.waiting.as_deref())
        .is_some_and(|w| w.starts_with("blocked"));
    if has_open_ask || stage == Some(IssueStage::WaitingAsk) || blocked_wait {
        return LaneGroup::Needs;
    }
    let is_gate_role = matches!(
        lane.role.as_deref(),
        Some("rev" | "review" | "verify" | "architect" | "design")
    );
    let is_gate_stage = matches!(
        stage,
        Some(IssueStage::Checking | IssueStage::Review | IssueStage::Verify | IssueStage::ReadyToMerge)
    );
    if is_gate_role || is_gate_stage {
        LaneGroup::Gate
    } else {
        LaneGroup::Working
    }
}

/// Queue mutation eligibility for the Issue Detail sheet (matches web `issueSheetActions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IssueSheetActions {
    /// `true` when the item is actively queued and the underlying issue is open (move-to-top, park/unpark, blockers).
    pub can_queue_act: bool,
    /// `true` when the item is actively queued (allows removing even if the issue closed upstream).
    pub can_remove: bool,
    /// `true` when the issue has no queue record (active or terminal), is open, and is not in a terminal stage.
    pub can_enqueue: bool,
}

/// Computes which queue mutations are legal for an Issue Detail sheet (parity with web `issueSheetActions()`).
#[must_use]
pub(crate) fn issue_sheet_actions(
    q: Option<&QueueEntry>,
    issue_state: &str,
    fallback_stage: Option<IssueStage>,
) -> IssueSheetActions {
    let active = q.is_some_and(|entry| !entry.stage.is_terminal());
    let stage = q
        .map(|entry| entry.stage)
        .or(fallback_stage)
        .unwrap_or(IssueStage::Queued);
    let is_terminal_stage = stage.is_terminal();
    let is_closed_issue = issue_state.eq_ignore_ascii_case("closed");
    IssueSheetActions {
        can_queue_act: active && !is_closed_issue,
        can_remove: active,
        can_enqueue: q.is_none() && !is_closed_issue && !is_terminal_stage,
    }
}

/// Chooses the preferred queue entry when snapshots contain both a terminal and an active record for the same issue.
#[must_use]
pub(crate) fn prefer_queue_entry<'a>(prev: Option<&'a QueueEntry>, next: &'a QueueEntry) -> &'a QueueEntry {
    let Some(prev) = prev else {
        return next;
    };
    let prev_active = !prev.stage.is_terminal();
    let next_active = !next.stage.is_terminal();
    if prev_active != next_active {
        return if next_active { next } else { prev };
    }
    if next.updated_at >= prev.updated_at { next } else { prev }
}

/// Finds the preferred queue entry for `(repo, issue)`, preferring active records over terminal ones.
#[must_use]
pub(crate) fn pick_queue_entry<'a>(queue: &'a [QueueEntry], repo: &str, issue: u64) -> Option<&'a QueueEntry> {
    let mut picked: Option<&'a QueueEntry> = None;
    for entry in queue.iter().filter(|q| q.repo == repo && q.issue == issue) {
        picked = Some(prefer_queue_entry(picked, entry));
    }
    picked
}

/// Indexes queue entries by `repo#issue`, preferring active records over terminal ones.
#[must_use]
pub(crate) fn queue_map_by_key(queue: &[QueueEntry]) -> HashMap<String, &QueueEntry> {
    let mut by_key: HashMap<String, &QueueEntry> = HashMap::new();
    for entry in queue {
        let key = queue_key(&entry.repo, entry.issue);
        let chosen = prefer_queue_entry(by_key.get(&key).copied(), entry);
        by_key.insert(key, chosen);
    }
    by_key
}

/// Groups lanes into `(needs, working, gate, recent)` buckets.
#[must_use]
pub(crate) fn group_lanes<'a>(lanes: &'a [LaneInfo], queue: &[QueueEntry], asks: &[AskRecord]) -> GroupedLanes<'a> {
    let q_by_key = queue_map_by_key(queue);
    let asked: HashSet<String> = asks
        .iter()
        .filter(|a| a.is_open())
        .filter_map(|a| a.issue.map(|num| queue_key(&a.repo, num)))
        .collect();
    let mut out = GroupedLanes::default();
    for lane in lanes {
        let key = lane.repo.as_deref().zip(lane.issue).map(|(r, n)| queue_key(r, n));
        let q = key.as_deref().and_then(|k| q_by_key.get(k).copied());
        let is_asked = key.as_deref().is_some_and(|k| asked.contains(k));
        match classify_lane(lane, q, is_asked) {
            LaneGroup::Needs => out.needs.push(lane),
            LaneGroup::Working => out.working.push(lane),
            LaneGroup::Gate => out.gate.push(lane),
            LaneGroup::Recent => out.recent.push(lane),
        }
    }
    out
}

/// Lanes partitioned by board section.
#[derive(Debug, Default)]
pub(crate) struct GroupedLanes<'a> {
    pub needs: Vec<&'a LaneInfo>,
    pub working: Vec<&'a LaneInfo>,
    pub gate: Vec<&'a LaneInfo>,
    pub recent: Vec<&'a LaneInfo>,
}

impl GroupedLanes<'_> {
    /// Total count of active (`needs + working + gate`) lanes.
    #[must_use]
    pub(crate) fn active_count(&self) -> usize {
        self.needs.len() + self.working.len() + self.gate.len()
    }
}

/// Maps a lane's raw state string to a semantic color [`Tone`].
#[must_use]
pub(crate) fn lane_state_tone(state: &str) -> Tone {
    match state {
        "running" | "working" | "starting" => Tone::Ok,
        "blocked" | "waiting-approval" | "rate-limited" => Tone::Warn,
        "failed" | "dead" | "killed" | "error" => Tone::Bad,
        _ => Tone::Muted,
    }
}

/// Maps an [`IssueStage`] to a semantic color [`Tone`].
#[must_use]
pub(crate) const fn stage_tone(stage: IssueStage) -> Tone {
    match stage {
        IssueStage::Impl | IssueStage::Fix | IssueStage::Merged => Tone::Ok,
        IssueStage::Review | IssueStage::Verify | IssueStage::Design | IssueStage::Architect => Tone::Purple,
        IssueStage::Checking | IssueStage::ReadyToMerge | IssueStage::Spike => Tone::Cyan,
        IssueStage::WaitingAsk | IssueStage::Parked => Tone::Warn,
        IssueStage::Queued | IssueStage::Closed | IssueStage::Unknown => Tone::Muted,
    }
}

/// Compact telemetry badges for a lane (`role`, `stage`, `account`, `model`, `effort`, `age`, `tok/s`, `rss`, `cpu`, `pr`).
#[must_use]
pub(crate) fn lane_telemetry_tags(lane: &LaneInfo, q: Option<&QueueEntry>, now_sec: i64) -> Vec<String> {
    let mut tags = Vec::new();
    if let Some(role) = lane.role.as_deref().filter(|s| !s.is_empty()) {
        tags.push(role.to_owned());
    }
    if let Some(stage) = q.map(|item| item.stage.as_str()) {
        tags.push(stage.to_owned());
    }
    if let Some(acct) = lane.account.as_deref().filter(|s| !s.is_empty()) {
        tags.push(acct.to_owned());
    }
    if let Some(model) = lane.model.as_deref().filter(|s| !s.is_empty()) {
        tags.push(model.to_owned());
    }
    if let Some(effort) = lane.effort.as_deref().filter(|s| !s.is_empty()) {
        tags.push(effort.to_owned());
    }
    if let Some(since) = lane.since.filter(|&ts| ts > 0) {
        let age = fmt_age(since, now_sec);
        if !age.is_empty() {
            tags.push(age);
        }
    }
    if let Some(tok_s) = lane.tok_s.filter(|&v| v > 0) {
        tags.push(fmt_tok_s(tok_s));
    }
    if let Some(rss) = lane.rss_bytes.filter(|&v| v > 0) {
        tags.push(fmt_bytes(rss));
    }
    if let Some(cpu) = lane.cpu_pct.filter(|&v| v > 0) {
        tags.push(format!("{cpu}% cpu"));
    }
    if let Some(pr) = lane.pr_number.or_else(|| q.and_then(|item| item.pr_number)) {
        tags.push(format!("PR #{pr}"));
    }
    if let Some(exit) = lane.exit {
        tags.push(format!("exit {exit}"));
    }
    tags
}

/// Merges and filters recently merged issues within `hours`, newest first (matches `recentDoneItems()`).
#[must_use]
pub(crate) fn recent_done_items(
    recent_done: &[RecentDoneItem],
    status: Option<&StatusSnapshot>,
    events: &[EventRecord],
    repo_filter: &str,
    search: &str,
    hours: u64,
    now_sec: i64,
) -> Vec<RecentDoneItem> {
    let cutoff = now_sec.saturating_sub(i64::try_from(hours.saturating_mul(3600)).unwrap_or(86_400));
    let mut by_key: HashMap<String, RecentDoneItem> = HashMap::new();
    let mut insert = |item: RecentDoneItem| {
        if item.merged_at > 0 && item.merged_at < cutoff {
            return;
        }
        let key = queue_key(&item.repo, item.issue);
        if by_key.get(&key).is_none_or(|prev| item.merged_at >= prev.merged_at) {
            by_key.insert(key, item);
        }
    };
    for item in recent_done {
        insert(item.clone());
    }
    if let Some(st) = status {
        for item in &st.recent_done {
            insert(item.clone());
        }
    }
    for item in events.iter().filter_map(merged_event_to_done) {
        insert(item);
    }
    let query = search.trim().to_ascii_lowercase();
    let mut out: Vec<RecentDoneItem> = by_key
        .into_values()
        .filter(|it| repo_filter.is_empty() || it.repo == repo_filter)
        .filter(|it| matches_done_search(it, &query))
        .collect();
    out.sort_by(|a, b| b.merged_at.cmp(&a.merged_at).then(b.issue.cmp(&a.issue)));
    out
}

fn merged_event_to_done(ev: &EventRecord) -> Option<RecentDoneItem> {
    if ev.kind != "merged" {
        return None;
    }
    let issue = ev.issue?;
    let title = ev.data.get("title").and_then(Value::as_str).map(str::to_owned);
    let pr_number = ev
        .data
        .get("pr")
        .or_else(|| ev.data.get("pr_number"))
        .and_then(Value::as_u64);
    let merge_sha = ev
        .data
        .get("merge_sha")
        .or_else(|| ev.data.get("sha"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some(RecentDoneItem {
        repo: ev.repo.clone(),
        issue,
        title,
        pr_number,
        merge_sha,
        merged_at: ev.ts,
    })
}

fn matches_done_search(it: &RecentDoneItem, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    format!(
        "{}#{} {} {}",
        it.repo,
        it.issue,
        it.title.as_deref().unwrap_or(""),
        it.merge_sha.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase()
    .contains(query)
}

/// Filters unqueued backlog issues for one repo by search text.
#[must_use]
pub(crate) fn filter_backlog_issues<'a>(
    issues: &'a [HostIssue],
    queue: &[QueueEntry],
    repo: &str,
    search: &str,
) -> Vec<&'a HostIssue> {
    let queued: HashSet<u64> = queue.iter().filter(|q| q.repo == repo).map(|q| q.issue).collect();
    let query = search.trim().to_ascii_lowercase();
    issues
        .iter()
        .filter(|it| !queued.contains(&it.number))
        .filter(|it| it.state.is_empty() || it.state.eq_ignore_ascii_case("open"))
        .filter(|it| {
            if query.is_empty() {
                return true;
            }
            let hay = format!("#{} {} {}", it.number, it.title, it.labels.join(" ")).to_ascii_lowercase();
            hay.contains(&query)
        })
        .collect()
}

/// One step in an issue's workflow progress bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkflowStep {
    pub id: &'static str,
    pub state: StepState,
}

/// State of one workflow step pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepState {
    Done,
    Active,
    Fail,
    Todo,
}

/// Builds the workflow stage stepper pills (`design -> architect -> impl -> checking -> review -> verify -> merge`).
#[must_use]
pub(crate) fn workflow_steps(q: &QueueEntry) -> Vec<WorkflowStep> {
    let stages: [(&'static str, IssueStage); 7] = [
        ("design", IssueStage::Design),
        ("architect", IssueStage::Architect),
        ("impl", IssueStage::Impl),
        ("checking", IssueStage::Checking),
        ("review", IssueStage::Review),
        ("verify", IssueStage::Verify),
        ("merge", IssueStage::ReadyToMerge),
    ];
    let active_idx = stages.iter().position(|(_, s)| *s == q.stage);
    stages
        .iter()
        .enumerate()
        .map(|(idx, (id, _))| {
            let done_explicit = q.workflow.done.iter().any(|d| d.eq_ignore_ascii_case(id));
            let state = if q.stage == IssueStage::Merged || done_explicit {
                StepState::Done
            } else if active_idx == Some(idx) {
                if q.stage == IssueStage::Fix {
                    StepState::Fail
                } else {
                    StepState::Active
                }
            } else if q.stage == IssueStage::Fix && *id == "impl" {
                StepState::Active
            } else if active_idx.is_some_and(|cur| idx < cur) {
                StepState::Done
            } else {
                StepState::Todo
            };
            WorkflowStep { id, state }
        })
        .collect()
}

/// One review/verify verdict entry shown in the Issue Detail sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerdictEntry {
    pub kind: String,
    pub verdict: String,
    pub pass: bool,
    pub tone: Tone,
    pub body: String,
    pub ts: i64,
}

/// Returns `true` when `kind` represents a review or verify verdict event.
#[must_use]
pub(crate) fn is_verdict_event_kind(kind: &str) -> bool {
    kind.contains("verdict")
        || matches!(
            kind,
            "review" | "review-pass" | "review-fail" | "verify" | "verify-pass" | "verify-fail"
        )
}

const fn is_ascii_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn direct_verdict_tone(trimmed: &str) -> Option<Tone> {
    let bytes = trimmed.as_bytes();
    for (prefix, tone) in [
        ("pass", Tone::Ok),
        ("approve", Tone::Ok),
        ("fail", Tone::Bad),
        ("reject", Tone::Bad),
    ] {
        if bytes
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
        {
            return Some(tone);
        }
    }
    None
}

fn leading_verdict_tone(text: &str) -> Option<(&'static str, Tone)> {
    let bytes = text.trim_start().as_bytes();
    for (prefix, label, tone) in [
        ("pass", "PASS", Tone::Ok),
        ("approve", "PASS", Tone::Ok),
        ("fail", "FAIL", Tone::Bad),
        ("reject", "FAIL", Tone::Bad),
    ] {
        let matches = bytes
            .get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()));
        let next_is_word = bytes.get(prefix.len()).copied().is_some_and(is_ascii_word_byte);
        if matches && !next_is_word {
            return Some((label, tone));
        }
    }
    None
}

fn extract_last_verdict_marker(text: &str) -> Option<(&'static str, Tone)> {
    let bytes = text.as_bytes();
    let needle = b"verdict:";
    let mut last = None;
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        let prev_is_word = i
            .checked_sub(1)
            .and_then(|idx| bytes.get(idx).copied())
            .is_some_and(is_ascii_word_byte);
        let matches_needle = bytes
            .get(i..i + needle.len())
            .is_some_and(|slice| slice.eq_ignore_ascii_case(needle));
        if !prev_is_word && matches_needle {
            let mut j = i + needle.len();
            while bytes.get(j).copied().is_some_and(|b| b.is_ascii_whitespace()) {
                j += 1;
            }
            if let Some(rest) = bytes.get(j..) {
                for (word, label, tone) in [("pass", "PASS", Tone::Ok), ("fail", "FAIL", Tone::Bad)] {
                    let word_match = rest
                        .get(..word.len())
                        .is_some_and(|s| s.eq_ignore_ascii_case(word.as_bytes()));
                    let after_is_word = rest.get(word.len()).copied().is_some_and(is_ascii_word_byte);
                    if word_match && !after_is_word {
                        last = Some((label, tone));
                        break;
                    }
                }
            }
        }
        i += 1;
    }
    last
}

fn classify_verdict_text(raw: &str) -> Tone {
    let trimmed = raw.trim();
    if let Some(tone) = direct_verdict_tone(trimmed) {
        return tone;
    }
    if let Some((_, tone)) = extract_last_verdict_marker(trimmed) {
        return tone;
    }
    Tone::Muted
}

fn extract_event_verdict(ev: &EventRecord) -> (String, Tone) {
    let direct = ["verdict", "status", "result"]
        .iter()
        .find_map(|key| ev.data.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if let Some(val) = direct
        && let Some(tone) = direct_verdict_tone(val)
    {
        return (val.to_owned(), tone);
    }
    let body = ev.data.get("body").and_then(Value::as_str).unwrap_or("");
    if let Some((label, tone)) = leading_verdict_tone(body) {
        return (direct.unwrap_or(label).to_owned(), tone);
    }
    let mut last_marker = None;
    for key in ["body", "summary", "findings", "tail", "reason"] {
        if let Some(text) = ev.data.get(key).and_then(Value::as_str)
            && let Some(found) = extract_last_verdict_marker(text)
        {
            last_marker = Some(found);
        }
    }
    if let Some((label, tone)) = last_marker {
        return (direct.unwrap_or(label).to_owned(), tone);
    }
    if ev.kind.ends_with("pass") {
        return (direct.unwrap_or("PASS").to_owned(), Tone::Ok);
    }
    if ev.kind.ends_with("fail") {
        return (direct.unwrap_or("FAIL").to_owned(), Tone::Bad);
    }
    (direct.unwrap_or("REVIEW").to_owned(), Tone::Muted)
}

fn event_to_verdict(ev: &EventRecord) -> Option<VerdictEntry> {
    if !is_verdict_event_kind(&ev.kind) {
        return None;
    }
    let (verdict, tone) = extract_event_verdict(ev);
    let body = ["body", "summary", "findings", "tail", "reason"]
        .iter()
        .find_map(|key| ev.data.get(*key).and_then(Value::as_str))
        .unwrap_or("")
        .to_owned();
    Some(VerdictEntry {
        kind: ev.kind.clone(),
        verdict,
        pass: tone == Tone::Ok,
        tone,
        body,
        ts: ev.ts,
    })
}

/// Collects latest and historical review/verify verdicts for `(repo, issue)`.
#[must_use]
pub(crate) fn issue_verdicts<'a>(
    q: Option<&QueueEntry>,
    events: impl IntoIterator<Item = &'a EventRecord>,
    repo: &str,
    issue: u64,
) -> Vec<VerdictEntry> {
    let mut seen_seqs = HashSet::new();
    let mut out = Vec::new();
    for ev in events {
        if ev.repo == repo
            && ev.issue == Some(issue)
            && seen_seqs.insert(ev.seq)
            && let Some(entry) = event_to_verdict(ev)
        {
            out.push(entry);
        }
    }
    if out.is_empty()
        && let Some(lv) = q
            .and_then(|item| item.last_verdict.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let tone = classify_verdict_text(lv);
        out.push(VerdictEntry {
            kind: "review".to_owned(),
            verdict: lv.to_owned(),
            pass: tone == Tone::Ok,
            tone,
            body: String::new(),
            ts: q.map_or(0, |item| item.updated_at),
        });
    }
    out
}

/// Event filter chips matching the Events tab in `web/src/app.js`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EventFilter {
    #[default]
    All,
    Important,
    Asks,
    Merges,
    Checks,
    Lanes,
    Queue,
}

impl EventFilter {
    pub(crate) const ALL: [Self; 7] = [
        Self::All,
        Self::Important,
        Self::Asks,
        Self::Merges,
        Self::Checks,
        Self::Lanes,
        Self::Queue,
    ];

    /// Display label.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Important => "important",
            Self::Asks => "asks",
            Self::Merges => "merges",
            Self::Checks => "checks",
            Self::Lanes => "lanes",
            Self::Queue => "queue",
        }
    }
}

/// Returns whether `ev` matches the chosen [`EventFilter`].
#[must_use]
pub(crate) fn event_matches_filter(ev: &EventRecord, filter: EventFilter) -> bool {
    let k = ev.kind.as_str();
    match filter {
        EventFilter::All => true,
        EventFilter::Important => {
            matches!(
                k,
                "merged"
                    | "ask-opened"
                    | "ask-answered"
                    | "checks-fail"
                    | "review-fail"
                    | "verify-fail"
                    | "lane-failed"
                    | "pr-opened"
                    | "conflict"
            ) || k.contains("fail")
                || k.contains("error")
        }
        EventFilter::Asks => k.starts_with("ask"),
        EventFilter::Merges => k == "merged" || k.starts_with("pr-") || k.contains("merge"),
        EventFilter::Checks => {
            k.starts_with("check") || k.starts_with("gate") || k.starts_with("review") || k.starts_with("verify")
        }
        EventFilter::Lanes => k.starts_with("lane"),
        EventFilter::Queue => k.starts_with("queue") || k.starts_with("issue") || k.starts_with("stage"),
    }
}

/// Concise human-readable title and detail for an event row.
#[must_use]
pub(crate) fn event_summary(ev: &EventRecord) -> (String, String, Tone) {
    let target = match ev.issue {
        Some(num) => format!("{}#{num}", ev.repo),
        None => ev.repo.clone(),
    };
    let detail = ev
        .data
        .get("summary")
        .or_else(|| ev.data.get("title"))
        .or_else(|| ev.data.get("message"))
        .or_else(|| ev.data.get("question"))
        .or_else(|| ev.data.get("error"))
        .or_else(|| ev.data.get("lane"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let tone = if ev.kind == "merged" || ev.kind.ends_with("-pass") || ev.kind == "ask-answered" {
        Tone::Ok
    } else if ev.kind.contains("fail") || ev.kind.contains("error") || ev.kind == "conflict" {
        Tone::Bad
    } else if ev.kind.starts_with("ask") || ev.kind.contains("park") || ev.kind.contains("pause") {
        Tone::Warn
    } else if ev.kind.starts_with("pr-") || ev.kind.starts_with("review") {
        Tone::Purple
    } else {
        Tone::Muted
    };
    (format!("{} · {target}", ev.kind), detail, tone)
}

/// Extracts a PR number referenced in an event's JSON `data`, if any.
#[must_use]
pub(crate) fn event_pr_number(ev: &EventRecord) -> Option<u64> {
    ev.data
        .get("pr_number")
        .or_else(|| ev.data.get("pr"))
        .and_then(Value::as_u64)
}

/// Extracts a commit SHA referenced in an event's JSON `data`, if any.
#[must_use]
pub(crate) fn event_sha(ev: &EventRecord) -> Option<&str> {
    ev.data
        .get("merge_sha")
        .or_else(|| ev.data.get("head_sha"))
        .or_else(|| ev.data.get("sha"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// Extracts a lane name referenced in an event's JSON `data`, if any.
#[must_use]
pub(crate) fn event_lane_name(ev: &EventRecord) -> Option<&str> {
    ev.data
        .get("lane")
        .or_else(|| ev.data.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

/// Classification of one unified diff line for syntax coloring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiffLineKind {
    File,
    Meta,
    Hunk,
    Add,
    Del,
    Context,
}

/// Diff addition/deletion counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DiffStats {
    pub files: usize,
    pub additions: usize,
    pub deletions: usize,
}

#[derive(Debug, Clone, Copy)]
enum DiffHunkState {
    Outside,
    Bounded { old_rem: usize, new_rem: usize },
    Unbounded,
}

fn parse_hunk_range_count(token: &str, prefix: char) -> Option<usize> {
    let rest = token.strip_prefix(prefix)?;
    match rest.split_once(',') {
        Some((_, count)) => count.parse().ok(),
        None => rest.parse::<usize>().ok().map(|_| 1),
    }
}

fn parse_hunk_counts(line: &str) -> Option<(usize, usize)> {
    let after = line.strip_prefix("@@ ")?;
    let header = after.split(" @@").next()?;
    let mut parts = header.split_whitespace();
    let old_count = parse_hunk_range_count(parts.next()?, '-')?;
    let new_count = parse_hunk_range_count(parts.next()?, '+')?;
    Some((old_count, new_count))
}

fn is_diff_meta_header(line: &str) -> bool {
    line.starts_with("+++ ")
        || line.starts_with("+++\t")
        || line.starts_with("--- ")
        || line.starts_with("---\t")
        || line.starts_with("index ")
        || line.starts_with("new file ")
        || line.starts_with("deleted file ")
        || line.starts_with("old mode ")
        || line.starts_with("new mode ")
        || line.starts_with("rename ")
        || line.starts_with("similarity ")
        || line.starts_with("Binary files ")
        || line.starts_with("diff -")
}

fn classify_diff_line_with_state(line: &str, state: &mut DiffHunkState) -> DiffLineKind {
    if line.starts_with("diff --git ") {
        *state = DiffHunkState::Outside;
        return DiffLineKind::File;
    }
    if line.starts_with("@@ ") || line == "@@" {
        *state = match parse_hunk_counts(line) {
            Some((0, 0)) => DiffHunkState::Outside,
            Some((old_rem, new_rem)) => DiffHunkState::Bounded { old_rem, new_rem },
            None => DiffHunkState::Unbounded,
        };
        return DiffLineKind::Hunk;
    }
    if matches!(*state, DiffHunkState::Outside) && is_diff_meta_header(line) {
        return DiffLineKind::Meta;
    }
    let kind = if line.starts_with('+') {
        if let DiffHunkState::Bounded { new_rem, .. } = state {
            *new_rem = new_rem.saturating_sub(1);
        }
        DiffLineKind::Add
    } else if line.starts_with('-') {
        if let DiffHunkState::Bounded { old_rem, .. } = state {
            *old_rem = old_rem.saturating_sub(1);
        }
        DiffLineKind::Del
    } else {
        if !line.starts_with("\\ No newline")
            && let DiffHunkState::Bounded { old_rem, new_rem } = state
        {
            *old_rem = old_rem.saturating_sub(1);
            *new_rem = new_rem.saturating_sub(1);
        }
        DiffLineKind::Context
    };
    if matches!(*state, DiffHunkState::Bounded { old_rem: 0, new_rem: 0 }) {
        *state = DiffHunkState::Outside;
    }
    kind
}

/// Classifies all lines of a unified diff with hunk-range tracking so added/removed lines starting
/// with `++` or `--` inside hunks are treated as `Add`/`Del` while subsequent file headers in plain
/// `diff -u` output are classified as `Meta`.
#[must_use]
pub(crate) fn classify_diff_lines(diff: &str) -> Vec<(DiffLineKind, &str)> {
    let mut state = DiffHunkState::Outside;
    diff.lines()
        .map(|line| (classify_diff_line_with_state(line, &mut state), line))
        .collect()
}

/// Computes file/addition/deletion counts for a unified diff string.
#[must_use]
pub(crate) fn diff_stats(diff: &str) -> DiffStats {
    let mut stats = DiffStats::default();
    let mut plus_headers: usize = 0;
    for (kind, line) in classify_diff_lines(diff) {
        match kind {
            DiffLineKind::File => stats.files += 1,
            DiffLineKind::Meta if line.starts_with("+++ ") || line.starts_with("+++\t") => {
                plus_headers += 1;
            }
            DiffLineKind::Add => stats.additions += 1,
            DiffLineKind::Del => stats.deletions += 1,
            DiffLineKind::Meta | DiffLineKind::Hunk | DiffLineKind::Context => {}
        }
    }
    if stats.files == 0 && plus_headers > 0 {
        stats.files = plus_headers;
    }
    stats
}

/// One parsed row from a lane's live transcript tail (`[tool] title (status)` or plain text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TranscriptLine {
    Tool { title: String, status: String },
    Heading(String),
    Code(String),
    Text(String),
}

/// Parses a lane log tail into structured transcript entries matching Web UI `laneLogHtml()`.
#[must_use]
pub(crate) fn parse_lane_transcript(tail: &str) -> Vec<TranscriptLine> {
    let mut out = Vec::new();
    let mut in_fence = false;
    for raw in tail.lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            out.push(TranscriptLine::Code(raw.to_owned()));
            continue;
        }
        if let Some(rest) = raw.strip_prefix("[tool] ") {
            let (title, status) = parse_tool_status(rest);
            out.push(TranscriptLine::Tool { title, status });
        } else if let Some(heading) = trimmed
            .strip_prefix("# ")
            .or_else(|| trimmed.strip_prefix("## "))
            .or_else(|| trimmed.strip_prefix("### "))
        {
            out.push(TranscriptLine::Heading(heading.trim().to_owned()));
        } else {
            out.push(TranscriptLine::Text(raw.to_owned()));
        }
    }
    out
}

fn parse_tool_status(rest: &str) -> (String, String) {
    for status in ["completed", "failed", "pending", "in_progress"] {
        let suffix = format!("({status})");
        if let Some(prefix) = rest.trim_end().strip_suffix(&suffix) {
            return (prefix.trim_end().to_owned(), status.to_owned());
        }
    }
    (rest.to_owned(), String::new())
}

/// Returns `true` when a non-terminal queue entry belongs in the `in progress` section rather than waiting `queued`.
#[must_use]
pub(crate) fn is_queue_entry_in_progress(q: &QueueEntry) -> bool {
    q.lane.is_some() || !matches!(q.stage, IssueStage::Queued | IssueStage::Parked)
}

/// One queue entry paired with its optional 1-based scheduling rank (`None` for in-progress rows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RankedQueueEntry<'a> {
    pub entry: &'a QueueEntry,
    pub rank: Option<usize>,
}

/// One visual queue segment preserving first-occurrence priority order:
/// either a collapsible `epic:<slug>` group placed at its first member's position, or an ungrouped single row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum QueueSegment<'a> {
    Epic {
        slug: String,
        items: Vec<RankedQueueEntry<'a>>,
    },
    Single(RankedQueueEntry<'a>),
}

/// Computes 1-based scheduling ranks (`"repo#issue" -> 1..=n`) for waiting queue entries in `position` order,
/// optionally scoped to one `repo_filter`. Search never renumbers ranks (matches Web `queueRanks`).
#[must_use]
pub(crate) fn queue_ranks(queue: &[QueueEntry], repo_filter: &str) -> HashMap<String, usize> {
    let mut waiting: Vec<(usize, &QueueEntry)> = queue
        .iter()
        .enumerate()
        .filter(|(_, q)| {
            !q.stage.is_terminal()
                && !is_queue_entry_in_progress(q)
                && (repo_filter.is_empty() || q.repo == repo_filter)
        })
        .collect();
    waiting.sort_by_key(|&(idx, q)| (q.position, idx));
    waiting
        .into_iter()
        .enumerate()
        .map(|(k, (_, q))| (queue_key(&q.repo, q.issue), k + 1))
        .collect()
}

/// Partitions active (non-terminal) queue entries into `(in_progress, queued)`, filtering by `repo_filter` and `search`.
/// Waiting entries are sorted by their 1-based scheduling rank, which is computed before search filtering so
/// searching never renumbers queue priority ranks.
#[must_use]
pub(crate) fn partition_queue_sections<'a>(
    queue: &'a [QueueEntry],
    labels_by_key: &HashMap<String, &[String]>,
    repo_filter: &str,
    search: &str,
) -> (Vec<RankedQueueEntry<'a>>, Vec<RankedQueueEntry<'a>>) {
    let ranks = queue_ranks(queue, repo_filter);
    let query = search.trim().to_ascii_lowercase();
    let mut active = Vec::new();
    let mut queued = Vec::new();
    for entry in queue {
        if entry.stage.is_terminal() {
            continue;
        }
        if !repo_filter.is_empty() && entry.repo != repo_filter {
            continue;
        }
        let key = queue_key(&entry.repo, entry.issue);
        let labels = labels_by_key.get(&key).copied().unwrap_or(&[]);
        if !matches_queue_search(entry, labels, &query) {
            continue;
        }
        if is_queue_entry_in_progress(entry) {
            active.push(RankedQueueEntry { entry, rank: None });
        } else {
            let rank = ranks.get(&key).copied();
            queued.push(RankedQueueEntry { entry, rank });
        }
    }
    queued.sort_by_key(|item| item.rank.unwrap_or(usize::MAX));
    (active, queued)
}

fn matches_queue_search(q: &QueueEntry, labels: &[String], query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let hay = format!(
        "{}#{} {} {} {}",
        q.repo,
        q.issue,
        q.title.as_deref().unwrap_or(""),
        q.stage.as_str(),
        labels.join(" ")
    )
    .to_ascii_lowercase();
    hay.contains(query)
}

/// Groups ranked queue rows in first-occurrence order (matches Web `epicSegments`):
/// - When `epic_group` is `false`, returns every entry as a `Single` in exact input order.
/// - When `epic_group` is `true`, each epic gathers its members at its first member's position,
///   while ungrouped issues remain inline at their exact priority position.
#[must_use]
pub(crate) fn group_queue_segments<'a>(
    entries: &[RankedQueueEntry<'a>],
    labels_by_key: &HashMap<String, &[String]>,
    epic_group: bool,
) -> Vec<QueueSegment<'a>> {
    if !epic_group {
        return entries.iter().cloned().map(QueueSegment::Single).collect();
    }
    let mut out: Vec<QueueSegment<'a>> = Vec::new();
    let mut epic_positions: HashMap<String, usize> = HashMap::new();
    for item in entries {
        let key = queue_key(&item.entry.repo, item.entry.issue);
        let epic = labels_by_key.get(&key).and_then(|lbls| epic_of(lbls));
        if let Some(slug) = epic {
            if let Some(&pos) = epic_positions.get(slug) {
                if let Some(QueueSegment::Epic { items, .. }) = out.get_mut(pos) {
                    items.push(item.clone());
                }
            } else {
                epic_positions.insert(slug.to_owned(), out.len());
                out.push(QueueSegment::Epic {
                    slug: slug.to_owned(),
                    items: vec![item.clone()],
                });
            }
        } else {
            out.push(QueueSegment::Single(item.clone()));
        }
    }
    out
}
