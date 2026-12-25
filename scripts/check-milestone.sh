#!/usr/bin/env bash
# Validates a stable milestone tag against its source tree and writes the release notes: the tag must be vX.Y.Z,
# match the workspace crate version, and have a non-empty "## [X.Y.Z]" section in CHANGELOG.md.
#
# Usage:
#   scripts/check-milestone.sh --tag vX.Y.Z --source-dir DIR --notes-out FILE
set -euo pipefail

tag=""
source_dir=""
notes_out=""

while (($#)); do
    case "$1" in
        --tag) tag="${2:?--tag needs a release tag}"; shift ;;
        --source-dir) source_dir="${2:?--source-dir needs a checkout path}"; shift ;;
        --notes-out) notes_out="${2:?--notes-out needs an output path}"; shift ;;
        -h | --help) sed -n '2,6p' "$0"; exit 0 ;;
        *) echo "check-milestone.sh: unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

if [[ -z "$tag" || -z "$source_dir" || -z "$notes_out" ]]; then
    echo "check-milestone.sh: --tag, --source-dir and --notes-out are required" >&2
    exit 2
fi
if [[ ! "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "check-milestone.sh: milestone tag must be vX.Y.Z (got: $tag)" >&2
    exit 1
fi

version="${tag#v}"
crate_version=$(awk '
    /^\[/ { in_package = ($0 == "[workspace.package]") }
    in_package && /^version = "/ { split($0, part, "\""); print part[2]; exit }
' "$source_dir/Cargo.toml")
if [[ "$crate_version" != "$version" ]]; then
    echo "check-milestone.sh: tag $tag does not match the crate version ${crate_version:-(none)} in Cargo.toml" >&2
    exit 1
fi

notes=$(awk -v heading="## [$version]" '
    /^## / { in_section = (index($0, heading) == 1); next }
    in_section && !/^\[[^]]+\]: / { print }
' "$source_dir/CHANGELOG.md")
if [[ ! "$notes" =~ [^[:space:]] ]]; then
    echo "check-milestone.sh: CHANGELOG.md has no notes under \"## [$version]\"" >&2
    exit 1
fi

printf '%s\n' "$notes" | awk 'NF { started = 1 } started' > "$notes_out"
