# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

- Read a board on iPhone, iPad and the Apple Mac app in about half the time. The data now crosses from the shared core as
  JSON, which also makes a check of the whole workspace about a fifth faster (#208).
- Keep loading older events on a busy board, on Web, desktop and Apple. A live update that arrived during a load threw
  the page away or sent the list back to its start. A whole log that reached its limit also stays full after you look at
  another filter, so it no longer offers a load that cannot add anything. On Apple, going on past a full list now says
  where events are missing and offers the way back to the newest (#189).
- Show the whole diff in lane activity and issue text when it adds, deletes, renames, copies or changes the mode of a
  file, or changes a binary file, on Web, desktop and Apple. It was cut off after its first lines and the rest was drawn
  as prose. A sentence or a list right after the diff stays prose (#199).
- Show running checks on Lanes, on Web, desktop and Apple. A **Testing** section below Working has one row for each pull
  request whose check runs now, with its issue, title, number and how long it has run, so the page no longer looks idle
  while only checks run. A row opens the issue. It names the machine once Drover sends it. An issue that waits for a
  slot, is held or is parked stays on Queue only. While Drover checks part of a bundle again to find the failing pull
  request, only that part is listed. The number on the Lanes tab counts agents and checks together (#185).
- Show what an issue does in the Queue while no agent works on it, on Web, desktop and Apple. Drover's own pet stands in
  the empty place with a small badge: a clipboard while checks run, a clock while the issue waits, a pause while it is
  held and an amber mark when it needs you. A row says **Checking** again while its checks run. A queued issue still has
  no pet. Drover has the Sheepdog until you choose another pet for it in Settings > Pets (#171).
- Move the pin out of the top bar on iPhone and iPad. Settings has a switch instead, **Show fleet on Lock Screen**, which
  says what it does and stays on for a watch that was already pinned. When it cannot work, the reason stands under it,
  such as Live Activities being off in iOS Settings (#172).
- Build the TestFlight app with Xcode 27 on GitHub, so the iPhone swipes compile there (#166).
- Show which model version a lane uses, for every provider. When the model's id has no version, such as `opus`, the row
  shows the name that Drover sends, such as Opus 5.6. An id with a version stays as it is. Lane detail, and a tooltip on
  Web and Mac, give both, and the lane filter finds both. Nothing changes until Drover sends the name (#155).
- Make the Mac menu bar panel shorter. It has an amber card for each thing that needs you, then up to five lanes with
  their pet, title and stage icon, then quota as small bars that are grey unless low. Refresh is at the top, and a
  "..." menu holds Launch at login, Hide Dock icon when closed and Quit. The menu bar item shows a number only when
  something needs you, and is dimmed while offline. The panel no longer shows free disk or the backup state. A full
  disk shows as a card while it stops lanes. Tab, the arrow keys, Enter and Escape reach every control (#153).
- Choose a pet for each agent in Settings > Pets, on Web, desktop and Apple. Drover saves it, so every device follows.
  Add a pet from a link or a zip file, see it before you keep it, and remove an added pet after a question that names
  the agents that use it. A pet that Drover refuses shows Drover's own reason. Drover must fetch a link before the app
  can show it, so the pet is in Drover until you say no. The part is hidden when Drover has no pets call (#150).
- Show the agent's pet at the left of each Queue and Lanes row on Web, desktop and Apple. An unknown agent gets the
  default pet. A row with no agent yet shows none, and its title still lines up. The iPhone widgets and the Live
  Activity show still pets with the icon of their stage, one amber number for what needs you and the age of the data.
  They no longer show free disk. A widget opens the oldest question, or Fleet when there is none (#149).
- On iPhone and iPad, swipe a row that needs you to **Answer** it, or a row that has a pull request to open its **PR**.
  Answer only opens the question; a swipe never sends anything. VoiceOver lists the same actions, and they are also in
  the row's long-press menu and on its detail. Changing tab or choosing an option gives a light vibration, an accepted
  answer a success and a failed one an error. A new question is felt while the app is open, unless its repo is paused.
  Vibrations are at least 0.6 seconds apart, and the same error stays silent for 10 seconds (#152).
- Open on Fleet, a new first tab on Web, desktop and Apple. It shows one pet for each working lane, whose movement says
  if the lane is building, in review or waiting for you, then "All good" or "Needs a look" with a row for each thing.
  Pets keep still with Reduce Motion, in the background and on old data, which is never called good. The list and the
  pets come from Drover when it has them. Until then the app uses open asks and its own horse, sheepdog, drop and bunny.
  The number keys moved up by one: `1` is Fleet and `5` opens Jobs. On Fleet, `/` opens Queue and focuses its filter
  (#148).
- Show normal states as one coloured icon with the age below it on Queue, Lanes and Events, on Web, desktop and Apple.
  Words stay for checks that failed, for what needs you and for rare events, and an unknown state shows its own text.
  A job lane shows the Jobs icon and its job's name.
  Every event kind the server sends has an icon, and a push that the leak scan blocked shows as a failure.
  Every icon has a spoken label, and a tooltip on the web and the Mac. The actor and commit moved from the rows to
  event and issue detail. On iPhone, a merged row now opens its issue detail. Add a Fleet icon of four rounded
  squares to the shared set (#147).
- Use neutral greys in Light and Dark on Web, desktop and Apple, and give each stage its own colour: building blue,
  fixing pink, review purple, checking teal, merged green and failed red. Amber now only means something needs you.
  Rows sit in soft rounded cards, and the tab bar floats and shrinks while you scroll down (#146).
- Replace the logo with a slate horse on the iPhone, Mac, web and README, with a one-colour version in the menu bar. On
  iPhone and iPad, Settings has an app icon choice: Match iPhone (the default), Light or Dark. The Mac app on macOS 26
  and later and the browser tab icon follow the system, so they have no setting (#151).
- Group pull requests that share one check on Queue, on Web, desktop and Apple. They sit under one heading, for example
  `Bundle of 3 · checking on Boat · 12m`, and issue detail lists the others. A reviewed pull request that has to be
  checked alone says why on its row, with the full reason in issue detail. Both stay hidden until the server sends
  them (#140).
- Show the machine beside running work on Queue and Lanes, and `Runs on` in issue detail, on Web, desktop and Apple.
  Fleet status counts check slots for each machine, for example `checks Mini 2/3`. The repo picker and issue detail show
  which service hosts a repo. Machine labels and check counts stay hidden until the server sends them (#139).
- Show only active repos by default on every client. Active means not paused, or paused with a live lane. The repo
  picker offers Active repos, All repos or one repo for Queue, Lanes and Events, and a line says how many paused repos
  are hidden. Asks still cover every repo, and fleet actions say All repos when that is what they run on (#130).
- Load older events that match the Events filter on Web, desktop and Apple. Merges now asks the server for merges, and
  the other groups and search read further back until about a screenful matches. Older events load by themselves when a
  filter shows too few or you near the end of the list. A load that stops early says how far back it looked (#129).
- Offer the newest published desktop build in `Drover.app`'s updater. It could pick an older one because GitHub does not
  list same-day releases in publish order (#123).
- Give `Drover.app` a dark Dock and Finder icon that follows the system appearance on macOS 26 and later. Older macOS
  versions keep the light icon (#122).
- Show plain error text on Apple instead of the raw Swift `FfiError` value, and "Offline — unable to reach server" when
  the device has no network. Apple and desktop now retry a read once when its connection drops mid-reply (#121).
- Show a pull request diff's full totals on every client. Web, desktop and Apple now draw the first 800 lines, say how
  much is shown beside the totals and link to the full diff. Copy still takes all of it (#116).
- Toasts now dismiss themselves on every client: 4 seconds for confirmations, 7 for warnings and errors. A newer toast
  always gets its full time. A live refresh clears an earlier refresh or connection error. The web board has a dismiss
  button, and on Apple the button is larger and swiping up works too (#120).
- Add `v0.x.y` milestone releases beside `build-<sha7>`, with this changelog's section as the notes. The newest one is
  marked Latest. `Drover.app` keeps updating itself from `build-<sha7>` releases and ignores `v*` ones.
- Add iOS push alerts while the app is closed, Home and Lock Screen widgets, and a Live Activity you can pin from the
  board. Settings shows alerts as on only after iOS, Apple and the server have all accepted the device (#113).
- Add a macOS menu bar item to `Drover.app` with a badge for offline, health alerts and open asks. Its popover shows
  fleet counts, quota left, open asks and active lanes, and can launch Drover at login or hide the Dock icon.
  Closing the main window now keeps Drover running in the menu bar. Quit from the popover or the Dock.
- Connect dependencies alongside the displayed Queue rows. Simplify filters, bring Jobs into
  Queue and put capacity details under Live. Use matching phase cues across Web, GPUI and iOS.
- Surface requests, blockers and checks before the formatted issue description. Render nested
  Markdown in details and protect unsaved edits when dismissing a sheet.
- Keep desktop details loading, and Backlog closable, while another sheet is open on top. Allow a server
  connection attempt to be cancelled on Apple. Keep whole bare links, including paired `_`, `*` and `~`, and
  separate headings inside list items.
- Stop the desktop app closing on blank code lines and empty table cells. Closing an issue opened from Jobs, Setup or
  a lane returns to that sheet, and switching the Backlog repo keeps View options underneath.
- Keep a desktop lane sheet bound to its run while its issue is open on top. Filtering to a repo from an issue closes
  every open sheet, and asks before dropping unsaved edits.
- Show errors and results inside the open sheet on Apple and desktop, so a failed answer in Needs you or a fleet
  action in Jobs is visible. Text that starts with inline triple backticks no longer hides later lane commands.

- Move the browser board to Leptos with a shared Rust client. Keep the tab or repo name in the header,
  distinguish current dependencies from past holds, and show formatted lane Activity alongside Raw output.

- Refresh Light and Dark appearance, navigation and app icons.

### Added

- A README in the style of the sibling tools, a horse logo, focused docs under `docs/`,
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
