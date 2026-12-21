//! Cross-platform view models, config, theme packs, formatters, keyboard shortcuts, and backend.

pub(crate) mod backend;
pub(crate) mod config;
pub(crate) mod controller;
pub(crate) mod fmt;
pub(crate) use drover_desktop_assets::keys;
pub(crate) mod scene;
pub(crate) use drover_desktop_assets::theme;
pub(crate) use drover_updater as updater;

#[cfg(test)]
mod bug_tests;
#[cfg(test)]
mod tests;
