//! Issue Detail sheet, New Issue modal form, and Backlog drawer.

use drover_client::QueueEntry;
use gpui::prelude::*;
use gpui::{Context, Div, FontWeight, div, px};

use crate::model::config::Tab;
use crate::model::controller::{ActiveSheet, BacklogSheetState, IssueSheetState, NewIssueState, QueueFilter};
use crate::model::fmt::board::{StepState, filter_backlog_issues, issue_verdicts, workflow_steps};
use crate::model::fmt::{Tone, fmt_age, now_unix_secs, parse_blockers};
use crate::model::theme::Palette;

use super::super::DroverApp;
use super::super::input::{FieldState, InputTarget, text_field_box, text_field_box_with_state};
use super::super::style::{bracket_btn, card, empty_line, hsla, list_row, pill, section_heading, tone_hsla};

/// Renders the Issue Detail sheet (queue item, open issue, or recently merged item).
pub(crate) fn render_issue_sheet(
    app: &DroverApp,
    sheet: &IssueSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let q = app.ui.find_queue_entry(&sheet.repo, sheet.number);
    let now = now_unix_secs();
    let mut col = div().w_full().flex().flex_col().gap(px(10.0));

    col = col.child(render_issue_meta(sheet, q, now, palette));
    if let Some(entry) = q {
        col = col.child(render_workflow_bar(entry, palette));
    }
    col = col.child(render_issue_actions(app, sheet, q, palette, cx));
    if let Some(checks_div) = render_issue_checks(app, sheet, q, palette) {
        col = col.child(checks_div);
    }
    col = col.child(render_issue_verdicts_section(app, sheet, q, now, palette));
    if let Some(err) = &sheet.extra_events_error {
        let (color, msg) = if sheet.extra_events.is_empty() {
            (hsla(palette.bad), format!("failed to load issue events: {err}"))
        } else {
            (hsla(palette.warn), err.clone())
        };
        col = col.child(div().text_size(px(11.0)).text_color(color).child(msg));
    }
    if !sheet.body.trim().is_empty() {
        col = col.child(section_heading("description", Tone::Muted, palette)).child(
            card(palette, None)
                .text_size(px(12.0))
                .text_color(hsla(palette.fg))
                .child(sheet.body.clone()),
        );
    }
    col
}

fn render_issue_meta(sheet: &IssueSheetState, q: Option<&QueueEntry>, now: i64, palette: &Palette) -> Div {
    let mut badges = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0));
    badges = badges.child(pill(sheet.state.clone(), hsla(palette.accent)));
    if sheet.paused {
        badges = badges.child(pill("repo paused", hsla(palette.warn)));
    }
    if let Some(entry) = q {
        badges = badges.child(pill(entry.stage.as_str(), hsla(palette.ok)));
        if entry.stage == drover_client::IssueStage::Parked {
            badges = badges.child(pill("parked", hsla(palette.warn)));
        }
        if let Some(pr) = entry.pr_number {
            badges = badges.child(pill(format!("PR #{pr}"), hsla(palette.cyan)));
        }
        if let Some(lane) = entry.lane.as_deref() {
            badges = badges.child(pill(lane.to_owned(), hsla(palette.purple)));
        }
    }
    if let Some(sha) = sheet.merge_sha.as_deref() {
        let short: String = sha.chars().take(10).collect();
        badges = badges.child(pill(format!("merged {short}"), hsla(palette.ok)));
    }
    if let Some(ts) = sheet.merged_at {
        let age = fmt_age(ts, now);
        if !age.is_empty() {
            badges = badges.child(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(palette.mute))
                    .child(format!("{age} ago")),
            );
        }
    }
    for lbl in &sheet.labels {
        badges = badges.child(pill(lbl.clone(), hsla(palette.mute)));
    }

    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(14.0))
                .font_weight(FontWeight::BOLD)
                .text_color(hsla(palette.fg))
                .child(sheet.title.clone()),
        )
        .child(badges)
}

fn render_workflow_bar(q: &QueueEntry, palette: &Palette) -> Div {
    let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(4.0));
    for step in workflow_steps(q) {
        let color = match step.state {
            StepState::Done => hsla(palette.ok),
            StepState::Active => hsla(palette.accent),
            StepState::Fail => hsla(palette.bad),
            StepState::Todo => hsla(palette.mute),
        };
        row = row.child(pill(step.id, color));
    }
    row
}

