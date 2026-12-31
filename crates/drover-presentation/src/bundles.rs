use super::board::is_active;
use super::work::{self, Phase, QueueStatus};
use super::{duration_parts, filled, fleet, fmt_age, machines, queue_key, secs_between, to_u64};
use drover_protocol::{Batch, BatchMember, BoardSnapshot, CheckedIssue, ChecksAlone, IssueStage, QueueEntry};

const CHECKING: &str = "checking";

/// Reviewed pull requests that share one check. `size` counts every member, including ones a filter hides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub key: String,
    pub state: String,
    pub since: Option<i64>,
    pub machine: Option<String>,
    pub size: u64,
    pub running: bool,
}

/// The one status line of a bundle, such as `Bundle of 3 · checking on Boat · 12m`. Screen readers get `spoken`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub label: String,
    pub spoken: String,
    pub phase: Phase,
}

/// Why a reviewed pull request is checked by itself: `note` for its row, `reason` for issue detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alone {
    pub note: String,
    pub reason: String,
}

pub(super) fn reported<'a>(s: &'a BoardSnapshot, q: &QueueEntry) -> Option<&'a CheckedIssue> {
    let mut items = s.status.iter().flat_map(|st| &st.queue_items);
    items.find(|i| i.repo == q.repo && i.issue == q.issue)
}

fn batch<'a>(s: &'a BoardSnapshot, q: &'a QueueEntry) -> Option<&'a Batch> {
    let batch = q.batch.as_ref().or_else(|| reported(s, q)?.batch.as_ref())?;
    (is_active(q) && !batch.id.is_empty()).then_some(batch)
}

pub(super) fn place(s: &BoardSnapshot, q: &QueueEntry) -> Option<usize> {
    batch(s, q)?.members.iter().position(|member| member.issue == q.issue)
}

fn members(s: &BoardSnapshot, q: &QueueEntry) -> Vec<BatchMember> {
    let Some(own) = batch(s, q) else {
        return Vec::new();
    };
    let queued = entries(s, &q.repo, &own.id).map(|(entry, _)| BatchMember {
        issue: entry.issue,
        pr: entry.pr_number,
    });
    let mut all: Vec<BatchMember> = Vec::new();
    for member in own.members.iter().cloned().chain(queued) {
        if !all.iter().any(|known| known.issue == member.issue) {
            all.push(member);
        }
    }
    all
}

fn entries<'a>(s: &'a BoardSnapshot, repo: &str, id: &str) -> impl Iterator<Item = (&'a QueueEntry, &'a Batch)> {
    s.queue
        .iter()
        .filter(move |q| q.repo == repo)
        .filter_map(|q| Some((q, batch(s, q)?)))
        .filter(move |(_, batch)| batch.id == id)
}

/// The bundle an issue is in. A batch with a single member is not a bundle.
#[must_use]
pub fn bundle(s: &BoardSnapshot, q: &QueueEntry) -> Option<Bundle> {
    let own = batch(s, q)?;
    let size = members(s, q).len();
    if size < 2 {
        return None;
    }
    let (_, shared) = entries(s, &q.repo, &own.id).next().unwrap_or((q, own));
    let state = shared.state.trim();
    let checking = state == CHECKING;
    let machine = || entries(s, &q.repo, &own.id).find_map(|(entry, _)| machines::check_machine(s, entry));
    Some(Bundle {
        key: format!("{}/{}", q.repo, own.id),
        state: state.to_owned(),
        since: shared.since,
        machine: checking.then(machine).flatten().map(|on| on.label),
        size: to_u64(size),
        running: checking && !fleet::repo_paused(s, &q.repo),
    })
}

/// Every bundle of the board once, in queue order.
#[must_use]
pub fn bundles(s: &BoardSnapshot) -> Vec<Bundle> {
    let mut all: Vec<Bundle> = Vec::new();
    for found in s.queue.iter().filter_map(|q| bundle(s, q)) {
        if !all.iter().any(|known| known.key == found.key) {
            all.push(found);
        }
    }
    all
}

