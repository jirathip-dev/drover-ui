use super::machines::{self, Badge};
use super::row_pets::{self, RowPet};
use super::signal::{self, Signal};
use super::work::{self, Phase};
use super::{bundles, fleet, queue_key};
use drover_protocol::{BoardSnapshot, IssueStage, QueueEntry};

/// Heading of the section for running checks on Lanes, below `working`.
pub const LABEL: &str = "testing";

const STAGE: &str = "checking";

/// One pull request whose check runs now. A client adds the motion of `phase` while its data is live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestRow {
    pub repo: String,
    pub issue: u64,
    pub reference: String,
    pub title: String,
    pub pr: Option<u64>,
    /// When the check started, or the last change of the issue on a server that does not say.
    pub since: i64,
    pub machine: Option<Badge>,
    pub signal: Signal,
    pub phase: Phase,
    pub pet: RowPet,
    /// Lowercase text a filter on Lanes matches.
    pub search: String,
}

fn retried(wait: &str) -> Option<usize> {
    let (count, _) = wait.strip_prefix("checks running on ")?.split_once(" of ")?;
    count.parse().ok()
}

fn runs(s: &BoardSnapshot, q: &QueueEntry) -> bool {
    let wait = q.waiting.as_deref().unwrap_or_default().trim();
    let reported = || machines::running_check(s, q).is_some() || fleet::holds_check_slot(s, q);
    q.stage == IssueStage::Checking
        && match retried(wait) {
            Some(count) => bundles::place(s, q).map_or_else(reported, |place| place < count),
            None if wait.is_empty() => reported(),
            None => fleet::running_checks(wait) || wait.starts_with("checks running "),
        }
}

fn row(s: &BoardSnapshot, q: &QueueEntry) -> TestRow {
    let stage = signal::stage(STAGE);
    let reference = queue_key(&q.repo, q.issue);
    let title = fleet::issue_title(s, &q.repo, q.issue);
    let machine = machines::check_machine(s, q);
    let started = machines::running_check(s, q).and_then(|check| check.since);
    let on = machine.as_ref().map_or("", |on| on.label.as_str());
    let pr = q.pr_number.map_or_else(String::new, |n| format!("PR #{n}"));
    TestRow {
        search: format!("{reference} {title} {pr} {on} {LABEL}").to_lowercase(),
        repo: q.repo.clone(),
        issue: q.issue,
        reference,
        title,
        pr: q.pr_number,
        since: started.filter(|ts| *ts > 0).unwrap_or(q.updated_at),
        machine,
        signal: Signal {
            label: format!("{}, running", stage.label),
            word: None,
            ..stage
        },
        phase: work::phase(STAGE),
        pet: row_pets::checking(s),
    }
}

/// Every pull request whose check runs now, in queue order. One that waits for a slot, is held or is parked is not here.
#[must_use]
pub fn rows(s: &BoardSnapshot) -> Vec<TestRow> {
    s.queue.iter().filter(|q| runs(s, q)).map(|q| row(s, q)).collect()
}

/// The number on the Lanes tab: live agents and running checks together.
#[must_use]
pub fn lanes_count(s: &BoardSnapshot) -> usize {
    let agents = s.lanes.iter().filter(|lane| lane.is_live()).count();
    agents + s.queue.iter().filter(|q| runs(s, q)).count()
}

/// What a screen reader says for the number on the Lanes tab.
#[must_use]
pub fn count_label(count: usize) -> String {
    format!("{count} active")
}

#[cfg(test)]
#[path = "testing_tests.rs"]
mod tests;
