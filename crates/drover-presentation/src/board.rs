use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::repos::RepoView;
use super::{Tone, epic_of, filled, fleet, in_repo, number, queue_key, text};
use drover_protocol::{
    AskRecord, EventRecord, FleetIssue, HostIssue, IssueStage, LaneInfo, QueueEntry, RecentDoneItem, StatusSnapshot,
};

/// Board lane grouping bucket matching `LANE_GROUPS` in the Drover board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneGroup {
    Needs,
    Working,
    Gate,
    Recent,
}

impl LaneGroup {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Needs => "needs attention",
            Self::Working => "working",
            Self::Gate => "at the gate",
            Self::Recent => "recent",
        }
    }

    #[must_use]
    pub const fn tone(self) -> Tone {
        match self {
            Self::Needs => Tone::Warn,
            Self::Working => Tone::Ok,
            Self::Gate => Tone::Purple,
            Self::Recent => Tone::Muted,
        }
    }
}

pub(super) fn lane_hold(q: Option<&QueueEntry>) -> Option<&str> {
    q.and_then(|item| item.waiting.as_deref()).filter(|wait| {
        [
            "held behind",
            "blocked",
            "waiting on",
            "rate-limited",
            "paused",
            "heavy build slot busy",
            "in-flight cap",
        ]
        .iter()
        .any(|p| wait.starts_with(p))
    })
}

#[must_use]
pub fn classify_lane(lane: &LaneInfo, q: Option<&QueueEntry>, has_open_ask: bool) -> LaneGroup {
    if lane_state_tone(&lane.state) == Tone::Warn {
        return LaneGroup::Needs;
    }
    if !lane.is_live() {
        return LaneGroup::Recent;
    }
    let stage = q.map(|item| item.stage);
    if has_open_ask || stage == Some(IssueStage::WaitingAsk) || lane_hold(q).is_some() {
        return LaneGroup::Needs;
    }
    let gate_role = matches!(
        lane.role.as_deref(),
        Some("rev" | "review" | "verify" | "architect" | "design")
    );
    let gate_stage = matches!(
        stage,
        Some(IssueStage::Checking | IssueStage::Review | IssueStage::Verify | IssueStage::ReadyToMerge)
    );
    if gate_role || gate_stage {
        LaneGroup::Gate
    } else {
        LaneGroup::Working
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IssueSheetActions {
    /// `true` when the item is actively queued and the underlying issue is open (move-to-top, park/unpark, blockers).
    pub can_queue_act: bool,
    /// `true` when the item is actively queued (allows removing even if the issue closed upstream).
    pub can_remove: bool,
    /// `true` when the issue has no queue record (active or terminal), is open, and is not in a terminal stage.
    pub can_enqueue: bool,
}

#[must_use]
pub fn issue_sheet_actions(
    q: Option<&QueueEntry>,
    issue_state: &str,
    fallback_stage: Option<IssueStage>,
) -> IssueSheetActions {
    let active = q.is_some_and(is_active);
    let open = !issue_state.eq_ignore_ascii_case("closed");
    IssueSheetActions {
        can_queue_act: active && open,
        can_remove: active,
        can_enqueue: q.is_none() && open && !fallback_stage.is_some_and(IssueStage::is_terminal),
    }
}

pub(super) fn is_active(q: &QueueEntry) -> bool {
    !q.stage.is_terminal()
}

fn queue_precedence(q: &QueueEntry) -> (bool, i64) {
    (is_active(q), q.updated_at)
}

#[must_use]
pub fn pick_queue_entry<'a>(queue: &'a [QueueEntry], repo: &str, issue: u64) -> Option<&'a QueueEntry> {
    queue
        .iter()
        .filter(|q| q.repo == repo && q.issue == issue)
        .max_by_key(|q| queue_precedence(q))
}

#[must_use]
pub fn queue_map_by_key(queue: &[QueueEntry]) -> HashMap<String, &QueueEntry> {
    let mut entries: Vec<_> = queue.iter().collect();
    entries.sort_by_key(|q| queue_precedence(q));
    entries.into_iter().map(|q| (queue_key(&q.repo, q.issue), q)).collect()
}

#[must_use]
pub fn group_lanes<'a>(lanes: &'a [LaneInfo], queue: &[QueueEntry], asks: &[AskRecord]) -> GroupedLanes<'a> {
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

#[derive(Debug, Default)]
pub struct GroupedLanes<'a> {
    pub needs: Vec<&'a LaneInfo>,
    pub working: Vec<&'a LaneInfo>,
    pub gate: Vec<&'a LaneInfo>,
    pub recent: Vec<&'a LaneInfo>,
}

