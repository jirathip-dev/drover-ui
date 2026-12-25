use std::path::Path;

use drover_client::{Pet, PetSource, ReducerAction};
use drover_presentation::pet_file::{self, PetFile};
use drover_presentation::pet_settings::{self as words, Offer, PetSettings, Removal};
use drover_presentation::pets::{self, Picture};

use super::backend::{BackendEvent, DesktopBackend, reason};
use super::controller::{ActiveSheet, InputTarget, Mutation, UiState};
use super::fmt::Tone;

pub(crate) const LOCAL: &str = "file:";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PetsSheetState {
    pub agent: String,
    pub removing: bool,
    pub asked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShownPet {
    pub offer: Offer,
    pub picture: Picture,
    pub file: Option<PetSource>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AddPetState {
    pub link: String,
    pub shown: Option<ShownPet>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReadPet {
    pub zip: Vec<u8>,
    pub pet: Option<PetFile>,
}

fn read(path: &Path) -> Result<ReadPet, String> {
    let limit = u64::try_from(pet_file::MAX_BYTES).unwrap_or(u64::MAX);
    if std::fs::metadata(path).map_err(reason)?.len() > limit {
        return Err(words::TOO_LARGE.into());
    }
    let zip = std::fs::read(path).map_err(reason)?;
    let pet = pet_file::read(&zip);
    Ok(ReadPet { zip, pet })
}

impl DesktopBackend {
    pub(crate) fn choose_pet(&self, agent: String, pet: String) {
        self.spawn_ctx(move |ctx| async move {
            let outcome = match ctx.client().choose_pet(&agent, &pet).await {
                Ok(list) => {
                    ctx.apply(ReducerAction::PetsChanged(list)).await;
                    Ok("Pet chosen".into())
                }
                Err(err) => Err(reason(err)),
            };
            ctx.finish(Mutation::Pets, None, outcome).await;
        });
    }

    pub(crate) fn remove_pet(&self, id: String) {
        self.spawn_ctx(move |ctx| async move {
            let outcome = match ctx.client().remove_pet(&id).await {
                Ok(list) => {
                    ctx.apply(ReducerAction::PetsChanged(list)).await;
                    Ok("Pet removed".into())
                }
                Err(err) => Err(reason(err)),
            };
            ctx.finish(Mutation::Pets, None, outcome).await;
        });
    }

    pub(crate) fn read_pet_file(&self, sheet_id: u64, path: std::path::PathBuf) {
        self.spawn_ctx(move |ctx| async move {
            let read = tokio::task::spawn_blocking(move || read(&path)).await;
            let result = read.map_err(reason).flatten();
            ctx.send(BackendEvent::PetFileRead { sheet_id, result });
        });
    }

    pub(crate) fn add_pet(&self, sheet_id: u64, source: PetSource) {
        self.spawn_ctx(move |ctx| async move {
            let known = ctx.known_pets();
            let from_file = matches!(&source, PetSource::File { id: Some(_), .. });
            let result = ctx.client().add_pet(source, &known).await.map_err(reason);
            if let (Ok(pet), true) = (&result, from_file) {
                ctx.apply(ReducerAction::PetAdded(pet.clone())).await;
            }
            ctx.report(BackendEvent::PetAdded { sheet_id, result }, true).await;
        });
    }
}

impl UiState {
    pub(crate) fn pet_settings(&self) -> Option<PetSettings> {
        PetSettings::new(&self.board.snapshot)
    }

    pub(crate) fn asked_removal(&self) -> Option<(String, Removal)> {
        let Some(ActiveSheet::Pets(PetsSheetState { asked: Some(id), .. })) = &self.sheet else {
            return None;
        };
        Some((id.clone(), self.pet_settings()?.removal(id)?))
    }

    pub(crate) fn press_pet(&mut self, id: &str) -> Option<(String, String)> {
        let settings = self.pet_settings()?;
        let Some(ActiveSheet::Pets(sheet)) = &mut self.sheet else {
            return None;
        };
        if sheet.removing {
            sheet.asked = settings.removal(id).map(|_| id.to_owned());
            return None;
        }
        let card = settings.agent(&sheet.agent)?;
        let changes = card.picture.id != id && !std::mem::replace(&mut self.pets_busy, true);
        changes.then(|| (card.agent.clone(), id.to_owned()))
    }

    pub(crate) fn confirm_removal(&mut self) -> Option<String> {
        let (id, _) = self.asked_removal().filter(|_| !self.pets_busy)?;
        if let Some(ActiveSheet::Pets(sheet)) = &mut self.sheet {
            (sheet.removing, sheet.asked) = (false, None);
        }
        self.pets_busy = true;
        Some(id)
    }

    pub(crate) fn begin_pet_link(&mut self) -> Option<(u64, PetSource)> {
        let Some(ActiveSheet::AddPet(form)) = self.sheet.as_mut().filter(|_| !self.pets_busy) else {
            return None;
        };
        let link = form.link.trim().to_owned();
        if link.is_empty() || form.shown.is_some() {
            return None;
        }
        form.error = None;
        self.pets_busy = true;
        self.clear_input();
        Some((self.sheet_id, PetSource::Link(link)))
    }

    pub(crate) fn accept_pet(&mut self) -> Option<(u64, PetSource)> {
        let Some(ActiveSheet::AddPet(form)) = self.sheet.as_mut().filter(|_| !self.pets_busy) else {
            return None;
        };
        form.error = None;
        if let Some(file) = form.shown.as_ref()?.file.clone() {
            self.pets_busy = true;
            return Some((self.sheet_id, file));
        }
        form.shown = None;
        self.close_sheet();
        self.show_toast("Pet added", Tone::Ok);
        None
    }

    pub(crate) fn refuse_pet(&mut self) {
        self.leave_pet();
        if let Some(ActiveSheet::AddPet(form)) = &mut self.sheet {
            form.shown = None;
            form.link.clear();
        }
    }

    pub(crate) fn leave_pet(&mut self) {
        if let Some(ActiveSheet::AddPet(form)) = &self.sheet
            && let Some(ShownPet { offer, file: None, .. }) = &form.shown
        {
            self.unwanted_pet = Some(offer.id.clone());
        }
    }

    pub(crate) fn show_pet_file(&mut self, sheet_id: u64, result: Result<ReadPet, String>) -> Option<PetSource> {
        let Some(ActiveSheet::AddPet(form)) = self.matching_sheet_mut(sheet_id) else {
            return None;
        };
        form.error = None;
        match result {
            Err(error) => form.error = Some(error),
            Ok(ReadPet { zip, pet: None }) => {
                self.pets_busy = true;
                return Some(PetSource::File { id: None, zip });
            }
            Ok(ReadPet { zip, pet: Some(pet) }) => {
                form.shown = Some(ShownPet {
                    picture: Picture {
                        id: pet.id.clone(),
                        sheet: Some(format!("{LOCAL}{}", pet.id)),
                    },
                    file: Some(PetSource::File {
                        id: Some(pet.id.clone()),
                        zip,
                    }),
                    offer: Offer {
                        id: pet.id,
                        name: pet.name,
                        in_drover: false,
                    },
                });
            }
        }
        None
    }

    pub(crate) fn finish_pet_added(&mut self, sheet_id: u64, result: Result<Pet, String>) {
        self.pets_busy = false;
        let current = self.current_sheet_id() == Some(sheet_id);
        let Some(ActiveSheet::AddPet(form)) = self.sheet.as_mut().filter(|_| current) else {
            return;
        };
        match result {
            Err(error) => form.error = Some(error),
            Ok(_) if form.shown.is_some() => {
                self.close_sheet();
                self.show_toast("Pet added", Tone::Ok);
            }
            Ok(pet) => {
                form.shown = Some(ShownPet {
                    picture: pets::served(&pet),
                    offer: Offer {
                        id: pet.id,
                        name: pet.name,
                        in_drover: true,
                    },
                    file: None,
                });
                if self.active_input == Some(InputTarget::PetLink) {
                    self.clear_input();
                }
            }
        }
    }
}
