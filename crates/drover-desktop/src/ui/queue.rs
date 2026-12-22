use std::collections::{HashMap, HashSet};

use drover_client::{FleetIssue, QueueEntry, RecentDoneItem, RepoStatus};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Div, div, px};

use crate::model::controller::{ActiveSheet, QueueFilter};
use crate::model::fmt::board::{
    QueueSegment, RankedQueueEntry, group_queue_segments, partition_queue_sections, recent_done_items, stage_tone,
};
use crate::model::fmt::ops::{SetupFilter, normalize_setup};
use crate::model::fmt::{Tone, done_window_label, fmt_age, now_unix_secs, queue_key};
use crate::model::theme::Palette;

use super::DroverApp;
use super::input::{InputTarget, text_field_box};
use super::style::{
    between, bold, bracket_btn, btn, card, chip, col, empty_line, fg, fg_bold, host_strip_summary, hsla, list_row,
    muted, pill, row, section_heading, setup_badge_spec, spark_bars, tone_hsla, toned, wrap_row,
};

pub(crate) fn render_queue_tab(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let now = now_unix_secs();
    let status = app.ui.board.snapshot.status.as_ref();
    let mut body = col(8.0)
        .child(render_queue_header(app, palette, cx))
        .when_some(render_host_strip(status, "q-host-strip", palette, cx), Div::child)
        .child(render_filter_chips(app, palette, cx))
        .child(render_stats_grid(app, now, palette))
        .child(render_search_bar(app, palette, cx));

    if app.ui.queue_filter == QueueFilter::Paused {
        return body.child(render_paused_repos(app, palette, cx));
    }
    if app.ui.dependencies {
        body = body.child(section_heading("Dependencies", Tone::Accent, palette));
        let mut any = false;
        for q in &app.ui.board.snapshot.queue {
            if !q.stage.is_terminal()
                && !q.blocked_by.is_empty()
                && (app.ui.repo_filter.is_empty() || app.ui.repo_filter == q.repo)
            {
                any = true;
                body = body.child(format!("{}#{} waits for {}", q.repo, q.issue, blocker_list(q)));
            }
        }
        if !any {
            body = body.child("No blockers in this view");
        }
    }
    body = add_untracked(body, app, palette, cx);
    body = body
        .child(render_queue_sections(app, now, palette, cx))
        .child(render_done_section(app, now, palette, cx));
    if app.ui.queue_filter == QueueFilter::All {
        body = body.child(render_open_issues_section(app, palette, cx));
    }
    body
}

pub(crate) fn render_setup_badge(
    id: &'static str,
    app: &DroverApp,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Option<gpui::Stateful<Div>> {
    let setup = normalize_setup(app.ui.board.snapshot.setup.as_ref(), &app.ui.board.snapshot.issues);
    let (label, tone) = setup_badge_spec(&setup)?;
    Some(
        btn(id, label, palette, Some(tone)).on_click(cx.listener(|this, _, _, cx| {
            this.ui.open_sheet(ActiveSheet::Setup {
                filter: SetupFilter::All,
                busy: false,
            });
            cx.notify();
        })),
    )
}

fn render_queue_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let busy = app.ui.drive_busy;
    between(8.0).child(fg_bold("Queue", 14.0, palette)).child(
        row(6.0)
            .when_some(render_setup_badge("q-setup-badge", app, palette, cx), Div::child)
            .child(
                btn("q-fleets", "All Repos", palette, None).on_click(cx.listener(|this, _, _, cx| {
                    this.ui.open_sheet(ActiveSheet::Fleets);
                    cx.notify();
                })),
            )
            .child(
                bracket_btn(
                    "q-drive",
                    if busy { "driving…" } else { "drive now" },
                    palette,
                    false,
                    Some(Tone::Ok),
                    busy,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.ui.begin_drive() {
                        let repo = (!this.ui.repo_filter.is_empty()).then(|| this.ui.repo_filter.clone());
                        this.backend.drive(repo);
                        cx.notify();
                    }
                })),
            ),
    )
}

