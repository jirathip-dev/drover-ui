# Install and releases

## Releases

`.github/workflows/release.yml` runs after `ci` ends green on a push to `main` or `staging`. It packs `dist/` as
`drover-ui-dist.tar.gz` (reproducible for one commit) with a `SHA256SUMS`, and publishes a GitHub Release:

| Branch | Tag | Kind |
|---|---|---|
| `main` | `build-<sha7>` | release, kept |
| `staging` | `build-staging-<sha7>` | prerelease, pruned after 14 days |

The tags match drover's own release line, so a drover-ui build can roll out beside a drover build.

## Install

```sh
tag=build-abc1234
base=https://github.com/jirathip-dev/drover-ui/releases/download/$tag
mkdir -p ~/.local/share/drover-ui && cd ~/.local/share/drover-ui
curl -fL -O "$base/drover-ui-dist.tar.gz" -O "$base/SHA256SUMS"
grep -E '^[0-9a-fA-F]{64} [ *]drover-ui-dist\.tar\.gz$' SHA256SUMS > SHA256SUMS.web \
  && shasum -a 256 -c SHA256SUMS.web   # sha256sum -c SHA256SUMS.web on Linux
tar -xzf drover-ui-dist.tar.gz         # unpacks as dist/
drover serve --ui-dir ~/.local/share/drover-ui/dist
```

## Updating and auto-reload

Unpack a newer release over the same `dist/`; drover serves the new files at once. Every open board reloads itself
(`dist/build.js`) when it sees a newer build through any of:

- an `x-build` header on `/api/v1/*` responses, when drover sends one;
- a `ui_build` field in `/api/v1/status`, when drover sends one;
- a fingerprint of the served UI files, probed every `drover.uiProbeSecs` seconds (default 300; `0` turns it off;
  set it in `localStorage`).

A reload waits while you are typing, and happens at most three times per build in one session, so a server that
never settles cannot loop the page.

## macOS Desktop (`Drover.app` + Homebrew Cask)

On `main` pushes (after green CI + web publish), `v*` tags on `main`, or trusted `workflow_dispatch` targeting `main`,
`.github/workflows/release.yml` verifies commit ancestry in a secretless `macos-meta` job and then runs the signed
`macos` job inside the protected `release` environment. It builds `crates/drover-desktop` (`aarch64-apple-darwin`),
packages `Drover.app` with `scripts/package-macos-app.sh` (Developer ID signed via `MACOS_CERT_P12` /
`MACOS_CERT_PASSWORD`, notarized and stapled via `xcrun notarytool` using `ASC_KEY_ID` / `ASC_ISSUER_ID` /
`ASC_KEY_P8`), and uploads:

- `Drover-<tag>-aarch64.dmg`
- `Drover-<tag>-aarch64.app.tar.gz`
- Merged `SHA256SUMS` (via `scripts/merge-release-checksums.sh`)

Prerelease tags and manual dispatches targeting non-`main` refs compile in the read-only `macos-unsigned-build` job
without release environments, write permissions, or secrets, and publish validated prerelease artifacts from trusted
workflow code in `macos-unsigned-publish`.

Stable `jirathip-dev/drover-ui` releases bump `Casks/drover.rb` in `jirathip-dev/homebrew-tap` via a separately
serialized `homebrew-tap` job (`scripts/bump-homebrew-cask.sh`) that enforces forward commit/semver ordering when
`HOMEBREW_TAP_TOKEN` is configured:

```sh
brew install --cask jirathip-dev/tap/drover
```

`Drover.app` includes a pure-Rust Zed-style self-updater (zero Sparkle / Objective-C dependencies) that checks GitHub
Releases (verifying commit ancestry / semver ordering so downgrades are refused), verifies `SHA256SUMS` and Developer
ID code signatures + bundle identifier (failing closed), swaps `Drover.app` under a cross-process lock with verified
installation paths, retains the backup until the replacement instance acknowledges startup (rolling back and reporting
restoration failures if launch or initialization fails), and safely recovers interrupted swaps. Set
`DROVER_NO_UPDATE_CHECK=1` to disable the silent startup check.

## iOS TestFlight

`.github/workflows/testflight.yml` runs on manual `workflow_dispatch` from `main` or `staging` with optional `ref`
(validated and verified in a secretless `resolve` job against pre-snapshotted `origin/main` and `origin/staging` SHAs)
and `upload` (`boolean`, default `false`). The signing job runs inside the protected `testflight` environment, builds
the `drover-ffi` XCFramework (`scripts/build-apple-ffi.sh --release --platforms ios`), and archives/exports
`apple/App/Drover.xcodeproj` via `scripts/testflight.sh` using `ASC_KEY_ID`, `ASC_ISSUER_ID`, and `ASC_KEY_P8`.

