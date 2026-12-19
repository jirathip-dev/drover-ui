# Contributing

Issues are welcome. Pull requests are by invitation: open an issue first, and a maintainer will ask for a PR
when one fits.

## Where development happens

Primary development runs on a local [anvil](https://github.com/jirathip-dev/anvil) forge, with
[drover](https://github.com/jirathip-dev/drover) driving issues through lanes, reviews and gates. GitHub,
[github.com/jirathip-dev/drover-ui](https://github.com/jirathip-dev/drover-ui), is the public mirror and the release
channel: `staging`, `main` and the release tags are pushed there, and its Actions build the releases.

## Run the gates locally

```sh
./.gatekeeper/run check
```

It runs every CI gate through the pinned [gatekeeper](https://github.com/jirathip-dev/gatekeeper), which fetches
itself and its tools: its core pack and drover-ui's own gate in `.gatekeeper/gates/ui-checks.toml`. That gate is
also two plain Node commands (Node 22):

```sh
node scripts/check-ui.mjs          # syntax, dist/ = web/src/, XSS and hygiene lint, schemes and sprite packs
node --test scripts/ui.test.mjs    # unit tests
```

`./.gatekeeper/run list` lists the gates; `./.gatekeeper/run check --gate <name>` runs one.

## Rules of the code

- No build step: `dist/` is what ships. Edit a module in `web/src/` and copy it to `dist/` (or the other way); the
  two copies of `app.js`, `scene.js`, `build.js` and `push.js` must stay byte-identical.
- Escape every API string rendered into HTML with `esc(...)`. No `eval`, `new Function` or inline `on*=` attributes.
- Every colour scheme in `dist/schemes/` and sprite pack in `dist/packs/` must validate.
- No server-driven UI layer, no `/desk` and no threads tab: the board stays a plain terminal board.
- No new runtime dependencies.

## Pull requests

- Only when invited (see above). Open the PR against `staging`, and say what changed, how it was tested and what
  was not verified.
- New behaviour comes with a test in `scripts/ui.test.mjs` that fails without it.
- Placeholders only in docs, tests and fixtures (`example.com`, `host-a`, `/home/user`): no personal names,
  hostnames or secrets.
- Note user-visible changes under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md).

By contributing you agree your work is dual-licensed under MIT OR Apache-2.0.
