use drover_client::{Pet, PetSource};
use drover_presentation::pet_file::PetFile;
use serde_json::{Value, json};

use super::controller::{ActiveSheet, InputTarget, UiState};
use super::pets::{AddPetState, PetsSheetState, ReadPet};
use super::test_kit::{desk, toast};

fn shelf() -> Value {
    let pet = |id: &str| json!({"id": id, "name": id, "rows": 9, "sheet": format!("/api/v1/pets/{id}/sheet")});
    json!({"pets": {
        "pets": [pet("horse"), pet("fox"), pet("drop")],
        "agents": {"codex": "horse"},
        "default": "horse"
    }})
}

fn pets_sheet(removing: bool) -> UiState {
    let mut ui = desk(&shelf());
    ui.open_sheet(ActiveSheet::Pets(PetsSheetState {
        agent: "codex".to_owned(),
        removing,
        asked: None,
    }));
    ui
}

fn add_sheet() -> UiState {
    let mut ui = desk(&shelf());
    ui.open_sheet(ActiveSheet::Pets(PetsSheetState::default()));
    ui.open_sheet(ActiveSheet::AddPet(AddPetState::default()));
    ui
}

fn form(ui: &mut UiState) -> &mut AddPetState {
    match &mut ui.sheet {
        Some(ActiveSheet::AddPet(form)) => form,
        other => panic!("{other:?}"),
    }
}

fn owl() -> Pet {
    serde_json::from_value(json!({"id": "owl", "name": "Owl", "rows": 9, "sheet": "/api/v1/pets/owl/sheet"}))
        .expect("pet")
}

fn owl_file() -> ReadPet {
    ReadPet {
        zip: vec![1, 2],
        pet: Some(PetFile {
            id: "owl".to_owned(),
            name: "Owl".to_owned(),
            picture: vec![3],
        }),
    }
}

fn shown(ui: &mut UiState) -> Option<String> {
    form(ui).shown.as_ref().map(|shown| shown.offer.id.clone())
}

#[test]
fn a_pressed_pet_is_chosen_once_or_asked_about() {
    assert_eq!(desk(&shelf()).press_pet("fox"), None);
    assert_eq!(desk(&json!({})).press_pet("fox"), None);
    let mut ui = pets_sheet(false);
    assert_eq!((ui.press_pet("horse"), ui.pets_busy), (None, false));
    let chosen = Some(("codex".to_owned(), "fox".to_owned()));
    assert_eq!((ui.press_pet("fox"), ui.pets_busy), (chosen, true));
    assert_eq!((ui.press_pet("drop"), ui.pets_busy), (None, true));

    let mut removing = pets_sheet(true);
    assert_eq!((removing.press_pet("horse"), removing.asked_removal()), (None, None));
    assert_eq!(removing.confirm_removal(), None);
    assert_eq!((removing.press_pet("fox"), removing.pets_busy), (None, false));
    let (id, removal) = removing.asked_removal().expect("a question");
    assert_eq!((id.as_str(), removal.question.as_str()), ("fox", "Remove fox?"));
    removing.pets_busy = true;
    assert_eq!(removing.confirm_removal(), None);
    removing.pets_busy = false;
    assert_eq!(removing.confirm_removal().as_deref(), Some("fox"));
    assert!(removing.pets_busy && removing.asked_removal().is_none());
    let want = PetsSheetState {
        agent: "codex".to_owned(),
        ..PetsSheetState::default()
    };
    assert_eq!(removing.sheet, Some(ActiveSheet::Pets(want)));
}

#[test]
fn a_link_is_sent_only_from_an_idle_form_that_shows_no_pet() {
    let press = |link: &str, change: fn(&mut UiState)| {
        let mut ui = add_sheet();
        form(&mut ui).link = link.to_owned();
        form(&mut ui).error = Some("old".to_owned());
        ui.active_input = Some(InputTarget::PetLink);
        change(&mut ui);
        let sent = ui.begin_pet_link();
        let left = (ui.pets_busy, ui.active_input.is_some(), form(&mut ui).error.is_some());
        (sent, left)
    };
    let link = "https://example.com/owl.zip";
    let want = Some((2, PetSource::Link(link.to_owned())));
    assert_eq!(press(&format!(" {link} "), |_| {}), (want, (true, false, false)));
    assert_eq!(press(" ", |_| {}), (None, (false, true, true)));
    assert_eq!(press(link, |ui| ui.pets_busy = true), (None, (true, true, true)));
    let show = |ui: &mut UiState| {
        ui.show_pet_file(2, Ok(owl_file()));
        form(ui).error = Some("old".to_owned());
    };
    assert_eq!(press(link, show), (None, (false, true, true)));
    assert_eq!(pets_sheet(false).begin_pet_link(), None);
}

