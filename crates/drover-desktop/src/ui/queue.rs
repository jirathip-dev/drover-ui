//! Queue tab view: host/limits strip, filters, 12-tile stats, search/backlog/new-issue, epics, `done 24h`/`72h`/`7d`, open & paused lists.

use std::collections::{HashMap, HashSet};

use drover_client::{FleetIssue, QueueEntry, RecentDoneItem, RepoStatus};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Div, FontWeight, div, px};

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
    bracket_btn, card, empty_line, host_strip_summary, hsla, list_row, pill, section_heading, setup_badge_spec,
    spark_bars, tone_hsla,
};

/// Renders the Queue tab body.
pub(crate) fn render_queue_tab(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let now = now_unix_secs();
    let status = app.ui.board.snapshot.status.as_ref();
    let mut col = div().w_full().flex().flex_col().gap(px(8.0));

    col = col.child(render_queue_header(app, palette, cx));
    if let Some(strip) = render_host_strip(status, "q-host-strip", palette, cx) {
        col = col.child(strip);
    }
    col = col.child(render_filter_chips(app, palette, cx));
    col = col.child(render_stats_grid(app, now, palette));
    col = col.child(render_search_bar(app, palette, cx));

    if app.ui.queue_filter == QueueFilter::Paused {
        return col.child(render_paused_repos(app, palette, cx));
    }
    col = col.child(render_queue_sections(app, now, palette, cx));
    col = col.child(render_done_section(app, now, palette, cx));
    if app.ui.queue_filter == QueueFilter::All {
        col = col.child(render_open_issues_section(app, palette, cx));
    }
    col
}

fn render_queue_header(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let setup = normalize_setup(app.ui.board.snapshot.setup.as_ref(), &app.ui.board.snapshot.issues);
    let badge = setup_badge_spec(&setup);
    let title = app.ui.prefs.pack.queue_title();

    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.fg))
                .child(title),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .when_some(badge, |r, (label, tone)| {
                    r.child(
                        bracket_btn("q-setup-badge", label, palette, false, Some(tone), false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.ui.open_sheet(ActiveSheet::Setup {
                                    filter: SetupFilter::All,
                                    busy: false,
                                });
                                cx.notify();
                            },
                        )),
                    )
                })
                .child(
                    bracket_btn("q-fleets", "fleets…", palette, false, None, false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.ui.open_sheet(ActiveSheet::Fleets);
                            cx.notify();
                        },
                    )),
                )
                .child(render_queue_drive_btn(app.ui.drive_busy, palette, cx)),
        )
}

fn render_queue_drive_btn(busy: bool, palette: &Palette, cx: &mut Context<DroverApp>) -> gpui::Stateful<Div> {
    let label = if busy { "driving…" } else { "drive now" };
    bracket_btn("q-drive", label, palette, false, Some(Tone::Ok), busy).on_click(cx.listener(|this, _, _, cx| {
        if this.ui.begin_drive() {
            let repo = (!this.ui.repo_filter.is_empty()).then(|| this.ui.repo_filter.clone());
            this.backend.drive(repo);
            cx.notify();
        }
    }))
}

/// Shared clickable Host / Heavy-Slot / Provider-Quota strip opening the Limits & Barn sheet.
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
    let mut row = div()
        .id(id)
        .w_full()
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(6.0))
        .bg(hsla(palette.card))
        .border_1()
        .border_color(hsla(palette.line))
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(10.0))
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| {
            this.ui.open_sheet(ActiveSheet::Limits {
                signed_out_expanded: HashSet::new(),
            });
            cx.notify();
        }));
    for (text, tone) in parts {
        row = row.child(
            div()
                .text_size(px(11.0))
                .text_color(tone_hsla(palette, tone))
                .child(text),
        );
    }
    Some(row)
}

fn render_filter_chips(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let repos: &[RepoStatus] = app
        .ui
        .board
        .snapshot
        .status
        .as_ref()
        .map_or(&[], |s| s.repos.as_slice());
    let paused_count = repos.iter().filter(|r| r.paused).count();
    let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0));
    row = add_queue_mode_chips(row, app, paused_count, palette, cx);
    row = add_repo_filter_chips(row, app, repos, palette, cx);
    add_selected_repo_actions(row, app, repos, palette, cx)
}

