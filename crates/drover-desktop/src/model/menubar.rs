use std::time::Duration;

use drover_client::{BoardSnapshot, BoardState, LaneInfo, StatusSnapshot, icons::Icon};
use drover_presentation::overview::{Link, NeedRow, Opens, Overview};
use drover_presentation::pets::Picture;
use drover_presentation::row_pets::{self, RowPet};
use drover_presentation::signal::{self, Signal};

use crate::model::fmt::{Tone, account_left_pct, fleet, fmt_age, provider_lead_account, provider_short, quota_tone};

pub(crate) const POPOVER_WIDTH: f32 = 342.0;
pub(crate) const HEADER_HEIGHT: f32 = 46.0;
pub(crate) const NOTE_HEIGHT: f32 = 24.0;
pub(crate) const NEED_HEIGHT: f32 = 82.0;
pub(crate) const NEED_GAP: f32 = 8.0;
pub(crate) const LABEL_HEIGHT: f32 = 35.0;
pub(crate) const LINE_HEIGHT: f32 = 37.0;
pub(crate) const LIST_PAD: f32 = 3.0;
pub(crate) const QUOTA_HEIGHT: f32 = 27.0;
pub(crate) const QUOTA_PAD: f32 = 11.5;
pub(crate) const FOOTER_HEIGHT: f32 = 58.0;
pub(crate) const MENU_TOP: f32 = 44.0;
pub(crate) const MENU_PAD: f32 = 5.0;
pub(crate) const MENU_LINE: f32 = 32.0;
pub(crate) const MENU_RULE: f32 = 9.0;
pub(crate) const QUOTAS_PER_LINE: usize = 3;

const MAX_NEEDS: usize = 3;
const MAX_LANES: usize = 5;
const SCREEN_MARGIN: f64 = 8.0;
const FOCUS_CLICK_WINDOW: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Refresh,
    More,
    LaunchAtLogin,
    HideDock,
    Quit,
    Open,
}

