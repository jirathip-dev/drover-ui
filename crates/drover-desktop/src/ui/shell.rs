use drover_client::{AskRecord, BoardSnapshot, ConnectionState, icons::Icon};
use drover_presentation::look::{BAR_RADIUS, CONTROL_RADIUS};
use drover_presentation::testing;
use gpui::prelude::*;
use gpui::{Animation, AnimationExt, Div, FontWeight, Stateful, div, linear_color_stop, linear_gradient, px, rgba};
use std::time::Duration;

use crate::model::config::Tab;
use crate::model::controller::{ActiveSheet, InputTarget, ToastPlace};
use crate::model::fmt::{
    ApprovalVerb, AskOptionPick, Tone, approval_choice, approval_extra_options, approval_verb_label, ask_option_picks,
    fmt_age, is_approval_ask,
};
use crate::model::updater::UpdateState;

use super::DroverApp;
use super::style::{Layout, Ui, between, col, glyph, hsla, row, txt, wrap_row};

pub(super) const HEADER_HEIGHT: f32 = 56.;
const BAR_MARGIN: f32 = 12.;
const BOTTOM_FADE: f32 = 120.;
pub(super) const BELOW_LAST_ROW: f32 = BOTTOM_FADE + 12.;

fn tab_count(s: &BoardSnapshot, tab: Tab) -> Option<usize> {
    let count = (tab == Tab::Lanes).then(|| testing::lanes_count(s))?;
    (count > 0).then_some(count)
}

fn tab_name(tab: Tab, count: Option<usize>) -> String {
    let title = tab.title();
    count.map_or_else(
        || title.to_owned(),
        |count| format!("{title}, {}", testing::count_label(count)),
    )
}

