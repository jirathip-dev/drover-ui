use drover_client::{BoardSnapshot, ConnectionState, StatusSnapshot};
use drover_presentation::fleet;
use drover_presentation::overview::{Headline, LanePet, Link, NeedRow, Opens, Overview};
use drover_presentation::pets::{self, Act, Picture, Placed, Pose, Stance};
use drover_presentation::row_pets::{self, RowPet};

use crate::links::lane_infos;
use crate::models::{FfiAskRecord, FfiConnectionState, FfiLaneInfo};

/// What a pet is doing; see [`Act`].
pub type FfiAct = Act;

#[uniffi::remote(Enum)]
pub enum FfiAct {
    Idle,
    Failed,
    Waiting,
    Working,
    Reviewing,
}

/// Which pet to show; see [`Picture`].
pub type FfiPicture = Picture;

#[uniffi::remote(Record)]
pub struct FfiPicture {
    pub id: String,
    pub sheet: Option<String>,
}

/// The pet at the left of a Queue or Lanes row; see [`RowPet`].
pub type FfiRowPet = RowPet;

#[uniffi::remote(Record)]
pub struct FfiRowPet {
    pub picture: FfiPicture,
    pub agent: String,
    pub act: FfiAct,
    pub moving: bool,
}

/// The row pet of a lane on a sample board, which has no presentation of its own.
#[uniffi::export]
#[must_use]
pub fn row_pet_sample(lane: FfiLaneInfo) -> Option<FfiRowPet> {
    let board = BoardSnapshot::default();
    lane_infos(vec![lane])
        .iter()
        .find_map(|lane| row_pets::lane(&board, lane, &fleet::lane_row(&board, lane, true)))
}

/// One working lane as a pet; see [`LanePet`].
pub type FfiLanePet = LanePet;

#[uniffi::remote(Record)]
pub struct FfiLanePet {
    pub lane: String,
    pub spoken: String,
    pub picture: FfiPicture,
    pub act: FfiAct,
    pub needs: bool,
    pub moving: bool,
    pub offset_ms: u64,
    pub lift: i32,
}

/// What a tap on a row opens; see [`Opens`].
pub type FfiOpens = Opens;

#[uniffi::remote(Enum)]
pub enum FfiOpens {
    Requests,
    Lane { name: String },
    Issue { repo: String, issue: u64 },
    Nothing,
}

/// One thing that needs the owner; see [`NeedRow`].
pub type FfiNeedRow = NeedRow;

#[uniffi::remote(Record)]
pub struct FfiNeedRow {
    pub id: String,
    pub reference: String,
    pub title: String,
    pub state: String,
    pub pr: Option<u64>,
    pub since: i64,
    pub picture: FfiPicture,
    pub opens: FfiOpens,
}

/// The Fleet screen; see [`Overview`].
pub type FfiOverview = Overview;

#[uniffi::remote(Record)]
pub struct FfiOverview {
    pub loaded: bool,
    pub fetched_at: i64,
    pub lanes: Vec<FfiLanePet>,
    pub more: u64,
    pub columns: u32,
    pub pet_size: u32,
    pub row_height: u32,
    pub quiet: Option<String>,
    pub items: Vec<FfiNeedRow>,
    pub unread: Vec<String>,
}

/// The one line that answers "is everything fine?"; see [`Headline`].
pub type FfiHeadline = Headline;

#[uniffi::remote(Record)]
pub struct FfiHeadline {
    pub title: String,
    pub detail: String,
}

/// The cell to show now; see [`Pose`].
pub type FfiPose = Pose;

#[uniffi::remote(Record)]
pub struct FfiPose {
    pub column: u32,
    pub row: u32,
    pub hop: f32,
}

/// How a picture stands on the ground; see [`Stance`].
pub type FfiStance = Stance;

#[uniffi::remote(Record)]
pub struct FfiStance {
    pub fit: f32,
    pub foot: f32,
    pub dark: bool,
}

/// Size of a drawn cell; see [`Placed`].
pub type FfiPlaced = Placed;

#[uniffi::remote(Record)]
pub struct FfiPlaced {
    pub width: f32,
    pub height: f32,
    pub below: f32,
}

