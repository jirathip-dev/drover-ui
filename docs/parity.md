# Client parity

Run node scripts/check-ui.mjs and node --test scripts/ui.test.mjs from the root.
The local UI gate covers web, GPUI, Apple and shared client changes. It checks
summary labels and filter order in source. Cargo and Node run the same
scripts/event-cases.json against the Rust and JavaScript implementations.
Swift uses Rust through UniFFI. Keep those cases when moving web to Leptos.

For each release candidate capture Queue, Events and Lanes on all three clients.
Use one fixture or record the server timestamp. Attach captures to the private
review only. Never commit live fleet data.

- Queue shows live lanes, needs you, queued and rolling 24-hour merges. Check
  paused and idle repos, an owner ask outside the selected repo and a held PR.
- Toggle epics and follow a blocked issue to its prerequisites. Web draws
  edges. Desktop and phone list the issue numbers. Check the empty state too.
- Check a failed verdict under Important and Checks, then search for its raw
  event kind on iOS. Ensure pagination still reveals earlier matching items.
- Check System, Light and Dark and confirm the toolbar has one Live surface.
- An untracked PR with a known open issue can be linked after confirmation.
  A blocked or active issue must stay under its current queue owner.

Record the tested commit, platform, fixture and deliberate exceptions. Add a
shared case for every discrepancy found. The source check cannot verify
rendering, interaction, stale data or midnight boundaries.
