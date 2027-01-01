use drover_protocol::icons::Icon;
use drover_protocol::{BoardSnapshot, BoardState, ConnectionState, LaneInfo, NeedItem, NeedKind};

use super::fleet::{self, LaneRow};
use super::pets::{self, Act, Picture};
use super::work;
use super::{filled, fmt_age, queue_key, to_u64};

const MOST_CELLS: usize = 24;
const WHOLE_FLEET: &str = "*";
const APPROVAL: &str = "approval:";
const LIFTS: [i32; 4] = [0, -8, 4, -4];

/// Whether `board` is live and its last read worked. Each client also checks that the read is under [`fleet::STALE_SECONDS`] old.
#[must_use]
pub fn is_up_to_date(board: &BoardState) -> bool {
    board.connection == ConnectionState::Live && !board.stale && board.last_error.is_none()
}

/// Where the numbers on the screen come from. Only `Live` may say that all is good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Live,
    Stale,
    Offline,
}

impl Link {
    #[must_use]
    pub const fn new(fresh: bool, connection: ConnectionState) -> Self {
        match connection {
            _ if fresh => Self::Live,
            ConnectionState::Offline | ConnectionState::Disconnected => Self::Offline,
            _ => Self::Stale,
        }
    }
}

/// One working lane, shown as the pet of its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanePet {
    pub lane: String,
    pub spoken: String,
    pub picture: Picture,
    pub act: Act,
    pub needs: bool,
    /// Whether the pet moves while the board is live.
    pub moving: bool,
    /// Added to the clock so that pets do not move in step.
    pub offset_ms: u64,
    /// Points below the ground line of its row, so that a row is not ruler-straight.
    pub lift: i32,
}

/// What a tap on a row opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opens {
    Requests,
    Lane { name: String },
    Issue { repo: String, issue: u64 },
    Nothing,
}

/// One thing that needs the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedRow {
    pub id: String,
    pub reference: String,
    pub title: String,
    pub state: String,
    pub pr: Option<u64>,
    pub since: i64,
    pub picture: Picture,
    pub opens: Opens,
}

/// The Fleet screen without its headline, which also depends on the clock.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
    pub loaded: bool,
    pub fetched_at: i64,
    pub lanes: Vec<LanePet>,
    /// Working lanes without a pet of their own.
    pub more: u64,
    pub columns: u32,
    pub pet_size: u32,
    pub row_height: u32,
    /// Stands in for the pets when no lane works.
    pub quiet: Option<String>,
    pub items: Vec<NeedRow>,
    /// Sources that could not be read, so something may be missing from `items`.
    pub unread: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Headline {
    pub title: String,
    pub detail: String,
}

fn points_at(item: &NeedItem, lane: &LaneInfo) -> bool {
    let named = |prefix| item.id.strip_prefix(prefix) == Some(&lane.name);
    match item.kind {
        NeedKind::StuckLane => named("stuck-lane:"),
        NeedKind::Mirror => false,
        NeedKind::Ask | NeedKind::Other => {
            named(APPROVAL)
                || item.issue.is_some() && item.issue == lane.issue && lane.repo.as_deref() == Some(&item.repo)
        }
    }
}

fn open_questions(s: &BoardSnapshot) -> Vec<NeedItem> {
    let loud = s
        .asks
        .iter()
        .filter(|ask| ask.is_open() && !fleet::repo_paused(s, &ask.repo));
    loud.map(|ask| NeedItem {
        id: format!("ask:{}", ask.id),
        kind: NeedKind::Ask,
        repo: ask.repo.clone(),
        issue: ask.issue,
        title: ask
            .question
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_owned(),
        since: ask.created_at,
        ..NeedItem::default()
    })
    .collect()
}

