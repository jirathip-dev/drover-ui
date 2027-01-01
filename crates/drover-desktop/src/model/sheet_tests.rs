use drover_client::HostPr;
use drover_presentation::pet_settings::Offer;
use drover_presentation::pets::Picture;
use serde_json::json;

use super::backend::BackendEvent;
use super::config::{LaunchOverrides, OriginToken, Prefs, Tab};
use super::controller::{
    ActiveSheet, IssueDiff, LightboxState, Mutation, QueueFilter, SettingsSheetState, ToastPlace, UiState,
};
use super::fmt::Tone;
use super::pets::ShownPet;
use super::test_kit::{desk, event, issue_sheet, seqs, sheet, sheets, toast};

type Change = fn(&mut UiState);

fn on(name: &str) -> UiState {
    let mut ui = desk(&json!({}));
    ui.sheet = Some(sheet(name));
    ui.sheet_id = 5;
    ui
}

fn new_issue(ui: &mut UiState) -> &mut super::controller::NewIssueState {
    match &mut ui.sheet {
        Some(ActiveSheet::NewIssue(form)) => form,
        other => panic!("{other:?}"),
    }
}

fn settings(ui: &mut UiState) -> &mut SettingsSheetState {
    match &mut ui.sheet {
        Some(ActiveSheet::Settings(form)) => form,
        other => panic!("{other:?}"),
    }
}

fn add_pet(ui: &mut UiState) -> &mut super::pets::AddPetState {
    match &mut ui.sheet {
        Some(ActiveSheet::AddPet(form)) => form,
        other => panic!("{other:?}"),
    }
}

fn owl() -> ShownPet {
    ShownPet {
        offer: Offer {
            id: "owl".to_owned(),
            name: "Owl".to_owned(),
            in_drover: true,
        },
        picture: Picture {
            id: "owl".to_owned(),
            sheet: None,
        },
        file: None,
    }
}

#[test]
fn a_sheet_waits_only_for_its_own_action() {
    let actions: [(Change, &[&str]); 12] = [
        (|_| {}, &[]),
        (
            |ui| {
                if let Some(ActiveSheet::NewIssue(form)) = &mut ui.sheet {
                    form.submitting = true;
                }
            },
            &["new issue"],
        ),
        (|ui| assert!(ui.begin_issue_action("atlas", 7)), &["issue"]),
        (|ui| assert!(ui.begin_issue_enqueue("atlas", 7)), &["issue"]),
        (|ui| assert!(ui.begin_issue_action("atlas", 8)), &[]),
        (
            |ui| {
                if let Some(ActiveSheet::Backlog(backlog)) = &mut ui.sheet {
                    backlog.enqueuing.insert(1);
                }
            },
            &["backlog"],
        ),
        (|ui| assert!(ui.begin_ask_answer("q1")), &["requests"]),
        (|ui| assert!(ui.begin_drive()), &["jobs", "job"]),
        (|ui| assert!(ui.ops_busy.insert("mirror".to_owned())), &["jobs", "job"]),
        (|ui| assert!(ui.begin_job_run("atlas", "perf")), &["jobs", "job"]),
        (|ui| assert!(ui.begin_lane_action("lane-1")), &["lane"]),
        (|ui| ui.pets_busy = true, &["pets", "add pet"]),
    ];
    for (case, (start, waiting)) in actions.into_iter().enumerate() {
        for (name, _) in sheets() {
            let mut ui = on(name);
            start(&mut ui);
            assert_eq!(ui.submitted(), waiting.contains(&name), "action {case} on {name}");
        }
        let mut ui = desk(&json!({}));
        start(&mut ui);
        assert!(!ui.submitted());
    }
    let mut ran = on("jobs");
    ran.finish_job_run("atlas", "perf", "started".to_owned(), Tone::Ok, Some(1));
    assert!(ran.is_job_running("atlas", "perf") && !ran.submitted());
}

