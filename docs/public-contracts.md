# Public API contracts

## Server identity and listeners

- Scope an offline snapshot to the normalized server URL and credential
  identity. Switching either must keep the previous server's data out of
  the new session. Persist only the digest used for matching.
- Require a matching origin before using a token supplied through the
  environment. A saved server preference can outlive the process that
  supplied the token.
- Use the server's offered answer choices when interpreting a board action.
  Keep the displayed order when sending a one-based choice.
- Closing a Swift listener must return without waiting on an active callback.
  The callback can be waiting for the same thread that cancelled it.

## [`crates/drover-client/src/cache.rs`](../crates/drover-client/src/cache.rs)

**`CacheScope`**

Identity scope for offline snapshots: normalized server URL plus a non-reversible credential digest.

The plaintext bearer token is never retained here or written to disk. Changing either the server URL
or the bearer token (including authenticated <-> unauthenticated transitions) produces a distinct scope.

## [`crates/drover-client/src/client.rs`](../crates/drover-client/src/client.rs)

**`set_bearer_token`**

Replaces the bearer token used on subsequent HTTP and SSE requests.

When the token changes, invalidates in-flight board refreshes and notifies active `crate::BoardStore::watch`
streams so connections authenticated under the previous token stop immediately.

**`fetch_board_snapshot`**

Fetches a full `BoardSnapshot` concurrently across Drover's core read endpoints.

Matches the Web UI's `refresh()` behavior: `/setup` and `/jobs` never fail the rest of the board
refresh. `404`/`405`/`501` degrades softly to `None` with no error, while transient failures
(`5xx`, timeout, network) record `setup_error`/`jobs_error` so `crate::BoardState::reduce`
preserves any previously loaded `setup`/`jobs` while still updating status, queue, lanes, asks,
and events. `/needs-you` and `/pets` follow the same rule.

**`pet_sheet`**

Reads a pet picture from the path that the server gave in `GET /api/v1/pets`. Only `/api/v1/pets/<id>/sheet`, with an
optional query, is fetched, so a server cannot send the client to another address. A picture over 16 MiB is refused.

**`add_pet`**

Drover adds a pet with the same call that fetches or checks it, and has no call to look at one first. So a link is in
Drover before the app can show it, and a client that does not keep it must call `remove_pet`. When the connection is lost,
Drover may still have added the pet, and the error says so. For a file whose id is known and was not in `known`, the pet
list is read once more, and a pet with that id counts as added.

## [`crates/drover-client/src/http_native.rs`](../crates/drover-client/src/http_native.rs)

A `GET` whose connection drops before or during the reply is sent once more on a new connection. Timeouts, refused
connections and every other method are not retried.

## [`crates/drover-client/src/push.rs`](../crates/drover-client/src/push.rs)

**`push_status`**

Push reads as on only when the owner wants it, iOS allows it, Apple issued a token, and the server answered
`registered: true` with `enabled: true`. A server without the endpoint, one with iOS push turned off, or a failed
request each give their own note.

**`DeepLink`**

`drover://asks/<id>`, `drover://status` and `drover://lanes` are the only links the app opens. An ask id must be a
plain path segment.

**`PushAlert`**

Only `kind`, `ask_id` and `url` are read from a notification, and only the link survives parsing. A payload whose
link and `ask_id` name different asks is refused. `shown_in_app` is set only for a question that links to
its ask, because the ask id proves the open board raises the same one. A rate-limit alert names no account, so the app
cannot match it to a board alert and always shows it, even if the board then alerts too.

## [`crates/drover-client/src/glance.rs`](../crates/drover-client/src/glance.rs)

**`FleetSnapshot`**

The file widgets read from the App Group. It holds numbers, pets with the icon of their stage, and a `drover://` link;
repo names, issue titles and questions never enter it. Writes replace the file atomically and are serialized within the
process.

- A cached board never replaces a newer file. An unchanged board rewrites the file at most once a minute.
- `needs` is the one amber number: the open questions that are not quiet, plus what else the Fleet screen lists. A
  question is quiet only when its repo is paused or a listed mirror item covers it. One that `/needs-you` could not
  tell us about still counts and keeps its link.
