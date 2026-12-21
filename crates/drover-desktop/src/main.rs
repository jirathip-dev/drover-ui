//! Binary entrypoint for the native macOS GPUI Drover desktop app.

use std::process::ExitCode;

fn main() -> ExitCode {
    drover_desktop::run()
}