pub(crate) fn render_host_strip(
    status: Option<&drover_client::StatusSnapshot>,
    id: &'static str,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Option<gpui::Stateful<Div>> {
    let parts = host_strip_summary(status);
    if parts.is_empty() {
        return None;
    }
    let strip = parts.into_iter().fold(
        wrap_row(10.0)
            .id(id)
            .w_full()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .bg(hsla(palette.card))
            .border_1()
            .border_color(hsla(palette.line))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_sheet(ActiveSheet::Limits {
                    signed_out_expanded: HashSet::new(),
                });
                cx.notify();
            })),
        |r, (text, tone)| r.child(toned(text, 11.0, tone, palette)),
    );
    Some(strip)
}

fn render_filter_chips(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let repos = app.ui.known_repos();
    let paused_count = repos.iter().filter(|r| r.paused).count();
    let r = add_queue_mode_chips(wrap_row(6.0), app, paused_count, palette, cx);
    let r = add_repo_filter_chips(r, app, repos, palette, cx);
    add_selected_repo_actions(r, app, repos, palette, cx)
}

fn add_queue_mode_chips(
    mut r: Div,
    app: &DroverApp,
    paused_count: usize,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    for (label, mode) in [("all", QueueFilter::All), ("queued", QueueFilter::Queued)] {
        let active = app.ui.queue_filter == mode && app.ui.repo_filter.is_empty();
        r = r.child(
            chip(format!("qf-{label}"), label, palette, active).on_click(cx.listener(move |this, _, _, cx| {
                this.ui.queue_filter = mode;
                this.ui.clear_repo_filter();
                cx.notify();
            })),
        );
    }
    if paused_count > 0 {
        r = r.child(
            bracket_btn(
                "qf-paused",
                format!("paused ({paused_count})"),
                palette,
                app.ui.queue_filter == QueueFilter::Paused,
                Some(Tone::Warn),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.queue_filter = QueueFilter::Paused;
                this.ui.clear_repo_filter();
                cx.notify();
            })),
        );
    }
    layout_choices(r, app, palette, cx)
}

fn layout_choices(row: Div, app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    row.child(
        bracket_btn(
            "dependencies",
            "Dependencies",
            palette,
            app.ui.dependencies,
            None,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.ui.dependencies = !this.ui.dependencies;
            cx.notify();
        })),
    )
    .child(
        bracket_btn(
            "qf-epics",
            if app.ui.prefs.epic_group {
                "epics: on"
            } else {
                "epics: off"
            },
            palette,
            app.ui.prefs.epic_group,
            Some(Tone::Purple),
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.ui.prefs.epic_group = !this.ui.prefs.epic_group;
            this.persist_prefs();
            cx.notify();
        })),
    )
}

pub(super) fn has_work(app: &DroverApp, r: &RepoStatus) -> bool {
    let snap = &app.ui.board.snapshot;
    r.queued > 0
        || r.open_asks > 0
        || !r.external_prs.is_empty()
        || snap
            .queue
            .iter()
            .any(|q| q.repo == r.name && !q.stage.is_terminal() && q.pr_number.is_some())
        || snap
            .lanes
            .iter()
            .any(|l| l.repo.as_ref() == Some(&r.name) && l.is_live())
}

