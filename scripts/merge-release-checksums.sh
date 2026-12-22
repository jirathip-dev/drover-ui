#!/usr/bin/env bash
# Downloads any existing SHA256SUMS asset from a GitHub Release into a fresh
# nonexistent file (failing loudly on unexpected download errors) and merges it
# with newly generated checksums so web and macOS release publications preserve
# each other's entries in either order.
#
# Usage:
#   scripts/merge-release-checksums.sh --repo OWNER/REPO --tag TAG --new-sums FILE --out FILE [--allow-missing-release]
set -euo pipefail

repo=""
tag=""
new_sums=""
out_path=""
allow_missing_release="false"

while (($#)); do
    case "$1" in
        --repo) repo="${2:?--repo needs OWNER/REPO}"; shift ;;
        --tag) tag="${2:?--tag needs a release tag}"; shift ;;
        --new-sums) new_sums="${2:?--new-sums needs a file path}"; shift ;;
        --out) out_path="${2:?--out needs an output path}"; shift ;;
        --allow-missing-release) allow_missing_release="true" ;;
        -h | --help) sed -n '2,9p' "$0"; exit 0 ;;
        *) echo "merge-release-checksums.sh: unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

if [[ -z "$repo" || -z "$tag" || -z "$new_sums" || -z "$out_path" ]]; then
    echo "merge-release-checksums.sh: --repo, --tag, --new-sums, and --out are required" >&2
    exit 2
fi
if [[ ! -f "$new_sums" ]]; then
    echo "merge-release-checksums.sh: new checksum file not found: $new_sums" >&2
    exit 1
fi
if [[ ! -s "$new_sums" ]]; then
    echo "merge-release-checksums.sh: new checksum file is empty: $new_sums" >&2
    exit 1
fi

tmp_dir="$(mktemp -d)"
trap 'rm -rf "${tmp_dir:?}"' EXIT

view_err="$tmp_dir/view.err"
has_sums="false"
if view_out="$(gh release view "$tag" -R "$repo" --json assets --jq 'any(.assets[]?; .name == "SHA256SUMS")' 2>"$view_err")"; then
    if [[ "$view_out" == "true" ]]; then
        has_sums="true"
    fi
else
    err_text="$(<"$view_err")"
    shopt -s nocasematch
    if [[ "$allow_missing_release" == "true" ]] && [[ "$err_text" =~ (release\ not\ found|HTTP\ 404|not\ found) ]]; then
        has_sums="false"
        shopt -u nocasematch
    else
        shopt -u nocasematch
        echo "merge-release-checksums.sh: failed to inspect release $tag in $repo: $err_text" >&2
        exit 1
    fi
fi

# Download into a path that does NOT exist yet so `gh release download -O`
# never fails with "file already exists", and fail loudly on any error.
existing_path="$tmp_dir/SHA256SUMS.existing"
if [[ "$has_sums" == "true" ]]; then
    gh release download "$tag" -R "$repo" -p SHA256SUMS -O "$existing_path"
    if [[ ! -f "$existing_path" ]]; then
        echo "merge-release-checksums.sh: gh release download succeeded without creating $existing_path" >&2
        exit 1
    fi
fi

merged_tmp="$tmp_dir/SHA256SUMS.merged"
if [[ -f "$existing_path" ]]; then
    awk '
        NR == FNR {
            if (NF >= 2) {
                name = $2
                sub(/^\*/, "", name)
                sub(/^\.\//, "", name)
                replace[name] = 1
                print
            }
            next
        }
        NF >= 2 {
            name = $2
            sub(/^\*/, "", name)
            sub(/^\.\//, "", name)
            if (!(name in replace)) {
                print
            }
        }
    ' "$new_sums" "$existing_path" | sort -k2,2 > "$merged_tmp"
else
    awk 'NF' "$new_sums" | sort -k2,2 > "$merged_tmp"
fi

if [[ ! -s "$merged_tmp" ]]; then
    echo "merge-release-checksums.sh: merged SHA256SUMS is empty" >&2
    exit 1
fi

out_dir="${out_path%/*}"
[[ "$out_dir" == "$out_path" || -d "$out_dir" ]] || mkdir -p "$out_dir"
mv "$merged_tmp" "$out_path"
