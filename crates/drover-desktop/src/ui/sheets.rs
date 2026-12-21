//! Modal sheet dispatcher, Fleets, Setup / Gaps (`#53`), Settings (`#47`), and Ask mockup Lightbox overlay.

pub(crate) mod inspect;
pub(crate) mod issue;

use std::collections::HashSet;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{Context, Div, FontWeight, Image, ImageFormat, div, img, px};

use crate::model::controller::{ActiveSheet, LightboxState, SettingsSheetState};
use crate::model::fmt::ops::{SetupFilter, normalize_setup};
use crate::model::fmt::{Tone, fmt_age, now_unix_secs};
use crate::model::theme::{PackId, Palette, SchemeId};

use super::DroverApp;
use super::input::{InputTarget, text_field_box};
use super::style::{bracket_btn, card, empty_line, hsla, pill, section_heading, tone_hsla};

/// Renders the active modal sheet over a translucent backdrop scrim, if any.
pub(crate) fn render_active_sheet(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Option<Div> {
    let sheet = app.ui.sheet.as_ref()?;
    let title = sheet_title(sheet);
    let body = match sheet {
        ActiveSheet::Issue(st) => issue::render_issue_sheet(app, st, palette, cx),
        ActiveSheet::NewIssue(st) => issue::render_new_issue_sheet(app, st, palette, cx),
        ActiveSheet::Backlog(st) => issue::render_backlog_sheet(app, st, palette, cx),
        ActiveSheet::Fleets => render_fleets_sheet(app, palette, cx),
        ActiveSheet::Limits { signed_out_expanded } => {
            inspect::render_limits_sheet(app, signed_out_expanded, palette, cx)
        }
        ActiveSheet::Setup { filter, busy } => render_setup_sheet(app, *filter, *busy, palette, cx),
        ActiveSheet::Event(st) => inspect::render_event_sheet(st, palette, cx),
        ActiveSheet::LaneTail(st) => inspect::render_lane_tail_sheet(app, st, palette, cx),
        ActiveSheet::JobDetail { repo, job } => inspect::render_job_detail_sheet(app, repo, job, palette, cx),
        ActiveSheet::Settings(st) => render_settings_sheet(app, st, palette, cx),
    };

    Some(
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(hsla(palette.scrim))
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(
                div()
                    .w(px(760.0))
                    .max_w_full()
                    .max_h_full()
                    .rounded(px(8.0))
                    .bg(hsla(palette.bg))
                    .border_1()
                    .border_color(hsla(palette.edge))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(render_sheet_header(&title, palette, cx))
                    .child(
                        div()
                            .id("sheet-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .p(px(14.0))
                            .child(body),
                    ),
            ),
    )
}

fn sheet_title(sheet: &ActiveSheet) -> String {
    match sheet {
        ActiveSheet::Issue(s) => format!("{}#{}", s.repo, s.number),
        ActiveSheet::NewIssue(_) => "new issue".to_owned(),
        ActiveSheet::Backlog(b) => format!("backlog · {}", b.repo),
        ActiveSheet::Fleets => "fleets".to_owned(),
        ActiveSheet::Limits { .. } => "limits & barn".to_owned(),
        ActiveSheet::Setup { .. } => "setup · readiness gaps".to_owned(),
        ActiveSheet::Event(e) => format!("event #{} · {}", e.event.seq, e.event.kind),
        ActiveSheet::LaneTail(l) => format!("lane · {}", l.name),
        ActiveSheet::JobDetail { repo, job } => format!("job · {repo}/{job}"),
        ActiveSheet::Settings(_) => "settings".to_owned(),
    }
}

fn render_sheet_header(title: &str, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    div()
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .bg(hsla(palette.card))
        .border_b_1()
        .border_color(hsla(palette.line))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.fg))
                .child(title.to_owned()),
        )
        .child(
            bracket_btn("sheet-close", "close (esc)", palette, false, Some(Tone::Muted), false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.close_sheet();
                    cx.notify();
                },
            )),
        )
}

