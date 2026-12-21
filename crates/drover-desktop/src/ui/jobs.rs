//! Jobs tab view (`#58`): 4 fleet ops buttons, repo chips, active & paused repo job groups, timing, ratchet trends, `[run]`, and Job Detail trigger.

use drover_client::JobInfo;
use gpui::prelude::*;
use gpui::{Context, Div, FontWeight, div, px};

use crate::model::controller::ActiveSheet;
use crate::model::fmt::ops::{
    RepoJobGroup, effective_job_status, group_jobs_by_repo, job_open_issue, job_timing, job_tone_tag, metric_trend,
};
use crate::model::fmt::{Tone, fmt_cadence, now_unix_secs};
use crate::model::theme::Palette;

use super::DroverApp;
use super::style::{bracket_btn, empty_line, hsla, list_row, pill, section_heading, tone_hsla};

/// Renders the Jobs tab body (`#58`).
pub(crate) fn render_jobs_tab(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let now = now_unix_secs();
    let mut col = div().w_full().flex().flex_col().gap(px(8.0));
    col = col.child(render_jobs_header(palette));
    col = col.child(render_fleet_ops_bar(app, palette, cx));

    let Some(jobs) = app.ui.board.snapshot.jobs.as_deref() else {
        let msg = app.ui.board.snapshot.jobs_error.as_deref().map_or_else(
            || "jobs endpoint (/api/v1/jobs) is unavailable on this drover server".to_owned(),
            |err| format!("failed to load jobs: {err}"),
        );
        return col.child(empty_line(&msg, palette));
    };
    if let Some(err) = &app.ui.board.snapshot.jobs_error {
        col = col.child(
            div()
                .text_size(px(11.0))
                .text_color(hsla(palette.warn))
                .child(format!("jobs refresh failed (showing previous): {err}")),
        );
    }
    if jobs.is_empty() {
        return col.child(empty_line("no scheduled jobs configured", palette));
    }
    let repos = app
        .ui
        .board
        .snapshot
        .status
        .as_ref()
        .map_or(&[][..], |st| st.repos.as_slice());
    let (active_groups, paused_groups) =
        group_jobs_by_repo(jobs, repos, &app.ui.board.snapshot.lanes, &app.ui.job_running, now);

    col = col.child(render_job_repo_chips(app, &active_groups, palette, cx));
    for group in active_groups
        .iter()
        .filter(|g| app.ui.repo_filter.is_empty() || g.repo == app.ui.repo_filter)
    {
        col = col.child(render_repo_job_group(app, group, now, palette, cx));
    }
    if !paused_groups.is_empty() {
        col = col.child(render_paused_job_groups(app, &paused_groups, now, palette, cx));
    }
    col
}

fn render_jobs_header(palette: &Palette) -> Div {
    div()
        .text_size(px(14.0))
        .font_weight(FontWeight::BOLD)
        .text_color(hsla(palette.fg))
        .child("jobs & fleet ops")
}

fn render_fleet_ops_bar(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let ops = [
        ("housekeep", "housekeep"),
        ("mirror", "mirror"),
        ("watch", "watch"),
        ("run-due", "run due"),
    ];
    let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0));
    for (op_id, label) in ops {
        let busy = app.ui.ops_busy.contains(op_id);
        let btn_label = if busy { format!("{label}…") } else { label.to_owned() };
        row = row.child(
            bracket_btn(format!("op-{op_id}"), btn_label, palette, false, Some(Tone::Cyan), busy).on_click(
                cx.listener(move |this, _, _, cx| {
                    if !this.ui.ops_busy.contains(op_id) {
                        this.ui.ops_busy.insert(op_id.to_owned());
                        this.backend.run_fleet_op(op_id.to_owned(), label.to_owned());
                        cx.notify();
                    }
                }),
            ),
        );
    }
    row
}

fn render_job_repo_chips(
    app: &DroverApp,
    groups: &[RepoJobGroup<'_>],
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0));
    row = row.child(
        bracket_btn(
            "jrepo-all",
            "all repos",
            palette,
            app.ui.repo_filter.is_empty(),
            None,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.ui.clear_repo_filter();
            cx.notify();
        })),
    );
    for g in groups {
        let label = if g.running > 0 {
            format!("{} {}▶", g.repo, g.running)
        } else if g.due > 0 {
            format!("{} {} due", g.repo, g.due)
        } else {
            g.repo.clone()
        };
        let repo = g.repo.clone();
        let active = app.ui.repo_filter == g.repo;
        row = row.child(
            bracket_btn(format!("jrepo-{repo}"), label, palette, active, None, false).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.ui.toggle_repo_filter(&repo);
                    cx.notify();
                },
            )),
        );
    }
    row
}