#[test]
fn a_file_waits_for_a_yes_and_an_unreadable_one_goes_to_the_server() {
    let mut ui = add_sheet();
    assert_eq!(ui.show_pet_file(1, Ok(owl_file())), None, "another sheet asked");
    assert_eq!(shown(&mut ui), None);
    assert_eq!(ui.show_pet_file(2, Err("too large".to_owned())), None);
    assert_eq!(form(&mut ui).error.as_deref(), Some("too large"));
    assert_eq!((ui.show_pet_file(2, Ok(owl_file())), ui.pets_busy), (None, false));
    assert_eq!(
        (shown(&mut ui).as_deref(), form(&mut ui).error.as_deref()),
        (Some("owl"), None)
    );

    let file = |id: Option<&str>| PetSource::File {
        id: id.map(str::to_owned),
        zip: vec![1, 2],
    };
    ui.pets_busy = true;
    assert_eq!(ui.accept_pet(), None);
    ui.pets_busy = false;
    assert_eq!((ui.accept_pet(), ui.pets_busy), (Some((2, file(Some("owl")))), true));

    let mut unread = add_sheet();
    assert_eq!(unread.accept_pet(), None);
    assert!(
        matches!(unread.sheet, Some(ActiveSheet::AddPet(_))),
        "there is nothing to accept"
    );
    let raw = ReadPet {
        pet: None,
        ..owl_file()
    };
    assert_eq!(
        (unread.show_pet_file(2, Ok(raw)), unread.pets_busy),
        (Some(file(None)), true)
    );
}

#[test]
fn a_pet_from_a_link_is_offered_and_leaves_again_unless_it_is_kept() {
    let offered = || {
        let mut ui = add_sheet();
        form(&mut ui).link = "https://example.com/owl.zip".to_owned();
        ui.active_input = Some(InputTarget::PetLink);
        ui.pets_busy = true;
        ui.finish_pet_added(2, Ok(owl()));
        assert_eq!((ui.pets_busy, ui.active_input.as_ref()), (false, None));
        assert_eq!(shown(&mut ui).as_deref(), Some("owl"));
        ui
    };
    let mut kept = offered();
    assert_eq!((kept.accept_pet(), toast(&kept)), (None, Some("Pet added")));
    assert!(matches!(kept.sheet, Some(ActiveSheet::Pets(_))) && kept.unwanted_pet.is_none());

    let mut refused = offered();
    refused.refuse_pet();
    assert_eq!((shown(&mut refused), form(&mut refused).link.as_str()), (None, ""));
    assert_eq!(refused.unwanted_pet.take().as_deref(), Some("owl"));
    refused.refuse_pet();
    assert_eq!(refused.unwanted_pet, None);

    let mut file = add_sheet();
    file.show_pet_file(2, Ok(owl_file()));
    file.close_sheet();
    assert_eq!(file.unwanted_pet, None, "a pet from a file never reached Drover");
}

#[test]
fn a_late_pet_answer_only_frees_the_button() {
    let mut ui = add_sheet();
    ui.pets_busy = true;
    ui.finish_pet_added(9, Ok(owl()));
    assert_eq!((ui.pets_busy, shown(&mut ui)), (false, None));
    ui.finish_pet_added(2, Err("no pet there".to_owned()));
    assert_eq!(form(&mut ui).error.as_deref(), Some("no pet there"));
    ui.active_input = Some(InputTarget::Search);
    ui.finish_pet_added(2, Ok(owl()));
    assert_eq!(ui.active_input, Some(InputTarget::Search));
    ui.finish_pet_added(2, Ok(owl()));
    assert_eq!(toast(&ui), Some("Pet added"));
    assert!(matches!(ui.sheet, Some(ActiveSheet::Pets(_))));
}
