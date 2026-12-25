use drover_client::{HostIssue, IssueStage, QueueAddRequest, QueueEntry, icons::Icon};
use drover_presentation::board::VerdictEntry;
use drover_presentation::{fleet, machines, signal, work};
use gpui::prelude::*;
use gpui::{Div, FontWeight, Stateful, div, px};

use crate::model::backend::DesktopBackend;
use crate::model::controller::{
    ActiveSheet, BacklogSheetState, InputTarget, IssueDiff, IssueSheetState, NewIssueState,
};
use crate::model::fmt::board::{StepState, filter_backlog_issues, issue_verdicts, workflow_steps};
use crate::model::fmt::{Tone, fmt_age, queue_key};

use super::super::style::{Ui, between, chevron, col, hsla, row, wrap_row};

impl Ui<'_> {
    pub(super) fn issue_sheet(self, sheet: &IssueSheetState) -> Div {
        let q = self.s.find_queue_entry(&sheet.repo, sheet.number);
        let events = self.snap().events.iter().chain(&sheet.extra_events);
        let verdicts = issue_verdicts(q, events.clone(), &sheet.repo, sheet.number);
        let failed = verdicts.first().filter(|v| v.tone == Tone::Bad);
        let history = verdicts.iter().skip(usize::from(failed.is_some())).enumerate();
        let content = col(12.).child(self.issue_meta(sheet, q));
        let content = match q {
            Some(entry) => self.attention(content, entry),
            None => content,
        };
        let content = content.children(failed.map(|v| self.verdict("latest", v)));
        let content = if sheet.body.trim().is_empty() {
            content
        } else {
            content
                .child(self.heading("Description", Tone::Muted))
                .child(self.rich_text("description", &sheet.body))
        };
        let content = self.issue_section(content, "Queue actions", sheet, || [self.issue_actions(sheet, q)]);
        let content = self.issue_section(content, "Technical details", sheet, || {
            let checks = work::checks(q, events, &sheet.repo, sheet.number);
            [self.technical(sheet, q, checks)]
        });
        let content = if history.len() > 0 {
            self.issue_section(content, "Review history", sheet, || {
                history.map(|(idx, v)| self.verdict(&idx.to_string(), v))
            })
        } else {
            content
        };
        content.children(
            sheet
                .extra_events_error
                .as_ref()
                .map(|err| self.toned(format!("Could not refresh issue history · {err}"), 12., Tone::Bad)),
        )
    }

    fn issue_section<I: IntoIterator<Item = Div>>(
        self,
        content: Div,
        label: &'static str,
        sheet: &IssueSheetState,
        body: impl FnOnce() -> I,
    ) -> Div {
        let open = sheet.sections.contains(label);
        let heading = self
            .bold(format!("{}  {label}", chevron(open)), 13.)
            .id(label)
            .py(px(7.))
            .border_t_1()
            .border_color(hsla(self.p.line))
            .cursor_pointer()
            .on_click(self.on(move |app, _| {
                if let Some(ActiveSheet::Issue(view)) = &mut app.ui.sheet {
                    if !view.sections.remove(label) {
                        view.sections.insert(label);
                    }
                    app.ui.clear_input();
                }
            }));
        content.child(heading).children(open.then(body).into_iter().flatten())
    }

    fn attention(self, content: Div, q: &QueueEntry) -> Div {
        let (snap, fresh) = (self.snap(), self.app.fresh());
        let content = content.children(self.sharing(q));
        let running = fleet::active_check(snap, q, fresh);
        let status = work::queue_status(snap, q, running, fresh);
        let content = content
            .children(self.conditions(q))
            .children((running && status.moving).then(|| {
                let age = status
                    .started
                    .map_or_default(|ts| format!(" · {}", fmt_age(ts, self.now)));
                self.toned(format!("Checks running{age}"), 13., Tone::Cyan)
            }));
        let asks = snap.asks.iter();
        asks.filter(|a| a.is_open() && a.repo == q.repo && a.issue == Some(q.issue))
            .fold(content, |content, ask| {
                content
                    .child(self.rich_text(format!("ask-{}", ask.id), &ask.question))
                    .child(
                        self.btn(format!("respond-{}", ask.id), "Needs you →", Tone::Need, |app, _| {
                            app.ui.open_sheet(ActiveSheet::Requests);
                        }),
                    )
            })
    }

    fn technical(self, sheet: &IssueSheetState, q: Option<&QueueEntry>, checks: Option<work::Checks>) -> Div {
        let labels = (!sheet.labels.is_empty()).then(|| self.muted(sheet.labels.join(" · "), 12.));
        let mut body = col(8.).children(labels);
        if let Some(entry) = q {
            let flow = &entry.workflow;
            let head = entry.head_sha.as_deref().unwrap_or_default();
            let verify = flow.verify.as_ref().map(|v| {
                let (label, tone) = if v.pass {
                    ("Passed", Tone::Ok)
                } else {
                    ("Failed", Tone::Bad)
                };
                self.toned(format!("Verify · {label}"), 12., tone)
            });
            let conflict = flow.update_conflict.as_ref().map(|conflict| {
                let label = format!("Update conflict · {}", conflict.files.join(", "));
                self.toned(label, 12., Tone::Bad)
            });
            body = body
                .child(self.workflow_bar(entry))
                .child(self.muted(format!("Round {}  {head}", entry.round), 12.))
                .children(entry.lane.clone().map(|name| self.muted(name, 12.)))
                .children(verify)
                .children(conflict);
            for (key, note) in &flow.notes {
                body = body
                    .child(self.bold(key.clone(), 13.))
                    .child(self.rich_text(format!("note-{key}"), note));
            }
        }
        body.children(checks.map(|report| self.check_results(sheet, report)))
            .children(q.and_then(|entry| entry.pr_number).map(|n| self.issue_diff(sheet, n)))
    }

    fn check_results(self, sheet: &IssueSheetState, report: work::Checks) -> Div {
        let gates = report.gates.into_iter().map(|gate| {
            let status = self.toned(format!("{} {}", gate.status, gate.time), 12., gate.tone);
            between(8.).child(self.fg(gate.name, 12.)).child(status)
        });
        let body = col(8.)
            .child(self.toned(report.heading, 13., report.tone))
            .child(self.muted(report.summary, 12.))
            .children(gates);
        if report.tail.is_empty() {
            return body;
        }
        self.issue_section(body, "Check output", sheet, || {
            let copy = div().child(self.copy("copy-checks", &report.tail));
            [copy, self.fg(report.tail.clone(), 12.).font_family("Menlo")]
        })
    }

    fn issue_diff(self, sheet: &IssueSheetState, number: u64) -> Div {
        let diff = sheet.diff.as_ref().filter(|d| d.number == number);
        let label = if diff.is_some() { "Hide diff" } else { "View diff" };
        let title = row(5.)
            .child(self.icon(Icon::Pull, Tone::Accent, 14.))
            .child(self.toned(format!("PR #{number}"), 13., Tone::Accent));
        let toggle = self.btn("issue-diff", label, Tone::Accent, move |app, _| {
            let sheet_id = app.ui.sheet_id;
            if let Some(ActiveSheet::Issue(sheet)) = &mut app.ui.sheet
                && sheet.diff.take_if(|d| d.number == number).is_none()
            {
                let response = None;
                sheet.diff = Some(IssueDiff { number, response });
                app.backend.load_issue_diff(sheet_id, sheet.repo.clone(), number);
            }
        });
        let content = diff.map(|diff| match &diff.response {
            None => self.muted("Loading diff…", 12.),
            Some(Err(message)) => self.failed(message, 12.),
            Some(Ok(diff)) => self.diff(diff, &sheet.repo, number),
        });
        col(6.).child(between(6.).child(title).child(toggle)).children(content)
    }

    fn issue_meta(self, sheet: &IssueSheetState, q: Option<&QueueEntry>) -> Div {
        let stage = q.map(|entry| signal::stage(entry.stage.as_str()));
        let sha = sheet.merge_sha.as_deref();
        let sha = sha.map(|sha| format!("merged {}", sha.chars().take(10).collect::<String>()));
        let age = sheet.merged_at.map(|ts| fmt_age(ts, self.now));
        let badges = wrap_row(6.0)
            .child(self.fg(sheet.state.clone(), 12.).font_weight(FontWeight::MEDIUM))
            .children(sheet.paused.then(|| self.pill("repo paused", Tone::Muted)))
            .children(stage.map(|stage| self.pill(stage.label, stage.tone)))
            .children(
                q.and_then(|entry| entry.pr_number)
                    .map(|n| self.pull_ref(n).font_weight(FontWeight::MEDIUM)),
            )
            .children(sha.map(|sha| self.pill(sha, Tone::Ok)))
            .children(
                age.filter(|age| !age.is_empty())
                    .map(|age| self.muted(format!("{age} ago"), 11.0)),
            );
        let places = machines::issue_places(self.snap(), &sheet.repo, q);
        let shown = !places.is_empty();
        let places = || wrap_row(14.).children(places.into_iter().map(|on| self.captioned(on)));
        col(6.0)
            .child(self.bold(sheet.title.clone(), 17.0))
            .child(badges)
            .children(shown.then(places))
    }

    fn workflow_bar(self, q: &QueueEntry) -> Div {
        wrap_row(4.0).children(workflow_steps(q).into_iter().map(|step| match step.state {
            StepState::Done => self.pill(step.id, Tone::Ok),
            StepState::Active => self.fg(step.id, 12.).font_weight(FontWeight::MEDIUM),
            StepState::Fail => self.pill(step.id, Tone::Bad),
            StepState::Todo => self.pill(step.id, Tone::Muted),
        }))
    }

    fn issue_actions(self, sheet: &IssueSheetState, q: Option<&QueueEntry>) -> Div {
        let actions = self.s.issue_sheet_actions(sheet);
        let repo = sheet.repo.clone();
        let label = format!("filter {repo}");
        let filter = self.btn("iss-filter-repo", label, None, move |app, _| {
            app.ui.show_repo_queue(&repo);
            app.persist_prefs();
        });
        let buttons = match q {
            Some(entry) => self.queue_buttons(entry, sheet.blockers_open, actions.can_queue_act, actions.can_remove),
            None if actions.can_enqueue => vec![self.enqueue_button(&sheet.repo, sheet.number)],
            None => Vec::new(),
        };
        let editor = (actions.can_queue_act && sheet.blockers_open).then(|| self.blockers_editor(sheet));
        col(6.0)
            .child(wrap_row(6.0).children(buttons).child(filter))
            .children(editor)
    }

    fn enqueue_button(self, repo: &str, num: u64) -> Stateful<Div> {
        let repo = repo.to_owned();
        let busy = self.s.is_issue_enqueuing(&repo, num);
        let label = if busy { "queuing…" } else { "enqueue" };
        self.toggle("iss-enq", label, Tone::Ok, [false, busy], move |app, _| {
            let allowed = matches!(&app.ui.sheet, Some(ActiveSheet::Issue(s))
                if s.repo == repo && s.number == num && app.ui.issue_sheet_actions(s).can_enqueue);
            if allowed {
                app.enqueue_issue(&repo, num, app.ui.current_sheet_id());
            }
        })
    }

    fn queue_buttons(self, q: &QueueEntry, blockers_open: bool, can_act: bool, can_remove: bool) -> Vec<Stateful<Div>> {
        let num = q.issue;
        let busy = [false, self.s.has_edits() || self.s.is_issue_action_busy(&q.repo, num)];
        let act = |id: &'static str, label: &'static str, tone, send: fn(&DesktopBackend, String, u64, String, _)| {
            let repo = q.repo.clone();
            self.toggle(id, label, tone, busy, move |app, _| {
                if app.ui.begin_issue_action(&repo, num) {
                    let (actor, sheet_id) = (app.ui.effective_actor().to_owned(), app.ui.current_sheet_id());
                    send(&app.backend, repo.clone(), num, actor, sheet_id);
                }
            })
        };
        let mut buttons = Vec::new();
        if can_act {
            if self.s.board.repo_queue_order(&q.repo).first() != Some(&num) {
                buttons.push(act(
                    "iss-top",
                    "move to top",
                    Tone::Accent,
                    DesktopBackend::queue_move_top,
                ));
            }
            buttons.push(if q.stage == IssueStage::Parked {
                act(
                    "iss-park",
                    "unpark",
                    Tone::Accent,
                    |backend, repo, num, actor, sheet| {
                        backend.queue_set_parked(repo, num, false, actor, sheet);
                    },
                )
            } else {
                act("iss-park", "park", Tone::Accent, |backend, repo, num, actor, sheet| {
                    backend.queue_set_parked(repo, num, true, actor, sheet);
                })
            });
            let state = [blockers_open, false];
            buttons.push(self.toggle("iss-blockers", "blockers", Tone::Accent, state, |app, _| {
                app.ui.toggle_blockers();
            }));
        }
        if can_remove {
            buttons.push(act("iss-rem", "remove", Tone::Bad, |backend, repo, num, _, sheet| {
                backend.queue_remove(repo, num, sheet);
            }));
        }
        let lane = q.lane.as_deref();
        buttons.extend(lane.map(|lane| self.lane_link("iss-lane".into(), format!("lane: {lane}"), Tone::Accent, lane)));
        buttons
    }

    fn blockers_editor(self, sheet: &IssueSheetState) -> Div {
        let busy = self.s.is_issue_action_busy(&sheet.repo, sheet.number);
        let hint = "blocked by issue numbers (e.g. 12, 18)…";
        let field = self.field(
            "iss-blockers-in",
            &sheet.blockers_input,
            hint,
            InputTarget::IssueBlockers,
        );
        row(6.0).child(div().flex_1().child(field)).child(self.toggle(
            "iss-blockers-set",
            "set",
            Tone::Ok,
            [false, busy],
            |app, _| {
                app.submit_blockers();
            },
        ))
    }

    fn verdict(self, id: &str, v: &VerdictEntry) -> Div {
        let header = between(8.)
            .child(self.pill(format!("{} · {}", v.kind, v.verdict), v.tone))
            .child(self.muted(fmt_age(v.ts, self.now), 11.));
        self.card(7., Some(v.tone))
            .child(header)
            .children((!v.body.is_empty()).then(|| self.rich_text(format!("verdict-{id}"), &v.body)))
    }

    pub(super) fn new_issue_sheet(self, form: &NewIssueState) -> Div {
        let submitting = form.submitting;
        let label = if submitting { "creating…" } else { "create issue" };
        let blocked = !self.s.can_submit_new_issue(form);
        let enqueue_label = if form.enqueue { "enqueue: yes" } else { "enqueue: no" };
        let enqueue_state = [form.enqueue, submitting];
        let labels_hint = "labels (comma separated, e.g. feat, epic:desktop)…";
        let repos = self.s.known_repos();
        let picker = repos.iter().map(|repo| {
            let name = repo.name.clone();
            let state = [form.repo == name, submitting];
            self.toggle(format!("ni-repo-{name}"), name.clone(), None, state, move |app, _| {
                if let Some(ActiveSheet::NewIssue(form)) = &mut app.ui.sheet {
                    form.repo.clone_from(&name);
                }
            })
        });
        let actions = between(8.0)
            .child(
                self.toggle("ni-enqueue", enqueue_label, Tone::Ok, enqueue_state, |app, _| {
                    if let Some(ActiveSheet::NewIssue(form)) = &mut app.ui.sheet {
                        form.enqueue ^= true;
                    }
                }),
            )
            .child(self.toggle("ni-submit", label, Tone::Ok, [false, blocked], |app, _| {
                app.submit_new_issue();
            }));
        col(8.0)
            .child(self.muted("repository", 11.0))
            .children((!repos.is_empty()).then(|| wrap_row(6.0).children(picker)))
            .children(
                repos
                    .is_empty()
                    .then(|| self.empty("no repositories configured on this server")),
            )
            .child(self.field("ni-title", &form.title, "issue title…", InputTarget::NewIssueTitle))
            .child(self.field("ni-labels", &form.labels, labels_hint, InputTarget::NewIssueLabels))
            .child(self.field("ni-body", &form.body, "issue description…", InputTarget::NewIssueBody))
            .child(actions)
    }

    pub(super) fn backlog_sheet(self, state: &BacklogSheetState) -> Div {
        let picker = self.s.known_repos().iter().map(|repo| {
            let name = repo.name.clone();
            self.chip(
                format!("bl-repo-{name}"),
                name.clone(),
                state.repo == name,
                move |app, _| {
                    app.select_backlog_repo(&name);
                },
            )
        });
        let hint = "search unqueued backlog issues…";
        let spike = self.chip("bl-spike", "Spike · 30 min", state.spike, |app, _| {
            if let Some(ActiveSheet::Backlog(backlog)) = &mut app.ui.sheet {
                backlog.spike ^= true;
            }
        });
        let stack = col(8.0)
            .child(wrap_row(6.0).children(picker))
            .child(self.field("bl-search", &state.search, hint, InputTarget::BacklogSearch))
            .child(row(8.).child(spike));
        if state.loading {
            return stack.child(self.empty("Loading backlog…"));
        }
        if let Some(err) = &state.error {
            return stack.child(self.failed(err, 12.0));
        }
        let issues = filter_backlog_issues(&state.issues, &self.snap().queue, &state.repo, &state.search);
        if issues.is_empty() {
            return stack.child(self.empty("no unqueued open issues in this repo"));
        }
        stack.children(self.soft(issues.into_iter().map(|issue| self.backlog_row(state, issue))))
    }

    fn backlog_row(self, state: &BacklogSheetState, issue: &HostIssue) -> Stateful<Div> {
        let (repo, enqueue_repo, num, spike) = (state.repo.clone(), state.repo.clone(), issue.number, state.spike);
        let (enqueuing, queued) = (state.enqueuing.contains(&num), state.queued_now.contains(&num));
        let label = match (enqueuing, queued, spike) {
            (true, ..) => "queuing…",
            (_, true, _) => "Queued",
            (_, _, true) => "Queue spike",
            _ => "Queue",
        };
        let state = [false, enqueuing || queued];
        let enqueue = self.toggle(format!("bl-enq-{num}"), label, Tone::Ok, state, move |app, cx| {
            cx.stop_propagation();
            if app.ui.begin_backlog_enqueue(&enqueue_repo, num) {
                let actor = app.ui.effective_actor().to_owned();
                let req = QueueAddRequest::backlog(enqueue_repo.clone(), num, actor, spike);
                app.backend.enqueue(req, None);
            }
        });
        let target = issue.clone();
        self.inbox_row(format!("bl-{repo}-{num}"), &queue_key(&repo, num), &issue.title)
            .on_click(self.on(move |app, _| {
                let sheet_id = app.ui.open_host_issue_sheet(&repo, &target);
                app.backend.load_issue_events(sheet_id, repo.clone(), num);
            }))
            .child(enqueue)
    }
}
