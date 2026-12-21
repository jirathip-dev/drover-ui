//! Native macOS GPUI desktop client for Drover consuming [`drover_client`] directly.
//!
//! Pure-Rust view models, state controller, formatters, theme packs, colour schemes, keyboard
//! shortcuts, and async HTTP/SSE backend live in `model` and compile/test cross-platform
//! (including headless Linux CI). The native GPUI Metal/AppKit views live in `ui` under
//! `#[cfg(target_os = "macos")]`.

#[cfg_attr(
    not(all(target_os = "macos", feature = "gui")),
    allow(dead_code, reason = "model items are consumed by the macOS GPUI ui module")
)]
mod model;
#[cfg(all(target_os = "macos", feature = "gui"))]
mod ui;

use std::io::Write;
use std::process::ExitCode;

use crate::model::config::{CliOutcome, default_cache_path, default_prefs_path, load_prefs_checked, parse_launch};

/// Binary entrypoint for the native macOS GPUI Drover desktop app.
fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let prefs_path = default_prefs_path();
    let cache_path = default_cache_path();
    let prefs_load = prefs_path.as_deref().map_or_else(Default::default, load_prefs_checked);
    if let Some(warn) = &prefs_load.warning {
        drop(writeln!(std::io::stderr(), "drover-desktop: warning: {warn}"));
    }
    let env_url = std::env::var("DROVER_URL").ok();
    let env_token = std::env::var("DROVER_TOKEN").ok();
    let env_token_origin = std::env::var("DROVER_TOKEN_ORIGIN").ok();
    let env_actor = std::env::var("DROVER_ACTOR").ok();
    match parse_launch(
        &args,
        env_url.as_deref(),
        env_token.as_deref(),
        env_token_origin.as_deref(),
        env_actor.as_deref(),
        prefs_load.prefs,
        prefs_path,
        cache_path,
    ) {
        Ok(CliOutcome::Help(text) | CliOutcome::Version(text)) => {
            drop(writeln!(std::io::stdout(), "{text}"));
            ExitCode::SUCCESS
        }
        Ok(CliOutcome::Run(mut config)) => {
            if let Some(warn) = &config.token_warning {
                drop(writeln!(std::io::stderr(), "drover-desktop: warning: {warn}"));
            }
            config.prefs_warning = prefs_load.warning;
            config.prefs_can_persist = prefs_load.can_persist;
            run_gui(*config)
        }
        Err(msg) => {
            drop(writeln!(std::io::stderr(), "drover-desktop: {msg}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(target_os = "macos", feature = "gui"))]
fn run_gui(config: crate::model::config::LaunchConfig) -> ExitCode {
    match ui::launch(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            drop(writeln!(std::io::stderr(), "drover-desktop: {msg}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(all(target_os = "macos", feature = "gui")))]
fn run_gui(_config: crate::model::config::LaunchConfig) -> ExitCode {
    drop(writeln!(
        std::io::stderr(),
        "drover-desktop: the native GPUI desktop shell targets macOS"
    ));
    ExitCode::FAILURE
}
