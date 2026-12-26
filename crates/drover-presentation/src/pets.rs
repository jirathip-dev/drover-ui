use drover_protocol::{BoardSnapshot, LaneInfo, Pet, PetList};

use super::filled;

pub const CELL_WIDTH: u32 = 192;
pub const CELL_HEIGHT: u32 = 208;
pub const COLUMNS: u32 = 8;

/// Pets that ship with every app, for a server without pets and for a picture that cannot be read.
pub const BUILT_IN: [&str; 4] = ["horse", "sheepdog", "drop", "bunny"];

/// The name Drover's own pet is kept under, beside those of the agents.
pub const DROVER: &str = "drover";
const DROVER_PET: &str = "sheepdog";

/// Height of a pet at the left of a list row.
pub const ROW_PET: f32 = 30.0;

const HOP_MS: u64 = 500;
const HOP_EVERY_MS: u64 = 4000;
const SOLID: u8 = 90;
const DARK_LUMINANCE: f64 = 72.0;

/// What a pet is doing. It picks the row of the pet's picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Idle,
    Failed,
    Waiting,
    Working,
    Reviewing,
}

impl Act {
    #[must_use]
    pub const fn row(self) -> u32 {
        match self {
            Self::Idle => 0,
            Self::Failed => 5,
            Self::Waiting => 6,
            Self::Working => 7,
            Self::Reviewing => 8,
        }
    }

    const fn frames(self) -> &'static [u64] {
        match self {
            Self::Idle => &[280, 110, 110, 140, 140, 320],
            Self::Failed => &[140, 140, 140, 140, 140, 140, 140, 240],
            Self::Waiting => &[150, 150, 150, 150, 150, 260],
            Self::Working => &[120, 120, 120, 120, 120, 220],
            Self::Reviewing => &[150, 150, 150, 150, 150, 280],
        }
    }

    fn column(self, ms: u64) -> u32 {
        let frames = self.frames();
        let mut left = ms % frames.iter().sum::<u64>();
        let mut column = 0;
        for &frame in frames {
            if left < frame {
                break;
            }
            left -= frame;
            column += 1;
        }
        column
    }
}

/// The cell of the picture to show now, and how far the pet jumps as a share of its size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub column: u32,
    pub row: u32,
    pub hop: f32,
}

/// A resting pet with its eyes closed.
pub const NAP: Pose = Pose {
    column: 4,
    row: 0,
    hop: 0.0,
};

/// A pet waiting for the owner jumps once in a while. A still pet keeps its first frame.
#[must_use]
pub fn pose(act: Act, moving: bool, ms: u64) -> Pose {
    let jump = ms % HOP_EVERY_MS;
    let hop = match u16::try_from(jump) {
        Ok(at) if moving && act == Act::Waiting && jump < HOP_MS => {
            (f32::from(at) / 1000.0 * std::f32::consts::TAU).sin().powi(2) * 0.12
        }
        _ => 0.0,
    };
    Pose {
        column: if moving { act.column(ms) } else { 0 },
        row: act.row(),
        hop,
    }
}

/// Rows of a pet picture of this size, or `None` when it is not a pet picture.
#[must_use]
pub const fn sheet_rows(width: u32, height: u32) -> Option<u32> {
    match (width, height) {
        (1536, 1872) => Some(9),
        (1536, 2288) => Some(11),
        _ => None,
    }
}

/// Which picture to show. `sheet` is the server's path; without one the app shows its own copy of `id`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Picture {
    pub id: String,
    pub sheet: Option<String>,
}

/// The pet that stands in when the picture of `id` is missing.
#[must_use]
pub fn stand_in(id: &str) -> &'static str {
    BUILT_IN.into_iter().find(|own| *own == id).unwrap_or("horse")
}

/// Bytes of a pet this app ships.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn built_in(id: &str) -> &'static [u8] {
    match stand_in(id) {
        "sheepdog" => include_bytes!("../../../dist/pet-sheepdog.png"),
        "drop" => include_bytes!("../../../dist/pet-drop.png"),
        "bunny" => include_bytes!("../../../dist/pet-bunny.png"),
        _ => include_bytes!("../../../dist/pet-horse.png"),
    }
}

/// The agent of a lane, from the lane itself or from an account such as `codex/work`.
#[must_use]
pub fn agent(lane: &LaneInfo) -> Option<&str> {
    let account = || Some(lane.account.as_deref()?.split_once('/')?.0);
    filled(lane.acp.as_deref().map(str::trim)).or_else(|| filled(account().map(str::trim)))
}

/// The name Drover keeps an agent's pet under.
#[must_use]
pub fn agent_key(agent: &str) -> String {
    let lower = agent.trim().to_ascii_lowercase();
    lower.strip_suffix("-acp").unwrap_or(&lower).to_owned()
}

