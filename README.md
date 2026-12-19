# <img src="assets/logo/drover.svg" width="48" height="48" alt=""> drover-ui

**The board for a drover fleet: one glance at every lane, issue and gate, on your desk or your phone.**

drover-ui is the web board for [drover](https://github.com/jirathip-dev/drover), the workflow driver that runs coding
agents through issues, reviews and gates. It is plain ES modules, HTML and CSS with no build step, served by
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

- **Zero build.** Native ES modules, one stylesheet, SVG sprites. What is in `dist/` is what the browser runs: no
  bundler, no `node_modules`, no transpile step to drift from the source.
- **Decoupled from drover.** It reads only the public `/api/v1/*` API and the SSE stream, so the board ships and rolls
  back on its own release line.
- **Live, not polled.** Lanes, queue and events update from `/api/v1/stream`; an open board reloads itself when a newer
  build is served, waiting while you type.
- **A terminal board with character.** Four theme packs (`farm`, `bush`, `garden`, `kitchen`) dress lanes as
  animated sprites, plus a plain `terminal` pack and 16 colour schemes.
- **Scene mode.** A full-screen animated view of every repo's lanes, for a spare monitor or a phone on the desk.
- **Phone first.** Installs as a PWA, works one-handed, and can raise Web Push alerts when a lane needs you.

## Goals

- Show the whole fleet at a glance: queue, lanes, gates, CI and owner asks.
- Act on it in a tap: approve an ask, pause or resume a lane, reorder the queue.
- Stay small and dependency-free: plain modules any browser runs as shipped.

## Non-goals

- No workflow logic: drover owns lanes, queues, reviews, gates and merges; the board only shows and asks.
- No server of its own: drover serves the files.
- No framework, bundler or server-driven UI layer.
- No chat or threads view.

## Install

Each green build of `main` is a [GitHub Release](https://github.com/jirathip-dev/drover-ui/releases) named
`build-<sha7>` with `drover-ui-dist.tar.gz` and `SHA256SUMS` (`staging` builds are prereleases,
`build-staging-<sha7>`). Download one, check it and point drover at it:

```sh
tag=build-abc1234                                    # the release you want
base=https://github.com/jirathip-dev/drover-ui/releases/download/$tag
mkdir -p ~/.local/share/drover-ui && cd ~/.local/share/drover-ui
curl -fL -O "$base/drover-ui-dist.tar.gz" -O "$base/SHA256SUMS"
shasum -a 256 -c SHA256SUMS                          # sha256sum -c on Linux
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
node scripts/check-ui.mjs && node --test scripts/ui.test.mjs   # the UI checks and tests
```

On the board:

| Key | Does |
|---|---|
| `1` `2` `3` | The `queue`, `events` and `lanes` tabs |
| `s` | Scene mode on or off (the `scene` button does the same; the choice is remembered) |
| `/` | Focus the filter |
| `Esc` | Close a sheet or lightbox; leave a text field |
| `←` `→` | Scene mode: the previous or next repo; a mockup lightbox: the previous or next image |

`⚙` picks the sprite pack, the colour scheme and push alerts. Everything else:
[docs/README.md](docs/README.md).

## Contributing

Issues are welcome; pull requests are by invitation ([CONTRIBUTING.md](CONTRIBUTING.md)). Security reports:
[SECURITY.md](SECURITY.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your
option (`MIT OR Apache-2.0`).
