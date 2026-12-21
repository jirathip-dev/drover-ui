# Architecture

drover-ui is a static web board. It has no build step, no dependencies and no server of its own:
`drover serve --ui-dir <dir>/dist` hands the files out next to drover's API, and the browser runs them as shipped.

```
browser ──GET /, /app.js, /packs/…──▶ drover serve --ui-dir dist/   (static files from this repo)
        ──GET/POST /api/v1/*──────▶ drover API                    (status, queue, lanes, events, asks, …)
        ◀─SSE /api/v1/stream────── drover                         ("update" ⇒ the board refetches)
```

## Files

| Path | What it is |
|---|---|
| `dist/index.html` | The page shell: header, tabs, sheet, the default colour scheme inline. |
| `dist/app.js` | The board: state, rendering, sheets, shortcuts, API calls. |
| `dist/scene.js` | Scene mode, the full-screen animated view ([scene.md](scene.md)). |
| `dist/build.js` | Spots a newer served build and reloads the page ([releases.md](releases.md)). |
| `dist/push.js` | Opt-in Web Push alerts ([pwa.md](pwa.md)). |
| `dist/board.css` | The terminal board's stylesheet. |
| `dist/packs/<pack>/` | A theme pack: `theme.json`, `sprites.svg`, and an optional `scene.svg` and icons ([themes.md](themes.md)). |
| `dist/schemes/*.json` | Colour schemes: CSS custom properties applied to `:root`. |
| `dist/manifest.webmanifest`, `dist/icon-*.png` | The PWA manifest and app icons. |
| `web/src/` | The source copies of the four modules; each must be byte-identical to its `dist/` copy. |
| `web/legacy-ref/` | Reference modules from drover's earlier built-in UI, kept for animation parity. |
| `scripts/` | `check-ui.mjs` (syntax, sync, hygiene, assets) and `ui.test.mjs` (unit tests). |

## Zero-build ES modules

`index.html` loads `app.js` as `<script type="module">`, and `app.js` imports `scene.js`, `build.js` and `push.js`
by absolute path with a `?v=N` query to bust caches when a module changes. There is no bundler, transpiler or
package manifest: what is reviewed is what runs. Logic that tests need (`build.js`, `push.js`, the pure helpers in
`app.js`) takes its effects as arguments, so `node --test` drives it without a browser.

## Data flow

- On load and on each `update` event from `/api/v1/stream`, the board fetches what the open tab needs
  (`/api/v1/status`, `/queue`, `/lanes`, `/events`, `/issues`, `/stats`) and re-renders.
- Actions go back as `POST`s: answer an ask, pause or resume, move an issue to the top of a repo's queue, set
  blockers.
- Preferences (tab, pack, scheme, Scene mode, grouping) live in `localStorage` under `drover.*` keys.

## Guards

`scripts/check-ui.mjs` fails on: a syntax error; `dist/` and `web/src/` copies that differ; `eval`, `new Function`
or inline `on*=` handlers; an invalid colour scheme or sprite pack. Every API string rendered into HTML goes through
`esc(...)`.

## Native client workspace

Alongside `web/` and `dist/`, a Cargo workspace provides the shared native client core:

| Path | What it is |
|---|---|
| `crates/drover-client` | Pure-Rust typed HTTP/SSE client for `/api/v1/*`, deterministic `BoardState` reducer, reconnecting stream loop, and atomic offline `SnapshotCache`. Uses Apple `native-tls` on macOS/iOS and plain HTTP on Linux CI. |
| `crates/drover-ffi` | Thin UniFFI `0.33.0` bridge exposing typed `DroverFfiClient` state, write actions, `SseDecoder`, and async `BoardListener` callbacks to Swift 6. |
| `scripts/build-apple-ffi.sh` | Builds `DroverFFIRust.xcframework` and generates `drover_ffi.swift` bindings via `uniffi-bindgen`. |
| `apple/DroverFFI` | Swift 6 package wrapping `DroverFFIRust.xcframework` and `drover_ffi.swift` with Swift Testing smoke tests. |
| `apple/Sources/DroverUI` | Thin `@Observable` SwiftUI (Liquid Glass) iPhone, iPad, and macOS views over `DroverFFI` covering the board tabs and sheets (Queue + `done 24h`, Events + inline PR diffs, Lanes + live logs, Ops + scheduled/ratchet job rows, metrics, run times, individual job execution, and Setup gaps, instant Ask cards, Limits & Barn `5h`/`7d` meters, 16 colour schemes, Keychain credentials, and `UserNotifications`; animated SVG Scene mode remains Web-only). |
| `apple/App/Drover.xcodeproj` | Universal iPhone, iPad, and macOS app target plus `scripts/testflight.sh` and `.github/workflows/testflight.yml`. |