#[test]
fn one_changed_field_is_an_unsaved_edit() {
    let edits: [(&str, Change); 13] = [
        ("new issue", |ui| new_issue(ui).title.push('x')),
        ("new issue", |ui| new_issue(ui).body.push('x')),
        ("new issue", |ui| new_issue(ui).labels.push('x')),
        ("new issue", |ui| new_issue(ui).enqueue = true),
        ("new issue", |ui| new_issue(ui).repo.push('x')),
        ("settings", |ui| settings(ui).url.push('x')),
        ("settings", |ui| settings(ui).actor.push('x')),
        ("settings", |ui| settings(ui).token.push('x')),
        ("settings", |ui| settings(ui).clear_token = true),
        ("issue", |ui| match &mut ui.sheet {
            Some(ActiveSheet::Issue(issue)) => issue.blockers_input.push('4'),
            other => panic!("{other:?}"),
        }),
        ("add pet", |ui| add_pet(ui).link.push('x')),
        ("add pet", |ui| {
            add_pet(ui).shown = Some(owl());
        }),
        ("add pet", |ui| {
            add_pet(ui).link.push(' ');
            assert!(!ui.has_edits(), "a blank link is no edit");
            add_pet(ui).link.push('x');
        }),
    ];
    let open = |name: &str| {
        let mut ui = on(name);
        match name {
            "new issue" => ui.open_new_issue_sheet(),
            "settings" => ui.open_settings_sheet(),
            _ => {}
        }
        ui
    };
    for (name, _) in sheets() {
        assert!(!open(name).has_edits(), "{name} opens without edits");
    }
    assert!(!desk(&json!({})).has_edits());
    for (case, (name, edit)) in edits.into_iter().enumerate() {
        let mut ui = open(name);
        edit(&mut ui);
        assert!(ui.has_edits(), "edit {case} on {name}");
        assert!(!ui.yields_to_menu_bar());
        assert_eq!(toast(&ui), Some("Finish or close this sheet first"));
        ui.dismiss();
        assert!(ui.confirm_discard && ui.sheet.is_some(), "the first dismissal asks");
        ui.dismiss();
        assert!(
            !ui.confirm_discard && ui.sheet.is_some(),
            "the second one takes it back"
        );
    }
}

#[test]
fn dismissing_peels_one_layer_at_a_time() {
    let mut ui = on("jobs");
    ui.open_lightbox("q1".to_owned(), vec![], 0);
    ui.confirm_op = Some("drive");
    ui.dismiss();
    assert_eq!((ui.lightbox.is_none(), ui.confirm_op), (true, Some("drive")));
    ui.dismiss();
    assert_eq!((ui.confirm_op, ui.sheet.is_some()), (None, true));
    assert!(ui.begin_drive());
    ui.dismiss();
    assert_eq!(
        (toast(&ui), ui.sheet.is_some()),
        (Some("Waiting for the current action to finish"), true)
    );
    ui.drive_busy = false;
    ui.dismiss();
    assert_eq!(ui.sheet, None);
    ui.open_lightbox("q1".to_owned(), vec![], 0);
    assert!(ui.yields_to_menu_bar() && ui.lightbox.is_none());
}

#[test]
fn a_running_action_or_a_covered_edit_keeps_the_menu_bar_out() {
    let mut ui = on("jobs");
    assert!(ui.yields_to_menu_bar());
    assert!(ui.begin_drive());
    assert!(!ui.yields_to_menu_bar() && !ui.open_ask("q1"));
    assert_eq!(ui.sheet, Some(ActiveSheet::Jobs));
    ui.drive_busy = false;
    assert!(ui.open_ask("q1"));
    assert_eq!(ui.sheet, Some(ActiveSheet::Requests));
    let mut edited = on("new issue");
    new_issue(&mut edited).title.push('x');
    let mut covering = on("view");
    covering.sheet_parents.extend(edited.sheet.map(|sheet| (3, sheet)));
    assert!(!covering.yields_to_menu_bar());
}