- A push says how many questions are open, not which ones closed. `pushed` takes the closed ones as the quiet ones
  first, so `needs` can stay too high until the next board but does not hide a waiting question. One limit remains:
  with the app closed nothing saves the pushes in between, so when a quiet question closes and a new one opens the
  total looks unchanged and the new question is not counted until the next board.
- `lanes` holds at most `FLEET_PETS` lanes, the ones that need you first. A push brings newer numbers but no lanes
  and no needs other than questions. `keeps_board` says whether any of those are shown. `shown_at` then gives the older
  of the two times, and the widget and the Live Activity show their age from it.
- `keep_picture` keeps one small still picture for each pet and stage in `pets/` beside the file. It refuses a picture
  over `FLEET_PICTURE_BYTES` and drops the ones no saved lane uses. A widget never opens a whole pet picture.
- `alerts` counts recovering and rate-limited repos, or the count a push delivered in the last 15 minutes if higher.

## [`crates/drover-client/src/error.rs`](../crates/drover-client/src/error.rs)

- `ClientError::Http` — The Drover server answered with a non-2xx HTTP status.

- `ClientError::Http::status` — HTTP status code (e.g. `400`, `404`, `502`).

- `ClientError::Http::message` — Server-supplied error message, if any.

- `ClientError::Network` — The request failed at the transport layer (DNS, refused, timeout, TLS).

- `ClientError::Network::message` — Human-readable transport error description. A reply cut off mid-body also names
  its root cause.

- `ClientError::Network::offline` — `true` when the OS reported no local network connectivity. The error then displays
  as "Offline — unable to reach server" and `message` keeps the detail.

- `ClientError::Decode` — A `2xx` response body failed JSON decoding or exceeded the safety cap.

- `ClientError::Decode::message` — Decode failure description.

- `ClientError::BadUrl` — The configured server URL or an interpolated path segment was invalid.

- `ClientError::BadUrl::url` — The rejected URL or path.

- `ClientError::Local` — The request could not be built locally (e.g. invalid header value).

- `ClientError::Local::message` — Local failure description.

- `ClientError::Cache` — Reading, writing, or parsing the offline snapshot cache failed.

- `ClientError::Cache::message` — Cache failure description.

## [`crates/drover-protocol/src/models.rs`](../crates/drover-protocol/src/models.rs)

- `IssueStage::Unknown` — Forward-compatible fallback for stages introduced by newer Drover servers.

- `Place::Unknown` — Forward-compatible fallback for a machine that is neither `host` nor `cloud`. Its name shows
  without an icon.

- `StatusSnapshot::queue_items` keeps only issues with a running check, a `batch` or a `checks_alone` reason. The full
  queue comes from `GET /api/v1/queue`.

- `Batch::state` — `waiting`, `checking` or `landing`. Any other value shows as the server wrote it.

- `ChecksAlone::code` — `conflict`, `law`, `ci_edit`, `ratchet`, `failed_check` or `error`. Any other value shows as
  text. `failed_check` covers a failed own check and a PR that broke a bundle. `reason` is the full sentence for issue
  detail.

## [`crates/drover-presentation/src/lib.rs`](../crates/drover-presentation/src/lib.rs)

**`approval_choice`**

`Approve` and `Park` send the 1-based index of the first server option matching the verb, otherwise the
fallback label (`Approve and continue`, `Park issue`). `Revise` returns `None` for blank feedback, otherwise
`{matched option or label}: {trimmed feedback}`.

**`resolve_ask_text_reply`**

Approval asks need non-empty revision feedback and format it through `approval_choice`. Other asks send
the trimmed reply, or nothing when it is blank.

## [`crates/drover-presentation/src/rails.rs`](../crates/drover-presentation/src/rails.rs)

**`arrange`**

Every client groups the queue with it. Rows arrive with work in progress first. A bundle keeps all its visible rows
together where the first one would be, even when they come from both sections. It sits inside an epic only when every
row it shows belongs to that epic, so folding an epic never hides another epic's work.

