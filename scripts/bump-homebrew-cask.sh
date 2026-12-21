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
if [[ ! "$tag" =~ ^[A-Za-z0-9._-]+$ ]] || [[ "$tag" == *".."* ]]; then
    echo "bump-homebrew-cask.sh: invalid tag: $tag" >&2
    exit 2
fi
if [[ ! "$sha" =~ ^[0-9a-fA-F]{40}$ ]]; then
    echo "bump-homebrew-cask.sh: --sha must be a 40-char hex commit SHA (got: $sha)" >&2
    exit 2
fi
if [[ ! "$dmg_sha" =~ ^[0-9a-fA-F]{64}$ ]]; then
    echo "bump-homebrew-cask.sh: --dmg-sha must be a 64-char hex SHA256 (got: $dmg_sha)" >&2
    exit 2
fi
if [[ ! "$max_retries" =~ ^[1-9][0-9]*$ ]]; then
    echo "bump-homebrew-cask.sh: --max-retries must be a positive integer (got: $max_retries)" >&2
    exit 2
fi

[[ "$sha" == *[A-F]* ]] && sha=$(printf '%s' "$sha" | tr 'A-F' 'a-f')
[[ "$dmg_sha" == *[A-F]* ]] && dmg_sha=$(printf '%s' "$dmg_sha" | tr 'A-F' 'a-f')

if [[ -z "$tap_url" ]]; then
    if [[ -z "${HOMEBREW_TAP_TOKEN:-}" ]]; then
        echo "HOMEBREW_TAP_TOKEN not set; skipping Homebrew Cask bump"
        exit 0
    fi
    tap_url="https://x-access-token:${HOMEBREW_TAP_TOKEN}@github.com/${tap_repo}.git"
fi

