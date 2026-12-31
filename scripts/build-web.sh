#!/usr/bin/env bash
# Build the Leptos CSR WebAssembly bundle (`crates/drover-web`) into `dist/`.
#
#   scripts/build-web.sh            rebuild every generated file of the bundle
#   scripts/build-web.sh --resolve  in a merge that conflicts only in those files: rebuild them from a private copy
#                                   of the staged source and stage them. Refuses while another file differs from what
#                                   is staged, or when what is staged changes during the build.
#
# Requires:
#   - rustup target add wasm32-unknown-unknown
#   - wasm-bindgen-cli matching Cargo.toml (0.2.130)
#   - wasm-opt (from binaryen)
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

REQUIRED_BINDGEN="0.2.130"
OUT_DIR="dist"
OUT_NAME="drover_web"
WASM_IN="target/wasm32-unknown-unknown/release-wasm/${OUT_NAME}.wasm"
WASM_OUT="${OUT_DIR}/${OUT_NAME}_bg.wasm"
JS_OUT="${OUT_DIR}/${OUT_NAME}.js"
GENERATED=("${JS_OUT}" "${WASM_OUT}" "${OUT_DIR}/build-id.txt")
RESOLVE=false

case "${1:-}" in
  "") ;;
  --resolve) RESOLVE=true ;;
  *) echo "usage: scripts/build-web.sh [--resolve]" >&2; exit 2 ;;
esac

# The merge commits the index, so a resolved bundle is built from a copy of the index and never from the working tree,
# where a file can change and change back while the compiler reads it. The working tree must still match what is staged,
# since that is what the next build and the checks read. `.drover/` holds local notes and is no build input.
SOURCE=(. ":(exclude).drover" "${GENERATED[@]/#/:(exclude)}")
staged_source() { git ls-files --stage -- "${SOURCE[@]}"; }

require_staged() {
  "$RESOLVE" || return 0
  local unstaged staged_now
  staged_now="$(staged_source)"
  if [ "$staged_now" != "$STAGED_BEFORE" ]; then
    echo "error: the staged source changed during the build: run this again" >&2
    exit 1
  fi
  unstaged="$(git diff --name-only -- "${SOURCE[@]}" && git ls-files --others --exclude-standard -- "${SOURCE[@]}")"
  [ -n "$unstaged" ] || return 0
  echo "error: these files differ from what is staged: stage them or set them aside and run this again" >&2
  printf '%s\n' "$unstaged" >&2
  exit 1
}

if "$RESOLVE"; then
  SNAPSHOT="$(mktemp -d "${TMPDIR:-/tmp}/drover-web.XXXXXX")"
  trap 'rm -rf "$SNAPSHOT"' EXIT
  cp "$(git rev-parse --git-path index)" "$SNAPSHOT/index"
  STAGED_BEFORE="$(GIT_INDEX_FILE="$SNAPSHOT/index" staged_source)"
  conflicts="$(git diff --name-only --diff-filter=U)"
  if [ -z "$conflicts" ]; then
    echo "error: no conflicted file to resolve" >&2
    exit 1
  fi
  while IFS= read -r file; do
    case " ${GENERATED[*]} " in
      *" $file "*) ;;
      *) echo "error: $file is not generated: resolve it by hand, stage it and run this again" >&2; exit 1 ;;
    esac
  done <<< "$conflicts"
fi
require_staged

if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "error: wasm-bindgen not found (install: cargo install --locked wasm-bindgen-cli@${REQUIRED_BINDGEN})" >&2
  exit 1
fi

GOT_BINDGEN="$(wasm-bindgen --version | awk '{print $2}')"
if [ "$GOT_BINDGEN" != "$REQUIRED_BINDGEN" ]; then
  echo "error: wasm-bindgen ${GOT_BINDGEN} != required ${REQUIRED_BINDGEN} (install: cargo install --locked wasm-bindgen-cli@${REQUIRED_BINDGEN})" >&2
  exit 1
fi

if ! command -v wasm-opt >/dev/null 2>&1; then
  echo "error: wasm-opt not found (install binaryen: brew install binaryen / apt install binaryen)" >&2
  exit 1
fi

echo "==> Writing the design tokens"
node scripts/design.mjs --write
require_staged

if "$RESOLVE"; then
  echo "==> Copying the staged source"
  GIT_INDEX_FILE="$SNAPSHOT/index" git checkout-index --all --prefix="$SNAPSHOT/source/"
  cd "$SNAPSHOT/source"
  node scripts/design.mjs
fi

# Cargo takes a build of another checkout for this one when both share a target directory, so a shared one is not used.
export CARGO_TARGET_DIR="$PWD/target" CARGO_BUILD_BUILD_DIR="$PWD/target"

echo "==> Building crates/drover-web (wasm32-unknown-unknown, profile=release-wasm)"
cargo build --target wasm32-unknown-unknown --profile release-wasm -p drover-web --locked

echo "==> Generating wasm-bindgen JS glue into ${OUT_DIR}/"
wasm-bindgen \
  --target web \
  --out-dir "${OUT_DIR}" \
  --out-name "${OUT_NAME}" \
  --no-typescript \
  "${WASM_IN}"

echo "==> Optimizing WASM with wasm-opt -Oz"
wasm-opt --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext -Oz -o "${WASM_OUT}" "${WASM_OUT}"

# Auto-invoke the generated default initializer so dist/index.html stays 100% CSP-clean
# (`default-src 'self'`, zero inline <script> and zero hand-written JS).
if grep -qE '^export (default __wbg_init|\{[^}]*__wbg_init as default[^}]*\});' "${JS_OUT}"; then
  printf '\nvoid __wbg_init();\n' >> "${JS_OUT}"
else
  echo "error: unexpected wasm-bindgen output in ${JS_OUT}: missing __wbg_init default export" >&2
  exit 1
fi

WASM_RAW="$(wc -c < "${WASM_OUT}" | tr -d ' ')"
WASM_GZ="$(gzip -c -9 "${WASM_OUT}" | wc -c | tr -d ' ')"
JS_RAW="$(wc -c < "${JS_OUT}" | tr -d ' ')"
JS_GZ="$(gzip -c -9 "${JS_OUT}" | wc -c | tr -d ' ')"

echo "==> Built ${WASM_OUT}: ${WASM_RAW} B raw / ${WASM_GZ} B gzip"
echo "==> Built ${JS_OUT}: ${JS_RAW} B raw / ${JS_GZ} B gzip"

# Flat paths are required by Drover. Build IDs change only with actual browser artifacts.
node scripts/web-id.mjs --write

if "$RESOLVE"; then
  cd "$ROOT"
  require_staged
  for file in "${GENERATED[@]}"; do cp "$SNAPSHOT/source/$file" "$file"; done
  git add -- "${GENERATED[@]}"
  echo "==> Resolved ${GENERATED[*]}"
fi
