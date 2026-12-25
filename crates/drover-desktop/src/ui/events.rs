use drover_client::EventRecord;
use drover_presentation::events::EventsEnd;
use drover_presentation::{fleet, signal};
use gpui::prelude::*;
use gpui::{Context, Div, Stateful, div, px};

use crate::model::fmt::board::EventFilter;
use crate::model::fmt::{Tone, day_bucket, fmt_age};

use super::DroverApp;
use super::style::{Layout, Ui, col, row, wrap_row};

const NEAR_END: f32 = 600.0;

impl DroverApp {
    pub(super) fn follow_events(&mut self, cx: &mut Context<Self>) {
        let below = self.scroll.max_offset().y;
        let near_end = below > px(0.0) && below + self.scroll.offset().y < px(NEAR_END);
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
            .child(row(8.0).child(self.repo_filters()).children(clear))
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
                .children(self.soft(day.iter().map(|ev| self.event_row(ev))))
        })
    }

    fn event_row(self, ev: &EventRecord) -> Stateful<Div> {
        let title = ev.issue.map(|n| fleet::issue_title(self.snap(), &ev.repo, n));
        let item = signal::event_row(ev, title.as_deref());
        let info = row(10.0)
            .min_w(px(0.))
            .overflow_hidden()
            .children(self.state_word(&item.signal))
            .child(self.muted(item.reference, 12.0))
            .children(item.pr.map(|n| self.pull_ref(n)));
        let id = format!("event-{}", ev.seq);
        let event = ev.clone();
        self.list_row(format!("ev-row-{}", ev.seq))
            .on_click(self.on(move |app, _| app.open_event_sheet(event.clone())))
            .child(
                col(3.0)
                    .fill()
                    .child(self.bold(item.title, 14.0).w_full().truncate())
                    .child(info),
            )
            .child(self.state_end(&id, &item.signal, None, fmt_age(ev.ts, self.now)))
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
