use std::collections::BTreeSet;

use drover_protocol::icons::Icon;
use drover_protocol::{BoardSnapshot, LaneInfo, QueueEntry};

use super::fleet::LaneRow;
use super::pets::{self, Act, Picture};
use super::work::QueueStatus;
use super::{Tone, provider_short, signal};

/// The pet at the left of a Queue or Lanes row. A row without an agent has none and keeps its space empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowPet {
    pub picture: Picture,
    /// Name of the agent, for screen readers and the tooltip.
    pub agent: String,
    pub act: Act,
    /// Whether the pet moves while the board is live.
    pub moving: bool,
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
    })
}

/// The pet of a lane, doing what the row's icon says.
#[must_use]
pub fn lane(s: &BoardSnapshot, lane: &LaneInfo, row: &LaneRow) -> Option<RowPet> {
    pet(s, lane, act(row.signal.icon, lane.is_live()), row.moving)
}

/// The pet of the agent that works on an issue now, or else of the last one that did.
#[must_use]
pub fn queue(s: &BoardSnapshot, q: &QueueEntry, status: &QueueStatus) -> Option<RowPet> {
    let named = |lane: &LaneInfo| q.lane.as_ref() == Some(&lane.name);
    let own = |lane: &&LaneInfo| named(lane) || lane.repo.as_ref() == Some(&q.repo) && lane.issue == Some(q.issue);
    let staffed = s.lanes.iter().filter(own).filter(|lane| pets::agent(lane).is_some());
    let worker = staffed.max_by_key(|lane| (lane.is_live(), named(lane), lane.since))?;
    let act = if status.reason_tone == Tone::Need {
        Act::Waiting
    } else {
        act(status.phase.icon, worker.is_live())
    };
    pet(s, worker, act, status.moving)
}

/// Every picture the Queue and Lanes rows of a board can show, once each.
#[must_use]
pub fn pictures(s: &BoardSnapshot) -> Vec<Picture> {
    let agents: BTreeSet<&str> = s.lanes.iter().filter_map(pets::agent).collect();
    agents.into_iter().map(|agent| pets::picture(s, Some(agent))).collect()
}

#[cfg(test)]
#[path = "row_pets_tests.rs"]
mod tests;
