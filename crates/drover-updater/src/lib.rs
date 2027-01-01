mod semver_order;
mod updater;
mod updater_swap;

#[cfg(test)]
mod bug_tests;
#[cfg(test)]
mod fake_site;
#[cfg(test)]
mod install_tests;
#[cfg(test)]
mod release_check_tests;
#[cfg(test)]
mod release_rule_tests;
#[cfg(test)]
mod signature_tests;
#[cfg(test)]
#[allow(dead_code, reason = "shared harness: each test target uses a subset")]
#[path = "../../drover-protocol/src/sim.rs"]
mod sim;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod updater_props;
#[cfg(test)]
mod updater_security_tests;
#[cfg(test)]
mod updater_tests;

pub use updater::{
    AvailableUpdate, BuildInfo, CheckOutcome, InstallStage, NO_UPDATE_CHECK_ENV, UpdateState, UpdaterConfig,
    check_for_update, install_and_relaunch_update, map_check_outcome, running_app_bundle_path,
    should_run_startup_update_check,
};
pub use updater_swap::{acknowledge_startup_if_pending, recover_interrupted_swaps};