fn add_queue_mode_chips(
    mut row: Div,
    app: &DroverApp,
    paused_count: usize,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let modes = [("all", QueueFilter::All), ("queued", QueueFilter::Queued)];
    for (label, mode) in modes {
        let active = app.ui.queue_filter == mode && app.ui.repo_filter.is_empty();
        row = row.child(
            bracket_btn(format!("qf-{label}"), label, palette, active, None, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.ui.queue_filter = mode;
                    this.ui.clear_repo_filter();
                    cx.notify();
                },
            )),
        );
    }
    if paused_count > 0 {
        let active = app.ui.queue_filter == QueueFilter::Paused;
        row = row.child(
            bracket_btn(
                "qf-paused",
                format!("paused ({paused_count})"),
                palette,
                active,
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
    row.child(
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

fn add_repo_filter_chips(
    mut row: Div,
    app: &DroverApp,
    repos: &[RepoStatus],
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    for repo in repos.iter().filter(|r| !r.paused) {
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
        let active = app.ui.repo_filter == repo.name;
        row = row.child(
            bracket_btn(format!("qrepo-{name}"), label, palette, active, None, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    if this.ui.toggle_repo_filter(&name) && this.ui.queue_filter == QueueFilter::Paused {
                        this.ui.queue_filter = QueueFilter::All;
                    }
                    cx.notify();
                },
            )),
        );
    }
    row
}

fn add_selected_repo_actions(
    mut row: Div,
    app: &DroverApp,
    repos: &[RepoStatus],
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if app.ui.repo_filter.is_empty() {
        return row;
    }
    let selected = app.ui.repo_filter.clone();
    let is_paused = repos.iter().find(|r| r.name == selected).is_some_and(|r| r.paused);
    let label = if is_paused { "resume repo" } else { "pause repo" };
    row = row.child(
        bracket_btn("qrepo-toggle-pause", label, palette, false, Some(Tone::Warn), false).on_click(cx.listener(
            move |this, _, _, cx| {
                let actor = this.ui.effective_actor().to_owned();
                this.backend.set_repo_paused(selected.clone(), !is_paused, actor);
                cx.notify();
            },
        )),
    );
    row.child(
        bracket_btn("qrepo-clear", "clear filter", palette, false, Some(Tone::Muted), false).on_click(cx.listener(
            |this, _, _, cx| {
                this.ui.clear_repo_filter();
                cx.notify();
            },
        )),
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
    let asks = app.ui.board.open_asks().len();
    let merged_24h = recent_done_items(&snap.recent_done, snap.status.as_ref(), &snap.events, "", "", 24, now).len();
    let done_7d = recent_done_items(&snap.recent_done, snap.status.as_ref(), &snap.events, "", "", 168, now);
    let spark = seven_day_spark(&done_7d, now);
    let st = snap.status.as_ref();
    let repos_all = st.map_or(0, |s| s.repos.len());
    let repos_act = st.map_or(0, |s| s.repos.iter().filter(|r| !r.paused).count());
    let heavy_act = st.map_or(0, |s| s.heavy.active.max(s.heavy_in_flight));
    let heavy_max = st.map_or(0, |s| s.heavy.max.max(s.heavy_cap));
    let jobs_total = snap.jobs.as_deref().map_or(0, <[drover_client::JobInfo]>::len);
    let gaps = normalize_setup(snap.setup.as_ref(), &snap.issues).total;
    let warn_if = |n: usize, zero: Tone| if n > 0 { Tone::Warn } else { zero };

    let tiles = [
        ("active lanes", live_lanes.to_string(), Tone::Ok),
        ("queued", active_q.len().to_string(), Tone::Accent),
        ("needs you", asks.to_string(), warn_if(asks, Tone::Muted)),
        ("blocked/parked", blocked.to_string(), warn_if(blocked, Tone::Muted)),
        ("merged · 24h", merged_24h.to_string(), Tone::Ok),
        ("open issues", snap.issues.len().to_string(), Tone::Muted),
        ("repos active", format!("{repos_act}/{repos_all}"), Tone::Cyan),
        ("heavy slots", format!("{heavy_act}/{heavy_max}"), Tone::Muted),
        ("events loaded", snap.events.len().to_string(), Tone::Muted),
        ("jobs", jobs_total.to_string(), Tone::Purple),
        ("setup gaps", gaps.to_string(), warn_if(gaps, Tone::Ok)),
    ];

    let mut grid = div().w_full().flex().flex_row().flex_wrap().gap(px(6.0));
    for (label, value, tone) in tiles {
        grid = grid.child(stat_tile(label, &value, tone, palette));
    }
    grid.child(spark_stat_tile(done_7d.len(), &spark, palette))
}

fn spark_stat_tile(total_7d: usize, spark: &[usize], palette: &Palette) -> Div {
    card(palette, None)
        .w(px(148.0))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .child(
                    div()
                        .text_size(px(10.0))
                        .text_color(hsla(palette.mute))
                        .child("merged · 7d"),
                )
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hsla(palette.ok))
                        .child(total_7d.to_string()),
                ),
        )
        .child(spark_bars(spark, palette))
}

