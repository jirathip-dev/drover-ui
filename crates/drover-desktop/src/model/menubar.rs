use std::time::Duration;

use drover_client::{AskRecord, BoardState, ConnectionState, EventRecord, StatusSnapshot};

use crate::model::fmt::{
    Tone, account_left_pct, fleet, fmt_age, parse_host_health, provider_lead_account, provider_short, quota_tone,
};

pub(crate) const POPOVER_WIDTH: f32 = 340.0;
pub(crate) const HEADER_HEIGHT: f32 = 44.0;
pub(crate) const ALERT_HEIGHT: f32 = 24.0;
pub(crate) const STATS_HEIGHT: f32 = 58.0;
pub(crate) const QUOTA_HEIGHT: f32 = 24.0;
pub(crate) const HEADING_HEIGHT: f32 = 26.0;
pub(crate) const ASK_HEIGHT: f32 = 48.0;
pub(crate) const LINE_HEIGHT: f32 = 30.0;
pub(crate) const ACTIONS: u16 = 5;

const QUOTAS_PER_LINE: usize = 3;
const MAX_ASKS: usize = 3;
const MAX_LANES: usize = 5;
const SCREEN_MARGIN: f64 = 8.0;
const FOCUS_CLICK_WINDOW: Duration = Duration::from_millis(250);
const DISK_PASS_SECS: i64 = 60;
const BYTES_PER_GB: u64 = 1_000_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiskReading {
    Unknown,
    Healthy,
    Low { free_bytes: u64, used_pct: u64 },
}

