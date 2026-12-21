//! Window chrome: header bar, stale/toast strips, Needs-You Ask cards banner, and 4-tab bottom navigation.

use drover_client::{AskRecord, ConnectionState};
use gpui::prelude::*;
use gpui::{Context, Div, div, px};

use crate::model::config::Tab;
use crate::model::fmt::ops::effective_job_status;
use crate::model::fmt::{
    ApprovalVerb, AskOptionPick, Tone, approval_choice, approval_extra_options, approval_verb_label, ask_option_picks,
    fmt_age, is_approval_ask, now_unix_secs,
};
use crate::model::theme::Palette;

use super::DroverApp;
use super::input::{FieldState, InputTarget, text_field_box_with_state};
use super::style::{
    between, bracket_btn, btn, card, chip, col, fg, fg_bold, hsla, muted, pill, row, tone_hsla, toned, wrap_row,
};

/// Renders the persistent top header bar (`drover`, live status dot, light toggle, `[scene]`, `[↻]`, `[⚙]`).
pub(crate) fn render_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let (dot_tone, conn_label) = match app.ui.board.connection {
        ConnectionState::Live => (Tone::Ok, "live"),
        ConnectionState::Connecting => (Tone::Warn, "connecting"),
        ConnectionState::Reconnecting => (Tone::Warn, "reconnecting"),
        ConnectionState::Offline => (Tone::Bad, "offline"),
        ConnectionState::Disconnected => (Tone::Bad, "disconnected"),
    };

    between(10.0)
        .w_full()
        .px(px(14.0))
        .py(px(8.0))
        .bg(hsla(palette.bg))
        .border_b_1()
        .border_color(hsla(palette.line))
        .child(
            row(8.0)
                .child(fg_bold("drover", 14.0, palette))
                .child(toned("●", 12.0, dot_tone, palette))
                .child(muted(conn_label, 11.0, palette)),
        )
        .child(render_header_actions(app, palette, cx))
}

fn render_header_update_pill(
    app: &DroverApp,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Option<gpui::Stateful<Div>> {
    use crate::model::updater::UpdateState;
    let (label, tone) = match &app.ui.update {
        UpdateState::Available(u) => (format!("update {}", u.tag), Tone::Accent),
        UpdateState::Installing { stage, .. } => (format!("update: {}", stage.label()), Tone::Warn),
        UpdateState::Restarting { .. } => ("relaunching…".to_owned(), Tone::Ok),
        _ => return None,
    };
    Some(
        bracket_btn("hdr-update", label, palette, true, Some(tone), false).on_click(cx.listener(|this, _, _, cx| {
            this.ui.open_settings_sheet();
            cx.notify();
        })),
    )
}

fn render_header_actions(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let show_light = app.ui.prefs.scene_open && app.ui.prefs.pack.has_outdoor_sky();
    row(6.0)
        .when_some(render_header_update_pill(app, palette, cx), ParentElement::child)
        .when(show_light, |r| {
            r.child(
                btn("hdr-light", app.ui.prefs.scene_light.badge(), palette, None).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.ui.prefs.scene_light = this.ui.prefs.scene_light.next();
                        this.persist_prefs();
                        cx.notify();
                    },
                )),
            )
        })
        .child(
            chip("hdr-scene", "scene", palette, app.ui.prefs.scene_open)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_scene_view(cx))),
        )
        .child(
            bracket_btn("hdr-refresh", "↻", palette, false, None, app.ui.loading).on_click(cx.listener(
                |this, _, _, cx| {
                    if !this.ui.loading {
                        this.ui.loading = true;
                        this.backend.refresh();
                        cx.notify();
                    }
                },
            )),
        )
        .child(
            btn("hdr-settings", "⚙", palette, None).on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_settings_sheet();
                cx.notify();
            })),
        )
}

/// Renders the stale/error status strip and optional ephemeral toast banner.
pub(crate) fn render_banners(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut stack = col(0.0);
    if app.ui.loading || app.ui.board.stale || app.ui.board.last_error.is_some() {
        let strip = row(10.0)
            .w_full()
            .px(px(14.0))
            .py(px(4.0))
            .bg(hsla(palette.card))
            .border_b_1()
            .border_color(hsla(palette.line))
            .when(app.ui.loading, |r| r.child(muted("↻ loading…", 11.0, palette)))
            .when(app.ui.board.stale, |r| {
                r.child(toned("showing cached / stale snapshot", 11.0, Tone::Warn, palette))
            })
            .when_some(app.ui.board.last_error.clone(), |r, err| {
                r.child(toned(err, 11.0, Tone::Bad, palette))
            });
        stack = stack.child(strip);
    }
    if let Some(toast) = &app.ui.toast {
        stack = stack.child(
            between(8.0)
                .w_full()
                .px(px(14.0))
                .py(px(6.0))
                .bg(hsla(palette.card))
                .border_b_1()
                .border_color(tone_hsla(palette, toast.tone))
                .child(toned(toast.message.clone(), 12.0, toast.tone, palette))
                .child(
                    btn("toast-dismiss", "×", palette, Some(Tone::Muted)).on_click(cx.listener(|this, _, _, cx| {
                        this.ui.toast = None;
                        cx.notify();
                    })),
                ),
        );
    }
    stack
}

