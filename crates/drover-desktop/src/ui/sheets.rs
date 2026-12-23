pub(crate) mod inspect;
pub(crate) mod issue;

use std::collections::HashSet;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{Context, Div, Image, ImageFormat, div, img, px};

use crate::model::controller::{ActiveSheet, LightboxState, SettingsSheetState, ToastPlace};
use crate::model::fmt::ops::{SetupFilter, normalize_setup};
use crate::model::fmt::{Tone, fmt_age, now_unix_secs};
use crate::model::theme::{Palette, SchemeId};

use super::DroverApp;
use super::input::{InputTarget, text_field_box};
use super::style::{
    between, bold, bracket_btn, btn, card, chip, col, empty_line, fg, fg_bold, hsla, muted, pill, row, section_heading,
    tone_hsla, toned, wrap_row,
};
use super::style::{glyph, list_row};
use drover_client::icons::Icon;

fn scrim_overlay(id: &'static str, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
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
                .absolute()
                .inset_0()
                .id(id)
                .on_click(cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.ui.dismiss();
                    cx.notify();
                })),
        )
}

pub(super) fn render_discard(palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    scrim_overlay("discard-outside", palette, cx).child(
        col(14.)
            .w(px(340.))
            .max_w_full()
            .occlude()
            .p(px(18.))
            .rounded(px(12.))
            .bg(hsla(palette.bg))
            .child(fg_bold("Discard unsaved changes?", 15., palette))
            .child(
                between(8.)
                    .child(
                        btn("keep-editing", "Keep editing", palette, Some(Tone::Accent)).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.ui.confirm_discard = false;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        btn("discard", "Discard", palette, Some(Tone::Bad)).on_click(cx.listener(|this, _, _, cx| {
                            if !this.ui.submitted() {
                                this.ui.close_sheet();
                            }
                            cx.notify();
                        })),
                    ),
            ),
    )
}

fn sheet_body(app: &DroverApp, sheet: &ActiveSheet, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    match sheet {
        ActiveSheet::Issue(st) => issue::render_issue_sheet(app, st, palette, cx),
        ActiveSheet::NewIssue(st) => issue::render_new_issue_sheet(app, st, palette, cx),
        ActiveSheet::Backlog(st) => issue::render_backlog_sheet(app, st, palette, cx),
        ActiveSheet::Fleets => render_fleets_sheet(app, palette, cx),
        ActiveSheet::View => super::queue::render_view_sheet(app, palette, cx),
        ActiveSheet::Jobs => super::jobs::render_jobs_sheet(app, palette, cx),
        ActiveSheet::Requests => super::shell::render_asks_banner(app, palette, cx)
            .unwrap_or_else(|| div().child(empty_line("No open requests", palette))),
        ActiveSheet::Limits { signed_out_expanded } => col(12.)
            .child(super::queue::render_stats_grid(app, now_unix_secs(), palette, cx))
            .child(
                super::style::host_strip_summary(app.ui.board.snapshot.status.as_ref())
                    .into_iter()
                    .fold(wrap_row(10.), |r, (label, tone)| {
                        r.child(toned(label, 12., tone, palette))
                    }),
            )
            .child(inspect::render_limits_sheet(app, signed_out_expanded, palette, cx)),
        ActiveSheet::Setup { filter, busy } => render_setup_sheet(app, *filter, *busy, palette, cx),
        ActiveSheet::Event(st) => inspect::render_event_sheet(st, palette, cx),
        ActiveSheet::LaneTail(st) => inspect::render_lane_tail_sheet(app, st, palette, cx),
        ActiveSheet::JobDetail { repo, job } => inspect::render_job_detail_sheet(app, repo, job, palette, cx),
        ActiveSheet::Settings(st) => render_settings_sheet(app, st, palette, cx),
    }
}