fn render_issue_actions(
    app: &DroverApp,
    sheet: &IssueSheetState,
    q: Option<&QueueEntry>,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let repo = sheet.repo.clone();
    let num = sheet.number;
    let actions = app.ui.issue_sheet_actions(sheet);
    let mut row = div().flex().flex_row().flex_wrap().items_center().gap(px(6.0));

    if let Some(entry) = q {
        let busy = app.ui.is_issue_action_busy(&entry.repo, entry.issue);
        let is_first = app.ui.board.repo_queue_order(&entry.repo).first() == Some(&entry.issue);
        if actions.can_queue_act {
            row = append_active_queue_buttons(row, entry, is_first, sheet.blockers_open, busy, palette, cx);
        }
        row = append_remove_and_lane_buttons(row, entry, actions.can_remove, busy, palette, cx);
    } else if actions.can_enqueue {
        let enqueuing = app.ui.is_issue_enqueuing(&repo, num);
        row = row.child(render_enqueue_button(repo.clone(), num, enqueuing, palette, cx));
    }

    let r_filt = repo.clone();
    row = row.child(
        bracket_btn("iss-filter-repo", format!("filter {repo}"), palette, false, None, false).on_click(cx.listener(
            move |this, _, _, cx| {
                this.ui.set_repo_filter(&r_filt);
                this.ui.queue_filter = QueueFilter::All;
                this.ui.select_tab(Tab::Queue);
                this.ui.close_sheet();
                this.persist_prefs();
                cx.notify();
            },
        )),
    );

    let mut col = div().flex().flex_col().gap(px(6.0)).child(row);
    if actions.can_queue_act && sheet.blockers_open {
        col = col.child(render_blockers_editor(app, sheet, palette, cx));
    }
    col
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
        if enqueuing {
            return;
        }
        let allowed = matches!(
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
    mut row: Div,
    entry: &QueueEntry,
    is_first: bool,
    blockers_open: bool,
    busy: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let repo_top = entry.repo.clone();
    let repo_park = entry.repo.clone();
    let num = entry.issue;
    let parked = entry.stage == drover_client::IssueStage::Parked;

    if !is_first {
        row = row.child(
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
    row.child(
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
        let opened = if let Some(ActiveSheet::Issue(s)) = &mut this.ui.sheet {
            s.blockers_open = !s.blockers_open;
            Some(s.blockers_open)
        } else {
            None
        };
        match opened {
            Some(true) => this.ui.active_input = Some(InputTarget::IssueBlockers),
            Some(false) if this.ui.active_input == Some(InputTarget::IssueBlockers) => {
                this.ui.clear_input();
            }
            _ => {}
        }
        cx.notify();
    }))
}

fn append_remove_and_lane_buttons(
    mut row: Div,
    entry: &QueueEntry,
    can_remove: bool,
    busy: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    if can_remove {
        let repo_rem = entry.repo.clone();
        let num = entry.issue;
        row = row.child(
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
        row = row.child(
            bracket_btn(
                "iss-lane",
                format!("lane: {lane_name}"),
                palette,
                false,
                Some(Tone::Cyan),
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open_lane_tail(lane_owned.clone(), cx);
            })),
        );
    }
    row
}

fn render_blockers_editor(
    app: &DroverApp,
    sheet: &IssueSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let focused = app.ui.active_input == Some(InputTarget::IssueBlockers);
    let busy = app.ui.is_issue_action_busy(&sheet.repo, sheet.number);
    let repo = sheet.repo.clone();
    let num = sheet.number;
    let raw = sheet.blockers_input.clone();

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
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
                    let allowed = matches!(
                        &this.ui.sheet,
                        Some(ActiveSheet::Issue(s))
                            if s.repo == repo && s.number == num && this.ui.issue_sheet_actions(s).can_queue_act
                    );
                    if allowed && !busy && this.ui.begin_issue_action(&repo, num) {
                        let nums = parse_blockers(&raw, num);
                        let actor = this.ui.effective_actor().to_owned();
                        let sheet_id = this.ui.current_sheet_id();
                        this.backend
                            .queue_set_blockers(repo.clone(), num, nums, actor, sheet_id);
                        cx.notify();
                    }
                },
            )),
        )
}

