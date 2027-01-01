use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use drover_sha256::sha256_hex;
use serde::{Deserialize, Serialize};

use crate::cache::{cache_io, replace_file};
use crate::error::ClientError;
use crate::icons::Icon;
use crate::models::{AskRecord, IssueStage, NeedKind};
use crate::push::DeepLink;
use crate::state::{BoardSnapshot, BoardState};

const VERSION: u32 = 1;
const PUSHED_ALERTS_TTL_SECS: i64 = 900;
const REWRITE_SECS: i64 = 60;
const MIRROR_ASK: &str = "mirror-failing";

/// Age after which a widget must say its numbers are old.
pub const FLEET_STALE_SECS: i64 = 1_800;

/// Most pets a widget shows. The other lanes are a count.
pub const FLEET_PETS: usize = 6;

/// Largest picture file kept for a widget.
pub const FLEET_PICTURE_BYTES: usize = 100_000;

static WRITES: Mutex<()> = Mutex::new(());

/// Fleet totals safe for a locked screen; the JSON is a Live Activity's content state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FleetCounters {
    pub open_asks: u64,
    pub active_lanes: u64,
    pub checking: u64,
    pub alerts: u64,
}

impl FleetCounters {
    /// Whether the owner has something to act on, which is when Drover keeps an unpinned Live Activity open.
    #[must_use]
    pub const fn needs_owner(&self) -> bool {
        self.open_asks > 0 || self.alerts > 0
    }
}

/// One working lane on a widget: its agent's pet and its stage, without the lane, repo or issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetPet {
    pub id: String,
    pub sheet: Option<String>,
    /// Row of the pet's picture that shows what it does.
    pub row: u32,
    /// The stage of the lane, also while it needs the owner.
    pub icon: Icon,
    pub needs: bool,
}

impl FleetPet {
    /// Where the pet's picture comes from: the server's path, or the name of a pet in the app.
    #[must_use]
    pub fn source(&self) -> &str {
        self.sheet.as_deref().unwrap_or(&self.id)
    }
}

/// The part of the Fleet screen that widgets show, with at most [`FLEET_PETS`] lanes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FleetCrew {
    pub lanes: Vec<FleetPet>,
    /// What needs the owner on the Fleet screen, without the questions, which the board itself counts.
    pub other_needs: u64,
}

/// What the app shares with its widgets through the App Group, never repo names, titles or questions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FleetSnapshot {
    version: u32,
    #[serde(flatten)]
    pub counters: FleetCounters,
    pub updated_at: i64,
    pub lanes: Vec<FleetPet>,
    /// When `lanes` and the needs other than questions were read. A push brings newer counters but neither of them.
    pub lanes_at: i64,
    ask: Option<String>,
    quiet_asks: u64,
    other_needs: u64,
    pushed_alerts: u64,
    pushed_at: i64,
}

/// Result of publishing a board: the shared snapshot, and whether widgets should reload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetUpdate {
    pub snapshot: FleetSnapshot,
    pub changed: bool,
}

impl FleetSnapshot {
    /// Reads the shared snapshot, treating a missing, damaged or foreign-version file as absent.
    #[must_use]
    pub fn load(path: &Path) -> Option<Self> {
        let read: Self = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        (read.version == VERSION).then_some(read)
    }

    /// Publishes `board` to `path`, keeping the newer file when the board is only a cached copy.
    pub fn publish(path: Option<&Path>, board: &BoardState, crew: FleetCrew) -> Result<FleetUpdate, ClientError> {
        let _guard = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        let before = path.and_then(Self::load);
        let fetched = board.snapshot.fetched_at;
        let superseded = |old: &Self| fetched <= 0 || (board.stale && old.updated_at >= fetched);
        if fetched <= 0 || before.as_ref().is_some_and(superseded) {
            return Ok(FleetUpdate {
                snapshot: before.unwrap_or_default(),
                changed: false,
            });
        }
        let snapshot = Self::of(&board.snapshot, crew, before.as_ref());
        let changed = before.is_none_or(|old| snapshot.differs(&old));
        if let Some(path) = path.filter(|_| changed) {
            snapshot.save(path)?;
        }
        Ok(FleetUpdate { snapshot, changed })
    }