fn add_repo_filter_chips(
    mut r: Div,
    app: &DroverApp,
    repos: &[RepoStatus],
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    for repo in repos
        .iter()
        .filter(|r| !r.paused && (has_work(app, r) || app.ui.repo_filter == r.name))
    {
        let count = app
            .ui
            .board
            .snapshot
            .queue
            .iter()
            .filter(|q| q.repo == repo.name && !q.stage.is_terminal())
            .count();
        let label = if count > 0 {
            format!("{} ({count})", repo.name)
        } else {
            repo.name.clone()
        };
        let name = repo.name.clone();
        r = r.child(
            chip(format!("qrepo-{name}"), label, palette, app.ui.repo_filter == repo.name).on_click(cx.listener(
                move |this, _, _, cx| {
                    if this.ui.toggle_repo_filter(&name) && this.ui.queue_filter == QueueFilter::Paused {
                        this.ui.queue_filter = QueueFilter::All;
                    }
                    cx.notify();
                },
            )),
        );
    }
    r
}

fn add_selected_repo_actions(
    r: Div,
    app: &DroverApp,
    repos: &[RepoStatus],
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if app.ui.repo_filter.is_empty() {
        return r;
    }
    let selected = app.ui.repo_filter.clone();
    let is_paused = repos.iter().find(|rp| rp.name == selected).is_some_and(|rp| rp.paused);
    let label = if is_paused { "resume repo" } else { "pause repo" };
    r.child(
        btn("qrepo-toggle-pause", label, palette, Some(Tone::Warn)).on_click(cx.listener(move |this, _, _, cx| {
            let actor = this.ui.effective_actor().to_owned();
            this.backend.set_repo_paused(selected.clone(), !is_paused, actor);
            cx.notify();
        })),
    )
    .child(
        btn("qrepo-clear", "clear filter", palette, Some(Tone::Muted)).on_click(cx.listener(|this, _, _, cx| {
            this.ui.clear_repo_filter();
            cx.notify();
        })),
    )
}

fn render_stats_grid(app: &DroverApp, now: i64, palette: &Palette) -> Div {
    let snap = &app.ui.board.snapshot;
    let active_q: Vec<&QueueEntry> = snap.queue.iter().filter(|q| !q.stage.is_terminal()).collect();
    let live_lanes = snap.lanes.iter().filter(|l| l.is_live()).count();
    let blocked = active_q
        .iter()
        .filter(|q| q.stage == drover_client::IssueStage::Parked || !q.blocked_by.is_empty())
        .count();
    let stats = snap.stats.as_ref();
    let asks = stats.map_or_else(|| app.ui.board.open_asks().len(), |s| s.needs_you);
    let queued = stats.map_or_else(
        || {
            active_q
                .iter()
                .filter(|q| q.stage == drover_client::IssueStage::Queued)
                .count()
        },
        |s| s.queued,
    );
    let merged_24h = stats.map_or_else(
        || recent_done_items(&snap.recent_done, snap.status.as_ref(), &snap.events, "", "", 24, now).len(),
        |s| s.done_today,
    );
    let done_7d = recent_done_items(&snap.recent_done, snap.status.as_ref(), &snap.events, "", "", 168, now);
    let spark = seven_day_spark(&done_7d, now);
    let warn_if = |n: usize, zero: Tone| if n > 0 { Tone::Warn } else { zero };

    let tiles = [
        ("Live lanes", live_lanes.to_string(), Tone::Ok),
        ("Needs you", asks.to_string(), warn_if(asks, Tone::Muted)),
        ("Queued", queued.to_string(), Tone::Accent),
        ("Merged · 24h", merged_24h.to_string(), Tone::Ok),
        ("Blocked", blocked.to_string(), warn_if(blocked, Tone::Muted)),
        ("open issues", snap.issues.len().to_string(), Tone::Muted),
    ];

    summary_tiles(tiles, palette).child(
        card(palette, None)
            .w(px(148.0))
            .flex()
            .flex_col()
            .child(between(4.0).child(muted("merged · 7d", 10.0, palette)).child(bold(
                done_7d.len().to_string(),
                13.0,
                hsla(palette.ok),
            )))
            .child(spark_bars(&spark, palette)),
    )
}

