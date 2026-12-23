use super::super::activity::{copy, rich_text};
use drover_client::{
    QueueEntry,
    icons::Icon,
    presentation::{board::VerdictEntry, fleet, work},
};
use gpui::prelude::*;
use gpui::{Context, Div, div, px};

use crate::model::controller::{ActiveSheet, BacklogSheetState, IssueSheetState, NewIssueState};
use crate::model::fmt::board::{StepState, filter_backlog_issues, issue_verdicts, workflow_steps};
use crate::model::fmt::{Tone, fmt_age, now_unix_secs};
use crate::model::theme::Palette;

use super::super::DroverApp;
use super::super::input::{FieldState, InputTarget, text_field_box, text_field_box_with_state};
use super::super::style::{
    between, bracket_btn, btn, card, chip, col, empty_line, fg, fg_bold, glyph, headline, hsla, list_row, muted, pill,
    row, section_heading, tone_hsla, toned, wrap_row,
};

pub(crate) fn render_issue_sheet(
    app: &DroverApp,
    sheet: &IssueSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let q = app.ui.find_queue_entry(&sheet.repo, sheet.number);
    let snap = &app.ui.board.snapshot;
    let events = snap.events.iter().chain(&sheet.extra_events);
    let verdicts = issue_verdicts(q, events.clone(), &sheet.repo, sheet.number);
    let failed = verdicts.first().filter(|v| v.tone == Tone::Bad);
    let history = verdicts.iter().skip(usize::from(failed.is_some()));
    let mut content = col(12.)
        .child(render_issue_meta(sheet, q, now_unix_secs(), palette))
        .when_some(q, |c, entry| attention(c, app, entry, palette, cx))
        .when_some(failed, |c, v| c.child(render_verdict("latest", v, palette, cx)))
        .when(!sheet.body.trim().is_empty(), |c| {
            c.child(section_heading("Description", Tone::Muted, palette))
                .child(rich_text("description", &sheet.body, palette, cx))
        })
        .child(disclosure("Queue actions", sheet, palette, cx))
        .when(sheet.sections.contains("Queue actions"), |c| {
            c.child(render_issue_actions(app, sheet, q, palette, cx))
        })
        .child(disclosure("Technical details", sheet, palette, cx));
    if sheet.sections.contains("Technical details") {
        let checks = work::checks(q, events, &sheet.repo, sheet.number);
        content = content.child(technical(sheet, q, checks, palette, cx));
    }
    if history.len() > 0 {
        content = content.child(disclosure("Review history", sheet, palette, cx));
        if sheet.sections.contains("Review history") {
            for (idx, v) in history.enumerate() {
                content = content.child(render_verdict(&idx.to_string(), v, palette, cx));
            }
        }
    }
    content.when_some(sheet.extra_events_error.as_ref(), |c, err| {
        c.child(toned(
            format!("Could not refresh issue history · {err}"),
            12.,
            Tone::Warn,
            palette,
        ))
    })
}

fn disclosure(
    label: &'static str,
    sheet: &IssueSheetState,
    p: &Palette,
    cx: &Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let arrow = if sheet.sections.contains(label) { "▾" } else { "▸" };
    fg_bold(format!("{arrow}  {label}"), 13., p)
        .id(label)
        .py(px(7.))
        .border_t_1()
        .border_color(hsla(p.line))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            if let Some(ActiveSheet::Issue(view)) = &mut this.ui.sheet {
                if !view.sections.remove(label) {
                    view.sections.insert(label);
                }
                this.ui.clear_input();
                cx.notify();
            }
        }))
}

