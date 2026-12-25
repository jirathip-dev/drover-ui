use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cache::{cache_io, replace_file};
use crate::error::ClientError;
use crate::models::IssueStage;
use crate::push::DeepLink;
use crate::state::{BoardSnapshot, BoardState};

const VERSION: u32 = 1;
const DISK_TTL_SECS: i64 = 3_600;
const PUSHED_ALERTS_TTL_SECS: i64 = 900;
const REWRITE_SECS: i64 = 60;

/// Age after which a widget must say its numbers are old.
pub const FLEET_STALE_SECS: i64 = 1_800;

static WRITES: Mutex<()> = Mutex::new(());

/// Fleet totals safe for a locked screen; the JSON is a Live Activity's content state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FleetCounters {
    pub open_asks: u64,
    pub active_lanes: u64,
    pub checking: u64,
    /// Free GiB on the server's work volume, or 0 when unknown.
    pub disk_free_gb: u64,
    pub alerts: u64,
}

impl FleetCounters {
    /// Whether the owner has something to act on, which is when Drover keeps an unpinned Live Activity open.
    #[must_use]
    pub const fn needs_owner(&self) -> bool {
        self.open_asks > 0 || self.alerts > 0
    }

    /// One short line for the smallest surfaces.
    #[must_use]
    pub fn headline(&self) -> String {
        match (self.open_asks, self.alerts, self.active_lanes) {
            (1, ..) => "1 needs you".to_owned(),
            (asks @ 2.., ..) => format!("{asks} need you"),
            (0, 1, _) => "1 warning".to_owned(),
            (0, alerts @ 2.., _) => format!("{alerts} warnings"),
            (0, 0, 0) => "All quiet".to_owned(),
            (0, 0, 1) => "1 live lane".to_owned(),
            (0, 0, lanes) => format!("{lanes} live lanes"),
        }
    }

    /// Labelled values in display order, with what needs the owner first.
    #[must_use]
    pub fn rows(&self) -> Vec<FleetRow> {
        self.rows_for(None)
    }

    fn rows_for(&self, ask: Option<DeepLink>) -> Vec<FleetRow> {
        let row = |label: &str, value: String, link: &DeepLink, urgent| FleetRow {
            label: label.to_owned(),
            value,
            url: link.url(),
            urgent,
        };
        let disk = match self.disk_free_gb {
            0 => "—".to_owned(),
            free => format!("{free} GB"),
        };
        let asks = ask.unwrap_or(DeepLink::Status);
        let mut rows = vec![row("Needs you", self.open_asks.to_string(), &asks, self.open_asks > 0)];
        if self.alerts > 0 {
            rows.push(row("Warnings", self.alerts.to_string(), &DeepLink::Status, true));
        }
        rows.extend([
            row("Live lanes", self.active_lanes.to_string(), &DeepLink::Lanes, false),
            row("Checking", self.checking.to_string(), &DeepLink::Lanes, false),
            row("Disk free", disk, &DeepLink::Status, false),
        ]);
        rows
    }
}

/// One labelled fleet total and the link it opens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FleetRow {
    pub label: String,
    pub value: String,
    pub url: String,
    pub urgent: bool,
}

