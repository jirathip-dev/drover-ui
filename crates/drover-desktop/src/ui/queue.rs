use drover_client::presentation::rails::{self, QueueLine};
use drover_client::presentation::work;
use std::collections::HashSet;

use drover_client::{FleetIssue, QueueEntry, RecentDoneItem, RepoStatus, icons::Icon, presentation::fleet};
use gpui::prelude::*;
use gpui::{AnyElement, Context, Div, div, px};

use crate::model::controller::{ActiveSheet, QueueFilter};
use crate::model::fmt::board::{RankedQueueEntry, recent_done_items};
use crate::model::fmt::ops::{SetupFilter, normalize_setup};
use crate::model::fmt::{Tone, done_window_label, fmt_age, now_unix_secs, queue_key};
use crate::model::theme::Palette;

use super::DroverApp;
use super::input::{InputTarget, text_field_box};
use super::style::{
    between, bold, bracket_btn, btn, chip, col, empty_line, glyph, headline, hsla, list_row, muted, phase_icon, pill,
    row, section_heading, setup_badge_spec, spark_bars, tone_hsla, toned, wrap_row,
};

pub(crate) fn render_queue_tab(app: &DroverApp, palette: &Palette, compact: bool, cx: &mut Context<DroverApp>) -> Div {
    let now = now_unix_secs();
    let mut body = col(8.0)
        .child(render_queue_header(app, palette, compact, cx))
        .child(render_queue_sections(app, now, palette, compact, cx));
    if app.ui.queue_filter == QueueFilter::All {
        body = body
            .child(super::queue_links::pulls(app, palette, cx))
            .child(render_done_section(app, now, palette, cx))
            .child(render_open_issues_section(app, palette, cx));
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

fn render_queue_header(app: &DroverApp, palette: &Palette, compact: bool, cx: &mut Context<DroverApp>) -> Div {
    let filtered = app.ui.queue_filter == QueueFilter::Queued || app.ui.prefs.epic_group;
    let search = render_search(app, "Filter issues, repos or labels", palette, cx)
        .flex_1()
        .min_w(px(100.));
    let mut bar = wrap_row(6.).w_full().child(repo_filters(app, palette, cx));
    let lower = if compact {
        Some(search)
    } else {
        bar = bar.child(search);
        None
    };
    let toolbar = bar
        .child(
            bracket_btn("dependencies", "Graph", palette, app.ui.graph_visible(), None, false)
                .flex()
                .gap(px(5.))
                .items_center()
                .child(glyph(Icon::Graph, hsla(palette.link), 15.))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.ui.toggle_graph();
                    cx.notify();
                })),
        )
        .child(
            bracket_btn(
                "view-options",
                if filtered { "View •" } else { "View" },
                palette,
                filtered,
                None,
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_sheet(ActiveSheet::View);
                cx.notify();
            })),
        )
        .child(
            btn("jobs", "Jobs", palette, None).on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_sheet(ActiveSheet::Jobs);
                cx.notify();
            })),
        )
        .child(
            btn("q-new-issue-btn", "+ Issue", palette, Some(Tone::Accent)).on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_new_issue_sheet();
                this.ui.active_input = Some(InputTarget::NewIssueTitle);
                cx.notify();
            })),
        );
    col(6.).child(toolbar).when_some(lower, Div::child)
}

pub(super) fn render_view_sheet(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let queued = app.ui.queue_filter == QueueFilter::Queued;
    let options = wrap_row(8.)
        .child(
            chip("qf-queued", "Queued only", palette, queued).on_click(cx.listener(move |this, _, _, cx| {
                this.ui.queue_filter = if queued { QueueFilter::All } else { QueueFilter::Queued };
                this.ui.focused_node = None;
                cx.notify();
            })),
        )
        .child(
            chip("qf-epics", "Group by epic", palette, app.ui.prefs.epic_group).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.prefs.epic_group = !this.ui.prefs.epic_group;
                    this.ui.focused_node = None;
                    this.persist_prefs();
                    cx.notify();
                },
            )),
        );
    col(12.)
        .child(options)
        .child(add_selected_repo_actions(
            wrap_row(6.),
            app,
            app.ui.known_repos(),
            palette,
            cx,
        ))
        .child(
            wrap_row(8.)
                .child(
                    btn("q-backlog-btn", "Backlog", palette, Some(Tone::Accent))
                        .on_click(cx.listener(|this, _, _, cx| this.open_backlog_sheet(cx))),
                )
                .child(
                    btn("q-drive", "Drive now", palette, Some(Tone::Ok)).on_click(cx.listener(|this, _, _, cx| {
                        if this.ui.begin_drive() {
                            let repo = (!this.ui.repo_filter.is_empty()).then(|| this.ui.repo_filter.clone());
                            this.backend.drive(repo);
                            cx.notify();
                        }
                    })),
                ),
        )
}

