use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::board::{
    QueueSegment, RankedQueueEntry, epic_progress, epic_progress_label, group_queue_segments, partition_queue_sections,
};
use super::{Tone, fleet::Edge, queue_key, repos::RepoView};
use drover_protocol::BoardSnapshot;

/// A section or collapsed epic consumes vertical space but cannot be an endpoint.
pub enum QueueLine<'a> {
    Section(&'static str, usize),
    Epic {
        slug: String,
        progress: String,
        folded: bool,
    },
    Issue(RankedQueueEntry<'a>, bool),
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
    let mut lines = Vec::new();
    for (title, items) in [("In progress", active), ("Queued", queued)] {
        if items.is_empty() || only_queued && title == "In progress" {
            continue;
        }
        lines.push(QueueLine::Section(title, items.len()));
        for segment in group_queue_segments(&items, &labels, group) {
            match segment {
                QueueSegment::Single(item) => lines.push(QueueLine::Issue(item, false)),
                QueueSegment::Epic { slug, items } => {
                    let folded = folded(&slug);
                    lines.push(QueueLine::Epic {
                        progress: epic_progress_label(&progress, &slug, items.len()),
                        slug,
                        folded,
                    });
                    if !folded {
                        lines.extend(items.into_iter().map(|i| QueueLine::Issue(i, true)));
                    }
                }
            }
        }
    }
    lines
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