fn render_issue_checks(
    app: &DroverApp,
    sheet: &IssueSheetState,
    q: Option<&QueueEntry>,
    palette: &Palette,
) -> Option<Div> {
    let mut pills = Vec::new();
    if let Some(entry) = q {
        if let Some(v) = &entry.workflow.verify {
            let tone = if v.pass { Tone::Ok } else { Tone::Bad };
            let label = if v.pass { "verify: pass" } else { "verify: fail" };
            pills.push(pill(label, tone_hsla(palette, tone)));
        }
        if let Some(conf) = &entry.workflow.update_conflict {
            pills.push(pill(
                format!("conflict ({} files)", conf.files.len()),
                hsla(palette.bad),
            ));
        }
    }
    let mut seen_seqs = std::collections::HashSet::new();
    for ev in app
        .ui
        .board
        .snapshot
        .events
        .iter()
        .chain(sheet.extra_events.iter())
        .filter(|e| e.repo == sheet.repo && e.issue == Some(sheet.number))
        .filter(|e| e.kind.starts_with("check") || e.kind.starts_with("gate"))
        .filter(|e| seen_seqs.insert(e.seq))
        .take(6)
    {
        let tone = if ev.kind.contains("pass") {
            Tone::Ok
        } else if ev.kind.contains("fail") {
            Tone::Bad
        } else {
            Tone::Warn
        };
        pills.push(pill(ev.kind.clone(), tone_hsla(palette, tone)));
    }
    if pills.is_empty() {
        return None;
    }
    let mut row = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for p in pills {
        row = row.child(p);
    }
    Some(
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(section_heading("checks & gates", Tone::Cyan, palette))
            .child(row),
    )
}

fn render_issue_verdicts_section(
    app: &DroverApp,
    sheet: &IssueSheetState,
    q: Option<&QueueEntry>,
    now: i64,
    palette: &Palette,
) -> Div {
    let verdicts = issue_verdicts(
        q,
        app.ui.board.snapshot.events.iter().chain(sheet.extra_events.iter()),
        &sheet.repo,
        sheet.number,
    );
    if verdicts.is_empty() {
        return div();
    }
    let mut col = div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(section_heading("verdicts", Tone::Purple, palette));
    for v in verdicts.iter().take(6) {
        let tone = v.tone;
        let age = fmt_age(v.ts, now);
        col = col.child(
            card(palette, Some(tone))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_between()
                        .child(pill(format!("{} · {}", v.kind, v.verdict), tone_hsla(palette, tone)))
                        .when(!age.is_empty(), |r| {
                            r.child(div().text_size(px(11.0)).text_color(hsla(palette.mute)).child(age))
                        }),
                )
                .when(!v.body.is_empty(), |c| {
                    c.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(hsla(palette.fg))
                            .child(v.body.clone()),
                    )
                }),
        );
    }
    col
}

/// Renders the New Issue modal form sheet.
pub(crate) fn render_new_issue_sheet(
    app: &DroverApp,
    form: &NewIssueState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let can_submit = app.ui.can_submit_new_issue(form);
    let submit_label = if form.submitting { "creating…" } else { "create issue" };
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .text_size(px(11.0))
                .text_color(hsla(palette.mute))
                .child("repository"),
        )
        .child(render_new_issue_repo_picker(
            app,
            &form.repo,
            form.submitting,
            palette,
            cx,
        ))
        .child(render_new_issue_fields(app, form, palette, cx))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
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
                    bracket_btn("ni-submit", submit_label, palette, false, Some(Tone::Ok), !can_submit).on_click(
                        cx.listener(|this, _, _, cx| {
                            submit_new_issue(this, cx);
                        }),
                    ),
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
    let mut row = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for r in repos {
        let name = r.name.clone();
        row = row.child(
            bracket_btn(
                format!("ni-repo-{name}"),
                name.clone(),
                palette,
                selected == r.name,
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
        );
    }
    row
}