## [`crates/drover-presentation/src/toast.rs`](../crates/drover-presentation/src/toast.rs)

**`ToastSlot`**

Every client shows one toast. Warnings and errors stay 7 seconds, everything else 4. A timer carries the id of the
toast it was started for, so it can never dismiss a newer one, even with the same text.

**`ToastCause`**

`BoardRead` marks a failed refresh, stream, setup scan or older-events page. The next board that is live, fresh and
error-free clears it. `Notice` covers everything else, including a failed action: a recovered connection does not
carry the action out, so its message stays for its full time.

## [`crates/drover-presentation/src/events.rs`](../crates/drover-presentation/src/events.rs)

**`EventLoad`**

One load of older events, without the network calls, so every client pages the same way. The Apple app drives it through
`EventLoader`.

- All, Merges and raw kinds are exact: the server filters them, so one page is one load. Other groups and any search text
  can gain kinds later, so they read unfiltered pages of 100 up to 500 events and keep the matches.
- The server cannot leave repos out. While Active repos hides a paused one, every group reads pages that way, hidden rows
  do not count towards the screenful, and a repo joining or leaving the hidden ones starts a new `EventScope`.
- A load ends at about a screenful of matches (`More`), at an empty page (`History`) or after `PAGES_PER_LOAD` pages
  (`PageLimit`). `PageLimit` means older events may still match.
- `cursor()` is the oldest event read, matching or not. It belongs to that `EventScope` only. Moving the whole log's
  cursor from a filtered load would leave holes in All.
- A server that ignores `before_seq` gets one page of 500 without it, and that ends the load.

**`EventsEnd::loads_by_itself`**

Only `More` loads without a tap. The page limit, an error and the end of history wait for the reader.

## Model of a lane

`fleet::model_field` picks the text for every provider. An id with a digit is shown as it is. Otherwise the server's
`model_name` is shown, or the id when there is none. A lane without an id shows no model, also when it has a name.
`LaneField::full` holds both texts when they differ, for lane detail, tooltips and the filter. No client may name a
provider or a model, or build a name from an id.

## [`crates/drover-presentation/src/machines.rs`](../crates/drover-presentation/src/machines.rs)

**`Badge`**

A machine or repository host. The icon of a machine follows `place`, never the name, and no code names a cloud provider.
A machine shows only while its lane or check runs. A server that omits `runs_on`, `check` or `check_slots` hides the
label or count, and no client guesses a name.

**`queue_machine`**

A running check wins over the issue's lane. Both are read from the queue and lane lists first, then from the status
feed, because Drover adds `check` and `runs_on` to `GET /api/v1/status`.

## [`crates/drover-presentation/src/testing.rs`](../crates/drover-presentation/src/testing.rs)

**`rows`**

The Testing section of Lanes. An issue is listed when its stage is `checking` and `waiting` says `checks running`, also
with the note of a bundle after it. Any other `waiting` text, such as a busy slot or a hold, keeps it out. Without that
text, a `check` or a check slot held for the issue counts. Open dependencies do not hide a check that runs.

Drover writes `checks running on 2 of 4 PRs …` on every member of a batch while it checks the first two again. Only the
first members of `Batch::members`, up to that count, are listed. When the server sends no members, only an issue with its
own `check` or check slot is.

**`TestRow::since`**

`check.since`, else `updated_at`. `machine` comes from `check.runs_on` only, never from the issue's lane.

**`lanes_count`**

Live agents and running checks of the whole fleet, whatever the repo filter shows. Every client puts it on the Lanes tab
and shows no number at 0.

## [`crates/drover-presentation/src/overview.rs`](../crates/drover-presentation/src/overview.rs)

**`Overview`**

The Fleet screen. `items` comes from `GET /api/v1/needs-you`. A server without it gives `None`, and then open asks of
repos that are not paused take its place. A lane that waits for approval is always an item. At most 24 cells show. When
there are more lanes, 23 pets show and `more` counts the rest, and lanes that need you keep their pets.