pub(super) fn lane_state_tone(state: &str) -> Tone {
    match state {
        "running" | "working" | "starting" => Tone::Ok,
        "blocked" | "waiting-approval" | "rate-limited" => Tone::Warn,
        "failed" | "dead" | "killed" | "error" => Tone::Bad,
        _ => Tone::Muted,
    }
}

#[must_use]
pub const fn stage_tone(stage: IssueStage) -> Tone {
    match stage {
        IssueStage::Impl | IssueStage::Fix | IssueStage::Merged => Tone::Ok,
        IssueStage::Review | IssueStage::Verify | IssueStage::Design | IssueStage::Architect => Tone::Purple,
        IssueStage::Checking | IssueStage::ReadyToMerge | IssueStage::Spike => Tone::Cyan,
        IssueStage::WaitingAsk | IssueStage::Parked => Tone::Warn,
        IssueStage::Queued | IssueStage::Closed | IssueStage::Unknown => Tone::Muted,
    }
}

#[must_use]
pub fn recent_done_items(
    recent_done: &[RecentDoneItem],
    status: Option<&StatusSnapshot>,
    events: &[EventRecord],
    view: &RepoView,
    search: &str,
    hours: u64,
    now_sec: i64,
) -> Vec<RecentDoneItem> {
    let cutoff = now_sec.saturating_sub(i64::try_from(hours.saturating_mul(3600)).unwrap_or(86_400));
    let mut by_key: HashMap<String, RecentDoneItem> = HashMap::new();
    let reported = recent_done.iter().chain(status.iter().flat_map(|st| &st.recent_done));
    for item in reported.cloned().chain(events.iter().filter_map(merged_event_to_done)) {
        let key = queue_key(&item.repo, item.issue);
        let expired = item.merged_at > 0 && item.merged_at < cutoff;
        if !expired && by_key.get(&key).is_none_or(|prev| item.merged_at >= prev.merged_at) {
            by_key.insert(key, item);
        }
    }
    let query = search.trim().to_ascii_lowercase();
    let mut out: Vec<RecentDoneItem> = by_key
        .into_iter()
        .filter(|(key, it)| {
            let (title, sha) = (it.title.as_deref(), it.merge_sha.as_deref());
            let haystack = format!("{key} {} {}", title.unwrap_or_default(), sha.unwrap_or_default());
            view.shows(&it.repo) && haystack.to_ascii_lowercase().contains(&query)
        })
        .map(|(_, it)| it)
        .collect();
    out.sort_by_key(|it| Reverse((it.merged_at, it.issue)));
    out
}

fn merged_event_to_done(ev: &EventRecord) -> Option<RecentDoneItem> {
    Some(RecentDoneItem {
        repo: ev.repo.clone(),
        issue: ev.issue.filter(|_| ev.kind == "merged")?,
        title: text(&ev.data, &["title"]).map(str::to_owned),
        pr_number: number(&ev.data, &["pr", "pr_number"]),
        merge_sha: text(&ev.data, &["merge_sha", "sha"]).map(str::to_owned),
        merged_at: ev.ts,
    })
}

#[must_use]
pub fn filter_backlog_issues<'a>(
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
            let hay = format!("#{} {} {}", it.number, it.title, it.labels.join(" "));
            hay.to_ascii_lowercase().contains(&query)
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowStep {
    pub id: &'static str,
    pub state: StepState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Done,
    Active,
    Fail,
    Todo,
}