fn summary_tiles<const N: usize>(tiles: [(&str, String, Tone); N], palette: &Palette) -> Div {
    tiles.into_iter().fold(
        div().w_full().flex().flex_row().flex_wrap().gap(px(6.0)),
        |g, (l, v, t)| {
            g.child(
                card(palette, None)
                    .w(px(118.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(muted(l, 10.0, palette))
                    .child(bold(v, 15.0, tone_hsla(palette, t))),
            )
        },
    )
}

fn seven_day_spark(items: &[RecentDoneItem], now: i64) -> [usize; 7] {
    let mut bins = [0_usize; 7];
    for it in items {
        if it.merged_at <= 0 {
            continue;
        }
        let age_days = now.saturating_sub(it.merged_at).max(0) / 86_400;
        if let Ok(d) = usize::try_from(age_days)
            && d < 7
            && let Some(slot) = bins.get_mut(6 - d)
        {
            *slot += 1;
        }
    }
    bins
}

fn render_search_bar(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let focused = app.ui.active_input == Some(InputTarget::Search);
    row(8.0)
        .w_full()
        .child(
            div().flex_1().child(
                text_field_box(
                    "q-search-input",
                    &app.ui.search,
                    "filter issues, repos, labels… (press /)",
                    focused,
                    false,
                    false,
                    palette,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.active_input = Some(InputTarget::Search);
                    cx.notify();
                })),
            ),
        )
        .when(!app.ui.search.is_empty(), |r| {
            r.child(
                btn("q-search-clear", "×", palette, Some(Tone::Muted)).on_click(cx.listener(|this, _, _, cx| {
                    this.ui.search.clear();
                    cx.notify();
                })),
            )
        })
        .child(
            btn("q-backlog-btn", "backlog", palette, Some(Tone::Cyan))
                .on_click(cx.listener(|this, _, _, cx| this.open_backlog_sheet(cx))),
        )
        .child(
            btn("q-new-issue-btn", "+ new issue", palette, Some(Tone::Ok)).on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_new_issue_sheet();
                this.ui.active_input = Some(InputTarget::NewIssueTitle);
                cx.notify();
            })),
        )
}

struct QueueRenderCtx<'a> {
    app: &'a DroverApp,
    labels_by_key: HashMap<String, &'a [String]>,
    now: i64,
    palette: &'a Palette,
}

fn render_queue_sections(app: &DroverApp, now: i64, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let labels_by_key: HashMap<String, &[String]> = app
        .ui
        .board
        .snapshot
        .issues
        .iter()
        .map(|i| (queue_key(&i.repo, i.number), i.labels.as_slice()))
        .collect();
    let (active, queued) = partition_queue_sections(
        &app.ui.board.snapshot.queue,
        &labels_by_key,
        &app.ui.repo_filter,
        &app.ui.search,
    );
    let ctx = QueueRenderCtx {
        app,
        labels_by_key,
        now,
        palette,
    };

    let mut list = col(0.0);
    if !active.is_empty() {
        list = list
            .child(section_heading(
                format!("in progress ({})", active.len()),
                Tone::Ok,
                palette,
            ))
            .child(render_entry_group(&ctx, "active", &active, cx));
    }
    list = list.child(section_heading(
        format!("queued ({})", queued.len()),
        Tone::Accent,
        palette,
    ));
    if queued.is_empty() {
        list.child(empty_line("no queued items match filter", palette))
    } else {
        list.child(render_entry_group(&ctx, "queued", &queued, cx))
    }
}