/// What the app shares with its widgets through the App Group: counters and rows, never repo names or questions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FleetSnapshot {
    version: u32,
    #[serde(flatten)]
    pub counters: FleetCounters,
    pub updated_at: i64,
    pub rows: Vec<FleetRow>,
    disk_at: i64,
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
    pub fn publish(path: Option<&Path>, board: &BoardState) -> Result<FleetUpdate, ClientError> {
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
        let snapshot = Self::of(&board.snapshot, before.as_ref());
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
        let ask = before.as_ref().filter(|_| counters.open_asks > 0).and_then(Self::ask);
        let next = Self {
            version: VERSION,
            counters,
            updated_at: at,
            rows: counters.rows_for(ask),
            disk_at: at,
            pushed_alerts: counters.alerts,
            pushed_at: at,
        };
        let changed = before.is_none_or(|old| next.differs(&old));
        next.save(path)?;
        Ok(changed)
    }

    /// Removes the shared snapshot so a disconnected server's numbers leave every widget.
    pub fn clear(path: &Path) -> Result<(), ClientError> {
        let _guard = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
        match fs::remove_file(path) {
            Err(err) if err.kind() != ErrorKind::NotFound => Err(cache_io(&err)),
            _ => Ok(()),
        }
    }

    /// Whether the numbers are too old at `now` to present as current.
    #[must_use]
    pub const fn is_stale(&self, now: i64) -> bool {
        now.saturating_sub(self.updated_at) >= FLEET_STALE_SECS
    }

    fn of(board: &BoardSnapshot, before: Option<&Self>) -> Self {
        let at = board.fetched_at;
        let within = |since: i64, ttl: i64| at.saturating_sub(since) < ttl;
        let kept = before.map_or((0, 0), |old| (old.disk_at, old.counters.disk_free_gb));
        let (disk_at, disk_free_gb) = reported_disk(board)
            .into_iter()
            .chain([kept])
            .filter(|&(since, _)| within(since, DISK_TTL_SECS))
            .max_by_key(|&(since, _)| since)
            .unwrap_or_default();
        let (pushed_at, pushed_alerts) = before
            .map(|old| (old.pushed_at, old.pushed_alerts))
            .filter(|&(since, _)| within(since, PUSHED_ALERTS_TTL_SECS))
            .unwrap_or_default();
        let running = |repo: &str| !repos(board).any(|r| r.name == repo && r.paused);
        let checking = |stage: &IssueStage| *stage == IssueStage::Checking;
        let open = || board.asks.iter().filter(|ask| ask.is_open());
        let counters = FleetCounters {
            open_asks: count(open()),
            active_lanes: count(board.lanes.iter().filter(|lane| lane.is_live())),
            checking: count(board.queue.iter().filter(|q| checking(&q.stage) && running(&q.repo))),
            disk_free_gb,
            alerts: warnings(board).max(pushed_alerts),
        };
        let oldest = open().min_by_key(|ask| ask.created_at);
        let ask = oldest.and_then(|ask| DeepLink::parse(&format!("drover://asks/{}", ask.id)));
        Self {
            version: VERSION,
            counters,
            updated_at: at,
            rows: counters.rows_for(ask),
            disk_at,
            pushed_alerts,
            pushed_at,
        }
    }

    fn ask(&self) -> Option<DeepLink> {
        let links = self.rows.iter().filter_map(|row| DeepLink::parse(&row.url));
        links.into_iter().find(|link| matches!(link, DeepLink::Ask { .. }))
    }

    fn differs(&self, old: &Self) -> bool {
        self.rows != old.rows || self.updated_at.abs_diff(old.updated_at) >= REWRITE_SECS.unsigned_abs()
    }

    fn save(&self, path: &Path) -> Result<(), ClientError> {
        replace_file(path, &serde_json::to_vec(self)?).map_err(|err| cache_io(&err))
    }
}

fn count<T>(items: impl Iterator<Item = T>) -> u64 {
    u64::try_from(items.count()).unwrap_or(u64::MAX)
}

fn repos(board: &BoardSnapshot) -> impl Iterator<Item = &crate::models::RepoStatus> {
    board.status.iter().flat_map(|status| &status.repos)
}

fn warnings(board: &BoardSnapshot) -> u64 {
    let driven = || repos(board).filter(|repo| !repo.paused);
    let limited = |name: &str| {
        let waits = |lane: &crate::models::LaneInfo| lane.state == "rate-limited" && lane.repo.as_deref() == Some(name);
        board.lanes.iter().any(waits)
    };
    count(driven().filter(|repo| repo.recovery_active)) + count(driven().filter(|repo| limited(&repo.name)))
}

fn reported_disk(board: &BoardSnapshot) -> Option<(i64, u64)> {
    let host = board.status.as_ref().and_then(|status| status.host.as_ref());
    if let Some(free) = host.and_then(|host| host.get("disk_free_gb")).and_then(Value::as_u64) {
        return Some((board.fetched_at, free));
    }
    let event = board.events.iter().filter(|event| event.kind == "disk-warning");
    let latest = event.max_by_key(|event| event.ts)?;
    Some((latest.ts, latest.data.get("available_bytes")?.as_u64()? >> 30))
}

#[cfg(test)]
#[path = "glance_tests.rs"]
mod tests;
