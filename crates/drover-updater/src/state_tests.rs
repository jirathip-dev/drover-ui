use super::updater::{AvailableUpdate, CheckOutcome, InstallStage, UpdateState, map_check_outcome};

fn update(tag: &str) -> AvailableUpdate {
    AvailableUpdate {
        tag: tag.to_owned(),
        target_commitish: None,
        asset_name: String::new(),
        asset_url: String::new(),
        sums_url: String::new(),
        html_url: String::new(),
    }
}

fn states(tag: &str) -> [UpdateState; 7] {
    [
        UpdateState::Idle,
        UpdateState::Checking,
        UpdateState::UpToDate {
            latest_tag: Some(tag.to_owned()),
        },
        UpdateState::Available(update(tag)),
        UpdateState::Installing {
            tag: tag.to_owned(),
            stage: InstallStage::Extracting,
        },
        UpdateState::Restarting { tag: tag.to_owned() },
        UpdateState::Error(tag.to_owned()),
    ]
}

fn check_step(state: &UpdateState, next: &UpdateState, allowed: bool, step: impl Fn(&mut UpdateState) -> bool) {
    let mut now = state.clone();
    assert_eq!(step(&mut now), allowed, "{state:?} to {next:?}");
    assert_eq!(&now, if allowed { next } else { state }, "{state:?} to {next:?}");
}

#[test]
fn a_running_install_is_never_replaced_by_a_check() {
    let started = UpdateState::Installing {
        tag: "new".to_owned(),
        stage: InstallStage::Downloading,
    };
    let rules = [
        (true, true, "1111111"),
        (false, true, "0111111"),
        (true, true, "0111111"),
        (true, true, "0111111"),
        (false, false, "0000111"),
        (false, false, "0000111"),
        (true, true, "0111111"),
    ];
    for (state, (checks, installs, applies)) in states("old").iter().zip(rules) {
        check_step(state, &UpdateState::Checking, checks, UpdateState::begin_check);
        check_step(state, &started, installs, |now| now.begin_install("new"));
        for (next, applied) in states("new").iter().zip(applies.chars()) {
            check_step(state, next, applied == '1', |now| now.apply_backend_state(next.clone()));
        }
    }
}

#[test]
fn a_silent_check_only_shows_an_available_update() {
    let latest_tag = Some("build-aaaaaaa".to_owned());
    let found = update("build-bbbbbbb");
    let outcomes = [
        (
            Ok(CheckOutcome::UpToDate {
                latest_tag: latest_tag.clone(),
            }),
            false,
            UpdateState::UpToDate { latest_tag },
        ),
        (
            Err("offline".to_owned()),
            false,
            UpdateState::Error("offline".to_owned()),
        ),
        (
            Ok(CheckOutcome::Available(found.clone())),
            true,
            UpdateState::Available(found),
        ),
    ];
    for (outcome, shown_when_silent, state) in outcomes {
        assert_eq!(map_check_outcome(outcome.clone(), false), Some(state.clone()));
        assert_eq!(map_check_outcome(outcome, true), shown_when_silent.then_some(state));
    }
}

#[test]
fn every_install_stage_says_what_it_does() {
    let labels = [
        (InstallStage::Downloading, "downloading…"),
        (InstallStage::Verifying, "verifying sha256…"),
        (InstallStage::Extracting, "extracting…"),
        (InstallStage::Swapping, "installing…"),
        (InstallStage::Relaunching, "relaunching…"),
    ];
    for (stage, label) in labels {
        assert_eq!(stage.label(), label);
    }
}