fn render_entry_group(
    ctx: &QueueRenderCtx<'_>,
    section_id: &str,
    entries: &[RankedQueueEntry<'_>],
    cx: &mut Context<DroverApp>,
) -> Div {
    let palette = ctx.palette;
    let segments = group_queue_segments(entries, &ctx.labels_by_key, ctx.app.ui.prefs.epic_group);
    let mut list = col(0.0);
    for segment in segments {
        match segment {
            QueueSegment::Single(item) => list = list.child(render_queue_row(ctx, &item, false, cx)),
            QueueSegment::Epic { slug, items } => {
                let collapsed = ctx.app.ui.epic_collapsed.contains(&slug);
                let slug_click = slug.clone();
                let chevron = if collapsed { "▸" } else { "▾" };
                list = list.child(
                    toned(
                        format!("{chevron} epic:{slug} ({})", items.len()),
                        11.0,
                        Tone::Purple,
                        palette,
                    )
                    .id(format!("epic-hdr-{section_id}-{slug}"))
                    .px(px(6.0))
                    .py(px(5.0))
                    .bg(hsla(palette.card))
                    .border_b_1()
                    .border_color(hsla(palette.line))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.ui.epic_collapsed.remove(&slug_click) {
                            this.ui.epic_collapsed.insert(slug_click.clone());
                        }
                        cx.notify();
                    })),
                );
                if !collapsed {
                    for item in &items {
                        list = list.child(render_queue_row(ctx, item, true, cx));
                    }
                }
            }
        }
    }
    list
}

fn render_queue_row(
    ctx: &QueueRenderCtx<'_>,
    item: &RankedQueueEntry<'_>,
    indented: bool,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let palette = ctx.palette;
    let q = item.entry;
    let (repo, issue) = (q.repo.clone(), q.issue);
    let title = q.title.clone().unwrap_or_else(|| format!("issue #{issue}"));
    let tone = stage_tone(q.stage);
    let parked = q.stage == drover_client::IssueStage::Parked;
    let glyph = if parked { "Ⅱ" } else { "●" };
    let age = fmt_age(q.updated_at, ctx.now);

    list_row(format!("qrow-{repo}-{issue}"), palette)
        .when(indented, |r| r.pl(px(18.0)))
        .on_click(cx.listener(move |this, _, _, cx| this.open_issue_detail(&repo, issue, cx)))
        .child(
            col(3.0)
                .flex_1()
                .min_w(px(0.0))
                .child(
                    row(6.0)
                        .when_some(item.rank, |r, rank| r.child(muted(rank.to_string(), 11.0, palette)))
                        .child(toned(glyph, 11.0, tone, palette))
                        .child(fg(title, 13.0, palette).flex_1())
                        .child(pill(q.stage.as_str(), tone_hsla(palette, tone))),
                )
                .child(
                    wrap_row(6.0)
                        .child(bold(format!("{}#{issue}", q.repo), 11.0, hsla(palette.accent)))
                        .when_some(q.pr_number, |r, pr| {
                            r.child(pill(format!("PR #{pr}"), hsla(palette.cyan)))
                        })
                        .when(!age.is_empty(), |r| r.child(muted(age, 11.0, palette)))
                        .when(!q.blocked_by.is_empty(), |r| {
                            r.child(toned(
                                format!("Blocked by {}", blocker_list(q)),
                                11.0,
                                Tone::Warn,
                                palette,
                            ))
                        }),
                )
                .when_some(
                    q.waiting
                        .clone()
                        .filter(|w| q.blocked_by.is_empty() || !w.starts_with("blocked by ")),
                    |r, reason| r.child(toned(reason, 11.0, Tone::Warn, palette)),
                ),
        )
}

