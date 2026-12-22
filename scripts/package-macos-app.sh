#!/usr/bin/env bash
# Bundles a compiled drover-desktop binary into Drover.app (with Info.plist and horse Drover.icns),
# optionally signs with Developer ID (MACOS_CERT_P12 / MACOS_CERT_PASSWORD) and notarizes +
# staples with App Store Connect API credentials (ASC_KEY_ID / ASC_ISSUER_ID / ASC_KEY_P8),
# and emits:
#   <out-dir>/Drover-<tag>-aarch64.app.tar.gz
#   <out-dir>/Drover-<tag>-aarch64.dmg
#   <out-dir>/SHA256SUMS.macos
#
# Usage:
#   scripts/package-macos-app.sh --binary PATH --tag TAG --version VERSION --out-dir DIR [--build-number NUM] [--bundle-id ID] [--require-signing]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
icon_png="$root/apple/App/Drover/Assets.xcassets/AppIcon.appiconset/icon-1024.png"
binary=""
tag=""
version="0.1.0"
build_number="${GITHUB_RUN_NUMBER:-1}"
out_dir=""
bundle_id="${MACOS_BUNDLE_IDENTIFIER:-com.jirathip.drover.desktop}"
require_signing="false"

while (($#)); do
    case "$1" in
        --binary) binary="${2:?--binary needs a path}"; shift ;;
        --tag) tag="${2:?--tag needs a release tag}"; shift ;;
        --version) version="${2:?--version needs a version}"; shift ;;
        --build-number) build_number="${2:?--build-number needs a build number}"; shift ;;
        --out-dir) out_dir="${2:?--out-dir needs a directory}"; shift ;;
        --bundle-id) bundle_id="${2:?--bundle-id needs a bundle identifier}"; shift ;;
        --require-signing) require_signing="true" ;;
        -h | --help) sed -n '2,12p' "$0"; exit 0 ;;
        *) echo "package-macos-app.sh: unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

if [[ -z "$binary" || -z "$tag" || -z "$out_dir" ]]; then
    echo "package-macos-app.sh: --binary, --tag, and --out-dir are required" >&2
    exit 2
fi
if [[ ! "$build_number" =~ ^[0-9]+(\.[0-9]+)*$ ]]; then
    echo "package-macos-app.sh: --build-number must be dot-separated integers (got: $build_number)" >&2
    exit 2
