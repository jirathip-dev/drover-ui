# Security

## Reporting a vulnerability

Please report a vulnerability privately through GitHub's
[private vulnerability reporting](https://github.com/jirathip-dev/drover-ui/security/advisories/new),
not in a public issue. Include what you found, how to reproduce it and the release (`v0.x.y` or `build-<sha7>`) or commit.

You get an answer within a week. Only the latest release gets fixes.

## Security model

- **Local or private network only.** drover-ui is static files that `drover serve` hands out next to its
  `/api/v1` API. Bind drover to `127.0.0.1` (the default in the examples) and reach it from other devices only over
  a private network you control, such as a tailnet (for example `https://host-a.tailnet.example`). Never expose it
  to the public internet: whoever can load the board can act on the fleet.
- **No secrets in the board.** The board stores only view preferences in `localStorage` (tab, theme pack, colour
  scheme, filters). It holds no tokens; drover's authenticated endpoints, such as MCP, are not used by the board.
- **Untrusted text is escaped.** Issue titles, bodies, notes and every other API string are escaped with `esc(...)`
  before they reach HTML. `eval`, `new Function` and inline `on*=` handlers are banned, and CI fails on them.
- **Changes are gated.** `main` and `staging` are protected: changes land by pull request after the gatekeeper
  checks pass. Releases are built by GitHub Actions only from a green `ci` run on a push to `main` or `staging`,
  and each ships a `SHA256SUMS` to check it against.
