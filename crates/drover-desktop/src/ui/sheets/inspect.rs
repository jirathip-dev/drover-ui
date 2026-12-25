use std::collections::HashSet;

use drover_client::{AccountInfo, AccountSummary, EventRecord, JobInfo, LaneInfo, StatusSnapshot, UsageWindow};
use drover_presentation::signal;
use drover_presentation::{fleet, machines};
use gpui::prelude::*;
use gpui::{Div, Stateful, div, px};

use crate::model::controller::{ActiveSheet, EventSheetState, LaneTailState};
use crate::model::fmt::board::{event_lane_name, event_pr_number, event_sha};
use crate::model::fmt::ops::{effective_job_status, job_events_for, job_open_issue, job_timing, metric_trend};
use crate::model::fmt::{
    HostHealth, Tone, account_is_signed_out, fmt_age, fmt_cadence, fmt_reset_in, pace_left_pct, parse_host_health,
    provider_short, quota_tone, window_left_pct,
};

use super::super::style::{Layout, Ui, between, chevron, col, row, wrap_row};

impl Ui<'_> {
    pub(super) fn limits_sheet(self, signed_out_expanded: &HashSet<String>) -> Div {
        let Some(st) = self.snap().status.as_ref() else {
            return div().child(self.empty("no status snapshot loaded yet"));
        };
        let providers = st.accounts.iter().map(|group| {
            let expanded = signed_out_expanded.contains(&group.provider);
            self.provider_card(group, expanded)
        });
        let host = parse_host_health(st.host.as_ref(), st.backup.as_ref());
        col(10.0)
            .children(providers)
            .child(self.heavy_card(st))
            .children(host.map(|host| self.host_card(&host)))
    }

    fn provider_card(self, group: &AccountSummary, expanded: bool) -> Div {
        let (signed_out, signed_in): (Vec<_>, Vec<_>) = group.accounts.iter().partition(|a| account_is_signed_out(a));
        let icon = drover_client::icons::provider(&group.provider);
        let title = row(6.)
            .child(self.icon(icon, Tone::Muted, 16.))
            .child(self.bold(provider_short(&group.provider).to_owned(), 13.0));
        let count = self.muted(format!("{} signed in", signed_in.len()), 11.0);
        let accounts = signed_in.into_iter().map(|acct| {
            let active = group.active.as_ref() == Some(&acct.name);
            self.account_row(acct, active)
        });
        self.card(8., None)
            .child(between(8.0).child(title).child(count))
            .children(accounts)
            .children((!signed_out.is_empty()).then(|| self.signed_out(&group.provider, &signed_out, expanded)))
    }

    fn signed_out(self, provider: &str, accounts: &[&AccountInfo], expanded: bool) -> Div {
        let provider = provider.to_owned();
        let label = format!("{} signed out ({})", chevron(expanded), accounts.len());
        let toggle = self
            .muted(label, 11.0)
            .id(format!("lim-so-{provider}"))
            .cursor_pointer()
            .on_click(self.on(move |app, _| {
                if let Some(ActiveSheet::Limits { signed_out_expanded }) = &mut app.ui.sheet
                    && !signed_out_expanded.remove(&provider)
                {
                    signed_out_expanded.insert(provider.clone());
                }
            }));
        let shown = accounts.iter().filter(|_| expanded);
        col(4.0)
            .child(toggle)
            .children(shown.map(|acct| self.muted(format!("• {} ({})", acct.name, acct.state), 11.0)))
    }

    fn account_row(self, acct: &AccountInfo, active: bool) -> Div {
        let now = u64::try_from(self.now).unwrap_or(0);
        let limited = acct.limited_until.filter(|&until| until > now);
        let limited = limited.map(|until| fmt_reset_in(Some(until), self.now).unwrap_or_else(|| "rate-limited".into()));
        let header = wrap_row(6.0)
            .child(self.bold(acct.name.clone(), 12.0))
            .children(active.then(|| self.pill("active", Tone::Ok)))
            .children((acct.runs > 0).then(|| self.pill(format!("{} runs", acct.runs), Tone::Muted)))
            .children(acct.ending.then(|| self.pill("ending", Tone::Muted)))
            .children(limited.map(|rest| self.pill(rest, Tone::Bad)));
        col(4.0)
            .child(header)
            .children(acct.windows.iter().map(|window| self.usage_window(window)))
    }

    fn usage_window(self, window: &UsageWindow) -> Div {
        let left = window_left_pct(window);
        let reset = fmt_reset_in(window.resets_at, self.now).unwrap_or_default();
        let label = self.toned(format!("{} · {left}% left", window.label), 11.0, quota_tone(left));
        col(2.0)
            .child(between(6.0).child(label).child(self.muted(reset, 11.0)))
            .child(self.limit_bar(left, pace_left_pct(window, self.now)))
    }

    fn heavy_card(self, st: &StatusSnapshot) -> Div {
        let (active, max) = machines::heavy_slots(st);
        let holders = st.heavy.holders.iter().enumerate().map(|(idx, h)| {
            let label = format!("slot {} · {} ({}/{})", idx + 1, h.lane, h.repo, h.role);
            between(8.0).child(self.fg(label, 11.0)).child(self.lane_link(
                format!("heavy-lane-{idx}"),
                "tail".into(),
                Tone::Accent,
                &h.lane,
            ))
        });
        let idle = st.heavy.holders.is_empty();
        self.card(6., None)
            .child(self.bold(format!("heavy slots · {active}/{max}"), 12.0))
            .children(idle.then(|| self.muted("all heavy slots idle", 11.0)))
            .children(holders)
    }

    fn host_card(self, host: &HostHealth) -> Div {
        let title = if host.name.is_empty() {
            "host & backup".to_owned()
        } else {
            format!("host · {}", host.name)
        };
        let backup = host.backup.as_ref().map(|backup| {
            let age = backup.last_at.map_or_default(|ts| fmt_age(ts, self.now));
            let detail = if !backup.error.is_empty() {
                format!(": {}", backup.error)
            } else if !age.is_empty() {
                format!(" ({age} ago)")
            } else {
                String::new()
            };
            self.toned(format!("backup {}{detail}", backup.state), 11.0, backup.tone)
        });
        let facts = host.facts.iter();
        self.card(4., host.backup.as_ref().map(|backup| backup.tone))
            .child(self.bold(title, 12.0))
            .children(backup)
            .children(facts.map(|(key, value)| self.muted(format!("{key}: {value}"), 11.0)))
    }

    pub(super) fn event_sheet(self, state: &EventSheetState) -> Div {
        let ev = &state.event;
        let raw = state.raw_json_expanded;
        let raw_label = if raw { "hide raw JSON" } else { "raw JSON" };
        let raw_toggle = self.toggle("ev-raw-json", raw_label, Tone::Muted, [raw, false], |app, _| {
            if let Some(ActiveSheet::Event(state)) = &mut app.ui.sheet {
                state.raw_json_expanded ^= true;
            }
        });
        let raw_view = raw.then(|| {
            let pretty = serde_json::to_string_pretty(ev).unwrap_or_default();
            self.card(0., None).child(self.muted(pretty, 11.))
        });
        col(8.0)
            .child(self.event_actions(ev))
            .children(self.event_fields(ev))
            .children(event_pr_number(ev).map(|number| self.event_pr(state, number)))
            .child(col(6.0).child(raw_toggle).children(raw_view))
    }

    fn event_actions(self, ev: &EventRecord) -> Div {
        let mark = signal::event(ev);
        let issue = ev
            .issue
            .map(|n| self.issue_link("ev-open-iss".into(), format!("issue #{n}"), Tone::Ok, &ev.repo, n));
        let sha = event_sha(ev).map(|sha| {
            let label = format!("copy {}", sha.chars().take(8).collect::<String>());
            self.copy_as("ev-copy-sha", label, Tone::Accent, sha, format!("copied {sha}"))
        });
        let lane = event_lane_name(ev)
            .map(|lane| self.lane_link("ev-jump-lane".into(), format!("lane: {lane}"), Tone::Accent, lane));
        wrap_row(6.0)
            .child(
                row(5.0)
                    .child(self.icon(mark.icon, mark.tone, 16.))
                    .child(self.pill(mark.label, mark.tone)),
            )
            .child(self.muted(ev.kind.clone(), 11.0))
            .child(self.pill(ev.repo.clone(), Tone::Muted))
            .children((!ev.actor.is_empty()).then(|| self.muted(format!("by {}", ev.actor), 11.0)))
            .child(self.muted(format!("#{} · {}", ev.seq, fmt_age(ev.ts, self.now)), 11.0))
            .children(issue)
            .children(sha)
            .children(lane)
    }

    fn event_fields(self, ev: &EventRecord) -> Option<Div> {
        const PROSE: [&str; 7] = [
            "body",
            "summary",
            "question",
            "answer",
            "description",
            "notes",
            "message",
        ];
        let fields = ev.data.as_object().filter(|fields| !fields.is_empty())?;
        Some(fields.iter().fold(self.card(4., None), |card, (key, value)| {
            let text = value.as_str();
            if let Some(text) = text.filter(|_| PROSE.contains(&key.as_str())) {
                return card
                    .child(self.muted(key.clone(), 11.))
                    .child(self.rich_text(format!("event-{key}"), text));
            }
            let value = text.map_or_else(|| value.to_string(), str::to_owned);
            card.child(
                row(8.0)
                    .items_start()
                    .child(self.muted(format!("{key}:"), 11.0))
                    .child(self.fg(value, 11.0).flex_1()),
            )
        }))
    }

    fn event_pr(self, state: &EventSheetState, number: u64) -> Div {
        let summary = if state.pr_loading {
            Some(self.muted("loading PR summary…", 11.0))
        } else if let Some(pr) = &state.pr {
            let body = (!pr.body.trim().is_empty()).then(|| self.rich_text("pr-body", &pr.body));
            let branches = format!("{} · {} → {}", pr.state, pr.head_branch, pr.base_branch);
            let title = self.bold(pr.title.clone(), 12.0);
            Some(
                self.card(4., None)
                    .child(title)
                    .children(body)
                    .child(self.muted(branches, 11.0)),
            )
        } else {
            state.pr_error.as_ref().map(|err| self.failed(err, 11.0))
        };
        let open = state.diff_expanded;
        let label = if open { "hide diff" } else { "show unified diff" };
        let toggle = self.toggle("ev-diff-toggle", label, Tone::Accent, [open, false], move |app, _| {
            let sheet_id = app.ui.sheet_id;
            if let Some(ActiveSheet::Event(state)) = &mut app.ui.sheet {
                state.diff_expanded ^= true;
                if state.diff_expanded && state.diff.is_none() && !state.diff_loading {
                    state.diff_loading = true;
                    let (seq, repo) = (state.event.seq, state.event.repo.clone());
                    app.backend.load_event_diff(sheet_id, seq, repo, number);
                }
            }
        });
        let diff = || match (&state.diff_error, &state.diff) {
            _ if state.diff_loading => self.muted("loading diff…", 11.0),
            (Some(err), _) => self.failed(err, 11.0),
            (_, Some(diff)) => self.diff(diff, &state.event.repo, number),
            _ => self.muted("empty diff", 11.0),
        };
        col(6.0)
            .child(self.heading(format!("PR #{number}"), Tone::Muted))
            .child(summary.unwrap_or_else(div))
            .child(toggle)
            .children(open.then(diff))
    }

    pub(super) fn lane_sheet(self, state: &LaneTailState) -> Div {
        let lane = self.s.lane_tail_run();
        let summary = lane.map_or_else(
            || self.bold(state.name.clone(), 14.),
            |lane| {
                let item = fleet::lane_row(self.snap(), lane, self.app.fresh());
                self.lane_summary(lane, &item).flex_shrink_0()
            },
        );
        col(10.)
            .h_full()
            .min_h(px(0.0))
            .child(summary)
            .child(self.lane_controls(state, lane))
            .child(self.transcript(state))
    }

    fn lane_controls(self, state: &LaneTailState, lane: Option<&LaneInfo>) -> Div {
        let issue = lane
            .and_then(|l| l.repo.as_ref().zip(l.issue))
            .map(|(repo, n)| self.issue_link("lt-view-iss".into(), format!("issue {repo}#{n}"), Tone::Accent, repo, n));
        let refresh = self.toggle("lt-refresh", "Refresh", None, [false, state.loading], |app, _| {
            app.refresh_tail(false);
        });
        let live = lane.is_some_and(LaneInfo::is_live);
        wrap_row(6.0)
            .children(issue)
            .child(refresh)
            .children(live.then(|| self.live_lane_controls(state)))
    }

    fn live_lane_controls(self, state: &LaneTailState) -> Div {
        let busy = [false, self.s.is_lane_action_busy(&state.name) || !self.app.fresh()];
        let control = |id: &'static str, label: &'static str, tone, kill| {
            self.toggle(id, label, tone, busy, move |app, _| app.control_lane(kill))
        };
        let confirm = |id: &'static str, label: &'static str, tone, on| {
            self.toggle(id, label, tone, busy, move |app, _| {
                if let Some(ActiveSheet::LaneTail(lane)) = &mut app.ui.sheet {
                    lane.kill_confirm = on;
                }
            })
        };
        let stop = row(6.0).child(control("lt-stop", "Stop gracefully", Tone::Accent, false));
        if state.kill_confirm {
            stop.child(control("lt-kill-yes", "confirm kill", Tone::Bad, true))
                .child(confirm("lt-kill-no", "cancel", Tone::Muted, false))
        } else {
            stop.child(confirm("lt-kill", "Kill…", Tone::Bad, true))
        }
    }

    pub(super) fn job_sheet(self, repo: &str, name: &str) -> Div {
        let Some(job) = self.s.find_job(repo, name) else {
            return div().child(self.empty("job not found in current snapshot"));
        };
        let eff = effective_job_status(job, &self.snap().lanes, &self.s.job_running);
        let timing = job_timing(job, self.now, eff.is_running);
        let cadence = fmt_cadence(job.interval_secs);
        let lane = eff
            .active_lane
            .as_deref()
            .map(|lane| self.lane_link("jd-lane".into(), format!("lane: {lane}"), Tone::Accent, lane));
        let issue = job_open_issue(job).map(|issue| {
            let n = issue.number;
            self.issue_link("jd-issue".into(), format!("open issue #{n}"), Tone::Accent, repo, n)
        });
        let actions = wrap_row(6.0)
            .child(self.pill(eff.status, eff.tone))
            .children((!cadence.is_empty()).then(|| self.pill(cadence, Tone::Muted)))
            .child(self.run_button("jd-run".into(), "run now", job, eff.is_running))
            .children(lane)
            .children(issue);
        let stack = col(8.0)
            .child(actions)
            .child(self.muted(format!("{} · {}", timing.last_text, timing.next_text), 11.0));
        let recent = job_events_for(&self.snap().events, repo, name);
        let runs = recent.iter().take(10).map(|ev| self.job_run_row(ev));
        self.job_output(stack, job)
            .children((!job.metrics.is_empty()).then(|| self.heading("Ratchet metrics", Tone::Muted)))
            .children((!job.metrics.is_empty()).then(|| self.job_metrics(job)))
            .child(self.heading(format!("Recent runs ({})", recent.len()), Tone::Muted))
            .child(if recent.is_empty() {
                self.empty("no recent run events loaded")
            } else {
                col(0.0).children(self.soft(runs))
            })
    }

    fn job_metrics(self, job: &JobInfo) -> Div {
        self.card(4., None).children(job.metrics.iter().map(|metric| {
            let trend = metric_trend(metric);
            let prev = if trend.prev_text.is_empty() {
                String::new()
            } else {
                format!(" (prev {})", trend.prev_text)
            };
            self.toned(format!("{}{prev}", trend.label), 11.0, trend.tone)
        }))
    }

    fn job_output(self, stack: Div, job: &JobInfo) -> Div {
        let text = |value: &'_ Option<String>| value.clone().filter(|s| !s.trim().is_empty());
        let summary = job.last_summary.as_ref().or(job.summary.as_ref());
        let summary = summary.filter(|s| !s.trim().is_empty());
        let tail = text(&job.last_tail);
        stack
            .children(text(&job.error).map(|err| self.toned(err, 13., Tone::Bad)))
            .children(text(&job.skip_reason).map(|why| self.toned(why, 13., Tone::Muted)))
            .children(summary.map(|summary| self.rich_text("job-summary", summary)))
            .children(tail.as_ref().map(|tail| {
                between(6.)
                    .child(self.heading("Latest output", Tone::Muted))
                    .child(self.copy("copy-job", tail))
            }))
            .children(tail.as_ref().map(|tail| self.rich_text("job-tail", tail)))
    }

    fn job_run_row(self, ev: &EventRecord) -> Stateful<Div> {
        let event = ev.clone();
        self.fg(
            format!("#{} · {} · {}", ev.seq, ev.kind, fmt_age(ev.ts, self.now)),
            11.0,
        )
        .id(format!("jd-ev-{}", ev.seq))
        .py(px(4.0))
        .rule(self.p.line)
        .cursor_pointer()
        .on_click(self.on(move |app, _| app.open_event_sheet(event.clone())))
    }
}