**`Overview::headline`**

"All good" needs a live board, no items and no source that could not be read. Old data says "Out of date" or "Offline"
with the time of the last update.

## [`crates/drover-presentation/src/pets.rs`](../crates/drover-presentation/src/pets.rs)

A picture has cells of 192 by 208 pixels, 8 to a row, in 9 or 11 rows. Row 6 is waiting, row 7 is working and row 8 is
reviewing. Clients draw the cells as they are in the file. A picture of another size, or one that cannot be loaded, is
replaced by the app's own pet with the same name, or by the horse. The app tries it again after the board comes back.

`drover` is the pet kept under the name `drover`. Without a choice, after that pet was removed and on a server without
pets it is the sheepdog of the app, never the server's `default`.

`NAP` is column 4 of row 0, where a pet has its eyes closed. `Stance::shown` gives the first frame for a picture that
leaves the cell empty.

`Stance` measures one cell, so that every pet is equally tall and stands on the same ground line. A pet that is `dark`
gets a light edge on a dark page.

## [`crates/drover-presentation/src/row_pets.rs`](../crates/drover-presentation/src/row_pets.rs)

The pet at the left of a Queue or Lanes row. It comes from the agent of the lane, so an agent that nobody chose a pet
for gets the default one. Clients keep the space of a missing pet, so that titles line up. Row 0 is a lane that rests and
row 5 is one that failed.

**`Mark`**

When no live lane of an issue has an agent, Drover's own pet takes the place and `mark` is its badge. `Checking` needs
checks that run now, not only the stage. `Held` is a parked, blocked, draft or paused issue, or one whose wait says that
it is held or stopped. Every other issue in progress is `Waiting`. `NeedsYou` wins over all of them. A queued issue has no
pet unless it needs you. The pet of an agent never has a mark, so rows stay clear when all pets are the same.

## [`crates/drover-presentation/src/pet_file.rs`](../crates/drover-presentation/src/pet_file.rs)

Reads the zip that Drover takes: `pet.json` and one PNG or WebP picture, up to 16 MiB. It only shows the pet. `None` is not
a refusal: the client sends the file, and Drover gives its own reason.

## [`crates/drover-presentation/src/pet_settings.rs`](../crates/drover-presentation/src/pet_settings.rs)

`PetSettings` lists Claude, Codex, Antigravity and Drover itself, then any other agent Drover names. Pets that come with Drover are first
and cannot be removed. `removal` gives the question to ask, and names the agents that go back to their default pet.

## [`crates/drover-presentation/src/fleet.rs`](../crates/drover-presentation/src/fleet.rs)

**`Dependencies`**

The wire `blocked_by` is dependency history. Only active prerequisites or ones the scheduler names are
blockers. Absence from the active queue alone does not prove a merge.

**`Edge`**

Edges are scoped by repository: the same issue number in two repos never shares a node.

## Shared board presentation

- [Queue and lane state](../crates/drover-presentation/src/work.rs) supplies phase icons,
  colours, motion and the highest-priority reason. Gate elapsed time requires a matching start
  for the current head. Clients also suppress animation on stale data and for Reduce Motion.
  Drover sends a job lane with `issue: 0` and the job's name as its role. A lane without an issue is also a job lane
  when a job names it as `active_lane` or its name starts with `drv-<repo>-job-`.
- [Rails](../crates/drover-presentation/src/rails.rs) consumes the ordered visible keys
  and active edges. Hidden endpoints have no connection. Non-issue rows reserve their place
  for lines that cross sections. The Apple bridge exposes the same layout through `queueRails`.
- [Markdown](../crates/drover-presentation/src/transcript/markdown.rs) produces typed
  blocks and styled text for the renderers. HTML is inert, images stay links, and only safe
  web destinations are actionable. Literal output, patch and JSON views preserve source text.

## [`crates/drover-protocol/src/sse.rs`](../crates/drover-protocol/src/sse.rs)

- `SseEvent::Update` — Drover's standard `event: update` notification (`data: init` or `data: tick`).

