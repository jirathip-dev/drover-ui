//! Cross-platform view models, config, theme packs, formatters, keyboard shortcuts, and backend.

pub(crate) mod backend;
pub(crate) mod config;
pub(crate) mod controller;
pub(crate) mod fmt;
pub(crate) mod keys;
pub(crate) mod scene;
pub(crate) mod theme;

#[cfg(test)]
mod tests;