fi
if [[ "$require_signing" == "true" ]]; then
    missing_secrets=()
    [[ -n "${MACOS_CERT_P12:-}" ]] || missing_secrets+=(MACOS_CERT_P12)
    [[ -n "${MACOS_CERT_PASSWORD:-}" ]] || missing_secrets+=(MACOS_CERT_PASSWORD)
    [[ -n "${ASC_KEY_ID:-}" ]] || missing_secrets+=(ASC_KEY_ID)
    [[ -n "${ASC_ISSUER_ID:-}" ]] || missing_secrets+=(ASC_ISSUER_ID)
    [[ -n "${ASC_KEY_P8:-}" ]] || missing_secrets+=(ASC_KEY_P8)
    if ((${#missing_secrets[@]} > 0)); then
        echo "package-macos-app.sh: --require-signing requires signing and notarization secrets; missing: ${missing_secrets[*]}" >&2
        exit 1
    fi
fi
if [[ ! -f "$binary" ]]; then
    echo "package-macos-app.sh: binary not found: $binary" >&2
    exit 1
fi
if [[ ! -f "$icon_png" ]]; then
    echo "package-macos-app.sh: horse icon source not found: $icon_png" >&2
    exit 1
fi

tmp="$(mktemp -d)"
kc=""
default_kc=""
prev_kcs=()

cleanup() {
    local status=$?
    if [[ -n "$kc" && -f "$kc" ]]; then
        security delete-keychain "$kc" 2>/dev/null || true
    fi
    if [[ -n "$default_kc" ]]; then
        security default-keychain -d user -s "$default_kc" 2>/dev/null || true
    fi
    if ((${#prev_kcs[@]} > 0)); then
        security list-keychains -d user -s "${prev_kcs[@]}" 2>/dev/null || true
    fi
    rm -rf "${tmp:?}"
    exit "$status"
}
trap cleanup EXIT

mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"

stage="$tmp/bundle"
app="$stage/Drover.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

cp "$binary" "$app/Contents/MacOS/drover-desktop"
chmod 755 "$app/Contents/MacOS/drover-desktop"
printf 'APPL????' > "$app/Contents/PkgInfo"

echo "==> Generating horse Drover.icns"
iconset="$tmp/Drover.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" "$icon_png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" "$icon_png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
cp "$root/dist/favicon-light.png" "$iconset/icon_16x16.png"
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Drover.icns"

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>CFBundleDevelopmentRegion</key>
	<string>en</string>
	<key>CFBundleDisplayName</key>
	<string>Drover</string>
	<key>CFBundleExecutable</key>
	<string>drover-desktop</string>
	<key>CFBundleIconFile</key>
	<string>Drover</string>
	<key>CFBundleIdentifier</key>
	<string>${bundle_id}</string>
	<key>CFBundleInfoDictionaryVersion</key>
	<string>6.0</string>
	<key>CFBundleName</key>
	<string>Drover</string>
	<key>CFBundlePackageType</key>
	<string>APPL</string>
	<key>CFBundleShortVersionString</key>
	<string>${version}</string>
	<key>CFBundleVersion</key>
	<string>${build_number}</string>
	<key>DroverReleaseTag</key>
	<string>${tag}</string>
	<key>LSApplicationCategoryType</key>
	<string>public.app-category.developer-tools</string>
	<key>LSMinimumSystemVersion</key>
	<string>14.0</string>
	<key>NSHighResolutionCapable</key>
	<true/>
	<key>NSSupportsAutomaticGraphicsSwitching</key>
	<true/>
	<key>NSAppTransportSecurity</key>
	<dict>
		<key>NSAllowsLocalNetworking</key>
		<true/>
	</dict>
</dict>
</plist>
EOF

sign_identity=""
if [[ -n "${MACOS_CERT_P12:-}" && -n "${MACOS_CERT_PASSWORD:-}" ]]; then
    echo "==> Importing Developer ID certificate into ephemeral keychain"
    default_kc="$(security default-keychain -d user | tr -d '" ')"
    while IFS= read -r line; do
        line="$(printf '%s' "$line" | tr -d '" ')"
        [[ -n "$line" ]] && prev_kcs+=("$line")
    done < <(security list-keychains -d user)

    kc="$tmp/signing.keychain-db"
    kcpw="$(openssl rand -hex 16)"
    security create-keychain -p "$kcpw" "$kc"
    security set-keychain-settings -lut 3600 "$kc"
    security unlock-keychain -p "$kcpw" "$kc"
    security list-keychains -d user -s "$kc" "${prev_kcs[@]}"
    security default-keychain -d user -s "$kc"

    cert_p12="$tmp/cert.p12"
    (umask 077 && printf '%s' "$MACOS_CERT_P12" | base64 --decode > "$cert_p12")
    security import "$cert_p12" -k "$kc" -P "$MACOS_CERT_PASSWORD" \
        -T /usr/bin/codesign -T /usr/bin/security >/dev/null
    security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$kcpw" "$kc" >/dev/null

    sign_identity="$(security find-identity -v -p codesigning "$kc" \
        | sed -n 's/.*"\(Developer ID Application:[^"]*\)".*/\1/p' | head -n 1)"
    if [[ -z "$sign_identity" ]]; then
        echo "package-macos-app.sh: no Developer ID Application identity found in MACOS_CERT_P12" >&2
        exit 1
    fi

    echo "==> Signing Drover.app with $sign_identity"
    codesign --force --options runtime --timestamp --sign "$sign_identity" \
        "$app/Contents/MacOS/drover-desktop"
    codesign --force --options runtime --timestamp --sign "$sign_identity" "$app"
    codesign --verify --deep --strict --verbose=2 "$app"
else
    if [[ "$require_signing" == "true" ]]; then
        echo "package-macos-app.sh: --require-signing set but MACOS_CERT_P12/MACOS_CERT_PASSWORD missing" >&2
        exit 1
    fi
    echo "==> MACOS_CERT_P12/MACOS_CERT_PASSWORD not set; skipping codesign (fork/local unsigned build)"
fi

notary_key=""
if [[ -n "$sign_identity" && -n "${ASC_KEY_ID:-}" && -n "${ASC_ISSUER_ID:-}" && -n "${ASC_KEY_P8:-}" ]]; then
    notary_key="$tmp/AuthKey.p8"
    if [[ "$ASC_KEY_P8" == *"-----BEGIN"* ]]; then
        (umask 077 && printf '%s\n' "$ASC_KEY_P8" > "$notary_key")
    else
        (umask 077 && printf '%s' "$ASC_KEY_P8" | base64 --decode > "$notary_key")
    fi

    echo "==> Notarizing and stapling Drover.app"
    app_zip="$tmp/Drover-notary.zip"
    ditto -c -k --keepParent "$app" "$app_zip"
    xcrun notarytool submit "$app_zip" \
        --key "$notary_key" \
        --key-id "$ASC_KEY_ID" \
        --issuer "$ASC_ISSUER_ID" \
        --wait
    xcrun stapler staple "$app"
    xcrun stapler validate "$app"
else
    if [[ "$require_signing" == "true" ]]; then
        echo "package-macos-app.sh: --require-signing set but Developer ID signing or ASC_KEY_* notarization secrets missing" >&2
        exit 1
    fi
    echo "==> Skipping Drover.app notarization (requires Developer ID signing + ASC_KEY_* secrets)"
fi

tarball_name="Drover-${tag}-aarch64.app.tar.gz"
dmg_name="Drover-${tag}-aarch64.dmg"
tarball_path="$out_dir/$tarball_name"
dmg_path="$out_dir/$dmg_name"

echo "==> Packaging $tarball_name"
COPYFILE_DISABLE=1 tar -C "$stage" -czf "$tarball_path" Drover.app

echo "==> Creating $dmg_name"
dmg_stage="$tmp/dmg"
mkdir -p "$dmg_stage"
ditto "$app" "$dmg_stage/Drover.app"
ln -s /Applications "$dmg_stage/Applications"
hdiutil create -volname "Drover" -srcfolder "$dmg_stage" -ov -format UDZO "$dmg_path" >/dev/null

if [[ -n "$sign_identity" ]]; then
    echo "==> Signing $dmg_name"
    codesign --force --timestamp --sign "$sign_identity" "$dmg_path"
    codesign --verify --verbose=2 "$dmg_path"
elif [[ "$require_signing" == "true" ]]; then
    echo "package-macos-app.sh: --require-signing set but DMG was not signed" >&2
    exit 1
fi

if [[ -n "$notary_key" ]]; then
    echo "==> Notarizing and stapling $dmg_name"
    xcrun notarytool submit "$dmg_path" \
        --key "$notary_key" \
        --key-id "$ASC_KEY_ID" \
        --issuer "$ASC_ISSUER_ID" \
        --wait
    xcrun stapler staple "$dmg_path"
    xcrun stapler validate "$dmg_path"
elif [[ "$require_signing" == "true" ]]; then
    echo "package-macos-app.sh: --require-signing set but DMG was not notarized" >&2
    exit 1
fi

echo "==> Writing SHA256SUMS.macos"
(
    cd "$out_dir"
    shasum -a 256 "$dmg_name" "$tarball_name" > SHA256SUMS.macos
    cat SHA256SUMS.macos
)