pub(super) fn has_work(app: &DroverApp, r: &RepoStatus) -> bool {
    drover_client::presentation::fleet::has_work(&app.ui.board.snapshot, r)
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
    let current = repos.iter().find(|rp| rp.name == selected);
    let is_paused = current.is_some_and(|rp| rp.paused);
    let s = &app.ui.board.snapshot;
    let holds = s
        .queue
        .iter()
        .filter(|q| q.repo == selected && fleet::pr_wait(s, q))
        .count();
    let r = r.when_some(current, |r, repo| {
        r.child(muted(
            format!(
                "{} in flight · {} slots · {holds} PR waits",
                repo.in_flight, repo.effective_cap
            ),
            12.,
            palette,
        ))
    });
    let label = if is_paused { "Resume repo" } else { "Pause repo" };
    r.child(
        btn("qrepo-toggle-pause", label, palette, Some(Tone::Warn)).on_click(cx.listener(move |this, _, _, cx| {
            let actor = this.ui.effective_actor().to_owned();
            this.backend.set_repo_paused(selected.clone(), !is_paused, actor);
            cx.notify();
        })),
    )
    .child(
        btn("qrepo-clear", "Clear filter", palette, Some(Tone::Muted)).on_click(cx.listener(|this, _, _, cx| {
            this.ui.clear_repo_filter();
            cx.notify();
        })),
    )
}

pub(super) fn render_stats_grid(app: &DroverApp, now: i64, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let s = &app.ui.board.snapshot;
    let [live, asks, queued, merged] = fleet::summary(s);
    let tiles = [
        ("Live lanes", live, Tone::Ok),
        ("Needs you", asks, Tone::Warn),
        ("Queued", queued, Tone::Accent),
        ("Merged · 24h", merged, Tone::Ok),
    ];
    let grid = tiles.into_iter().fold(wrap_row(10.).w_full(), |r, (label, n, tone)| {
        r.child(
            col(4.)
                .flex_1()
                .min_w(px(103.))
                .px(px(12.))
                .py(px(6.))
                .child(muted(label, 12., p))
                .child(bold(
                    n.to_string(),
                    19.,
                    tone_hsla(p, if n == 0 { Tone::Muted } else { tone }),
                )),
        )
    });
    let mut summary = col(6.).w_full().rounded(px(10.)).bg(hsla(p.card)).p(px(6.)).child(
        grid.child(
            btn(
                "stats",
                if app.ui.summary_open { "Less" } else { "Details" },
                p,
                Some(Tone::Accent),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.summary_open = !this.ui.summary_open;
                cx.notify();
            })),
        ),
    );
    if app.ui.summary_open {
        summary = summary.child(more_stats(s, now, p));
    }
    summary
}

