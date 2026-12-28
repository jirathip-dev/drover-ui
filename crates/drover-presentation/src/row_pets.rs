use std::collections::BTreeSet;

use drover_protocol::icons::Icon;
use drover_protocol::{BoardSnapshot, IssueStage, LaneInfo, QueueEntry};

use super::fleet::{self, LaneRow};
use super::pets::{self, Act, Picture, Pose};
use super::work::{self, QueueStatus};
use super::{Tone, board, bundles, provider_short, signal};

/// What an issue does while no agent works on it. It is the badge on Drover's own pet; the pet of an agent has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Checking,
    Waiting,
    Held,
    NeedsYou,
}

impl Mark {
    #[must_use]
    pub const fn icon(self) -> Icon {
        match self {
            Self::Checking => Icon::Setup,
            Self::Waiting => Icon::Jobs,
            Self::Held => Icon::Pause,
            Self::NeedsYou => Icon::Alert,
        }
    }

    #[must_use]
    pub const fn tone(self) -> Tone {
        match self {
            Self::Checking => Tone::Cyan,
            Self::Waiting | Self::Held => Tone::Muted,
            Self::NeedsYou => Tone::Need,
        }
    }

    /// Whether the pet is pale, because nothing happens on the issue.
    #[must_use]
    pub const fn dim(self) -> bool {
        matches!(self, Self::Waiting | Self::Held)
    }

    const fn act(self) -> Act {
        match self {
            Self::Checking => Act::Reviewing,
            Self::Waiting | Self::Held => Act::Idle,
            Self::NeedsYou => Act::Waiting,
        }
    }
}

/// The pet at the left of a Queue or Lanes row. A row without one keeps its space empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowPet {
    pub picture: Picture,
    /// Name of the agent or Drover, for screen readers and the tooltip. It adds a state that the row itself leaves out.
    pub agent: String,
    pub act: Act,
    /// Whether the pet moves while the board is live.
    pub moving: bool,
    /// The badge at the lower right corner, on Drover's own pet only.
    pub mark: Option<Mark>,
}

/// The frame of a row's pet. While checks run it moves slowly, and on a held issue its eyes are closed.
#[must_use]
pub fn pose(act: Act, mark: Option<Mark>, moving: bool, ms: u64) -> Pose {
    match mark {
        Some(Mark::Held) => pets::NAP,
        Some(Mark::Checking) => pets::pose(act, moving, ms / 7 * 4),
        _ => pets::pose(act, moving, ms),
    }
}

const fn act(icon: Icon, live: bool) -> Act {
    match icon {
        Icon::Alert => Act::Waiting,
        Icon::Cross | Icon::Fail => Act::Failed,
        Icon::Review | Icon::Setup => Act::Reviewing,
        Icon::Pause | Icon::Queue | Icon::Merge | Icon::Check => Act::Idle,
        _ if live => Act::Working,
        _ => Act::Idle,
    }
}

fn pet(s: &BoardSnapshot, lane: &LaneInfo, act: Act, moving: bool) -> Option<RowPet> {
    let agent = pets::agent(lane)?;
    let name = agent.strip_suffix("-acp").unwrap_or(agent);
    Some(RowPet {
        picture: pets::picture(s, Some(agent)),
        agent: signal::humanize(provider_short(name)),
        act,
        moving: moving || act == Act::Waiting,
        mark: None,
    })
}

/// The pet of a lane, doing what the row's icon says.
#[must_use]
pub fn lane(s: &BoardSnapshot, lane: &LaneInfo, row: &LaneRow) -> Option<RowPet> {
    pet(s, lane, act(row.signal.icon, lane.is_live()), row.moving)
}

fn held(s: &BoardSnapshot, q: &QueueEntry) -> bool {
    let says = |wait: &str| {
        let starts = ["held", "blocked", "parked", "stopped"];
        wait.contains("paused") || starts.iter().any(|word| wait.starts_with(word))
    };
    q.stage == IssueStage::Parked
        || q.pr_draft
        || fleet::repo_paused(s, &q.repo)
        || !fleet::dependencies(s, q).pending.is_empty()
        || fleet::wait_reason(q).is_some_and(|wait| says(&wait.to_ascii_lowercase()))
}

fn mark(s: &BoardSnapshot, q: &QueueEntry, status: &QueueStatus) -> Option<Mark> {
    let bundled = || q.stage == IssueStage::Checking && bundles::bundle(s, q).is_some_and(|bundle| bundle.running);
    if !board::is_active(q) {
        None
    } else if status.reason_tone == Tone::Need {
        Some(Mark::NeedsYou)
    } else if q.stage != IssueStage::Parked && !board::is_queue_entry_in_progress(q) {
        None
    } else if work::checks_run(s, q) || bundled() {
        Some(Mark::Checking)
    } else if held(s, q) {
        Some(Mark::Held)
    } else {
        Some(Mark::Waiting)
    }
}

fn drover(s: &BoardSnapshot, status: &QueueStatus, mark: Mark) -> RowPet {
    let silent = status.word.is_none() && status.reason.is_none();
    let agent = match mark {
        Mark::Waiting if silent => "Drover, waiting",
        Mark::Held if silent => "Drover, held",
        _ => "Drover",
    };
    own(s, agent, mark)
}

pub(super) fn checking(s: &BoardSnapshot) -> RowPet {
    own(s, "Drover", Mark::Checking)
}

fn own(s: &BoardSnapshot, agent: &str, mark: Mark) -> RowPet {
    RowPet {
        picture: pets::drover(s),
        agent: agent.to_owned(),
        act: mark.act(),
        moving: !mark.dim(),
        mark: Some(mark),
    }
}

/// The pet of the agent that works on an issue now, else Drover's own with a badge, or none before it starts.
#[must_use]
pub fn queue(s: &BoardSnapshot, q: &QueueEntry, status: &QueueStatus) -> Option<RowPet> {
    let named = |lane: &LaneInfo| q.lane.as_ref() == Some(&lane.name);
    let own = |lane: &&LaneInfo| named(lane) || lane.repo.as_ref() == Some(&q.repo) && lane.issue == Some(q.issue);
    let staffed = |lane: &&LaneInfo| lane.is_live() && pets::agent(lane).is_some();
    let workers = s.lanes.iter().filter(own).filter(staffed);
    let Some(worker) = workers.max_by_key(|lane| (named(lane), lane.since)) else {
        return mark(s, q, status).map(|mark| drover(s, status, mark));
    };
    let act = if status.reason_tone == Tone::Need {
        Act::Waiting
    } else {
        act(status.phase.icon, true)
    };
    pet(s, worker, act, status.moving)
}

/// Every picture the Queue and Lanes rows of a board can show, once for each agent and once for Drover.
#[must_use]
pub fn pictures(s: &BoardSnapshot) -> Vec<Picture> {
    let agents: BTreeSet<&str> = s.lanes.iter().filter_map(pets::agent).collect();
    let drover = (!s.queue.is_empty()).then(|| pets::drover(s));
    let agents = agents.into_iter().map(|agent| pets::picture(s, Some(agent)));
    agents.chain(drover).collect()
}

#[cfg(test)]
#[path = "row_pets_tests.rs"]
mod tests;
