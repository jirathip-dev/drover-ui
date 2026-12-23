use std::collections::HashSet;

use drover_client::{AccountInfo, AccountSummary, UsageWindow};
use gpui::prelude::*;
use gpui::{ClipboardItem, Context, Div, div, px};

use crate::model::controller::{ActiveSheet, EventSheetState, LaneTailState};
use crate::model::fmt::board::{event_lane_name, event_pr_number, event_sha};
use crate::model::fmt::ops::{effective_job_status, job_events_for, job_open_issue, job_timing, metric_trend};
use crate::model::fmt::{
    Tone, account_is_signed_out, fmt_age, fmt_cadence, fmt_reset_in, now_unix_secs, pace_left_pct, parse_host_health,
    provider_short, quota_tone, window_left_pct,
};
use crate::model::theme::Palette;

use super::super::DroverApp;
use super::super::style::{
    between, bracket_btn, btn, card, col, empty_line, fg, fg_bold, hsla, limit_bar, muted, pill, row, section_heading,
    tone_hsla, toned, wrap_row,
};

pub(crate) fn render_limits_sheet(
    app: &DroverApp,
    signed_out_expanded: &HashSet<String>,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let now = now_unix_secs();
    let Some(st) = app.ui.board.snapshot.status.as_ref() else {
        return div().child(empty_line("no status snapshot loaded yet", palette));
    };
    let mut stack = st.accounts.iter().fold(col(10.0), |c, group| {
        c.child(render_provider_card(group, signed_out_expanded, now, palette, cx))
    });
    stack = stack.child(render_heavy_slots_card(st, palette, cx));
    if let Some(hh) = parse_host_health(st.host.as_ref(), st.backup.as_ref()) {
        stack = stack.child(render_host_health_card(&hh, now, palette));
    }
    stack
}

fn render_provider_card(
    group: &AccountSummary,
    signed_out_expanded: &HashSet<String>,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let (signed_out, signed_in): (Vec<&AccountInfo>, Vec<&AccountInfo>) =
        group.accounts.iter().partition(|a| account_is_signed_out(a));
    let mut box_div = card(palette, None).flex().flex_col().gap(px(8.0)).child(
        between(8.0)
            .child(
                row(6.)
                    .child(super::super::style::glyph(
                        drover_client::icons::provider(&group.provider),
                        hsla(palette.mute),
                        16.,
                    ))
                    .child(fg_bold(provider_short(&group.provider).to_owned(), 13.0, palette)),
            )
            .child(muted(format!("{} signed in", signed_in.len()), 11.0, palette)),
    );
    for acct in signed_in {
        let is_active = group.active.as_deref() == Some(acct.name.as_str());
        box_div = box_div.child(render_account_row(acct, is_active, now, palette));
    }
    if !signed_out.is_empty() {
        box_div = box_div.child(render_signed_out_disclosure(
            &group.provider,
            &signed_out,
            signed_out_expanded.contains(&group.provider),
            palette,
            cx,
        ));
    }
    box_div
}

fn render_signed_out_disclosure(
    provider: &str,
    signed_out: &[&AccountInfo],
    expanded: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let prov = provider.to_owned();
    let chevron = if expanded { "▾" } else { "▸" };
    let mut stack = col(4.0).child(
        muted(format!("{chevron} signed out ({})", signed_out.len()), 11.0, palette)
            .id(format!("lim-so-{prov}"))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(ActiveSheet::Limits { signed_out_expanded }) = &mut this.ui.sheet
                    && !signed_out_expanded.remove(&prov)
                {
                    signed_out_expanded.insert(prov.clone());
                }
                cx.notify();
            })),
    );
    if expanded {
        for acct in signed_out {
            stack = stack.child(muted(format!("• {} ({})", acct.name, acct.state), 11.0, palette));
        }
    }
    stack
}

fn render_account_row(acct: &AccountInfo, is_active: bool, now: i64, palette: &Palette) -> Div {
    let now_u64 = u64::try_from(now.max(0)).unwrap_or(0);
    let header = wrap_row(6.0)
        .child(fg_bold(acct.name.clone(), 12.0, palette))
        .when(is_active, |r| r.child(pill("active", hsla(palette.ok))))
        .when(acct.runs > 0, |r| {
            r.child(pill(format!("{} runs", acct.runs), hsla(palette.mute)))
        })
        .when(acct.ending, |r| r.child(pill("ending", hsla(palette.warn))))
        .when_some(acct.limited_until.filter(|&ts| ts > now_u64), |r, until| {
            let rem = fmt_reset_in(Some(until), now).unwrap_or_else(|| "rate-limited".to_owned());
            r.child(pill(rem, hsla(palette.bad)))
        });
    acct.windows.iter().fold(col(4.0).child(header), |c, win| {
        c.child(render_usage_window(win, now, palette))
    })
}

