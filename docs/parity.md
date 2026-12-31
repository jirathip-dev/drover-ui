# Client parity

Drover web, GPUI and the Apple apps use the same typed snapshot. Change user-visible rules in
`crates/drover-presentation/src` before editing a renderer. The web client reads Rust
directly. The Apple app reads the same rows, dependency edges, PRs and parsed activity through
`drover-ffi`. Use `design/board.json`, `design/bundles.json` and `design/output.txt` for reviews. These
files contain only synthetic identifiers. `design/event-kinds.json` lists every event kind the server sends. Add a new
kind there and give it an icon in `crates/drover-presentation/src/signal.rs`. Collect kinds from every event write in
Drover's `staging` source, not from recent live events: `append_event` calls and their wrappers, named constants, and
the `(kind, data)` pairs passed to `queue_save_drive_*`. Kinds built from a name, such as `job-<name>`, use their prefix.

## Checks for each change

1. Run `node scripts/design.mjs --write` after changing `design/ui.json`. It synchronizes the
   CSS, GPUI and Apple light and dark colours. System follows the device by default.
2. Rebuild the checked-in release with `scripts/build-web.sh` after a client or web change.
3. Run `node scripts/check-ui.mjs` and `node --test scripts/ui.test.mjs`. The adapter checks
   cover shared entry points, syntax roles, spacing, motion and header branding. Negative tests
   deliberately disconnect an adapter. `scripts/parity/` has one file per feature with both. Contrast is checked for every ink on the page, cards, fields and code.
4. Run `cargo nextest run --locked --workspace` and `./.gatekeeper/run check`.
   The UI gate runs the shared client parity cases, Node tests and the WASM lint. It also checks
   the bundle fingerprint. Rebuild Apple bindings via `scripts/build-apple-ffi.sh` and run
   `(cd apple && swift test)` when the Apple or Rust interface changes.
5. Run the built application with a local Playwright installation. Set `PLAYWRIGHT_CORE` to
   the installed package path if needed and set `CAPTURES` to a private directory for screenshots.
   Run `node scripts/browser.mjs chromium 1280`, `node scripts/browser.mjs chromium 360`,
   `node scripts/browser.mjs chromium 320` and
   `node scripts/browser.mjs webkit 390`. The browser driver intercepts the API and the event
   stream. Never direct these mutation tests at a live server. `scripts/browser/tour.mjs` walks every screen, and each
   `browser.mjs` in `crates/drover-web/src/web/` adds the parts of its feature. A part's name as the last argument runs
   only that part.

## Layout review

Save private Light and Dark captures for each renderer at the commit being reviewed. Include
the fixture, viewport, native OS, and any missing evidence. Shared cases verify behavior and
token use. The captures need visual review for layout, clipping, text, and tap targets.

- Verify the floating tab bar at every width, one Live indicator and a readable title for the selected view. The bar
  shrinks while scrolling down and grows back when scrolling up, and the last row scrolls clear of it. Keep native
  iOS glass. Check Reduce Motion.
- Check that amber only marks what needs you, and that each stage keeps its own colour in Light and Dark.
- Check Fleet with 0, 1, 8 and 30 working lanes, and with one and many things that need you. Each pet shows the same
  state on every client. Check that pets keep still with Reduce Motion, on a hidden tab, in the background and on old
  data, and that old data never says "All good". Repeat with a server without `needs-you` and `pets`, and with a pet
  picture that is missing. Dark pets need their light edge in Dark.
- Check Queue and Lanes rows with an agent, with an agent nobody knows and with none yet. Titles line up, and a list of
  200 rows scrolls smoothly because each picture is decoded once.
- Check a Queue row for each badge of Drover's pet: checks running, waiting, held and needing you. Checks running moves
  slowly, waiting and held are pale and still, and a held pet has its eyes closed. A queued row has no pet. Repeat with
  the Sheepdog, with one pet for Drover and every agent, with large text, and on a server without `pets`.
- Check the Mac menu bar panel with 0, 1 and 20 lanes, several questions, low quota, and stale and offline data. Nothing
  in it moves. The menu bar number matches Fleet's list and is absent when nothing needs you. Reach every control with
  the keyboard.
- Check each widget size and the Live Activity in Light, Dark and tinted, with something that needs you, with nothing,
  and with data from hours ago. Pets are still, the amber number matches Fleet, and old data shows its age.
- Check Settings > Show fleet on Lock Screen on iPhone: on, off, after a restart, after the activity was removed from the
  Lock Screen, and with Live Activities off in iOS Settings, where the reason stands under the switch.
- Check Settings > Pets on every client: choose a pet for each agent and for Drover, add one by link and by file, refuse both, and remove
  one that an agent uses. A file is shown before anything is sent. A link that is not kept is removed again, also when the
  screen closes without an answer. Check Drover's reason for a refused link and file, a connection lost while adding, and
  that the part is hidden on a server without `pets`. Use only the four pets of this repository in fixtures and captures.