pub(crate) fn render_active_sheet(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Option<Div> {
    let sheet = app.ui.sheet.as_ref()?;
    let title = sheet_title(sheet);
    let log = matches!(sheet, ActiveSheet::LaneTail(_));
    let body = sheet_body(app, sheet, palette, cx);
    Some(
        scrim_overlay("sheet-outside", palette, cx).child(
            div()
                .occlude()
                .w(px(if matches!(sheet, ActiveSheet::View) { 460. } else { 760. }))
                .when(log, |s| s.h(px(730.)))
                .max_w_full()
                .max_h_full()
                .rounded(px(8.0))
                .bg(hsla(palette.bg))
                .border_1()
                .border_color(hsla(palette.edge))
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(render_sheet_header(
                    sheet,
                    &title,
                    !app.ui.sheet_parents.is_empty(),
                    palette,
                    cx,
                ))
                .when_some(
                    super::shell::render_toast(app, ToastPlace::Sheet, palette, cx),
                    ParentElement::child,
                )
                .child(
                    div()
                        .id(("sheet-scroll", app.ui.sheet_id))
                        .flex_1()
                        .min_h(px(0.))
                        .when(!log, gpui::StatefulInteractiveElement::overflow_y_scroll)
                        .p(px(drover_client::presentation::fleet::SHEET_SPACE))
                        .child(body),
                ),
        ),
    )
}

fn sheet_title(sheet: &ActiveSheet) -> String {
    match sheet {
        ActiveSheet::Issue(s) => format!("{}#{}", s.repo, s.number),
        ActiveSheet::NewIssue(_) => "New issue".to_owned(),
        ActiveSheet::Backlog(b) => format!("Backlog · {}", b.repo),
        ActiveSheet::Fleets => "Repositories".to_owned(),
        ActiveSheet::View => "View options".to_owned(),
        ActiveSheet::Requests => "Needs you".to_owned(),
        ActiveSheet::Jobs => "Jobs".to_owned(),
        ActiveSheet::Limits { .. } => "Fleet status".to_owned(),
        ActiveSheet::Setup { .. } => "Setup · readiness gaps".to_owned(),
        ActiveSheet::Event(e) => format!("Event #{} · {}", e.event.seq, e.event.kind),
        ActiveSheet::LaneTail(_) => "Lane".to_owned(),
        ActiveSheet::JobDetail { repo, job } => format!("Job · {repo}/{job}"),
        ActiveSheet::Settings(_) => "Settings".to_owned(),
    }
}

fn render_sheet_header(
    sheet: &ActiveSheet,
    title: &str,
    nested: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    between(8.0)
        .w_full()
        .px(px(14.0))
        .py(px(10.0))
        .bg(hsla(palette.card))
        .border_b_1()
        .border_color(hsla(palette.line))
        .child(
            row(8.)
                .child(glyph(
                    match sheet {
                        ActiveSheet::Issue(_) | ActiveSheet::NewIssue(_) => Icon::Queue,
                        ActiveSheet::Backlog(_) => Icon::Inbox,
                        ActiveSheet::Fleets => Icon::Repo,
                        ActiveSheet::Setup { .. } | ActiveSheet::Limits { .. } => Icon::Setup,
                        ActiveSheet::Event(_) => Icon::Events,
                        ActiveSheet::LaneTail(_) => Icon::Lanes,
                        ActiveSheet::Jobs | ActiveSheet::JobDetail { .. } => Icon::Jobs,
                        ActiveSheet::View => Icon::Ops,
                        ActiveSheet::Requests => Icon::Alert,
                        ActiveSheet::Settings(_) => Icon::Settings,
                    },
                    hsla(palette.mute),
                    16.,
                ))
                .child(fg_bold(title.to_owned(), 15.0, palette)),
        )
        .child(
            btn(
                "sheet-close",
                if nested { "‹ Back" } else { "Close  ⎋" },
                palette,
                Some(Tone::Muted),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.dismiss();
                cx.notify();
            })),
        )
}

pub(super) fn sheet_search(
    app: &DroverApp,
    placeholder: &'static str,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    text_field_box(
        "sheet-search",
        &app.ui.sheet_search,
        placeholder,
        app.ui.active_input == Some(InputTarget::SheetSearch),
        false,
        false,
        palette,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.ui.active_input = Some(InputTarget::SheetSearch);
        cx.notify();
    }))
}

