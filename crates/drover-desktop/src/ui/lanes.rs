use drover_client::icons::Icon;
use drover_client::{BoardSnapshot, LaneInfo};
use drover_presentation::fleet::{self, LaneRow};
use drover_presentation::repos::RepoView;
use drover_presentation::row_pets;
use drover_presentation::testing::{self, TestRow};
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

enum Rows<'a> {
    Agents(Vec<(&'a LaneInfo, LaneRow)>),
    Tests(Vec<TestRow>),
}

fn sections<'a>(s: &'a BoardSnapshot, view: &RepoView, search: &str, fresh: bool) -> Vec<(&'static str, Rows<'a>)> {
    let query = search.trim().to_lowercase();
    let shown = s
        .lanes
        .iter()
        .filter(|l| view.shows(l.repo.as_deref().unwrap_or_default()));
    let mut lanes: Vec<_> = shown
        .map(|l| (l, fleet::lane_row(s, l, fresh)))
        .filter(|(l, r)| matches(l, r, &query))
        .collect();
    let mut tests = testing::rows(s);
    tests.retain(|test| view.shows(&test.repo) && test.search.contains(&query));
    let mut agents = |group: LaneGroup| {
        let rows: Vec<_> = lanes.extract_if(.., |(_, item)| item.group == group).collect();
        (!rows.is_empty()).then(|| (group.label(), Rows::Agents(rows)))
    };
    let above = [agents(LaneGroup::Needs), agents(LaneGroup::Working)];
    let below = [agents(LaneGroup::Gate), agents(LaneGroup::Recent)];
    let tests = (!tests.is_empty()).then_some((testing::LABEL, Rows::Tests(tests)));
    above.into_iter().chain([tests]).chain(below).flatten().collect()
}

impl Ui<'_> {
    pub(super) fn lanes_tab(self) -> Div {
        let (snap, view) = (self.snap(), self.s.repo_view());
        let sections = sections(snap, &view, &self.s.search, self.app.fresh());
        let filters = row(8.)
            .w_full()
            .child(self.repo_filters())
            .child(self.search("Filter lanes, models or repositories…").flex_1());
        col(fleet::INLINE_SPACE)
            .child(filters)
            .children(self.hidden_repos())
            .children((sections.is_empty() && !view.none_active()).then(|| self.empty("No matching lanes")))
            .children(sections.into_iter().map(|(label, rows)| {
                let rows: Vec<_> = match &rows {
                    Rows::Agents(lanes) => lanes.iter().map(|(lane, item)| self.lane_row(lane, item)).collect(),
                    Rows::Tests(tests) => tests.iter().map(|test| self.test_row(test)).collect(),
                };
                col(0.0)
                    .child(self.heading(format!("{label} · {}", rows.len()), Tone::Muted))
                    .children(self.soft(rows))
            }))
    }

    fn test_row(self, test: &TestRow) -> Stateful<Div> {
        let (repo, issue) = (test.repo.clone(), test.issue);
        let id = format!("test-{}", test.reference);
        let machine = test.machine.clone().map(|on| {
            self.badge(format!("machine-{id}"), on.icon, on.label, on.spoken)
                .flex_shrink_0()
        });
        let facts = row(10.)
            .min_w(px(0.))
            .overflow_hidden()
            .children(test.pr.map(|number| self.pull_ref(number)))
            .children(machine);
        let summary = col(3.)
            .fill()
            .child(self.headline(&test.reference, &test.title, false))
            .child(facts);
        let moving = self.app.fresh().then_some(test.phase);
        self.list_row(id.clone())
            .child(self.row_pet(&id, Some(&test.pet)))
            .child(summary)
            .child(self.state_end(&id, &test.signal, moving, fmt_age(test.since, self.now)))
            .on_click(self.on(move |app, _| app.open_issue_detail(&repo, issue)))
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
    use drover_presentation::repos::RepoFilter;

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

    fn shown(s: &BoardSnapshot, search: &str) -> Vec<(&'static str, Vec<String>)> {
        let all = sections(s, &RepoFilter::Active.view(s), search, true);
        let names = all.into_iter().map(|(label, rows)| match rows {
            Rows::Agents(lanes) => (label, lanes.into_iter().map(|(lane, _)| lane.name.clone()).collect()),
            Rows::Tests(tests) => (label, tests.into_iter().map(|test| test.reference).collect()),
        });
        names.collect()
    }

    #[test]
    fn running_checks_have_their_own_section_below_working() -> Result<(), serde_json::Error> {
        let check = |repo: &str, issue: u64, waiting: &str| serde_json::json!({"repo": repo, "issue": issue, "stage": "checking", "waiting": waiting, "pr_number": 9});
        let mut s: BoardSnapshot = serde_json::from_value(serde_json::json!({
            "fetched_at": 1,
            "status": {"repos": [{"name": "atlas"}, {"name": "off", "paused": true}]},
            "queue": [check("atlas", 1, "checks running"), check("atlas", 2, "heavy build slot busy"),
                check("off", 3, "checks running")],
        }))?;
        let tests = || ("testing", vec!["atlas#1".to_owned()]);
        assert_eq!(
            shown(&s, ""),
            [tests()],
            "checks without an agent are not an empty page"
        );
        assert_eq!(shown(&s, " PR #9 "), [tests()]);
        assert_eq!(shown(&s, "gale").len(), 0);
        for (name, role) in [("a", "impl"), ("b", "review")] {
            s.lanes.push(LaneInfo {
                name: name.into(),
                role: Some(role.into()),
                state: "running".into(),
                ..LaneInfo::default()
            });
        }
        let agent = |label, name: &str| (label, vec![name.to_owned()]);
        assert_eq!(
            shown(&s, ""),
            [agent("working", "a"), tests(), agent("at the gate", "b")]
        );
        s.queue.clear();
        assert_eq!(shown(&s, ""), [agent("working", "a"), agent("at the gate", "b")]);
        Ok(())
    }
}
