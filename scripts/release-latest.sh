#!/usr/bin/env bash
# Prints "true" when a stable release should take GitHub's Latest label, otherwise "false". The highest published
# vX.Y.Z milestone holds Latest; a build-<sha7> release takes it only while no milestone exists.
#
# Usage:
#   scripts/release-latest.sh --repo OWNER/REPO --tag TAG
set -euo pipefail

repo=""
tag=""

while (($#)); do
    case "$1" in
        --repo) repo="${2:?--repo needs OWNER/REPO}"; shift ;;
        --tag) tag="${2:?--tag needs a release tag}"; shift ;;
        -h | --help) sed -n '2,6p' "$0"; exit 0 ;;
        *) echo "release-latest.sh: unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

if [[ -z "$repo" || -z "$tag" ]]; then
    echo "release-latest.sh: --repo and --tag are required" >&2
    exit 2
fi

published=$(gh api --paginate "repos/$repo/releases?per_page=100" \
    --jq '.[] | select((.draft or .prerelease) | not) | .tag_name')

newest=$(printf '%s\n' "$published" "$tag" | awk '/^v[0-9]+\.[0-9]+\.[0-9]+$/ { print substr($0, 2) }' |
    sort -t . -k1,1n -k2,2n -k3,3n | tail -n 1)

if [[ -z "$newest" || "$tag" == "v$newest" ]]; then
    echo true
else
    echo false
fi