/// Renders the Needs-You Ask cards banner inside the scrolling board area when open asks exist.
pub(crate) fn render_asks_banner(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Option<Div> {
    let now = now_unix_secs();
    let open = app.ui.board.open_asks();
    if open.is_empty() {
        return None;
    }
    let (snoozed, visible): (Vec<_>, Vec<_>) = open.into_iter().partition(|a| app.ui.is_ask_snoozed(&a.id, now));
    let mut box_col = col(8.0)
        .pb(px(10.0))
        .mb(px(10.0))
        .border_b_1()
        .border_color(hsla(palette.line));
    if !snoozed.is_empty() {
        box_col = box_col.child(
            between(8.0)
                .child(muted(format!("{} snoozed ask(s)", snoozed.len()), 11.0, palette))
                .child(
                    btn("asks-unsnooze", "show snoozed", palette, Some(Tone::Warn))
                        .on_click(cx.listener(|this, _, _, cx| this.unsnooze_all(cx))),
                ),
        );
    }
    for ask in visible {
        box_col = box_col.child(render_ask_card(app, ask, now, palette, cx));
    }
    Some(box_col)
}

fn render_ask_card(app: &DroverApp, ask: &AskRecord, now: i64, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let target = ask
        .issue
        .map_or_else(|| ask.repo.clone(), |n| format!("{}#{n}", ask.repo));
    let age = fmt_age(ask.created_at, now);
    let draft = app.ui.ask_drafts.get(&ask.id).cloned().unwrap_or_default();
    let focused = app.ui.active_input.as_ref() == Some(&InputTarget::AskReply(ask.id.clone()));
    let submitting = app.ui.ask_submitting.contains(&ask.id);
    let approval = is_approval_ask(ask);
    let revise_label = approval.then(|| approval_verb_label(&ask.options, ApprovalVerb::Revise));

    let buttons = if approval {
        Some(render_approval_buttons(ask, submitting, palette, cx))
    } else {
        let picks = ask_option_picks(&ask.options);
        (!picks.is_empty()).then(|| append_option_picks(wrap_row(6.0), &ask.id, picks, submitting, palette, cx))
    };
    let reply = render_ask_reply_row(
        &AskReplySpec {
            ask_id: &ask.id,
            draft: &draft,
            placeholder: if approval { "what to change…" } else { "other…" },
            button_label: if submitting {
                "sending…"
            } else {
                revise_label.as_deref().unwrap_or("send")
            },
            tone: if approval { Tone::Warn } else { Tone::Ok },
            warn_on_blank: approval,
            focused,
            submitting,
        },
        palette,
        cx,
    );

    card(palette, Some(Tone::Warn))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(ask_card_header(ask, &target, &age, palette, cx))
        .child(fg(ask.question.clone(), 13.0, palette))
        .when(!ask.images.is_empty(), |c| {
            c.child(render_ask_images_row(ask, palette, cx))
        })
        .child(col(6.0).when_some(buttons, Div::child).child(reply))
}

fn ask_card_header(ask: &AskRecord, target: &str, age: &str, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let ask_id = ask.id.clone();
    between(8.0)
        .child(
            row(6.0)
                .child(pill("needs you", hsla(palette.warn)))
                .child(fg_bold(target.to_owned(), 12.0, palette))
                .when(!ask.kind.is_empty(), |r| {
                    r.child(pill(ask.kind.clone(), hsla(palette.purple)))
                })
                .when(!age.is_empty(), |r| r.child(muted(format!("{age} ago"), 11.0, palette))),
        )
        .child(
            btn(format!("ask-snooze-{ask_id}"), "snooze 15m", palette, Some(Tone::Muted))
                .on_click(cx.listener(move |this, _, _, cx| this.snooze_ask(&ask_id, cx))),
        )
}

fn render_ask_images_row(ask: &AskRecord, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    ask.images.iter().enumerate().fold(wrap_row(6.0), |r, (idx, img_name)| {
        let (ask_id, imgs) = (ask.id.clone(), ask.images.clone());
        r.child(
            btn(
                format!("ask-img-{ask_id}-{idx}"),
                format!("mockup: {img_name}"),
                palette,
                Some(Tone::Cyan),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_lightbox(ask_id.clone(), imgs.clone(), idx, cx);
            })),
        )
    })
}