fn render_usage_window(win: &UsageWindow, now: i64, palette: &Palette) -> Div {
    let left = window_left_pct(win);
    let pace = pace_left_pct(win, now);
    let reset = fmt_reset_in(win.resets_at, now).unwrap_or_default();
    col(2.0)
        .child(
            between(6.0)
                .child(toned(
                    format!("{} · {left}% left", win.label),
                    11.0,
                    quota_tone(left),
                    palette,
                ))
                .child(muted(reset, 11.0, palette)),
        )
        .child(limit_bar(left, pace, palette))
}

fn render_heavy_slots_card(st: &drover_client::StatusSnapshot, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let max = st.heavy.max.max(st.heavy_cap);
    let active = st.heavy.active.max(st.heavy_in_flight);
    let box_div = card(palette, None).flex().flex_col().gap(px(6.0)).child(fg_bold(
        format!("heavy slots · {active}/{max}"),
        12.0,
        palette,
    ));
    if st.heavy.holders.is_empty() {
        return box_div.child(muted("all heavy slots idle", 11.0, palette));
    }
    st.heavy.holders.iter().enumerate().fold(box_div, |b, (idx, h)| {
        let lane = h.lane.clone();
        b.child(
            between(8.0)
                .child(fg(
                    format!("slot {} · {} ({}/{})", idx + 1, h.lane, h.repo, h.role),
                    11.0,
                    palette,
                ))
                .child(
                    btn(format!("heavy-lane-{idx}"), "tail", palette, Some(Tone::Cyan))
                        .on_click(cx.listener(move |this, _, _, cx| this.open_lane_tail(lane.clone(), cx))),
                ),
        )
    })
}

fn render_host_health_card(hh: &crate::model::fmt::HostHealth, now: i64, palette: &Palette) -> Div {
    let title = if hh.name.is_empty() {
        "host & backup".to_owned()
    } else {
        format!("host · {}", hh.name)
    };
    let mut box_div = card(palette, hh.backup.as_ref().map(|b| b.tone))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(fg_bold(title, 12.0, palette));
    if let Some(bk) = &hh.backup {
        let age = bk.last_at.map_or_else(String::new, |ts| fmt_age(ts, now));
        let line = if !bk.error.is_empty() {
            format!("backup {}: {}", bk.state, bk.error)
        } else if !age.is_empty() {
            format!("backup {} ({age} ago)", bk.state)
        } else {
            format!("backup {}", bk.state)
        };
        box_div = box_div.child(toned(line, 11.0, bk.tone, palette));
    }
    hh.facts
        .iter()
        .fold(box_div, |b, (k, v)| b.child(muted(format!("{k}: {v}"), 11.0, palette)))
}

pub(crate) fn render_event_sheet(state: &EventSheetState, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let ev = &state.event;
    let now = now_unix_secs();
    col(8.0)
        .child(render_event_meta_and_actions(ev, now, palette, cx))
        .child(render_event_structured_fields(ev, palette, cx))
        .when_some(event_pr_number(ev), |c, pr_num| {
            c.child(render_event_pr_section(state, pr_num, palette, cx))
        })
        .child(render_event_raw_json(state, palette, cx))
}

fn render_event_meta_and_actions(
    ev: &drover_client::EventRecord,
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let mut actions = wrap_row(6.0)
        .child(pill(
            ev.kind.replace('-', " "),
            tone_hsla(palette, drover_client::presentation::board::event_tone(&ev.kind)),
        ))
        .child(pill(ev.repo.clone(), hsla(palette.cyan)))
        .child(muted(format!("#{} · {}", ev.seq, fmt_age(ev.ts, now)), 11.0, palette));

    if let Some(issue) = ev.issue {
        let repo = ev.repo.clone();
        actions = actions.child(
            btn("ev-open-iss", format!("issue #{issue}"), palette, Some(Tone::Ok))
                .on_click(cx.listener(move |this, _, _, cx| this.open_issue_detail(&repo, issue, cx))),
        );
    }
    if let Some(sha) = event_sha(ev) {
        let full = sha.to_owned();
        let short: String = sha.chars().take(8).collect();
        actions = actions.child(
            btn("ev-copy-sha", format!("copy {short}"), palette, Some(Tone::Cyan)).on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(full.clone()));
                    this.ui.show_toast(format!("copied {full}"), Tone::Ok);
                    cx.notify();
                },
            )),
        );
    }
    if let Some(lane) = event_lane_name(ev) {
        let lane_owned = lane.to_owned();
        actions = actions.child(
            btn("ev-jump-lane", format!("lane: {lane}"), palette, Some(Tone::Purple))
                .on_click(cx.listener(move |this, _, _, cx| this.open_lane_tail(lane_owned.clone(), cx))),
        );
    }
    actions
}

