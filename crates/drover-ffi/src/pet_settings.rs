use drover_client::{PetSource, ReducerAction};
use drover_presentation::pet_file::{self, PetFile};
use drover_presentation::pet_settings::{self as words, AgentPet, Offer, OfferText, PetSettings, Removal, ShelfPet};

use crate::client::DroverFfiClient;
use crate::error::FfiError;
use crate::overview::{FfiAct, FfiPicture};

/// One agent and its pet; see [`AgentPet`].
pub type FfiAgentPet = AgentPet;

#[uniffi::remote(Record)]
pub struct FfiAgentPet {
    pub agent: String,
    pub name: String,
    pub pet: String,
    pub picture: FfiPicture,
    pub act: FfiAct,
}

/// One pet to choose; see [`ShelfPet`].
pub type FfiShelfPet = ShelfPet;

#[uniffi::remote(Record)]
pub struct FfiShelfPet {
    pub id: String,
    pub name: String,
    pub picture: FfiPicture,
    pub removable: bool,
}

/// The Pets part of Settings; see [`PetSettings`].
pub type FfiPetSettings = PetSettings;

#[uniffi::remote(Record)]
pub struct FfiPetSettings {
    pub agents: Vec<FfiAgentPet>,
    pub shelf: Vec<FfiShelfPet>,
}

/// The question before a pet is removed; see [`Removal`].
pub type FfiRemoval = Removal;

#[uniffi::remote(Record)]
pub struct FfiRemoval {
    pub question: String,
    pub detail: String,
}

/// A pet on show before it joins the others; see [`Offer`].
pub type FfiOffer = Offer;

#[uniffi::remote(Record)]
pub struct FfiOffer {
    pub id: String,
    pub name: String,
    pub in_drover: bool,
}

/// A pet read from a zip file on this device; see [`PetFile`].
pub type FfiPetFile = PetFile;

#[uniffi::remote(Record)]
pub struct FfiPetFile {
    pub id: String,
    pub name: String,
    pub picture: Vec<u8>,
}

/// The words around an offer; see [`OfferText`].
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiOfferText {
    pub detail: String,
    pub accept: String,
    pub refuse: String,
}

/// The words of the Pets screens, and the largest file they take.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiPetWords {
    pub title: String,
    pub agents_title: String,
    pub shelf_title: String,
    pub add: String,
    pub remove: String,
    pub remove_hint: String,
    pub add_hint: String,
    pub made_by_others: String,
    pub too_large: String,
    pub max_bytes: u64,
}

/// The words of the Pets screens, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn pet_words() -> FfiPetWords {
    FfiPetWords {
        title: words::TITLE.into(),
        agents_title: words::AGENTS_TITLE.into(),
        shelf_title: words::SHELF_TITLE.into(),
        add: words::ADD.into(),
        remove: words::REMOVE.into(),
        remove_hint: words::REMOVE_HINT.into(),
        add_hint: words::ADD_HINT.into(),
        made_by_others: words::MADE_BY_OTHERS.into(),
        too_large: words::TOO_LARGE.into(),
        max_bytes: u64::try_from(pet_file::MAX_BYTES).unwrap_or(u64::MAX),
    }
}

/// The agent on show: the one picked, or the first when that one is gone.
#[uniffi::export]
#[must_use]
pub fn pet_agent(settings: &FfiPetSettings, picked: &str) -> Option<FfiAgentPet> {
    settings.agent(picked).cloned()
}

/// The question before `id` is removed, or `None` when it cannot be removed.
#[uniffi::export]
#[must_use]
pub fn pet_removal(settings: &FfiPetSettings, id: &str) -> Option<FfiRemoval> {
    settings.removal(id)
}

/// What to say below a pet on show.
#[uniffi::export]
#[must_use]
pub fn pet_offer_text(offer: &FfiOffer) -> FfiOfferText {
    let OfferText { detail, accept, refuse } = offer.text();
    FfiOfferText {
        detail: detail.into(),
        accept: accept.into(),
        refuse: refuse.into(),
    }
}

/// Reads a pet to show it before anything is sent. `None` means that Drover must judge the file.
#[uniffi::export]
#[must_use]
pub fn read_pet_file(zip: &[u8]) -> Option<FfiPetFile> {
    pet_file::read(zip)
}

impl DroverFfiClient {
    async fn add_pet(&self, source: PetSource) -> Result<FfiShelfPet, FfiError> {
        let known = self.store.lock().snapshot.pets.clone().unwrap_or_default().pets;
        let from_file = matches!(&source, PetSource::File { id: Some(_), .. });
        self.mutate(
            |client| async move { client.add_pet(source, &known).await },
            move |pet| from_file.then(|| ReducerAction::PetAdded(pet.clone())),
            |pet| ShelfPet::from(&pet),
        )
        .await
    }
}

#[uniffi::export]
impl DroverFfiClient {
    /// Gives an agent another pet, for every device of this Drover.
    pub async fn choose_pet(&self, agent: String, pet: String) -> Result<(), FfiError> {
        self.mutate(
            |client| async move { client.choose_pet(&agent, &pet).await },
            |list| Some(ReducerAction::PetsChanged(list.clone())),
            drop,
        )
        .await
    }

    /// Lets Drover fetch a pet. It has the pet from then on, until [`Self::remove_pet`].
    pub async fn add_pet_link(&self, link: String) -> Result<FfiShelfPet, FfiError> {
        self.add_pet(PetSource::Link(link)).await
    }

    /// Sends a pet file. `id` is the pet's own id when [`read_pet_file`] could read it.
    pub async fn add_pet_file(&self, id: Option<String>, zip: Vec<u8>) -> Result<FfiShelfPet, FfiError> {
        self.add_pet(PetSource::File { id, zip }).await
    }

    /// Removes an added pet. Its agents go back to their default pet.
    pub async fn remove_pet(&self, id: String) -> Result<(), FfiError> {
        self.mutate(
            |client| async move { client.remove_pet(&id).await },
            |list| Some(ReducerAction::PetsChanged(list.clone())),
            drop,
        )
        .await
    }
}
