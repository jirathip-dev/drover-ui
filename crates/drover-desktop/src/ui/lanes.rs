//! Lanes tab view: host/limits strip, 4 lane groups (`needs`, `working`, `gate`, `recent`), rich telemetry, and active/paused repos.

use std::collections::HashMap;

use drover_client::{LaneInfo, QueueEntry, RepoStatus};
use gpui::prelude::*;
use gpui::{Context, Div, FontWeight, div, px};

use crate::model::config::Tab;
use crate::model::controller::{ActiveSheet, QueueFilter};
use crate::model::fmt::board::{LaneGroup, group_lanes, lane_state_tone, lane_telemetry_tags, queue_map_by_key};
use crate::model::fmt::ops::{SetupFilter, normalize_setup};
use crate::model::fmt::{Tone, now_unix_secs, queue_key};
use crate::model::theme::Palette;

use super::DroverApp;
use super::queue::render_host_strip;
use super::style::{bracket_btn, empty_line, hsla, list_row, pill, section_heading, setup_badge_spec, tone_hsla};

/// Renders the Lanes tab body.
pub(crate) fn render_lanes_tab(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let now = now_unix_secs();
    let snap = &app.ui.board.snapshot;
    let grouped = group_lanes(&snap.lanes, &snap.queue, &snap.asks);
    let q_by_key = queue_map_by_key(&snap.queue);

    let mut col = div().w_full().flex().flex_col().gap(px(8.0));
    col = col.child(render_lanes_header(app, palette, cx));
    if let Some(strip) = render_host_strip(snap.status.as_ref(), "l-host-strip", palette, cx) {
        col = col.child(strip);
    }
    if grouped.active_count() == 0 && grouped.recent.is_empty() {
        col = col.child(empty_line("no lanes running", palette));
    } else {
        col = append_lane_group(col, app, LaneGroup::Needs, &grouped.needs, &q_by_key, now, palette, cx);
        col = append_lane_group(
            col,
            app,
            LaneGroup::Working,
            &grouped.working,
            &q_by_key,
            now,
            palette,
            cx,
        );
        col = append_lane_group(col, app, LaneGroup::Gate, &grouped.gate, &q_by_key, now, palette, cx);
        let recent_capped: Vec<&LaneInfo> = grouped.recent.into_iter().take(15).collect();
        col = append_lane_group(col, app, LaneGroup::Recent, &recent_capped, &q_by_key, now, palette, cx);
    }
    col.child(render_repos_section(app, palette, cx))
}

fn render_lanes_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let setup = normalize_setup(app.ui.board.snapshot.setup.as_ref(), &app.ui.board.snapshot.issues);
    let badge = setup_badge_spec(&setup);
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.fg))
                .child(app.ui.prefs.pack.lanes_title()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .when_some(badge, |r, (label, tone)| {
                    r.child(
                        bracket_btn("l-setup-badge", label, palette, false, Some(tone), false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.ui.open_sheet(ActiveSheet::Setup {
                                    filter: SetupFilter::All,
                                    busy: false,
                                });
                                cx.notify();
                            },
                        )),
                    )
                })
                .child({
                    let busy = app.ui.drive_busy;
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
                    }))
                }),
        )
}

#[allow(
    clippy::too_many_arguments,
    reason = "lane group rendering threads immutable snapshot lookups and GPUI context"
)]
fn append_lane_group(
    mut col: Div,
    app: &DroverApp,
    group: LaneGroup,
    lanes: &[&LaneInfo],
    q_by_key: &HashMap<String, &QueueEntry>,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if lanes.is_empty() {
        return col;
    }
    col = col.child(section_heading(
        format!("{} ({})", group.label(), lanes.len()),
        group.tone(),
        palette,
    ));
    for lane in lanes {
        let q = lane
            .repo
            .as_deref()
            .zip(lane.issue)
            .and_then(|(r, n)| q_by_key.get(&queue_key(r, n)).copied());
        col = col.child(render_lane_row(app, lane, q, now, palette, cx));
    }
    col
}

