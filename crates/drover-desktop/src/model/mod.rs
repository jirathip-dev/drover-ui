pub(crate) mod backend;
pub(crate) mod config;
pub(crate) mod controller;
pub(crate) mod fmt;
pub(crate) mod login_item;
pub(crate) mod menubar;
mod older_events;
pub(crate) mod pets;
#[cfg(any(test, all(target_os = "macos", feature = "gui")))]
pub(crate) use drover_desktop_assets::keys;
pub(crate) use drover_desktop_assets::theme;
pub(crate) use drover_updater as updater;

#[cfg(test)]
mod bug_tests;
#[cfg(test)]
mod config_props;
#[cfg(test)]
mod config_tests;
#[cfg(test)]
mod controller_props;
#[cfg(test)]
mod events_tests;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod issue_tests;
#[cfg(test)]
mod job_tests;
#[cfg(test)]
mod log_tests;
#[cfg(test)]
mod menubar_props;
#[cfg(test)]
mod menubar_tests;
#[cfg(test)]
mod paging_props;
#[cfg(test)]
mod pet_sheet_tests;
#[cfg(test)]
mod pets_tests;
#[cfg(test)]
mod repo_filter_tests;
#[cfg(test)]
mod sheet_tests;
#[cfg(test)]
mod test_kit;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod toast_tests;
