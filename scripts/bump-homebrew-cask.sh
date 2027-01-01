#!/usr/bin/env bash
# Safely updates Casks/drover.rb in the Homebrew tap repository while enforcing
# strict forward version/commit ordering so out-of-order or re-run releases
# cannot regress the published Cask to an older build.
#
# Usage:
#   scripts/bump-homebrew-cask.sh \
#     --tap-repo OWNER/REPO \
#     --tag TAG \
#     --sha COMMIT_SHA \
#     --dmg-sha DMG_SHA256 \
#     --source-repo-dir DIR \
#     [--tap-url GIT_URL] \
#     [--max-retries N]
set -euo pipefail

tap_repo=""
tag=""
sha=""
dmg_sha=""
source_repo_dir=""
tap_url=""
max_retries=3

while (($#)); do
    case "$1" in
        --tap-repo) tap_repo="${2:?--tap-repo needs OWNER/REPO}"; shift ;;
        --tag) tag="${2:?--tag needs a release tag}"; shift ;;
        --sha) sha="${2:?--sha needs a 40-char commit SHA}"; shift ;;
        --dmg-sha) dmg_sha="${2:?--dmg-sha needs a 64-char SHA256}"; shift ;;
        --source-repo-dir) source_repo_dir="${2:?--source-repo-dir needs a git repo path}"; shift ;;
        --tap-url) tap_url="${2:?--tap-url needs a git remote URL}"; shift ;;
        --max-retries) max_retries="${2:?--max-retries needs an integer}"; shift ;;
        -h | --help) sed -n '2,15p' "$0"; exit 0 ;;
        *) echo "bump-homebrew-cask.sh: unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

if [[ -z "$tap_repo" || -z "$tag" || -z "$sha" || -z "$dmg_sha" || -z "$source_repo_dir" ]]; then
    echo "bump-homebrew-cask.sh: --tap-repo, --tag, --sha, --dmg-sha, and --source-repo-dir are required" >&2
    exit 2
fi
if [[ ! "$max_retries" =~ ^[1-9][0-9]*$ ]]; then
    echo "bump-homebrew-cask.sh: --max-retries must be a positive integer (got: $max_retries)" >&2
    exit 2
fi

if [[ -z "$tap_url" ]]; then
    if [[ -z "${HOMEBREW_TAP_TOKEN:-}" ]]; then
        echo "HOMEBREW_TAP_TOKEN not set; skipping Homebrew Cask bump"
        exit 0
    fi
    tap_url="https://x-access-token:${HOMEBREW_TAP_TOKEN}@github.com/${tap_repo}.git"
fi

tap_dir=$(mktemp -d)
trap 'rm -rf "${tap_dir:?}"' EXIT

if [[ "$tap_url" == *://* ]]; then
    git clone --quiet --depth 1 --no-tags "$tap_url" "$tap_dir"
else
    git clone --quiet --no-tags "$tap_url" "$tap_dir"
fi

cask_file="$tap_dir/Casks/drover.rb"
release="$(dirname "${BASH_SOURCE[0]}")/drover-release.sh"
git_user_name="${GIT_AUTHOR_NAME:-Guy}"
git_user_email="${GIT_AUTHOR_EMAIL:-115384744+jirathip-k@users.noreply.github.com}"

for ((attempt = 1; attempt <= max_retries; attempt++)); do
    # drover-release checks the tag and both digests, then writes the cask, or exits with 3 when the published one stays.
    status=0
    bash "$release" cask "$cask_file" "$source_repo_dir" "$tag" "$sha" "$dmg_sha" || status=$?
    ((status != 3)) || exit 0
    ((status == 0)) || exit "$status"

    git -C "$tap_dir" add Casks/drover.rb
    git -C "$tap_dir" -c "user.name=${git_user_name}" -c "user.email=${git_user_email}" commit --quiet -m "drover: bump to ${tag}"

    if git -C "$tap_dir" push --quiet origin HEAD; then
        echo "Updated Homebrew Cask to ${tag} (${sha})"
        exit 0
    fi

    if ((attempt == max_retries)); then
        echo "bump-homebrew-cask.sh: failed to push Homebrew Cask after ${max_retries} attempts" >&2
        exit 1
    fi

    echo "Push rejected (attempt ${attempt}/${max_retries}); refreshing tap HEAD and re-verifying forward ordering..." >&2
    git -C "$tap_dir" fetch --depth 1 origin HEAD
    git -C "$tap_dir" reset --hard FETCH_HEAD
done