fn stat_tile(label: &str, value: &str, tone: Tone, palette: &Palette) -> Div {
    card(palette, None)
        .w(px(118.0))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(10.0))
                .text_color(hsla(palette.mute))
                .child(label.to_owned()),
        )
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::BOLD)
                .text_color(tone_hsla(palette, tone))
                .child(value.to_owned()),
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
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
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
                bracket_btn("q-search-clear", "×", palette, false, Some(Tone::Muted), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.ui.search.clear();
                        cx.notify();
                    },
                )),
            )
        })
        .child(
            bracket_btn("q-backlog-btn", "backlog", palette, false, Some(Tone::Cyan), false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.open_backlog_sheet(cx);
                },
            )),
        )
        .child(
            bracket_btn("q-new-issue-btn", "+ new issue", palette, false, Some(Tone::Ok), false).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.open_new_issue_sheet();
                    this.ui.active_input = Some(InputTarget::NewIssueTitle);
                    cx.notify();
                },
            )),
        )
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

    let mut col = div().w_full().flex().flex_col();
    if !active.is_empty() {
        col = col.child(section_heading(
            format!("in progress ({})", active.len()),
            Tone::Ok,
            palette,
        ));
        col = col.child(render_entry_group(
            app,
            "active",
            &active,
            &labels_by_key,
            now,
            palette,
            cx,
        ));
    }
    col = col.child(section_heading(
        format!("queued ({})", queued.len()),
        Tone::Accent,
        palette,
    ));
    if queued.is_empty() {
        col = col.child(empty_line("no queued items match filter", palette));
    } else {
        col = col.child(render_entry_group(
            app,
            "queued",
            &queued,
            &labels_by_key,
            now,
            palette,
            cx,
        ));
    }
    col
}

#[allow(clippy::too_many_arguments, reason = "shared queue section renderer")]
fn render_entry_group(
    app: &DroverApp,
    section_id: &str,
    entries: &[RankedQueueEntry<'_>],
    labels_by_key: &HashMap<String, &[String]>,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let segments = group_queue_segments(entries, labels_by_key, app.ui.prefs.epic_group);
    let mut col = div().flex().flex_col();
    for segment in segments {
        match segment {
            QueueSegment::Single(item) => {
                col = col.child(render_queue_row(app, &item, false, now, palette, cx));
            }
            QueueSegment::Epic { slug, items } => {
                let collapsed = app.ui.epic_collapsed.contains(&slug);
                let slug_click = slug.clone();
                let chevron = if collapsed { "▸" } else { "▾" };
                col = col.child(
                    div()
                        .id(format!("epic-hdr-{section_id}-{slug}"))
                        .px(px(6.0))
                        .py(px(5.0))
                        .bg(hsla(palette.card))
                        .border_b_1()
                        .border_color(hsla(palette.line))
                        .cursor_pointer()
                        .text_size(px(11.0))
                        .text_color(hsla(palette.purple))
                        .child(format!("{chevron} epic:{slug} ({})", items.len()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.ui.epic_collapsed.remove(&slug_click) {
                                this.ui.epic_collapsed.insert(slug_click.clone());
                            }
                            cx.notify();
                        })),
                );
                if !collapsed {
                    for item in &items {
                        col = col.child(render_queue_row(app, item, true, now, palette, cx));
                    }
                }
            }
        }
    }
    col
}

