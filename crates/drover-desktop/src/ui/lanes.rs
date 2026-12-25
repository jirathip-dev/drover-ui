use drover_client::LaneInfo;
use drover_client::icons::Icon;
use drover_presentation::fleet::{self, LaneRow};
use gpui::prelude::*;
use gpui::{Div, Stateful, px};

use crate::model::fmt::board::LaneGroup;
use crate::model::fmt::{Tone, fmt_age};

use super::style::{Ui, col, row, wrap_row};

fn matches(lane: &LaneInfo, item: &LaneRow, needle: &str) -> bool {
    [&lane.name, &item.title, &item.state, &item.reference]
        .into_iter()
        .chain(item.details.iter().map(|f| &f.label))
        .chain(&lane.branch)
        .chain(&item.reason)
        .any(|s| s.to_lowercase().contains(needle))
}

impl Ui<'_> {
    pub(super) fn lanes_tab(self) -> Div {
        let (snap, view) = (self.snap(), self.s.repo_view());
        let query = self.s.search.trim().to_lowercase();
        let lanes = snap
            .lanes
            .iter()
            .filter(|l| view.shows(l.repo.as_deref().unwrap_or_default()))
            .map(|l| (l, fleet::lane_row(snap, l, self.app.fresh())))
            .filter(|(l, r)| matches(l, r, &query))
            .collect::<Vec<_>>();
        let filters = row(8.)
            .w_full()
            .child(self.repo_filters())
            .child(self.search("Filter lanes, models or repositories…").flex_1());
        let groups = [LaneGroup::Needs, LaneGroup::Working, LaneGroup::Gate, LaneGroup::Recent];
        col(fleet::INLINE_SPACE)
            .child(filters)
            .children(self.hidden_repos())
            .children((lanes.is_empty() && !view.none_active()).then(|| self.empty("No matching lanes")))
            .children(groups.into_iter().filter_map(|group| {
                let rows = lanes.iter().filter(|(_, item)| item.group == group);
                let count = rows.clone().count();
                (count > 0).then(|| {
                    col(0.0)
                        .child(self.heading(format!("{} · {count}", group.label()), Tone::Muted))
                        .children(self.soft(rows.map(|(lane, item)| self.lane_row(lane, item))))
                })
            }))
    }

    fn lane_row(self, lane: &LaneInfo, item: &LaneRow) -> Stateful<Div> {
        let name = lane.name.clone();
        self.list_row(format!("lane-{name}"))
            .child(self.lane_summary(lane, item, false))
            .on_click(self.on(move |app, cx| app.open_lane_tail(&name, cx)))
    }

    pub(super) fn lane_summary(self, lane: &LaneInfo, item: &LaneRow, expanded: bool) -> Div {
        let tone = if item.moving { item.phase.tone } else { item.tone };
        let age = lane.since.map_or_default(|since| fmt_age(since, self.now));
        let bars = self.bars(&format!("{}-{expanded}", lane.name), tone, item.moving, item.phase);
        let title = row(8.0)
            .w_full()
            .child(bars)
            .child(self.headline(&item.reference, &item.title, expanded))
            .children((expanded || !item.moving).then(|| self.pill(item.state.clone(), tone)))
            .children((!age.is_empty()).then(|| self.muted(age, 12.0)));
        let details = item.details.iter().filter(|f| expanded || !f.detail_only);
        let fields = wrap_row(10.0).pl(px(20.0)).children(details.map(|f| {
            if let Some(spoken) = f.spoken.clone() {
                let id = format!("machine-{}-{expanded}", lane.name);
                return self.badge(id, f.icon, f.label.clone(), spoken).into_any_element();
            }
            row(4.0)
                .children(f.icon.map(|icon| self.icon(icon, f.tone, 14.0)))
                .child(self.toned(f.label.clone(), 12.0, f.tone))
                .into_any_element()
        }));
        let ids = expanded.then(|| {
            wrap_row(8.0)
                .pl(px(20.0))
                .child(self.icon(Icon::Branch, Tone::Muted, 14.0))
                .children(lane.branch.clone().map(|branch| self.mono(branch)))
                .child(self.mono(lane.name.clone()))
        });
        let reason = item.reason.clone().map(|why| {
            let why = self.toned(why, 12.0, item.tone).min_w(px(0.));
            row(5.0)
                .pl(px(20.0))
                .child(self.icon(Icon::Alert, item.tone, 14.0))
                .child(why.when(!expanded, gpui::Styled::truncate))
        });
        col(5.0).child(title).child(fields).children(ids).children(reason)
    }
}