fn render_fleets_sheet(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let repos = app
        .ui
        .board
        .snapshot
        .status
        .as_ref()
        .map_or(&[][..], |s| s.repos.as_slice());
    if repos.is_empty() {
        return div().child(empty_line("no repositories configured on this server", palette));
    }
    let mut col = div().flex().flex_col().gap(px(8.0));
    for r in repos {
        col = col.child(render_fleet_repo_card(r, palette, cx));
    }
    col
}

fn render_fleet_repo_card(r: &drover_client::RepoStatus, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let name = r.name.clone();
    let paused = r.paused;
    let meta = format!(
        "{} · {} · in-flight {}/{} · queued {}",
        r.provider, r.integration, r.in_flight, r.effective_cap, r.queued
    );
    card(palette, None)
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(hsla(palette.fg))
                                .child(r.name.clone()),
                        )
                        .when(paused, |row| row.child(pill("paused", hsla(palette.warn)))),
                )
                .child(div().text_size(px(11.0)).text_color(hsla(palette.mute)).child(meta)),
        )
        .child(
            bracket_btn(
                format!("flt-pause-{name}"),
                if paused { "resume" } else { "pause" },
                palette,
                false,
                Some(if paused { Tone::Ok } else { Tone::Warn }),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let actor = this.ui.effective_actor().to_owned();
                this.backend.set_repo_paused(name.clone(), !paused, actor);
                cx.notify();
            })),
        )
}

fn render_setup_sheet(
    app: &DroverApp,
    filter: SetupFilter,
    busy: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let setup = normalize_setup(app.ui.board.snapshot.setup.as_ref(), &app.ui.board.snapshot.issues);
    let now = now_unix_secs();
    let mut col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(render_setup_header(&setup, now, busy, palette, cx))
        .child(render_setup_filters(filter, palette, cx));

    if !setup.available {
        return col.child(empty_line("setup readiness data unavailable", palette));
    }
    if setup.groups.is_empty() {
        return col.child(empty_line("all repositories passed setup readiness checks", palette));
    }

    for (repo, _, gaps) in setup.groups {
        let shown: Vec<_> = gaps
            .into_iter()
            .filter(|g| match filter {
                SetupFilter::All => true,
                SetupFilter::Required => g.required,
                SetupFilter::Tool => g.scope == "tool",
            })
            .collect();
        if shown.is_empty() {
            continue;
        }
        col = col.child(section_heading(
            format!("{repo} ({})", shown.len()),
            Tone::Warn,
            palette,
        ));
        for g in shown {
            col = col.child(render_setup_gap_card(&g, palette, cx));
        }
    }
    col
}

fn render_setup_header(
    setup: &crate::model::fmt::ops::NormalizedSetup,
    now: i64,
    busy: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let scanned = setup
        .scanned_at
        .map_or_else(String::new, |ts| format!(" · scanned {} ago", fmt_age(ts, now)));
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(div().text_size(px(12.0)).text_color(hsla(palette.fg)).child(format!(
            "{} gaps ({} required, {} optional) across {} repos{scanned}",
            setup.total, setup.required, setup.optional, setup.scanned_repos
        )))
        .child(
            bracket_btn(
                "setup-refresh",
                if busy { "refreshing…" } else { "refresh" },
                palette,
                false,
                Some(Tone::Cyan),
                busy,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                let sheet_id = if let Some(ActiveSheet::Setup { busy, .. }) = &mut this.ui.sheet
                    && !*busy
                {
                    *busy = true;
                    this.ui.current_sheet_id()
                } else {
                    None
                };
                if sheet_id.is_some() {
                    this.backend.refresh_setup(sheet_id);
                    cx.notify();
                }
            })),
        )
}

fn render_setup_filters(filter: SetupFilter, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let filters = [
        ("all", SetupFilter::All),
        ("required", SetupFilter::Required),
        ("tool", SetupFilter::Tool),
    ];
    let mut frow = div().flex().flex_row().gap(px(6.0));
    for (lbl, kind) in filters {
        frow = frow.child(
            bracket_btn(format!("sf-{lbl}"), lbl, palette, filter == kind, None, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    if let Some(ActiveSheet::Setup { filter: f, .. }) = &mut this.ui.sheet {
                        *f = kind;
                    }
                    cx.notify();
                },
            )),
        );
    }
    frow
}