- `SseEvent::Update::reason` — Frame payload (`"init"`, `"tick"`, or custom update reason).

- `SseEvent::Update::id` — Optional `id:` carried by the stream.

- `SseEvent::Other` — Any other named event emitted by current or future Drover builds.

- `SseEvent::Other::event` — Event name (defaults to `"message"` per SSE spec).

- `SseEvent::Other::data` — Joined `data:` lines.

- `SseEvent::Other::id` — Optional `id:` carried by the stream.

## [`crates/drover-protocol/src/state.rs`](../crates/drover-protocol/src/state.rs)

- `ReducerAction::CacheLoaded` — Hydrates initial state from the offline snapshot cache. Marks `BoardState::stale` true.

- `ReducerAction::SnapshotReceived` — Applies a freshly fetched server snapshot. Clears `stale`, `refresh_needed`, and `last_error`.

- `ReducerAction::EventsPageLoaded` — Appends an older page of events (e.g. `before_seq` pagination) merged and deduplicated by `seq` desc.

- `ReducerAction::ConnectionChanged` — Updates the SSE connection state.

- `ReducerAction::SseEventReceived` — Processes an incoming SSE event from `/api/v1/stream`.

- `ReducerAction::AskAnswered` — Optimistically reflects an answered ask before the next snapshot lands.

- `ReducerAction::RepoPauseUpdated` — Optimistically reflects a repo pause/resume mutation.

- `ReducerAction::QueueItemRemoved` — Optimistically removes a deleted queue item.

- `ReducerAction::QueueItemParked` — Optimistically updates a queue item's parked state.

- `ReducerAction::QueueReordered` — Optimistically reorders a repo's queue entries.

- `ReducerAction::ErrorOccurred` — Records the most recent client error without dropping the cached snapshot.

- `ReducerAction::ErrorCleared` — Clears any recorded `BoardState::last_error`.

**`apply_older_events_page`**

Merges an explicitly paginated older events page, expanding `Self::max_events` up to `max_ceiling` when
needed so `[load older]` still works once the live cap (`2_000`) is full.

Live-only sessions keep `Self::max_events` unchanged. Subsequent `ReducerAction::SnapshotReceived` calls
retain the expanded cap so the user's loaded history is not immediately truncated away.
Passing `max_ceiling == 0` disables ceiling clamping during pagination.

## [`crates/drover-client/src/stream.rs`](../crates/drover-client/src/stream.rs)

**`StreamCallbacks`**

Sink receiving lifecycle callbacks from `BoardStore::watch`, `BoardStore::refresh`, or `BoardStore::update`.

`on_state` and `on_connection` are invoked after releasing the shared `BoardState` mutex, serialized
by a per-state reduction sequence so concurrent refreshes and mutations always deliver snapshots in
exact reduction order while callbacks remain free to read `BoardState` or hop threads without deadlocking.

- `StreamCallbacks::on_state` — Called whenever the reduced `BoardState` changes.

- `StreamCallbacks::on_connection` — Called only when `ConnectionState` transitions to a new value.

- `StreamCallbacks::on_event` — Called for every decoded SSE event on `/api/v1/stream`.

- `StreamCallbacks::on_end` — Called once if the stream terminates permanently (`401`, `403`, `404`, `BadUrl`, `Local`).

**`BoardStore::watch`**

Drives `/api/v1/stream` with reconnects, feeding `BoardState`, refreshing snapshots on `update` and reconnect,
and updating the store's optional `SnapshotCache`. `WatchOptions` are resolved again on each live refresh.

Stops immediately without emitting further callbacks or mutating state if `DroverClient::set_bearer_token`
rotates credentials while the stream is active.

If `options()` changes (for example `done_hours` or `events_limit`) while a snapshot HTTP request is in flight,
the stale snapshot is discarded so older options cannot overwrite a newer user selection.

**`BoardStore::refresh`**

Refreshes the full board snapshot from HTTP, reduces it into the store's state, persists to its cache, and notifies listeners.

Shares `DroverClient::next_refresh_seq` with manual refreshes so delayed responses never overwrite newer data.