fn render_repo_job_group(
    app: &DroverApp,
    group: &RepoJobGroup<'_>,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let mut col = div().w_full().flex().flex_col();
    let heading = if group.paused {
        format!("{} · paused ({})", group.repo, group.jobs.len())
    } else {
        format!("{} ({})", group.repo, group.jobs.len())
    };
    let tone = if group.paused { Tone::Warn } else { Tone::Accent };
    col = col.child(section_heading(heading, tone, palette));
    for job in &group.jobs {
        col = col.child(render_job_row(app, job, now, palette, cx));
    }
    col
}

fn render_paused_job_groups(
    app: &DroverApp,
    paused: &[RepoJobGroup<'_>],
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let expanded = app.ui.prefs.jobs_paused_expanded;
    let chevron = if expanded { "▾" } else { "▸" };
    let mut col = div().w_full().flex().flex_col().child(
        div()
            .id("jobs-paused-toggle")
            .mt(px(10.0))
            .pb(px(4.0))
            .border_b_1()
            .border_color(hsla(palette.line))
            .cursor_pointer()
            .text_size(px(11.0))
            .font_weight(FontWeight::BOLD)
            .text_color(hsla(palette.warn))
            .child(format!("{chevron} paused repos ({})", paused.len()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.ui.prefs.jobs_paused_expanded = !this.ui.prefs.jobs_paused_expanded;
                this.persist_prefs();
                cx.notify();
            })),
    );
    if expanded {
        for group in paused {
            col = col.child(render_repo_job_group(app, group, now, palette, cx));
        }
    }
    col
}

fn render_job_row(
    app: &DroverApp,
    job: &JobInfo,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let eff = effective_job_status(job, &app.ui.board.snapshot.lanes, &app.ui.job_running);
    let timing = job_timing(job, now, eff.is_running);
    let repo = job.repo.clone();
    let name = job.job.clone();
    let repo_run = job.repo.clone();
    let name_run = job.job.clone();

    list_row(format!("job-{repo}-{name}"), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.ui.open_sheet(ActiveSheet::JobDetail {
                repo: repo.clone(),
                job: name.clone(),
            });
            cx.notify();
        }))
        .child(render_job_row_info(
            job,
            eff.status,
            eff.tone,
            &timing.last_text,
            &timing.next_text,
            timing.due,
            palette,
            cx,
        ))
        .child({
            let is_running = eff.is_running;
            bracket_btn(
                format!("job-run-{repo_run}-{name_run}"),
                if is_running { "running" } else { "run" },
                palette,
                false,
                Some(Tone::Ok),
                is_running,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                if !is_running && this.ui.begin_job_run(&repo_run, &name_run) {
                    this.backend.run_job(repo_run.clone(), name_run.clone());
                    cx.notify();
                }
            }))
        })
}

#[allow(
    clippy::too_many_arguments,
    reason = "renders job title, badges, timing, linked issue, and ratchet metrics in one column"
)]
fn render_job_row_info(
    job: &JobInfo,
    status: &str,
    tone: Tone,
    last_text: &str,
    next_text: &str,
    due: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let cadence = fmt_cadence(job.interval_secs);
    let tag = job_tone_tag(job);
    let open_issue = job_open_issue(job);

    let mut top = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(6.0))
        .child(div().text_color(tone_hsla(palette, tone)).child("●"))
        .child(
            div()
                .text_size(px(12.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.fg))
                .child(job.job.clone()),
        )
        .child(pill(status.to_owned(), tone_hsla(palette, tone)))
        .when_some(tag, |r, (lbl, t)| r.child(pill(lbl, tone_hsla(palette, t))))
        .when(!cadence.is_empty(), |r| r.child(pill(cadence, hsla(palette.mute))));

    if let Some(oi) = open_issue {
        let issue_repo = job.repo.clone();
        let issue_num = oi.number;
        top = top.child(
            bracket_btn(
                format!("job-oi-{issue_repo}-{}-{issue_num}", job.job),
                format!("#{issue_num}"),
                palette,
                false,
                Some(Tone::Warn),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open_issue_detail(&issue_repo, issue_num, cx);
            })),
        );
    }

    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(top)
        .child(render_job_sub_row(job, last_text, next_text, due, palette))
}

fn render_job_sub_row(job: &JobInfo, last_text: &str, next_text: &str, due: bool, palette: &Palette) -> Div {
    let mut sub = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(hsla(palette.mute))
                .child(last_text.to_owned()),
        )
        .child(
            div()
                .text_size(px(11.0))
                .text_color(if due { hsla(palette.warn) } else { hsla(palette.mute) })
                .child(next_text.to_owned()),
        );
    for m in job.metrics.iter().take(3) {
        let trend = metric_trend(m);
        sub = sub.child(pill(trend.label, tone_hsla(palette, trend.tone)));
    }
    sub
}