fn render_fleets_sheet(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let query = app.ui.sheet_search.trim().to_lowercase();
    let mut stack = col(4.).child(sheet_search(app, "Find repository", palette, cx)).child(
        btn("clear-repo", "All repos", palette, Some(Tone::Accent)).on_click(cx.listener(|this, _, _, cx| {
            this.ui.clear_repo_filter();
            this.ui.close_sheet();
            cx.notify();
        })),
    );
    let group = |r: &drover_client::RepoStatus| {
        if r.paused {
            "Paused"
        } else if super::queue::has_work(app, r) {
            "Active"
        } else {
            "Idle"
        }
    };
    for label in ["Active", "Idle", "Paused"] {
        let mut repos = app
            .ui
            .known_repos()
            .iter()
            .filter(|r| group(r) == label && r.name.to_lowercase().contains(&query))
            .peekable();
        if repos.peek().is_some() {
            stack = stack.child(section_heading(label, Tone::Muted, palette));
        }
        for repo in repos {
            stack = stack.child(repo_choice(repo, palette, cx));
        }
    }
    stack
}

fn repo_choice(r: &drover_client::RepoStatus, palette: &Palette, cx: &mut Context<DroverApp>) -> gpui::Stateful<Div> {
    let (name, paused) = (r.name.clone(), r.paused);
    let select = name.clone();
    let counts = format!("{} in progress · {} queued", r.in_flight, r.queued);
    let meta = [r.provider.as_str(), r.integration.as_str(), counts.as_str()]
        .into_iter()
        .filter(|value| !value.trim().is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let (lbl, tone) = if paused {
        ("Resume", Tone::Ok)
    } else {
        ("Pause", Tone::Warn)
    };
    list_row(format!("repo-item-{name}"), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.ui.set_repo_filter(&select);
            this.ui.close_sheet();
            cx.notify();
        }))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            col(3.0)
                .child(
                    row(6.0)
                        .child(fg_bold(r.name.clone(), 13.0, palette))
                        .when(paused, |rw| rw.child(pill("paused", hsla(palette.warn)))),
                )
                .child(muted(meta, 11.0, palette)),
        )
        .child(
            btn(format!("flt-pause-{name}"), lbl, palette, Some(tone)).on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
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
    let mut stack = col(8.0)
        .child(render_setup_header(&setup, now, busy, palette, cx))
        .child(render_setup_filters(filter, palette, cx));

    if !setup.available {
        return stack.child(empty_line("setup readiness data unavailable", palette));
    }
    if setup.groups.is_empty() {
        return stack.child(empty_line("all repositories passed setup readiness checks", palette));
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
        if !shown.is_empty() {
            stack = stack.child(section_heading(
                format!("{repo} ({})", shown.len()),
                Tone::Warn,
                palette,
            ));
            for g in shown {
                stack = stack.child(render_setup_gap_card(&g, palette, cx));
            }
        }
    }
    stack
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
    between(8.0)
        .child(fg(
            format!(
                "{} gaps ({} required, {} optional) across {} repos{scanned}",
                setup.total, setup.required, setup.optional, setup.scanned_repos
            ),
            12.0,
            palette,
        ))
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
    [
        ("all", SetupFilter::All),
        ("required", SetupFilter::Required),
        ("tool", SetupFilter::Tool),
    ]
    .into_iter()
    .fold(row(6.0), |r, (lbl, kind)| {
        r.child(
            chip(format!("sf-{lbl}"), lbl, palette, filter == kind).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(ActiveSheet::Setup { filter: f, .. }) = &mut this.ui.sheet {
                    *f = kind;
                }
                cx.notify();
            })),
        )
    })
}