fn attention(content: Div, app: &DroverApp, q: &QueueEntry, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let snap = &app.ui.board.snapshot;
    let fresh = app.fresh();
    let running = fleet::active_check(snap, q, fresh);
    let status = work::queue_status(snap, q, running, fresh);
    let mut content = super::super::queue::conditions(content, app, q, p);
    if running && status.moving {
        let age = status
            .started
            .map_or_default(|ts| format!(" · {}", fmt_age(ts, now_unix_secs())));
        content = content.child(toned(format!("Checks running{age}"), 13., Tone::Cyan, p));
    }
    for ask in snap
        .asks
        .iter()
        .filter(|a| a.is_open() && a.repo == q.repo && a.issue == Some(q.issue))
    {
        content = content
            .child(rich_text(format!("ask-{}", ask.id), &ask.question, p, cx))
            .child(
                btn(format!("respond-{}", ask.id), "Needs you →", p, Some(Tone::Warn)).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.ui.open_sheet(ActiveSheet::Requests);
                        cx.notify();
                    },
                )),
            );
    }
    content
}

fn technical(
    sheet: &IssueSheetState,
    q: Option<&QueueEntry>,
    checks: Option<work::Checks>,
    p: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let mut body = col(8.).when(!sheet.labels.is_empty(), |r| {
        r.child(muted(sheet.labels.join(" · "), 12., p))
    });
    if let Some(entry) = q {
        body = body
            .child(render_workflow_bar(entry, p))
            .child(muted(
                format!(
                    "Round {}  {}",
                    entry.round,
                    entry.head_sha.as_deref().unwrap_or_default()
                ),
                12.,
                p,
            ))
            .when_some(entry.lane.clone(), |r, name| r.child(muted(name, 12., p)));
        if let Some(v) = &entry.workflow.verify {
            body = body.child(if v.pass {
                toned("Verify · Passed", 12., Tone::Ok, p)
            } else {
                toned("Verify · Failed", 12., Tone::Bad, p)
            });
        }
        if let Some(conf) = &entry.workflow.update_conflict {
            body = body.child(toned(
                format!("Update conflict · {}", conf.files.join(", ")),
                12.,
                Tone::Bad,
                p,
            ));
        }
        for (key, note) in &entry.workflow.notes {
            body = body
                .child(fg_bold(key.clone(), 13., p))
                .child(rich_text(format!("note-{key}"), note, p, cx));
        }
    }
    if let Some(report) = checks {
        body = body.child(check_results(sheet, report, p, cx));
    }
    body.when_some(q.and_then(|entry| entry.pr_number), |r, n| {
        r.child(render_issue_diff(sheet, n, p, cx))
    })
}

fn check_results(sheet: &IssueSheetState, report: work::Checks, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let mut body = col(8.);
    body = body
        .child(toned(report.heading, 13., report.tone, p))
        .child(muted(report.summary, 12., p));
    for gate in report.gates {
        body = body.child(between(8.).child(fg(gate.name, 12., p)).child(toned(
            format!("{} {}", gate.status, gate.time),
            12.,
            gate.tone,
            p,
        )));
    }
    if !report.tail.is_empty() {
        body = body.child(disclosure("Check output", sheet, p, cx));
        if sheet.sections.contains("Check output") {
            body = body
                .child(copy("copy-checks".into(), report.tail.clone(), p, cx))
                .child(fg(report.tail, 12., p).font_family("Menlo"));
        }
    }
    body
}

fn render_issue_diff(sheet: &IssueSheetState, n: u64, p: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let diff = sheet.diff.as_ref().filter(|d| d.number == n);
    let label = if diff.is_some() { "Hide diff" } else { "View diff" };
    let header = between(6.)
        .child(
            row(5.)
                .child(super::super::style::glyph(
                    drover_client::icons::Icon::Pull,
                    hsla(p.link),
                    14.,
                ))
                .child(toned(format!("PR #{n}"), 13., Tone::Accent, p)),
        )
        .child(
            btn("issue-diff", label, p, Some(Tone::Accent)).on_click(cx.listener(move |this, _, _, cx| {
                if let Some(id) = this.ui.current_sheet_id()
                    && let Some(ActiveSheet::Issue(current)) = &mut this.ui.sheet
                {
                    if current.diff.as_ref().is_some_and(|d| d.number == n) {
                        current.diff = None;
                    } else {
                        current.diff = Some(crate::model::controller::IssueDiff {
                            number: n,
                            response: None,
                        });
                        this.backend.load_issue_diff(id, current.repo.clone(), n);
                    }
                    cx.notify();
                }
            })),
        );
    col(6.).child(header).when_some(diff, |r, d| match d.response.as_ref() {
        None => r.child(muted("Loading diff…", 12., p)),
        Some(Err(message)) => r.child(toned(message.clone(), 12., Tone::Bad, p)),
        Some(Ok(raw)) => r.child(super::super::activity::diff(raw, p, cx)),
    })
}

