use drover_client::JobInfo;
use gpui::prelude::*;
use gpui::{Context, Div};

use crate::model::controller::ActiveSheet;
use crate::model::fmt::ops::{
    EffectiveJobStatus, JobTiming, RepoJobGroup, effective_job_status, group_jobs_by_repo, job_open_issue, job_timing,
    job_tone_tag, metric_trend,
};
use crate::model::fmt::{Tone, fmt_cadence, now_unix_secs};
use crate::model::theme::Palette;

use super::DroverApp;
use super::style::{
    bracket_btn, btn, col, disclosure_heading, empty_line, fg_bold, hsla, list_row, muted, pill, section_heading,
    tone_hsla, toned, wrap_row,
};

pub(crate) fn render_jobs_sheet(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let expanded = app.ui.fleet_actions_open;
    col(10.)
        .child(super::sheets::sheet_search(
            app,
            "Filter jobs or repositories",
            palette,
            cx,
        ))
        .child(job_list(app, palette, cx))
        .child(
            disclosure_heading("fleet-actions", "Fleet actions", expanded, Tone::Muted, palette).on_click(cx.listener(
                |this, _, _, cx| {
                    this.ui.fleet_actions_open = !this.ui.fleet_actions_open;
                    this.ui.confirm_op = None;
                    cx.notify();
                },
            )),
        )
        .when(expanded, |r| r.child(render_fleet_ops_bar(app, palette, cx)))
}

fn job_list(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let now = now_unix_secs();
    let mut body = col(8.0);

    let Some(jobs) = app.ui.board.snapshot.jobs.as_deref() else {
        let msg = app.ui.board.snapshot.jobs_error.as_deref().map_or_else(
            || "jobs endpoint (/api/v1/jobs) is unavailable on this drover server".to_owned(),
            |err| format!("failed to load jobs: {err}"),
        );
        return body.child(empty_line(&msg, palette));
    };
    if let Some(err) = &app.ui.board.snapshot.jobs_error {
        body = body.child(toned(
            format!("jobs refresh failed (showing previous): {err}"),
            11.0,
            Tone::Warn,
            palette,
        ));
    }
    if jobs.is_empty() {
        return body.child(empty_line("no scheduled jobs configured", palette));
    }
    let (mut active_groups, mut paused_groups) = group_jobs_by_repo(
        jobs,
        app.ui.known_repos(),
        &app.ui.board.snapshot.lanes,
        &app.ui.job_running,
        now,
    );
    let query = app.ui.sheet_search.trim().to_lowercase();
    for groups in [&mut active_groups, &mut paused_groups] {
        groups.retain_mut(|group| {
            group.jobs.retain(|job| {
                [&group.repo, &job.job, &job.kind, &job.status]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&query))
            });
            !group.jobs.is_empty()
        });
        if let Some(i) = groups.iter().position(|g| g.repo == app.ui.repo_filter) {
            body = body.child(render_repo_job_group(app, &groups.remove(i), now, palette, cx));
        }
    }
    for group in &active_groups {
        body = body.child(render_repo_job_group(app, group, now, palette, cx));
    }
    if !paused_groups.is_empty() {
        body = body.child(render_paused_job_groups(app, &paused_groups, now, palette, cx));
    }
    body
}

fn render_fleet_ops_bar(app: &DroverApp, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    const OPS: [(&str, &str); 5] = [
        ("drive", "Drive"),
        ("housekeep", "Housekeep"),
        ("mirror", "Mirror sync"),
        ("watch", "Mirror watch"),
        ("run-due", "Run due jobs"),
    ];
    OPS.into_iter().fold(wrap_row(6.0), |r, (op_id, label)| {
        let busy = app.ui.ops_busy.contains(op_id) || (op_id == "drive" && app.ui.drive_busy);
        let confirm = app.ui.confirm_op == Some(op_id);
        let scope = (!app.ui.repo_filter.is_empty() && op_id != "housekeep").then(|| app.ui.repo_filter.clone());
        let text = if confirm {
            format!("Confirm {label} · {}", scope.as_deref().unwrap_or("all repos"))
        } else if busy {
            format!("{label}…")
        } else {
            label.to_owned()
        };
        r.child(
            bracket_btn(format!("op-{op_id}"), text, palette, confirm, Some(Tone::Accent), busy).on_click(cx.listener(
                move |this, _, _, cx| {
                    if busy {
                        return;
                    }
                    if confirm {
                        this.ui.confirm_op = None;
                        if op_id == "drive" {
                            if this.ui.begin_drive() {
                                this.backend.drive(scope.clone());
                            }
                        } else if this.ui.ops_busy.insert(op_id.to_owned()) {
                            this.backend
                                .run_fleet_op(op_id.to_owned(), label.to_owned(), scope.clone());
                        }
                    } else {
                        this.ui.confirm_op = Some(op_id);
                    }
                    cx.notify();
                },
            )),
        )
    })
}