fn render_queue_row(
    app: &DroverApp,
    item: &RankedQueueEntry<'_>,
    indented: bool,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let q = item.entry;
    let repo = q.repo.clone();
    let issue = q.issue;
    let title = q.title.clone().unwrap_or_else(|| format!("issue #{issue}"));
    let tone = stage_tone(q.stage);
    let parked = q.stage == drover_client::IssueStage::Parked;
    let glyph = app.ui.prefs.pack.row_glyph(if parked { "needs" } else { "impl" });
    let age = fmt_age(q.updated_at, now);

    list_row(format!("qrow-{repo}-{issue}"), palette)
        .when(indented, |row| row.pl(px(18.0)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_issue_detail(&repo, issue, cx);
        }))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .when_some(item.rank, |row, rank| {
                    row.child(
                        div()
                            .min_w(px(20.0))
                            .text_size(px(11.0))
                            .text_color(hsla(palette.mute))
                            .child(rank.to_string()),
                    )
                })
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(tone_hsla(palette, tone))
                        .child(glyph),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hsla(palette.accent))
                        .child(format!("{}#{issue}", q.repo)),
                )
                .child(div().text_size(px(12.0)).text_color(hsla(palette.fg)).child(title)),
        )
        .child(render_queue_row_meta(q, tone, parked, &age, palette))
}

fn render_queue_row_meta(q: &QueueEntry, tone: Tone, parked: bool, age: &str, palette: &Palette) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .child(pill(q.stage.as_str(), tone_hsla(palette, tone)))
        .when(parked, |r| r.child(pill("parked", hsla(palette.warn))))
        .when(!q.blocked_by.is_empty(), |r| {
            r.child(pill(format!("blocked({})", q.blocked_by.len()), hsla(palette.warn)))
        })
        .when_some(q.pr_number, |r, pr| {
            r.child(pill(format!("PR #{pr}"), hsla(palette.cyan)))
        })
        .when(!age.is_empty(), |r| {
            r.child(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(palette.mute))
                    .child(age.to_owned()),
            )
        })
}

fn render_done_section(app: &DroverApp, now: i64, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let snap = &app.ui.board.snapshot;
    let items = recent_done_items(
        &snap.recent_done,
        snap.status.as_ref(),
        &snap.events,
        &app.ui.repo_filter,
        &app.ui.search,
        app.ui.prefs.done_hours,
        now,
    );
    let expanded = app.ui.prefs.done_expanded;
    let chevron = if expanded { "▾" } else { "▸" };
    let win_lbl = done_window_label(app.ui.prefs.done_hours);

    let hdr = div()
        .mt(px(12.0))
        .pb(px(4.0))
        .border_b_1()
        .border_color(hsla(palette.line))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .id("done-toggle")
                .cursor_pointer()
                .text_size(px(11.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.ok))
                .child(format!("{chevron} done {win_lbl} ({})", items.len()))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.prefs.done_expanded = !this.ui.prefs.done_expanded;
                    this.persist_prefs();
                    cx.notify();
                })),
        )
        .child(render_done_window_buttons(app.ui.prefs.done_hours, palette, cx));

    let mut col = div().w_full().flex().flex_col().child(hdr);
    if expanded {
        if items.is_empty() {
            col = col.child(empty_line(format!("nothing merged in the last {win_lbl}"), palette));
        } else {
            for item in &items {
                col = col.child(render_done_row(item, now, palette, cx));
            }
        }
    }
    col
}