fn render_issue_meta(sheet: &IssueSheetState, q: Option<&QueueEntry>, now: i64, palette: &Palette) -> Div {
    let mut badges = wrap_row(6.0)
        .child(pill(sheet.state.clone(), hsla(palette.accent)))
        .when(sheet.paused, |r| r.child(pill("repo paused", hsla(palette.warn))));
    if let Some(entry) = q {
        badges = badges
            .child(pill(
                entry.stage.as_str(),
                super::super::style::tone_hsla(palette, work::phase(entry.stage.as_str()).tone),
            ))
            .when_some(entry.pr_number, |r, pr| {
                r.child(
                    row(4.)
                        .child(super::super::style::glyph(
                            drover_client::icons::Icon::Pull,
                            hsla(palette.link),
                            14.,
                        ))
                        .child(pill(format!("PR #{pr}"), hsla(palette.link))),
                )
            });
    }
    if let Some(sha) = sheet.merge_sha.as_deref() {
        let short: String = sha.chars().take(10).collect();
        badges = badges.child(pill(format!("merged {short}"), hsla(palette.ok)));
    }
    if let Some(age) = sheet.merged_at.map(|ts| fmt_age(ts, now)).filter(|a| !a.is_empty()) {
        badges = badges.child(muted(format!("{age} ago"), 11.0, palette));
    }
    col(6.0)
        .child(fg_bold(sheet.title.clone(), 17.0, palette))
        .child(badges)
}

fn render_workflow_bar(q: &QueueEntry, palette: &Palette) -> Div {
    workflow_steps(q).into_iter().fold(wrap_row(4.0), |r, step| {
        let color = match step.state {
            StepState::Done => hsla(palette.ok),
            StepState::Active => hsla(palette.accent),
            StepState::Fail => hsla(palette.bad),
            StepState::Todo => hsla(palette.mute),
        };
        r.child(pill(step.id, color))
    })
}

fn render_issue_actions(
    app: &DroverApp,
    sheet: &IssueSheetState,
    q: Option<&QueueEntry>,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let (repo, num) = (sheet.repo.clone(), sheet.number);
    let actions = app.ui.issue_sheet_actions(sheet);
    let mut r = wrap_row(6.0);

    if let Some(entry) = q {
        let busy = app.ui.has_edits() || app.ui.is_issue_action_busy(&entry.repo, entry.issue);
        let is_first = app.ui.board.repo_queue_order(&entry.repo).first() == Some(&entry.issue);
        if actions.can_queue_act {
            r = append_active_queue_buttons(r, entry, is_first, sheet.blockers_open, busy, palette, cx);
        }
        r = append_remove_and_lane_buttons(r, entry, actions.can_remove, busy, palette, cx);
    } else if actions.can_enqueue {
        r = r.child(render_enqueue_button(
            repo.clone(),
            num,
            app.ui.is_issue_enqueuing(&repo, num),
            palette,
            cx,
        ));
    }

    let r_filt = repo.clone();
    r = r.child(
        btn("iss-filter-repo", format!("filter {repo}"), palette, None).on_click(cx.listener(move |this, _, _, cx| {
            this.ui.show_repo_queue(&r_filt);
            this.persist_prefs();
            cx.notify();
        })),
    );
    col(6.0)
        .child(r)
        .when(actions.can_queue_act && sheet.blockers_open, |c| {
            c.child(render_blockers_editor(app, sheet, palette, cx))
        })
}