#[test]
fn a_repo_queue_opens_only_when_nothing_is_running_or_unsaved() {
    let mut idle = on("jobs");
    idle.sheet_parents = vec![(1, sheet("view")), (2, sheet("limits"))];
    idle.queue_filter = QueueFilter::Queued;
    idle.show_repo_queue("atlas");
    assert_eq!((&idle.sheet, idle.sheet_parents.len()), (&None, 0));
    assert_eq!((idle.selected_repo(), idle.prefs.tab), (Some("atlas"), Tab::Queue));
    assert_eq!(idle.queue_filter, QueueFilter::All);

    let mut running = on("jobs");
    assert!(running.begin_drive());
    running.show_repo_queue("atlas");
    assert_eq!(
        (&running.sheet, running.selected_repo()),
        (&Some(ActiveSheet::Jobs), None)
    );
    assert_eq!(toast(&running), Some("Waiting for the current action to finish"));

    let mut covered = on("issue");
    let mut edited = on("settings");
    settings(&mut edited).token.push('x');
    covered.sheet_parents.extend(edited.sheet.map(|sheet| (3, sheet)));
    covered.show_repo_queue("atlas");
    assert!(matches!(covered.sheet, Some(ActiveSheet::Settings(_))) && covered.confirm_discard);
    assert_eq!(covered.selected_repo(), None);
}

#[test]
fn a_new_id_belongs_to_every_opened_sheet() {
    let mut ui = desk(&json!({}));
    assert_eq!((ui.current_sheet_id(), ui.is_sheet_open(0)), (None, false));
    let lane = ui.open_lane_tail("lane-1".to_owned());
    let issue = ui.open_issue_sheet_for("atlas", 7);
    assert_eq!((lane, issue, ui.current_sheet_id()), (1, 2, Some(2)));
    assert!(ui.is_sheet_open(1) && ui.is_sheet_open(2) && !ui.is_sheet_open(3));
    ui.close_sheet();
    assert_eq!(ui.current_sheet_id(), Some(1));
    let ids = [
        ui.open_backlog_sheet("atlas".to_owned()),
        ui.open_event_sheet(event(3, "atlas", "tick"), true),
        ui.open_sheet(ActiveSheet::View),
    ];
    assert_eq!((ids, ui.is_sheet_open(1)), ([3, 4, 5], false));
}

#[test]
fn a_covered_sheet_stays_only_under_the_sheets_it_leads_to() {
    let leads: [(&str, &[&str]); 11] = [
        ("jobs", &["job", "issue"]),
        ("view", &["backlog"]),
        ("settings", &["limits", "setup", "pets"]),
        ("pets", &["add pet"]),
        ("job", &["event", "lane", "issue"]),
        ("backlog", &["issue"]),
        ("setup", &["issue"]),
        ("lane", &["issue"]),
        ("issue", &["lane", "requests"]),
        ("event", &["issue", "lane"]),
        ("limits", &["lane"]),
    ];
    for (from, previous) in sheets() {
        for (to, next) in sheets() {
            let mut ui = on("requests");
            ui.sheet_parents = vec![(4, ActiveSheet::View)];
            ui.sheet = Some(previous.clone());
            ui.open_sheet(next);
            let kept = leads.iter().any(|(under, over)| *under == from && over.contains(&to));
            let ids: Vec<_> = ui.sheet_parents.iter().map(|(id, _)| *id).collect();
            let want = match (from, to) {
                _ if kept => vec![4, 5],
                ("backlog", "backlog") => vec![4],
                _ => vec![],
            };
            assert_eq!(ids, want, "{from} to {to}");
        }
    }
}

#[test]
fn a_finished_action_closes_only_the_sheet_that_started_it() {
    let open = || {
        let mut ui = on("issue");
        ui.sheet_parents = vec![(3, ActiveSheet::Jobs), (4, ActiveSheet::View)];
        ui
    };
    let ids = |ui: &UiState| -> Vec<u64> {
        let parents = ui.sheet_parents.iter().map(|(id, _)| *id);
        parents.chain(ui.current_sheet_id()).collect()
    };
    for (close, closed, left) in [
        (None, false, vec![3, 4, 5]),
        (Some(5), true, vec![3, 4]),
        (Some(3), true, vec![4, 5]),
        (Some(9), false, vec![3, 4, 5]),
    ] {
        let mut ui = open();
        assert_eq!(ui.apply_mutation_feedback("saved", Tone::Ok, close), closed);
        assert_eq!((ids(&ui), toast(&ui)), (left, Some("saved")), "{close:?}");
    }
}