fn render_new_issue_fields(
    app: &DroverApp,
    form: &NewIssueState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let disabled = form.submitting;
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            text_field_box_with_state(
                "ni-title",
                &form.title,
                "issue title…",
                FieldState::from_flags(app.ui.active_input == Some(InputTarget::NewIssueTitle), disabled),
                false,
                false,
                palette,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this.ui.focus_input(InputTarget::NewIssueTitle) {
                    cx.notify();
                }
            })),
        )
        .child(
            text_field_box_with_state(
                "ni-labels",
                &form.labels,
                "labels (comma separated, e.g. feat, epic:desktop)…",
                FieldState::from_flags(app.ui.active_input == Some(InputTarget::NewIssueLabels), disabled),
                false,
                false,
                palette,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this.ui.focus_input(InputTarget::NewIssueLabels) {
                    cx.notify();
                }
            })),
        )
        .child(
            text_field_box_with_state(
                "ni-body",
                &form.body,
                "issue description…",
                FieldState::from_flags(app.ui.active_input == Some(InputTarget::NewIssueBody), disabled),
                true,
                false,
                palette,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this.ui.focus_input(InputTarget::NewIssueBody) {
                    cx.notify();
                }
            })),
        )
}

/// Submits the active New Issue sheet form.
pub(crate) fn submit_new_issue(app: &mut DroverApp, cx: &mut Context<DroverApp>) {
    let Some((repo, req, sheet_id)) = app.ui.begin_new_issue_submit() else {
        cx.notify();
        return;
    };
    app.backend.create_issue(repo, req, Some(sheet_id));
    cx.notify();
}

/// Renders the Backlog drawer sheet (`GET /api/v1/repos/{repo}/issues`).
pub(crate) fn render_backlog_sheet(
    app: &DroverApp,
    state: &BacklogSheetState,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> Div {
    let mut col = div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(render_backlog_repo_picker(app, &state.repo, palette, cx))
        .child(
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

    if state.loading {
        return col.child(empty_line("loading backlog…", palette));
    }
    if let Some(err) = &state.error {
        return col.child(
            div()
                .text_size(px(12.0))
                .text_color(hsla(palette.bad))
                .child(err.clone()),
        );
    }
    let filtered = filter_backlog_issues(&state.issues, &app.ui.board.snapshot.queue, &state.repo, &state.search);
    if filtered.is_empty() {
        return col.child(empty_line("no unqueued open issues in this repo", palette));
    }
    for issue in filtered {
        col = col.child(render_backlog_row(
            &state.repo,
            issue,
            state.enqueuing.contains(&issue.number),
            state.queued_now.contains(&issue.number),
            palette,
            cx,
        ));
    }
    col
}

fn render_backlog_repo_picker(app: &DroverApp, selected: &str, palette: &Palette, cx: &mut Context<DroverApp>) -> Div {
    let repos = app
        .ui
        .board
        .snapshot
        .status
        .as_ref()
        .map_or(&[][..], |st| st.repos.as_slice());
    let mut row = div().flex().flex_row().flex_wrap().gap(px(6.0));
    for r in repos {
        let name = r.name.clone();
        row = row.child(
            bracket_btn(
                format!("bl-repo-{name}"),
                name.clone(),
                palette,
                selected == r.name,
                None,
                false,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_backlog_repo(name.clone(), cx);
            })),
        );
    }
    row
}

fn render_backlog_row(
    repo_name: &str,
    issue: &drover_client::HostIssue,
    enqueuing: bool,
    queued: bool,
    palette: &Palette,
    cx: &mut Context<DroverApp>,
) -> gpui::Stateful<Div> {
    let repo = repo_name.to_owned();
    let repo_enq = repo_name.to_owned();
    let num = issue.number;
    let click_issue = issue.clone();
    let disabled = enqueuing || queued;
    let label = if enqueuing {
        "queuing…"
    } else if queued {
        "queued"
    } else {
        "enqueue"
    };
    list_row(format!("bl-{repo}-{num}"), palette)
        .on_click(cx.listener(move |this, _, _, cx| {
            let sheet_id = this.ui.open_host_issue_sheet(&repo, &click_issue);
            this.backend.load_issue_events(sheet_id, repo.clone(), num);
            cx.notify();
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
                        .child(format!("#{num}")),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(hsla(palette.fg))
                        .child(issue.title.clone()),
                ),
        )
        .child(
            bracket_btn(format!("bl-enq-{num}"), label, palette, false, Some(Tone::Ok), disabled).on_click(
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if disabled {
                        return;
                    }
                    if this.ui.begin_backlog_enqueue(&repo_enq, num) {
                        let actor = this.ui.effective_actor().to_owned();
                        this.backend.queue_add(repo_enq.clone(), num, actor, None);
                        cx.notify();
                    }
                }),
            ),
        )
}
