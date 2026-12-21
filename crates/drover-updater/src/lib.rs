//! Pure-Rust GitHub Releases in-app updater and recoverable macOS app bundle swapper for Drover desktop.

mod updater;
mod updater_swap;

#[cfg(test)]
mod updater_security_tests;
#[cfg(test)]
mod updater_tests;

pub use updater::{
    AvailableUpdate, BuildInfo, CheckOutcome, InstallStage, NO_UPDATE_CHECK_ENV, UpdateState, UpdaterConfig,
    acknowledge_startup_if_pending, check_for_update, install_and_relaunch_update, map_check_outcome,
    recover_interrupted_swaps, running_app_bundle_path, should_run_startup_update_check,
};