impl Ui<'_> {
    pub(super) fn header(self) -> Div {
        let (tone, label) = match self.s.board.connection {
            ConnectionState::Live => (Tone::Ok, "live"),
            ConnectionState::Connecting => (Tone::Muted, "connecting"),
            ConnectionState::Reconnecting => (Tone::Muted, "reconnecting"),
            ConnectionState::Offline => (Tone::Bad, "offline"),
            ConnectionState::Disconnected => (Tone::Bad, "disconnected"),
        };
        let status = self.flat("fleet-status", format!("● {label}"), tone, |app, _| {
            app.ui.open_sheet(ActiveSheet::limits());
        });
        let asks = self.s.board.open_asks().len();
        let refresh = self.tool("hdr-refresh", Icon::Refresh, "Refresh", DroverApp::refresh_board);
        let actions = row(2.0)
            .children(self.update_pill())
            .children(self.setup_badge())
            .child(refresh.opacity(if self.s.loading { 0.45 } else { 1.0 }))
            .child(self.tool("hdr-settings", Icon::Settings, "Settings", |app, _| {
                app.ui.open_settings_sheet();
            }));
        let right = row(2.0)
            .h(px(40.))
            .px(px(6.))
            .occlude()
            .child(status.aria_label("Fleet status, limits and quotas"))
            .children((asks > 0).then(|| {
                let label = format!("{asks} needs you");
                self.flat("open-asks", label, Tone::Need, |app, _| {
                    app.ui.open_sheet(ActiveSheet::Requests);
                })
            }))
            .child(actions);
        let title = self.bold(self.s.prefs.tab.title(), 21.).id("tab-title");
        between(10.0)
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(HEADER_HEIGHT))
            .px(px(16.))
            .child(title.role(gpui::Role::Heading))
            .child(self.lifted(right, BAR_RADIUS))
    }

    pub(super) fn fades(self) -> impl Iterator<Item = Div> {
        let ground = hsla(self.p.bg);
        let fade = move |angle, solid| {
            let from = linear_color_stop(ground, solid);
            let to = linear_color_stop(ground.opacity(0.), 1.);
            div().absolute().left_0().right_0().bg(linear_gradient(angle, from, to))
        };
        let title = self
            .app
            .tab_bar
            .under_title
            .then(|| fade(180., 0.3).top_0().h(px(104.)));
        title.into_iter().chain([fade(0., 0.12).bottom_0().h(px(BOTTOM_FADE))])
    }

    fn update_pill(self) -> Option<Stateful<Div>> {
        let (label, tone) = match &self.s.update {
            UpdateState::Available(u) => (format!("update {}", u.tag), Tone::Accent),
            UpdateState::Installing { stage, .. } => (format!("update: {}", stage.label()), Tone::Accent),
            UpdateState::Restarting { .. } => ("relaunching…".to_owned(), Tone::Ok),
            _ => return None,
        };
        Some(self.flat("hdr-update", label, tone, |app, _| {
            app.ui.open_settings_sheet();
        }))
    }

    pub(super) fn banner(self) -> Option<Div> {
        let (loading, board) = (self.s.loading, &self.s.board);
        let strip = || {
            row(10.0)
                .w_full()
                .pad(2., 4.)
                .children(loading.then(|| self.muted("↻ loading…", 11.0)))
                .children(
                    board
                        .stale
                        .then(|| self.toned("showing cached / stale snapshot", 11.0, Tone::Muted)),
                )
                .children(board.last_error.as_ref().map(|err| self.failed(err, 11.0)))
        };
        (loading || board.stale || board.last_error.is_some()).then(strip)
    }

    pub(super) fn floating_toast(self) -> Option<Div> {
        let toast = self.toast(ToastPlace::Board)?.max_w(px(440.)).occlude();
        let place = div().absolute().left_0().right_0().bottom(px(92.)).px(px(16.));
        Some(place.flex().justify_center().child(toast))
    }

    pub(super) fn toast(self, place: ToastPlace) -> Option<Div> {
        let toast = self.s.toast_at(place)?;
        let dismiss = self.flat("toast-dismiss", "×", Tone::Muted, |app, _| {
            app.ui.toast.dismiss();
        });
        Some(
            self.lifted(between(8.0), CONTROL_RADIUS)
                .w_full()
                .pad(14., 6.)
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
            .children((!snoozed.is_empty()).then(|| {
                between(8.0)
                    .child(self.muted(format!("{} snoozed ask(s)", snoozed.len()), 11.0))
                    .child(self.btn("asks-unsnooze", "show snoozed", Tone::Need, |app, _| app.unsnooze_all()))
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
                Tone::Accent,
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
        let focused = self.s.focused_ask.as_ref() == Some(id);
        self.card(6., focused.then_some(Tone::Need))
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
            .child(self.pill("Needs you", Tone::Need))
            .child(self.toned(target, 12.0, Tone::Accent))
            .children(kind.map(|kind| self.pill(kind.clone(), Tone::Muted)))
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
            ("what to change…", Tone::Accent)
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

    fn tab_icon(self, icon: Icon, ink: gpui::Hsla, count: Option<usize>) -> Div {
        let number = count.map(|count| {
            txt(count.to_string(), 10.5, hsla(self.p.bg))
                .absolute()
                .top(px(-4.))
                .left(px(14.))
                .min_w(px(16.))
                .h(px(16.))
                .px(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(hsla(self.p.fg))
        });
        div().relative().child(glyph(icon, ink, 20.0)).children(number)
    }

    fn tab(self, tab: Tab, small: bool) -> Stateful<Div> {
        let icon = match tab {
            Tab::Fleet => Icon::Fleet,
            Tab::Queue => Icon::Queue,
            Tab::Events => Icon::Events,
            Tab::Lanes => Icon::Lanes,
        };
        let active = self.s.prefs.tab == tab;
        let count = tab_count(self.snap(), tab);
        let ink = hsla(if active { self.p.fg } else { self.p.mute });
        let label = txt(tab.title(), 11.5, ink).font_weight(FontWeight::MEDIUM);
        div()
            .id(format!("nav-{}", tab.label()))
            .role(gpui::Role::Tab)
            .aria_label(tab_name(tab, count))
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .rounded(px(19.))
            .cursor_pointer()
            .hover(move |v| v.bg(ink.opacity(0.08)))
            .when(active, |v| v.bg(rgba(0x8080_802b)))
            .child(self.tab_icon(icon, ink, count))
            .children((!small).then_some(label))
            .on_click(self.on(move |app, _| app.select_tab_view(tab)))
    }

    pub(super) fn tab_bar(self) -> Div {
        let small = self.app.tab_bar.small;
        let tabs = [Tab::Fleet, Tab::Queue, Tab::Events, Tab::Lanes].map(|tab| self.tab(tab, small));
        let bar = self.lifted(row(4.0), BAR_RADIUS).occlude().children(tabs);
        let (from, to) = if small { (BAR, SMALL_BAR) } else { (SMALL_BAR, BAR) };
        let bar = if self.app.bar_turns == 0 || self.cx.reduce_motion() {
            to.apply(bar).into_any_element()
        } else {
            let turn = Animation::new(Duration::from_millis(350)).with_easing(gpui::ease_out_quint());
            bar.with_animation(("tab-bar", self.app.bar_turns), turn, move |bar, t| {
                from.toward(to, t).apply(bar)
            })
            .into_any_element()
        };
        let place = div().absolute().left_0().right_0().bottom(px(BAR_MARGIN));
        place.flex().justify_center().child(bar)
    }
}

const _: () = assert!(BELOW_LAST_ROW > BOTTOM_FADE && BOTTOM_FADE > BAR.height + BAR_MARGIN);

#[derive(Clone, Copy)]
struct BarShape {
    width: f32,
    height: f32,
    x: f32,
    y: f32,
}

const BAR: BarShape = BarShape {
    width: 440.,
    height: 66.,
    x: 8.,
    y: 6.,
};
const SMALL_BAR: BarShape = BarShape {
    width: 348.,
    height: 46.,
    x: 6.,
    y: 2.,
};

impl BarShape {
    fn toward(self, end: Self, t: f32) -> Self {
        let step = |from: f32, to: f32| from + (to - from) * t;
        Self {
            width: step(self.width, end.width),
            height: step(self.height, end.height),
            x: step(self.x, end.x),
            y: step(self.y, end.y),
        }
    }

    fn apply(self, bar: Div) -> Div {
        bar.w(px(self.width)).h(px(self.height)).pad(self.x, self.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_lanes_tab_counts_agents_and_running_checks() -> Result<(), serde_json::Error> {
        let agents = json!([{"name": "a", "state": "running"}, {"name": "b", "state": "exited"}]);
        let checks = json!([
            {"repo": "atlas", "issue": 1, "stage": "checking", "waiting": "checks running"},
            {"repo": "atlas", "issue": 2, "stage": "checking", "waiting": "checks running"},
            {"repo": "atlas", "issue": 3, "stage": "checking", "waiting": "heavy build slot busy"},
        ]);
        for (lanes, queue, count, name) in [
            (&agents, &json!([]), Some(1), "Lanes, 1 active"),
            (&json!([]), &checks, Some(2), "Lanes, 2 active"),
            (&agents, &checks, Some(3), "Lanes, 3 active"),
            (&json!([]), &json!([]), None, "Lanes"),
        ] {
            let s = serde_json::from_value(json!({"fetched_at": 1, "lanes": lanes, "queue": queue}))?;
            assert_eq!(tab_count(&s, Tab::Lanes), count);
            assert_eq!(tab_name(Tab::Lanes, count), name);
            for tab in [Tab::Fleet, Tab::Queue, Tab::Events] {
                assert_eq!(tab_count(&s, tab), None);
            }
        }
        Ok(())
    }
}