fn render_enqueue_button(
    repo: String,
    num: u64,
    enqueuing: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    bracket_btn(
        "iss-enq",
        if enqueuing { "queuing…" } else { "enqueue" },
        palette,
        false,
        Some(Tone::Ok),
        enqueuing,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        let allowed = !enqueuing
            && matches!(
                &this.ui.sheet,
                Some(ActiveSheet::Issue(s))
                    if s.repo == repo && s.number == num && this.ui.issue_sheet_actions(s).can_enqueue
            );
        if allowed && this.ui.begin_issue_enqueue(&repo, num) {
            let actor = this.ui.effective_actor().to_owned();
            let sheet_id = this.ui.current_sheet_id();
            this.backend.queue_add(repo.clone(), num, actor, sheet_id);
            cx.notify();
        }
    }))
}

fn append_active_queue_buttons(
    mut r: Div,
    entry: &QueueEntry,
    is_first: bool,
    blockers_open: bool,
    busy: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let (repo_top, repo_park, num) = (entry.repo.clone(), entry.repo.clone(), entry.issue);
    let parked = entry.stage == drover_client::IssueStage::Parked;
    if !is_first {
        r = r.child(
            bracket_btn("iss-top", "move to top", palette, false, Some(Tone::Accent), busy).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !busy && this.ui.begin_issue_action(&repo_top, num) {
                        let actor = this.ui.effective_actor().to_owned();
                        let sheet_id = this.ui.current_sheet_id();
                        this.backend.queue_move_top(repo_top.clone(), num, actor, sheet_id);
                        cx.notify();
                    }
                },
            )),
        );
    }
    r.child(
        bracket_btn(
            "iss-park",
            if parked { "unpark" } else { "park" },
            palette,
            false,
            Some(Tone::Warn),
            busy,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if !busy && this.ui.begin_issue_action(&repo_park, num) {
                let actor = this.ui.effective_actor().to_owned();
                let sheet_id = this.ui.current_sheet_id();
                this.backend
                    .queue_set_parked(repo_park.clone(), num, !parked, actor, sheet_id);
                cx.notify();
            }
        })),
    )
    .child(render_blockers_toggle_button(blockers_open, palette, cx))
}

fn render_blockers_toggle_button(
    blockers_open: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    bracket_btn(
        "iss-blockers",
        "blockers",
        palette,
        blockers_open,
        Some(Tone::Purple),
        false,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        let allowed = matches!(
            &this.ui.sheet,
            Some(ActiveSheet::Issue(s)) if this.ui.issue_sheet_actions(s).can_queue_act
        );
        if !allowed {
            return;
        }
        let opened = match &mut this.ui.sheet {
            Some(ActiveSheet::Issue(s)) => {
                s.blockers_open = !s.blockers_open;
                Some(s.blockers_open)
            }
            _ => None,
        };
        match opened {
            Some(true) => this.ui.active_input = Some(InputTarget::IssueBlockers),
            Some(false) if this.ui.active_input == Some(InputTarget::IssueBlockers) => this.ui.clear_input(),
            _ => {}
        }
        cx.notify();
    }))
}

fn append_remove_and_lane_buttons(
    mut r: Div,
    entry: &QueueEntry,
    can_remove: bool,
    busy: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if can_remove {
        let (repo_rem, num) = (entry.repo.clone(), entry.issue);
        r = r.child(
            bracket_btn("iss-rem", "remove", palette, false, Some(Tone::Bad), busy).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !busy && this.ui.begin_issue_action(&repo_rem, num) {
                        let sheet_id = this.ui.current_sheet_id();
                        this.backend.queue_remove(repo_rem.clone(), num, sheet_id);
                        cx.notify();
                    }
                },
            )),
        );
    }
    if let Some(lane_name) = entry.lane.as_deref() {
        let lane_owned = lane_name.to_owned();
        r = r.child(
            btn("iss-lane", format!("lane: {lane_name}"), palette, Some(Tone::Cyan))
                .on_click(cx.listener(move |this, _, _, cx| this.open_lane_tail(lane_owned.clone(), cx))),
        );
    }
    r
}

