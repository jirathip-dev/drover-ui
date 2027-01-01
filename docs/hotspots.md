# Hot files

Drover's weekly `hotspots` job lists files that many pull requests change. This page records what was decided about
them, so the next run starts from here. Split a file when unrelated work meets in it. Leave it when every change has the
same reason, such as adding one line to a list of modules.

## Week of 2026-12-21 (#178)

Checked at `e51d878`. Each merge that Drover recorded as a conflict was replayed to see which lines collided. "Held" means
that Drover kept a pull request waiting behind an earlier one that changes the same file.

### Split

| File | Why | Issue |
|---|---|---|
| `crates/drover-desktop/src/model/controller.rs`, `model/tests.rs` | State and tests of every desktop feature. Toasts conflicted with PR diffs, and the menu bar with a clean-up, only in shared import lists. | #212 |
| `apple/Sources/DroverUI/Model/BoardModel.swift`, `BoardModelTests.swift` | One class for every iOS feature. Changed by 14 of 40 merges since 24 December, and in all three pairs held on 25 December. | #213 |
| `scripts/ui.test.mjs` | Release and TestFlight tests share a file with tests of the web app's look, and have conflicted with each other. | #214 |

### Already split by #142

`scripts/parity.mjs`, `scripts/browser.mjs`, the adapter cases of `scripts/ui.test.mjs`, and `mod.rs`, `events.rs`,
`fleet_page.rs`, `ops.rs`, `queue.rs`, `sheets.rs` and `sheets/issue.rs` in `crates/drover-web/src/web/`. Each web feature
now has a folder, and each parity feature a file.

### Left as they are

| Files | Why |
|---|---|
| `lib.rs` of `drover-client`, `drover-ffi` and `drover-presentation`, `model/mod.rs` | Changes are mostly one `mod` or `pub use` line for each feature. A split would only move the list. |
| `drover-ffi/src/models.rs`, `presentation.rs` | One record for each type that crosses to Swift. #208 moved them from UniFFI to JSON and kept one list of fields for each. |
| `drover-client/src/client.rs`, `stream.rs`, `cache.rs`, `error.rs`, `drover-ffi/src/client.rs`, `drover-desktop/src/model/backend.rs` | No conflict and no held pull request after 23 December, although features kept changing them. |
| `drover-client/tests/main.rs`, `tests/mock.rs`, `drover-ffi/tests/roundtrip.rs` | All conflicts are from 20 and 21 December. New features already add test files of their own. |
| `drover-desktop/src/model/config.rs`, `fmt.rs`, `drover-protocol/src/icons.rs`, `icons_tests.rs` | One list each, of settings, exports or icons. #147 removed the second icon list, which had conflicted. |
| `drover-desktop/src/ui/` (`mod.rs`, `shell.rs`, `fleet.rs`, `pets.rs`, `events.rs`, `sheets.rs` and the other views), views in `apple/`, the other `drover-presentation` files | Already one file for each screen or part. Conflicts came from two changes to the same part, such as #149 and #150 on pets, or from workspace-wide changes. |
| `scripts/check-ui.mjs`, `scripts/mock-board.mjs`, `.gatekeeper/`, `.drover/rules.md` and the remaining files | Few changes, or changed only together with the whole workspace. |