fn render_done_section(app: &DroverApp, now: i64, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let snap = &app.ui.board.snapshot;
    let hours_cur = app.ui.prefs.done_hours;
    let items = recent_done_items(
        &snap.recent_done,
        snap.status.as_ref(),
        &snap.events,
        &app.ui.repo_filter,
        &app.ui.search,
        hours_cur,
        now,
    );
    let expanded = app.ui.prefs.done_expanded;
    let chevron = if expanded { "▾" } else { "▸" };
    let win_lbl = done_window_label(hours_cur);
    let wins = [24_u64, 72, 168].into_iter().fold(row(4.0), |r, h| {
        let lbl = done_window_label(h);
        r.child(
            bracket_btn(
                format!("done-win-{h}"),
                lbl,
                palette,
                hours_cur == h,
                Some(Tone::Ok),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ui.set_done_hours(h);
                this.persist_prefs();
                this.backend.set_done_hours(h);
                cx.notify();
            })),
        )
    });
    let title = format!("{chevron} done {win_lbl} ({})", items.len());
    let hdr = between(8.0)
        .mt(px(12.0))
        .pb(px(4.0))
        .border_b_1()
        .border_color(hsla(palette.line))
        .child(
            bold(title, 11.0, hsla(palette.ok))
                .id("done-toggle")
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.prefs.done_expanded = !this.ui.prefs.done_expanded;
                    this.persist_prefs();
                    cx.notify();
                })),
        )
        .child(wins);

    let list = col(0.0).child(hdr);
    if !expanded {
        return list;
    }
    if items.is_empty() {
        return list.child(empty_line(format!("nothing merged in the last {win_lbl}"), palette));
    }
    items
        .iter()
        .fold(list, |c, item| c.child(render_done_row(item, now, palette, cx)))
}

fn render_done_row(
    item: &RecentDoneItem,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let label = format!("{}#{}", item.repo, item.issue);
    let title = item.title.clone().unwrap_or_else(|| format!("issue #{}", item.issue));
    let age = fmt_age(item.merged_at, now);
    let sha_short = item.merge_sha.as_deref().map(|s| s.chars().take(7).collect::<String>());
    let click_item = item.clone();

    list_row(format!("done-{}-{}", item.repo, item.issue), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            let sheet_id = this.ui.open_done_issue_sheet(&click_item);
            this.backend
                .load_issue_events(sheet_id, click_item.repo.clone(), click_item.issue);
            cx.notify();
        }))
        .child(
            row(8.0)
                .flex_1()
                .child(toned("✓", 12.0, Tone::Ok, palette))
                .child(fg_bold(label, 12.0, palette))
                .child(muted(title, 12.0, palette)),
        )
        .child(
            row(6.0)
                .when_some(sha_short, |r, s| r.child(pill(s, hsla(palette.cyan))))
                .when(!age.is_empty(), |r| r.child(muted(age, 11.0, palette))),
        )
}

fn render_open_issues_section(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let queued: HashSet<String> = app
        .ui
        .board
        .snapshot
        .queue
        .iter()
        .map(|q| queue_key(&q.repo, q.issue))
        .collect();
    let query = app.ui.search.trim().to_ascii_lowercase();
    let filtered: Vec<&FleetIssue> = app
        .ui
        .board
        .snapshot
        .issues
        .iter()
        .filter(|it| !it.paused && !queued.contains(&queue_key(&it.repo, it.number)))
        .filter(|it| app.ui.repo_filter.is_empty() || it.repo == app.ui.repo_filter)
        .filter(|it| {
            query.is_empty()
                || format!("{}#{} {} {}", it.repo, it.number, it.title, it.labels.join(" "))
                    .to_ascii_lowercase()
                    .contains(&query)
        })
        .collect();

    let mut list = col(0.0).child(section_heading(
        format!("open issues ({})", filtered.len()),
        Tone::Muted,
        palette,
    ));
    if filtered.is_empty() {
        return list.child(empty_line("no unqueued open issues", palette));
    }
    for issue in filtered.iter().take(app.ui.issue_limit) {
        list = list.child(render_open_issue_row(app, issue, palette, cx));
    }
    if filtered.len() > app.ui.issue_limit {
        let rem = filtered.len() - app.ui.issue_limit;
        list = list.child(div().py(px(8.0)).child(
            btn("q-more-issues", format!("show more ({rem} left)"), palette, None).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.issue_limit += 80;
                    cx.notify();
                },
            )),
        ));
    }
    list
}

