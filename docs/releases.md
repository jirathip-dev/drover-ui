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
shasum -a 256 -c SHA256SUMS            # sha256sum -c on Linux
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