fn own(id: &str) -> Picture {
    Picture {
        id: stand_in(id).to_owned(),
        sheet: None,
    }
}

fn kept(list: &PetList, id: &str) -> Option<Picture> {
    let mut pets = list.pets.iter().filter(|pet| pet.id == id).map(served);
    pets.find(|picture| picture.sheet.is_some())
}

/// Drover's own pet: the chosen one while the server has it, else the sheepdog of this app.
#[must_use]
pub fn drover(s: &BoardSnapshot) -> Picture {
    let chosen = s.pets.as_ref().and_then(|list| kept(list, list.agents.get(DROVER)?));
    chosen.unwrap_or_else(|| own(DROVER_PET))
}

/// The pet of an agent. The server's own choice wins; an older server gets the pets of this app.
#[must_use]
pub fn picture(s: &BoardSnapshot, agent: Option<&str>) -> Picture {
    let agent = agent.map_or_default(agent_key);
    let Some(list) = &s.pets else {
        return own(if agent == "antigravity" { "drop" } else { "horse" });
    };
    let chosen = list.agents.get(&agent).unwrap_or(&list.default);
    let shown = kept(list, chosen).or_else(|| kept(list, &list.default));
    shown.unwrap_or_else(|| own(chosen))
}

/// The picture of a pet in the server's list. It only ever loads from that server.
#[must_use]
pub fn served(pet: &Pet) -> Picture {
    Picture {
        id: pet.id.clone(),
        sheet: Some(pet.sheet.clone()).filter(|sheet| sheet.starts_with("/api/v1/pets/")),
    }
}

/// How a picture sits on the page: all pets stand equally tall with their feet on the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stance {
    pub fit: f32,
    pub foot: f32,
    /// Nearly black, so it needs a light edge on a dark page.
    pub dark: bool,
    /// Whether the picture has the frame of [`NAP`].
    pub naps: bool,
}

impl Default for Stance {
    fn default() -> Self {
        Self {
            fit: 1.0,
            foot: 0.0,
            dark: false,
            naps: false,
        }
    }
}

/// Size of a drawn cell, and how far its lower edge goes below the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub width: f32,
    pub height: f32,
    pub below: f32,
}

impl Stance {
    /// The cell whose pixels [`Self::read`] measures.
    pub const COLUMN: u32 = 0;
    pub const ROW: u32 = 7;

    /// Measures `cell` and looks for a drawing in `nap`, the cell of [`NAP`], both as RGBA or `blue_first` BGRA rows.
    #[must_use]
    pub fn read(cell: &[u8], nap: &[u8], blue_first: bool) -> Self {
        let naps = nap.as_chunks::<4>().0.iter().any(|[.., alpha]| *alpha > SOLID);
        let mut seen: Option<[u16; 4]> = None;
        let (mut light, mut count) = (0.0_f64, 0.0_f64);
        for (y, line) in (0_u16..).zip(cell.as_chunks::<{ 192 * 4 }>().0) {
            for (x, pixel) in (0_u16..).zip(line.as_chunks::<4>().0) {
                let &[first, green, third, alpha] = pixel;
                if alpha <= SOLID {
                    continue;
                }
                let [left, right, top, bottom] = seen.unwrap_or([x, x, y, y]);
                seen = Some([left.min(x), right.max(x), top.min(y), bottom.max(y)]);
                let (red, blue) = if blue_first { (third, first) } else { (first, third) };
                light += f64::from(red) * 0.3 + f64::from(green) * 0.59 + f64::from(blue) * 0.11;
                count += 1.0;
            }
        }
        let Some([left, right, top, bottom]) = seen else {
            return Self {
                naps,
                ..Self::default()
            };
        };
        let tall = (f32::from(bottom - top) / 208.0).max(0.2);
        let wide = (f32::from(right - left) / 192.0).max(0.2);
        Self {
            fit: 1.9_f32.min(0.98 / tall).min(1.06 / wide),
            foot: 1.0 - f32::from(bottom) / 208.0,
            dark: light / count < DARK_LUMINANCE,
            naps,
        }
    }

    /// The pose this picture can show. Without closed eyes it rests on its first frame.
    #[must_use]
    pub fn shown(self, pose: Pose) -> Pose {
        if pose == NAP && !self.naps {
            return Pose { column: 0, ..pose };
        }
        pose
    }

    #[must_use]
    pub fn place(self, size: f32) -> Placed {
        let height = size * self.fit;
        Placed {
            width: height * 192.0 / 208.0,
            height,
            below: height * self.foot,
        }
    }
}

#[cfg(test)]
#[path = "pets_tests.rs"]
mod tests;