## [`crates/drover-ffi/src/calls.rs`](../crates/drover-ffi/src/calls.rs)

UniFFI writes about 60 million rustc instructions of glue for each type and each function it exports, and every check of
the workspace waits for them (#208). So a new function goes in the `shared_calls!` or `client_calls!` list, and Swift gets
it under the same name with the same types. Swift sends the arguments as a JSON array, in the order of the list.

Keep a function on `#[uniffi::export]` only when JSON cannot carry it well:

- It takes or gives an object, a callback or an `FfiError`.
- It takes or gives bytes, such as a picture.
- A list calls it for each event, such as `event_has_text`. It then takes plain values, not a record.

A type that such a function needs goes in `boundary!` and in `uniffi.toml`.

## [`crates/drover-ffi/src/wire.rs`](../crates/drover-ffi/src/wire.rs)

- `Wire` — A record is a JSON array of its fields in the order of the declaration, without names. That makes a board read
  about twice as fast in Swift as UniFFI's own records. A case is its name, and an enum with values in any case is an array
  of the name and the values. Both sides come from the same build, so nothing may save this JSON or send it elsewhere.

- A finite number comes back with the same bits. `serde_json` needs `float_roundtrip` for that, and an `f32` is read from
  its digits, because rounding to `f64` first can give its neighbour.

- `| value` after a field's type — The default that the Swift initializer gives the field.

## [`crates/drover-ffi/src/client.rs`](../crates/drover-ffi/src/client.rs)

**`refresh`**

Fetches a full board snapshot, applies it to the state reducer, updates the offline cache, and returns the state.

Out-of-order responses from older overlapping refreshes (manual or SSE-triggered) do not overwrite newer
reduced state or cache. Sequence checks, state reduction, and cache persistence are serialized under the state mutex.

## [`crates/drover-ffi/src/error.rs`](../crates/drover-ffi/src/error.rs)

- `FfiError::Http` — Drover returned a non-2xx HTTP status.

- `FfiError::Network` — Transport failure (timeout, refused, DNS, TLS).

- `FfiError::Decode` — Response failed JSON decoding or exceeded the body cap.

- `FfiError::BadUrl` — Server URL or interpolated path segment was invalid.

- `FfiError::Local` — Local request/runtime failure that will not succeed on retry.

- `FfiError::Cache` — Offline snapshot cache read/write failure.

- `ffi_error_text` — The `ClientError` display text. DroverUI uses it as `FfiError.errorDescription`, so
  `localizedDescription` is safe to show.

## [`crates/drover-ffi/src/models.rs`](../crates/drover-ffi/src/models.rs)

- `FfiConnectionState` — Live SSE connection state.

- `FfiIssueStage` — Lifecycle stage of a queued Drover issue.

- `FfiHealth` — Response from `GET /api/v1/health`.

- `FfiQueueEntry` — One queued issue returned by `GET /api/v1/queue`.

- `FfiRecentDone` — One recently merged issue (within `done_hours`).

- `FfiQueueResponse` — Normalized response for `GET /api/v1/queue`.

- `FfiLaneInfo` — One agent lane with live telemetry.

  `model_name` is absent on older servers. `lane_model` turns it and `model` into the text to show.

- `FfiLaneTail` — Log tail returned by `GET /api/v1/lanes/{name}/tail`.

- `FfiLaneActionResult` — Result of `POST /api/v1/lanes/{name}/{stop,kill}`.

- `FfiAskRecord` — One owner ask card.

- `FfiEventRecord` — One logbook event (`data_json` preserves the structured JSON payload).

- `FfiHeavyHolder` — One lane holding a heavy build slot.

- `FfiHeavySlots` — Fleet-wide heavy build slot usage.

- `FfiUsageWindow` — One Shed quota window (`5h`, `7d`, `30d`, `quota`).

- `FfiAccountInfo` — One Shed account and its quota snapshot.

- `FfiAccountSummary` — Provider-grouped Shed account rotation and headroom.

- `FfiExternalPrInfo` — Open pull request on the forge not currently tracked in Drover's queue.

- `FfiStatusSnapshot` — Snapshot returned by `GET /api/v1/status`.

- `FfiDashboardStats` — Dashboard counters returned by `GET /api/v1/stats`.

- `FfiFleetIssue` — Cross-repo issue returned by `GET /api/v1/issues`.

- `FfiHostIssue` — Issue created via `POST /api/v1/repos/{repo}/issues`.

- `FfiHostPr` — Pull request returned by `GET /api/v1/repos/{repo}/prs`.

- `FfiSetupGap` — One setup readiness gap.

- `FfiRepoSetup` — Setup readiness snapshot for one repo.

- `FfiSetupSnapshot` — Fleet-wide setup readiness snapshot.

- `FfiDriveReport` — Result of one repo tick from `POST /api/v1/drive`.

- `FfiQueueParkResult` — Result of `POST /api/v1/queue/{repo}/{issue}/park`.

- `FfiJobMetric` — One ratchet metric reported on a scheduled job.

- `FfiJobOpenIssue` — Open issue associated with a scheduled or ratchet job.

- `FfiBoardSnapshot` — Complete board snapshot held inside `FfiBoardState`.

- `FfiBoardState` — Complete reduced board state pushed to Swift `@Observable` stores.

## [`crates/drover-ffi/src/push.rs`](../crates/drover-ffi/src/push.rs)

- `register_apns` and `register_apns_activity` take the raw token bytes Apple issued. The device id is the caller's.

- `unregister_apns_activity` with no activity forgets every activity token of the device.

- `publish_fleet` writes the reduced board for widgets. `changed` says whether widgets should reload.

- `fleet_glance` reads that file without a client, so a widget extension needs no server address or credentials.

- `fleet_watch_glance` puts the numbers of a Live Activity over the lanes the app saved last.

- `keep_fleet_picture` saves a still pet that the app drew, and `fleet_picture` reads it in the widget extension.

## [`crates/drover-ffi/src/stream.rs`](../crates/drover-ffi/src/stream.rs)

- `BoardListener::on_state` — Emitted whenever the reduced board state updates (snapshot fetched, SSE tick, optimistic write, or error).

- `BoardListener::on_connection` — Emitted only when the SSE connection state transitions.

- `BoardListener::on_event` — Emitted for every decoded SSE frame on `/api/v1/stream`.

- `BoardListener::on_end` — Emitted once if the stream terminates permanently (`401`, `403`, `404`, `BadUrl`, `Local`, or panic).

## [`crates/drover-release/src/command.rs`](../crates/drover-release/src/command.rs)

**`run`**

`cask` exits with 3, not 0, when the published cask stays, so `scripts/bump-homebrew-cask.sh` can tell a kept cask from
a written one. Any other exit code stops the release.

`cask` refuses a tag with other characters than letters, digits, `.`, `_` and `-`, a commit that is not 40 hex digits and
a DMG checksum that is not 64, before it reads or writes anything. The published tag is repaired only at the commit it was
published from: the one its cask records, else the one in a `build-<sha>` name. A git tag can move, so it never stands in
for that commit, and a milestone cask that records none is replaced only by a newer milestone. `merge-checksums` reads
file names as the updater does, without every leading `*` and one `./`. It refuses a new manifest that is empty, has a
malformed line or names a file twice, and leaves the destination as it was.

## [`crates/drover-updater/src/updater.rs`](../crates/drover-updater/src/updater.rs)

**`map_check_outcome`**

Maps a completed update check result into a UI state update.

Silent startup checks only emit `UpdateState::Available`. Up-to-date and network-error
outcomes return `None` so they stay quiet and cannot clobber a concurrent or completed
manual check.

## [`crates/drover-updater/src/updater_swap.rs`](../crates/drover-updater/src/updater_swap.rs)

**`recover_interrupted_swaps`**

Acquires the per-installation cross-process lock and recovers any abandoned swap transactions
belonging strictly to `live_app`.

If another process currently holds the update lock, returns `Ok(0)` immediately without
modifying any active installation's backup or transaction state.