fn more_stats(s: &drover_client::BoardSnapshot, now: i64, p: &Palette) -> Div {
    let done = recent_done_items(&s.recent_done, s.status.as_ref(), &s.events, "", "", 168, now);
    let spark = s
        .stats
        .as_ref()
        .map(|v| v.merged_daily.clone())
        .filter(|items| !items.is_empty())
        .unwrap_or_else(|| seven_day_spark(&done, now).to_vec());
    let total = s.stats.as_ref().map_or(done.len(), |v| v.merged_7d);
    let blocked = fleet::blocked_count(s);
    wrap_row(14.)
        .px(px(12.))
        .py(px(6.))
        .child(muted(format!("{total} merged · 7d"), 12., p))
        .child(spark_bars(&spark, p).w(px(94.)))
        .child(muted(
            format!("{blocked} blocked · {} open issues", s.issues.len()),
            12.,
            p,
        ))
        .when_some(s.stats.as_ref(), |r, v| {
            r.child(muted(
                format!(
                    "{} busy · {} approvals · {} owner · {} rate limited · {:.1} rounds per issue · {} in progress",
                    v.busy, v.approval, v.owner, v.rate_limited, v.rounds_per_issue, v.in_progress
                ),
                12.,
                p,
            ))
            .child(muted(
                format!("{} in flight · {} slots", v.in_flight, v.in_flight_cap),
                12.,
                p,
            ))
        })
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

pub(super) fn render_search(
    app: &DroverApp,
    placeholder: &'static str,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let focused = app.ui.active_input == Some(InputTarget::Search);
    row(8.0)
        .w_full()
        .child(super::style::glyph(
            drover_client::icons::Icon::Search,
            hsla(palette.mute),
            16.0,
        ))
        .child(
            div().flex_1().child(
                text_field_box(
                    "q-search-input",
                    &app.ui.search,
                    placeholder,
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
}

pub(super) fn repo_filters(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let selected = &app.ui.repo_filter;
    let label = if selected.is_empty() {
        "All repos ▾".to_owned()
    } else {
        format!("{selected} ▾")
    };
    row(4.).child(
        btn("show-repos", label, palette, None)
            .aria_label("Select repository")
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.open_sheet(ActiveSheet::Fleets);
                cx.notify();
            })),
    )
}

struct QueueRenderCtx<'a> {
    app: &'a DroverApp,
    now: i64,
    palette: &'a Palette,
}

fn render_queue_sections(
    app: &DroverApp,
    now: i64,
    palette: &Palette,
    compact: bool,
    cx: &mut Context<DroverApp>,
) -> Div {
    let ui = &app.ui;
    let snap = &ui.board.snapshot;
    let lines = rails::lines(
        snap,
        &ui.repo_filter,
        &ui.search,
        ui.queue_filter == QueueFilter::Queued,
        ui.prefs.epic_group,
        |slug| ui.epic_collapsed.contains(slug),
    );
    if lines.is_empty() {
        return col(0.).child(empty_line("No matching queue items", palette));
    }
    let edges = if ui.graph_visible() {
        fleet::edges(snap, &ui.repo_filter)
    } else {
        vec![]
    };
    let keys = lines.iter().map(QueueLine::key).collect::<Vec<_>>();
    let plan = rails::layout(&keys, &edges, ui.focused_node.as_deref(), compact);
    let ctx = QueueRenderCtx { app, now, palette };
    let mut list = col(0.);
    for (idx, ((line, key), rail)) in lines.into_iter().zip(keys).zip(plan).enumerate() {
        let content = match line {
            QueueLine::Section(label, count) => {
                section_heading(format!("{label} · {count}"), Tone::Muted, palette).into_any_element()
            }
            QueueLine::Epic { slug, progress, folded } => epic_heading(idx, slug, &progress, folded, palette, cx),
            QueueLine::Issue(item, indented) => render_queue_row(&ctx, &item, indented, cx).into_any_element(),
        };
        let line = div()
            .flex()
            .w_full()
            .flex_shrink_0()
            .when(rail.focused, |r| r.bg(hsla(palette.link).opacity(0.08)))
            .child(div().flex_1().min_w(px(0.)).child(content))
            .when(rail.width > 0, |r| {
                r.child(super::queue_links::rail(rail, key, palette, cx))
            });
        list = list.child(line);
    }
    list
}

