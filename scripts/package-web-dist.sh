#!/usr/bin/env bash
# Packs a checkout's dist/ as drover-ui-dist.tar.gz with its SHA256SUMS.web, byte-reproducible for one commit.
# Needs GNU tar and sha256sum, so it runs on the Linux release jobs.
#
# Usage:
#   scripts/package-web-dist.sh --source-dir DIR --out-dir DIR
set -euo pipefail

source_dir=""
out_dir=""

while (($#)); do
    case "$1" in
        --source-dir) source_dir="${2:?--source-dir needs a checkout path}"; shift ;;
        --out-dir) out_dir="${2:?--out-dir needs an output path}"; shift ;;
        -h | --help) sed -n '2,6p' "$0"; exit 0 ;;
        *) echo "package-web-dist.sh: unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

if [[ -z "$source_dir" || -z "$out_dir" ]]; then
    echo "package-web-dist.sh: --source-dir and --out-dir are required" >&2
    exit 2
fi

for asset in index.html drover_web.js drover_web_bg.wasm board.css build-id.txt; do
    if [[ ! -s "$source_dir/dist/$asset" ]]; then
        echo "package-web-dist.sh: missing browser asset $asset" >&2
        exit 1
    fi
done

mkdir -p "$out_dir"
# dist/ unpacks as dist/, ready for `drover serve --ui-dir <dir>/dist`; fixed owner and mtime keep it reproducible.
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$(git -C "$source_dir" log -1 --format=%ct)" \
    -C "$source_dir" -cf - dist | gzip -n > "$out_dir/drover-ui-dist.tar.gz"
(cd "$out_dir" && sha256sum drover-ui-dist.tar.gz > SHA256SUMS.web)