fn needs(s: &BoardSnapshot, live: &[&LaneInfo]) -> Vec<NeedItem> {
    let mut items = s
        .needs_you
        .as_ref()
        .map_or_else(|| open_questions(s), |needs| needs.items.clone());
    for lane in live.iter().filter(|lane| lane.state == "waiting-approval") {
        let paused = lane.repo.as_deref().is_some_and(|repo| fleet::repo_paused(s, repo));
        if !paused && !items.iter().any(|item| points_at(item, lane)) {
            items.push(NeedItem {
                id: format!("{APPROVAL}{}", lane.name),
                kind: NeedKind::Other,
                repo: lane.repo.clone().unwrap_or_default(),
                issue: lane.issue,
                pr: lane.pr_number,
                title: "Waits for your approval".into(),
                since: lane.since.unwrap_or_default(),
                agent: pets::agent(lane).map(str::to_owned),
            });
        }
    }
    items
}

fn need_row(s: &BoardSnapshot, live: &[&LaneInfo], item: NeedItem) -> NeedRow {
    let lane = live.iter().find(|lane| points_at(&item, lane));
    let issue = item.issue.filter(|_| item.repo != WHOLE_FLEET);
    let agent = item
        .agent
        .as_deref()
        .or_else(|| lane.and_then(|lane| pets::agent(lane)));
    NeedRow {
        reference: match issue {
            Some(issue) => queue_key(&item.repo, issue),
            None if item.repo == WHOLE_FLEET => super::repos::ALL_REPOS.to_owned(),
            None => item.repo.clone(),
        },
        state: match item.kind {
            NeedKind::StuckLane => "Stuck",
            NeedKind::Mirror => "Mirror failing",
            _ => "Needs you",
        }
        .to_owned(),
        pr: item.pr.or_else(|| fleet::issue_pr(s, &item.repo, issue?)),
        since: item.since,
        picture: pets::picture(s, agent),
        opens: match (item.kind, lane, issue) {
            (NeedKind::Ask, ..) => Opens::Requests,
            (_, Some(lane), _) => Opens::Lane {
                name: lane.name.clone(),
            },
            (_, _, Some(issue)) => Opens::Issue {
                repo: item.repo.clone(),
                issue,
            },
            _ => Opens::Nothing,
        },
        title: filled(Some(&item.title))
            .map(str::to_owned)
            .or_else(|| Some(fleet::issue_title(s, &item.repo, issue?)))
            .unwrap_or_default(),
        id: item.id,
    }
}

fn act(row: &LaneRow, needs: bool) -> Act {
    match row.phase.icon {
        _ if needs => Act::Waiting,
        icon if [work::phase("review").icon, work::phase("checking").icon].contains(&icon) => Act::Reviewing,
        _ => Act::Working,
    }
}

fn spoken(row: &LaneRow, act: Act) -> String {
    let doing = match act {
        Act::Waiting => "needs you",
        Act::Working if row.moving => "working",
        Act::Reviewing if row.moving => "in review",
        _ => &row.state,
    };
    let said = [row.reference.as_str(), &row.title, doing];
    said.into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

fn lane_pet(s: &BoardSnapshot, lane: &LaneInfo, needs: bool, place: (usize, usize)) -> LanePet {
    let row = fleet::lane_row(s, lane, true);
    let act = act(&row, needs);
    let (column, below) = place;
    LanePet {
        lane: lane.name.clone(),
        spoken: spoken(&row, act),
        picture: pets::picture(s, pets::agent(lane)),
        act,
        needs,
        moving: needs || row.moving,
        offset_ms: to_u64(column) * 1300 + to_u64(below) * 2100,
        lift: LIFTS.get((column + below) % LIFTS.len()).copied().unwrap_or_default(),
    }
}

/// The stage of a lane for a widget, also while the lane needs the owner.
#[must_use]
pub fn stage_icon(s: &BoardSnapshot, lane: &str) -> Option<Icon> {
    let lane = s.lanes.iter().find(|live| live.name == lane)?;
    let row = fleet::lane_row(s, lane, true);
    Some(match row.signal.icon {
        Icon::Alert => row.phase.icon,
        icon => icon,
    })
}

const fn grid(cells: usize) -> (usize, [u32; 3]) {
    match cells {
        0..=8 => (4, [4, 68, 104]),
        9..=15 => (5, [5, 54, 84]),
        _ => (6, [6, 42, 68]),
    }
}

fn shown<'a>(live: &[&'a LaneInfo], calls: impl Fn(&LaneInfo) -> bool) -> Vec<(&'a LaneInfo, bool)> {
    let room = if live.len() > MOST_CELLS {
        MOST_CELLS - 1
    } else {
        MOST_CELLS
    };
    let marked = || live.iter().map(|lane| (*lane, calls(lane)));
    let calling = marked().filter(|(_, needs)| *needs).count().min(room);
    let (mut loud, mut calm) = (calling, room - calling);
    marked()
        .filter(|(_, needs)| {
            let left = if *needs { &mut loud } else { &mut calm };
            let fits = *left > 0;
            *left = left.saturating_sub(1);
            fits
        })
        .collect()
}