fn render_setup_gap_card(
    g: &crate::model::fmt::ops::NormalizedGap,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let tone = if g.required { Tone::Warn } else { Tone::Muted };
    let mut top = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(pill(g.status, tone_hsla(palette, tone)))
        .when(!g.feature.is_empty(), |r| {
            r.child(pill(g.feature.clone(), hsla(palette.purple)))
        })
        .child(
            div()
                .text_size(px(12.0))
                .text_color(hsla(palette.fg))
                .child(g.gap.clone()),
        );
    if let Some((ir, inum)) = g.linked_issue.clone() {
        top = top.child(
            bracket_btn(
                format!("gap-iss-{}-{inum}", g.id),
                format!("{ir}#{inum}"),
                palette,
                false,
                Some(Tone::Cyan),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_issue_detail(&ir, inum, cx);
            })),
        );
    }
    card(palette, None)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(top)
        .when(!g.fix.is_empty(), |c| {
            c.child(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(palette.mute))
                    .child(g.fix.clone()),
            )
        })
}

fn render_settings_sheet(
    app: &DroverApp,
    st: &SettingsSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let mut col = div().w_full().flex().flex_col().gap(px(10.0));
    col = col.child(render_settings_connection(app, st, palette, cx));
    col = col.child(render_settings_quick_links(app, palette, cx));
    col = col.child(render_settings_schemes(app, st.schemes_expanded, palette, cx));
    col = col.child(render_settings_packs(app, palette, cx));
    col.child(render_settings_updates(&app.ui.update, palette, cx))
}

fn render_settings_connection(
    app: &DroverApp,
    st: &SettingsSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(section_heading("connection", Tone::Accent, palette))
        .child(
            text_field_box(
                "set-url",
                &st.url,
                "server URL (http://127.0.0.1:7780)",
                app.ui.active_input == Some(InputTarget::SettingsUrl),
                false,
                false,
                palette,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.active_input = Some(InputTarget::SettingsUrl);
                cx.notify();
            })),
        )
        .child(render_settings_token_row(app, st, palette, cx))
        .child(
            text_field_box(
                "set-actor",
                &st.actor,
                "actor name (desktop)",
                app.ui.active_input == Some(InputTarget::SettingsActor),
                false,
                false,
                palette,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.active_input = Some(InputTarget::SettingsActor);
                cx.notify();
            })),
        )
        .when_some(st.error.clone(), |c, err| {
            c.child(div().text_size(px(11.0)).text_color(hsla(palette.bad)).child(err))
        })
        .child(
            bracket_btn("set-save", "connect & save", palette, false, Some(Tone::Ok), false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.submit_settings(cx);
                },
            )),
        )
}

fn render_settings_token_row(
    app: &DroverApp,
    st: &SettingsSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let same_origin = drover_client::same_server_origin(app.ui.effective_server_url(), &st.url);
    let has_existing = app.ui.active_token().is_some();
    let has_token_for_target = app.ui.token_for_url(&st.url).is_some();
    let placeholder = if !same_origin {
        "bearer token for new server (optional, session-only)"
    } else if has_existing && st.clear_token {
        "bearer token (will be cleared on connect)"
    } else if has_existing {
        "bearer token (set for this server — type to replace)"
    } else {
        "bearer token (optional, session-only)"
    };
    let show_clear_toggle = has_token_for_target && st.token.trim().is_empty();
    let toggle_label = if st.clear_token { "keep token" } else { "clear token" };
    let toggle_tone = if st.clear_token { Tone::Muted } else { Tone::Warn };

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(
            div().flex_1().child(
                text_field_box(
                    "set-token",
                    &st.token,
                    placeholder,
                    app.ui.active_input == Some(InputTarget::SettingsToken),
                    false,
                    true,
                    palette,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.active_input = Some(InputTarget::SettingsToken);
                    cx.notify();
                })),
            ),
        )
        .when(show_clear_toggle, |row| {
            row.child(
                bracket_btn(
                    "set-token-clear",
                    toggle_label,
                    palette,
                    st.clear_token,
                    Some(toggle_tone),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(ActiveSheet::Settings(cur)) = &mut this.ui.sheet {
                        cur.clear_token = !cur.clear_token;
                    }
                    cx.notify();
                })),
            )
        })
}