impl Bundle {
    /// Names the full size, and how many members are `shown` when a filter hides the others.
    #[must_use]
    pub fn heading(&self, shown: u64, now: i64) -> Heading {
        let shown = (shown < self.size).then(|| format!("{shown} shown"));
        let work = match &self.machine {
            Some(name) => format!("{} on {name}", self.state),
            None => self.state.clone(),
        };
        let since = self.since.filter(|ts| *ts > 0);
        let line = |first: String, age: Option<String>, mark: &str| {
            let parts = [Some(first), shown.clone(), Some(work.clone()), age];
            let parts: Vec<_> = parts.into_iter().flatten().filter(|part| !part.is_empty()).collect();
            parts.join(mark)
        };
        Heading {
            label: line(
                format!("Bundle of {}", self.size),
                since.map(|ts| fmt_age(ts, now)),
                " · ",
            ),
            spoken: line(
                format!("Bundle of {} pull requests", self.size),
                since.map(|ts| spoken_age(ts, now)),
                ", ",
            ),
            phase: work::phase(match self.state.as_str() {
                CHECKING => CHECKING,
                "landing" => "ready-to-merge",
                _ => "queued",
            }),
        }
    }
}

fn spoken_age(since: i64, now: i64) -> String {
    let [(count, unit), _] = duration_parts(secs_between(since, now));
    let unit = match unit {
        's' => "second",
        'm' => "minute",
        'h' => "hour",
        _ => "day",
    };
    format!("for {count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// The other pull requests of an issue's bundle for issue detail, such as `PR #19 · Follow the selected lane`.
#[must_use]
pub fn companions(s: &BoardSnapshot, q: &QueueEntry) -> Vec<String> {
    let others = members(s, q).into_iter().filter(|member| member.issue != q.issue);
    others
        .map(|member| {
            let title = fleet::issue_title(s, &q.repo, member.issue);
            match member.pr.or_else(|| fleet::issue_pr(s, &q.repo, member.issue)) {
                Some(pr) => format!("PR #{pr} · {title}"),
                None if title == queue_key(&q.repo, member.issue) => title,
                None => format!("#{} · {title}", member.issue),
            }
        })
        .collect()
}

fn short_reason(s: &BoardSnapshot, repo: &str, why: &ChecksAlone) -> String {
    match why.code.trim() {
        "conflict" => {
            let branch = fleet::repos(s).find(|r| r.name == repo);
            let branch = branch.and_then(|r| filled(Some(r.integration.as_str())));
            format!("conflicts with {}", branch.unwrap_or("the target branch"))
        }
        "law" => "changes the law gates".to_owned(),
        "ci_edit" => "changes CI or policy files".to_owned(),
        "ratchet" => "needs its own ratchet check".to_owned(),
        "failed_check" => "failed a check at this commit".to_owned(),
        "error" => "could not join a bundle".to_owned(),
        other => other.replace(['_', '-'], " "),
    }
}

/// Why an issue's pull request is checked alone, or `None` while it is in a bundle or the server gives no reason.
#[must_use]
pub fn alone(s: &BoardSnapshot, q: &QueueEntry) -> Option<Alone> {
    let why = q
        .checks_alone
        .as_ref()
        .or_else(|| reported(s, q)?.checks_alone.as_ref())?;
    if !is_active(q) || bundle(s, q).is_some() {
        return None;
    }
    let line = |reason: &str| match reason {
        "" => "Checks alone".to_owned(),
        reason => format!("Checks alone: {reason}"),
    };
    let short = short_reason(s, &q.repo, why);
    Some(Alone {
        reason: line(filled(Some(why.reason.trim())).unwrap_or(&short)),
        note: line(&short),
    })
}

/// The status a queue row shows. Inside a bundle it leaves out what the bundle's heading already says.
#[must_use]
pub fn row_status(s: &BoardSnapshot, q: &QueueEntry, checking: bool, fresh: bool) -> QueueStatus {
    let shared = matches!(q.stage, IssueStage::Checking | IssueStage::ReadyToMerge) && bundle(s, q).is_some();
    if !shared {
        return work::queue_status(s, q, checking, fresh);
    }
    let own = QueueEntry {
        waiting: None,
        ..q.clone()
    };
    QueueStatus {
        word: None,
        machine: None,
        ..work::queue_status(s, &own, false, false)
    }
}

/// The hold reason for issue detail, without the batch id and members that the bundle already lists.
#[must_use]
pub fn detail_wait<'a>(s: &BoardSnapshot, q: &'a QueueEntry) -> Option<&'a str> {
    let wait = fleet::wait_reason(q)?;
    if bundle(s, q).is_none() {
        return Some(wait);
    }
    let (own, _) = wait.split_once("(in batch ").unwrap_or((wait, ""));
    filled(Some(own.trim())).filter(|text| !fleet::running_checks(text))
}

#[cfg(test)]
#[path = "bundles_tests.rs"]
mod tests;