/// The headline for this moment. Only a fresh board can be good.
#[uniffi::export]
#[must_use]
pub fn overview_headline(screen: &FfiOverview, fresh: bool, connection: FfiConnectionState, now: i64) -> FfiHeadline {
    let connection = match connection {
        FfiConnectionState::Disconnected => ConnectionState::Disconnected,
        FfiConnectionState::Connecting => ConnectionState::Connecting,
        FfiConnectionState::Live => ConnectionState::Live,
        FfiConnectionState::Reconnecting => ConnectionState::Reconnecting,
        FfiConnectionState::Offline => ConnectionState::Offline,
    };
    screen.headline(Link::new(fresh, connection), now)
}

/// The Fleet screen of a sample board, which has no presentation of its own.
#[uniffi::export]
#[must_use]
pub fn overview_sample(lanes: Vec<FfiLaneInfo>, asks: Vec<FfiAskRecord>, now: i64) -> FfiOverview {
    Overview::new(&BoardSnapshot {
        fetched_at: now,
        status: Some(StatusSnapshot::default()),
        lanes: lane_infos(lanes),
        asks,
        ..BoardSnapshot::default()
    })
}

/// The frame to show after `ms`, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn pet_pose(act: FfiAct, moving: bool, ms: u64) -> FfiPose {
    pets::pose(act, moving, ms)
}

/// Rows of a picture of this size, or `None` when it is not a pet picture.
#[uniffi::export]
#[must_use]
pub fn pet_sheet_rows(width: u32, height: u32) -> Option<u32> {
    pets::sheet_rows(width, height)
}

/// Measures the cell at column 0 of row 7, given as RGBA rows.
#[uniffi::export]
#[must_use]
pub fn pet_stance(cell: &[u8]) -> FfiStance {
    Stance::read(cell, false)
}

/// Size of a pet drawn at `size` points.
#[uniffi::export]
#[must_use]
pub fn pet_place(stance: FfiStance, size: f32) -> FfiPlaced {
    stance.place(size)
}

/// The picture this app ships for `id`, or the horse.
#[uniffi::export]
#[must_use]
pub fn built_in_pet(id: &str) -> Vec<u8> {
    pets::built_in(id).to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::presentation::FfiPresentation;

    #[test]
    fn apple_shows_the_shared_fleet_screen() -> Result<(), Box<dyn std::error::Error>> {
        let mut s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/board.json"))?;
        for repo in s.status.iter_mut().flat_map(|status| &mut status.repos) {
            repo.paused = false;
        }
        let screen = FfiPresentation::from(&s).overview.ok_or("no screen")?;
        assert_eq!(screen, Overview::new(&s));
        let said = |fresh, connection| overview_headline(&screen, fresh, connection, s.fetched_at).title;
        assert_eq!(said(true, FfiConnectionState::Live), "Needs a look");
        for connection in [
            FfiConnectionState::Live,
            FfiConnectionState::Connecting,
            FfiConnectionState::Reconnecting,
        ] {
            assert_eq!(said(false, connection), "Out of date");
        }
        for connection in [FfiConnectionState::Offline, FfiConnectionState::Disconnected] {
            assert_eq!(said(false, connection), "Offline");
        }
        let lanes = s.lanes.iter().cloned().map(Into::into).collect();
        let sample = overview_sample(lanes, s.asks.clone(), s.fetched_at);
        assert_eq!(sample.lanes.len(), screen.lanes.len());
        assert_eq!(sample.items.len(), screen.items.len());
        Ok(())
    }

    #[test]
    fn apple_draws_pets_with_the_shared_rules() {
        assert_eq!(pet_pose(Act::Waiting, true, 4250), pets::pose(Act::Waiting, true, 4250));
        assert_eq!((pet_sheet_rows(1536, 1872), pet_sheet_rows(1, 1)), (Some(9), None));
        assert_eq!(pet_stance(&[]), Stance::default());
        assert_eq!(pet_place(Stance::default(), 208.0), Stance::default().place(208.0));
        assert_eq!(built_in_pet("drop"), pets::built_in("drop"));
    }
}