    /// Records counters a Live Activity push delivered at `at`; returns whether widgets should reload.
    pub fn record_push(path: &Path, counters: FleetCounters, at: i64) -> Result<bool, ClientError> {
        let _guard = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        let before = Self::load(path);
        if before.as_ref().is_some_and(|old| old.updated_at > at) {
            return Ok(false);
        }
        let next = Self::pushed(before.clone(), counters, at);
        let changed = before.is_none_or(|old| next.differs(&old));
        next.save(path)?;
        Ok(changed)
    }

    /// Newer counters over the last board: no more lanes than they allow, and closed questions count as the quiet ones.
    #[must_use]
    pub fn pushed(before: Option<Self>, counters: FleetCounters, at: i64) -> Self {
        let old = before.unwrap_or_default();
        let closed = old.counters.open_asks.saturating_sub(counters.open_asks);
        let mut next = Self {
            version: VERSION,
            counters,
            updated_at: at,
            quiet_asks: old.quiet_asks.saturating_sub(closed),
            pushed_alerts: counters.alerts,
            pushed_at: at,
            ..old
        };
        let live = usize::try_from(counters.active_lanes).unwrap_or(usize::MAX);
        next.lanes.truncate(live);
        if counters.open_asks == 0 {
            next.ask = None;
        }
        if next.needs() == 0 {
            for lane in &mut next.lanes {
                lane.needs = false;
            }
        }
        next
    }

    /// Removes the shared snapshot and its pictures, so nothing of a disconnected server stays on a widget.
    pub fn clear(path: &Path) -> Result<(), ClientError> {
        let _guard = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        for gone in [fs::remove_file(path), fs::remove_dir_all(pictures(path))] {
            if let Err(err) = gone
                && err.kind() != ErrorKind::NotFound
            {
                return Err(cache_io(&err));
            }
        }
        Ok(())
    }

    /// Keeps one still picture for widgets and drops the ones that no saved lane uses any more.
    pub fn keep_picture(path: &Path, source: &str, row: u32, picture: &[u8]) -> Result<(), ClientError> {
        if picture.is_empty() || picture.len() > FLEET_PICTURE_BYTES {
            return Err(ClientError::Cache {
                message: format!("a widget picture has {} bytes", picture.len()),
            });
        }
        let _guard = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = Self::picture(path, source, row);
        let lanes = Self::load(path).unwrap_or_default().lanes;
        let used = |file: &Path| {
            let mut sources = lanes
                .iter()
                .flat_map(|pet| [(pet.source(), pet.row), (&pet.id, pet.row)]);
            file == kept || sources.any(|(source, row)| Self::picture(path, source, row) == file)
        };
        for old in fs::read_dir(pictures(path)).into_iter().flatten().flatten() {
            if !used(&old.path()) {
                fs::remove_file(old.path()).map_err(|err| cache_io(&err))?;
            }
        }
        replace_file(&kept, picture).map_err(|err| cache_io(&err))
    }

    /// File with the still picture of a pet, beside the snapshot at `path`.
    #[must_use]
    pub fn picture(path: &Path, source: &str, row: u32) -> PathBuf {
        let name = sha256_hex(source.as_bytes());
        pictures(path).join(format!("{name}-{row}.png"))
    }

    /// The one number a widget shows in amber: the open questions not known to be quiet, and what else needs the owner.
    #[must_use]
    pub const fn needs(&self) -> u64 {
        let asks = self.counters.open_asks.saturating_sub(self.quiet_asks);
        asks.saturating_add(self.other_needs)
    }

    /// One short line for the smallest surfaces.
    #[must_use]
    pub fn headline(&self) -> String {
        match (self.needs(), self.counters.alerts, self.counters.active_lanes) {
            (1, ..) => "1 needs you".to_owned(),
            (needs @ 2.., ..) => format!("{needs} need you"),
            (0, 1, _) => "1 warning".to_owned(),
            (0, alerts @ 2.., _) => format!("{alerts} warnings"),
            (0, 0, 0) => "All quiet".to_owned(),
            (0, 0, 1) => "1 live lane".to_owned(),
            (0, 0, lanes) => format!("{lanes} live lanes"),
        }
    }

    /// What a tap opens: the oldest question, else the Fleet screen.
    #[must_use]
    pub fn link(&self) -> DeepLink {
        let ask = self.ask.as_deref().and_then(DeepLink::parse);
        ask.unwrap_or(DeepLink::Fleet)
    }