#[test]
fn every_mutation_frees_its_own_button() {
    let mut ui = desk(&json!({}));
    assert!(ui.begin_drive() && !ui.begin_drive());
    assert!(ui.begin_issue_action("atlas", 7) && ui.begin_lane_action("lane-1"));
    assert!(ui.is_lane_action_busy("lane-1") && !ui.is_lane_action_busy("lane-2"));
    ui.ops_busy.insert("mirror".to_owned());
    ui.pets_busy = true;
    let busy = |ui: &UiState| {
        [
            ui.drive_busy,
            ui.is_issue_action_busy("atlas", 7),
            ui.is_lane_action_busy("lane-1"),
            ui.ops_busy.contains("mirror"),
            ui.pets_busy,
        ]
    };
    let mutations = [
        Mutation::RepoPause,
        Mutation::Drive,
        Mutation::Issue("atlas".to_owned(), 7),
        Mutation::Lane("lane-1".to_owned()),
        Mutation::FleetOp("mirror".to_owned()),
        Mutation::Pets,
    ];
    for (done, mutation) in mutations.iter().enumerate() {
        ui.finish_mutation(mutation, "done".to_owned(), Tone::Ok, None);
        assert_eq!(busy(&ui), [1, 2, 3, 4, 5].map(|step| step > done), "{mutation:?}");
    }
}

#[test]
fn a_toast_shows_on_the_top_layer_and_is_timed_once() {
    let mut ui = desk(&json!({}));
    assert_eq!(ui.next_toast_timer(), None);
    ui.show_toast("first", Tone::Ok);
    ui.show_toast("second", Tone::Bad);
    let shown = |ui: &UiState, place| ui.toast_at(place).map(|toast| toast.text.clone());
    assert_eq!(shown(&ui, ToastPlace::Board).as_deref(), Some("second"));
    assert_eq!(shown(&ui, ToastPlace::Sheet), None);
    ui.open_sheet(ActiveSheet::View);
    assert_eq!(shown(&ui, ToastPlace::Board), None);
    assert_eq!(shown(&ui, ToastPlace::Sheet).as_deref(), Some("second"));
    assert_eq!(
        ui.next_toast_timer().map(|(id, wait)| (id, wait.as_secs())),
        Some((2, 7))
    );
    assert_eq!(ui.next_toast_timer(), None);
}

#[test]
fn a_loaded_answer_reaches_the_sheet_that_asked_for_it() {
    let mut ui = desk(&json!({}));
    let lane = ui.open_lane_tail("lane-1".to_owned());
    let issue = ui.open_issue_sheet_for("atlas", 7);
    let answer = |ui: &mut UiState, sheet_id, name: &str| {
        ui.apply_backend_event(BackendEvent::LaneTailLoaded {
            sheet_id,
            name: name.to_owned(),
            result: Ok("green".to_owned()),
        });
    };
    let tail = |ui: &UiState| match ui.sheet_parents.first() {
        Some((_, ActiveSheet::LaneTail(tail))) => (tail.loading, tail.tail.clone()),
        other => panic!("{other:?}"),
    };
    answer(&mut ui, lane, "lane-2");
    answer(&mut ui, issue, "lane-1");
    assert_eq!(tail(&ui), (true, None));
    answer(&mut ui, lane, "lane-1");
    assert_eq!(tail(&ui), (false, Some("green".to_owned())));
}

