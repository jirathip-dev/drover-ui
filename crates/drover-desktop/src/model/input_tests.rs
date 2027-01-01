use serde_json::{Value, json};

use super::config::Tab;
use super::controller::{ActiveSheet, InputTarget, UiState};
use super::test_kit::{desk, sheet, sheets, toast};

type Start = fn(&mut UiState);

const ANYWHERE: &str = "*";
const BOARD: &str = "board";

fn targets() -> Vec<(InputTarget, &'static [&'static str], &'static [&'static str])> {
    use InputTarget as I;
    vec![
        (I::Search, &[BOARD], &[ANYWHERE]),
        (I::SheetSearch, &["jobs", "fleets"], &[ANYWHERE]),
        (I::AskReply("q1".to_owned()), &[BOARD, "requests"], &[ANYWHERE]),
        (I::BacklogSearch, &["backlog"], &["backlog"]),
        (I::IssueBlockers, &["issue"], &["issue"]),
        (I::NewIssueTitle, &["new issue"], &["new issue"]),
        (I::NewIssueLabels, &["new issue"], &["new issue"]),
        (I::NewIssueBody, &["new issue"], &["new issue"]),
        (I::PetLink, &["add pet"], &["add pet"]),
        (I::SettingsUrl, &["settings"], &["settings"]),
        (I::SettingsToken, &["settings"], &["settings"]),
        (I::SettingsActor, &["settings"], &["settings"]),
    ]
}

fn snapshot() -> Value {
    json!({
        "asks": [
            {"id": "q1", "repo": "atlas", "status": "open", "question": "Ship?", "created_at": 1},
            {"id": "q0", "repo": "atlas", "status": "answered", "question": "Ship?", "created_at": 1}
        ],
        "queue": [{"repo": "atlas", "issue": 7, "stage": "queued", "blocked_by": [2, 3]}]
    })
}

fn screens() -> Vec<(&'static str, UiState)> {
    let mut screens = vec![(BOARD, desk(&snapshot()))];
    for (name, sheet) in sheets() {
        let mut ui = desk(&snapshot());
        ui.sheet = Some(sheet);
        if let Some(ActiveSheet::Issue(issue)) = &mut ui.sheet {
            issue.blockers_open = true;
        }
        screens.push((name, ui));
    }
    screens
}

fn screen(name: &str) -> UiState {
    let mut all = screens().into_iter();
    all.find(|(known, _)| *known == name).expect("a screen").1
}

#[test]
fn an_input_takes_focus_and_text_only_on_its_own_screen() {
    for (target, focus, edit) in targets() {
        assert_eq!(target.is_multiline(), target == InputTarget::NewIssueBody);
        for (name, mut ui) in screens() {
            let valid = focus.contains(&name);
            assert_eq!(ui.is_input_valid(&target), valid, "{target:?} on {name}");
            assert!(!ui.is_input_locked(&target), "{target:?} on {name}");
            assert_eq!(ui.focus_input(target.clone()), valid);
            assert_eq!(ui.active_input, valid.then(|| target.clone()));
            let editable = edit == [ANYWHERE] || edit.contains(&name);
            let before = format!("{ui:?}");
            let mut field = ui.input_mut(&target);
            assert_eq!(field.is_some(), editable, "{target:?} on {name}");
            if let Some(field) = &mut field {
                field.push_str("typed");
                assert_ne!(before, format!("{ui:?}"));
            }
        }
    }
}

