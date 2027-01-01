use std::collections::BTreeSet;

use drover_protocol::{BoardSnapshot, IssueStage};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

use super::pet_file::{self, PetFile};
use super::pet_settings::PetSettings;
use super::pets::{self, Act, Picture, Stance};
use super::prop_boards::{board, pets as served};
use super::row_pets::{self, Mark};
use super::{Tone, fleet, pet_fixtures, work};

fn act() -> impl Strategy<Value = Act> {
    select(vec![Act::Idle, Act::Failed, Act::Waiting, Act::Working, Act::Reviewing])
}

fn loads(picture: &Picture) -> bool {
    match &picture.sheet {
        Some(sheet) => sheet.starts_with("/api/v1/pets/"),
        None => pets::BUILT_IN.contains(&picture.id.as_str()),
    }
}

fn png(wide: u32, high: u32) -> Vec<u8> {
    let head = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR";
    [&head[..], &wide.to_be_bytes(), &high.to_be_bytes()].concat()
}

proptest! {
    #[test]
    fn prop_every_pet_has_a_picture_that_its_own_server_or_the_app_can_give(
        s in board(),
        agent in prop::option::of(select(vec!["claude", "Codex-ACP", "antigravity", "new", " "])),
    ) {
        prop_assert!(loads(&pets::picture(&s, agent)));
        prop_assert!(loads(&pets::drover(&s)));
        prop_assert!(row_pets::pictures(&s).iter().all(loads));
        for lane in &s.lanes {
            let row = fleet::lane_row(&s, lane, true);
            let pet = row_pets::lane(&s, lane, &row);
            prop_assert_eq!(pet.is_some(), pets::agent(lane).is_some());
            if let Some(pet) = pet {
                prop_assert!(loads(&pet.picture) && pet.mark.is_none() && !pet.agent.is_empty());
                prop_assert_eq!(pet.moving, row.moving || pet.act == Act::Waiting);
            }
        }
    }

    #[test]
    fn prop_a_queue_row_shows_its_agent_or_drover_with_a_badge(s in board(), fresh in any::<bool>()) {
        for q in &s.queue {
            let status = work::queue_status(&s, q, false, fresh);
            let pet = row_pets::queue(&s, q, &status);
            let own = s.lanes.iter().filter(|lane| lane.is_live() && pets::agent(lane).is_some());
            let staffed = own.filter(|lane| {
                q.lane.as_ref() == Some(&lane.name) || lane.repo.as_ref() == Some(&q.repo) && lane.issue == Some(q.issue)
            });
            if staffed.count() > 0 {
                let pet = pet.unwrap();
                prop_assert!(pet.mark.is_none());
                let asks = status.reason_tone == Tone::Need || q.stage == IssueStage::WaitingAsk;
                prop_assert_eq!(pet.act == Act::Waiting, asks);
            } else if q.stage.is_terminal() {
                prop_assert_eq!(pet, None);
            } else if let Some(pet) = pet {
                let mark = pet.mark.unwrap();
                prop_assert_eq!(pet.picture, pets::drover(&s));
                prop_assert_eq!(mark == Mark::NeedsYou, status.reason_tone == Tone::Need);
                prop_assert_eq!(pet.moving, !mark.dim());
                let blocked = !fleet::dependencies(&s, q).pending.is_empty();
                prop_assert!(!blocked || matches!(mark, Mark::NeedsYou | Mark::Held | Mark::Checking));
            } else {
                prop_assert_eq!(q.stage.as_str(), "queued");
            }
        }
    }

    #[test]
    fn prop_a_pose_is_always_a_cell_of_the_picture(
        act in act(),
        mark in prop::option::of(select(vec![Mark::Checking, Mark::Waiting, Mark::Held, Mark::NeedsYou])),
        moving in any::<bool>(),
        ms in prop_oneof![0..20_000_u64, any::<u64>().prop_map(|ms| ms / 8)],
    ) {
        for pose in [pets::pose(act, moving, ms), row_pets::pose(act, mark, moving, ms)] {
            prop_assert!(pose.column < pets::COLUMNS && pose.row < 9);
            prop_assert!((0.0..=0.12).contains(&pose.hop));
            prop_assert!(moving || pose.hop == 0.0);
        }
        let still = pets::pose(act, false, ms);
        prop_assert_eq!((still.column, still.row), (0, act.row()));
        prop_assert!(pets::pose(act, true, ms).hop == 0.0 || act == Act::Waiting);
    }

    #[test]
    fn prop_a_drawn_pet_fits_its_row_and_stands_on_the_ground(
        marks in vec((0..192_usize, 0..208_usize, any::<[u8; 3]>(), 80..=255_u8), 0..12),
        size in 8_f32..200.0,
    ) {
        let (mut cell, mut swapped) = (vec![0; 192 * 208 * 4], vec![0; 192 * 208 * 4]);
        for (x, y, [red, green, blue], alpha) in marks {
            let at = (y * 192 + x) * 4;
            cell[at..at + 4].copy_from_slice(&[red, green, blue, alpha]);
            swapped[at..at + 4].copy_from_slice(&[blue, green, red, alpha]);
        }
        let stance = Stance::read(&cell, &cell, false);
        prop_assert_eq!(stance, Stance::read(&swapped, &swapped, true));
        prop_assert!(stance.fit > 0.0 && stance.fit <= 1.9 && (0.0..=1.0).contains(&stance.foot));
        let placed = stance.place(size);
        prop_assert!(placed.width > 0.0 && placed.below >= 0.0 && placed.below <= placed.height);
        let alphas = || cell.chunks(4).enumerate().filter(|(_, pixel)| pixel[3] > 90).map(|(at, _)| at / 192);
        if let (Some(top), Some(bottom)) = (alphas().min(), alphas().max()) {
            let drawn = f32::from(u16::try_from(bottom - top).unwrap()) / 208.0 * placed.height;
            prop_assert!(drawn <= size * 1.001, "{drawn} over {size}");
            prop_assert!(stance.naps);
        } else {
            prop_assert!(!stance.naps && stance == Stance::default());
        }
    }

    #[test]
    fn prop_settings_list_every_agent_and_pet_once_and_keep_the_built_in_ones(
        s in board(),
        list in served(),
    ) {
        let s = BoardSnapshot { pets: serde_json::from_value(list).unwrap(), ..s };
        let list = s.pets.as_ref().unwrap();
        let settings = PetSettings::new(&s).unwrap();
        let agents: BTreeSet<&str> = settings.agents.iter().map(|card| card.agent.as_str()).collect();
        prop_assert_eq!(agents.len(), settings.agents.len());
        for agent in list.agents.keys().map(String::as_str).chain(["claude", "codex", "antigravity", "drover"]) {
            prop_assert!(agents.contains(agent), "{agent}");
        }
        for lane in &s.lanes {
            prop_assert!(pets::agent(lane).is_none_or(|agent| agents.contains(pets::agent_key(agent).as_str())));
        }
        prop_assert!(settings.agents.iter().all(|card| loads(&card.picture) && !card.pet.is_empty()));
        let mut shelf: Vec<&str> = settings.shelf.iter().map(|pet| pet.id.as_str()).collect();
        shelf.sort_unstable();
        prop_assert_eq!(shelf, list.pets.iter().map(|pet| pet.id.as_str()).collect::<Vec<_>>());
        for pet in &settings.shelf {
            let users = settings.agents.iter().filter(|card| card.picture.id == pet.id);
            let removal = settings.removal(&pet.id);
            prop_assert_eq!(removal.is_some(), !pets::BUILT_IN.contains(&pet.id.as_str()));
            if let Some(removal) = removal {
                for user in users {
                    prop_assert!(removal.detail.contains(&user.name));
                }
            }
        }
        prop_assert_eq!(settings.removal("gone"), None);
    }

    #[test]
    fn prop_a_pet_file_reads_back_or_is_left_to_drover(
        id in "[a-z]{1,8}",
        name in "[A-Za-z ]{0,90}",
        size in select(vec![(1536, 1872), (1536, 2288), (1536, 1871), (192, 208)]),
        cut in any::<prop::sample::Index>(),
        flip in prop::option::of((any::<prop::sample::Index>(), 1..=255_u8)),
    ) {
        let picture = png(size.0, size.1);
        let mut zip = pet_fixtures::pet_zip(&id, &name, &picture);
        let read = pet_file::read(&zip);
        prop_assert_eq!(read.is_some(), size.1 > 1871);
        if let Some(pet) = read {
            let shown: String = name.trim().chars().take(80).collect();
            let name = if shown.is_empty() { id.clone() } else { shown };
            prop_assert_eq!(pet, PetFile { id, name, picture });
        }
        prop_assert_eq!(pet_file::read(&zip[..cut.index(zip.len())]), None);
        if let Some((at, bits)) = flip {
            let at = at.index(zip.len());
            zip[at] ^= bits;
            let read = pet_file::read(&zip);
            prop_assert!(read.is_none_or(|pet| !pet.picture.is_empty() && pet.picture.len() <= pet_file::MAX_BYTES));
        }
    }
}