fn render_repo_job_group(
    app: &DroverApp,
    group: &RepoJobGroup<'_>,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let (heading, tone) = if group.paused {
        (format!("{} · paused ({})", group.repo, group.jobs.len()), Tone::Warn)
    } else {
        (format!("{} ({})", group.repo, group.jobs.len()), Tone::Accent)
    };
    group
        .jobs
        .iter()
        .fold(col(0.0).child(section_heading(heading, tone, palette)), |c, job| {
            c.child(render_job_row(app, job, now, palette, cx))
        })
}

fn render_paused_job_groups(
    app: &DroverApp,
    paused: &[RepoJobGroup<'_>],
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let expanded = app.ui.prefs.jobs_paused_expanded;
    let label = format!("paused repos ({})", paused.len());
    let mut list = col(0.0).child(
        disclosure_heading("jobs-paused-toggle", &label, expanded, Tone::Warn, palette).on_click(cx.listener(
            |this, _, _, cx| {
                this.ui.prefs.jobs_paused_expanded = !this.ui.prefs.jobs_paused_expanded;
                this.persist_prefs();
                cx.notify();
            },
        )),
    );
    if expanded {
        for group in paused {
            list = list.child(render_repo_job_group(app, group, now, palette, cx));
        }
    }
    list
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
    let (repo, name) = (job.repo.clone(), job.job.clone());
    let (repo_run, name_run) = (job.repo.clone(), job.job.clone());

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
            &eff,
            &timing,
            app.fresh()
                && !job.repo_paused
                && eff.is_running
                && drover_client::presentation::fleet::job_moving(
                    &app.ui.board.snapshot,
                    eff.active_lane.as_deref(),
                    true,
                ),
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

fn render_job_row_info(
    job: &JobInfo,
    eff: &EffectiveJobStatus,
    timing: &JobTiming,
    moving: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let cadence = fmt_cadence(job.interval_secs);
    let mut top = wrap_row(6.0)
        .child(super::style::signal(
            &format!("job-{}-{}", job.repo, job.job),
            tone_hsla(palette, eff.tone),
            moving,
            cx,
        ))
        .child(fg_bold(job.job.clone(), 12.0, palette))
        .child(pill(eff.status.to_owned(), tone_hsla(palette, eff.tone)))
        .when_some(job_tone_tag(job), |r, (lbl, t)| {
            r.child(pill(lbl, tone_hsla(palette, t)))
        })
        .when(!cadence.is_empty(), |r| r.child(pill(cadence, hsla(palette.mute))));

    if let Some(oi) = job_open_issue(job) {
        let (issue_repo, issue_num) = (job.repo.clone(), oi.number);
        top = top.child(
            btn(
                format!("job-oi-{issue_repo}-{}-{issue_num}", job.job),
                format!("#{issue_num}"),
                palette,
                Some(Tone::Warn),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.open_issue_detail(&issue_repo, issue_num, cx);
            })),
        );
    }

    let next_tone = if timing.due { Tone::Warn } else { Tone::Muted };
    let sub = job.metrics.iter().take(3).fold(
        wrap_row(8.0)
            .child(muted(timing.last_text.clone(), 11.0, palette))
            .child(toned(timing.next_text.clone(), 11.0, next_tone, palette)),
        |s, m| {
            let trend = metric_trend(m);
            s.child(pill(trend.label, tone_hsla(palette, trend.tone)))
        },
    );
    col(4.0).flex_1().child(top).child(sub)
}
