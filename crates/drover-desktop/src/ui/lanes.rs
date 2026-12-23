use drover_client::{
    icons::Icon,
    presentation::fleet::{self, LaneRow},
};

use drover_client::LaneInfo;
use gpui::prelude::*;
use gpui::{Context, Div, px};

use crate::model::fmt::board::LaneGroup;
use crate::model::fmt::{Tone, fmt_age, now_unix_secs};
use crate::model::theme::Palette;

use super::DroverApp;
use super::style::{
    bars, col, empty_line, glyph, headline, hsla, list_row, muted, pill, row, section_heading, tone_hsla, toned,
    wrap_row,
};

fn matches(lane: &LaneInfo, item: &LaneRow, needle: &str) -> bool {
    needle.is_empty()
        || [&lane.name, &item.title, &item.state, &item.reference]
            .into_iter()
            .map(String::as_str)
            .chain(item.details.iter().map(|f| f.label.as_str()))
            .chain(lane.branch.as_deref())
            .chain(item.reason.as_deref())
            .any(|s| s.to_lowercase().contains(needle))
}

pub(crate) fn render_lanes_tab(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let snap = &app.ui.board.snapshot;
    let query = app.ui.search.trim().to_lowercase();
    let fresh = app.fresh();
    let lanes = snap
        .lanes
        .iter()
        .filter(|l| app.ui.repo_filter.is_empty() || l.repo.as_deref() == Some(&app.ui.repo_filter))
        .map(|l| (l, fleet::lane_row(snap, l, fresh)))
        .filter(|(l, r)| matches(l, r, &query))
        .collect::<Vec<_>>();
    let mut body = col(fleet::INLINE_SPACE);
    body = body.child(
        row(8.)
            .w_full()
            .child(super::queue::repo_filters(app, palette, cx))
            .child(super::queue::render_search(app, "Filter lanes, models or repositories…", palette, cx).flex_1()),
    );
    if lanes.is_empty() {
        body = body.child(empty_line("No matching lanes", palette));
    }
    for group in [LaneGroup::Needs, LaneGroup::Working, LaneGroup::Gate, LaneGroup::Recent] {
        let count = lanes.iter().filter(|(_, r)| r.group == group).count();
        if count == 0 {
            continue;
        }
        let mut list = col(0.0).child(section_heading(
            format!("{} · {count}", group.label()),
            group.tone(),
            palette,
        ));
        for (lane, item) in lanes.iter().filter(|(_, r)| r.group == group) {
            let name = lane.name.clone();
            list = list.child(
                list_row(format!("lane-{name}"), palette)
                    .child(lane_summary(lane, item, false, palette, cx))
                    .on_click(cx.listener(move |this, _, _, cx| this.open_lane_tail(name.clone(), cx))),
            );
        }
        body = body.child(list);
    }
    body
}

pub(super) fn lane_summary(lane: &LaneInfo, item: &LaneRow, expanded: bool, palette: &Palette, cx: &gpui::App) -> Div {
    let tint = tone_hsla(palette, if item.moving { item.phase.tone } else { item.tone });
    let age = lane.since.map_or_default(|since| fmt_age(since, now_unix_secs()));
    let title = row(8.0)
        .w_full()
        .child(bars(
            &format!("{}-{expanded}", lane.name),
            tint,
            item.moving,
            item.phase,
            cx,
        ))
        .child(headline(&item.reference, &item.title, expanded, palette))
        .when(expanded || !item.moving, |r| r.child(pill(item.state.clone(), tint)))
        .when(!age.is_empty(), |r| r.child(muted(age, 12.0, palette)));
    let fields = item
        .details
        .iter()
        .filter(|f| expanded || !f.detail_only)
        .fold(wrap_row(10.0), |fields, f| {
            fields.child(
                row(4.0)
                    .when_some(f.icon, |r, icon| r.child(glyph(icon, tone_hsla(palette, f.tone), 14.0)))
                    .child(toned(f.label.clone(), 12.0, f.tone, palette)),
            )
        });
    let mut summary = col(5.0).w_full().child(title).child(fields.pl(px(20.0)));
    if expanded {
        let ids = wrap_row(8.0)
            .child(glyph(Icon::Branch, hsla(palette.mute), 14.0))
            .when_some(lane.branch.clone(), |r, b| r.child(muted(b, 12.0, palette)))
            .child(muted(lane.name.clone(), 12.0, palette));
        summary = summary.child(ids.font_family("Menlo").pl(px(20.0)));
    }
    if let Some(why) = &item.reason {
        summary = summary.child(
            row(5.0)
                .pl(px(20.0))
                .child(glyph(Icon::Alert, hsla(palette.warn), 14.0))
                .child(
                    toned(why.clone(), 12.0, Tone::Warn, palette)
                        .min_w(px(0.))
                        .when(!expanded, gpui::Styled::truncate),
                ),
        );
    }
    summary
}