fn render_blockers_editor(
    app: &DroverApp,
    sheet: &IssueSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let focused = app.ui.active_input == Some(InputTarget::IssueBlockers);
    let busy = app.ui.is_issue_action_busy(&sheet.repo, sheet.number);

    row(6.0)
        .child(
            div().flex_1().child(
                text_field_box_with_state(
                    "iss-blockers-in",
                    &sheet.blockers_input,
                    "blocked by issue numbers (e.g. 12, 18)…",
                    FieldState::from_flags(focused, busy),
                    false,
                    false,
                    palette,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if this.ui.focus_input(InputTarget::IssueBlockers) {
                        cx.notify();
                    }
                })),
            ),
        )
        .child(
            bracket_btn("iss-blockers-set", "set", palette, false, Some(Tone::Ok), busy).on_click(cx.listener(
                move |this, _, _, cx| {
                    if !busy {
                        this.submit_active_input(&InputTarget::IssueBlockers, cx);
                    }
                },
            )),
        )
}

fn render_verdict(id: &str, v: &VerdictEntry, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let age = fmt_age(v.ts, now_unix_secs());
    card(palette, Some(v.tone))
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(
            between(8.)
                .child(pill(format!("{} · {}", v.kind, v.verdict), tone_hsla(palette, v.tone)))
                .when(!age.is_empty(), |r| r.child(muted(age, 11., palette))),
        )
        .when(!v.body.is_empty(), |b| {
            b.child(rich_text(format!("verdict-{id}"), &v.body, palette, cx))
        })
}

pub(crate) fn render_new_issue_sheet(
    app: &DroverApp,
    form: &NewIssueState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let can_submit = app.ui.can_submit_new_issue(form);
    let submit_label = if form.submitting { "creating…" } else { "create issue" };
    col(8.0)
        .child(muted("repository", 11.0, palette))
        .child(render_new_issue_repo_picker(
            app,
            &form.repo,
            form.submitting,
            palette,
            cx,
        ))
        .child(render_new_issue_fields(app, form, palette, cx))
        .child(
            between(8.0)
                .child(
                    bracket_btn(
                        "ni-enqueue",
                        if form.enqueue { "enqueue: yes" } else { "enqueue: no" },
                        palette,
                        form.enqueue,
                        Some(Tone::Ok),
                        form.submitting,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ActiveSheet::NewIssue(st)) = &mut this.ui.sheet
                            && !st.submitting
                        {
                            st.enqueue = !st.enqueue;
                        }
                        cx.notify();
                    })),
                )
                .child(
                    bracket_btn("ni-submit", submit_label, palette, false, Some(Tone::Ok), !can_submit)
                        .on_click(cx.listener(|this, _, _, cx| submit_new_issue(this, cx))),
                ),
        )
}

fn render_new_issue_repo_picker(
    app: &DroverApp,
    selected: &str,
    submitting: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let repos = app.ui.known_repos();
    if repos.is_empty() {
        return div().child(empty_line("no repositories configured on this server", palette));
    }
    repos.iter().fold(wrap_row(6.0), |r, repo| {
        let name = repo.name.clone();
        r.child(
            bracket_btn(
                format!("ni-repo-{name}"),
                name.clone(),
                palette,
                selected == repo.name,
                None,
                submitting,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(ActiveSheet::NewIssue(st)) = &mut this.ui.sheet
                    && !st.submitting
                {
                    st.repo.clone_from(&name);
                }
                cx.notify();
            })),
        )
    })
}

fn render_new_issue_fields(
    app: &DroverApp,
    form: &NewIssueState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let disabled = form.submitting;
    let field = |id, val: &str, ph, target: InputTarget, multi: bool, cx: &mut Context<DroverApp>| {
        let focused = app.ui.active_input.as_ref() == Some(&target);
        text_field_box_with_state(
            id,
            val,
            ph,
            FieldState::from_flags(focused, disabled),
            multi,
            false,
            palette,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            if this.ui.focus_input(target.clone()) {
                cx.notify();
            }
        }))
    };
    col(8.0)
        .child(field(
            "ni-title",
            &form.title,
            "issue title…",
            InputTarget::NewIssueTitle,
            false,
            cx,
        ))
        .child(field(
            "ni-labels",
            &form.labels,
            "labels (comma separated, e.g. feat, epic:desktop)…",
            InputTarget::NewIssueLabels,
            false,
            cx,
        ))
        .child(field(
            "ni-body",
            &form.body,
            "issue description…",
            InputTarget::NewIssueBody,
            true,
            cx,
        ))
}

