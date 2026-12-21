//! Window chrome: header bar, stale/toast strips, Needs-You Ask cards banner, and 4-tab bottom navigation.

use drover_client::{AskRecord, ConnectionState};
use gpui::prelude::*;
use gpui::{Context, Div, FontWeight, div, px};

use crate::model::config::Tab;
use crate::model::fmt::ops::effective_job_status;
use crate::model::fmt::{
    ApprovalVerb, Tone, approval_choice, approval_extra_options, approval_verb_label, ask_option_picks, fmt_age,
    is_approval_ask, now_unix_secs,
};
use crate::model::theme::Palette;

use super::DroverApp;
use super::input::{FieldState, InputTarget, text_field_box_with_state};
use super::style::{bracket_btn, card, hsla, pill, tone_hsla};

/// Renders the persistent top header bar (`drover`, live status dot, light toggle, `[scene]`, `[↻]`, `[⚙]`).
pub(crate) fn render_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let (dot_tone, conn_label) = match app.ui.board.connection {
        ConnectionState::Live => (Tone::Ok, "live"),
        ConnectionState::Connecting => (Tone::Warn, "connecting"),
        ConnectionState::Reconnecting => (Tone::Warn, "reconnecting"),
        ConnectionState::Offline => (Tone::Bad, "offline"),
        ConnectionState::Disconnected => (Tone::Bad, "disconnected"),
    };

    div()
        .w_full()
        .px(px(14.0))
        .py(px(8.0))
        .bg(hsla(palette.bg))
        .border_b_1()
        .border_color(hsla(palette.line))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hsla(palette.fg))
                        .child("drover"),
                )
                .child(div().text_color(tone_hsla(palette, dot_tone)).child("●"))
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(hsla(palette.mute))
                        .child(conn_label),
                ),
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
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .when_some(render_header_update_pill(app, palette, cx), ParentElement::child)
        .when(show_light, |row| {
            row.child(
                bracket_btn(
                    "hdr-light",
                    app.ui.prefs.scene_light.badge(),
                    palette,
                    false,
                    None,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.prefs.scene_light = this.ui.prefs.scene_light.next();
                    this.persist_prefs();
                    cx.notify();
                })),
            )
        })
        .child(
            bracket_btn("hdr-scene", "scene", palette, app.ui.prefs.scene_open, None, false)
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
            bracket_btn("hdr-settings", "⚙", palette, false, None, false).on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_settings_sheet();
                cx.notify();
            })),
        )
}

/// Renders the stale/error status strip and optional ephemeral toast banner.
pub(crate) fn render_banners(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut col = div().w_full().flex().flex_col();
    if app.ui.loading || app.ui.board.stale || app.ui.board.last_error.is_some() {
        let mut strip = div()
            .w_full()
            .px(px(14.0))
            .py(px(4.0))
            .bg(hsla(palette.card))
            .border_b_1()
            .border_color(hsla(palette.line))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            .text_size(px(11.0));
        if app.ui.loading {
            strip = strip.child(div().text_color(hsla(palette.mute)).child("↻ loading…"));
        }
        if app.ui.board.stale {
            strip = strip.child(
                div()
                    .text_color(hsla(palette.warn))
                    .child("showing cached / stale snapshot"),
            );
        }
        if let Some(err) = &app.ui.board.last_error {
            strip = strip.child(div().text_color(hsla(palette.bad)).child(err.clone()));
        }
        col = col.child(strip);
    }
    if let Some(toast) = &app.ui.toast {
        col = col.child(render_toast_banner(&toast.message, toast.tone, palette, cx));
    }
    col
}

fn render_toast_banner(message: &str, tone: Tone, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    div()
        .w_full()
        .px(px(14.0))
        .py(px(6.0))
        .bg(hsla(palette.card))
        .border_b_1()
        .border_color(tone_hsla(palette, tone))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(12.0))
                .text_color(tone_hsla(palette, tone))
                .child(message.to_owned()),
        )
        .child(
            bracket_btn("toast-dismiss", "×", palette, false, Some(Tone::Muted), false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.toast = None;
                    cx.notify();
                },
            )),
        )
}