fn render_event_structured_fields(
    ev: &drover_client::EventRecord,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let Some(obj) = ev.data.as_object().filter(|m| !m.is_empty()) else {
        return div();
    };
    obj.iter()
        .fold(card(palette, None).flex().flex_col().gap(px(4.0)), |b, (k, v)| {
            if let Some(text) = v.as_str()
                && matches!(
                    k.as_str(),
                    "body" | "summary" | "question" | "answer" | "description" | "notes" | "message"
                )
            {
                return b
                    .child(muted(k.clone(), 11., palette))
                    .child(super::super::activity::rich_text(
                        format!("event-{k}"),
                        text,
                        palette,
                        cx,
                    ));
            }
            let val = match v {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            b.child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.0))
                    .child(muted(format!("{k}:"), 11.0, palette))
                    .child(fg(val, 11.0, palette).flex_1()),
            )
        })
}

fn render_event_pr_section(
    state: &EventSheetState,
    pr_num: u64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let (seq, repo) = (state.event.seq, state.event.repo.clone());
    let label = if state.diff_expanded {
        "hide diff"
    } else {
        "show unified diff"
    };
    let pr_summary = if state.pr_loading {
        muted("loading PR summary…", 11.0, palette)
    } else if let Some(pr) = &state.pr {
        card(palette, None)
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(fg_bold(pr.title.clone(), 12.0, palette))
            .when(!pr.body.trim().is_empty(), |b| {
                b.child(super::super::activity::rich_text("pr-body", &pr.body, palette, cx))
            })
            .child(muted(
                format!("{} · {} → {}", pr.state, pr.head_branch, pr.base_branch),
                11.0,
                palette,
            ))
    } else if let Some(err) = &state.pr_error {
        toned(err.clone(), 11.0, Tone::Bad, palette)
    } else {
        div()
    };

    col(6.0)
        .child(section_heading(format!("PR #{pr_num}"), Tone::Purple, palette))
        .child(pr_summary)
        .child(
            bracket_btn(
                "ev-diff-toggle",
                label,
                palette,
                state.diff_expanded,
                Some(Tone::Cyan),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let load_sheet_id = if let Some(ActiveSheet::Event(ev_st)) = &mut this.ui.sheet {
                    ev_st.diff_expanded = !ev_st.diff_expanded;
                    if ev_st.diff_expanded && ev_st.diff.is_none() && !ev_st.diff_loading {
                        ev_st.diff_loading = true;
                        this.ui.current_sheet_id()
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(sheet_id) = load_sheet_id {
                    this.backend.load_event_diff(sheet_id, seq, repo.clone(), pr_num);
                }
                cx.notify();
            })),
        )
        .when(state.diff_expanded, |c| c.child(render_diff_viewer(state, palette, cx)))
}

fn render_diff_viewer(state: &EventSheetState, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    if state.diff_loading {
        return muted("loading diff…", 11.0, palette);
    }
    if let Some(err) = &state.diff_error {
        return toned(err.clone(), 11.0, Tone::Bad, palette);
    }
    let Some(diff) = &state.diff else {
        return muted("empty diff", 11.0, palette);
    };
    super::super::activity::diff(diff, palette, cx)
}

fn render_event_raw_json(state: &EventSheetState, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let lbl = if state.raw_json_expanded {
        "hide raw JSON"
    } else {
        "raw JSON"
    };
    col(6.0)
        .child(
            bracket_btn(
                "ev-raw-json",
                lbl,
                palette,
                state.raw_json_expanded,
                Some(Tone::Muted),
                false,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(ActiveSheet::Event(ev_st)) = &mut this.ui.sheet {
                    ev_st.raw_json_expanded = !ev_st.raw_json_expanded;
                }
                cx.notify();
            })),
        )
        .when(state.raw_json_expanded, |c| {
            let pretty = serde_json::to_string_pretty(&state.event).unwrap_or_default();
            c.child(
                card(palette, None)
                    .text_size(px(11.0))
                    .text_color(hsla(palette.mute))
                    .child(pretty),
            )
        })
}