fn render_settings_quick_links(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let setup = normalize_setup(app.ui.board.snapshot.setup.as_ref(), &app.ui.board.snapshot.issues);
    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .gap(px(8.0))
        .child(
            bracket_btn(
                "set-open-limits",
                "limits & barn →",
                palette,
                false,
                Some(Tone::Cyan),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_sheet(ActiveSheet::Limits {
                    signed_out_expanded: HashSet::new(),
                });
                cx.notify();
            })),
        )
        .child(
            bracket_btn(
                "set-open-setup",
                format!("setup · {} gaps →", setup.total),
                palette,
                false,
                Some(Tone::Warn),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_sheet(ActiveSheet::Setup {
                    filter: SetupFilter::All,
                    busy: false,
                });
                cx.notify();
            })),
        )
}

fn render_settings_schemes(app: &DroverApp, expanded: bool, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let chevron = if expanded { "▾" } else { "▸" };
    let cur = app.ui.prefs.scheme;
    let mut col = div().flex().flex_col().gap(px(6.0)).child(
        div()
            .id("set-schemes-toggle")
            .cursor_pointer()
            .text_size(px(12.0))
            .font_weight(FontWeight::BOLD)
            .text_color(hsla(palette.accent))
            .child(format!("{chevron} colour scheme · {} (16 available)", cur.label()))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(ActiveSheet::Settings(s)) = &mut this.ui.sheet {
                    s.schemes_expanded = !s.schemes_expanded;
                }
                cx.notify();
            })),
    );
    if expanded {
        let mut grid = div().flex().flex_row().flex_wrap().gap(px(6.0));
        for scheme in SchemeId::ALL {
            let active = app.ui.prefs.scheme == scheme;
            grid = grid.child(
                bracket_btn(
                    format!("sch-{}", scheme.id()),
                    scheme.label(),
                    palette,
                    active,
                    None,
                    false,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ui.prefs.scheme = scheme;
                    this.persist_prefs();
                    cx.notify();
                })),
            );
        }
        col = col.child(grid);
    }
    col
}

fn render_settings_packs(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut row = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for pack in PackId::ALL {
        let active = app.ui.prefs.pack == pack;
        row = row.child(
            bracket_btn(
                format!("pack-{}", pack.id()),
                pack.id(),
                palette,
                active,
                Some(Tone::Purple),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.set_pack(pack, cx);
            })),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(section_heading("sprite & scene pack", Tone::Purple, palette))
        .child(row)
}

fn render_settings_updates(
    state: &crate::model::updater::UpdateState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let build = crate::model::updater::BuildInfo::current().display_version();
    let header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(section_heading("app updates", Tone::Accent, palette))
        .child(pill(format!("v{build}"), hsla(palette.mute)));
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .pt(px(8.0))
        .border_t_1()
        .border_color(hsla(palette.line))
        .child(header)
        .child(render_updates_body(state, palette, cx))
}