fn render_done_window_buttons(current: u64, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut wins = div().flex().flex_row().gap(px(4.0));
    for hours in [24_u64, 72, 168] {
        wins = wins.child(
            bracket_btn(
                format!("done-win-{hours}"),
                done_window_label(hours),
                palette,
                current == hours,
                Some(Tone::Ok),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.ui.set_done_hours(hours);
                this.persist_prefs();
                this.backend.set_done_hours(hours);
                cx.notify();
            })),
        );
    }
    wins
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
            div()
                .flex_1()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(div().text_size(px(12.0)).text_color(hsla(palette.ok)).child("✓"))
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(hsla(palette.fg))
                        .child(label),
                )
                .child(div().text_size(px(12.0)).text_color(hsla(palette.mute)).child(title)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .when_some(sha_short, |r, s| r.child(pill(s, hsla(palette.cyan))))
                .when(!age.is_empty(), |r| {
                    r.child(div().text_size(px(11.0)).text_color(hsla(palette.mute)).child(age))
                }),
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

    let mut col = div().w_full().flex().flex_col().child(section_heading(
        format!("open issues ({})", filtered.len()),
        Tone::Muted,
        palette,
    ));
    if filtered.is_empty() {
        return col.child(empty_line("no unqueued open issues", palette));
    }
    for issue in filtered.iter().take(app.ui.issue_limit) {
        col = col.child(render_open_issue_row(app, issue, palette, cx));
    }
    if filtered.len() > app.ui.issue_limit {
        let rem = filtered.len() - app.ui.issue_limit;
        col = col.child(
            div().py(px(8.0)).child(
                bracket_btn(
                    "q-more-issues",
                    format!("show more ({rem} left)"),
                    palette,
                    false,
                    None,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.issue_limit += 80;
                    cx.notify();
                })),
            ),
        );
    }
    col
}

fn render_open_issue_row(
    app: &DroverApp,
    issue: &FleetIssue,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let repo = issue.repo.clone();
    let num = issue.number;
    let repo_enq = issue.repo.clone();
    let enqueuing = app.ui.is_issue_enqueuing(&issue.repo, num);
    list_row(format!("open-{repo}-{num}"), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.open_issue_detail(&repo, num, cx);
        }))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(hsla(palette.mute))
                        .child(format!("{}#{num}", issue.repo)),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(hsla(palette.fg))
                        .child(issue.title.clone()),
                ),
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
                if enqueuing {
                    return;
                }
                if this.ui.begin_issue_enqueue(&repo_enq, num) {
                    let actor = this.ui.effective_actor().to_owned();
                    this.backend.queue_add(repo_enq.clone(), num, actor, None);
                    cx.notify();
                }
            })),
        )
}

fn render_paused_repos(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> AnyElement {
    let paused: Vec<&RepoStatus> = app
        .ui
        .board
        .snapshot
        .status
        .as_ref()
        .map_or_else(Vec::new, |st| st.repos.iter().filter(|r| r.paused).collect());
    let mut col = div().w_full().flex().flex_col().child(section_heading(
        format!("paused repos ({})", paused.len()),
        Tone::Warn,
        palette,
    ));
    if paused.is_empty() {
        return col
            .child(empty_line("no paused repositories", palette))
            .into_any_element();
    }
    for repo in paused {
        let name = repo.name.clone();
        let name_btn = repo.name.clone();
        col = col.child(
            list_row(format!("paused-repo-{name}"), palette)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ui.set_repo_filter(&name);
                    this.ui.queue_filter = QueueFilter::All;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(hsla(palette.fg))
                        .child(repo.name.clone()),
                )
                .child(
                    bracket_btn(
                        format!("resume-{name_btn}"),
                        "resume",
                        palette,
                        false,
                        Some(Tone::Ok),
                        false,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        let actor = this.ui.effective_actor().to_owned();
                        this.backend.set_repo_paused(name_btn.clone(), false, actor);
                        cx.notify();
                    })),
                ),
        );
    }
    col.into_any_element()
}
