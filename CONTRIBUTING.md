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

Gatekeeper runs the shared gates and `.gatekeeper/gates/ui-checks.toml`. For web work, install the
Rust WebAssembly target, matching wasm-bindgen CLI and Binaryen. Keep the generated bundle in the PR.

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli@0.2.130
scripts/build-web.sh
node scripts/check-ui.mjs
node --test scripts/ui.test.mjs
cargo nextest run --workspace
```

When a merge conflicts in the generated files of `dist/`, run `scripts/build-web.sh --resolve` instead of editing them.
It builds a private copy of what is staged. It refuses while any other file has unstaged changes or is untracked, and
when the staged source changes during the build.

A file of source or tests has at most 600 lines. `.drover/arch-baseline.txt` lists the older ones that are over, and
they may only shrink: run `./.gatekeeper/run baseline core/arch` after making one smaller.

Use Node 22 or newer. For interaction and screenshot checks see [Client parity](docs/parity.md).

### Laws and property tests

- Kani proofs live in `crates/*/src/*_kani.rs`. Each file is held by one `.gatekeeper/gates/law-*.toml` gate, and
  `local/proof-coverage` asks Kani which proofs each gate selects and fails when a proof is missing, for example because
  a `cfg` turns it off. Run one law with `./.gatekeeper/run check --gate local/law-sse-bounds`. Changing a law or a proof needs the owner's decision in a
  `Law:` commit trailer.
- Property tests use proptest and are named `prop_*`. Run them with `./.gatekeeper/run check --gate rust/proptest`, and
  commit the `proptest-regressions` file a failure writes.

## Rules of the code

- Keep wire models and reducers in `crates/drover-protocol`, view rules in `crates/drover-presentation`, transport in
  `crates/drover-client` and browser views in `crates/drover-web`. Generate the bindings.
- Render server data as text nodes. Avoid evaluation, HTML injection and inline script handlers.
- Change palette, spacing and motion values in `design/ui.json` and verify the platform outputs.
- Keep the companion dashboard separate. Keep appearance choices to System, Light and Dark.

## Pull requests

- Only when invited (see above). Open the PR against `staging`, and say what changed, how it was tested and what
  was not verified.
- Give new behaviour a failing regression case in the shared Rust suite or the affected renderer.
- Placeholders only in docs, tests and fixtures (`example.com`, `host-a`, `/home/user`): no personal names,
  hostnames or secrets.
- Note user-visible changes under `## [Unreleased]` in [CHANGELOG.md](CHANGELOG.md).

By contributing you agree your work is dual-licensed under MIT OR Apache-2.0.
