use drover_client::JobInfo;
use drover_presentation::repos::RepoFilter;
use drover_presentation::{fleet, work};
use gpui::prelude::*;
use gpui::{Div, Stateful};

use crate::model::controller::ActiveSheet;
use crate::model::fmt::ops::{
    EffectiveJobStatus, RepoJobGroup, effective_job_status, group_jobs_by_repo, job_open_issue, job_timing,
    job_tone_tag, metric_trend,
};
use crate::model::fmt::{Tone, fmt_cadence};

use super::style::{Ui, col, wrap_row};

const OPS: [(&str, &str); 5] = [
    ("drive", "Drive"),
    ("housekeep", "Housekeep"),
    ("mirror", "Mirror sync"),
    ("watch", "Mirror watch"),
    ("run-due", "Run due jobs"),
];

impl Ui<'_> {
    pub(super) fn jobs_sheet(self) -> Div {
        let open = self.s.fleet_actions_open;
        let actions = self.disclosure("fleet-actions", "Fleet actions", open, Tone::Muted, |app, _| {
            app.ui.fleet_actions_open ^= true;
            app.ui.confirm_op = None;
        });
        let ops = || wrap_row(6.0).children(OPS.map(|(id, label)| self.fleet_op(id, label)));
        col(10.)
            .child(self.sheet_search("Filter jobs or repositories"))
            .child(self.job_list())
            .child(actions)
            .children(open.then(ops))
    }

    fn job_list(self) -> Div {
        let snap = self.snap();
        let body = col(8.0);
        let Some(jobs) = snap.jobs.as_deref() else {
            let msg = snap.jobs_error.as_deref().map_or_else(
                || "jobs endpoint (/api/v1/jobs) is unavailable on this drover server".to_owned(),
                |err| format!("failed to load jobs: {err}"),
            );
            return body.child(self.empty(msg));
        };
        let body = body.children(snap.jobs_error.as_ref().map(|err| {
            self.toned(
                format!("jobs refresh failed (showing previous): {err}"),
                11.0,
                Tone::Bad,
            )
        }));
        if jobs.is_empty() {
            return body.child(self.empty("no scheduled jobs configured"));
        }
        let (mut active, mut paused) =
            group_jobs_by_repo(jobs, self.s.known_repos(), &snap.lanes, &self.s.job_running, self.now);
        let query = self.s.sheet_search.trim().to_lowercase();
        let mut selected = Vec::new();
        for groups in [&mut active, &mut paused] {
            groups.retain_mut(|group| {
                group.jobs.retain(|job| {
                    [&group.repo, &job.job, &job.kind, &job.status]
                        .iter()
                        .any(|s| s.to_lowercase().contains(&query))
                });
                !group.jobs.is_empty()
            });
            selected.extend(groups.extract_if(.., |g| Some(g.repo.as_str()) == self.s.selected_repo()));
        }
        body.children(selected.iter().chain(&active).map(|group| self.job_group(group)))
            .children((!paused.is_empty()).then(|| self.paused_jobs(&paused)))
    }

    fn fleet_op(self, op_id: &'static str, label: &'static str) -> Stateful<Div> {
        let busy = self.s.ops_busy.contains(op_id) || (op_id == "drive" && self.s.drive_busy);
        let confirm = self.s.confirm_op == Some(op_id);
        let narrow = if op_id == "housekeep" {
            &RepoFilter::All
        } else {
            &self.s.repo_filter
        };
        let scope = narrow.repo().map(str::to_owned);
        let text = if confirm {
            format!("Confirm {label} · {}", narrow.action_scope())
        } else if busy {
            format!("{label}…")
        } else {
            label.to_owned()
        };
        self.toggle(
            format!("op-{op_id}"),
            text,
            Tone::Accent,
            [confirm, busy],
            move |app, _| {
                app.ui.confirm_op = (!confirm).then_some(op_id);
                if !confirm {
                    return;
                }
                if op_id == "drive" {
                    app.drive(scope.clone());
                } else if app.ui.ops_busy.insert(op_id.to_owned()) {
                    app.backend
                        .run_fleet_op(op_id.to_owned(), label.to_owned(), scope.clone());
                }
            },
        )
    }

    fn job_group(self, group: &RepoJobGroup<'_>) -> Div {
        let (paused, tone) = if group.paused {
            (" · paused", Tone::Muted)
        } else {
            ("", Tone::Accent)
        };
        let heading = format!("{}{paused} ({})", group.repo, group.jobs.len());
        col(0.0)
            .child(self.heading(heading, tone))
            .children(self.soft(group.jobs.iter().map(|job| self.job_row(job))))
    }

    fn paused_jobs(self, paused: &[RepoJobGroup<'_>]) -> Div {
        let open = self.s.prefs.jobs_paused_expanded;
        let label = format!("paused repos ({})", paused.len());
        let heading = self.disclosure("jobs-paused-toggle", &label, open, Tone::Muted, |app, _| {
            app.ui.prefs.jobs_paused_expanded ^= true;
            app.persist_prefs();
        });
        let shown = paused.iter().filter(|_| open);
        col(0.0)
            .child(heading)
            .children(shown.map(|group| self.job_group(group)))
    }

    pub(super) fn run_button(self, id: String, idle: &'static str, job: &JobInfo, running: bool) -> Stateful<Div> {
        let (repo, name) = (job.repo.clone(), job.job.clone());
        let label = if running { "running" } else { idle };
        self.toggle(id, label, Tone::Ok, [false, running], move |app, cx| {
            cx.stop_propagation();
            if app.ui.begin_job_run(&repo, &name) {
                app.backend.run_job(repo.clone(), name.clone());
            }
        })
    }

    fn job_row(self, job: &JobInfo) -> Stateful<Div> {
        let eff = effective_job_status(job, &self.snap().lanes, &self.s.job_running);
        let (repo, name) = (job.repo.clone(), job.job.clone());
        let run = self.run_button(format!("job-run-{repo}-{name}"), "run", job, eff.is_running);
        self.list_row(format!("job-{repo}-{name}"))
            .on_click(self.on(move |app, _| {
                let (repo, job) = (repo.clone(), name.clone());
                app.ui.open_sheet(ActiveSheet::JobDetail { repo, job });
            }))
            .child(self.job_info(job, &eff))
            .child(run)
    }

    fn job_info(self, job: &JobInfo, eff: &EffectiveJobStatus) -> Div {
        let timing = job_timing(job, self.now, eff.is_running);
        let moving = self.app.fresh()
            && !job.repo_paused
            && eff.is_running
            && fleet::job_moving(self.snap(), eff.active_lane.as_deref(), true);
        let cadence = fmt_cadence(job.interval_secs);
        let signal_id = format!("job-{}-{}", job.repo, job.job);
        let issue = job_open_issue(job).map(|issue| {
            let (repo, n) = (job.repo.clone(), issue.number);
            self.btn(
                format!("job-oi-{repo}-{}-{n}", job.job),
                format!("#{n}"),
                Tone::Accent,
                move |app, cx| {
                    cx.stop_propagation();
                    app.open_issue_detail(&repo, n);
                },
            )
        });
        let top = wrap_row(6.0)
            .child(self.bars(&signal_id, eff.tone, moving, work::phase("job")))
            .child(self.bold(job.job.clone(), 12.0))
            .child(self.pill(eff.status, eff.tone))
            .children(job_tone_tag(job).map(|(label, tone)| self.pill(label, tone)))
            .children((!cadence.is_empty()).then(|| self.pill(cadence, Tone::Muted)))
            .children(issue);
        let next_tone = if timing.due { Tone::Accent } else { Tone::Muted };
        let trends = job.metrics.iter().take(3).map(metric_trend);
        let sub = wrap_row(8.0)
            .child(self.muted(timing.last_text, 11.0))
            .child(self.toned(timing.next_text, 11.0, next_tone))
            .children(trends.map(|trend| self.pill(trend.label, trend.tone)));
        col(4.0).flex_1().child(top).child(sub)
    }
}
