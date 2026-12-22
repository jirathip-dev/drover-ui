use drover_client::{
    icons::Icon,
    presentation::fleet::{self, LaneRow},
};

use drover_client::{LaneInfo, RepoStatus};
use gpui::prelude::*;
use gpui::{Context, Div, div, px};

use crate::model::config::Tab;
use crate::model::controller::QueueFilter;
use crate::model::fmt::board::LaneGroup;
use crate::model::fmt::{Tone, fmt_age, now_unix_secs};
use crate::model::theme::Palette;

use super::DroverApp;
use super::queue::{render_host_strip, render_setup_badge};
use super::style::{
    between, bracket_btn, btn, col, disclosure_heading, empty_line, fg_bold, glyph, hsla, list_row, muted, pill, row,
    section_heading, signal, tone_hsla, toned, wrap_row,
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
    let mut body = col(fleet::INLINE_SPACE).child(render_lanes_header(app, palette, cx));
    if let Some(strip) = render_host_strip(snap.status.as_ref(), "l-host-strip", palette, cx) {
        body = body.child(strip);
    }
    body = body
        .child(super::queue::repo_filters(app, palette, cx))
        .child(super::queue::render_search(
            app,
            "Filter lanes, models or repositories…",
            palette,
            cx,
        ));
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
    body.child(render_repos_section(app, palette, cx))
}

fn render_lanes_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let busy = app.ui.drive_busy;
    between(8.0).child(fg_bold("Lanes", 14.0, palette)).child(
        row(6.0)
            .when_some(render_setup_badge("l-setup-badge", app, palette, cx), Div::child)
            .child(
                bracket_btn(
                    "l-drive",
                    if busy { "driving…" } else { "drive now" },
                    palette,
                    false,
                    Some(Tone::Ok),
                    busy,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.ui.begin_drive() {
                        this.backend.drive(None);
                        cx.notify();
                    }
                })),
            ),
    )
}

pub(super) fn lane_summary(lane: &LaneInfo, item: &LaneRow, expanded: bool, palette: &Palette, cx: &gpui::App) -> Div {
    let tint = tone_hsla(palette, item.tone);
    let age = lane.since.map_or_default(|since| fmt_age(since, now_unix_secs()));
    let title = row(8.0)
        .w_full()
        .child(signal(&format!("{}-{expanded}", lane.name), tint, item.moving, cx))
        .child(fg_bold(item.title.clone(), 14.0, palette).flex_1().min_w(px(0.0)))
        .child(pill(item.state.clone(), tint))
        .when(!age.is_empty(), |r| r.child(muted(age, 12.0, palette)));
    let fields = item.details.iter().fold(
        wrap_row(10.0).child(toned(item.reference.clone(), 12.0, Tone::Accent, palette)),
        |fields, f| {
            fields.child(
                row(4.0)
                    .when_some(f.icon, |r, icon| r.child(glyph(icon, tone_hsla(palette, f.tone), 14.0)))
                    .child(toned(f.label.clone(), 12.0, f.tone, palette)),
            )
        },
    );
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
                .child(toned(why.clone(), 12.0, Tone::Warn, palette)),
        );
    }
    summary
}

fn render_repos_section(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let repos = app.ui.known_repos();
    if repos.is_empty() {
        return div();
    }
    let (paused, active): (Vec<&RepoStatus>, Vec<&RepoStatus>) = repos.iter().partition(|r| r.paused);
    let active: Vec<_> = active.into_iter().filter(|r| super::queue::has_work(app, r)).collect();
    let mut list = col(0.0).child(section_heading(
        format!("active repos ({} of {})", active.len(), repos.len()),
        Tone::Cyan,
        palette,
    ));
    for repo in active {
        list = list.child(render_repo_row(repo, palette, cx));
    }
    list = list.child(
        bracket_btn("all-repos", "All Repos", palette, false, None, false).on_click(cx.listener(|this, _, _, cx| {
            this.ui.open_sheet(crate::model::controller::ActiveSheet::Fleets);
            cx.notify();
        })),
    );
    if !paused.is_empty() {
        let expanded = app.ui.prefs.repos_expanded;
        let label = format!("paused repos ({} of {})", paused.len(), repos.len());
        list = list.child(
            disclosure_heading("lanes-paused-toggle", &label, expanded, Tone::Warn, palette).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.prefs.repos_expanded = !this.ui.prefs.repos_expanded;
                    this.persist_prefs();
                    cx.notify();
                },
            )),
        );
        if expanded {
            for repo in paused {
                list = list.child(render_repo_row(repo, palette, cx));
            }
        }
    }
    list
}

fn render_repo_row(repo: &RepoStatus, palette: &Palette, cx: &mut Context<DroverApp>) -> gpui::Stateful<Div> {
    let name_click = repo.name.clone();
    let name_btn = repo.name.clone();
    let paused = repo.paused;
    let (action_lbl, action_tone) = if paused {
        ("resume", Tone::Ok)
    } else {
        ("pause", Tone::Warn)
    };

    list_row(format!("lrepo-{}", repo.name), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.ui.set_repo_filter(&name_click);
            this.ui.queue_filter = QueueFilter::All;
            this.ui.select_tab(Tab::Queue);
            this.persist_prefs();
            cx.notify();
        }))
        .child(
            row(8.0)
                .child(fg_bold(repo.name.clone(), 12.0, palette))
                .when(paused, |r| r.child(pill("paused", hsla(palette.warn))))
                .when(!repo.integration.is_empty(), |r| {
                    r.child(muted(repo.integration.clone(), 11.0, palette))
                }),
        )
        .child(
            btn(
                format!("lrepo-pause-{name_btn}"),
                action_lbl,
                palette,
                Some(action_tone),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let actor = this.ui.effective_actor().to_owned();
                this.backend.set_repo_paused(name_btn.clone(), !paused, actor);
                cx.notify();
            })),
        )
}