fn epic_heading(
    idx: usize,
    slug: String,
    progress: &str,
    folded: bool,
    palette: &Palette,
    cx: &Context<DroverApp>,
) -> AnyElement {
    let arrow = if folded { "▸" } else { "▾" };
    toned(format!("{arrow} {slug} · {progress}"), 12., Tone::Purple, palette)
        .id(format!("epic-{idx}-{slug}"))
        .p(px(6.))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            if !this.ui.epic_collapsed.remove(&slug) {
                this.ui.epic_collapsed.insert(slug.clone());
            }
            this.ui.focused_node = None;
            cx.notify();
        }))
        .into_any_element()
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
    let reference = queue_key(&repo, issue);
    let snap = &ctx.app.ui.board.snapshot;
    let fresh = ctx.app.fresh();
    let checking = fleet::active_check(snap, q, fresh);
    let status = work::queue_status(snap, q, checking, fresh);
    let title = fleet::issue_title(snap, &repo, issue);
    let age = status.started.map_or_else(
        || fmt_age(q.updated_at, ctx.now),
        |ts| format!("Running · {}", fmt_age(ts, ctx.now)),
    );
    let signal = phase_icon(format!("work-{reference}"), &status, palette, cx);
    let info = row(10.)
        .min_w(px(0.))
        .overflow_hidden()
        .child(pill(status.label, tone_hsla(palette, status.phase.tone)).flex_shrink_0())
        .when_some(q.pr_number, |r, n| {
            r.child(
                row(4.)
                    .flex_shrink_0()
                    .child(glyph(Icon::Pull, hsla(palette.link), 14.))
                    .child(toned(format!("PR #{n}"), 12., Tone::Accent, palette)),
            )
        })
        .when_some(status.reason.as_ref(), |r, why| {
            r.child(
                toned(why.clone(), 12., status.reason_tone, palette)
                    .min_w(px(0.))
                    .truncate(),
            )
        });
    list_row(format!("qrow-{repo}-{issue}"), palette)
        .when(indented, |r| r.pl(px(18.)))
        .on_click(cx.listener(move |this, _, _, cx| this.open_issue_detail(&repo, issue, cx)))
        .when_some(item.rank, |r, n| {
            r.child(muted(n.to_string(), 12., palette).flex_shrink_0())
        })
        .child(signal)
        .child(
            col(3.)
                .flex_1()
                .min_w(px(0.))
                .child(headline(&reference, &title, false, palette))
                .child(info),
        )
        .child(muted(age, 12., palette).flex_shrink_0())
}

pub(super) fn conditions(mut content: Div, app: &DroverApp, q: &QueueEntry, p: &Palette) -> Div {
    let snap = &app.ui.board.snapshot;
    let dependencies = fleet::dependencies(snap, q);

    let note = |label: String, tone: Tone| {
        row(5.)
            .child(glyph(
                if tone == Tone::Ok { Icon::Check } else { Icon::Alert },
                tone_hsla(p, tone),
                14.,
            ))
            .child(toned(label, 12., tone, p))
    };
    for (label, items, tone) in [
        ("Blocked by", &dependencies.pending, Tone::Warn),
        ("Unverified", &dependencies.unknown, Tone::Muted),
        ("Completed", &dependencies.completed, Tone::Ok),
    ] {
        if !items.is_empty() {
            content = content.child(note(format!("{label} {}", fleet::refs(items)), tone));
        }
    }
    if let Some(wait) = fleet::wait_reason(q) {
        content = content.child(note(wait.to_owned(), Tone::Warn));
    }
    content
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
    let title = format!("{chevron} Merged · {win_lbl} ({})", items.len());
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
            row(8.)
                .flex_1()
                .min_w(px(0.))
                .child(glyph(Icon::Merge, hsla(palette.purple), 16.))
                .child(
                    col(3.)
                        .flex_1()
                        .min_w(px(0.))
                        .child(headline(&label, &title, false, palette))
                        .child(
                            row(10.)
                                .child(toned("Merged", 12., Tone::Purple, palette))
                                .when_some(item.pr_number, |r, n| {
                                    r.child(toned(format!("PR #{n}"), 12., Tone::Accent, palette))
                                })
                                .when_some(sha_short, |r, s| r.child(muted(s, 12., palette))),
                        ),
                ),
        )
        .child(row(6.0).when(!age.is_empty(), |r| r.child(muted(age, 11.0, palette))))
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

    let arrow = if app.ui.open_expanded { "▾" } else { "▸" };
    let mut list = col(0.0).child(
        section_heading(
            format!("{arrow} Open issues · {}", filtered.len()),
            Tone::Muted,
            palette,
        )
        .id("open-issues")
        .cursor_pointer()
        .on_click(cx.listener(|this, _, _, cx| {
            this.ui.open_expanded = !this.ui.open_expanded;
            cx.notify();
        })),
    );
    if !app.ui.open_expanded {
        return list;
    }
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
                .min_w(px(0.))
                .child(glyph(Icon::Inbox, hsla(palette.mute), 16.))
                .child(headline(&queue_key(&issue.repo, num), &issue.title, false, palette)),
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