impl Command {
    pub(crate) const HEADER: [Self; 2] = [Self::Refresh, Self::More];
    pub(crate) const MENU: [Self; 3] = [Self::LaunchAtLogin, Self::HideDock, Self::Quit];
    pub(crate) const FOOTER: Self = Self::Open;

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Refresh => "Refresh",
            Self::More => "More",
            Self::LaunchAtLogin => "Launch at login",
            Self::HideDock => "Hide Dock icon when closed",
            Self::Quit => "Quit Drover",
            Self::Open => "Open Drover",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuKey {
    Next,
    Previous,
    Dismiss,
}

#[must_use]
pub(crate) fn menu_key(key: &str, shift: bool) -> Option<MenuKey> {
    match (key, shift) {
        ("tab", false) | ("down", _) => Some(MenuKey::Next),
        ("tab", true) | ("up", _) => Some(MenuKey::Previous),
        ("escape", _) => Some(MenuKey::Dismiss),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Badge {
    pub needs: usize,
    pub dimmed: bool,
    pub tooltip: String,
}

impl Badge {
    #[must_use]
    pub(crate) fn project(board: &BoardState, fresh: bool, now: i64) -> Self {
        let screen = Overview::new(&board.snapshot);
        let link = Link::new(fresh, board.connection);
        let needs = screen.items.len();
        let lanes = board.live_lanes().len();
        let mut parts = Vec::new();
        if link != Link::Live {
            parts.push(screen.headline(link, now).title);
        }
        if needs > 0 {
            parts.push(format!("{needs} {}", if needs == 1 { "needs you" } else { "need you" }));
        }
        if lanes > 0 {
            parts.push(counted(lanes));
        }
        if parts.is_empty() {
            parts.push(screen.headline(link, now).title);
        }
        Self {
            needs,
            dimmed: link == Link::Offline,
            tooltip: format!("Drover: {}", parts.join(" · ")),
        }
    }

    #[must_use]
    pub(crate) fn title(&self) -> Option<String> {
        match self.needs {
            0 => None,
            n if n > 99 => Some("99+".to_owned()),
            n => Some(n.to_string()),
        }
    }
}

fn counted(lanes: usize) -> String {
    format!("{lanes} lane{}", if lanes == 1 { "" } else { "s" })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Status {
    pub tone: Tone,
    pub spoken: String,
    pub words: Option<String>,
}

impl Status {
    fn new(screen: &Overview, link: Link, now: i64) -> Self {
        if link == Link::Live {
            return Self {
                tone: Tone::Ok,
                spoken: "Live".to_owned(),
                words: None,
            };
        }
        let headline = screen.headline(link, now);
        let words = match headline.detail.trim_start_matches("Last update ") {
            "" => headline.title,
            age => format!("{} · {age}", headline.title),
        };
        Self {
            tone: if link == Link::Offline { Tone::Bad } else { Tone::Muted },
            spoken: words.clone(),
            words: Some(words),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NeedCard {
    pub id: String,
    pub reference: String,
    pub text: String,
    pub age: String,
    pub picture: Picture,
    pub opens: Opens,
}

impl NeedCard {
    fn new(row: NeedRow, now: i64) -> Self {
        Self {
            text: headline_text(&row),
            age: fmt_age(row.since, now),
            id: row.id,
            reference: row.reference,
            picture: row.picture,
            opens: row.opens,
        }
    }

    #[must_use]
    pub(crate) fn ask_id(&self) -> Option<&str> {
        (self.opens == Opens::Requests).then(|| self.id.strip_prefix("ask:").unwrap_or(&self.id))
    }

    #[must_use]
    pub(crate) fn spoken(&self) -> String {
        format!("{}, needs you, {}", self.reference, self.text)
    }
}

fn headline_text(row: &NeedRow) -> String {
    let title = row
        .title
        .trim_start_matches(['#', '>', '*', '-', ' '])
        .trim_end_matches(['*', ' ']);
    let own = title
        .strip_prefix(row.reference.as_str())
        .filter(|rest| rest.starts_with([' ', ':']))
        .map_or(title, |rest| rest.trim_start_matches([' ', ':']));
    let mut letters = own.chars();
    match letters.next() {
        Some(first) if own.len() < title.len() => first.to_uppercase().chain(letters).collect(),
        Some(_) if own != row.reference => own.to_owned(),
        _ => row.state.clone(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LaneLine {
    pub name: String,
    pub reference: String,
    pub title: String,
    pub signal: Signal,
    pub pet: Option<RowPet>,
}

impl LaneLine {
    #[must_use]
    pub(crate) fn spoken(&self) -> String {
        [self.reference.as_str(), &self.title, &self.signal.label]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Quota {
    pub provider: String,
    pub left_pct: u32,
}

impl Quota {
    #[must_use]
    pub(crate) fn low(&self) -> bool {
        quota_tone(self.left_pct) == Tone::Bad
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Popover {
    pub status: Status,
    pub notes: Vec<String>,
    pub needs: Vec<NeedCard>,
    pub more_needs: usize,
    pub lanes_label: Option<String>,
    pub checking: usize,
    pub lanes: Vec<LaneLine>,
    pub more_lanes: usize,
    pub quotas: Vec<Quota>,
}

impl Popover {
    #[must_use]
    pub(crate) fn project(board: &BoardState, fresh: bool, now: i64) -> Self {
        let snapshot = &board.snapshot;
        let screen = Overview::new(snapshot);
        let status = Status::new(&screen, Link::new(fresh, board.connection), now);
        let lanes = board.live_lanes();
        Self {
            status,
            notes: (!screen.unread.is_empty())
                .then(|| format!("Could not read {}", screen.unread.join(", ")))
                .into_iter()
                .collect(),
            more_needs: screen.items.len().saturating_sub(MAX_NEEDS),
            lanes_label: if lanes.is_empty() {
                screen.quiet
            } else {
                Some(counted(lanes.len()))
            },
            needs: screen
                .items
                .into_iter()
                .take(MAX_NEEDS)
                .map(|row| NeedCard::new(row, now))
                .collect(),
            checking: snapshot
                .queue
                .iter()
                .filter(|q| fleet::active_check(snapshot, q, true))
                .count(),
            more_lanes: lanes.len().saturating_sub(MAX_LANES),
            lanes: lanes
                .into_iter()
                .take(MAX_LANES)
                .map(|lane| lane_line(snapshot, lane, fresh))
                .collect(),
            quotas: snapshot.status.as_ref().map_or_default(quota_left),
        }
    }

    pub(crate) fn pictures(&self) -> impl Iterator<Item = &Picture> {
        let lanes = self.lanes.iter().filter_map(|lane| lane.pet.as_ref());
        let needs = self.needs.iter().map(|need| &need.picture);
        needs.chain(lanes.map(|pet| &pet.picture))
    }

    #[must_use]
    pub(crate) fn checks(&self) -> Option<(Icon, Tone, String)> {
        let noun = if self.checking == 1 { "check" } else { "checks" };
        let mark = signal::stage("checking");
        (self.checking > 0).then(|| (mark.icon, mark.tone, format!("{} {noun} running", self.checking)))
    }

    #[must_use]
    pub(crate) fn body_height(&self) -> f32 {
        let list = |lines: usize| match lines {
            0 => 0.0,
            lines => LIST_PAD * 2.0 + LINE_HEIGHT * count(lines),
        };
        let quota_lines = self.quotas.len().div_ceil(QUOTAS_PER_LINE);
        let quota = if quota_lines == 0 {
            0.0
        } else {
            LABEL_HEIGHT + QUOTA_PAD * 2.0 + QUOTA_HEIGHT * count(quota_lines) + QUOTA_PAD * count(quota_lines - 1)
        };
        NOTE_HEIGHT * count(self.notes.len())
            + NEED_HEIGHT * count(self.needs.len())
            + NEED_GAP * count(self.needs.len().saturating_sub(1))
            + NOTE_HEIGHT * count(usize::from(self.more_needs > 0))
            + LABEL_HEIGHT * count(usize::from(self.lanes_label.is_some()))
            + list(self.lanes.len() + usize::from(self.more_lanes > 0))
            + quota
    }

    #[must_use]
    pub(crate) fn height(&self, menu_open: bool) -> f32 {
        let panel = HEADER_HEIGHT + self.body_height() + FOOTER_HEIGHT;
        if menu_open {
            panel.max(MENU_TOP + menu_height() + MENU_PAD * 2.0)
        } else {
            panel
        }
    }
}

#[must_use]
pub(crate) fn menu_height() -> f32 {
    MENU_PAD * 2.0 + MENU_LINE * count(Command::MENU.len()) + MENU_RULE
}

fn count(n: usize) -> f32 {
    f32::from(u16::try_from(n).unwrap_or(u16::MAX))
}

fn lane_line(snapshot: &BoardSnapshot, lane: &LaneInfo, fresh: bool) -> LaneLine {
    let row = fleet::lane_row(snapshot, lane, fresh);
    LaneLine {
        name: lane.name.clone(),
        pet: row_pets::lane(snapshot, lane, &row),
        title: if row.title == row.reference {
            String::new()
        } else {
            row.title
        },
        reference: row.reference,
        signal: row.signal,
    }
}

fn quota_left(status: &StatusSnapshot) -> Vec<Quota> {
    status
        .accounts
        .iter()
        .filter_map(|group| {
            Some(Quota {
                provider: provider_short(&group.provider).trim_end_matches("-acp").to_owned(),
                left_pct: account_left_pct(provider_lead_account(group)?)?,
            })
        })
        .collect()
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