pub(crate) fn render_lane_tail_sheet(
    app: &DroverApp,
    state: &LaneTailState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let lane = app.ui.lane_tail_run();
    let mut stack = col(10.).h_full().min_h(px(0.0));
    if let Some(l) = lane {
        let item = drover_client::presentation::fleet::lane_row(&app.ui.board.snapshot, l, app.fresh());
        stack = stack.child(super::super::lanes::lane_summary(l, &item, true, palette, cx).flex_shrink_0());
    } else {
        stack = stack.child(fg_bold(state.name.clone(), 14., palette));
    }
    let lane_busy = app.ui.is_lane_action_busy(&state.name) || !app.fresh();
    stack
        .child(render_lane_controls(state, lane, lane_busy, palette, cx))
        .child(super::super::activity::transcript_view(app, state, palette, cx))
}

fn render_lane_controls(
    state: &LaneTailState,
    lane: Option<&drover_client::LaneInfo>,
    lane_busy: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let is_live = lane.is_some_and(drover_client::LaneInfo::is_live);
    let mut r = wrap_row(6.0);
    if let Some((repo, issue)) = lane.and_then(|l| l.repo.clone().zip(l.issue)) {
        r = r.child(
            btn(
                "lt-view-iss",
                format!("issue {repo}#{issue}"),
                palette,
                Some(Tone::Accent),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open_issue_detail(&repo, issue, cx))),
        );
    }
    r = r.child(
        bracket_btn("lt-refresh", "Refresh", palette, false, None, state.loading).on_click(cx.listener(
            move |this, _, _, cx| {
                this.refresh_tail(false);
                cx.notify();
            },
        )),
    );
    if is_live {
        r = r.child(render_lane_live_controls(state, lane_busy, palette, cx));
    }
    r
}

fn render_lane_live_controls(state: &LaneTailState, busy: bool, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let ctrl_btn = |id: &'static str, label: &'static str, tone: Tone, kill: bool, cx: &mut Context<DroverApp>| {
        let name = state.name.clone();
        bracket_btn(id, label, palette, false, Some(tone), busy).on_click(cx.listener(move |this, _, _, cx| {
            if !busy && this.ui.review_lane_tail_change() {
                this.refresh_tail(false);
                cx.notify();
                return;
            }
            let run = match &this.ui.sheet {
                Some(ActiveSheet::LaneTail(lt)) if lt.run.controllable(&this.ui.board.snapshot.lanes) => {
                    Some(lt.run.clone())
                }
                _ => None,
            };
            if !busy
                && this.fresh()
                && let Some(run) = run
                && this.ui.begin_lane_action(&name)
            {
                let actor = this.ui.effective_actor().to_owned();
                let sheet_id = this.ui.current_sheet_id();
                this.backend.lane_control(run, kill, actor, sheet_id);
                cx.notify();
            }
        }))
    };
    let mut r = row(6.0).child(ctrl_btn("lt-stop", "Stop gracefully", Tone::Warn, false, cx));
    if state.kill_confirm {
        r = r
            .child(ctrl_btn("lt-kill-yes", "confirm kill", Tone::Bad, true, cx))
            .child(
                bracket_btn("lt-kill-no", "cancel", palette, false, Some(Tone::Muted), busy).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if !busy && let Some(ActiveSheet::LaneTail(lt)) = &mut this.ui.sheet {
                            lt.kill_confirm = false;
                        }
                        cx.notify();
                    },
                )),
            );
    } else {
        r = r.child(
            bracket_btn("lt-kill", "Kill…", palette, false, Some(Tone::Bad), busy).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !busy && let Some(ActiveSheet::LaneTail(lt)) = &mut this.ui.sheet {
                        lt.kill_confirm = true;
                    }
                    cx.notify();
                },
            )),
        );
    }
    r
}

