use super::*;
use drover_protocol::{Pet, PetList};

fn cell(shade: u8, [left, right, top, bottom]: [u16; 4]) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..208_u16 {
        for x in 0..192_u16 {
            let inside = (left..=right).contains(&x) && (top..=bottom).contains(&y);
            pixels.extend([0, shade, 0, if inside { 255 } else { 0 }]);
        }
    }
    pixels
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

#[test]
fn every_frame_shows_for_its_own_time() {
    for (act, row, step, last) in [
        (Act::Working, 7, 120, 220),
        (Act::Waiting, 6, 150, 260),
        (Act::Reviewing, 8, 150, 280),
    ] {
        let column = |ms| pose(act, true, ms).column;
        assert_eq!([0, step - 1, step, step * 5 - 1, step * 5].map(column), [0, 0, 1, 4, 5]);
        assert_eq!([step * 5 + last - 1, step * 5 + last].map(column), [5, 0]);
        assert_eq!(pose(act, true, 0).row, row);
        assert_eq!(pose(act, false, step * 3).column, 0);
    }
    let still = |act| pose(act, false, 900);
    assert_eq!(
        [Act::Idle, Act::Failed].map(|act| (still(act).row, still(act).column)),
        [(0, 0), (5, 0)]
    );
    assert_eq!(
        [279, 280, 1099, 1100].map(|ms| pose(Act::Idle, true, ms).column),
        [0, 1, 5, 0]
    );
    assert_eq!(
        [979, 980, 1219, 1220].map(|ms| pose(Act::Failed, true, ms).column),
        [6, 7, 7, 0]
    );
}

#[test]
fn only_a_moving_pet_that_waits_for_you_jumps() {
    assert!(near(pose(Act::Waiting, true, 4250).hop, 0.12));
    for (act, moving, ms) in [
        (Act::Waiting, true, 0),
        (Act::Waiting, true, 500),
        (Act::Waiting, true, 3250),
        (Act::Waiting, false, 250),
        (Act::Working, true, 250),
    ] {
        assert!(near(pose(act, moving, ms).hop, 0.0), "{act:?} {moving} {ms}");
    }
}

#[test]
fn pets_are_measured_from_their_own_pixels() {
    let square = Stance::read(&cell(200, [50, 149, 20, 189]), &[], false);
    assert!(near(square.fit, 0.98 / (169.0 / 208.0)) && near(square.foot, 1.0 - 189.0 / 208.0));
    assert!(!square.dark && Stance::read(&cell(100, [50, 149, 20, 189]), &[], false).dark);
    assert!(near(
        Stance::read(&cell(200, [0, 191, 100, 120]), &[], false).fit,
        1.06 / (191.0 / 192.0)
    ));
    assert!(near(Stance::read(&cell(200, [90, 95, 100, 105]), &[], false).fit, 1.9));
    assert_eq!(Stance::read(&vec![0; 192 * 208 * 4], &[], false), Stance::default());
    let blue: Vec<u8> = [255, 0, 0, 255].repeat(192 * 208);
    assert!(Stance::read(&blue, &[], true).dark && !Stance::read(&blue, &[], false).dark);
    let placed = square.place(68.0);
    assert!(near(placed.height, 68.0 * square.fit) && near(placed.width, placed.height * 192.0 / 208.0));
    assert!(near(placed.below, placed.height * square.foot));
}

#[test]
fn only_whole_pet_files_are_pet_pictures() {
    assert_eq!([sheet_rows(1536, 1872), sheet_rows(1536, 2288)], [Some(9), Some(11)]);
    assert_eq!([sheet_rows(1536, 624), sheet_rows(192, 208)], [None, None]);
}

#[test]
fn shipped_pets_are_whole_files_and_stand_in_for_missing_ones() {
    for id in BUILT_IN {
        let size = built_in(id).get(16..24).unwrap();
        assert_eq!(size, [0, 0, 6, 0, 0, 0, 7, 80], "{id} is 1536 by 1872");
        assert_eq!(stand_in(id), id);
    }
    assert_eq!(stand_in("elsewhere"), "horse");
    assert_eq!(built_in("elsewhere"), built_in("horse"));
    let sizes: std::collections::BTreeSet<_> = BUILT_IN.iter().map(|id| built_in(id).len()).collect();
    assert_eq!(sizes.len(), BUILT_IN.len());
}