/// Renders the Needs-You Ask cards banner inside the scrolling board area when open asks exist.
pub(crate) fn render_asks_banner(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Option<Div> {
    let now = now_unix_secs();
    let open = app.ui.board.open_asks();
    if open.is_empty() {
        return None;
    }
    let mut visible = Vec::new();
    let mut snoozed_count = 0_usize;
    for ask in open {
        if app.ui.is_ask_snoozed(&ask.id, now) {
            snoozed_count += 1;
        } else {
            visible.push(ask);
        }
    }
    let mut box_col = div()
        .w_full()
        .pb(px(10.0))
        .mb(px(10.0))
        .border_b_1()
        .border_color(hsla(palette.line))
        .flex()
        .flex_col()
        .gap(px(8.0));
    if snoozed_count > 0 {
        box_col = box_col.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(hsla(palette.mute))
                        .child(format!("{snoozed_count} snoozed ask(s)")),
                )
                .child(
                    bracket_btn("asks-unsnooze", "show snoozed", palette, false, Some(Tone::Warn), false).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.unsnooze_all(cx);
                        }),
                    ),
                ),
        );
    }
    for ask in visible {
        box_col = box_col.child(render_ask_card(app, ask, now, palette, cx));
    }
    Some(box_col)
}

fn render_ask_card(app: &DroverApp, ask: &AskRecord, now: i64, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let ask_id = ask.id.clone();
    let target = match ask.issue {
        Some(n) => format!("{}#{n}", ask.repo),
        None => ask.repo.clone(),
    };
    let age = fmt_age(ask.created_at, now);
    let approval = is_approval_ask(ask);
    let draft = app.ui.ask_drafts.get(&ask_id).cloned().unwrap_or_default();
    let input_target = InputTarget::AskReply(ask_id.clone());
    let focused = app.ui.active_input.as_ref() == Some(&input_target);

    let mut body = card(palette, Some(Tone::Warn))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(ask_card_header(ask, &target, &age, palette, cx))
        .child(
            div()
                .text_size(px(13.0))
                .text_color(hsla(palette.fg))
                .child(ask.question.clone()),
        );

    if !ask.images.is_empty() {
        body = body.child(render_ask_images_row(ask, palette, cx));
    }

    let submitting = app.ui.ask_submitting.contains(&ask_id);
    if approval {
        body = body.child(render_approval_actions(ask, &draft, focused, submitting, palette, cx));
    } else {
        body = body.child(render_option_actions(ask, &draft, focused, submitting, palette, cx));
    }
    body
}

fn ask_card_header(ask: &AskRecord, target: &str, age: &str, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let ask_id = ask.id.clone();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(pill("needs you", hsla(palette.warn)))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hsla(palette.fg))
                        .child(target.to_owned()),
                )
                .when(!ask.kind.is_empty(), |r| {
                    r.child(pill(ask.kind.clone(), hsla(palette.purple)))
                })
                .when(!age.is_empty(), |r| {
                    r.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(hsla(palette.mute))
                            .child(format!("{age} ago")),
                    )
                }),
        )
        .child(
            bracket_btn(
                format!("ask-snooze-{ask_id}"),
                "snooze 15m",
                palette,
                false,
                Some(Tone::Muted),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.snooze_ask(&ask_id, cx);
            })),
        )
}

fn render_ask_images_row(ask: &AskRecord, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut row = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for (idx, img_name) in ask.images.iter().enumerate() {
        let ask_id = ask.id.clone();
        let imgs = ask.images.clone();
        row = row.child(
            bracket_btn(
                format!("ask-img-{ask_id}-{idx}"),
                format!("mockup: {img_name}"),
                palette,
                false,
                Some(Tone::Cyan),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_lightbox(ask_id.clone(), imgs.clone(), idx, cx);
            })),
        );
    }
    row
}

fn render_approval_actions(
    ask: &AskRecord,
    draft: &str,
    focused: bool,
    submitting: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let revise_label = approval_verb_label(&ask.options, ApprovalVerb::Revise);
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(render_approval_buttons(ask, submitting, palette, cx))
        .child(render_ask_reply_row(
            &ask.id,
            draft,
            "what to change…",
            if submitting { "sending…" } else { &revise_label },
            Tone::Warn,
            true,
            focused,
            submitting,
            palette,
            cx,
        ))
}

