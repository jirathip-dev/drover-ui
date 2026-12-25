use drover_client::LaneInfo;
use drover_client::icons::Icon;
use drover_presentation::fleet::{self, LaneRow};
use drover_presentation::row_pets;
use gpui::prelude::*;
use gpui::{Div, Stateful, px};

use crate::model::fmt::board::LaneGroup;
use crate::model::fmt::{Tone, fmt_age};

use super::style::{Layout, Tip, Ui, col, row, wrap_row};

fn matches(lane: &LaneInfo, item: &LaneRow, needle: &str) -> bool {
    [&lane.name, &item.title, &item.state, &item.reference]
        .into_iter()
        .chain(&lane.branch)
        .chain(&item.reason)
        .map(String::as_str)
        .chain(item.details.iter().map(fleet::LaneField::full_text))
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
        let age = lane.since.map_or_default(|since| fmt_age(since, self.now));
        let moving = item.moving.then_some(item.phase);
        let pet = row_pets::lane(self.snap(), lane, item);
        let summary = col(3.0)
            .fill()
            .child(self.headline(&item.reference, &item.title, false))
            .child(self.lane_fields(lane, item, false))
            .children(self.lane_reason(item, false));
        self.list_row(format!("lane-{name}"))
            .child(self.row_pet(&format!("lane-{name}"), pet.as_ref()))
            .child(summary)
            .child(self.state_end(&format!("lane-{name}"), &item.signal, moving, age))
            .on_click(self.on(move |app, cx| app.open_lane_tail(&name, cx)))
    }

    fn lane_fields(self, lane: &LaneInfo, item: &LaneRow, expanded: bool) -> Div {
        let word = if expanded { None } else { self.state_word(&item.signal) };
        let details = item.details.iter().filter(|f| expanded || !f.detail_only);
        wrap_row(10.0).children(word).children(details.map(|f| {
            if let Some(spoken) = f.spoken.clone() {
                let id = format!("machine-{}-{expanded}", lane.name);
                return self.badge(id, f.icon, f.label.clone(), spoken).into_any_element();
            }
            let text = if expanded { f.full_text() } else { &f.label };
            let label = self.toned(text.to_owned(), 12.0, f.tone).min_w(px(0.));
            let field = row(4.0)
                .max_w(if expanded {
                    gpui::relative(1.).into()
                } else {
                    gpui::Length::from(px(260.))
                })
                .children(
                    f.icon
                        .filter(|_| expanded || !f.agent)
                        .map(|icon| self.icon(icon, f.tone, 14.0)),
                )
                .child(label.when(!expanded, gpui::Styled::truncate));
            let Some(tip) = f.full.clone().filter(|_| !expanded) else {
                return field.into_any_element();
            };
            field
                .id(format!("model-{}", lane.name))
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone().into())).into())
                .into_any_element()
        }))
    }

    fn lane_reason(self, item: &LaneRow, expanded: bool) -> Option<Div> {
        let why = self.toned(item.reason.clone()?, 12.0, item.tone).min_w(px(0.));
        let icon = self.icon(Icon::Alert, item.tone, 14.0);
        Some(row(5.0).child(icon).child(why.when(!expanded, gpui::Styled::truncate)))
    }

    pub(super) fn lane_summary(self, lane: &LaneInfo, item: &LaneRow) -> Div {
        let tone = if item.moving { item.phase.tone } else { item.tone };
        let age = lane.since.map_or_default(|since| fmt_age(since, self.now));
        let title = row(8.0)
            .w_full()
            .child(self.bars(&lane.name, tone, item.moving, item.phase))
            .child(self.headline(&item.reference, &item.title, true))
            .child(self.pill(item.state.clone(), tone))
            .children((!age.is_empty()).then(|| self.muted(age, 12.0)));
        let ids = wrap_row(8.0)
            .pl(px(20.0))
            .child(self.icon(Icon::Branch, Tone::Muted, 14.0))
            .children(lane.branch.clone().map(|branch| self.mono(branch)))
            .child(self.mono(lane.name.clone()));
        col(5.0)
            .child(title)
            .child(self.lane_fields(lane, item, true).pl(px(20.0)))
            .child(ids)
            .children(self.lane_reason(item, true).map(|why| why.pl(px(20.0))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use drover_client::BoardSnapshot;

    #[test]
    fn the_filter_matches_the_model_id_and_its_name() {
        let finds = |model: &str, name: &str, needle: &str| {
            let lane = LaneInfo {
                model: Some(model.into()),
                model_name: Some(name.into()),
                ..LaneInfo::default()
            };
            matches(&lane, &fleet::lane_row(&BoardSnapshot::default(), &lane, true), needle)
        };
        for needle in ["zephyr-x", "breeze 12"] {
            assert!(finds("zephyr-x", "Breeze 12", needle), "{needle}");
            assert!(finds("zephyr-x", "breeze 12", needle), "{needle}");
        }
        assert!(finds("zephyr-12", "Breeze", "zephyr-12"));
        assert!(finds("zephyr-12", "Breeze", "breeze"));
        assert!(!finds("zephyr-12", "Breeze", "gale"));
    }
}
