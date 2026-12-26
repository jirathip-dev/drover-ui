use std::collections::BTreeSet;

use drover_protocol::{BoardSnapshot, Pet};

use super::pets::{self, Act, Picture};

pub const TITLE: &str = "Pets";
pub const AGENTS_TITLE: &str = "Pick an agent or Drover, then its pet";
pub const SHELF_TITLE: &str = "Default pets";
pub const ADD: &str = "Add a pet";
pub const REMOVE: &str = "Remove a pet";
pub const REMOVE_HINT: &str = "Choose the pet to remove.";
pub const ADD_HINT: &str = "Paste a link from codex-pets.net, or a link to a pet's zip file.";
pub const MADE_BY_OTHERS: &str = "Added pets are made by other people.";
pub const TOO_LARGE: &str = "The file is larger than 16 MB, so Drover cannot take it.";

const AGENTS: [&str; 4] = ["claude", "codex", "antigravity", pets::DROVER];
const SHELF: [&str; 13] = [
    "clawd",
    "codex",
    "dewey",
    "fireball",
    "rocky",
    "seedy",
    "stacky",
    "bsod",
    "null-signal",
    "horse",
    "sheepdog",
    "drop",
    "bunny",
];
const ACTS: [Act; 4] = [Act::Working, Act::Working, Act::Reviewing, Act::Reviewing];

/// One agent, or Drover itself, and the pet it has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPet {
    pub agent: String,
    pub name: String,
    pub pet: String,
    pub picture: Picture,
    pub act: Act,
}

/// One pet to choose. The pets that come with Drover cannot be removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfPet {
    pub id: String,
    pub name: String,
    pub picture: Picture,
    pub removable: bool,
}

/// The Pets part of Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PetSettings {
    pub agents: Vec<AgentPet>,
    pub shelf: Vec<ShelfPet>,
}

/// The question before a pet is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub question: String,
    pub detail: String,
}

/// A pet on show before it joins the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub id: String,
    pub name: String,
    /// Drover had to fetch it first, so refusing it removes it there.
    pub in_drover: bool,
}

/// The words around an [`Offer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfferText {
    pub detail: &'static str,
    pub accept: &'static str,
    pub refuse: &'static str,
}

impl Offer {
    #[must_use]
    pub const fn text(&self) -> OfferText {
        if self.in_drover {
            OfferText {
                detail: "Drover got this pet from your link. Keep it?",
                accept: "Keep it",
                refuse: "Don't keep it",
            }
        } else {
            OfferText {
                detail: "This pet is in your file. It is not added yet.",
                accept: "Add this pet",
                refuse: "Cancel",
            }
        }
    }
}

fn shown_name(pet: &Pet) -> String {
    let name = pet.name.trim();
    if name.is_empty() { &pet.id } else { name }.to_owned()
}

fn agent_name(agent: &str) -> String {
    let mut letters = agent.chars();
    letters
        .next()
        .map_or_default(|first| first.to_ascii_uppercase().to_string() + letters.as_str())
}

fn agents(s: &BoardSnapshot) -> Vec<String> {
    let listed = s.pets.iter().flat_map(|list| list.agents.keys().map(String::as_str));
    let working = s.lanes.iter().filter_map(pets::agent);
    let mut rest: BTreeSet<String> = listed.chain(working).map(pets::agent_key).collect();
    rest.retain(|agent| !agent.is_empty() && !AGENTS.contains(&agent.as_str()));
    AGENTS.into_iter().map(str::to_owned).chain(rest).collect()
}

impl From<&Pet> for ShelfPet {
    fn from(pet: &Pet) -> Self {
        Self {
            id: pet.id.clone(),
            name: shown_name(pet),
            picture: pets::served(pet),
            removable: !pets::BUILT_IN.contains(&pet.id.as_str()),
        }
    }
}

impl PetSettings {
    /// `None` when this Drover has no pets call yet, so that Settings leaves the part out.
    #[must_use]
    pub fn new(s: &BoardSnapshot) -> Option<Self> {
        let list = s.pets.as_ref()?;
        let agents = agents(s).into_iter().zip(ACTS.into_iter().cycle()).map(|(agent, act)| {
            let picture = if agent == pets::DROVER {
                pets::drover(s)
            } else {
                pets::picture(s, Some(&agent))
            };
            let pet = list.pets.iter().find(|pet| pet.id == picture.id);
            AgentPet {
                name: agent_name(&agent),
                pet: pet.map_or_else(|| agent_name(&picture.id), shown_name),
                agent,
                picture,
                act,
            }
        });
        let place = |pet: &&Pet| SHELF.iter().position(|id| *id == pet.id).unwrap_or(SHELF.len());
        let mut pets: Vec<&Pet> = list.pets.iter().collect();
        pets.sort_by_key(place);
        Some(Self {
            agents: agents.collect(),
            shelf: pets.into_iter().map(ShelfPet::from).collect(),
        })
    }

    /// The agent on show: the one picked, or the first when that one is gone.
    #[must_use]
    pub fn agent(&self, picked: &str) -> Option<&AgentPet> {
        let found = self.agents.iter().find(|card| card.agent == picked);
        found.or_else(|| self.agents.first())
    }

    /// The question before `id` is removed, or `None` when it cannot be removed.
    #[must_use]
    pub fn removal(&self, id: &str) -> Option<Removal> {
        let pet = self.shelf.iter().find(|pet| pet.id == id && pet.removable)?;
        let users = self.agents.iter().filter(|card| card.picture.id == id);
        let users: Vec<&str> = users.map(|card| card.name.as_str()).collect();
        let detail = match users.as_slice() {
            [] => "It is not in use now.".to_owned(),
            [one] => format!("{one} uses it now and goes back to its default pet."),
            [first @ .., last] => format!(
                "{} and {last} use it now and go back to their default pets.",
                first.join(", ")
            ),
        };
        Some(Removal {
            question: format!("Remove {}?", pet.name),
            detail: format!("{detail} To have it again, you must add it again."),
        })
    }
}

#[cfg(test)]
#[path = "pet_settings_tests.rs"]
mod tests;