- Check totals under Live, rolling merge windows, searchable active, idle and paused repos, global asks
  outside the current filter, PR holds, graph focus and epic grouping separately. Historical
  prerequisites must not be shown as active blockers. Check both untracked and draft PRs.
- Check that a fresh start shows Active repos, that All repos and one paused repo can be chosen, and that Queue, Lanes
  and Events agree. The hidden line counts paused repos and Show all reveals them. Asks still cover hidden repos, and a
  fleet action started from Active repos says All repos.
- Check automatic single-repo Graph, manual overrides, filtering and rails through section headers.
  Check dense graphs where a rail would cross another. Overflow endpoints remain selectable.
  Check two-line Queue rows and short blocker lists. Verify per-phase motion on fresh work in Queue
  and Lanes and static icons for backlog and merged items.
- On Apple, open Remove from queue on one row and let another row leave the list. The dialog must stay with its own issue.
- Check the issue sheet, blockers, diff, backlog, Spike, create, ask, image and confirmation states.
  Confirm that outside click, Escape and native swipe affect just the top layer. Protect edits and
  in-flight requests. Check that returning restores the previous filter and selection.
  Linking an existing PR requires confirmation and must not take an issue from an active lane.
- On iPhone and iPad, swipe rows on Fleet, Queue, Lanes and Events. A row that needs you offers Answer, a row with a pull request
  offers PR, and any other row does not move. A full swipe runs nothing, and Answer only opens the question. VoiceOver
  lists the same actions. From iOS 27 the system draws the swipe; iOS 26 uses `SnapRow`. Web and Mac have no swipes.
- Feel vibrations on a real iPhone, because the simulator has none: a tab change, an answer option, an accepted and a
  refused answer, and a new question while the app is open. The same error twice within 10 seconds is felt once.
- Check that a toast leaves by itself, that its dismiss button works on the board and inside a sheet, and that swiping
  up dismisses it on Apple.
- Check event groups, search, paging, detail, raw payload, PR diff, failed and empty states.
  Merges fills without a tap, a running load never reads as "No matching events", and a load that stops at the page
  limit says how far back it looked. All has no missing events after another filter loaded older ones.
  Active repos fills the list from the repos it shows, not from hidden ones.
  A PR diff over the shared line limit shows whole-diff totals, how much is drawn and a link to the rest beside them.
  The end of a long line stays reachable on a phone and in the smallest desktop window.
- Check that Queue, Lanes and Events rows show one state icon on the right with the age below it, also with a long title
  at 360 px and with large text. Words stay only for what failed, what needs you and rare events. Each icon has a spoken
  label, and a tooltip on the web and the Mac. The actor and commit are on event and issue detail.
- Compare references, phase, age and PR on Lanes, and role, state, provider, account, model, effort, CPU, memory and throughput in detail.
  Check activity, raw text, copy, line count, manual refresh, graceful stop and kill confirmation.
  Scroll back in a busy transcript and verify that a pending refresh preserves the reading position.
  Only fresh running work and actual checks can move.
- Check a lane whose model id has no version, with and without `model_name`, and one whose id has a version. Detail and the
  tooltip give both texts, and the filter finds both. Repeat with a very long id and name at 360 px and with large text.
- Check a running row on this host, one on a cloud machine with an unfamiliar name, and one without machine data.
  Idle work names no machine. Compare the slot counts in Fleet status, and the repo host in the picker and issue detail.
  Repeat with a long machine name on a phone and with large text.
- Check a bundle and a PR left out of one with `design/bundles.json`. Members sit together under one heading, where the
  first member would be, and their rows do not repeat its status. Search for one member and check that the heading keeps
  the full size and says how many are shown. Repeat with Queued only, Group by epic and Graph.
  The note `Checks alone` stays readable on a phone. Issue detail lists the other PRs or gives the full reason.
  A screen reader hears the heading in full words, and the note as part of its row.
  The apps say bundle, never batch, except in text the server wrote. An older server shows neither.
- Check Lanes with five running checks and one agent, with checks only, and with none. Testing sits below Working with its
  count, checks alone never show "No matching lanes", and the section is absent without a running check. Issues that wait
  for a slot, are held or are parked are not in it. Repeat with and without `check.runs_on`. A row opens the issue.
  The number on the Lanes tab counts agents and checks, also in the small tab bar, and is absent at 0. While two of four
  PRs of a bundle are checked again, only those two are listed and counted.
  `node scripts/browser.mjs webkit 390 testing` runs only this part.
- Check Jobs from Queue, the selected repo first, scope of fleet actions, job details and return.
  Check setup, limits, settings, server connection, stale and error recovery.
  On iPhone, change App icon in Settings, restart, and check that the choice and the Home Screen icon stay.
  Apple uses its own server and notification controls. Browser push and install behavior depend
  on browser support. Keep login material and real fleet contents out of captures and commits.
