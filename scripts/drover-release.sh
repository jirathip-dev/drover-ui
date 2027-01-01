#!/usr/bin/env bash
# Runs the drover-release command (crates/drover-release): the build that DROVER_RELEASE names, else one of this checkout.
# A job that holds secrets builds it in a step without them and sets DROVER_RELEASE. Any other build runs without the
# credentials of its caller, because Cargo hands its environment to the build scripts of dependencies.
set -euo pipefail

if [[ -n "${DROVER_RELEASE:-}" ]]; then
    exec "$DROVER_RELEASE" "$@"
fi
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
for name in $(compgen -e); do
    case "$name" in
        MACOS_CERT_* | ASC_* | *TOKEN* | *SECRET* | *PASSWORD* | *PASSPHRASE* | *CREDENTIAL* | *PRIVATE_KEY* | *_P8 | *_P12)
            unset "$name" ;;
    esac
done
exec cargo run --quiet --locked --manifest-path "$root/Cargo.toml" -p drover-release -- "$@"
