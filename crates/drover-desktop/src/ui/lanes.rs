//! Lanes tab view: host/limits strip, 4 lane groups (`needs`, `working`, `gate`, `recent`), rich telemetry, and active/paused repos.

use std::collections::HashMap;

use drover_client::{LaneInfo, QueueEntry, RepoStatus};
use gpui::prelude::*;
use gpui::{Context, Div, div};

use crate::model::config::Tab;
use crate::model::controller::QueueFilter;
use crate::model::fmt::board::{LaneGroup, group_lanes, lane_state_tone, lane_telemetry_tags, queue_map_by_key};
use crate::model::fmt::{Tone, now_unix_secs, queue_key};
use crate::model::theme::Palette;

use super::DroverApp;
use super::queue::{render_host_strip, render_setup_badge};
use super::style::{
    between, bracket_btn, btn, col, disclosure_heading, empty_line, fg_bold, hsla, list_row, muted, pill, row,
    section_heading, tone_hsla, toned, wrap_row,
};

struct LaneCtx<'a> {
    app: &'a DroverApp,
    q_by_key: HashMap<String, &'a QueueEntry>,
    now: i64,
    palette: &'a Palette,
}

/// Renders the Lanes tab body.
pub(crate) fn render_lanes_tab(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let snap = &app.ui.board.snapshot;
    let grouped = group_lanes(&snap.lanes, &snap.queue, &snap.asks);
    let ctx = LaneCtx {
        app,
        q_by_key: queue_map_by_key(&snap.queue),
        now: now_unix_secs(),
        palette,
    };

    let mut body = col(8.0).child(render_lanes_header(app, palette, cx));
    if let Some(strip) = render_host_strip(snap.status.as_ref(), "l-host-strip", palette, cx) {
        body = body.child(strip);
    }
    if grouped.active_count() == 0 && grouped.recent.is_empty() {
        body = body.child(empty_line("no lanes running", palette));
    } else {
        let recent_capped: Vec<&LaneInfo> = grouped.recent.into_iter().take(15).collect();
        for (group, lanes) in [
            (LaneGroup::Needs, grouped.needs.as_slice()),
            (LaneGroup::Working, grouped.working.as_slice()),
            (LaneGroup::Gate, grouped.gate.as_slice()),
            (LaneGroup::Recent, recent_capped.as_slice()),
        ] {
            body = append_lane_group(body, &ctx, group, lanes, cx);
        }
    }
    body.child(render_repos_section(app, palette, cx))
}

fn render_lanes_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let busy = app.ui.drive_busy;
    between(8.0)
        .child(fg_bold(app.ui.prefs.pack.lanes_title(), 14.0, palette))
        .child(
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

fn append_lane_group(
    mut list: Div,
    ctx: &LaneCtx<'_>,
    group: LaneGroup,
    lanes: &[&LaneInfo],
    cx: &mut Context<DroverApp>,
) -> Div {
    if lanes.is_empty() {
        return list;
    }
    list = list.child(section_heading(
        format!("{} ({})", group.label(), lanes.len()),
        group.tone(),
        ctx.palette,
    ));
    for lane in lanes {
        let q = lane
            .repo
            .as_deref()
            .zip(lane.issue)
            .and_then(|(r, n)| ctx.q_by_key.get(&queue_key(r, n)).copied());
        list = list.child(render_lane_row(ctx, lane, q, cx));
    }
    list
}

fn render_lane_row(
    ctx: &LaneCtx<'_>,
    lane: &LaneInfo,
    q: Option<&QueueEntry>,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let palette = ctx.palette;
    let name = lane.name.clone();
    let tone = lane_state_tone(&lane.state);
    let glyph_kind = if tone == Tone::Warn {
        "needs"
    } else if lane.is_live() {
        "impl"
    } else {
        "idle"
    };
    let glyph = ctx.app.ui.prefs.pack.row_glyph(glyph_kind);
    let target = match (lane.repo.as_deref(), lane.issue) {
        (Some(r), Some(n)) => format!("{r}#{n}"),
        (Some(r), None) => r.to_owned(),
        _ => String::new(),
    };
    let tag_row = lane_telemetry_tags(lane, q, ctx.now).into_iter().fold(
        wrap_row(4.0).child(pill(lane.state.clone(), tone_hsla(palette, tone))),
        |r, tag| r.child(pill(tag, hsla(palette.mute))),
    );

    list_row(format!("lane-{name}"), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_lane_tail(name.clone(), cx);
        }))
        .child(
            col(4.0)
                .flex_1()
                .child(
                    row(8.0)
                        .child(toned(glyph, 11.0, tone, palette))
                        .child(fg_bold(lane.name.clone(), 12.0, palette))
                        .when(!target.is_empty(), |r| {
                            r.child(toned(target, 12.0, Tone::Accent, palette))
                        }),
                )
                .child(tag_row),
        )
        .child(muted("tail →", 11.0, palette))
}

fn render_repos_section(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let repos = app.ui.known_repos();
    if repos.is_empty() {
        return div();
    }
    let (paused, active): (Vec<&RepoStatus>, Vec<&RepoStatus>) = repos.iter().partition(|r| r.paused);
    let mut list = col(0.0).child(section_heading(
        format!("active repos ({} of {})", active.len(), repos.len()),
        Tone::Cyan,
        palette,
    ));
    for repo in active {
        list = list.child(render_repo_row(repo, palette, cx));
    }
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