fn render_setup_gap_card(
    g: &crate::model::fmt::ops::NormalizedGap,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let tone = if g.required { Tone::Warn } else { Tone::Muted };
    let mut top = wrap_row(6.0)
        .child(pill(g.status, tone_hsla(palette, tone)))
        .when(!g.feature.is_empty(), |r| {
            r.child(pill(g.feature.clone(), hsla(palette.purple)))
        })
        .child(fg(g.gap.clone(), 12.0, palette));
    if let Some((ir, inum)) = g.linked_issue.clone() {
        top = top.child(
            btn(
                format!("gap-iss-{}-{inum}", g.id),
                format!("{ir}#{inum}"),
                palette,
                Some(Tone::Cyan),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_issue_detail(&ir, inum, cx))),
        );
    }
    card(palette, None)
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(top)
        .when(!g.fix.is_empty(), |c| c.child(muted(g.fix.clone(), 11.0, palette)))
}

fn render_settings_sheet(
    app: &DroverApp,
    st: &SettingsSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    col(10.0)
        .child(render_settings_connection(app, st, palette, cx))
        .child(render_settings_quick_links(app, palette, cx))
        .child(render_settings_schemes(app, st.schemes_expanded, palette, cx))
        .child(render_settings_updates(&app.ui.update, palette, cx))
}

fn render_settings_connection(
    app: &DroverApp,
    st: &SettingsSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let field = |id, val: &str, ph, target: InputTarget, cx: &mut Context<DroverApp>| {
        let focused = app.ui.active_input.as_ref() == Some(&target);
        text_field_box(id, val, ph, focused, false, false, palette).on_click(cx.listener(move |this, _, _, cx| {
            this.ui.active_input = Some(target.clone());
            cx.notify();
        }))
    };
    col(6.0)
        .child(section_heading("connection", Tone::Accent, palette))
        .child(field(
            "set-url",
            &st.url,
            "server URL (http://127.0.0.1:7780)",
            InputTarget::SettingsUrl,
            cx,
        ))
        .child(render_settings_token_row(app, st, palette, cx))
        .child(field(
            "set-actor",
            &st.actor,
            "actor name (desktop)",
            InputTarget::SettingsActor,
            cx,
        ))
        .when_some(st.error.clone(), |c, err| c.child(toned(err, 11.0, Tone::Bad, palette)))
        .child(
            btn("set-save", "connect & save", palette, Some(Tone::Ok))
                .on_click(cx.listener(|this, _, _, cx| this.submit_settings(cx))),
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
    let placeholder = if !same_origin {
        "bearer token for new server (optional, session-only)"
    } else if has_existing && st.clear_token {
        "bearer token (will be cleared on connect)"
    } else if has_existing {
        "bearer token (set for this server — type to replace)"
    } else {
        "bearer token (optional, session-only)"
    };
    let show_clear = app.ui.token_for_url(&st.url).is_some() && st.token.trim().is_empty();
    let (toggle_lbl, toggle_tone) = if st.clear_token {
        ("keep token", Tone::Muted)
    } else {
        ("clear token", Tone::Warn)
    };

    row(6.0)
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
        .when(show_clear, |r| {
            r.child(
                bracket_btn(
                    "set-token-clear",
                    toggle_lbl,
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
    wrap_row(8.0)
        .child(
            btn("set-open-limits", "Limits & usage →", palette, Some(Tone::Cyan)).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.open_sheet(ActiveSheet::Limits {
                        signed_out_expanded: HashSet::new(),
                    });
                    cx.notify();
                },
            )),
        )
        .child(
            btn(
                "set-open-setup",
                format!("setup · {} gaps →", setup.total),
                palette,
                Some(Tone::Warn),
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
    let mut stack = col(6.0).child(
        bold(
            format!("{chevron} colour scheme · {}", app.ui.prefs.scheme.label()),
            12.0,
            hsla(palette.accent),
        )
        .id("set-schemes-toggle")
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| {
            if let Some(ActiveSheet::Settings(s)) = &mut this.ui.sheet {
                s.schemes_expanded = !s.schemes_expanded;
            }
            cx.notify();
        })),
    );
    if expanded {
        let grid = SchemeId::ALL.into_iter().fold(wrap_row(6.0), |g, scheme| {
            g.child(
                chip(
                    format!("sch-{}", scheme.id()),
                    scheme.label(),
                    palette,
                    app.ui.prefs.scheme == scheme,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ui.prefs.scheme = scheme;
                    this.persist_prefs();
                    cx.notify();
                })),
            )
        });
        stack = stack.child(grid);
    }
    stack
}