#[test]
fn the_servers_choice_wins_and_an_old_server_gets_our_pets() {
    let own = |id: &str| Picture {
        id: id.into(),
        sheet: None,
    };
    let mut s = BoardSnapshot::default();
    for (agent, id) in [
        (Some("antigravity-acp"), "drop"),
        (Some(" Antigravity "), "drop"),
        (Some("claude"), "horse"),
        (None, "horse"),
    ] {
        assert_eq!(picture(&s, agent), own(id), "{agent:?}");
    }
    let pet = |id: &str| Pet {
        id: id.into(),
        sheet: format!("/api/v1/pets/{id}/sheet?v=1"),
        ..Pet::default()
    };
    s.pets = Some(PetList {
        pets: vec![pet("fox"), pet("owl")],
        agents: [("codex", "fox"), ("claude", "lost"), ("grok", "bunny")]
            .map(|(a, b)| (a.into(), b.into()))
            .into(),
        default: "owl".into(),
    });
    let served = |id: &str| Picture {
        id: id.into(),
        sheet: Some(format!("/api/v1/pets/{id}/sheet?v=1")),
    };
    assert_eq!(picture(&s, Some("codex-acp")), served("fox"));
    assert_eq!(
        [picture(&s, Some("claude")), picture(&s, None)],
        [served("owl"), served("owl")]
    );
    if let Some(list) = s.pets.as_mut() {
        list.pets = vec![pet("grok"), pet("bunny")];
        for (pet, sheet) in list.pets.iter_mut().zip(["", "https://example.com/bunny.png"]) {
            pet.sheet = sheet.into();
        }
    }
    assert_eq!(picture(&s, Some("grok-acp")), own("bunny"));
    assert_eq!(picture(&s, Some("codex")), own("horse"));
}

#[test]
fn a_picture_without_closed_eyes_rests_on_its_first_frame() {
    let stand = cell(200, [50, 149, 20, 189]);
    let blank = vec![0; 192 * 208 * 4];
    let (napping, staring) = (Stance::read(&stand, &stand, false), Stance::read(&stand, &blank, false));
    assert_eq!(
        (napping.shown(NAP), staring.shown(NAP)),
        (NAP, pose(Act::Idle, false, 0))
    );
    let working = pose(Act::Working, true, 500);
    assert_eq!((working.column, staring.shown(working)), (4, working));
}

fn chosen(pet: Option<&str>, pets: &[&str]) -> BoardSnapshot {
    let listed = |id: &&str| Pet {
        id: (*id).into(),
        sheet: format!("/api/v1/pets/{id}/sheet?v=1"),
        ..Pet::default()
    };
    BoardSnapshot {
        pets: Some(PetList {
            pets: pets.iter().map(listed).collect(),
            agents: pet.map(|pet| (DROVER.into(), pet.into())).into_iter().collect(),
            default: "horse".into(),
        }),
        ..BoardSnapshot::default()
    }
}

#[test]
fn drover_has_the_sheepdog_until_another_pet_is_chosen() {
    let sheepdog = Picture {
        id: "sheepdog".into(),
        sheet: None,
    };
    let all = ["horse", "sheepdog", "clawd"];
    assert_eq!(drover(&BoardSnapshot::default()), sheepdog, "a server without pets");
    assert_eq!(drover(&chosen(None, &all)), sheepdog, "no choice");
    assert_eq!(drover(&chosen(Some("clawd"), &all[..2])), sheepdog, "a removed pet");
    let clawd = drover(&chosen(Some("clawd"), &all));
    assert_eq!(
        (clawd.id.as_str(), clawd.sheet.as_deref()),
        ("clawd", Some("/api/v1/pets/clawd/sheet?v=1"))
    );
}

fn dot([red, green, blue]: [u8; 3]) -> Stance {
    let mut pixels = vec![0; 192 * 208 * 4];
    pixels[..4].copy_from_slice(&[red, green, blue, 255]);
    Stance::read(&pixels, &[0, 0, 0, SOLID], false)
}

#[test]
fn a_picture_is_dark_by_the_brightness_people_see() {
    for (color, dark) in [
        ([240, 0, 0], false),
        ([200, 0, 0], true),
        ([100, 100, 0], false),
        ([100, 50, 0], true),
        ([0, 100, 0], true),
        ([0, 110, 100], false),
        ([0, 50, 100], true),
        ([0, 0, 255], true),
    ] {
        let stance = dot(color);
        assert_eq!((stance.dark, stance.naps), (dark, false), "{color:?}");
    }
}

#[test]
fn a_pet_away_from_the_edges_is_measured_by_its_width_too() {
    let wide = Stance::read(&cell(200, [10, 189, 100, 120]), &[], false);
    assert!(near(wide.fit, 1.06 / (179.0 / 192.0)));
    assert!(Stance::read(&[], &[0, 0, 0, SOLID + 1], false).naps);
    assert_eq!(pose(Act::Waiting, true, 500).hop.to_bits(), 0);
}

#[test]
fn an_agent_comes_from_the_lane_before_its_account() {
    let lane = |acp: &str, account: &str| LaneInfo {
        acp: Some(acp.into()),
        account: Some(account.into()),
        ..LaneInfo::default()
    };
    for (acp, account, want) in [
        (" codex-acp ", "claude/work", Some("codex-acp")),
        (" ", " claude /work", Some("claude")),
        ("", "claude", None),
        ("", "/work", None),
    ] {
        assert_eq!(agent(&lane(acp, account)), want, "{acp} {account}");
    }
}
