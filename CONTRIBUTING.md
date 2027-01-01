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
node --test scripts/ui.test.mjs scripts/release-scripts.test.mjs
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
- `crates/drover-ffi/tests/swift.rs` sends every record and enum variant through the generated Swift bindings and back. It
  runs with `--all-features`, as the gates do, and needs `swiftc` from Xcode or a Swift toolchain. A new exported type or
  variant goes in the list in `crates/drover-ffi/tests/shapes.rs`; the test compares that list with the UniFFI metadata
  and the types that cross as JSON.
- A crate that also builds for WebAssembly registers them under two lines, `#[cfg(test)]` and
  `#[cfg(not(target_arch = "wasm32"))]`. cargo-mutants reads `cfg(all(test, ...))` as app code and would mutate the tests.

### Bug tests and mutants

- Every fixed bug keeps a test named after its issue: `bug_<number>_<what_it_checks>` in Rust, Swift (`@Test`) or a Node
  test name, `test_bug_<number>_<what_it_checks>` in a Python `TestCase`, or a `bug-<number>.toml` seed.
  `local/bug-links` reads the issues that the commits of a branch name, as `(#<number>)` in the subject or
  `Fixes #<number>` in the body, and fails for each one without such a test.
- Only a test that runs counts: not one that is commented out, quoted, ignored, or skipped, even on a condition or by a
  `setUp` or hook. Its file must be registered: a Rust file through its `mod` lines from a target that Cargo tests on
  macOS or Linux, a Swift file in a `testTarget`, and a Node or Python file in the `run` command of a gate. A Node test
  counts at the top level of its file or of a `describe`, with its options written in place. A seed is valid TOML with a
  top-level `seed`, a whole number from 0 to 2^64 - 1, and may hold more keys. A change may rename or move a bug's last
  test, but not remove it without another test or seed in its place.
- When an issue is not a bug, say so in a commit: `Not-a-bug: #<number> <reason>`. The reason stays in the history.
- All Rust that tests can run without a browser or a window is listed under `[rust.mutants]` in `.gatekeeper/config.toml`
  and has no surviving mutant. The whole list runs on GitHub every Sunday, split over jobs by `scripts/mutants-shard.mjs`.
  To check one file run `cargo mutants --file <path>`.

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