is_stable_semver_tag() {
    [[ "$1" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]
}

# Echoes -1 if $1 < $2, 0 if equal, 1 if $1 > $2 (for vX.Y.Z tags).
compare_semver_tags() {
    local a="${1#v}" b="${2#v}"
    local a1 a2 a3 b1 b2 b3
    IFS='.' read -r a1 a2 a3 <<< "$a"
    IFS='.' read -r b1 b2 b3 <<< "$b"
    if ((10#$a1 != 10#$b1)); then
        ((10#$a1 > 10#$b1)) && echo 1 || echo -1
    elif ((10#$a2 != 10#$b2)); then
        ((10#$a2 > 10#$b2)) && echo 1 || echo -1
    elif ((10#$a3 != 10#$b3)); then
        ((10#$a3 > 10#$b3)) && echo 1 || echo -1
    else
        echo 0
    fi
}

resolve_commit_for_tag() {
    local t="$1"
    local c=""
    if [[ "$t" =~ ^build-([0-9a-fA-F]{7,40})$ ]]; then
        local hex="${BASH_REMATCH[1]}"
        c=$(git -C "$source_repo_dir" rev-parse --verify -q "${hex}^{commit}" 2>/dev/null || true)
    elif [[ "$t" == v* ]]; then
        c=$(git -C "$source_repo_dir" rev-parse --verify -q "refs/tags/${t}^{commit}" 2>/dev/null || true)
    fi
    printf '%s' "$c"
}

# Returns 0 if candidate ($tag, $sha) is allowed to replace the existing Cask file,
# or 1 if replacing would regress (or ordering cannot be proven).
should_update_cask() {
    local cask_file="$1"
    if [[ ! -f "$cask_file" ]]; then
        return 0
    fi

    local cur_ver="" cur_url="" cur_commit="" cur_tag="" line
    while IFS= read -r line; do
        if [[ -z "$cur_ver" && "$line" =~ ^[[:space:]]*version\ \"([^\"]*)\" ]]; then
            cur_ver="${BASH_REMATCH[1]}"
        elif [[ -z "$cur_url" && "$line" =~ ^[[:space:]]*url\ \"([^\"]*)\" ]]; then
            cur_url="${BASH_REMATCH[1]}"
        elif [[ -z "$cur_commit" && "$line" =~ ^[[:space:]]*#\ commit:\ ([0-9a-fA-F]{40})[[:space:]]*$ ]]; then
            cur_commit="${BASH_REMATCH[1]}"
        fi
    done < "$cask_file"
    [[ "$cur_commit" == *[A-F]* ]] && cur_commit=$(printf '%s' "$cur_commit" | tr 'A-F' 'a-f')

    if [[ -z "$cur_ver" ]]; then
        echo "bump-homebrew-cask.sh: existing Casks/drover.rb has unreadable version; refusing blind overwrite" >&2
        return 1
    fi

    if [[ "$cur_url" == *'/v#{version}/'* ]]; then
        cur_tag="v${cur_ver}"
    else
        cur_tag="$cur_ver"
    fi

    if [[ "$cur_tag" == "$tag" ]]; then
        echo "Cask already tracks ${tag}; allowing idempotent update"
        return 0
    fi

    if is_stable_semver_tag "$cur_tag" && is_stable_semver_tag "$tag"; then
        local cmp
        cmp=$(compare_semver_tags "$tag" "$cur_tag")
        if [[ "$cmp" == "1" ]]; then
            echo "Allowing forward semver bump: ${cur_tag} -> ${tag}"
            return 0
        fi
        echo "Skipping Homebrew Cask bump: candidate ${tag} is not newer than published ${cur_tag}"
        return 1
    fi

    local cur_sha=""
    if [[ -n "$cur_commit" ]]; then
        cur_sha=$(git -C "$source_repo_dir" rev-parse --verify -q "${cur_commit}^{commit}" 2>/dev/null || true)
    fi
    if [[ -z "$cur_sha" ]]; then
        cur_sha=$(resolve_commit_for_tag "$cur_tag")
    fi

    if [[ -z "$cur_sha" ]]; then
        echo "Skipping Homebrew Cask bump: cannot prove ${tag} (${sha}) is newer than existing ${cur_tag}"
        return 1
    fi

    if [[ "$cur_sha" == "$sha" ]]; then
        if is_stable_semver_tag "$tag" && ! is_stable_semver_tag "$cur_tag"; then
            echo "Allowing promotion on same commit ${sha}: ${cur_tag} -> ${tag}"
            return 0
        fi
        echo "Skipping Homebrew Cask bump: published ${cur_tag} already targets commit ${sha}"
        return 1
    fi

    if git -C "$source_repo_dir" merge-base --is-ancestor "$cur_sha" "$sha" 2>/dev/null; then
        echo "Allowing forward commit bump: ${cur_tag} (${cur_sha}) -> ${tag} (${sha})"
        return 0
    fi

    echo "Skipping Homebrew Cask bump: candidate ${tag} (${sha}) is not a descendant of published ${cur_tag} (${cur_sha})"
    return 1
}

write_cask() {
    local cask_file="$1"
    local cask_version tag_expr
    case "$tag" in
        v*)
            cask_version="${tag#v}"
            tag_expr='v#{version}'
            ;;
        *)
            cask_version="$tag"
            tag_expr='#{version}'
            ;;
    esac

    local cask_dir="${cask_file%/*}"
    [[ -d "$cask_dir" ]] || mkdir -p "$cask_dir"
    cat > "$cask_file" <<EOF
cask "drover" do
  arch arm: "aarch64"

  # commit: ${sha}
  version "${cask_version}"
  sha256 "${dmg_sha}"

  url "https://github.com/jirathip-dev/drover-ui/releases/download/${tag_expr}/Drover-${tag_expr}-#{arch}.dmg"
  name "Drover"
  desc "Native macOS GPUI desktop client for the Drover autonomous dev harness"
  homepage "https://github.com/jirathip-dev/drover-ui"

  depends_on arch: :arm64
  depends_on macos: :sonoma

  app "Drover.app"

  zap trash: [
    "~/.config/drover-desktop",
  ]
end
EOF
}

tap_dir=$(mktemp -d)
trap 'rm -rf "${tap_dir:?}"' EXIT

if [[ "$tap_url" == *://* ]]; then
    git clone --quiet --depth 1 --no-tags "$tap_url" "$tap_dir"
else
    git clone --quiet --no-tags "$tap_url" "$tap_dir"
fi

cask_file="$tap_dir/Casks/drover.rb"
git_user_name="${GIT_AUTHOR_NAME:-Guy}"
git_user_email="${GIT_AUTHOR_EMAIL:-115384744+jirathip-k@users.noreply.github.com}"

for ((attempt = 1; attempt <= max_retries; attempt++)); do
    if ! should_update_cask "$cask_file"; then
        exit 0
    fi

    prev_cask=""
    [[ -f "$cask_file" ]] && prev_cask=$(<"$cask_file")
    write_cask "$cask_file"

    if [[ -n "$prev_cask" && "$prev_cask" == "$(<"$cask_file")" ]]; then
        echo "Casks/drover.rb already up to date for ${tag}"
        exit 0
    fi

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