#[must_use]
pub(crate) fn disk_reading(events: &[EventRecord]) -> DiskReading {
    let latest = |kind: &str| events.iter().filter(|ev| ev.kind == kind).max_by_key(|ev| ev.seq);
    let pass = latest("housekeep");
    if let Some(warning) = latest("disk-warning") {
        if pass.is_some_and(|p| p.ts > warning.ts.saturating_add(DISK_PASS_SECS)) {
            return DiskReading::Healthy;
        }
        let field = |key: &str| warning.data.get(key).and_then(serde_json::Value::as_u64);
        return match (field("available_bytes"), field("used_pct")) {
            (Some(free_bytes), Some(used_pct)) => DiskReading::Low { free_bytes, used_pct },
            _ => DiskReading::Unknown,
        };
    }
    match pass {
        Some(p) if events.iter().any(|ev| ev.seq < p.seq) => DiskReading::Healthy,
        _ => DiskReading::Unknown,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BadgeLevel {
    Offline,
    Alert,
    Asks,
    Lanes,
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Badge {
    pub level: BadgeLevel,
    pub asks: usize,
    pub tooltip: String,
}

impl Badge {
    #[must_use]
    pub(crate) fn project(board: &BoardState, fresh: bool) -> Self {
        let asks = board.open_asks().len();
        let lanes = board.live_lanes().len();
        let alerts = health_alerts(board, fresh);
        let offline = is_offline(board);
        let level = if offline {
            BadgeLevel::Offline
        } else if !alerts.is_empty() {
            BadgeLevel::Alert
        } else if asks > 0 {
            BadgeLevel::Asks
        } else if lanes > 0 {
            BadgeLevel::Lanes
        } else {
            BadgeLevel::Idle
        };
        let mut parts = if offline { vec!["Offline".to_owned()] } else { alerts };
        if asks > 0 {
            parts.push(counted(asks, "open ask"));
        }
        if lanes > 0 {
            parts.push(counted(lanes, "active lane"));
        }
        if parts.is_empty() {
            parts.push("Idle".to_owned());
        }
        Self {
            level,
            asks,
            tooltip: format!("Drover: {}", parts.join(" · ")),
        }
    }

    #[must_use]
    pub(crate) fn title(&self) -> Option<String> {
        let count = match self.asks {
            0 => String::new(),
            n if n > 99 => "99+".to_owned(),
            n => n.to_string(),
        };
        match self.level {
            BadgeLevel::Offline => Some("×".to_owned()),
            BadgeLevel::Alert => Some(format!("! {count}").trim_end().to_owned()),
            BadgeLevel::Asks => Some(count),
            BadgeLevel::Lanes | BadgeLevel::Idle => None,
        }
    }

    #[must_use]
    pub(crate) fn dimmed(&self) -> bool {
        self.level == BadgeLevel::Offline
    }
}

fn counted(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

const fn is_offline(board: &BoardState) -> bool {
    matches!(
        board.connection,
        ConnectionState::Offline | ConnectionState::Disconnected
    )
}

#[must_use]
pub(crate) fn health_alerts(board: &BoardState, fresh: bool) -> Vec<String> {
    let mut alerts = Vec::new();
    if let DiskReading::Low { free_bytes, used_pct } = disk_reading(&board.snapshot.events) {
        alerts.push(format!("Disk {used_pct}% full, {} free", fmt_gb(free_bytes)));
    }
    let status = board.snapshot.status.as_ref();
    let backup = status
        .and_then(|st| parse_host_health(st.host.as_ref(), st.backup.as_ref()))
        .and_then(|host| host.backup);
    if let Some(backup) = backup.filter(|b| b.tone == Tone::Bad) {
        alerts.push(format!("Backup {}", backup.state).trim_end().to_owned());
    }
    match board.connection {
        ConnectionState::Reconnecting => alerts.push("Reconnecting".to_owned()),
        ConnectionState::Live if !fresh && board.snapshot.fetched_at > 0 => {
            alerts.push("Fleet data is out of date".to_owned());
        }
        _ => {}
    }
    alerts
}

#[must_use]
pub(crate) fn fmt_gb(bytes: u64) -> String {
    format!("{} GB", bytes / BYTES_PER_GB)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stat {
    pub label: String,
    pub value: String,
    pub tone: Tone,
}

impl Stat {
    fn count(label: &str, n: usize, tone: Tone) -> Self {
        Self {
            label: label.to_owned(),
            value: n.to_string(),
            tone: if n == 0 { Tone::Muted } else { tone },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AskLine {
    pub id: String,
    pub target: String,
    pub question: String,
    pub age: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaneLine {
    pub name: String,
    pub title: String,
    pub state: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Popover {
    pub status: (String, Tone),
    pub alerts: Vec<String>,
    pub stats: Vec<Stat>,
    pub quotas: Vec<Stat>,
    pub asks: Vec<AskLine>,
    pub more_asks: usize,
    pub lanes: Vec<LaneLine>,
    pub more_lanes: usize,
}

impl Popover {
    #[must_use]
    pub(crate) fn project(board: &BoardState, fresh: bool, now: i64) -> Self {
        let snapshot = &board.snapshot;
        let asks = board.open_asks();
        let lanes = board.live_lanes();
        let checking = snapshot
            .queue
            .iter()
            .filter(|q| fleet::active_check(snapshot, q, true))
            .count();
        let disk = match disk_reading(&snapshot.events) {
            DiskReading::Low { free_bytes, .. } => (fmt_gb(free_bytes), Tone::Warn),
            DiskReading::Healthy => ("OK".to_owned(), Tone::Ok),
            DiskReading::Unknown => ("—".to_owned(), Tone::Muted),
        };
        Self {
            status: connection_status(board),
            alerts: health_alerts(board, fresh),
            stats: vec![
                Stat::count("Active lanes", lanes.len(), Tone::Ok),
                Stat::count("Checking", checking, Tone::Purple),
                Stat::count("Open asks", asks.len(), Tone::Warn),
                Stat {
                    label: "Free disk".to_owned(),
                    value: disk.0,
                    tone: disk.1,
                },
            ],
            quotas: snapshot.status.as_ref().map_or_default(quota_headroom),
            more_asks: asks.len().saturating_sub(MAX_ASKS),
            asks: asks.into_iter().take(MAX_ASKS).map(|ask| ask_line(ask, now)).collect(),
            more_lanes: lanes.len().saturating_sub(MAX_LANES),
            lanes: lanes
                .into_iter()
                .take(MAX_LANES)
                .map(|lane| {
                    let row = fleet::lane_row(snapshot, lane, fresh);
                    let title = if row.reference.is_empty() || row.reference == row.title {
                        row.title
                    } else {
                        format!("{}  {}", row.reference, row.title)
                    };
                    LaneLine {
                        name: lane.name.clone(),
                        title,
                        state: row.state,
                        tone: row.tone,
                    }
                })
                .collect(),
        }
    }

    #[must_use]
    pub(crate) fn quota_lines(&self) -> usize {
        self.quotas.len().div_ceil(QUOTAS_PER_LINE)
    }

    #[must_use]
    pub(crate) fn height(&self) -> f32 {
        let list = |rows: usize, more: usize, height: f32| {
            HEADING_HEIGHT
                + if rows == 0 {
                    LINE_HEIGHT
                } else {
                    height * count(rows) + LINE_HEIGHT * count(usize::from(more > 0))
                }
        };
        HEADER_HEIGHT
            + ALERT_HEIGHT * count(self.alerts.len())
            + STATS_HEIGHT
            + HEADING_HEIGHT * count(self.quota_lines().min(1))
            + QUOTA_HEIGHT * count(self.quota_lines())
            + list(self.asks.len(), self.more_asks, ASK_HEIGHT)
            + list(self.lanes.len(), self.more_lanes, LINE_HEIGHT)
            + HEADING_HEIGHT / 2.0
            + LINE_HEIGHT * f32::from(ACTIONS)
    }
}

fn count(n: usize) -> f32 {
    f32::from(u16::try_from(n).unwrap_or(u16::MAX))
}

fn connection_status(board: &BoardState) -> (String, Tone) {
    let (label, tone) = match board.connection {
        ConnectionState::Live => ("Live", Tone::Ok),
        ConnectionState::Connecting => ("Connecting", Tone::Warn),
        ConnectionState::Reconnecting => ("Reconnecting", Tone::Warn),
        ConnectionState::Offline | ConnectionState::Disconnected if board.snapshot.fetched_at > 0 => {
            ("Offline, last known state", Tone::Bad)
        }
        ConnectionState::Offline | ConnectionState::Disconnected => ("Offline", Tone::Bad),
    };
    (label.to_owned(), tone)
}

fn quota_headroom(status: &StatusSnapshot) -> Vec<Stat> {
    status
        .accounts
        .iter()
        .filter_map(|group| {
            let left = account_left_pct(provider_lead_account(group)?)?;
            Some(Stat {
                label: provider_short(&group.provider).trim_end_matches("-acp").to_owned(),
                value: format!("{left}%"),
                tone: quota_tone(left),
            })
        })
        .collect()
}

fn ask_line(ask: &AskRecord, now: i64) -> AskLine {
    let question = ask
        .question
        .lines()
        .map(|line| {
            line.trim_start_matches(['#', '>', '*', '-', ' '])
                .trim_end_matches(['*', ' '])
        })
        .find(|line| !line.is_empty())
        .unwrap_or("Open request");
    AskLine {
        id: ask.id.clone(),
        target: ask
            .issue
            .map_or_else(|| ask.repo.clone(), |n| format!("{}#{n}", ask.repo)),
        question: question.to_owned(),
        age: fmt_age(ask.created_at, now),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ToggleAction {
    Open,
    Close,
    Ignore,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PopoverToggle {
    open: bool,
    focus_lost_at: Option<Duration>,
}

impl PopoverToggle {
    pub(crate) fn click(&mut self, now: Duration) -> ToggleAction {
        let just_dismissed = self
            .focus_lost_at
            .take()
            .is_some_and(|at| now.saturating_sub(at) < FOCUS_CLICK_WINDOW);
        if self.open {
            self.open = false;
            ToggleAction::Close
        } else if just_dismissed {
            ToggleAction::Ignore
        } else {
            self.open = true;
            ToggleAction::Open
        }
    }

    pub(crate) fn focus_lost(&mut self, now: Duration) {
        if self.open {
            self.open = false;
            self.focus_lost_at = Some(now);
        }
    }

    pub(crate) const fn closed(&mut self) {
        self.open = false;
    }

    #[must_use]
    pub(crate) const fn is_open(self) -> bool {
        self.open
    }
}

#[must_use]
pub(crate) const fn quits_after_close(open_windows: usize, menu_bar: bool) -> bool {
    open_windows == 0 && !menu_bar
}

#[must_use]
pub(crate) const fn dock_hidden(hide_when_closed: bool, main_open: bool, menu_bar: bool) -> bool {
    hide_when_closed && !main_open && menu_bar
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Anchor {
    pub center_x: f64,
    pub bottom_y: f64,
    pub screen_left: f64,
    pub screen_right: f64,
    pub screen_bottom: f64,
}

impl Anchor {
    #[must_use]
    pub(crate) fn popover_origin(&self) -> (f64, f64) {
        let width = f64::from(POPOVER_WIDTH);
        let rightmost = self.screen_right - width - SCREEN_MARGIN;
        let x = (self.center_x - width / 2.0)
            .min(rightmost)
            .max(self.screen_left + SCREEN_MARGIN);
        (x, self.bottom_y + SCREEN_MARGIN / 2.0)
    }

    #[must_use]
    pub(crate) fn max_height(&self) -> f64 {
        let room = self.screen_bottom - self.popover_origin().1 - SCREEN_MARGIN;
        room.max(f64::from(HEADER_HEIGHT))
    }
}

#[must_use]
pub(crate) fn template_rgba(pixels: &[u8], dimmed: bool) -> Vec<u8> {
    pixels
        .iter()
        .skip(3)
        .step_by(4)
        .flat_map(|&alpha| [0, 0, 0, if dimmed { alpha / 2 } else { alpha }])
        .collect()
}
