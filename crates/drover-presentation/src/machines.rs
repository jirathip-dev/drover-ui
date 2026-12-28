use super::{Tone, board::is_active, filled};
use drover_protocol::icons::{self, Icon};
use drover_protocol::{BoardSnapshot, CheckRun, LaneInfo, Place, QueueEntry, RunsOn, StatusSnapshot};

/// A machine or repository host: rows show `icon` and `label`, details add `caption`, screen readers get `spoken`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub caption: String,
    pub label: String,
    pub icon: Option<Icon>,
    pub spoken: String,
}

/// One entry of the slot line in Fleet status, such as `checks Mini 2/3`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotCount {
    pub label: String,
    pub tone: Tone,
}

fn machine(on: &RunsOn) -> Option<Badge> {
    let name = filled(Some(on.name.trim()))?;
    let (icon, kind) = match on.place {
        Place::Host => (Some(Icon::Host), ", host machine"),
        Place::Cloud => (Some(Icon::Cloud), ", cloud machine"),
        Place::Unknown => (None, ""),
    };
    Some(Badge {
        caption: "Runs on".to_owned(),
        label: name.to_owned(),
        icon,
        spoken: format!("Runs on {name}{kind}"),
    })
}

/// The machine of a lane that is still running, from the lane itself or the status feed.
#[must_use]
pub fn lane_machine(s: &BoardSnapshot, lane: &LaneInfo) -> Option<Badge> {
    if !lane.is_live() || lane.exit.is_some() {
        return None;
    }
    let reported = || {
        let mut lanes = s.status.iter().flat_map(|st| &st.active_lanes);
        lanes.find(|l| l.name == lane.name)?.runs_on.as_ref()
    };
    machine(lane.runs_on.as_ref().or_else(reported)?)
}

pub(super) fn running_check<'a>(s: &'a BoardSnapshot, q: &'a QueueEntry) -> Option<&'a CheckRun> {
    q.check.as_ref().or_else(|| {
        let mut items = s.status.iter().flat_map(|st| &st.queue_items);
        items.find(|i| i.repo == q.repo && i.issue == q.issue)?.check.as_ref()
    })
}

pub(super) fn check_machine(s: &BoardSnapshot, q: &QueueEntry) -> Option<Badge> {
    machine(running_check(s, q)?.runs_on.as_ref()?)
}

/// The machine of an issue's running check, else of its running lane.
#[must_use]
pub fn queue_machine(s: &BoardSnapshot, q: &QueueEntry) -> Option<Badge> {
    if !is_active(q) {
        return None;
    }
    let lanes = || {
        let own = |l: &&LaneInfo| {
            l.repo.as_ref() == Some(&q.repo)
                && l.issue == Some(q.issue)
                && q.lane.as_ref().is_none_or(|name| l.name == *name)
        };
        s.lanes.iter().filter(own).find_map(|l| lane_machine(s, l))
    };
    check_machine(s, q).or_else(lanes)
}

/// The service that hosts a repository, from `repos[].provider`.
#[must_use]
pub fn repo_host(provider: &str) -> Option<Badge> {
    let provider = filled(Some(provider.trim()))?;
    let icon = icons::repo_host(&provider.to_ascii_lowercase());
    let name = match icon {
        Some(Icon::Anvil) => "Anvil",
        Some(Icon::Github) => "GitHub",
        Some(Icon::Gitlab) => "GitLab",
        _ => provider,
    };
    Some(Badge {
        caption: "Hosted on".to_owned(),
        label: name.to_owned(),
        icon,
        spoken: format!("Hosted on {name}"),
    })
}

/// The lines of issue detail: `Runs on` while a lane or check runs, then `Hosted on`.
#[must_use]
pub fn issue_places(s: &BoardSnapshot, repo: &str, q: Option<&QueueEntry>) -> Vec<Badge> {
    let mut repos = s.status.iter().flat_map(|st| &st.repos);
    let host = repos.find(|r| r.name == repo).and_then(|r| repo_host(&r.provider));
    let machine = q.and_then(|entry| queue_machine(s, entry));
    machine.into_iter().chain(host).collect()
}

/// Heavy build slots as `(active, max)`.
#[must_use]
pub fn heavy_slots(st: &StatusSnapshot) -> (usize, usize) {
    (st.heavy.active.max(st.heavy_in_flight), st.heavy.max.max(st.heavy_cap))
}

fn slots(label: &str, (active, max): (usize, usize)) -> Option<SlotCount> {
    (active > 0 || max > 0).then(|| SlotCount {
        label: format!("{label} {active}/{max}"),
        tone: if max > 0 && active >= max {
            Tone::Accent
        } else {
            Tone::Muted
        },
    })
}

/// Heavy build slots, then check slots for each machine in the server's order.
#[must_use]
pub fn slot_counts(st: &StatusSnapshot) -> Vec<SlotCount> {
    let checks = st.check_slots.iter().filter_map(|slot| {
        let name = filled(Some(slot.runs_on.name.trim()))?;
        slots(&format!("checks {name}"), (slot.active, slot.max))
    });
    slots("heavy", heavy_slots(st)).into_iter().chain(checks).collect()
}

#[cfg(test)]
#[path = "machines_tests.rs"]
mod tests;
