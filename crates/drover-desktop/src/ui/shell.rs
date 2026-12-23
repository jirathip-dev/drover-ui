use drover_client::{AskRecord, ConnectionState, icons::Icon};
use gpui::prelude::*;
use gpui::{Div, FontWeight, Stateful, div, px};

use crate::model::config::Tab;
use crate::model::controller::{ActiveSheet, InputTarget, ToastPlace};
use crate::model::fmt::{
    ApprovalVerb, AskOptionPick, Tone, approval_choice, approval_extra_options, approval_verb_label, ask_option_picks,
    fmt_age, is_approval_ask,
};
use crate::model::updater::UpdateState;

use super::DroverApp;
use super::style::{Layout, Ui, between, col, glyph, hsla, row, txt, wrap_row};

impl Ui<'_> {
    pub(super) fn header(self) -> Div {
        let (tone, label) = match self.s.board.connection {
            ConnectionState::Live => (Tone::Ok, "live"),
            ConnectionState::Connecting => (Tone::Warn, "connecting"),
            ConnectionState::Reconnecting => (Tone::Warn, "reconnecting"),
            ConnectionState::Offline => (Tone::Bad, "offline"),
            ConnectionState::Disconnected => (Tone::Bad, "disconnected"),
        };
        let status = self.btn("fleet-status", format!("● {label}"), tone, |app, _| {
            app.ui.open_sheet(ActiveSheet::limits());
        });
        let asks = self.s.board.open_asks().len();
        let refresh = self.tool("hdr-refresh", Icon::Refresh, "Refresh", DroverApp::refresh_board);
        let actions = row(6.0)
            .children(self.update_pill())
            .children(self.setup_badge())
            .child(refresh.opacity(if self.s.loading { 0.45 } else { 1.0 }))
            .child(self.tool("hdr-settings", Icon::Settings, "Settings", |app, _| {
                app.ui.open_settings_sheet();
            }));
        let right = row(6.0)
            .child(status.aria_label("Fleet status, limits and quotas"))
            .children((asks > 0).then(|| {
                self.btn("open-asks", format!("{asks} needs you"), Tone::Warn, |app, _| {
                    app.ui.open_sheet(ActiveSheet::Requests);
                })
            }))
            .child(actions);
        between(10.0)
            .w_full()
            .pad(14., 8.)
            .bg(hsla(self.p.bg))
            .rule(self.p.line)
            .child(self.nav())
            .child(right)
    }

    fn update_pill(self) -> Option<Stateful<Div>> {
        let (label, tone) = match &self.s.update {
            UpdateState::Available(u) => (format!("update {}", u.tag), Tone::Accent),
            UpdateState::Installing { stage, .. } => (format!("update: {}", stage.label()), Tone::Warn),
            UpdateState::Restarting { .. } => ("relaunching…".to_owned(), Tone::Ok),
            _ => return None,
        };
        Some(self.toggle("hdr-update", label, tone, [true, false], |app, _| {
            app.ui.open_settings_sheet();
        }))
    }

    pub(super) fn banners(self) -> Div {
        let (loading, board) = (self.s.loading, &self.s.board);
        let strip = || {
            row(10.0)
                .w_full()
                .pad(14., 4.)
                .bg(hsla(self.p.card))
                .rule(self.p.line)
                .children(loading.then(|| self.muted("↻ loading…", 11.0)))
                .children(
                    board
                        .stale
                        .then(|| self.toned("showing cached / stale snapshot", 11.0, Tone::Warn)),
                )
                .children(board.last_error.as_ref().map(|err| self.failed(err, 11.0)))
        };
        col(0.0)
            .children((loading || board.stale || board.last_error.is_some()).then(strip))
            .children(self.toast(ToastPlace::Board))
    }

    pub(super) fn toast(self, place: ToastPlace) -> Option<Div> {
        let toast = self.s.toast_at(place)?;
        let dismiss = self.btn("toast-dismiss", "×", Tone::Muted, |app, _| {
            app.ui.toast.dismiss();
        });
        Some(
            between(8.0)
                .w_full()
                .pad(14., 6.)
                .bg(hsla(self.p.card))
                .border_b_1()
                .border_color(self.tint(toast.tone))
                .child(self.toned(toast.text.clone(), 12.0, toast.tone).fill())
                .child(dismiss),
        )
    }

    pub(super) fn requests_sheet(self) -> Div {
        let open = self.s.asks_in_view_order();
        if open.is_empty() {
            return div().child(self.empty("No open requests"));
        }
        let (snoozed, visible): (Vec<_>, Vec<_>) = open
            .into_iter()
            .partition(|ask| self.s.is_ask_snoozed(&ask.id, self.now));
        col(8.0)
            .pb(px(10.0))
            .mb(px(10.0))
            .rule(self.p.line)
            .children((!snoozed.is_empty()).then(|| {
                between(8.0)
                    .child(self.muted(format!("{} snoozed ask(s)", snoozed.len()), 11.0))
                    .child(self.btn("asks-unsnooze", "show snoozed", Tone::Warn, |app, _| app.unsnooze_all()))
            }))
            .children(visible.into_iter().map(|ask| self.ask_card(ask)))
    }

    fn ask_card(self, ask: &AskRecord) -> Div {
        let id = &ask.id;
        let draft = self.s.ask_drafts.get(id).map_or("", String::as_str);
        let input = InputTarget::AskReply(id.clone());
        let sending = self.s.ask_submitting.contains(id);
        let approval = is_approval_ask(ask);
        let choices = self.ask_choices(ask, approval, sending);
        let editing = self.s.active_input.as_ref() == Some(&input) || !draft.is_empty() || choices.is_empty();
        let reply_label = if approval { "Revise…" } else { "Reply" };
        let images = ask.images.iter().enumerate().map(|(idx, name)| {
            let (ask_id, images) = (id.clone(), ask.images.clone());
            self.btn(
                format!("ask-img-{id}-{idx}"),
                format!("View {name}"),
                Tone::Cyan,
                move |app, _| {
                    app.open_lightbox(&ask_id, images.clone(), idx);
                },
            )
        });
        let choices = (!choices.is_empty()).then(|| wrap_row(6.0).children(choices));
        let actions = wrap_row(8.)
            .children(choices)
            .children((!editing).then(|| {
                self.btn(format!("reply-{id}"), reply_label, Tone::Accent, move |app, _| {
                    app.ui.focus_input(input.clone());
                })
            }))
            .children((!ask.images.is_empty()).then(|| wrap_row(6.0).children(images)));
        col(4.)
            .pl(px(12.))
            .border_l_2()
            .border_color(self.tint(Tone::Warn).opacity(0.8))
            .when(self.s.focused_ask.as_ref() == Some(id), |card| {
                card.bg(self.tint(Tone::Warn).opacity(0.08))
            })
            .child(self.ask_header(ask))
            .child(self.rich_text(format!("ask-{id}"), &ask.question))
            .child(actions)
            .children(editing.then(|| self.ask_reply(ask, draft, approval, sending)))
    }

    fn ask_header(self, ask: &AskRecord) -> Div {
        let id = ask.id.clone();
        let age = fmt_age(ask.created_at, self.now);
        let target = ask
            .issue
            .map_or_else(|| ask.repo.clone(), |n| format!("{}#{n}", ask.repo));
        let kind = Some(&ask.kind).filter(|kind| !kind.is_empty() && *kind != "question");
        let facts = row(6.0)
            .child(self.pill("Needs you", Tone::Warn))
            .child(self.toned(target, 12.0, Tone::Accent))
            .children(kind.map(|kind| self.pill(kind.clone(), Tone::Purple)))
            .children((!age.is_empty()).then(|| self.muted(format!("{age} ago"), 11.0)));
        between(8.0).child(facts).child(self.btn(
            format!("ask-snooze-{id}"),
            "Snooze 15m",
            Tone::Muted,
            move |app, cx| {
                app.snooze_ask(&id, cx);
            },
        ))
    }

    fn ask_choices(self, ask: &AskRecord, approval: bool, sending: bool) -> Vec<Stateful<Div>> {
        let answer = |id: String, label: String, tone, choice: String| {
            let ask_id = ask.id.clone();
            self.toggle(id, label, tone, [false, sending], move |app, _| {
                app.submit_ask_answer(&ask_id, &choice);
            })
        };
        let pick = |pick: AskOptionPick| {
            let label = format!("{}. {}", pick.number, pick.label);
            answer(
                format!("ask-opt-{}-{}", ask.id, pick.number),
                label,
                Tone::Accent,
                pick.answer,
            )
        };
        if !approval {
            return ask_option_picks(&ask.options).into_iter().map(pick).collect();
        }
        [
            (ApprovalVerb::Approve, "approve", Tone::Ok),
            (ApprovalVerb::Park, "park", Tone::Muted),
        ]
        .into_iter()
        .map(|(verb, slug, tone)| {
            let label = if sending {
                "sending…".to_owned()
            } else {
                approval_verb_label(&ask.options, verb)
            };
            let choice = approval_choice(&ask.options, verb, "").unwrap_or_else(|| verb.label().to_owned());
            answer(format!("ask-{slug}-{}", ask.id), label, tone, choice)
        })
        .chain(approval_extra_options(&ask.options).into_iter().map(pick))
        .collect()
    }

    fn ask_reply(self, ask: &AskRecord, draft: &str, approval: bool, sending: bool) -> Div {
        let id = ask.id.clone();
        let (placeholder, tone) = if approval {
            ("what to change…", Tone::Warn)
        } else {
            ("other…", Tone::Ok)
        };
        let label = if sending {
            "sending…".to_owned()
        } else if approval {
            approval_verb_label(&ask.options, ApprovalVerb::Revise)
        } else {
            "send".to_owned()
        };
        let input = InputTarget::AskReply(id.clone());
        let field = self.field(format!("ask-reply-{id}"), draft, placeholder, input);
        let blocked = sending || (!approval && draft.trim().is_empty());
        row(6.0).child(div().flex_1().child(field)).child(self.toggle(
            format!("ask-send-{id}"),
            label,
            tone,
            [false, blocked],
            move |app, _| {
                app.submit_ask_reply(&id);
            },
        ))
    }

    fn nav(self) -> Div {
        let tabs = [
            (Tab::Queue, "Queue", Icon::Queue),
            (Tab::Events, "Events", Icon::Events),
            (Tab::Lanes, "Lanes", Icon::Lanes),
        ];
        wrap_row(12.0).children(tabs.map(|(tab, label, icon)| {
            let active = self.s.prefs.tab == tab;
            let tint = hsla(if active { self.p.fg } else { self.p.mute });
            row(6.0)
                .id(format!("nav-{}", tab.label()))
                .pad(10., 7.)
                .cursor_pointer()
                .border_b_2()
                .border_color(if active { tint } else { tint.opacity(0.) })
                .hover(move |v| v.bg(tint.opacity(0.09)))
                .child(glyph(icon, tint, 16.0))
                .child(txt(label, 13.0, tint).font_weight(FontWeight::MEDIUM))
                .on_click(self.on(move |app, _| app.select_tab_view(tab)))
        }))
    }
}
