use drover_presentation::pet_settings::{self as words, AgentPet, PetSettings, ShelfPet};
use drover_presentation::pets::Act;
use gpui::prelude::*;
use gpui::{Div, Stateful, div, px};

use crate::model::controller::{ActiveSheet, InputTarget};
use crate::model::fmt::Tone;
use crate::model::pets::{AddPetState, PetsSheetState, ShownPet};
use crate::ui::style::{Ui, col, hsla, row, wrap_row};

const CARD_PET: f32 = 88.;
const SHELF_PET: f32 = 50.;

impl Ui<'_> {
    pub(super) fn pets_sheet(self, st: &PetsSheetState) -> Div {
        let Some(settings) = self.s.pet_settings() else {
            return self.empty("This Drover has no pets yet.");
        };
        let chosen = settings.agent(&st.agent).cloned();
        let PetSettings { agents, shelf } = settings;
        let on = |agent: &str| chosen.as_ref().is_some_and(|card| card.agent == agent);
        let cards = (0..).zip(agents).map(|(index, card)| {
            let picked = on(&card.agent);
            self.agent_card(card, picked, index)
        });
        let any = shelf.iter().any(|pet| pet.removable);
        let has = |pet: &ShelfPet| !st.removing && chosen.as_ref().is_some_and(|card| card.picture.id == pet.id);
        let tiles = shelf.into_iter().map(|pet| {
            let picked = has(&pet);
            self.shelf_tile(pet, picked, st.removing)
        });
        let remove = any.then(|| {
            let toggle = self.toggle(
                "pets-remove",
                words::REMOVE,
                None,
                [st.removing, self.s.pets_busy],
                |app, _| {
                    if let Some(ActiveSheet::Pets(sheet)) = &mut app.ui.sheet {
                        sheet.removing ^= true;
                        sheet.asked = None;
                    }
                },
            );
            let hint = st.removing.then(|| self.muted(words::REMOVE_HINT, 12.));
            row(10.).child(toggle).children(hint)
        });
        col(10.)
            .child(self.bold(words::AGENTS_TITLE, 14.))
            .child(wrap_row(10.).items_start().children(cards))
            .child(self.bold(words::SHELF_TITLE, 14.).mt(px(8.)))
            .child(wrap_row(6.).items_start().children(tiles).child(self.add_tile()))
            .child(self.muted(words::MADE_BY_OTHERS, 12.))
            .children(remove)
            .children(self.removal_card())
            .children(self.beat("pet-sheet-clock", true))
    }

    fn agent_card(self, card: AgentPet, picked: bool, index: u64) -> Stateful<Div> {
        let AgentPet {
            agent,
            name,
            pet,
            picture,
            act,
        } = card;
        let ink = hsla(self.p.fg);
        let stage = self.portrait(&picture, self.clock.pose(act, true, index * 370), CARD_PET, (55., 10.));
        col(0.)
            .id(format!("pet-agent-{agent}"))
            .role(gpui::Role::Button)
            .aria_label(format!("{name}, {pet}"))
            .aria_selected(picked)
            .flex_1()
            .min_w(px(165.))
            .items_center()
            .px(px(12.))
            .pt(px(10.))
            .pb(px(12.))
            .rounded(px(18.))
            .border_1()
            .border_color(if picked { ink.opacity(0.45) } else { hsla(self.p.line) })
            .when(picked, |card| card.bg(ink.opacity(0.07)))
            .cursor_pointer()
            .child(div().relative().w(px(110.)).h(px(112.)).mb(px(4.)).children(stage))
            .child(self.bold(name, 15.))
            .child(self.muted(pet, 12.))
            .on_click(self.on(move |app, _| {
                if let Some(ActiveSheet::Pets(sheet)) = &mut app.ui.sheet {
                    sheet.agent.clone_from(&agent);
                }
            }))
    }

    fn tile(self, id: String, label: String, enabled: bool) -> Stateful<Div> {
        let hover = hsla(self.p.fg).opacity(0.08);
        col(5.)
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .w(px(84.))
            .items_center()
            .px(px(4.))
            .pt(px(8.))
            .pb(px(9.))
            .rounded(px(16.))
            .border_1()
            .border_color(gpui::transparent_black())
            .when(!enabled, |tile| tile.opacity(0.45))
            .when(enabled, |tile| tile.cursor_pointer().hover(move |tile| tile.bg(hover)))
    }

    fn shelf_tile(self, pet: ShelfPet, picked: bool, removing: bool) -> Stateful<Div> {
        let ShelfPet {
            id,
            name,
            picture,
            removable,
        } = pet;
        let enabled = !self.s.pets_busy && (removable || !removing);
        let label = if removing {
            format!("Remove {name}")
        } else {
            name.clone()
        };
        let stage = self.still_portrait(&picture, SHELF_PET, (28., 3.));
        self.tile(format!("pet-{id}"), label, enabled)
            .aria_selected(picked)
            .when(picked, |tile| tile.bg(hsla(self.p.fg).opacity(0.08)))
            .when(removing && removable, |tile| {
                tile.border_dashed().border_color(self.tint(Tone::Bad))
            })
            .child(div().relative().size(px(56.)).children(stage))
            .child(self.fg(name, 12.).text_center())
            .when(enabled, |tile| {
                tile.on_click(self.on(move |app, _| {
                    if let Some((agent, pet)) = app.ui.press_pet(&id) {
                        app.backend.choose_pet(agent, pet);
                    }
                }))
            })
    }

    fn add_tile(self) -> Stateful<Div> {
        let plus = row(0.)
            .size(px(56.))
            .justify_center()
            .rounded(px(14.))
            .border_1()
            .border_dashed()
            .border_color(hsla(self.p.mute))
            .child(self.fg("+", 24.));
        self.tile("pet-add".into(), words::ADD.into(), !self.s.pets_busy)
            .child(plus)
            .child(self.fg(words::ADD, 12.))
            .on_click(self.on(|app, _| {
                if !app.ui.pets_busy {
                    app.ui.open_sheet(ActiveSheet::AddPet(AddPetState::default()));
                    app.ui.focus_input(InputTarget::PetLink);
                }
            }))
    }

    fn removal_card(self) -> Option<Div> {
        let (_, asked) = self.s.asked_removal()?;
        let choices = row(8.)
            .child(self.btn("pet-remove-yes", "Remove", Tone::Bad, |app, _| {
                if let Some(id) = app.ui.confirm_removal() {
                    app.backend.remove_pet(id);
                }
            }))
            .child(self.btn("pet-remove-no", "Cancel", Tone::Accent, |app, _| {
                if let Some(ActiveSheet::Pets(sheet)) = &mut app.ui.sheet {
                    sheet.asked = None;
                }
            }));
        let card = self.card(8., Some(Tone::Bad));
        Some(
            card.child(self.bold(asked.question, 14.))
                .child(self.muted(asked.detail, 12.))
                .child(choices),
        )
    }

    pub(super) fn add_pet_sheet(self, st: &AddPetState) -> Div {
        let body = match &st.shown {
            Some(shown) => self.shown_pet(shown),
            None => self.ask_pet(st),
        };
        col(12.)
            .child(body)
            .children(st.error.as_ref().map(|error| self.failed(error, 12.)))
            .children(self.s.pets_busy.then(|| self.muted("Waiting for Drover…", 12.)))
            .child(self.muted(words::MADE_BY_OTHERS, 12.))
            .children(self.beat("pet-sheet-clock", true))
    }

    fn ask_pet(self, st: &AddPetState) -> Div {
        let busy = self.s.pets_busy;
        let send = self.toggle(
            "pet-link-send",
            "Get the pet",
            Tone::Accent,
            [false, busy || st.link.trim().is_empty()],
            |app, _| app.submit_pet_link(),
        );
        let file = self.toggle("pet-file", "Choose a file…", None, [false, busy], |app, cx| {
            app.pick_pet_file(cx);
        });
        col(10.)
            .child(self.field("pet-link", &st.link, "https://", InputTarget::PetLink))
            .child(self.muted(words::ADD_HINT, 12.))
            .child(row(8.).child(send).child(file))
    }

    fn shown_pet(self, shown: &ShownPet) -> Div {
        let words = shown.offer.text();
        let busy = self.s.pets_busy;
        let stage = self.portrait(
            &shown.picture,
            self.clock.pose(Act::Working, true, 0),
            CARD_PET,
            (55., 10.),
        );
        let accept = self.toggle("pet-accept", words.accept, Tone::Ok, [false, busy], |app, _| {
            if let Some((sheet_id, source)) = app.ui.accept_pet() {
                app.backend.add_pet(sheet_id, source);
            }
        });
        let refuse = self.toggle("pet-refuse", words.refuse, Tone::Accent, [false, busy], |app, _| {
            app.ui.refuse_pet();
        });
        col(8.)
            .items_center()
            .child(div().relative().w(px(110.)).h(px(112.)).children(stage))
            .child(self.bold(shown.offer.name.clone(), 15.))
            .child(self.muted(words.detail, 12.))
            .child(row(8.).child(accept).child(refuse))
    }
}