fn append_option_picks(
    r: Div,
    ask_id: &str,
    picks: Vec<AskOptionPick>,
    submitting: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    picks.into_iter().fold(r, |acc, pick| {
        let id = ask_id.to_owned();
        let choice = pick.answer;
        acc.child(
            bracket_btn(
                format!("ask-opt-{id}-{}", pick.number),
                format!("{}. {}", pick.number, pick.label),
                palette,
                false,
                Some(Tone::Accent),
                submitting,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.submit_ask_answer(&id, &choice, cx))),
        )
    })
}

fn render_approval_buttons(ask: &AskRecord, submitting: bool, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let verb_btn = |verb: ApprovalVerb, slug: &str, tone: Tone, cx: &mut Context<DroverApp>| {
        let id = ask.id.clone();
        let label = approval_verb_label(&ask.options, verb);
        let answer = approval_choice(&ask.options, verb, "").unwrap_or_else(|| verb.label().to_owned());
        bracket_btn(
            format!("ask-{slug}-{id}"),
            if submitting { "sending…" } else { &label },
            palette,
            false,
            Some(tone),
            submitting,
        )
        .on_click(cx.listener(move |this, _, _, cx| this.submit_ask_answer(&id, &answer, cx)))
    };
    let actions = wrap_row(6.0)
        .child(verb_btn(ApprovalVerb::Approve, "approve", Tone::Ok, cx))
        .child(verb_btn(ApprovalVerb::Park, "park", Tone::Muted, cx));
    append_option_picks(
        actions,
        &ask.id,
        approval_extra_options(&ask.options),
        submitting,
        palette,
        cx,
    )
}

struct AskReplySpec<'a> {
    ask_id: &'a str,
    draft: &'a str,
    placeholder: &'a str,
    button_label: &'a str,
    tone: Tone,
    warn_on_blank: bool,
    focused: bool,
    submitting: bool,
}

fn render_ask_reply_row(spec: &AskReplySpec<'_>, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let (id_in, id_send) = (spec.ask_id.to_owned(), spec.ask_id.to_owned());
    let disabled = spec.submitting || (!spec.warn_on_blank && spec.draft.trim().is_empty());
    row(6.0)
        .child(
            div().flex_1().child(
                text_field_box_with_state(
                    format!("ask-reply-{id_in}"),
                    spec.draft,
                    spec.placeholder,
                    FieldState::from_flags(spec.focused, spec.submitting),
                    false,
                    false,
                    palette,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.ui.focus_input(InputTarget::AskReply(id_in.clone())) {
                        cx.notify();
                    }
                })),
            ),
        )
        .child(
            bracket_btn(
                format!("ask-send-{id_send}"),
                spec.button_label,
                palette,
                false,
                Some(spec.tone),
                disabled,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.submit_ask_reply(&id_send, cx))),
        )
}

/// Renders the persistent 4-tab bottom navigation (`[queue]`, `[events]`, `[lanes]`, `[jobs]`).
pub(crate) fn render_bottom_nav(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let bar = row(8.0)
        .w_full()
        .px(px(14.0))
        .py(px(8.0))
        .bg(hsla(palette.bg))
        .border_t_1()
        .border_color(hsla(palette.line))
        .justify_around();
    nav_tab_labels(app).into_iter().fold(bar, |b, (tab, label)| {
        let active = !app.ui.prefs.scene_open && app.ui.prefs.tab == tab;
        b.child(
            chip(format!("nav-{}", tab.label()), label, palette, active)
                .on_click(cx.listener(move |this, _, _, cx| this.select_tab_view(tab, cx))),
        )
    })
}

fn nav_tab_labels(app: &DroverApp) -> [(Tab, String); 4] {
    let open_asks = app.ui.board.open_asks().len();
    let running_jobs = app
        .ui
        .board
        .snapshot
        .jobs
        .as_deref()
        .unwrap_or(&[])
        .iter()
        .filter(|j| effective_job_status(j, &app.ui.board.snapshot.lanes, &app.ui.job_running).is_running)
        .count();
    let queue_lbl = if open_asks > 0 {
        format!("queue ({open_asks})")
    } else {
        "queue".to_owned()
    };
    let jobs_lbl = if running_jobs > 0 {
        format!("jobs {running_jobs}▶")
    } else {
        "jobs".to_owned()
    };
    [
        (Tab::Queue, queue_lbl),
        (Tab::Events, "events".to_owned()),
        (Tab::Lanes, "lanes".to_owned()),
        (Tab::Jobs, jobs_lbl),
    ]
}