fn render_settings_updates(
    state: &crate::model::updater::UpdateState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let build = crate::model::updater::BuildInfo::current().display_version();
    col(6.0)
        .pt(px(8.0))
        .border_t_1()
        .border_color(hsla(palette.line))
        .child(
            between(8.0)
                .child(section_heading("app updates", Tone::Accent, palette))
                .child(pill(format!("v{build}"), hsla(palette.mute))),
        )
        .child(render_updates_body(state, palette, cx))
}

fn render_updates_body(
    state: &crate::model::updater::UpdateState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    use crate::model::updater::UpdateState;

    let check_btn = |id: &'static str, label: &'static str, cx: &mut Context<DroverApp>| {
        btn(id, label, palette, Some(Tone::Cyan)).on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx)))
    };
    let row_msg = |msg: String, tone: Tone, action: Option<gpui::Stateful<Div>>| {
        between(8.0)
            .child(toned(msg, 11.0, tone, palette))
            .when_some(action, ParentElement::child)
    };
    match state {
        UpdateState::Idle => row_msg(
            "checks GitHub Releases (jirathip-dev/drover-ui)".to_owned(),
            Tone::Muted,
            Some(check_btn("upd-check", "check for updates", cx)),
        ),
        UpdateState::Checking => row_msg("checking GitHub Releases…".to_owned(), Tone::Muted, None),
        UpdateState::UpToDate { latest_tag } => {
            let text = latest_tag
                .as_deref()
                .map_or_else(|| "✓ up to date".to_owned(), |t| format!("✓ up to date ({t})"));
            row_msg(text, Tone::Ok, Some(check_btn("upd-recheck", "check again", cx)))
        }
        UpdateState::Available(update) => render_available_update_row(update, palette, cx),
        UpdateState::Installing { tag, stage } => {
            row_msg(format!("updating to {tag}: {}", stage.label()), Tone::Warn, None)
        }
        UpdateState::Restarting { tag } => row_msg(format!("✓ installed {tag}, relaunching…"), Tone::Ok, None),
        UpdateState::Error(msg) => col(6.0).child(toned(msg.clone(), 11.0, Tone::Bad, palette)).child(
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
    between(8.0)
        .child(toned(
            format!("update available: {}", update.tag),
            12.0,
            Tone::Accent,
            palette,
        ))
        .child(
            row(6.0)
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
                    btn("upd-recheck-avail", "recheck", palette, Some(Tone::Muted))
                        .on_click(cx.listener(|this, _, _, cx| this.check_for_updates(cx))),
                ),
        )
}

pub(crate) fn render_lightbox(lb: &LightboxState, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let name = lb.current_image().unwrap_or("image");
    let count_lbl = format!("{} ({}/{})", name, lb.index + 1, lb.images.len().max(1));
    let single = lb.images.len() <= 1;

    scrim_overlay("lightbox-outside", palette, cx).child(
        card(palette, Some(Tone::Cyan))
            .occlude()
            .w(px(760.0))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                between(8.0).child(fg(count_lbl, 12.0, palette)).child(
                    row(6.0)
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
                            btn("lb-close", "close", palette, Some(Tone::Muted)).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.ui.lightbox = None;
                                    cx.notify();
                                },
                            )),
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
        toned(err.clone(), 12.0, Tone::Bad, palette).into_any_element()
    } else if let Some(bytes) = lb.loaded.get(name) {
        let image = Arc::new(Image::from_bytes(detect_image_format(bytes, name), bytes.clone()));
        img(image)
            .w_full()
            .h(px(420.0))
            .max_h_full()
            .object_fit(gpui::ObjectFit::Contain)
            .into_any_element()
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