pub(crate) fn submit_new_issue(app: &mut DroverApp, cx: &mut Context<DroverApp>) {
    let Some((repo, req, sheet_id)) = app.ui.begin_new_issue_submit() else {
        cx.notify();
        return;
    };
    app.backend.create_issue(repo, req, Some(sheet_id));
    cx.notify();
}

pub(crate) fn render_backlog_sheet(
    app: &DroverApp,
    state: &BacklogSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let picker = app.ui.known_repos().iter().fold(wrap_row(6.0), |r, repo| {
        let name = repo.name.clone();
        r.child(
            chip(
                format!("bl-repo-{name}"),
                name.clone(),
                palette,
                state.repo == repo.name,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select_backlog_repo(name.clone(), cx))),
        )
    });
    let stack = col(8.0).child(picker).child(
        text_field_box(
            "bl-search",
            &state.search,
            "search unqueued backlog issues…",
            app.ui.active_input == Some(InputTarget::BacklogSearch),
            false,
            false,
            palette,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.ui.active_input = Some(InputTarget::BacklogSearch);
            cx.notify();
        })),
    );

    let stack =
        stack.child(row(8.).child(
            chip("bl-spike", "Spike · 30 min", palette, state.spike).on_click(cx.listener(|this, _, _, cx| {
                if let Some(ActiveSheet::Backlog(current)) = &mut this.ui.sheet {
                    current.spike = !current.spike;
                    cx.notify();
                }
            })),
        ));
    if state.loading {
        return stack.child(empty_line("Loading backlog…", palette));
    }
    if let Some(err) = &state.error {
        return stack.child(toned(err.clone(), 12.0, Tone::Bad, palette));
    }
    let filtered = filter_backlog_issues(&state.issues, &app.ui.board.snapshot.queue, &state.repo, &state.search);
    if filtered.is_empty() {
        return stack.child(empty_line("no unqueued open issues in this repo", palette));
    }
    filtered
        .into_iter()
        .fold(stack, |c, issue| c.child(render_backlog_row(state, issue, palette, cx)))
}

fn render_backlog_row(
    state: &BacklogSheetState,
    issue: &drover_client::HostIssue,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let (repo, repo_enq, num) = (state.repo.clone(), state.repo.clone(), issue.number);
    let enqueuing = state.enqueuing.contains(&num);
    let queued = state.queued_now.contains(&num);
    let spike = state.spike;
    let click_issue = issue.clone();
    let disabled = enqueuing || queued;
    let label = if enqueuing {
        "queuing…"
    } else if queued {
        "Queued"
    } else if spike {
        "Queue spike"
    } else {
        "Queue"
    };
    list_row(format!("bl-{repo}-{num}"), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            let sheet_id = this.ui.open_host_issue_sheet(&repo, &click_issue);
            this.backend.load_issue_events(sheet_id, repo.clone(), num);
            cx.notify();
        }))
        .child(
            row(8.0)
                .flex_1()
                .min_w(px(0.))
                .child(glyph(Icon::Inbox, hsla(palette.mute), 16.))
                .child(headline(&format!("{}#{num}", state.repo), &issue.title, false, palette)),
        )
        .child(
            bracket_btn(format!("bl-enq-{num}"), label, palette, false, Some(Tone::Ok), disabled).on_click(
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if !disabled && this.ui.begin_backlog_enqueue(&repo_enq, num) {
                        let actor = this.ui.effective_actor().to_owned();
                        this.backend.enqueue(
                            drover_client::QueueAddRequest::backlog(repo_enq.clone(), num, actor, spike),
                            None,
                        );
                        cx.notify();
                    }
                }),
            ),
        )
}
