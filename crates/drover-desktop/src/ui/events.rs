//! Events tab view: 7 filter chips, repo filter chip, day-bucketed feed, click-to-open Structured Drawer, and `[load older]`.

use drover_client::EventRecord;
use gpui::prelude::*;
use gpui::{Context, Div, div, px};

use crate::model::fmt::board::{EventFilter, event_matches_filter, event_summary};
use crate::model::fmt::{Tone, day_bucket, fmt_age, now_unix_secs};
use crate::model::theme::Palette;

use super::DroverApp;
use super::style::{
    between, bracket_btn, chip, col, empty_line, fg, fg_bold, list_row, muted, pill, row, section_heading, tone_hsla,
    wrap_row,
};

/// Renders the Events tab body.
pub(crate) fn render_events_tab(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let now = now_unix_secs();
    col(8.0)
        .child(render_events_header(app, palette, cx))
        .child(render_events_filters(app, palette, cx))
        .child(render_events_list(app, now, palette, cx))
        .child(render_load_older(app, palette, cx))
}

fn render_events_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    between(8.0)
        .child(fg_bold("events", 14.0, palette))
        .when(!app.ui.repo_filter.is_empty(), |r| {
            r.child(
                chip(
                    "ev-clear-repo",
                    format!("repo: {} ×", app.ui.repo_filter),
                    palette,
                    true,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.clear_repo_filter();
                    cx.notify();
                })),
            )
        })
}

fn render_events_filters(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    EventFilter::ALL.into_iter().fold(wrap_row(6.0), |r, filter| {
        r.child(
            chip(
                format!("evf-{}", filter.label()),
                filter.label(),
                palette,
                app.ui.event_filter == filter,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ui.event_filter = filter;
                cx.notify();
            })),
        )
    })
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
    let mut list = col(0.0);
    let mut last_day = String::new();
    for ev in filtered {
        let day = day_bucket(ev.ts);
        if day != last_day {
            list = list.child(section_heading(day.clone(), Tone::Muted, palette));
            last_day = day;
        }
        list = list.child(render_event_row(ev, now, palette, cx));
    }
    list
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
            col(2.0)
                .flex_1()
                .child(
                    row(6.0)
                        .child(pill(ev.kind.clone(), tone_hsla(palette, tone)))
                        .child(fg(title, 12.0, palette)),
                )
                .when(!detail.is_empty(), |c| c.child(muted(detail, 11.0, palette))),
        )
        .child(
            row(6.0)
                .child(muted(format!("#{}", ev.seq), 10.0, palette))
                .when(!age.is_empty(), |r| r.child(muted(age, 11.0, palette))),
        )
}

fn render_load_older(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let oldest = app.ui.oldest_events_seq();
    let disabled = app.ui.is_loading_older_events() || app.ui.events_exhausted || oldest.is_none();
    div().py(px(8.0)).child(
        bracket_btn(
            "ev-load-older",
            app.ui.load_older_label(),
            palette,
            false,
            None,
            disabled,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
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
        })),
    )
}
