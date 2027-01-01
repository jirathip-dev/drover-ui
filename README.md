# <picture><source media="(prefers-color-scheme: dark)" srcset="assets/logo/drover-dark.svg"><img src="assets/logo/drover-light.svg" width="48" height="48" alt=""></picture> drover-ui

**The board for a drover fleet: one glance at every lane, issue and gate, on your desk or your phone.**

drover-ui provides browser, desktop and iOS clients for [drover](https://github.com/jirathip-dev/drover), the workflow driver that runs coding
agents through issues, reviews and gates. The Leptos browser client is served by
`drover serve --ui-dir`, and it talks to drover only through `/api/v1/*` and the `/api/v1/stream` event stream. It
installs as a PWA, so it lives on a phone's home screen too.

> **0.x:** the board follows drover's `/api/v1` and may change with it between minors. Developed on a local
> [anvil](https://github.com/jirathip-dev/anvil) forge with [drover](https://github.com/jirathip-dev/drover) driving
> the lanes, and mirrored to GitHub at
> [github.com/jirathip-dev/drover-ui](https://github.com/jirathip-dev/drover-ui) for releases.
> Sibling tools: [shed](https://github.com/jirathip-dev/shed), [anvil](https://github.com/jirathip-dev/anvil),
> [anvil-ui](https://github.com/jirathip-dev/anvil-ui), [drover](https://github.com/jirathip-dev/drover),
> [drover-ui](https://github.com/jirathip-dev/drover-ui) and [gatekeeper](https://github.com/jirathip-dev/gatekeeper).

## Why drover-ui

- **Shared Rust client.** Leptos, GPUI and SwiftUI use the same API models, event groups and presentation rules.
  The release ships ready to serve with WebAssembly, generated browser bindings and one stylesheet.
- **Decoupled from drover.** It reads only the public `/api/v1/*` API and the SSE stream, so the board ships and rolls
  back on its own release line.
- **Live updates.** Lanes, queue and events update from `/api/v1/stream`; an open board reloads itself when a newer
  build is served, waiting while you type.
- **Appearance.** Follow the device or choose Light or Dark. The optional read-only dashboard lives separately in Drover Scenes.
- **Phone first.** Installs as a PWA, works one-handed, and can raise Web Push alerts when a lane needs you.

## Goals

- Show the whole fleet at a glance: queue, lanes, gates, CI and owner asks.
- Act on it in a tap: approve an ask, pause or resume a lane, reorder the queue.
- Keep the browser bundle small and the controls native to each platform.

## Non-goals

- No workflow logic: drover owns lanes, queues, reviews, gates and merges; the board only shows and asks.
- No server of its own: drover serves the files.
- No server-driven UI layer.
- No chat or threads view.

## Install

There are two kinds of [GitHub Release](https://github.com/jirathip-dev/drover-ui/releases), with the same assets:

- **`v0.x.y`** is a milestone. Its notes say what changed and whether an update may break you. The newest one is marked
  Latest.
- **`build-<sha7>`** is every green build of `main`, named by its commit. `Drover.app` updates itself from these, even
  when you installed a milestone. (`staging` builds are prereleases, `build-staging-<sha7>`.)

Pick one, check it and point drover at it:

```sh
tag=build-abc1234                                    # the release you want, or a milestone such as v0.2.0
base=https://github.com/jirathip-dev/drover-ui/releases/download/$tag
mkdir -p ~/.local/share/drover-ui && cd ~/.local/share/drover-ui
curl -fL -O "$base/drover-ui-dist.tar.gz" -O "$base/SHA256SUMS"
grep -E '^[0-9a-fA-F]{64} [ *]drover-ui-dist\.tar\.gz$' SHA256SUMS > SHA256SUMS.web \
  && shasum -a 256 -c SHA256SUMS.web                 # sha256sum -c SHA256SUMS.web on Linux
tar -xzf drover-ui-dist.tar.gz                       # unpacks as dist/
drover serve --ui-dir ~/.local/share/drover-ui/dist
```

To update, unpack a newer release over the same `dist/`. Every open board, including installed PWAs, notices the new
build and reloads itself ([docs/releases.md](docs/releases.md)). Or run from a checkout:
`drover serve --ui-dir ./dist`.

## A short tour

```sh
drover serve --bind 127.0.0.1:7780 --ui-dir ./dist   # open http://127.0.0.1:7780/
curl -s http://127.0.0.1:7780/api/v1/status          # the same API the board reads
curl -sN http://127.0.0.1:7780/api/v1/stream         # the live event stream behind it
node scripts/check-ui.mjs && node --test scripts/ui.test.mjs scripts/release-scripts.test.mjs   # the UI checks and tests
```

Fleet opens first. It shows one pet for each working lane and what needs you.

Choose a repo to see its dependency rails beside the Queue. Use Graph to change that
view, View for grouping and backlog, and Jobs for scheduled work and fleet actions.
Open Live for capacity and usage. Select an issue or lane for its full details.

| Key | Does |
|---|---|
| `1` `2` `3` `4` `5` | Fleet, Queue, Events, Lanes and the Jobs sheet |
| `/` | Focus the filter. On Fleet, open Queue first |
| `Esc` | Close a sheet or lightbox; leave a text field |
| `←` `→` | In a mockup lightbox, the previous or next image |

`⚙` picks the appearance and push alerts. Everything else:
[docs/README.md](docs/README.md).

## Contributing

Issues are welcome; pull requests are by invitation ([CONTRIBUTING.md](CONTRIBUTING.md)). Security reports:
[SECURITY.md](SECURITY.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your
option (`MIT OR Apache-2.0`).
