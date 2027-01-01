#!/usr/bin/env bash
# Builds drover-ffi for Apple and writes the `DroverFFI` Swift package artifacts into apple/DroverFFI:
#   DroverFFIRust.xcframework         static library for macOS (arm64 + x86_64), iOS device, and iOS Simulator (arm64)
#   Sources/DroverFFI/drover_ffi.swift UniFFI 0.33 Swift 6 bindings generated from the same build
#   Sources/DroverFFI/drover_ffi_wire.swift the `Codable` types and functions that cross as JSON
# Both outputs are generated (git-ignored); rerun after any change to the Rust crates it builds.
#
# Usage: scripts/build-apple-ffi.sh [--release] [--platforms macos,ios,ios-sim]
#   --release     optimized libraries (default: debug)
#   --platforms   comma-separated slices (default: macos,ios,ios-sim)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
pkg="$root/apple/DroverFFI"
profile=debug
cargo_profile=()
platforms="macos,ios,ios-sim"

while (($#)); do
    case "$1" in
        --release) profile=release; cargo_profile=(--release) ;;
        --platforms) platforms="${2:?--platforms needs a list}"; shift ;;
        -h | --help) sed -n '2,10p' "$0"; exit 0 ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

targets_for() {
    case "$1" in
        macos) echo "aarch64-apple-darwin x86_64-apple-darwin" ;;
        ios) echo "aarch64-apple-ios" ;;
        ios-sim) echo "aarch64-apple-ios-sim" ;;
        *) echo "unknown platform: $1 (macos, ios, ios-sim)" >&2; exit 2 ;;
    esac
}

IFS=, read -r -a wanted <<<"$platforms"
for platform in "${wanted[@]}"; do
    for target in $(targets_for "$platform"); do
        if ! rustup target list --installed | grep -qx "$target"; then
            echo "missing Rust target $target: rustup target add $target" >&2
            exit 1
        fi
    done
done

export MACOSX_DEPLOYMENT_TARGET=15.0 IPHONEOS_DEPLOYMENT_TARGET=18.0

cd "$root"
host="$(rustc -vV | sed -n 's/^host: //p')"
work="$root/target/apple-ffi/$profile"
rm -rf "$work"
mkdir -p "$work/headers"

for platform in "${wanted[@]}"; do
    for target in $(targets_for "$platform"); do
        echo "==> drover-ffi for $target ($profile)"
        cargo build -p drover-ffi --lib --target "$target" ${cargo_profile[@]+"${cargo_profile[@]}"}
    done
done
cargo build -p drover-ffi --lib ${cargo_profile[@]+"${cargo_profile[@]}"}

echo "==> Swift 6 bindings"
cargo run -q -p drover-ffi --features bindgen --bin uniffi-bindgen -- generate \
    --library "$root/target/$profile/libdrover_ffi.dylib" --language swift --out-dir "$work/gen"
cargo run -q -p drover-ffi --features bindgen --bin uniffi-bindgen -- wire "$work/gen/drover_ffi_wire.swift"
cp "$work/gen/drover_ffiFFI.h" "$work/headers/"
cp "$work/gen/drover_ffiFFI.modulemap" "$work/headers/module.modulemap"

libraries=()
for platform in "${wanted[@]}"; do
    read -r -a targets <<<"$(targets_for "$platform")"
    out="$work/$platform/libdrover_ffi.a"
    mkdir -p "$work/$platform"
    inputs=()
    for target in "${targets[@]}"; do inputs+=("$root/target/$target/$profile/libdrover_ffi.a"); done
    if ((${#inputs[@]} > 1)); then lipo -create "${inputs[@]}" -output "$out"; else cp "${inputs[0]}" "$out"; fi
    libraries+=(-library "$out" -headers "$work/headers")
done

echo "==> DroverFFIRust.xcframework"
rm -rf "$pkg/DroverFFIRust.xcframework"
mkdir -p "$pkg/Sources/DroverFFI"
xcodebuild -create-xcframework "${libraries[@]}" -output "$pkg/DroverFFIRust.xcframework" >/dev/null
cp "$work/gen/drover_ffi.swift" "$work/gen/drover_ffi_wire.swift" "$pkg/Sources/DroverFFI/"
echo "==> $pkg ready (host $host)"
