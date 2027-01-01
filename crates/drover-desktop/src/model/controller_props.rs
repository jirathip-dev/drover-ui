use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Value, json};

use super::backend::BackendEvent;
use super::config::{LaunchOverrides, Prefs, Tab};
use super::controller::{ASK_SNOOZE_SECS, ActiveSheet, InputTarget, Mutation, ToastPlace, UiState};
use super::fmt::Tone;
use super::test_kit::{board, event, sheets};
use super::updater::UpdateState;

const NOW: i64 = 4_000_000_000;
const ASKS: [&str; 2] = ["q1", "q2"];
const JOBS: [&str; 2] = ["perf", "tidy"];

#[derive(Debug, Clone)]
enum Act {
    Board(Value),
    Tab(Tab),
    Repo(Option<&'static str>),
    Open(usize),
    Issue(u64),
    Form,
    Settings,
    Backlog,
    Lane,
    Close,
    Dismiss,
    MenuBar(Tab),
    MenuAsk(&'static str),
    RepoQueue,
    Focus(InputTarget),
    Type(InputTarget, &'static str),
    Blockers,
    Begin(Work),
    Finish(Work, bool),
    Snooze(&'static str),
    Lightbox(usize),
    Step(isize),
    Toast,
    Reconnect,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Work {
    Drive,
    Ask(&'static str),
    Issue(u64),
    Lane(&'static str),
    Queue(u64),
    Job(&'static str),
}

fn work() -> impl Strategy<Value = Work> {
    prop_oneof![
        Just(Work::Drive),
        select(ASKS.to_vec()).prop_map(Work::Ask),
        (1..4_u64).prop_map(Work::Issue),
        select(vec!["lane-1", "lane-2"]).prop_map(Work::Lane),
        (1..4_u64).prop_map(Work::Queue),
        select(JOBS.to_vec()).prop_map(Work::Job),
    ]
}

fn target() -> impl Strategy<Value = InputTarget> {
    select(vec![
        InputTarget::Search,
        InputTarget::BacklogSearch,
        InputTarget::SheetSearch,
        InputTarget::AskReply("q1".to_owned()),
        InputTarget::AskReply("q2".to_owned()),
        InputTarget::IssueBlockers,
        InputTarget::NewIssueTitle,
        InputTarget::NewIssueLabels,
        InputTarget::NewIssueBody,
        InputTarget::PetLink,
        InputTarget::SettingsUrl,
        InputTarget::SettingsToken,
        InputTarget::SettingsActor,
    ])
}

fn snapshot() -> impl Strategy<Value = Value> {
    let queue = vec(
        (
            1..4_u64,
            select(vec!["queued", "impl", "merged", "parked"]),
            any::<bool>(),
        ),
        0..3,
    );
    let jobs = vec(
        (select(JOBS.to_vec()), 0..3_i64, select(vec!["ok", "failed", "running"])),
        0..3,
    );
    let lanes = vec(
        (select(vec!["lane-1", "lane-2"]), select(vec!["running", "done"])),
        0..3,
    );
    (queue, jobs, lanes, any::<[bool; 2]>(), 0..3_usize).prop_map(|(queue, jobs, lanes, open, repos)| {
        let queue: Vec<_> = queue.iter().map(|(issue, stage, blocked)| json!({
            "repo": "atlas", "issue": issue, "stage": stage, "blocked_by": if *blocked { vec![9] } else { vec![] },
        })).collect();
        let jobs: Vec<_> = jobs
            .iter()
            .map(|(job, ran, status)| {
                json!({
                    "repo": "atlas", "job": job, "last_run_at": ran, "status": status,
                })
            })
            .collect();
        let lanes: Vec<_> = lanes
            .iter()
            .map(|(name, state)| {
                json!({
                    "name": name, "repo": "atlas", "issue": 1, "state": state, "role": "impl",
                })
            })
            .collect();
        let asks: Vec<_> = ASKS
            .iter()
            .zip(open)
            .map(|(id, open)| {
                json!({
                    "id": id, "repo": "atlas", "question": "Ship it?", "status": if open { "open" } else { "answered" },
                })
            })
            .collect();
        let names: Vec<_> = ["atlas", "beta"]
            .iter()
            .take(repos)
            .map(|name| json!({ "name": name }))
            .collect();
        json!({
            "queue": queue, "jobs": jobs, "lanes": lanes, "asks": asks, "status": { "now": 1, "repos": names },
        })
    })
}

fn act() -> impl Strategy<Value = Act> {
    let tab = || select(vec![Tab::Fleet, Tab::Queue, Tab::Events, Tab::Lanes]);
    let moves = prop_oneof![
        tab().prop_map(Act::Tab),
        prop::option::of(select(vec!["atlas", "beta"])).prop_map(Act::Repo),
        tab().prop_map(Act::MenuBar),
        select(ASKS.to_vec()).prop_map(Act::MenuAsk),
        Just(Act::RepoQueue),
        (0..3_usize).prop_map(Act::Lightbox),
        (-1..2_isize).prop_map(Act::Step),
        Just(Act::Toast),
        Just(Act::Reconnect),
        select(ASKS.to_vec()).prop_map(Act::Snooze),
    ];
    let opens = prop_oneof![
        (0..15_usize).prop_map(Act::Open),
        (1..4_u64).prop_map(Act::Issue),
        Just(Act::Form),
        Just(Act::Settings),
        Just(Act::Backlog),
        Just(Act::Lane),
    ];
    prop_oneof![
        2 => snapshot().prop_map(Act::Board),
        2 => moves,
        3 => opens,
        2 => select(vec![Act::Close, Act::Dismiss, Act::Dismiss, Act::Blockers]),
        3 => target().prop_map(Act::Focus),
        3 => (target(), select(vec!["", " ", "12", "text"])).prop_map(|(target, text)| Act::Type(target, text)),
        3 => work().prop_map(Act::Begin),
        3 => (work(), any::<bool>()).prop_map(|(work, ok)| Act::Finish(work, ok)),
    ]
}

fn fresh(snapshot: &Value) -> UiState {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.apply_board_update(board(snapshot));
    ui
}

fn stack(ui: &UiState) -> Vec<(u64, ActiveSheet)> {
    let top = ui.sheet.iter().map(|sheet| (ui.sheet_id, sheet.clone()));
    ui.sheet_parents.iter().cloned().chain(top).collect()
}

fn edited(ui: &UiState) -> usize {
    let has_edits = |sheet: ActiveSheet| {
        let mut alone = ui.clone();
        alone.sheet = Some(sheet);
        alone.has_edits()
    };
    stack(ui)
        .into_iter()
        .filter(|(_, sheet)| has_edits(sheet.clone()))
        .count()
}

fn begin(ui: &mut UiState, work: &Work) -> bool {
    match work {
        Work::Drive => ui.begin_drive(),
        Work::Ask(id) => ui.begin_ask_answer(id),
        Work::Issue(issue) => ui.begin_issue_action("atlas", *issue),
        Work::Lane(name) => ui.begin_lane_action(name),
        Work::Queue(issue) => ui.begin_issue_enqueue("atlas", *issue),
        Work::Job(job) => ui.begin_job_run("atlas", job),
    }
}

fn finish(ui: &mut UiState, work: &Work, ok: bool) {
    let result = || if ok { Ok(()) } else { Err("busy".to_owned()) };
    let done = |mutation| BackendEvent::MutationFinished {
        mutation,
        message: "done".to_owned(),
        tone: Tone::Ok,
        close_sheet: None,
    };
    ui.apply_backend_event(match work {
        Work::Drive => done(Mutation::Drive),
        Work::Ask(id) => BackendEvent::AskAnswerFinished {
            ask_id: (*id).to_owned(),
            result: result(),
        },
        Work::Issue(issue) => done(Mutation::Issue("atlas".to_owned(), *issue)),
        Work::Lane(name) => done(Mutation::Lane((*name).to_owned())),
        Work::Queue(issue) => BackendEvent::QueueAddFinished {
            repo: "atlas".to_owned(),
            issue: *issue,
            close_sheet: None,
            result: result().map(|()| "queued".to_owned()),
        },
        Work::Job(job) => BackendEvent::JobRunFinished {
            repo: "atlas".to_owned(),
            job: (*job).to_owned(),
            message: "ran".to_owned(),
            tone: Tone::Ok,
            hold_id: None,
        },
    });
}

fn is_busy(ui: &UiState, work: &Work) -> bool {
    match work {
        Work::Drive => ui.drive_busy,
        Work::Ask(id) => ui.ask_submitting.contains(*id),
        Work::Issue(issue) => ui.is_issue_action_busy("atlas", *issue),
        Work::Lane(name) => ui.is_lane_action_busy(name),
        Work::Queue(issue) => ui.is_issue_enqueuing("atlas", *issue),
        Work::Job(job) => ui.is_job_running("atlas", job),
    }
}

fn go(ui: &mut UiState, act: Act) -> Result<(), TestCaseError> {
    match act {
        Act::Board(next) => ui.apply_board_update(board(&next)),
        Act::Tab(tab) => ui.select_tab(tab),
        Act::Repo(Some(repo)) => ui.select_repo(repo),
        Act::Repo(None) => ui.clear_repo_filter(),
        Act::Open(which) => drop(ui.open_sheet(sheets().swap_remove(which).1)),
        Act::Issue(issue) => drop(ui.open_issue_sheet_for("atlas", issue)),
        Act::Form => ui.open_new_issue_sheet(),
        Act::Settings => ui.open_settings_sheet(),
        Act::Backlog => drop(ui.open_backlog_sheet("atlas".to_owned())),
        Act::Lane => drop(ui.open_lane_tail("lane-1".to_owned())),
        Act::Close => ui.close_sheet(),
        Act::Blockers => ui.toggle_blockers(),
        Act::Snooze(id) => ui.snooze_ask(id, NOW),
        Act::Toast => ui.show_toast("note", Tone::Muted),
        Act::Lightbox(count) => {
            let images = (0..count).map(|n| format!("{n}.png")).collect();
            let (_, current) = ui.open_lightbox("q1".to_owned(), images, 0);
            prop_assert_eq!(current.is_some(), count > 0);
        }
        Act::Step(delta) => {
            let asked = ui.step_lightbox(delta);
            let shown = ui.lightbox.as_ref().and_then(|lightbox| lightbox.current_image());
            prop_assert!(asked.is_none_or(|(_, _, name)| Some(name.as_str()) == shown));
        }
        other => unreachable!("{other:?} has its own check"),
    }
    Ok(())
}

fn leave(ui: &mut UiState, act: &Act) -> Result<(), TestCaseError> {
    let (before, held) = (edited(ui), stack(ui).len());
    let layered = ui.lightbox.is_some() || ui.confirm_op.is_some() || ui.confirm_discard;
    match act {
        Act::Dismiss => {
            let keep = ui.submitted() || ui.has_edits();
            ui.dismiss();
            prop_assert!(
                !(keep || layered) || stack(ui).len() == held,
                "one dismiss closed work in progress"
            );
            return Ok(());
        }
        Act::MenuBar(tab) => ui.open_from_menu_bar(*tab),
        Act::MenuAsk(id) => {
            let opened = ui.open_ask(id);
            prop_assert!(!opened || matches!(ui.sheet, Some(ActiveSheet::Requests)));
            prop_assert!(!opened || !ui.is_ask_snoozed(id, NOW));
        }
        _ => ui.show_repo_queue("atlas"),
    }
    prop_assert!(edited(ui) >= before, "a link dropped an edit");
    Ok(())
}

fn run(ui: &mut UiState, act: Act, busy: &mut HashSet<Work>) -> Result<(), TestCaseError> {
    match act {
        Act::Dismiss | Act::MenuBar(_) | Act::MenuAsk(_) | Act::RepoQueue => leave(ui, &act)?,
        Act::Focus(target) => {
            let held = ui.active_input.clone();
            let valid = ui.is_input_valid(&target);
            prop_assert_eq!(ui.focus_input(target.clone()), valid);
            prop_assert_eq!(ui.active_input.clone(), if valid { Some(target) } else { held });
        }
        Act::Type(target, text) => {
            let locked = ui.is_input_locked(&target);
            let field = ui.input_mut(&target);
            prop_assert!(!locked || field.is_none(), "a field took text while its action ran");
            if let Some(field) = field {
                text.clone_into(field);
            }
        }
        Act::Begin(work) => {
            let running = is_busy(ui, &work);
            let begun = begin(ui, &work);
            prop_assert!(!(begun && running), "{work:?} started twice");
            prop_assert!(!begun || is_busy(ui, &work));
            if begun {
                busy.insert(work);
            }
        }
        Act::Finish(work, ok) => {
            if busy.remove(&work) {
                finish(ui, &work, ok);
            }
        }
        Act::Reconnect => {
            let (prefs, next) = (ui.prefs.clone(), ui.session_id + 1);
            ui.on_reconnect(next);
            busy.clear();
            prop_assert_eq!(&ui.prefs, &prefs);
            prop_assert!(ui.accepts_session(next) && !ui.accepts_session(next - 1));
            prop_assert!(ui.ask_drafts.is_empty() && ui.snoozed_asks.is_empty() && stack(ui).is_empty());
            prop_assert!(ui.update == UpdateState::default());
        }
        other => go(ui, other)?,
    }
    ui.prune_stale_input();
    Ok(())
}

proptest! {
    #[test]
    fn prop_every_trace_of_clicks_keeps_the_window_laws(start in snapshot(), trace in vec(act(), 1..40)) {
        let mut ui = fresh(&start);
        let (mut busy, mut kinds, mut last) = (HashSet::new(), HashMap::new(), 0);
        for act in trace {
            let label = format!("{act:?}");
            run(&mut ui, act, &mut busy)?;
            for work in &busy {
                prop_assert!(is_busy(&ui, work), "{work:?} was forgotten after {label}");
            }
            let open = stack(&ui);
            prop_assert!(ui.sheet.is_some() || open.is_empty(), "a parent is open without its child after {label}");
            prop_assert!(open.windows(2).all(|pair| pair[0].0 < pair[1].0), "sheets share an id after {label}");
            for (id, sheet) in &open {
                let kind = std::mem::discriminant(sheet);
                prop_assert_eq!(*kinds.entry(*id).or_insert(kind), kind, "a sheet took the id of another kind");
                prop_assert!(ui.is_sheet_open(*id));
            }
            let top = ui.current_sheet_id().unwrap_or(last);
            last = last.max(top);
            prop_assert!(!ui.confirm_discard || ui.sheet.is_some(), "nothing is left to discard after {label}");
            if let Some(target) = ui.active_input.clone() {
                prop_assert!(ui.input_mut(&target).is_some(), "the cursor is in a field that is closed after {label}");
            }
            let (sheet, page) = (ui.toast_at(ToastPlace::Sheet), ui.toast_at(ToastPlace::Board));
            prop_assert!(sheet.is_none() || page.is_none());
            prop_assert_eq!(sheet.or(page), ui.toast.current());
            let held: HashSet<_> = ui.job_run_pending.keys().cloned().collect();
            prop_assert_eq!(&ui.job_running, &held);
            if let Some(lightbox) = &ui.lightbox {
                prop_assert!(lightbox.images.is_empty() || lightbox.current_image().is_some());
            }
        }
    }

    #[test]
    fn prop_an_answer_reaches_only_the_sheet_that_asked(
        opens in vec(0..15_usize, 0..6), closes in 0..4_usize, late in 1..9_u64, which in 0..6_u8, ok in any::<bool>(),
    ) {
        let mut ui = fresh(&json!({}));
        for open in opens {
            ui.open_sheet(sheets().swap_remove(open).1);
        }
        for _ in 0..closes {
            ui.close_sheet();
        }
        let before = stack(&ui);
        let (sheet_id, repo) = (late, "atlas".to_owned());
        let text = || if ok { Ok("text".to_owned()) } else { Err("busy".to_owned()) };
        ui.apply_backend_event(match which {
            0 => BackendEvent::LaneTailLoaded { sheet_id, name: "lane-1".to_owned(), result: text() },
            1 => BackendEvent::BacklogLoaded { sheet_id, repo, result: text().map(|_| Vec::new()) },
            2 => BackendEvent::EventPrLoaded { sheet_id, seq: 1, result: text().map(|_| None) },
            3 => BackendEvent::EventDiffLoaded { sheet_id, seq: 1, result: text() },
            4 => BackendEvent::IssueEventsLoaded {
                sheet_id, repo, issue: 7, events: vec![event(1, "atlas", "check")], error: text().err(),
            },
            _ => BackendEvent::PetAdded { sheet_id, result: Err("busy".to_owned()) },
        });
        let after = stack(&ui);
        prop_assert_eq!(before.len(), after.len());
        for (old, new) in before.iter().zip(&after) {
            prop_assert!(old == new || old.0 == late, "sheet {} changed for an answer to {}", old.0, late);
        }
    }

    #[test]
    fn prop_a_finished_action_closes_only_its_own_sheet(opens in vec(0..15_usize, 0..6), asked in 1..9_u64) {
        let mut ui = fresh(&json!({}));
        for open in opens {
            ui.open_sheet(sheets().swap_remove(open).1);
        }
        let before: Vec<_> = stack(&ui).iter().map(|(id, _)| *id).collect();
        let closed = ui.apply_mutation_feedback("done", Tone::Ok, Some(asked));
        let after: Vec<_> = stack(&ui).iter().map(|(id, _)| *id).collect();
        prop_assert_eq!(closed, before.contains(&asked));
        prop_assert_eq!(after, before.into_iter().filter(|id| *id != asked).collect::<Vec<_>>());
    }

    #[test]
    fn prop_a_job_stays_running_until_it_is_seen_or_its_time_is_up(
        ran in 0..3_i64, trace in vec((0..4_u8, 0..3_i64, 0..3_u64, any::<bool>()), 1..20),
    ) {
        let job = |ran: i64| json!({ "jobs": [{ "repo": "atlas", "job": "perf", "last_run_at": ran, "status": "ok" }] });
        let mut ui = fresh(&job(ran));
        prop_assert!(ui.begin_job_run("atlas", "perf"));
        ui.finish_job_run("atlas", "perf", "ran".to_owned(), Tone::Ok, Some(1));
        let mut held = true;
        for (act, next, hold, late) in trace {
            match act {
                0 => {
                    ui.apply_board_update(board(&job(next)));
                    held &= next <= ran;
                }
                1 => {
                    prop_assert_eq!(ui.expire_job_run_hold("atlas", "perf", hold), held && hold == 1);
                    held &= hold != 1;
                }
                2 => {
                    let at = Instant::now() + Duration::from_secs(if late { 60 } else { 0 });
                    prop_assert_eq!(ui.reconcile_job_running_at(at), held && late);
                    held &= !late;
                }
                _ => prop_assert!(!ui.expire_job_run_hold("atlas", "tidy", hold)),
            }
            prop_assert_eq!(ui.is_job_running("atlas", "perf"), held);
            if !held {
                return Ok(());
            }
        }
    }

    #[test]
    fn prop_a_snoozed_request_comes_back_on_time(asks in vec((select(ASKS.to_vec()), 0..500_i64), 1..5), wait in 0..2_000_i64) {
        let mut ui = fresh(&json!({}));
        let mut until = HashMap::new();
        for (id, after) in asks {
            ui.snooze_ask(id, NOW + after);
            until.insert(id, NOW + after + ASK_SNOOZE_SECS);
        }
        let now = NOW + wait;
        let next = until.values().min().map(|at| u64::try_from(at - now).unwrap_or(0));
        prop_assert_eq!(ui.next_snooze_expiry_delay(now), next.map(Duration::from_secs));
        for id in ASKS {
            prop_assert_eq!(ui.is_ask_snoozed(id, now), until.get(id).is_some_and(|at| *at > now));
        }
        prop_assert_eq!(ui.prune_expired_snoozes(now), until.values().any(|at| *at <= now));
        prop_assert_eq!(ui.snoozed_asks.len(), until.values().filter(|at| **at > now).count());
    }

    #[test]
    fn prop_settings_keep_a_token_on_its_own_server(
        saved in select(vec!["http://host-a.example", "http://host-b.example:7780"]),
        next in select(vec!["http://host-a.example/", " http://host-b.example:7780", "https://host-a.example", "", "bad"]),
        typed in select(vec!["", "  ", "fresh"]), clear in any::<bool>(),
    ) {
        let prefs = Prefs { server_url: saved.to_owned(), ..Prefs::default() };
        let held = super::config::OriginToken::bind(saved, "held");
        let mut ui = UiState::new(prefs, LaunchOverrides::default(), held);
        ui.open_settings_sheet();
        let Some(ActiveSheet::Settings(form)) = &mut ui.sheet else { unreachable!() };
        (form.url, form.token, form.clear_token) = (next.to_owned(), typed.to_owned(), clear);
        let sent = ui.prepare_settings_submission().unwrap();
        let same = drover_client::same_server_origin(saved, next.trim());
        let want = match typed.trim() {
            "" if clear || !same => None,
            "" => Some("held"),
            token => drover_client::server_origin(next.trim()).map(|_| token),
        };
        prop_assert_eq!(sent.bearer_token(), want);
        ui.apply_settings_reconnect(sent.url, sent.actor, sent.credential, 2);
        prop_assert_eq!(ui.active_token(), want);
        let elsewhere = ui.token_for_url("http://host-c.example");
        prop_assert!(elsewhere.is_none());
    }
}
