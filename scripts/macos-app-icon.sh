#!/usr/bin/env bash
# Builds the macOS app icon resources for Drover.app into <resources-dir>:
#   Drover.icns  light Whisper artwork + the dedicated light 16px mark (CFBundleIconFile; macOS 14-25)
#   Assets.car   Icon Composer icon "AppIcon" with the light Whisper artwork and its dark variant as
#                the dark-appearance specialization (CFBundleIconName; macOS 26+), so the OS picks
#                the launcher artwork from the system appearance, independent of the app's own
#                appearance setting.
# The dark rendition is verified in the compiled catalog; the script fails if it is missing.
#
# Usage: scripts/macos-app-icon.sh <resources-dir>
# Needs Xcode 26 or newer (actool with Icon Composer `.icon` support).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
iconset_dir="$root/apple/App/Drover/Assets.xcassets/AppIcon.appiconset"
light_png="$iconset_dir/icon-1024.png"
dark_png="$iconset_dir/icon-dark.png"
light_mark="$root/dist/favicon-light.png"

resources="${1:?usage: scripts/macos-app-icon.sh <resources-dir>}"
for f in "$light_png" "$dark_png" "$light_mark"; do
    [[ -f "$f" ]] || { echo "macos-app-icon.sh: icon source not found: $f" >&2; exit 1; }
done
mkdir -p "$resources"

tmp="$(mktemp -d)"
trap 'rm -rf "${tmp:?}"' EXIT

# Legacy .icns fallback (light artwork; dedicated 16px mark at 16x16@1x).
iconset="$tmp/Drover.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" "$light_png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" "$light_png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
cp "$light_mark" "$iconset/icon_16x16.png"
iconutil -c icns "$iconset" -o "$resources/Drover.icns"

# Icon Composer icon with an OS-controlled dark appearance. macOS asset-catalog app icons ignore
# luminosity appearances, so the dark variant must come from a `.icon` bundle.
icon="$tmp/AppIcon.icon"
mkdir -p "$icon/Assets"
cp "$light_png" "$icon/Assets/light.png"
cp "$dark_png" "$icon/Assets/dark.png"
cat > "$icon/icon.json" <<'EOF'
{
  "fill" : "none",
  "groups" : [
    {
      "layers" : [
        {
          "glass" : false,
          "image-name-specializations" : [
            { "value" : "light.png" },
            { "appearance" : "dark", "value" : "dark.png" }
          ],
          "name" : "Whisper"
        }
      ],
      "shadow" : { "kind" : "none", "opacity" : 0 },
      "translucency" : { "enabled" : false, "value" : 0 }
    }
  ],
  "supported-platforms" : {
    "squares" : [ "macOS" ]
  }
}
EOF
compiled="$tmp/compiled"
mkdir -p "$compiled"
if ! xcrun actool "$icon" --compile "$compiled" --platform macosx --minimum-deployment-target 14.0 \
    --app-icon AppIcon --output-partial-info-plist "$tmp/partial.plist" >"$tmp/actool.log" 2>&1 \
    || [[ ! -f "$compiled/Assets.car" ]]; then
    cat "$tmp/actool.log" >&2
    echo "macos-app-icon.sh: actool could not compile AppIcon.icon (needs Xcode 26+; got: $(xcodebuild -version 2>/dev/null | head -1))" >&2
    exit 1
fi

# Verify the compiled catalog maps the dark system appearance to the dark artwork and the light
# appearance to the light artwork.
xcrun assetutil --info "$compiled/Assets.car" > "$tmp/info.json"
python3 -I - "$tmp/info.json" <<'EOF'
import json, sys
rows = json.load(open(sys.argv[1]))[1:]
groups = {
    r.get("Appearance"): {layer.get("Name") for layer in r.get("Layers", [])}
    for r in rows
    if r.get("AssetType") == "IconGroup"
}
want = {"NSAppearanceNameAqua": "AppIcon_Assets/light", "NSAppearanceNameDarkAqua": "AppIcon_Assets/dark"}
bad = [f"{ap} -> {sorted(groups.get(ap, []))} (want {name})" for ap, name in want.items() if name not in groups.get(ap, set())]
if bad:
    sys.exit("macos-app-icon.sh: compiled AppIcon is missing an appearance: " + "; ".join(bad))
EOF
cp "$compiled/Assets.car" "$resources/Assets.car"
echo "macos-app-icon.sh: wrote Drover.icns and Assets.car (AppIcon light + dark) to $resources"
