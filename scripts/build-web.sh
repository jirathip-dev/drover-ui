#!/usr/bin/env bash
# Build the Leptos CSR WebAssembly bundle (`crates/drover-web`) into `dist/`.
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
WASM_IN="${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release-wasm/${OUT_NAME}.wasm"
WASM_OUT="${OUT_DIR}/${OUT_NAME}_bg.wasm"
JS_OUT="${OUT_DIR}/${OUT_NAME}.js"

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
