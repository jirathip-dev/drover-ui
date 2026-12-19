# drover-ui

Standalone UI repository for Drover — completely decoupled from Drover core (talks strictly to `/api/v1/*` and `/api/v1/stream`).

- `dist/` — Extracted `/play` web monitor with authentic SVG theme packs (`bush`, `garden`, `kitchen`, `farm`) and zero Blocks SDUI dependency. Served by `drover serve --ui-dir ~/Projects/drover-ui/dist`.
- `web/legacy-ref/` — Extracted reference modules (`scene.ts`, `theme.ts`, `board.css`, `ops.ts`, `timing.ts`) from `drover-archive` for animation parity and future GPUI port.
- Future Phase 2: `apps/desktop` (Rust + GPUI) and optional thin SwiftUI iOS client (Ardia pattern) talking to the exact same `/api/v1/*` + SSE API.
- Releases — `.github/workflows/release.yml` publishes `drover-ui-dist.tar.gz` + `SHA256SUMS` after green `ci` on `main` (`build-<sha7>`) and `staging` (`build-staging-<sha7>`, prerelease, pruned after 14 days). An open board reloads itself when a newer build is served (`dist/build.js`).