fn render_lane_row(
    app: &DroverApp,
    lane: &LaneInfo,
    q: Option<&QueueEntry>,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let name = lane.name.clone();
    let tone = lane_state_tone(&lane.state);
    let glyph_kind = if tone == Tone::Warn {
        "needs"
    } else if lane.is_live() {
        "impl"
    } else {
        "idle"
    };
    let glyph = app.ui.prefs.pack.row_glyph(glyph_kind);
    let target = match (lane.repo.as_deref(), lane.issue) {
        (Some(r), Some(n)) => format!("{r}#{n}"),
        (Some(r), None) => r.to_owned(),
        _ => String::new(),
    };
    let tags = lane_telemetry_tags(lane, q, now);

    let mut tag_row = div().flex().flex_row().flex_wrap().items_center().gap(px(4.0));
    tag_row = tag_row.child(pill(lane.state.clone(), tone_hsla(palette, tone)));
    for tag in tags {
        tag_row = tag_row.child(pill(tag, hsla(palette.mute)));
    }

    list_row(format!("lane-{name}"), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_lane_tail(name.clone(), cx);
        }))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(11.0))
                                .text_color(tone_hsla(palette, tone))
                                .child(glyph),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(hsla(palette.fg))
                                .child(lane.name.clone()),
                        )
                        .when(!target.is_empty(), |r| {
                            r.child(div().text_size(px(12.0)).text_color(hsla(palette.accent)).child(target))
                        }),
                )
                .child(tag_row),
        )
        .child(div().text_size(px(11.0)).text_color(hsla(palette.mute)).child("tail →"))
}

fn render_repos_section(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let repos: &[RepoStatus] = app
        .ui
        .board
        .snapshot
        .status
        .as_ref()
        .map_or(&[], |st| st.repos.as_slice());
    if repos.is_empty() {
        return div();
    }
    let active: Vec<&RepoStatus> = repos.iter().filter(|r| !r.paused).collect();
    let paused: Vec<&RepoStatus> = repos.iter().filter(|r| r.paused).collect();

    let mut col = div().w_full().flex().flex_col();
    col = col.child(section_heading(
        format!("active repos ({} of {})", active.len(), repos.len()),
        Tone::Cyan,
        palette,
    ));
    for repo in active {
        col = col.child(render_repo_row(repo, palette, cx));
    }
    if !paused.is_empty() {
        let expanded = app.ui.prefs.repos_expanded;
        let chevron = if expanded { "▾" } else { "▸" };
        col = col.child(
            div()
                .id("lanes-paused-toggle")
                .mt(px(10.0))
                .pb(px(4.0))
                .border_b_1()
                .border_color(hsla(palette.line))
                .cursor_pointer()
                .text_size(px(11.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.warn))
                .child(format!("{chevron} paused repos ({} of {})", paused.len(), repos.len()))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.prefs.repos_expanded = !this.ui.prefs.repos_expanded;
                    this.persist_prefs();
                    cx.notify();
                })),
        );
        if expanded {
            for repo in paused {
                col = col.child(render_repo_row(repo, palette, cx));
            }
        }
    }
    col
}

fn render_repo_row(repo: &RepoStatus, palette: &Palette, cx: &mut Context<DroverApp>) -> gpui::Stateful<Div> {
    let name_click = repo.name.clone();
    let name_btn = repo.name.clone();
    let paused = repo.paused;
    let action_lbl = if paused { "resume" } else { "pause" };
    let action_tone = if paused { Tone::Ok } else { Tone::Warn };

    list_row(format!("lrepo-{}", repo.name), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.ui.set_repo_filter(&name_click);
            this.ui.queue_filter = QueueFilter::All;
            this.ui.select_tab(Tab::Queue);
            this.persist_prefs();
            cx.notify();
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hsla(palette.fg))
                        .child(repo.name.clone()),
                )
                .when(paused, |r| r.child(pill("paused", hsla(palette.warn))))
                .when(!repo.integration.is_empty(), |r| {
                    r.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(hsla(palette.mute))
                            .child(repo.integration.clone()),
                    )
                }),
        )
        .child(
            bracket_btn(
                format!("lrepo-pause-{name_btn}"),
                action_lbl,
                palette,
                false,
                Some(action_tone),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                let actor = this.ui.effective_actor().to_owned();
                this.backend.set_repo_paused(name_btn.clone(), !paused, actor);
                cx.notify();
            })),
        )
}