fn unread(s: &BoardSnapshot) -> Vec<String> {
    if s.needs_you_error.is_some() {
        return vec!["what needs you".into()];
    }
    let Some(needs) = &s.needs_you else { return Vec::new() };
    let mut names: Vec<String> = Vec::new();
    for gap in &needs.unreadable {
        let name = match gap.source.as_str() {
            "asks" => "questions",
            "" => "a source",
            other => other,
        };
        if !names.iter().any(|known| known == name) {
            names.push(name.to_owned());
        }
    }
    if names.is_empty() && !needs.ok && needs.items.is_empty() {
        names.push("everything".into());
    }
    names
}

impl Overview {
    /// Every picture the screen shows, with repeats.
    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        let lanes = self.lanes.iter().map(|pet| &pet.picture);
        lanes.chain(self.items.iter().map(|item| &item.picture))
    }

    #[must_use]
    pub fn new(s: &BoardSnapshot) -> Self {
        let live: Vec<_> = s.lanes.iter().filter(|lane| lane.is_live()).collect();
        let items = needs(s, &live);
        let pets = shown(&live, |lane| items.iter().any(|item| points_at(item, lane)));
        let more = live.len() - pets.len();
        let (width, [columns, pet_size, row_height]) = grid(pets.len() + usize::from(more > 0));
        let loaded = s.fetched_at != 0 || s.status.is_some();
        Self {
            loaded,
            fetched_at: s.fetched_at,
            lanes: pets
                .into_iter()
                .enumerate()
                .map(|(i, (lane, needs))| lane_pet(s, lane, needs, (i % width, i / width)))
                .collect(),
            more: to_u64(more),
            columns,
            pet_size,
            row_height,
            quiet: (loaded && live.is_empty()).then(|| "No lanes working".to_owned()),
            items: items.into_iter().map(|item| need_row(s, &live, item)).collect(),
            unread: unread(s),
        }
    }

    /// "All good" needs a live board, nothing waiting and every source read.
    #[must_use]
    pub fn headline(&self, link: Link, now: i64) -> Headline {
        let age = match fmt_age(self.fetched_at, now) {
            age if age.is_empty() => age,
            age if age == "just now" => format!("Last update {age}"),
            age => format!("Last update {age} ago"),
        };
        let gap = (!self.unread.is_empty()).then(|| format!("Could not read {}", self.unread.join(", ")));
        let working = match to_u64(self.lanes.len()) + self.more {
            0 => String::new(),
            1 => "1 lane working".to_owned(),
            n => format!("{n} lanes working"),
        };
        let things = match self.items.len() {
            0 => None,
            1 => Some("1 thing".to_owned()),
            n => Some(format!("{n} things")),
        };
        let (title, detail) = match (link, things, gap) {
            (Link::Offline, ..) => ("Offline", age),
            _ if !self.loaded => ("Loading", String::new()),
            (Link::Stale, ..) => ("Out of date", age),
            (Link::Live, Some(count), Some(gap)) => ("Needs a look", format!("{count} · {gap}")),
            (Link::Live, Some(count), None) => ("Needs a look", count),
            (Link::Live, None, Some(gap)) => ("Check incomplete", gap),
            (Link::Live, None, None) => ("All good", working),
        };
        Headline {
            title: title.to_owned(),
            detail,
        }
    }
}

#[cfg(test)]
#[path = "overview_tests.rs"]
mod tests;