fn render_open_issue_row(
    app: &DroverApp,
    issue: &FleetIssue,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let (repo, num, repo_enq) = (issue.repo.clone(), issue.number, issue.repo.clone());
    let enqueuing = app.ui.is_issue_enqueuing(&issue.repo, num);
    list_row(format!("open-{repo}-{num}"), palette)
        .on_click(cx.listener(move |this, _, _, cx| this.open_issue_detail(&repo, num, cx)))
        .child(
            row(8.0)
                .flex_1()
                .child(muted(format!("{}#{num}", issue.repo), 12.0, palette))
                .child(fg(issue.title.clone(), 12.0, palette)),
        )
        .child(
            bracket_btn(
                format!("enq-{repo_enq}-{num}"),
                if enqueuing { "queuing…" } else { "enqueue" },
                palette,
                false,
                Some(Tone::Ok),
                enqueuing,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if !enqueuing && this.ui.begin_issue_enqueue(&repo_enq, num) {
                    let actor = this.ui.effective_actor().to_owned();
                    this.backend.queue_add(repo_enq.clone(), num, actor, None);
                    cx.notify();
                }
            })),
        )
}

fn render_paused_repos(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> AnyElement {
    let paused: Vec<&RepoStatus> = app.ui.known_repos().iter().filter(|r| r.paused).collect();
    let mut list = col(0.0).child(section_heading(
        format!("paused repos ({})", paused.len()),
        Tone::Warn,
        palette,
    ));
    if paused.is_empty() {
        return list
            .child(empty_line("no paused repositories", palette))
            .into_any_element();
    }
    for repo in paused {
        let (name, name_btn) = (repo.name.clone(), repo.name.clone());
        list = list.child(
            list_row(format!("paused-repo-{name}"), palette)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ui.set_repo_filter(&name);
                    this.ui.queue_filter = QueueFilter::All;
                    cx.notify();
                }))
                .child(fg(repo.name.clone(), 12.0, palette))
                .child(
                    btn(format!("resume-{name_btn}"), "resume", palette, Some(Tone::Ok)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            let actor = this.ui.effective_actor().to_owned();
                            this.backend.set_repo_paused(name_btn.clone(), false, actor);
                            cx.notify();
                        },
                    )),
                ),
        );
    }
    list.into_any_element()
}

fn add_untracked(mut col: Div, app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let status = app.ui.board.snapshot.status.as_ref();
    for repo in status
        .into_iter()
        .flat_map(|s| &s.repos)
        .filter(|r| app.ui.repo_filter.is_empty() || app.ui.repo_filter == r.name)
    {
        for pr in &repo.external_prs {
            let state = if pr.draft { "Draft" } else { "Untracked PR" };
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .py(px(6.))
                .child(format!("{} · {state} #{} · {}", repo.name, pr.number, pr.title));
            if let Some(issue) = pr.issue.filter(|i| app.ui.can_link(&repo.name, *i)) {
                let key = (repo.name.clone(), issue, pr.number);
                let label = if app.ui.confirm_link.as_ref() == Some(&key) {
                    format!("Confirm #{issue}")
                } else {
                    format!("Link to queue #{issue}")
                };
                row = row.child(
                    bracket_btn(
                        format!("link-{}-{}", repo.name, pr.number),
                        label,
                        palette,
                        false,
                        Some(Tone::Accent),
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.ui.confirm_link.as_ref() == Some(&key) {
                            this.ui.confirm_link = None;
                            if this.ui.begin_link(&key.0, key.1) {
                                this.backend.queue_with_pr(
                                    key.0.clone(),
                                    key.1,
                                    this.ui.effective_actor().to_owned(),
                                    None,
                                    Some(key.2),
                                );
                            }
                        } else {
                            this.ui.confirm_link = Some(key.clone());
                        }
                        cx.notify();
                    })),
                );
            }
            col = col.child(row);
        }
    }
    col
}

fn blocker_list(q: &QueueEntry) -> String {
    q.blocked_by
        .iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}
