use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::board::{RankedQueueEntry, epic_progress, epic_progress_label, partition_queue_sections};
use super::bundles::{self, Bundle};
use super::{Tone, epic_of, fleet::Edge, queue_key, repos::RepoView, to_u64};
use drover_protocol::BoardSnapshot;

/// The headings a queue row sits under, besides its section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Nest {
    pub epic: bool,
    pub bundle: bool,
}

/// What the grouping rules need to know about one visible queue row. `epic` is `None` unless epics are grouped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    pub in_progress: bool,
    pub epic: Option<String>,
    pub bundle: Option<String>,
}

/// One line of the grouped queue. `Row` points back at its [`Slot`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placed {
    Section { title: &'static str, count: usize },
    Epic { slug: String, visible: usize, folded: bool },
    Bundle { key: String, shown: usize, indented: bool },
    Row { index: usize, nest: Nest },
}

struct Unit<'a> {
    in_progress: bool,
    epic: Option<&'a str>,
    bundle: Option<&'a str>,
    rows: Vec<usize>,
}
impl Unit<'_> {
    fn place(&self, epic: bool) -> impl Iterator<Item = Placed> {
        let heading = self.bundle.map(|key| Placed::Bundle {
            key: key.to_owned(),
            shown: self.rows.len(),
            indented: epic,
        });
        let nest = Nest {
            epic,
            bundle: self.bundle.is_some(),
        };
        let rows = self.rows.iter().map(move |index| Placed::Row { index: *index, nest });
        heading.into_iter().chain(rows)
    }
}

fn units(slots: &[Slot]) -> Vec<Unit<'_>> {
    let mut units: Vec<Unit<'_>> = Vec::new();
    let mut homes = HashMap::new();
    for (index, slot) in slots.iter().enumerate() {
        let (epic, bundle) = (slot.epic.as_deref(), slot.bundle.as_deref());
        let home = bundle.map(|key| *homes.entry(key).or_insert(units.len()));
        if let Some(unit) = home.and_then(|at| units.get_mut(at)) {
            unit.epic = unit.epic.filter(|slug| epic == Some(*slug));
            unit.rows.push(index);
        } else {
            units.push(Unit {
                in_progress: slot.in_progress,
                epic,
                bundle,
                rows: vec![index],
            });
        }
    }
    units
}

/// Groups visible rows, which must list work in progress first, and keeps each bundle whole at its first row.
pub fn arrange(slots: &[Slot], folded: impl Fn(&str) -> bool) -> Vec<Placed> {
    let units = units(slots);
    let mut lines = Vec::new();
    for (title, current) in [("In progress", true), ("Queued", false)] {
        let section: Vec<_> = units.iter().filter(|unit| unit.in_progress == current).collect();
        let count = section.iter().map(|unit| unit.rows.len()).sum();
        if count == 0 {
            continue;
        }
        lines.push(Placed::Section { title, count });
        let mut opened = HashSet::new();
        for unit in &section {
            let Some(slug) = unit.epic else {
                lines.extend(unit.place(false));
                continue;
            };
            if !opened.insert(slug) {
                continue;
            }
            let members = section.iter().filter(|other| other.epic == Some(slug));
            let folded = folded(slug);
            lines.push(Placed::Epic {
                slug: slug.to_owned(),
                visible: members.clone().map(|other| other.rows.len()).sum(),
                folded,
            });
            if !folded {
                lines.extend(members.flat_map(|other| other.place(true)));
            }
        }
    }
    lines
}

/// A heading or collapsed epic consumes vertical space but cannot be an endpoint.
pub enum QueueLine<'a> {
    Section(&'static str, usize),
    Epic {
        slug: String,
        progress: String,
        folded: bool,
    },
    Bundle {
        bundle: Bundle,
        shown: u64,
        indented: bool,
    },
    Issue(RankedQueueEntry<'a>, Nest),
}
impl QueueLine<'_> {
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Issue(item, _) => queue_key(&item.entry.repo, item.entry.issue),
            _ => String::new(),
        }
    }
}

