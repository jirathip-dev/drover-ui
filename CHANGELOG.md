# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

- Move the browser board to Leptos with a shared Rust client. Keep the tab or repo name in the header,
  distinguish current dependencies from past holds, and show formatted lane Activity alongside Raw output.

- Refresh Light and Dark appearance, navigation and Whisper app icons.

### Added

- A README in the style of the sibling tools, a horse logo (`assets/logo/drover.svg`), focused docs under `docs/`,
  and the `MIT OR Apache-2.0` licence files, `CONTRIBUTING.md`, `SECURITY.md` and this changelog.
- The issue sheet's stage stepper shows a `↻ ×N/M` pill on checks once an issue loops checks ↔ review, against the
  repo's `max_rounds` (#31).
- The Limits & Barn sheet renders stacked `5h` and `7d` quota bars with individual `% left`, linear pace ticks, and
  reset countdowns whenever an account reports multiple `windows`, while keeping the compact top strip on one line
  showing each provider's tightest (binding) window and falling back cleanly to a single bar when 0–1 windows are
  present (#64).

### Changed

- Enforce the strict Rust and TypeScript comment policy in source and tests.
  Document server identity and listener cancellation. See [API contracts](docs/public-contracts.md).

- Queue rows no longer carry inline `top` / `park` / `block` / `remove` buttons; tap a row for the issue sheet, whose
  action bar now has `block`, which opens and highlights the `blocked by` editor (#31).
- `[lanes]` rows replace redundant `drv-*` session names with a structured `<repo> · #<issue>` + truncated issue title
  header (or `<repo> · <job>` + `[job]` pill for scheduled jobs, falling back to `name` for non-drover lanes) and a
  structured role pill, while preserving the raw Shed session ID as a hover tooltip and inside the lane detail drawer
  (#73).

## [0.1.0]

The first standalone board, split out of drover and talking to it only through `/api/v1/*` and `/api/v1/stream`.

### Added

- The terminal board: `queue`, `events` and `lanes` tabs, issue and lane sheets, and owner ask cards with mockup
  images.
- Theme packs `farm`, `bush`, `garden` and `kitchen` (plus `terminal`) and 16 colour schemes.
- Scene mode: a full-screen animated view of every repo's lanes.
- Keyboard shortcuts, a PWA manifest and icons, and opt-in Web Push alerts.
- Queue tools: pause and resume, move to top, epic grouping and a dependency graph rail.
- Workflow stage stepper, per-gate gatekeeper and CI chips, and a host, heavy-slot and account strip.
- Auto-reload when a newer build is served.
- Releases: `drover-ui-dist.tar.gz` and `SHA256SUMS` on GitHub after a green `ci` on `main` and `staging`.