#[test]
fn each_input_edits_its_own_field() {
    let typed = |name: &str, target: InputTarget| {
        let mut ui = screen(name);
        ui.input_mut(&target).expect("an input").push_str("typed");
        ui
    };
    assert_eq!(typed(BOARD, InputTarget::Search).search, "typed");
    assert_eq!(typed("jobs", InputTarget::SheetSearch).sheet_search, "typed");
    let asked = typed(BOARD, InputTarget::AskReply("q1".to_owned()));
    assert_eq!(asked.ask_drafts.get("q1").map(String::as_str), Some("typed"));
    let form = |target| match typed("new issue", target).sheet {
        Some(ActiveSheet::NewIssue(form)) => [form.title, form.labels, form.body],
        other => panic!("{other:?}"),
    };
    assert_eq!(form(InputTarget::NewIssueTitle), ["typed", "", ""]);
    assert_eq!(form(InputTarget::NewIssueLabels), ["", "typed", ""]);
    assert_eq!(form(InputTarget::NewIssueBody), ["", "", "typed"]);
    let settings = |target| match typed("settings", target).sheet {
        Some(ActiveSheet::Settings(form)) => [form.url, form.token, form.actor],
        other => panic!("{other:?}"),
    };
    assert_eq!(settings(InputTarget::SettingsUrl), ["typed", "", ""]);
    assert_eq!(settings(InputTarget::SettingsToken), ["", "typed", ""]);
    assert_eq!(settings(InputTarget::SettingsActor), ["", "", "typed"]);
}

#[test]
fn an_input_is_refused_while_its_own_action_runs() {
    let ask = InputTarget::AskReply("q1".to_owned());
    let submit: Start = |ui| match &mut ui.sheet {
        Some(ActiveSheet::NewIssue(form)) => form.submitting = true,
        other => panic!("{other:?}"),
    };
    let cases: [(&str, InputTarget, Start); 6] = [
        (BOARD, ask, |ui| assert!(ui.begin_ask_answer("q1"))),
        ("issue", InputTarget::IssueBlockers, |ui| {
            assert!(ui.begin_issue_action("atlas", 7));
        }),
        ("new issue", InputTarget::NewIssueTitle, submit),
        ("new issue", InputTarget::NewIssueLabels, submit),
        ("new issue", InputTarget::NewIssueBody, submit),
        ("add pet", InputTarget::PetLink, |ui| ui.pets_busy = true),
    ];
    for (name, target, start) in cases {
        let mut ui = screen(name);
        assert!(ui.focus_input(target.clone()));
        start(&mut ui);
        assert!(ui.is_input_locked(&target), "{target:?}");
        assert!(!ui.is_input_valid(&target), "{target:?}");
        assert!(ui.input_mut(&target).is_none(), "{target:?}");
        ui.prune_stale_input();
        assert_eq!(ui.active_input, None, "{target:?}");
        assert!(!ui.focus_input(target) && ui.active_input.is_none());
    }
}

#[test]
fn a_reply_needs_an_open_question_that_is_not_snoozed() {
    let reply = |id: &str| InputTarget::AskReply(id.to_owned());
    let mut ui = desk(&snapshot());
    assert!(ui.is_ask_open("q1") && !ui.is_ask_open("q0") && !ui.is_ask_open("q2"));
    assert!(!ui.is_input_valid(&reply("q0")));
    ui.snooze_ask("q1", i64::MAX - 900);
    assert!(!ui.is_input_valid(&reply("q1")));
    ui.unsnooze_all();
    assert!(ui.is_input_valid(&reply("q1")));
    ui.open_lightbox("q1".to_owned(), vec!["a.png".to_owned()], 0);
    assert!(!ui.is_input_valid(&reply("q1")) && !ui.is_input_valid(&InputTarget::Search));
}

#[test]
fn a_valid_input_keeps_its_focus() {
    let mut ui = desk(&snapshot());
    assert!(ui.focus_input(InputTarget::Search));
    ui.prune_stale_input();
    assert_eq!(ui.active_input, Some(InputTarget::Search));
    ui.select_tab(Tab::Queue);
    assert_eq!((ui.active_input.as_ref(), ui.prefs.tab), (None, Tab::Queue));
    assert!(ui.focus_input(InputTarget::Search));
    ui.clear_input();
    assert_eq!(ui.active_input, None);
    for (picked, kept) in [(72, 72), (168, 168), (5, 24)] {
        ui.set_done_hours(picked);
        assert_eq!(ui.prefs.done_hours, kept);
    }
}

fn blockers(ui: &mut UiState, input: &str) {
    match &mut ui.sheet {
        Some(ActiveSheet::Issue(issue)) => input.clone_into(&mut issue.blockers_input),
        other => panic!("{other:?}"),
    }
}