#[must_use]
pub fn workflow_steps(q: &QueueEntry) -> Vec<WorkflowStep> {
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
            } else if active_idx == Some(idx) || (q.stage == IssueStage::Fix && *id == "impl") {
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerdictEntry {
    pub kind: String,
    pub verdict: String,
    pub pass: bool,
    pub tone: Tone,
    pub body: String,
    pub ts: i64,
}

#[must_use]
pub fn is_verdict_event_kind(kind: &str) -> bool {
    kind.contains("verdict")
        || matches!(
            kind,
            "review" | "review-pass" | "review-fail" | "verify" | "verify-pass" | "verify-fail"
        )
}

type Verdict = (&'static str, Tone);

const PASS: Verdict = ("PASS", Tone::Ok);
const FAIL: Verdict = ("FAIL", Tone::Bad);
const VERDICT_TEXT: [&str; 5] = ["body", "summary", "findings", "tail", "reason"];

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn opening_verdict(text: &str, whole: bool) -> Option<Verdict> {
    [("pass", PASS), ("fail", FAIL), ("approve", PASS), ("reject", FAIL)]
        .into_iter()
        .find_map(|(word, verdict)| {
            let (head, rest) = text.split_at_checked(word.len())?;
            (head.eq_ignore_ascii_case(word) && !(whole && rest.starts_with(is_word))).then_some(verdict)
        })
}

fn marked_verdict(text: &str) -> Option<Verdict> {
    let lower = text.to_ascii_lowercase();
    lower
        .rmatch_indices("verdict:")
        .filter(|(at, _)| !lower[..*at].ends_with(is_word))
        .map(|(at, marker)| lower[at + marker.len()..].trim_start_matches(|c: char| c.is_ascii_whitespace()))
        .filter(|rest| rest.starts_with("pass") || rest.starts_with("fail"))
        .find_map(|rest| opening_verdict(rest, true))
}

fn event_verdict(ev: &EventRecord) -> VerdictEntry {
    let texts = |keys: &'static [&str]| keys.iter().filter_map(|key| ev.data.get(key)?.as_str());
    let direct = filled(texts(&["verdict", "status", "result"]).next().map(str::trim));
    let opening = text(&ev.data, &["body"]).and_then(|body| opening_verdict(body.trim_start(), true));
    let (label, tone) = opening
        .or_else(|| texts(&VERDICT_TEXT).filter_map(marked_verdict).next_back())
        .unwrap_or(match ev.kind.as_str() {
            kind if kind.ends_with("pass") => PASS,
            kind if kind.ends_with("fail") => FAIL,
            _ => ("REVIEW", Tone::Muted),
        });
    let own = direct.and_then(|verdict| opening_verdict(verdict, false));
    let body = texts(&VERDICT_TEXT).next().unwrap_or_default();
    VerdictEntry::new(
        &ev.kind,
        direct.unwrap_or(label),
        own.map_or(tone, |v| v.1),
        body,
        ev.ts,
    )
}

impl VerdictEntry {
    fn new(kind: &str, verdict: &str, tone: Tone, body: &str, ts: i64) -> Self {
        Self {
            kind: kind.to_owned(),
            verdict: verdict.to_owned(),
            pass: tone == Tone::Ok,
            tone,
            body: body.to_owned(),
            ts,
        }
    }
}

#[must_use]
pub fn issue_verdicts<'a>(
    q: Option<&QueueEntry>,
    events: impl IntoIterator<Item = &'a EventRecord>,
    repo: &str,
    issue: u64,
) -> Vec<VerdictEntry> {
    let mut seen = HashSet::new();
    let mut out: Vec<_> = events
        .into_iter()
        .filter(|ev| ev.repo == repo && ev.issue == Some(issue) && seen.insert(ev.seq))
        .filter(|ev| is_verdict_event_kind(&ev.kind))
        .map(event_verdict)
        .collect();
    if out.is_empty()
        && let Some(entry) = q
        && let Some(last) = filled(entry.last_verdict.as_deref().map(str::trim))
    {
        let verdict = opening_verdict(last, false).or_else(|| marked_verdict(last));
        let tone = verdict.map_or(Tone::Muted, |v| v.1);
        out.push(VerdictEntry::new("review", last, tone, "", entry.updated_at));
    }
    out.sort_by_key(|v| Reverse(v.ts));
    out
}

/// Event filter chips matching the Events tab in the Drover board.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EventFilter {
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
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Important,
        Self::Asks,
        Self::Merges,
        Self::Checks,
        Self::Lanes,
        Self::Queue,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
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

#[must_use]
pub fn event_matches_filter(ev: &EventRecord, filter: EventFilter) -> bool {
    let body = text(&ev.data, &["body"]).unwrap_or_default();
    drover_protocol::event_in_group(&ev.kind, body, filter.label())
}

/// One event keeps its status in the list, its detail and across all three clients.
#[must_use]
pub fn event_tone(kind: &str) -> Tone {
    if kind.contains("fail") || kind.contains("error") || kind.contains("kill") || kind == "conflict" {
        Tone::Bad
    } else if kind == "merged" || kind.ends_with("-pass") || kind == "ask-answered" {
        Tone::Ok
    } else if ["ask", "park", "pause", "warn", "limit"]
        .iter()
        .any(|s| kind.contains(s))
    {
        Tone::Warn
    } else if kind.starts_with("pr-") || kind.starts_with("review") {
        Tone::Purple
    } else {
        Tone::Muted
    }
}

#[must_use]
pub fn event_summary(ev: &EventRecord) -> (String, String, Tone) {
    let target = ev
        .issue
        .map_or_else(|| ev.repo.clone(), |issue| queue_key(&ev.repo, issue));
    let detail = text(&ev.data, &["summary", "title", "message", "question", "error", "lane"]);
    (
        format!("{} · {target}", ev.kind),
        detail.unwrap_or_default().to_owned(),
        event_tone(&ev.kind),
    )
}

#[must_use]
pub fn event_pr_number(ev: &EventRecord) -> Option<u64> {
    number(&ev.data, &["pr_number", "pr"])
}

#[must_use]
pub fn event_sha(ev: &EventRecord) -> Option<&str> {
    filled(text(&ev.data, &["merge_sha", "head_sha", "sha"]))
}

#[must_use]
pub fn event_lane_name(ev: &EventRecord) -> Option<&str> {
    filled(text(&ev.data, &["lane", "name"]))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLineKind {
    File,
    Meta,
    Hunk,
    Add,
    Del,
    Context,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiffStats {
    pub files: usize,
    pub additions: usize,
    pub deletions: usize,
}

fn hunk_counts(line: &str) -> Option<(usize, usize)> {
    let count = |range: &str| match range.split_once(',') {
        Some((_, count)) => count.parse().ok(),
        None => range.parse::<usize>().ok().map(|_| 1),
    };
    let mut ranges = line.strip_prefix("@@ ")?.split(" @@").next()?.split_whitespace();
    let old = count(ranges.next()?.strip_prefix('-')?)?;
    Some((old, count(ranges.next()?.strip_prefix('+')?)?))
}

fn is_diff_meta_header(line: &str) -> bool {
    [
        "+++ ",
        "+++\t",
        "--- ",
        "---\t",
        "index ",
        "new file ",
        "deleted file ",
        "old mode ",
        "new mode ",
        "rename ",
        "similarity ",
        "Binary files ",
        "diff -",
    ]
    .iter()
    .any(|prefix| line.starts_with(prefix))
}

fn classify_diff_line(line: &str, left: &mut (usize, usize)) -> DiffLineKind {
    if line.starts_with("diff --git ") {
        *left = (0, 0);
        return DiffLineKind::File;
    }
    if line.starts_with("@@ ") || line == "@@" {
        *left = hunk_counts(line).unwrap_or((usize::MAX, usize::MAX));
        return DiffLineKind::Hunk;
    }
    if *left == (0, 0) && is_diff_meta_header(line) {
        return DiffLineKind::Meta;
    }
    let (kind, old, new) = match line.chars().next() {
        Some('+') => (DiffLineKind::Add, 0, 1),
        Some('-') => (DiffLineKind::Del, 1, 0),
        _ if line.starts_with("\\ No newline") => (DiffLineKind::Context, 0, 0),
        _ => (DiffLineKind::Context, 1, 1),
    };
    *left = (left.0.saturating_sub(old), left.1.saturating_sub(new));
    kind
}

#[must_use]
pub fn classify_diff_lines(diff: &str) -> Vec<(DiffLineKind, &str)> {
    let mut left = (0, 0);
    diff.lines()
        .map(|line| (classify_diff_line(line, &mut left), line))
        .collect()
}

/// Lines of a patch every client draws before it points at the forge for the rest.
pub const DIFF_LINE_LIMIT: usize = 800;

/// Totals of a whole patch beside the part of it a client draws.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiffSummary {
    pub total: DiffStats,
    pub files_shown: usize,
    pub lines: usize,
    pub lines_shown: usize,
}

impl DiffSummary {
    pub(super) fn new(rows: &[(DiffLineKind, &str)]) -> Self {
        let lines_shown = rows.len().min(DIFF_LINE_LIMIT);
        Self {
            total: diff_stats(rows),
            files_shown: diff_stats(rows.split_at(lines_shown).0).files,
            lines: rows.len(),
            lines_shown,
        }
    }

    /// Header text for the whole patch, whatever part of it is drawn.
    #[must_use]
    pub fn totals(&self) -> String {
        let DiffStats {
            files,
            additions,
            deletions,
        } = self.total;
        let noun = if files == 1 { "file" } else { "files" };
        format!("{files} {noun} · +{additions} −{deletions}")
    }

    /// What a shortened patch leaves out, or `None` when every line is drawn.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        let lines = format!("{} of {} lines", self.lines_shown, self.lines);
        let files = format!("{} of {} files", self.files_shown, self.total.files);
        (self.lines_shown < self.lines).then(|| {
            if self.files_shown < self.total.files {
                format!("Showing {files}, {lines}")
            } else {
                format!("Showing {lines}")
            }
        })
    }
}

fn diff_stats(lines: &[(DiffLineKind, &str)]) -> DiffStats {
    let count = |kind| lines.iter().filter(|(k, _)| *k == kind).count();
    let new_files = lines
        .iter()
        .filter(|(kind, line)| *kind == DiffLineKind::Meta && line.starts_with("+++"))
        .count();
    DiffStats {
        files: match count(DiffLineKind::File) {
            0 => new_files,
            files => files,
        },
        additions: count(DiffLineKind::Add),
        deletions: count(DiffLineKind::Del),
    }
}

#[must_use]
pub fn is_queue_entry_in_progress(q: &QueueEntry) -> bool {
    q.lane.is_some() || !matches!(q.stage, IssueStage::Queued | IssueStage::Parked)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RankedQueueEntry<'a> {
    pub entry: &'a QueueEntry,
    pub rank: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueSegment<'a> {
    Epic {
        slug: String,
        items: Vec<RankedQueueEntry<'a>>,
    },
    Single(RankedQueueEntry<'a>),
}

#[must_use]
pub fn queue_order(queue: &[QueueEntry], repo_filter: &str) -> Vec<usize> {
    let mut waiting: Vec<_> = queue
        .iter()
        .enumerate()
        .filter(|(_, q)| is_active(q) && !is_queue_entry_in_progress(q) && in_repo(repo_filter, &q.repo))
        .collect();
    waiting.sort_by_key(|(_, q)| q.position);
    waiting.into_iter().map(|(idx, _)| idx).collect()
}

#[must_use]
pub fn queue_ranks(queue: &[QueueEntry], repo_filter: &str) -> HashMap<String, usize> {
    queue_order(queue, repo_filter)
        .into_iter()
        .filter_map(|idx| queue.get(idx))
        .enumerate()
        .map(|(k, q)| (queue_key(&q.repo, q.issue), k + 1))
        .collect()
}

#[must_use]
pub fn partition_queue_sections<'a>(
    queue: &'a [QueueEntry],
    labels_by_key: &HashMap<String, &[String], impl std::hash::BuildHasher>,
    view: &RepoView,
    search: &str,
) -> (Vec<RankedQueueEntry<'a>>, Vec<RankedQueueEntry<'a>>) {
    let ranks = queue_ranks(queue, view.repo().unwrap_or_default());
    let query = search.trim().to_lowercase();
    let mut active = Vec::new();
    let mut queued = Vec::new();
    for entry in queue.iter().filter(|q| is_active(q) && view.shows(&q.repo)) {
        let key = queue_key(&entry.repo, entry.issue);
        let labels = labels_by_key.get(&key).copied().unwrap_or_default();
        if !query.is_empty() && !queue_search_text(entry, labels).contains(&query) {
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

/// Lowercase text a queue search matches: reference, title, stage, labels, lane, hold reason, blockers and draft status.
#[must_use]
pub fn queue_search_text(q: &QueueEntry, labels: &[String]) -> String {
    let waiting = q.waiting.as_deref().unwrap_or_default().trim();
    let mut named = q.blocked_by.iter().map(u64::to_string).collect::<Vec<_>>().join(" ");
    if waiting.to_ascii_lowercase().starts_with("blocked") {
        named = format!("{named} {waiting}");
    }
    let blockers = super::parse_blockers(&named, q.issue);
    let blocked = if blockers.is_empty() { "" } else { "blocked by " };
    format!(
        "{}#{} {} {} {} {} {waiting} {blocked}{} {}",
        q.repo,
        q.issue,
        q.title.as_deref().unwrap_or_default(),
        q.stage.as_str(),
        labels.join(" "),
        q.lane.as_deref().unwrap_or_default(),
        fleet::refs(&blockers),
        if q.pr_draft { "draft" } else { "" }
    )
    .to_lowercase()
}

#[must_use]
pub fn group_queue_segments<'a>(
    entries: &[RankedQueueEntry<'a>],
    labels_by_key: &HashMap<String, &[String], impl std::hash::BuildHasher>,
    epic_group: bool,
) -> Vec<QueueSegment<'a>> {
    let mut out: Vec<QueueSegment<'a>> = Vec::new();
    for item in entries {
        let labels = labels_by_key.get(&queue_key(&item.entry.repo, item.entry.issue));
        let Some(epic) = labels.filter(|_| epic_group).and_then(|labels| epic_of(labels)) else {
            out.push(QueueSegment::Single(item.clone()));
            continue;
        };
        let group = out.iter_mut().find_map(|segment| match segment {
            QueueSegment::Epic { slug, items } if slug == epic => Some(items),
            _ => None,
        });
        match group {
            Some(items) => items.push(item.clone()),
            None => out.push(QueueSegment::Epic {
                slug: epic.to_owned(),
                items: vec![item.clone()],
            }),
        }
    }
    out
}

/// Merged and total member counts of one epic.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EpicProgress {
    pub merged: usize,
    pub total: usize,
}

/// Epic slug to merged/total over every known member, open or closed, counting each issue once.
#[must_use]
pub fn epic_progress(
    open: &[FleetIssue],
    closed: &[FleetIssue],
    queue: &[QueueEntry],
) -> HashMap<String, EpicProgress> {
    let merged = queue
        .iter()
        .filter(|q| q.stage == IssueStage::Merged)
        .map(|q| queue_key(&q.repo, q.issue))
        .collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    let mut out: HashMap<String, EpicProgress> = HashMap::new();
    for issue in open.iter().chain(closed) {
        let Some(slug) = epic_of(&issue.labels) else {
            continue;
        };
        let key = queue_key(&issue.repo, issue.number);
        if !seen.insert(key.clone()) {
            continue;
        }
        let p = out.entry(slug.to_owned()).or_default();
        p.total += 1;
        if issue.state.eq_ignore_ascii_case("closed") || merged.contains(&key) {
            p.merged += 1;
        }
    }
    out
}

/// Epic header count, `merged/total merged`, falling back to the visible member count for an unknown epic.
#[must_use]
pub fn epic_progress_label(
    progress: &HashMap<String, EpicProgress, impl std::hash::BuildHasher>,
    slug: &str,
    visible: usize,
) -> String {
    let (merged, total) = progress.get(slug).map_or((0, visible), |p| (p.merged, p.total));
    format!("{merged}/{total} merged")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(number: u64, state: &str, epic: &str) -> FleetIssue {
        serde_json::from_value(serde_json::json!({
            "repo": "app", "number": number, "title": format!("issue {number}"),
            "state": state, "labels": [format!("epic:{epic}")]
        }))
        .unwrap()
    }

    #[test]
    fn epic_progress_counts_closed_members_and_merged_queue_entries() {
        let open = [
            issue(1, "open", "auth"),
            issue(2, "open", "auth"),
            issue(9, "open", "billing"),
        ];
        let closed = [
            issue(3, "closed", "auth"),
            issue(4, "closed", "auth"),
            issue(1, "closed", "auth"),
        ];
        let queue = [QueueEntry {
            repo: "app".into(),
            issue: 2,
            stage: IssueStage::Merged,
            ..QueueEntry::default()
        }];
        let progress = epic_progress(&open, &closed, &queue);
        assert_eq!(progress["auth"], EpicProgress { merged: 3, total: 4 });
        assert_eq!(progress["billing"], EpicProgress { merged: 0, total: 1 });
        assert_eq!(epic_progress_label(&progress, "auth", 1), "3/4 merged");
        assert_eq!(epic_progress_label(&progress, "ghost", 2), "0/2 merged");
    }

    #[test]
    fn queue_search_matches_holds_blockers_and_drafts() {
        let held = QueueEntry {
            repo: "app".into(),
            issue: 7,
            waiting: Some("held behind PR #999".into()),
            ..QueueEntry::default()
        };
        let blocked = QueueEntry {
            repo: "app".into(),
            issue: 8,
            blocked_by: vec![5],
            waiting: Some("blocked by #6".into()),
            pr_draft: true,
            ..QueueEntry::default()
        };
        let queue = [held, blocked];
        let labels: HashMap<String, &[String]> = HashMap::new();
        let found = |query: &str| {
            let (active, queued) = partition_queue_sections(&queue, &labels, &RepoView::default(), query);
            active.iter().chain(&queued).map(|r| r.entry.issue).collect::<Vec<_>>()
        };
        assert_eq!(found("Held behind"), [7]);
        assert_eq!(found("blocked by #5, #6"), [8]);
        assert_eq!(found("#6"), [8]);
        assert_eq!(found("draft"), [8]);
        assert_eq!(found("app#7"), [7]);
    }
}
