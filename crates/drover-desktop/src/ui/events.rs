use drover_client::EventRecord;
use drover_presentation::board::{event_pr_number, event_sha};
use drover_presentation::events::EventsEnd;
use gpui::prelude::*;
use gpui::{Context, Div, Stateful, div, px};

use crate::model::fmt::board::{EventFilter, event_summary};
use crate::model::fmt::{Tone, day_bucket, fmt_age};

use super::DroverApp;
use super::style::{Layout, Ui, between, col, row, wrap_row};

const NEAR_END: f32 = 600.0;

impl DroverApp {
    pub(super) fn follow_events(&mut self, cx: &mut Context<Self>) {
        let below = self.events_scroll.max_offset().y;
        let near_end = below > px(0.0) && below + self.events_scroll.offset().y < px(NEAR_END);
        if self.backend.follow_events(&mut self.ui, near_end) {
            cx.notify();
        }
    }
}

impl Ui<'_> {
    pub(super) fn events_tab(self) -> Div {
        let clear = self.s.selected_repo().map(|repo| {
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
            .children(self.hidden_repos())
            .child(wrap_row(6.0).children(filters))
            .child(self.search("Search events, actors or output…"))
            .child(self.events_list())
            .child(self.load_older())
    }

    fn events_list(self) -> Div {
        let events = self.s.events_in_view();
        if events.is_empty() {
            let text = if self.s.older_events_pending() {
                "loading older events…"
            } else if self.s.repo_view().none_active() {
                return div();
            } else {
                "no events match filter"
            };
            return div().child(self.empty(text));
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
        let end = self.s.events_end();
        let blocked = self.s.is_loading_older_events() || !end.can_load() || self.s.oldest_events_seq().is_none();
        let note = matches!(end, EventsEnd::PageLimit { .. }).then(|| end.note(self.now));
        col(6.0)
            .py(px(8.0))
            .children(note.flatten().map(|note| self.muted(note, 12.0)))
            .child(self.toggle(
                "ev-load-older",
                self.s.load_older_label(),
                None,
                [false, blocked],
                |app, _| {
                    app.backend.request_older_events(&mut app.ui);
                },
            ))
    }
}