#[test]
fn an_issue_sheet_takes_only_its_own_history_and_diff() {
    let mut ui = desk(&json!({}));
    let issue = ui.open_issue_sheet_for("atlas", 7);
    for (repo, number, seq) in [("atlas", 7, 1), ("atlas", 8, 2), ("beta", 7, 3)] {
        ui.apply_backend_event(BackendEvent::IssueEventsLoaded {
            sheet_id: issue,
            repo: repo.to_owned(),
            issue: number,
            events: vec![event(seq, repo, "check")],
            error: None,
        });
        assert_eq!(seqs(&issue_sheet(&ui).extra_events), [1]);
    }
    let mut history = |events: Vec<i64>, error: Option<&str>| {
        ui.apply_backend_event(BackendEvent::IssueEventsLoaded {
            sheet_id: issue,
            repo: "atlas".to_owned(),
            issue: 7,
            events: events.into_iter().map(|seq| event(seq, "atlas", "check")).collect(),
            error: error.map(str::to_owned),
        });
        let sheet = issue_sheet(&ui);
        (seqs(&sheet.extra_events), sheet.extra_events_error.clone())
    };
    assert_eq!(history(vec![], Some("busy")), (vec![1], Some("busy".to_owned())));
    assert_eq!(history(vec![4], Some("busy")), (vec![4], Some("busy".to_owned())));
    assert_eq!(history(vec![], None), (vec![], None));

    let diff = |ui: &mut UiState, number| {
        ui.apply_backend_event(BackendEvent::IssueDiffLoaded {
            sheet_id: issue,
            number,
            result: Ok("+one".to_owned()),
        });
        let diff = issue_sheet(ui).diff.clone();
        diff.and_then(|diff| diff.response).map(|res| res.expect("a diff").raw)
    };
    assert_eq!(diff(&mut ui, 12), None);
    if let Some(ActiveSheet::Issue(sheet)) = &mut ui.sheet {
        sheet.diff = Some(IssueDiff {
            number: 12,
            response: None,
        });
    }
    assert_eq!(diff(&mut ui, 11), None);
    assert_eq!(diff(&mut ui, 12).as_deref(), Some("+one"));
}

#[test]
fn a_backlog_or_event_answer_must_match_what_is_shown() {
    let mut ui = desk(&json!({}));
    let id = ui.open_backlog_sheet("atlas".to_owned());
    let issue = json!([{"number": 4, "title": "Fix", "state": "open"}]);
    let shown = |ui: &UiState| match &ui.sheet {
        Some(ActiveSheet::Backlog(backlog)) => (backlog.loading, backlog.repo.clone(), backlog.issues.len()),
        other => panic!("{other:?}"),
    };
    for (repo, loading, count) in [("beta", true, 0), ("atlas", false, 1)] {
        ui.apply_backend_event(BackendEvent::BacklogLoaded {
            sheet_id: id,
            repo: repo.to_owned(),
            result: Ok(serde_json::from_value(issue.clone()).expect("issues")),
        });
        assert_eq!(shown(&ui), (loading, "atlas".to_owned(), count));
    }

    let id = ui.open_event_sheet(event(40, "atlas", "merged"), true);
    let pull: HostPr = serde_json::from_value(json!({"number": 12, "title": "Fix", "state": "open"})).expect("pull");
    let shown = |ui: &UiState| match &ui.sheet {
        Some(ActiveSheet::Event(sheet)) => (
            sheet.pr_loading,
            sheet.pr.as_ref().map(|pr| pr.number),
            sheet.diff.as_ref().map(|diff| diff.raw.clone()),
        ),
        other => panic!("{other:?}"),
    };
    for (seq, want) in [
        (41, (true, None, None)),
        (40, (false, Some(12), Some("+one".to_owned()))),
    ] {
        ui.apply_backend_event(BackendEvent::EventPrLoaded {
            sheet_id: id,
            seq,
            result: Ok(Some(pull.clone())),
        });
        ui.apply_backend_event(BackendEvent::EventDiffLoaded {
            sheet_id: id,
            seq,
            result: Ok("+one".to_owned()),
        });
        assert_eq!(shown(&ui), want);
    }
}