pub fn lines<'a>(
    board: &'a BoardSnapshot,
    view: &RepoView,
    query: &str,
    only_queued: bool,
    group: bool,
    folded: impl Fn(&str) -> bool,
) -> Vec<QueueLine<'a>> {
    let labels = board
        .issues
        .iter()
        .map(|i| (queue_key(&i.repo, i.number), i.labels.as_slice()))
        .collect::<HashMap<_, _>>();
    let (active, queued) = partition_queue_sections(&board.queue, &labels, view, query);
    let progress = if group {
        epic_progress(&board.issues, &board.closed_epic_issues, &board.queue)
    } else {
        HashMap::new()
    };
    let active = if only_queued { Vec::new() } else { active };
    let mut found = HashMap::new();
    let (slots, items): (Vec<_>, Vec<_>) = [(true, active), (false, queued)]
        .into_iter()
        .flat_map(|(in_progress, items)| items.into_iter().map(move |item| (in_progress, item)))
        .map(|(in_progress, item)| {
            let own = labels.get(&queue_key(&item.entry.repo, item.entry.issue));
            let epic = own.filter(|_| group).and_then(|labels| epic_of(labels));
            let bundle = bundles::bundle(board, item.entry);
            let slot = Slot {
                in_progress,
                epic: epic.map(str::to_owned),
                bundle: bundle.as_ref().map(|b| b.key.clone()),
            };
            found.extend(bundle.map(|b| (b.key.clone(), b)));
            (slot, item)
        })
        .unzip();
    let line = |placed| match placed {
        Placed::Section { title, count } => Some(QueueLine::Section(title, count)),
        Placed::Epic { slug, visible, folded } => Some(QueueLine::Epic {
            progress: epic_progress_label(&progress, &slug, visible),
            slug,
            folded,
        }),
        Placed::Bundle { key, shown, indented } => found.get(&key).map(|bundle| QueueLine::Bundle {
            bundle: bundle.clone(),
            shown: to_u64(shown),
            indented,
        }),
        Placed::Row { index, nest } => items.get(index).map(|item| QueueLine::Issue(item.clone(), nest)),
    };
    arrange(&slots, folded).into_iter().filter_map(line).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stroke {
    Through,
    Up,
    Down,
    Fork,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Track {
    pub x: u16,
    pub stroke: Stroke,
    pub tone: Tone,
    pub dim: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RailRow {
    pub width: u16,
    pub tracks: Vec<Track>,
    pub blocked: bool,
    pub focused: bool,
    node: bool,
}
impl RailRow {
    #[must_use]
    pub fn has_node(&self) -> bool {
        self.node
    }
}

struct Span {
    first: usize,
    last: usize,
    source: usize,
    targets: BTreeSet<usize>,
}
impl Span {
    fn connects(&self, i: usize) -> bool {
        i == self.source || self.targets.contains(&i)
    }

    fn mark_nodes(&self, rows: &mut [RailRow]) {
        if let Some(row) = rows.get_mut(self.source) {
            row.node = true;
        }
        for target in &self.targets {
            if let Some(row) = rows.get_mut(*target) {
                row.node = true;
                row.blocked = true;
            }
        }
    }

    fn draw(&self, rows: &mut [RailRow], column: u16, x: u16, focus: Option<usize>) {
        let tone = match column % 4 {
            0 => Tone::Cyan,
            1 => Tone::Purple,
            2 => Tone::Warn,
            _ => Tone::Accent,
        };
        let focused = focus.filter(|i| self.connects(*i));
        for (i, row) in rows.iter_mut().enumerate().take(self.last + 1).skip(self.first) {
            let stroke = if i == self.first {
                Stroke::Down
            } else if i == self.last {
                Stroke::Up
            } else if self.connects(i) {
                Stroke::Fork
            } else {
                Stroke::Through
            };
            let dim = focus.is_some()
                && focused.is_none_or(|n| n != self.source && !(n.min(self.source)..=n.max(self.source)).contains(&i));
            row.tracks.push(Track { x, stroke, tone, dim });
        }
    }
}

fn spans(keys: &[String], edges: &[Edge]) -> Vec<Span> {
    let mut index = HashMap::new();
    for (i, key) in keys.iter().enumerate().filter(|(_, k)| !k.is_empty()) {
        index.entry(key).or_insert(i);
    }
    let mut by_source = BTreeMap::<usize, BTreeSet<usize>>::new();
    for edge in edges {
        let lookup = |n| index.get(&queue_key(&edge.repo, n)).copied();
        if let (Some(from), Some(to)) = (lookup(edge.prerequisite), lookup(edge.dependent))
            && from != to
        {
            by_source.entry(from).or_default().insert(to);
        }
    }
    let mut spans = by_source
        .into_iter()
        .filter_map(|(source, targets)| {
            Some(Span {
                first: source.min(*targets.first()?),
                last: source.max(*targets.last()?),
                source,
                targets,
            })
        })
        .collect::<Vec<_>>();
    spans.sort_unstable_by_key(|s| (s.first, s.last, s.source));
    spans
}

fn assign(runs: &[Span], capacity: usize) -> (Vec<usize>, usize) {
    let mut ends = Vec::new();
    let mut slots = Vec::with_capacity(runs.len());
    for span in runs {
        let column = ends.iter().position(|end| *end <= span.first).unwrap_or(ends.len());
        if let Some(end) = ends.get_mut(column) {
            *end = span.last;
        } else if column < capacity {
            ends.push(span.last);
        }
        slots.push(column);
    }
    (slots, ends.len())
}

/// Compress dense graphs within the gutter. Keep overflow nodes selectable and prioritize their edges on focus.
#[must_use]
pub fn layout(keys: &[String], edges: &[Edge], focus: Option<&str>, compact: bool) -> Vec<RailRow> {
    let mut rows = vec![RailRow::default(); keys.len()];
    if edges.is_empty() {
        return rows;
    }
    let mut runs = spans(keys, edges);
    if runs.is_empty() {
        return rows;
    }
    let focus = focus
        .and_then(|key| keys.iter().position(|k| k == key))
        .filter(|i| runs.iter().any(|s| s.connects(*i)));
    let (space, gap): (u16, u16) = if compact { (35, 7) } else { (120, 10) };
    let capacity = usize::from(1 + (space - gap) / 2);
    let (mut slots, mut count) = assign(&runs, capacity);
    if let Some(index) = focus
        && runs
            .iter()
            .zip(&slots)
            .any(|(s, col)| *col == capacity && s.connects(index))
    {
        runs.sort_by_key(|span| !span.connects(index));
        (slots, count) = assign(&runs, capacity);
    }
    let columns = u16::try_from(count).unwrap_or(space);
    let span_width = (columns * gap).min(space);
    for (span, slot) in runs.iter().zip(slots) {
        span.mark_nodes(&mut rows);
        if slot < capacity {
            let column = u16::try_from(slot).unwrap_or_default();
            let x = 7 + gap + column * (span_width - gap) / (columns - 1).max(1);
            span.draw(&mut rows, column, x, focus);
        }
    }
    for (idx, row) in rows.iter_mut().enumerate() {
        row.width = (15 + span_width).max(36);
        row.focused = focus == Some(idx);
    }
    rows
}
