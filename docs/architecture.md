# Architecture

The Rust workspace shares HTTP requests, the event stream, reducers and presentation rules across Leptos,
GPUI and SwiftUI. The browser fetches same-origin data from `/api/v1/`. The stream at `/api/v1/stream`
triggers a snapshot refresh. On failures the last snapshot stays visible with a retry action. Writes are
explicit, and old requests cannot silently replace the active sheet.

## Browser

- `crates/drover-web` mounts a Leptos CSR app in `dist/index.html`. Tab filters, appearance and notification
  preferences stay in the browser. The client treats API data as text and restricts navigation links.
- `scripts/build-web.sh` compiles for `wasm32-unknown-unknown`, generates `dist/drover_web.js` with
  wasm-bindgen, optimizes `dist/drover_web_bg.wasm` with Binaryen, then fingerprints the inputs and artifacts.
  See [Contributing](../CONTRIBUTING.md) for the toolchain.
- `dist/` stays in git: Drover serves it straight from a checkout, and the release job packs it on a runner without the
  WASM tools. `scripts/build-web.sh` rebuilds all of its generated files, and `scripts/build-web.sh --resolve` does that
  in a merge that conflicts only in them and has nothing else unstaged. It builds from a private copy of the staged
  source. Neither uses a Cargo target directory shared between checkouts. `.gitattributes` keeps conflict markers out
  of the generated files.
- Each feature has a folder in `crates/drover-web/src/web/`, with its browser test in `browser.mjs` beside the code.
  `state.rs` holds the shared app state, `parts.rs` the shared pieces of a row, `page.rs` the browser calls and `shell`
  the header and shortcuts. A new feature adds a folder, its `mod` line and, for a sheet, one entry in `sheets`.
- `dist/board.css` is the stylesheet. Its generated block and native colors come from `design/ui.json`.
  Shadows and corner sizes come from there too. [The shared look](../crates/drover-presentation/src/look.rs) decides
  when the floating tab bar shrinks.
- `dist/manifest.webmanifest` and PNG icons support [installation](pwa.md). Drover provides the service worker.
- `scripts/check-ui.mjs` checks asset integrity, module syntax, forbidden rendering paths and token parity.
  The [parity checklist](parity.md) covers behavior and screenshots.

## Native clients

| Path | What it is |
|---|---|
| `crates/drover-protocol` | Wire models, SSE parser, run binding and deterministic `BoardState` reducer. No transport dependencies, so every other crate can build on it early. |
| `crates/drover-presentation` | Formatting and view rules shared by Leptos, GPUI and SwiftUI. Builds in parallel with `drover-client`; import it directly, never through the client. |
| `crates/drover-client` | Pure-Rust typed HTTP/SSE client for `/api/v1/*`, reconnecting stream loop, and atomic offline `SnapshotCache`. Re-exports `drover-protocol`. Uses Apple `native-tls` on macOS/iOS and plain HTTP on Linux CI. |
| `crates/drover-desktop` | GPUI macOS app. One `DroverApp` entity owns the stream and outlives its window, so the main window and the menu bar popover share the same state. `src/model/menubar.rs` holds the badge, panel, command and toggle rules; `src/ui/menubar.rs` draws them. |
| `crates/drover-ffi` | Thin bridge exposing typed `DroverFfiClient` state, write actions, `SseDecoder`, and async `BoardListener` callbacks to Swift 6. UniFFI `0.33.0` carries the objects, callbacks, errors and bytes; everything else crosses as JSON through the calls in `src/calls.rs`. |
| `scripts/build-apple-ffi.sh` | Builds `DroverFFIRust.xcframework` and generates the `drover_ffi.swift` bindings and the `Codable` types and functions of `drover_ffi_wire.swift` via `uniffi-bindgen`. |
| `apple/DroverFFI` | Swift 6 package wrapping `DroverFFIRust.xcframework` and the generated Swift with Swift Testing smoke tests. |
| `apple/Sources/DroverUI` | Thin `@Observable` SwiftUI (Liquid Glass) iPhone, iPad, and macOS views over `DroverFFI` covering the board tabs and sheets (Queue + `done 24h`, Events + inline PR diffs, Lanes + live logs, Queue’s Jobs sheet with scheduled/ratchet job rows, metrics, run times, individual job execution, and Setup gaps, instant Ask cards, Limits & usage `5h`/`7d` meters, System, Light and Dark, Keychain credentials, and `UserNotifications`). |
| `apple/App/DroverWidgets` | iOS widget extension: Home and Lock Screen widgets and the fleet Live Activity. It draws the App Group snapshot Rust wrote and the still pets the app saved beside it, with the counters a push delivered, and never contacts the server. |
| `apple/App/Drover.xcodeproj` | Universal iPhone, iPad, and macOS app target, the iOS widget extension, plus `scripts/testflight.sh` and `.github/workflows/testflight.yml`. |

On iOS, `PushDelegate` hands Apple's tokens to `PushCoordinator`, which registers them through Rust after pairing,
on each reconnect and when a token changes. Drover sends the pushes. While the app is closed, a Live Activity keeps
updating its numbers, but its pets and the Home and Lock Screen widgets stay as the app last saved them. They always show
their age, in red after 30 minutes.

With push on, Drover alerts for asks that arrive while the app is off screen. The board records those quietly when it
returns, and announces new asks itself again once it has loaded.