fn open_issue(state: &Value) -> UiState {
    let mut ui = desk(state);
    ui.open_issue_sheet_for("atlas", 7);
    ui
}

fn shows_blockers(ui: &UiState) -> bool {
    matches!(&ui.sheet, Some(ActiveSheet::Issue(issue)) if issue.blockers_open)
}

#[test]
fn the_blockers_field_opens_with_focus_and_closes_without_it() {
    let mut ui = open_issue(&snapshot());
    ui.toggle_blockers();
    assert_eq!(
        (shows_blockers(&ui), &ui.active_input),
        (true, &Some(InputTarget::IssueBlockers))
    );
    ui.toggle_blockers();
    assert_eq!((shows_blockers(&ui), &ui.active_input), (false, &None));
    ui.toggle_blockers();
    ui.active_input = Some(InputTarget::Search);
    ui.toggle_blockers();
    assert_eq!(
        (shows_blockers(&ui), &ui.active_input),
        (false, &Some(InputTarget::Search))
    );
    assert!(!ui.is_input_valid(&InputTarget::IssueBlockers));

    let mut merged = open_issue(&json!({"queue": [{"repo": "atlas", "issue": 7, "stage": "merged"}]}));
    merged.toggle_blockers();
    assert!(!shows_blockers(&merged));
    if let Some(ActiveSheet::Issue(issue)) = &mut merged.sheet {
        issue.blockers_open = true;
    }
    assert!(!merged.is_input_valid(&InputTarget::IssueBlockers));
    assert_eq!(merged.begin_blockers_edit(), None);
    assert_eq!(toast(&merged), None);
}

#[test]
fn blockers_are_sent_only_when_they_read_as_numbers_and_nothing_moved() {
    let edit = |input: &str| {
        let mut ui = open_issue(&snapshot());
        blockers(&mut ui, input);
        (
            ui.begin_blockers_edit(),
            toast(&ui).map(str::to_owned),
            ui.is_issue_action_busy("atlas", 7),
        )
    };
    let sent = |numbers: &[u64]| (Some(("atlas".to_owned(), 7, numbers.to_vec())), None, true);
    assert_eq!(edit("4, #5"), sent(&[4, 5]));
    assert_eq!(edit(" "), sent(&[]));
    assert_eq!(edit(""), sent(&[]));
    let unread = "Enter valid issue numbers or clear the field".to_owned();
    assert_eq!(edit("soon"), (None, Some(unread), false));

    let mut moved = open_issue(&snapshot());
    moved.board.snapshot.queue[0].blocked_by = vec![9];
    assert_eq!(moved.begin_blockers_edit(), None);
    assert_eq!(
        toast(&moved),
        Some("Dependencies changed. Reopen the issue to edit them.")
    );

    let mut busy = open_issue(&snapshot());
    assert!(busy.begin_issue_action("atlas", 7));
    assert_eq!(busy.begin_blockers_edit(), None);
    busy.sheet = Some(sheet("view"));
    assert_eq!(busy.begin_blockers_edit(), None);
}

#[test]
fn an_action_takes_the_blockers_focus_only_from_its_own_issue() {
    for (repo, issue, input, left) in [
        ("atlas", 7, InputTarget::IssueBlockers, None),
        ("atlas", 8, InputTarget::IssueBlockers, Some(InputTarget::IssueBlockers)),
        ("beta", 7, InputTarget::IssueBlockers, Some(InputTarget::IssueBlockers)),
        ("atlas", 7, InputTarget::Search, Some(InputTarget::Search)),
    ] {
        let mut ui = open_issue(&snapshot());
        ui.active_input = Some(input);
        assert!(ui.begin_issue_action(repo, issue));
        assert_eq!(ui.active_input, left, "{repo}#{issue}");
        assert!(!ui.begin_issue_action(repo, issue), "one at a time");
        assert!(ui.is_issue_action_busy(repo, issue) && !ui.is_issue_action_busy("gamma", 1));
    }
}