fn render_approval_buttons(ask: &AskRecord, submitting: bool, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let ask_id = ask.id.clone();
    let approve_label = approval_verb_label(&ask.options, ApprovalVerb::Approve);
    let approve_answer = approval_choice(&ask.options, ApprovalVerb::Approve, "")
        .unwrap_or_else(|| ApprovalVerb::Approve.label().to_owned());
    let park_label = approval_verb_label(&ask.options, ApprovalVerb::Park);
    let park_answer =
        approval_choice(&ask.options, ApprovalVerb::Park, "").unwrap_or_else(|| ApprovalVerb::Park.label().to_owned());
    let id_approve = ask_id.clone();
    let id_park = ask_id.clone();

    let mut actions = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(
            bracket_btn(
                format!("ask-approve-{ask_id}"),
                if submitting { "sending…" } else { &approve_label },
                palette,
                false,
                Some(Tone::Ok),
                submitting,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.submit_ask_answer(&id_approve, &approve_answer, cx);
            })),
        )
        .child(
            bracket_btn(
                format!("ask-park-{ask_id}"),
                if submitting { "sending…" } else { &park_label },
                palette,
                false,
                Some(Tone::Muted),
                submitting,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.submit_ask_answer(&id_park, &park_answer, cx);
            })),
        );

    for pick in approval_extra_options(&ask.options) {
        let id_opt = ask_id.clone();
        let choice = pick.answer;
        actions = actions.child(
            bracket_btn(
                format!("ask-opt-{id_opt}-{}", pick.number),
                format!("{}. {}", pick.number, pick.label),
                palette,
                false,
                Some(Tone::Accent),
                submitting,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.submit_ask_answer(&id_opt, &choice, cx);
            })),
        );
    }
    actions
}

fn render_option_actions(
    ask: &AskRecord,
    draft: &str,
    focused: bool,
    submitting: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let picks = ask_option_picks(&ask.options);
    let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0));
    for pick in &picks {
        let ask_id = ask.id.clone();
        let choice = pick.answer.clone();
        row = row.child(
            bracket_btn(
                format!("ask-opt-{ask_id}-{}", pick.number),
                format!("{}. {}", pick.number, pick.label),
                palette,
                false,
                Some(Tone::Accent),
                submitting,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.submit_ask_answer(&ask_id, &choice, cx);
            })),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .when(!picks.is_empty(), |c| c.child(row))
        .child(render_ask_reply_row(
            &ask.id,
            draft,
            "other…",
            if submitting { "sending…" } else { "send" },
            Tone::Ok,
            false,
            focused,
            submitting,
            palette,
            cx,
        ))
}

#[allow(clippy::too_many_arguments, reason = "shared inline ask reply row builder")]
fn render_ask_reply_row(
    ask_id: &str,
    draft: &str,
    placeholder: &str,
    button_label: &str,
    tone: Tone,
    warn_on_blank: bool,
    focused: bool,
    submitting: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let id_in = ask_id.to_owned();
    let id_send = ask_id.to_owned();
    let disabled = submitting || (!warn_on_blank && draft.trim().is_empty());
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div().flex_1().child(
                text_field_box_with_state(
                    format!("ask-reply-{id_in}"),
                    draft,
                    placeholder,
                    FieldState::from_flags(focused, submitting),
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
                button_label,
                palette,
                false,
                Some(tone),
                disabled,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.submit_ask_reply(&id_send, cx);
            })),
        )
}

/// Renders the persistent 4-tab bottom navigation (`[queue]`, `[events]`, `[lanes]`, `[jobs]`).
pub(crate) fn render_bottom_nav(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut bar = div()
        .w_full()
        .px(px(14.0))
        .py(px(8.0))
        .bg(hsla(palette.bg))
        .border_t_1()
        .border_color(hsla(palette.line))
        .flex()
        .flex_row()
        .items_center()
        .justify_around()
        .gap(px(8.0));

    for (tab, label) in nav_tab_labels(app) {
        let active = !app.ui.prefs.scene_open && app.ui.prefs.tab == tab;
        bar = bar.child(
            bracket_btn(format!("nav-{}", tab.label()), label, palette, active, None, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.select_tab_view(tab, cx);
                },
            )),
        );
    }
    bar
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
    [
        (
            Tab::Queue,
            if open_asks > 0 {
                format!("queue ({open_asks})")
            } else {
                "queue".to_owned()
            },
        ),
        (Tab::Events, "events".to_owned()),
        (Tab::Lanes, "lanes".to_owned()),
        (
            Tab::Jobs,
            if running_jobs > 0 {
                format!("jobs {running_jobs}▶")
            } else {
                "jobs".to_owned()
            },
        ),
    ]
}
