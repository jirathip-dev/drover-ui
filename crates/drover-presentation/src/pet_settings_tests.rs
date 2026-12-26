use drover_protocol::{LaneInfo, PetList};

use super::*;

fn pet(id: &str, name: &str) -> Pet {
    Pet {
        id: id.into(),
        name: name.into(),
        rows: 9,
        sheet: format!("/api/v1/pets/{id}/sheet?v=1"),
    }
}

fn board(agents: &[(&str, &str)]) -> BoardSnapshot {
    let pets = ["horse", "sheepdog", "drop", "bunny", "aardvark", "stacky"];
    BoardSnapshot {
        pets: Some(PetList {
            pets: pets.map(|id| pet(id, &agent_name(id))).into(),
            agents: agents.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect(),
            default: "horse".into(),
        }),
        ..BoardSnapshot::default()
    }
}

#[test]
fn an_old_server_has_no_pets_part() {
    assert_eq!(PetSettings::new(&BoardSnapshot::default()), None);
}

#[test]
fn agents_come_in_the_designs_order_with_the_pet_each_one_has() {
    let mut s = board(&[("antigravity", "drop"), ("claude", "stacky"), ("grok", "gone")]);
    s.lanes = [Some("Gemini"), Some("codex-acp"), None, Some(" ")]
        .map(|acp| LaneInfo {
            acp: acp.map(Into::into),
            ..LaneInfo::default()
        })
        .into();
    let settings = PetSettings::new(&s).unwrap();
    let cards: Vec<_> = settings
        .agents
        .iter()
        .map(|card| (card.name.as_str(), card.pet.as_str()))
        .collect();
    assert_eq!(
        cards,
        [
            ("Claude", "Stacky"),
            ("Codex", "Horse"),
            ("Antigravity", "Drop"),
            ("Drover", "Sheepdog"),
            ("Gemini", "Horse"),
            ("Grok", "Horse")
        ]
    );
    let acts: Vec<_> = settings.agents.iter().map(|card| card.act).collect();
    assert_eq!(
        acts,
        [
            Act::Working,
            Act::Working,
            Act::Reviewing,
            Act::Reviewing,
            Act::Working,
            Act::Working
        ]
    );
    assert_eq!(settings.agent("codex").map(|card| card.agent.as_str()), Some("codex"));
    assert_eq!(settings.agent("").map(|card| card.agent.as_str()), Some("claude"));
}

#[test]
fn an_agent_known_only_from_its_account_gets_a_card() {
    let mut s = board(&[]);
    s.lanes = vec![LaneInfo {
        account: Some("grok/work".into()),
        ..LaneInfo::default()
    }];
    let settings = PetSettings::new(&s).unwrap();
    assert_eq!(settings.agents.last().map(|card| card.name.as_str()), Some("Grok"));
}

#[test]
fn the_shelf_follows_the_design_and_ends_with_added_pets() {
    let settings = PetSettings::new(&board(&[])).unwrap();
    let shelf: Vec<_> = settings
        .shelf
        .iter()
        .map(|pet| (pet.id.as_str(), pet.removable))
        .collect();
    assert_eq!(
        shelf,
        [
            ("stacky", true),
            ("horse", false),
            ("sheepdog", false),
            ("drop", false),
            ("bunny", false),
            ("aardvark", true)
        ]
    );
    let mut s = board(&[]);
    s.pets.as_mut().unwrap().pets = vec![pet("fox", " ")];
    s.pets.as_mut().unwrap().pets[0].sheet = "https://example.com/x.png".into();
    let fox = PetSettings::new(&s).unwrap().shelf.remove(0);
    assert_eq!((fox.name.as_str(), fox.picture.sheet), ("fox", None));
}

#[test]
fn removing_a_pet_says_which_agents_lose_it() {
    let ask = |agents: &[(&str, &str)], id: &str| PetSettings::new(&board(agents)).unwrap().removal(id);
    let detail = |agents: &[(&str, &str)]| ask(agents, "stacky").unwrap().detail;
    assert_eq!(ask(&[], "horse"), None);
    assert_eq!(ask(&[], "gone"), None);
    assert_eq!(ask(&[], "stacky").unwrap().question, "Remove Stacky?");
    assert!(detail(&[]).starts_with("It is not in use now. To have it again"));
    assert!(detail(&[("codex", "stacky")]).starts_with("Codex uses it now and goes back to its default pet."));
    let drover = detail(&[("drover", "stacky")]);
    assert!(drover.starts_with("Drover uses it now and goes back to its default pet."));
    let all = [("codex", "stacky"), ("claude", "stacky"), ("grok", "stacky")];
    assert!(detail(&all).starts_with("Claude, Codex and Grok use it now and go back to their default pets."));
}

#[test]
fn only_a_pet_from_a_link_is_already_in_drover() {
    let offer = |in_drover| Offer {
        id: "fox".into(),
        name: "Fox".into(),
        in_drover,
    };
    assert_eq!(offer(true).text().refuse, "Don't keep it");
    assert_eq!(offer(false).text().accept, "Add this pet");
}

#[test]
fn drover_is_listed_once_with_the_pet_chosen_for_it() {
    let settings = PetSettings::new(&board(&[("drover", "bunny"), ("claude", "bunny")])).unwrap();
    let cards = settings.agents.iter().filter(|card| card.agent == "drover");
    let cards: Vec<_> = cards.map(|card| (card.name.as_str(), card.pet.as_str())).collect();
    assert_eq!(cards, [("Drover", "Bunny")]);
}