#[test]
fn a_picture_viewer_steps_around_the_ring_from_any_start() {
    for len in 0..5_usize {
        for start in 0..12 {
            for (delta, forward) in [(-3, false), (-1, false), (0, true), (1, true), (4, true)] {
                let mut viewer = LightboxState {
                    ask_id: String::new(),
                    images: vec![String::new(); len],
                    index: start,
                    loaded: std::collections::HashMap::new(),
                    loading: false,
                    error: None,
                };
                viewer.step(delta);
                let ring: Vec<usize> = (0..len).cycle().take(start + len + 2).collect();
                let at = if forward {
                    start + 1
                } else {
                    start + len.saturating_sub(1)
                };
                assert_eq!(
                    viewer.index,
                    ring.get(at).copied().unwrap_or(0),
                    "{start} of {len} by {delta}"
                );
            }
        }
    }
}

#[test]
fn a_picture_loads_once_and_an_old_viewer_is_ignored() {
    let mut ui = desk(&json!({}));
    assert_eq!(ui.step_lightbox(1), None);
    let names = || vec!["a.png".to_owned(), "b.png".to_owned()];
    assert_eq!(ui.open_lightbox("q1".to_owned(), names(), 7), (1, None));
    assert_eq!(
        ui.open_lightbox("q1".to_owned(), names(), 1),
        (2, Some("b.png".to_owned()))
    );
    let load = |ui: &mut UiState, lightbox_id, ask: &str, name: &str, result: Result<Vec<u8>, String>| {
        ui.apply_backend_event(BackendEvent::AskImageLoaded {
            lightbox_id,
            ask_id: ask.to_owned(),
            image_name: name.to_owned(),
            result,
        });
        let viewer = ui.lightbox.as_ref().expect("a viewer");
        (viewer.loaded.len(), viewer.loading, viewer.error.clone())
    };
    let busy = || Err("busy".to_owned());
    assert_eq!(load(&mut ui, 1, "q1", "b.png", Ok(vec![1])), (0, true, None));
    assert_eq!(load(&mut ui, 2, "q2", "b.png", Ok(vec![1])), (0, true, None));
    assert_eq!(load(&mut ui, 2, "q1", "a.png", busy()), (0, true, None));
    assert_eq!(
        load(&mut ui, 2, "q1", "b.png", busy()),
        (0, false, Some("busy".to_owned()))
    );
    assert_eq!(load(&mut ui, 2, "q1", "b.png", Ok(vec![1])), (1, false, None));
    let step = |ui: &mut UiState| {
        let next = ui.step_lightbox(1);
        (next, ui.lightbox.as_ref().map(|viewer| (viewer.index, viewer.loading)))
    };
    let wanted = Some((2, "q1".to_owned(), "a.png".to_owned()));
    assert_eq!(step(&mut ui), (wanted, Some((0, true))));
    assert_eq!(step(&mut ui), (None, Some((1, false))));
}

#[test]
fn a_token_goes_only_to_the_server_it_belongs_to() {
    let (a, b) = ("http://host-a:7780", "http://host-b:7780");
    let prefs = Prefs {
        server_url: a.to_owned(),
        ..Prefs::default()
    };
    let mut ui = UiState::new(prefs, LaunchOverrides::default(), OriginToken::bind(a, "t0"));
    assert_eq!(
        (ui.active_token(), ui.token_for_url(a), ui.token_for_url(b)),
        (Some("t0"), Some("t0"), None)
    );
    ui.overrides.server_url = Some(b.to_owned());
    assert_eq!((ui.active_token(), ui.effective_server_url()), (None, b));
    ui.credential = None;
    assert_eq!(ui.token_for_url(a), None);
}

#[test]
fn a_debug_print_of_settings_says_only_whether_a_token_is_typed() {
    let print = |token: &str| {
        let form = SettingsSheetState {
            token: token.to_owned(),
            ..SettingsSheetState::default()
        };
        format!("{form:?}")
    };
    let want = |token: &str| {
        format!(
            r#"SettingsSheetState {{ url: "", token: {token}, clear_token: false, actor: "", schemes_expanded: false, error: None }}"#
        )
    };
    assert_eq!(print("t0"), want(r#"Some("[REDACTED]")"#));
    assert_eq!(print(""), want("None"));
}
