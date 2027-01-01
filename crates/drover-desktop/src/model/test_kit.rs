use drover_client::{BoardState, EventRecord};
use serde_json::{Value, json};

use super::config::{LaunchOverrides, Prefs};
use super::controller::{
    ActiveSheet, BacklogSheetState, EventSheetState, IssueSheetState, LaneTailState, NewIssueState, SettingsSheetState,
    UiState,
};
use super::fmt::ops::SetupFilter;
use super::pets::{AddPetState, PetsSheetState};

pub(super) fn board(snapshot: &Value) -> BoardState {
    BoardState {
        snapshot: serde_json::from_value(snapshot.clone()).expect("snapshot"),
        ..BoardState::default()
    }
}

pub(super) fn desk(snapshot: &Value) -> UiState {
    let mut ui = UiState::new(Prefs::default(), LaunchOverrides::default(), None);
    ui.board = board(snapshot);
    ui
}

pub(super) fn event(seq: i64, repo: &str, kind: &str) -> EventRecord {
    serde_json::from_value(json!({"seq": seq, "ts": seq * 10, "repo": repo, "kind": kind})).expect("event")
}

pub(super) fn seqs(events: &[EventRecord]) -> Vec<i64> {
    events.iter().map(|ev| ev.seq).collect()
}

pub(super) fn toast(ui: &UiState) -> Option<&str> {
    ui.toast.current().map(|toast| toast.text.as_str())
}

pub(super) fn issue_sheet(ui: &UiState) -> &IssueSheetState {
    match &ui.sheet {
        Some(ActiveSheet::Issue(sheet)) => sheet,
        other => panic!("expected an issue sheet, got {other:?}"),
    }
}

pub(super) fn sheets() -> Vec<(&'static str, ActiveSheet)> {
    let issue = |ui: &mut UiState| {
        ui.open_issue_sheet_for("atlas", 7);
        ui.sheet.clone().expect("issue")
    };
    let lane = LaneTailState {
        name: "lane-1".to_owned(),
        run: super::fmt::run::RunBinding::default(),
        loading: false,
        tail: None,
        error: None,
        kill_confirm: false,
    };
    let event = EventSheetState {
        event: event(1, "atlas", "tick"),
        pr_loading: false,
        pr: None,
        pr_error: None,
        diff_expanded: false,
        diff_loading: false,
        diff: None,
        diff_error: None,
        raw_json_expanded: false,
    };
    vec![
        ("issue", issue(&mut desk(&json!({})))),
        ("new issue", ActiveSheet::NewIssue(NewIssueState::default())),
        ("backlog", ActiveSheet::Backlog(BacklogSheetState::default())),
        ("fleets", ActiveSheet::Fleets),
        ("view", ActiveSheet::View),
        ("requests", ActiveSheet::Requests),
        ("jobs", ActiveSheet::Jobs),
        ("limits", ActiveSheet::limits()),
        (
            "setup",
            ActiveSheet::Setup {
                filter: SetupFilter::All,
                busy: false,
            },
        ),
        ("event", ActiveSheet::Event(Box::new(event))),
        ("lane", ActiveSheet::LaneTail(lane)),
        (
            "job",
            ActiveSheet::JobDetail {
                repo: "atlas".to_owned(),
                job: "perf".to_owned(),
            },
        ),
        ("settings", ActiveSheet::Settings(SettingsSheetState::default())),
        ("pets", ActiveSheet::Pets(PetsSheetState::default())),
        ("add pet", ActiveSheet::AddPet(AddPetState::default())),
    ]
}

pub(super) fn sheet(name: &str) -> ActiveSheet {
    let mut all = sheets().into_iter();
    all.find(|(known, _)| *known == name).expect("a known sheet").1
}
