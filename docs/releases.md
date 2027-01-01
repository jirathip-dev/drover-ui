# Install and releases

## Releases

`.github/workflows/release.yml` runs after `ci` ends green on a push to `main` or `staging`. It packs `dist/` as
`drover-ui-dist.tar.gz` (reproducible for one commit) with a `SHA256SUMS`, and publishes a GitHub Release:

| Branch | Tag | Kind |
|---|---|---|
| `main` | `build-<sha7>` | release, kept; Latest only while no milestone exists |
| `staging` | `build-staging-<sha7>` | prerelease, pruned after 14 days |

A `v0.x.y` tag on a `main` commit adds a milestone release with the same assets. See [Milestones](#milestones).

GitHub reads the `workflow_run` definition of `release.yml` from the default branch, whichever branch `ci` ran on. The
commit and branch to publish come from the `ci` run, so both rows hold with `staging` or `main` as the default. With
`main` as the default, an edit to `release.yml` takes effect for `staging` builds only after it is promoted.

The tags match drover's own release line, so a drover-ui build can roll out beside a drover build.

## Milestones

The owner picks the version and the time. To publish `v0.2.0`:

1. Set `version = "0.2.0"` under `[workspace.package]` in `Cargo.toml` and refresh `Cargo.lock`.
2. In `CHANGELOG.md`, move the notes from `[Unreleased]` to a `## [0.2.0]` section. Say what may break an update.
3. Promote both to `main`, then tag that commit and push the tag to GitHub:

```sh
git tag v0.2.0 <main-commit>
git push <github-remote> v0.2.0
```

`release.yml` refuses the tag when its commit is not on `main`, the crate version differs, or the changelog section is
missing or empty. Otherwise it builds and signs the app, then publishes the web archive, `.dmg`, `.app.tar.gz` and
`SHA256SUMS` together, with that section as the notes. The highest `v0.x.y` is marked Latest; a patch to an older line
and later `build-<sha7>` releases leave it there. To retry a failed run, re-run it from Actions.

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

Replace the contents of `dist/` as a unit. The board detects a change to any of three independent values.

- The server's optional `x-build` header on a successful snapshot request.
- The optional `ui_build` string in `/api/v1/status`.
- The bundle fingerprint in `dist/build-id.txt`, checked every 300 seconds by default. Set
  `drover.uiProbeSecs` to 0 in local storage to turn off this file probe.

A clean board can reload automatically up to three times per build per session. If a draft, focused field,
open dialog or pending write makes reloading unsafe, finish the work and choose **Update available**.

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
- For a milestone, `drover-ui-dist.tar.gz` (on a `build-<sha7>` release it is already there)

`scripts/macos-app-icon.sh` writes the app icon: `Assets.car` holds the light and dark `AppIcon` that macOS 26 and later
switch with the system appearance, and `Drover.icns` is the light fallback for macOS 14 and 15. It needs Xcode 26 or
newer, so both macOS jobs select the newest installed Xcode before packaging. Packaging fails if either appearance is
missing.

Prerelease tags and manual dispatches targeting non-`main` refs compile in the read-only `macos-unsigned-build` job
without release environments, write permissions, or secrets, and publish validated prerelease artifacts from trusted
workflow code in `macos-unsigned-publish`.

Stable `jirathip-dev/drover-ui` releases bump `Casks/drover.rb` in `jirathip-dev/homebrew-tap` via a separately
serialized `homebrew-tap` job (`scripts/bump-homebrew-cask.sh`) that enforces forward commit/semver ordering when
`HOMEBREW_TAP_TOKEN` is configured:

```sh
brew install --cask jirathip-dev/tap/drover
```

The icon check, the checksum merge and the cask order are functions of `crates/drover-release`, and the scripts call its
command through `scripts/drover-release.sh`. That runs the build named by `DROVER_RELEASE`, or builds the checkout
without the signing, GitHub and Homebrew credentials of its caller. A
release job builds it in a step without secrets before its first script, from a checkout that keeps no token. A retry of a
commit from before the command skips that step, because the scripts of that commit do not call it.

`Drover.app` includes a pure-Rust Zed-style self-updater (zero Sparkle / Objective-C dependencies) that checks
`build-<sha7>` GitHub Releases, newest `published_at` first and ignoring `v*` milestones (verifying commit ancestry / semver ordering so downgrades are refused), verifies `SHA256SUMS` and Developer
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
It runs on GitHub's `xcode-27` image with the newest released Xcode there, because the app uses iOS 27 APIs.

The app and its `.widgets` extension sign separately. `scripts/testflight.sh` registers both App IDs and enables
App Groups on each, plus Push Notifications on the app. The App Store Connect API cannot create the group itself, so
do this once in Certificates, Identifiers & Profiles: create the App Group `group.com.jirathip.drover` and assign it
to both App IDs. TestFlight builds use Apple's production push service and Xcode debug builds use the sandbox.

Each archive makes Xcode create an "Apple Development: Created via API" certificate, because the runner's temporary
keychain starts empty. An Apple account holds only a few of them, for all its apps together. When it ends, also after
a failure, `scripts/testflight.sh` revokes the development certificate that is in its own keychain and was not in the
account before the archive. If it cannot, it prints a warning and keeps the result of the build. Xcode refuses to
archive without a development certificate while the app has the App Group and push entitlements.
