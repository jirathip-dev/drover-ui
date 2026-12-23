use drover_client::EventRecord;
use drover_presentation::board::{event_pr_number, event_sha};
use gpui::prelude::*;
use gpui::{Div, Stateful, div, px};

use crate::model::fmt::board::{EventFilter, event_matches_filter, event_summary};
use crate::model::fmt::{Tone, day_bucket, fmt_age};

use super::style::{Layout, Ui, between, col, row, wrap_row};

impl Ui<'_> {
    pub(super) fn events_tab(self) -> Div {
        let clear = self.s.active_repo().map(|repo| {
            self.chip("ev-clear-repo", format!("repo: {repo} ×"), true, |app, _| {
                app.ui.clear_repo_filter();
            })
        });
        let filters = EventFilter::ALL.map(|filter| {
            let (label, active) = (filter.label(), self.s.event_filter == filter);
            self.chip(format!("evf-{label}"), label, active, move |app, _| {
                app.ui.event_filter = filter;
            })
        });
        col(8.0)
            .child(between(8.0).child(self.bold("events", 14.0)).children(clear))
            .child(self.repo_filters())
            .child(wrap_row(6.0).children(filters))
            .child(self.search("Search events, actors or output…"))
            .child(self.events_list())
            .child(self.load_older())
    }

    fn events_list(self) -> Div {
        let needle = self.s.search.trim().to_lowercase();
        let mut events = self.s.events_for_active_repo();
        events.retain(|ev| {
            let issue = ev.issue.unwrap_or_default();
            event_matches_filter(ev, self.s.event_filter)
                && format!("{} #{issue} {} {} {}", ev.repo, ev.kind, ev.actor, ev.data)
                    .to_lowercase()
                    .contains(&needle)
        });
        if events.is_empty() {
            return div().child(self.empty("no events match filter"));
        }
        let days = events.chunk_by(|a, b| day_bucket(a.ts) == day_bucket(b.ts));
        days.fold(col(0.0), |list, day| {
            list.children(day.first().map(|ev| self.heading(day_bucket(ev.ts), Tone::Muted)))
                .children(day.iter().map(|ev| self.event_row(ev)))
        })
    }

    fn event_row(self, ev: &EventRecord) -> Stateful<Div> {
        let (_, detail, tone) = event_summary(ev);
        let target = ev.issue.map_or_else(|| ev.repo.clone(), |n| format!("{}#{n}", ev.repo));
        let kind = ev.kind.replace('-', " ");
        let (title, kind) = if detail.is_empty() {
            (kind, None)
        } else {
            (detail, Some(kind))
        };
        let headline = row(8.0)
            .w_full()
            .child(self.bold(title, 14.0).fill())
            .children(kind.map(|kind| self.pill(kind, tone)))
            .child(self.muted(fmt_age(ev.ts, self.now), 12.0));
        let info = wrap_row(9.0)
            .child(self.toned(target, 12.0, Tone::Accent))
            .children(event_pr_number(ev).map(|n| self.pull_ref(n)))
            .children((!ev.actor.is_empty()).then(|| self.muted(format!("by {}", ev.actor), 12.0)))
            .children(event_sha(ev).map(|sha| self.mono(sha.chars().take(7).collect::<String>())))
            .child(self.muted(format!("#{}", ev.seq), 11.0));
        let event = ev.clone();
        self.list_row(format!("ev-row-{}", ev.seq))
            .on_click(self.on(move |app, _| app.open_event_sheet(event.clone())))
            .child(col(5.0).child(headline).child(info))
    }

    fn load_older(self) -> Div {
        let oldest = self.s.oldest_events_seq();
        let blocked = self.s.is_loading_older_events() || self.s.events_exhausted || oldest.is_none();
        let label = self.s.load_older_label();
        div().py(px(8.0)).child(
            self.toggle("ev-load-older", label, None, [false, blocked], move |app, _| {
                if let Some(before) = oldest
                    && app.ui.begin_load_older_events(before)
                {
                    let ui = &app.ui;
                    let (max, limit) = (ui.prefs.max_paginated_events, ui.effective_events_fallback_limit());
                    let repo = ui.active_repo().map(str::to_owned);
                    app.backend
                        .load_older_events(repo, before, max, ui.board.events_history_gen, limit);
                }
            }),
        )
    }
}