fn render_updates_body(
    state: &crate::model::updater::UpdateState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    use crate::model::updater::UpdateState;

    let check_btn = |id: &'static str, label: &'static str, cx: &mut Context<DroverApp>| {
        bracket_btn(id, label, palette, false, Some(Tone::Cyan), false)
            .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx)))
    };
    match state {
        UpdateState::Idle => render_update_row(
            "checks GitHub Releases (jirathip-dev/drover-ui)",
            hsla(palette.mute),
            Some(check_btn("upd-check", "check for updates", cx)),
        ),
        UpdateState::Checking => render_update_row("checking GitHub Releases…", hsla(palette.mute), None),
        UpdateState::UpToDate { latest_tag } => {
            let text = latest_tag
                .as_deref()
                .map_or_else(|| "✓ up to date".to_owned(), |t| format!("✓ up to date ({t})"));
            render_update_row(
                &text,
                hsla(palette.ok),
                Some(check_btn("upd-recheck", "check again", cx)),
            )
        }
        UpdateState::Available(update) => render_available_update_row(update, palette, cx),
        UpdateState::Installing { tag, stage } => render_update_row(
            &format!("updating to {tag}: {}", stage.label()),
            hsla(palette.warn),
            None,
        ),
        UpdateState::Restarting { tag } => {
            render_update_row(&format!("✓ installed {tag}, relaunching…"), hsla(palette.ok), None)
        }
        UpdateState::Error(msg) => div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(palette.bad))
                    .child(msg.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_end()
                    .child(check_btn("upd-retry", "retry check", cx)),
            ),
    }
}

fn render_available_update_row(
    update: &crate::model::updater::AvailableUpdate,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let upd = update.clone();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(12.0))
                .text_color(hsla(palette.accent))
                .child(format!("update available: {}", update.tag)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap(px(6.0))
                .child(
                    bracket_btn(
                        "upd-install",
                        "install & relaunch",
                        palette,
                        true,
                        Some(Tone::Ok),
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.install_update(upd.clone(), cx))),
                )
                .child(
                    bracket_btn("upd-recheck-avail", "recheck", palette, false, Some(Tone::Muted), false)
                        .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx))),
                ),
        )
}

fn render_update_row(message: &str, color: gpui::Hsla, action: Option<gpui::Stateful<Div>>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(div().text_size(px(11.0)).text_color(color).child(message.to_owned()))
        .when_some(action, ParentElement::child)
}

/// Renders the Ask mockup image Lightbox overlay when active.
pub(crate) fn render_lightbox(lb: &LightboxState, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let name = lb.current_image().unwrap_or("image");
    let count_lbl = format!("{} ({}/{})", name, lb.index + 1, lb.images.len().max(1));
    let single = lb.images.len() <= 1;

    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(hsla(palette.scrim))
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.0))
        .child(
            card(palette, Some(Tone::Cyan))
                .max_w(px(780.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(div().text_size(px(12.0)).text_color(hsla(palette.fg)).child(count_lbl))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(6.0))
                                .child(
                                    bracket_btn("lb-prev", "←", palette, false, None, single).on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if !single {
                                                this.step_lightbox(-1, cx);
                                            }
                                        },
                                    )),
                                )
                                .child(
                                    bracket_btn("lb-next", "→", palette, false, None, single).on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            if !single {
                                                this.step_lightbox(1, cx);
                                            }
                                        },
                                    )),
                                )
                                .child(
                                    bracket_btn("lb-close", "close", palette, false, Some(Tone::Muted), false)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.ui.lightbox = None;
                                            cx.notify();
                                        })),
                                ),
                        ),
                )
                .child(render_lightbox_body(lb, name, palette)),
        )
}

fn render_lightbox_body(lb: &LightboxState, name: &str, palette: &Palette) -> gpui::AnyElement {
    if lb.loading {
        empty_line("loading attachment…", palette)
    } else if let Some(err) = &lb.error {
        div()
            .text_size(px(12.0))
            .text_color(hsla(palette.bad))
            .child(err.clone())
            .into_any_element()
    } else if let Some(bytes) = lb.loaded.get(name) {
        let fmt = detect_image_format(bytes, name);
        let image = Arc::new(Image::from_bytes(fmt, bytes.clone()));
        img(image).max_w(px(720.0)).max_h(px(480.0)).into_any_element()
    } else {
        empty_line("no image bytes loaded", palette)
    }
}

fn detect_image_format(bytes: &[u8], name: &str) -> ImageFormat {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        ImageFormat::Png
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        ImageFormat::Jpeg
    } else if bytes.starts_with(b"GIF8") {
        ImageFormat::Gif
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        ImageFormat::Webp
    } else if name.to_ascii_lowercase().ends_with(".svg") {
        ImageFormat::Svg
    } else {
        ImageFormat::Png
    }
}
