//! Events tab view: 7 filter chips, repo filter chip, day-bucketed feed, click-to-open Structured Drawer, and `[load older]`.

use drover_client::EventRecord;
use gpui::prelude::*;
use gpui::{Context, Div, FontWeight, div, px};

use crate::model::fmt::board::{EventFilter, event_matches_filter, event_summary};
use crate::model::fmt::{Tone, day_bucket, fmt_age, now_unix_secs};
use crate::model::theme::Palette;

use super::DroverApp;
use super::style::{bracket_btn, empty_line, hsla, list_row, pill, section_heading, tone_hsla};

/// Renders the Events tab body.
pub(crate) fn render_events_tab(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let now = now_unix_secs();
    let mut col = div().w_full().flex().flex_col().gap(px(8.0));
    col = col.child(render_events_header(app, palette, cx));
    col = col.child(render_events_filters(app, palette, cx));
    col = col.child(render_events_list(app, now, palette, cx));
    col.child(render_load_older(app, palette, cx))
}

fn render_events_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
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
                .child("events"),
        )
        .when(!app.ui.repo_filter.is_empty(), |r| {
            r.child(
                bracket_btn(
                    "ev-clear-repo",
                    format!("repo: {} ×", app.ui.repo_filter),
                    palette,
                    true,
                    None,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.clear_repo_filter();
                    cx.notify();
                })),
            )
        })
}

fn render_events_filters(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0));
    for filter in EventFilter::ALL {
        let active = app.ui.event_filter == filter;
        row = row.child(
            bracket_btn(
                format!("evf-{}", filter.label()),
                filter.label(),
                palette,
                active,
                None,
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ui.event_filter = filter;
                cx.notify();
            })),
        );
    }
    row
}

fn render_events_list(app: &DroverApp, now: i64, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let all_repo_events = app.ui.events_for_active_repo();
    let filtered: Vec<&EventRecord> = all_repo_events
        .iter()
        .filter(|ev| event_matches_filter(ev, app.ui.event_filter))
        .collect();

    if filtered.is_empty() {
        return div().child(empty_line("no events match filter", palette));
    }

    let mut col = div().w_full().flex().flex_col();
    let mut last_day = String::new();
    for ev in filtered {
        let day = day_bucket(ev.ts);
        if day != last_day {
            col = col.child(section_heading(day.clone(), Tone::Muted, palette));
            last_day = day;
        }
        col = col.child(render_event_row(ev, now, palette, cx));
    }
    col
}

fn render_event_row(ev: &EventRecord, now: i64, palette: &Palette, cx: &mut Context<DroverApp>) -> gpui::Stateful<Div> {
    let (title, detail, tone) = event_summary(ev);
    let age = fmt_age(ev.ts, now);
    let click_ev = ev.clone();
    list_row(format!("ev-row-{}", ev.seq), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_event_sheet(click_ev.clone(), cx);
        }))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(pill(ev.kind.clone(), tone_hsla(palette, tone)))
                        .child(div().text_size(px(12.0)).text_color(hsla(palette.fg)).child(title)),
                )
                .when(!detail.is_empty(), |c| {
                    c.child(div().text_size(px(11.0)).text_color(hsla(palette.mute)).child(detail))
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(hsla(palette.mute))
                        .child(format!("#{}", ev.seq)),
                )
                .when(!age.is_empty(), |r| {
                    r.child(div().text_size(px(11.0)).text_color(hsla(palette.mute)).child(age))
                }),
        )
}

fn render_load_older(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let oldest = app.ui.oldest_events_seq();
    let loading_older = app.ui.is_loading_older_events();
    let label = app.ui.load_older_label();
    let disabled = loading_older || app.ui.events_exhausted || oldest.is_none();
    div().py(px(8.0)).child(
        bracket_btn("ev-load-older", label, palette, false, None, disabled).on_click(cx.listener(
            move |this, _, _, cx| {
                if let Some(before) = oldest
                    && this.ui.begin_load_older_events(before)
                {
                    let repo = this.ui.active_events_repo().map(str::to_owned);
                    let max_events = this.ui.prefs.max_paginated_events;
                    let history_gen = this.ui.board.events_history_gen;
                    let fallback_limit = this.ui.effective_events_fallback_limit();
                    this.backend
                        .load_older_events(repo, before, max_events, history_gen, fallback_limit);
                    cx.notify();
                }
            },
        )),
    )
}