    /// Whether it shows lanes, or needs other than questions, which only a board brings and a push leaves in place.
    #[must_use]
    pub const fn keeps_board(&self) -> bool {
        !self.lanes.is_empty() || self.other_needs > 0
    }

    /// When the oldest thing on the widget was read. A push is newer than what it keeps of the last board.
    #[must_use]
    pub fn shown_at(&self) -> i64 {
        if self.keeps_board() {
            self.updated_at.min(self.lanes_at)
        } else {
            self.updated_at
        }
    }

    /// Whether what is shown is too old at `now` to present as current.
    #[must_use]
    pub fn is_stale(&self, now: i64) -> bool {
        now.saturating_sub(self.shown_at()) >= FLEET_STALE_SECS
    }

    fn of(board: &BoardSnapshot, crew: FleetCrew, before: Option<&Self>) -> Self {
        let at = board.fetched_at;
        let (pushed_at, pushed_alerts) = before
            .map(|old| (old.pushed_at, old.pushed_alerts))
            .filter(|&(since, _)| at.saturating_sub(since) < PUSHED_ALERTS_TTL_SECS)
            .unwrap_or_default();
        let running = |repo: &str| !repos(board).any(|r| r.name == repo && r.paused);
        let checking = |stage: &IssueStage| *stage == IssueStage::Checking;
        let open = || board.asks.iter().filter(|ask| ask.is_open());
        let quiet = |ask: &AskRecord| !running(&ask.repo) || mirror_covers(board, ask);
        let counters = FleetCounters {
            open_asks: count(open()),
            active_lanes: count(board.lanes.iter().filter(|lane| lane.is_live())),
            checking: count(board.queue.iter().filter(|q| checking(&q.stage) && running(&q.repo))),
            alerts: warnings(board).max(pushed_alerts),
        };
        let oldest = open().filter(|ask| !quiet(ask)).min_by_key(|ask| ask.created_at);
        let ask = oldest.map(|ask| DeepLink::Ask { id: ask.id.clone() }.url());
        Self {
            version: VERSION,
            counters,
            updated_at: at,
            lanes: crew.lanes,
            lanes_at: at,
            ask,
            quiet_asks: count(open().filter(|ask| quiet(ask))),
            other_needs: crew.other_needs,
            pushed_alerts,
            pushed_at,
        }
    }

    fn differs(&self, old: &Self) -> bool {
        let shown = |s: &Self| (s.counters, s.needs(), s.ask.clone(), s.lanes.clone());
        let moved = |at: i64, was: i64| at.abs_diff(was) >= REWRITE_SECS.unsigned_abs();
        shown(self) != shown(old) || moved(self.updated_at, old.updated_at) || moved(self.shown_at(), old.shown_at())
    }

    fn save(&self, path: &Path) -> Result<(), ClientError> {
        replace_file(path, &serde_json::to_vec(self)?).map_err(|err| cache_io(&err))
    }
}

fn pictures(path: &Path) -> PathBuf {
    path.with_file_name("pets")
}

fn count<T>(items: impl Iterator<Item = T>) -> u64 {
    u64::try_from(items.count()).unwrap_or(u64::MAX)
}

fn repos(board: &BoardSnapshot) -> impl Iterator<Item = &crate::models::RepoStatus> {
    board.status.iter().flat_map(|status| &status.repos)
}

fn mirror_covers(board: &BoardSnapshot, ask: &AskRecord) -> bool {
    let mut listed = board.needs_you.iter().flat_map(|needs| &needs.items);
    ask.kind == MIRROR_ASK && listed.any(|item| item.kind == NeedKind::Mirror && item.repo == ask.repo)
}

fn warnings(board: &BoardSnapshot) -> u64 {
    let driven = || repos(board).filter(|repo| !repo.paused);
    let limited = |name: &str| {
        let waits = |lane: &crate::models::LaneInfo| lane.state == "rate-limited" && lane.repo.as_deref() == Some(name);
        board.lanes.iter().any(waits)
    };
    count(driven().filter(|repo| repo.recovery_active)) + count(driven().filter(|repo| limited(&repo.name)))
}

#[cfg(test)]
#[path = "glance_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "glance_props.rs"]
mod props;