pub(crate) fn render_job_detail_sheet(
    app: &DroverApp,
    repo: &str,
    job_name: &str,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let Some(job) = app.ui.find_job(repo, job_name) else {
        return div().child(empty_line("job not found in current snapshot", palette));
    };
    let now = now_unix_secs();
    let eff = effective_job_status(job, &app.ui.board.snapshot.lanes, &app.ui.job_running);
    let timing = job_timing(job, now, eff.is_running);

    let mut stack = col(8.0)
        .child(render_job_detail_actions(repo, job_name, job, &eff, palette, cx))
        .child(muted(
            format!("{} · {}", timing.last_text, timing.next_text),
            11.0,
            palette,
        ));
    stack = job_output(stack, job, palette, cx);
    if !job.metrics.is_empty() {
        let table = job
            .metrics
            .iter()
            .fold(card(palette, None).flex().flex_col().gap(px(4.0)), |t, m| {
                let tr = metric_trend(m);
                let prev = if tr.prev_text.is_empty() {
                    String::new()
                } else {
                    format!(" (prev {})", tr.prev_text)
                };
                t.child(toned(format!("{}{prev}", tr.label), 11.0, tr.tone, palette))
            });
        stack = stack
            .child(section_heading("Ratchet metrics", Tone::Purple, palette))
            .child(table);
    }
    let recent = job_events_for(&app.ui.board.snapshot.events, repo, job_name);
    stack
        .child(section_heading(
            format!("Recent runs ({})", recent.len()),
            Tone::Muted,
            palette,
        ))
        .child(render_job_recent_runs(&recent, now, palette, cx))
}

fn job_output(mut stack: Div, job: &drover_client::JobInfo, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    for (text, tone) in [
        (job.error.as_deref(), Tone::Bad),
        (job.skip_reason.as_deref(), Tone::Warn),
    ] {
        if let Some(value) = text.filter(|s| !s.trim().is_empty()) {
            stack = stack.child(toned(value.to_owned(), 13., tone, palette));
        }
    }
    if let Some(value) = job
        .last_summary
        .as_deref()
        .or(job.summary.as_deref())
        .filter(|s| !s.trim().is_empty())
    {
        stack = stack.child(super::super::activity::rich_text("job-summary", value, palette, cx));
    }
    if let Some(tail) = job.last_tail.as_deref().filter(|s| !s.trim().is_empty()) {
        stack = stack
            .child(
                between(6.)
                    .child(section_heading("Latest output", Tone::Muted, palette))
                    .child(super::super::activity::copy(
                        "copy-job".to_owned(),
                        tail.to_owned(),
                        palette,
                        cx,
                    )),
            )
            .child(super::super::activity::rich_text("job-tail", tail, palette, cx));
    }
    stack
}

fn render_job_detail_actions(
    repo: &str,
    job_name: &str,
    job: &drover_client::JobInfo,
    eff: &crate::model::fmt::ops::EffectiveJobStatus,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let cadence = fmt_cadence(job.interval_secs);
    let (r_run, j_run, is_running) = (repo.to_owned(), job_name.to_owned(), eff.is_running);
    let mut actions = wrap_row(6.0)
        .child(pill(eff.status, tone_hsla(palette, eff.tone)))
        .when(!cadence.is_empty(), |r| r.child(pill(cadence, hsla(palette.mute))))
        .child(
            bracket_btn(
                "jd-run",
                if is_running { "running" } else { "run now" },
                palette,
                false,
                Some(Tone::Ok),
                is_running,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !is_running && this.ui.begin_job_run(&r_run, &j_run) {
                    this.backend.run_job(r_run.clone(), j_run.clone());
                    cx.notify();
                }
            })),
        );
    if let Some(lane) = eff.active_lane.as_deref() {
        let lane_owned = lane.to_owned();
        actions = actions.child(
            btn("jd-lane", format!("lane: {lane}"), palette, Some(Tone::Cyan))
                .on_click(cx.listener(move |this, _, _, cx| this.open_lane_tail(lane_owned.clone(), cx))),
        );
    }
    if let Some(oi) = job_open_issue(job) {
        let (r_iss, n) = (repo.to_owned(), oi.number);
        actions = actions.child(
            btn("jd-issue", format!("open issue #{n}"), palette, Some(Tone::Warn))
                .on_click(cx.listener(move |this, _, _, cx| this.open_issue_detail(&r_iss, n, cx))),
        );
    }
    actions
}

fn render_job_recent_runs(
    recent: &[&drover_client::EventRecord],
    now: i64,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if recent.is_empty() {
        return div().child(empty_line("no recent run events loaded", palette));
    }
    recent.iter().take(10).fold(col(0.0), |c, ev| {
        let ev_click = (*ev).clone();
        c.child(
            fg(
                format!("#{} · {} · {}", ev.seq, ev.kind, fmt_age(ev.ts, now)),
                11.0,
                palette,
            )
            .id(format!("jd-ev-{}", ev.seq))
            .py(px(4.0))
            .border_b_1()
            .border_color(hsla(palette.line))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.open_event_sheet(ev_click.clone(), cx))),
        )
    })
}
