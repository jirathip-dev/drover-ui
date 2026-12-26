#!/usr/bin/env bash
# Builds and exports the iOS/iPadOS Drover archive using App Store Connect cloud signing,
# uploading to TestFlight only when TESTFLIGHT_UPLOAD=true.
set -euo pipefail

pbx="apple/App/Drover.xcodeproj/project.pbxproj"
if [ ! -f "$pbx" ]; then
  echo "error: $pbx not found" >&2
  exit 1
fi

: "${ASC_KEY_ID:?}" "${ASC_ISSUER_ID:?}" "${ASC_KEY_P8:?}"
upload=${TESTFLIGHT_UPLOAD:-false}
case "$upload" in
  true | false) ;;
  *) echo "error: TESTFLIGHT_UPLOAD must be true or false (got: $upload)" >&2; exit 2 ;;
esac

tmp=$(mktemp -d)
export ASC_KEY_PATH="$tmp/AuthKey.p8"
LOG="$tmp/xcodebuild.log"
touch "$LOG"
kc=""
default_kc=""
prev_kcs=()
export_stage=""
bundle=""
archiving=false
certs_before="$tmp/certificates-before.json"

explain() {
  local errors
  errors=$(grep -F 'error: ' "$LOG" || true)
  # At the limit Xcode also reports "No profiles for", which is only a result of it.
  if grep -qi 'maximum number of certificates' <<< "$errors"; then
    echo "error: The Apple account has no room for another certificate. Revoke old development certificates marked \"Created via API\" at https://developer.apple.com/account/resources/certificates/list, then rerun." >&2
  elif grep -qiE 'No profiles for|provisioning profile.*(app groups?|application-groups|aps-environment|push notifications)' <<< "$errors"; then
    echo "error: Signing could not use the App Group or push entitlement. Create the App Group group.$bundle and assign it to $bundle and $bundle.widgets in Certificates, Identifiers & Profiles." >&2
  fi
  if grep -qiE 'cloud signing permission|no signing certificate|not have permission' <<< "$errors"; then
    echo "error: The App Store Connect API key cannot cloud-sign. Give the key the Admin role (App Store Connect -> Users and Access -> Integrations -> Team Keys)." >&2
  fi
}

api() {
  curl -gsS --fail-with-body \
    -H "Authorization: Bearer $token" \
    -H 'Content-Type: application/json' \
    "https://api.appstoreconnect.apple.com/v1/$1" "${@:2}"
}

# Fails on a second page, because an incomplete list could make an older certificate look new.
list_certificates() {
  api "certificates?limit=200&fields[certificates]=serialNumber,certificateType" --retry 3 --max-time 60 -o "$tmp/certificates.json" &&
    jq -e 'if .links.next then error("more than one page of certificates") else
      [.data[] | {id, type: .attributes.certificateType, serial: (.attributes.serialNumber // "" | ascii_upcase | sub("^0+"; ""))}] end' "$tmp/certificates.json"
}

# Xcode makes a development certificate for each archive, and its private key is lost with the temporary keychain.
revoke_own_certificates() {
  local line pem="" serial serials="" ids id
  [ "$archiving" = true ] && [ -n "$kc" ] && [ -f "$kc" ] || return 0
  if [ ! -s "$certs_before" ]; then
    echo "warning: The certificates in the Apple account could not be read before the archive, so this run revokes none. Look for a new development certificate marked \"Created via API\" at developer.apple.com." >&2
    return 0
  fi
  while IFS= read -r line; do
    pem+="$line"$'\n'
    if [ "$line" = "-----END CERTIFICATE-----" ]; then
      serial=$(openssl x509 -noout -serial <<< "$pem") || return 1
      serials+="${serial#serial=} "
      pem=""
    fi
  done < <(security find-certificate -a -c "Apple Development" -p "$kc")
  if [ -z "$serials" ]; then
    echo "no Apple Development certificate in this run's keychain, nothing to revoke"
    return 0
  fi
  # The first token can expire during the build.
  token=$(swift scripts/asc-token.swift) || return 1
  list_certificates > "$tmp/certificates-after.json" || return 1
  ids=$(jq -r --arg serials "$serials" --slurpfile before "$certs_before" '
    ($serials | ascii_upcase | split(" ") | map(sub("^0+"; "")) | map(select(. != ""))) as $own
    | .[]
    | select(.type | IN("DEVELOPMENT", "IOS_DEVELOPMENT", "MAC_APP_DEVELOPMENT"))
    | select(.serial | IN($own[]))
    | select(.id as $id | .serial as $serial | $before[0] | any(.id == $id or .serial == $serial) | not)
    | .id' "$tmp/certificates-after.json") || return 1
  if [ -z "$ids" ]; then
    echo "the Apple account lists no new development certificate from this run, nothing to revoke"
  fi
  for id in $ids; do
    if api "certificates/$id" -X DELETE --retry 3 --max-time 60 >&2; then
      echo "revoked development certificate $id, made by this run"
    else
      echo "warning: Could not revoke development certificate $id, made by this run. Revoke it at developer.apple.com." >&2
    fi
  done
}

cleanup() {
  local status=$?
  [ "$status" = 0 ] || explain || true
  revoke_own_certificates ||
    echo "warning: Could not look up the development certificate this run made, so it was not revoked. Revoke it at developer.apple.com." >&2
  if [ -n "$kc" ] && [ -f "$kc" ]; then
    security delete-keychain "$kc" 2>/dev/null || true
  fi
  if [ -n "$default_kc" ]; then
    security default-keychain -d user -s "$default_kc" 2>/dev/null || true
  fi
  if [ "${#prev_kcs[@]}" -gt 0 ]; then
    security list-keychains -d user -s "${prev_kcs[@]}" 2>/dev/null || true
  fi
  if [ -n "$export_stage" ] && [ -d "$export_stage" ]; then
    rm -rf -- "$export_stage"
  fi
  rm -rf "${tmp:?}"
  exit "$status"
}
trap cleanup EXIT

if [ -n "${GITHUB_ACTIONS:-}" ]; then
  default_kc=$(security default-keychain -d user | tr -d '" ')
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '" ')
    [ -n "$line" ] && prev_kcs+=("$line")
  done < <(security list-keychains -d user)
  kc="$tmp/build.keychain-db"
  kcpw=$(openssl rand -hex 16)
  security create-keychain -p "$kcpw" "$kc"
  security set-keychain-settings -lut 3600 "$kc"
  security unlock-keychain -p "$kcpw" "$kc"
  security list-keychains -d user -s "$kc" "${prev_kcs[@]}"
  security default-keychain -d user -s "$kc"
fi

if [[ "$ASC_KEY_P8" == *"-----BEGIN"* ]]; then
  (umask 077 && printf '%s\n' "$ASC_KEY_P8" > "$ASC_KEY_PATH")
else
  (umask 077 && printf '%s' "$ASC_KEY_P8" | base64 --decode > "$ASC_KEY_PATH")
fi
token=$(swift scripts/asc-token.swift)

bundle=$(sed -n 's/.*PRODUCT_BUNDLE_IDENTIFIER = \(.*\);/\1/p' "$pbx" | tr -d '"' | head -1)
version=$(sed -n 's/.*MARKETING_VERSION = \(.*\);/\1/p' "$pbx" | tr -d '"' | head -1)
if [ -z "$bundle" ] || [ -z "$version" ]; then
  echo "error: could not read PRODUCT_BUNDLE_IDENTIFIER and MARKETING_VERSION from $pbx" >&2
  exit 1
fi

seed_from() {
  jq -r --arg b "$bundle" '[.data] | flatten | map(select(.attributes.identifier == $b))[0].attributes.seedId // empty'
}

seed=$(api "bundleIds?filter[identifier]=$bundle&fields[bundleIds]=identifier,seedId" | seed_from)
if [ -z "$seed" ]; then
  body=$(jq -n --arg b "$bundle" '{data: {type: "bundleIds", attributes: {identifier: $b, name: "Drover", platform: "IOS"}}}')
  seed=$(api bundleIds -X POST -d "$body" | seed_from)
  echo "registered bundle id $bundle"
fi

# Bundle seedId is the App ID prefix (usually, but not always, the team ID); allow APPLE_TEAM_ID to override.
team="${APPLE_TEAM_ID:-$seed}"
if [ -z "$team" ]; then
  echo "error: could not determine DEVELOPMENT_TEAM (set APPLE_TEAM_ID or ensure bundle id $bundle has a seedId)" >&2
  exit 1
fi

# The app and its widget extension each need an App ID with the capabilities their entitlements name.
enable() {
  local id=$1 rid body capability
  shift
  rid=$(api "bundleIds?filter[identifier]=$id&fields[bundleIds]=identifier" | jq -r --arg b "$id" '.data | map(select(.attributes.identifier == $b))[0].id // empty')
  if [ -z "$rid" ]; then
    body=$(jq -n --arg b "$id" '{data: {type: "bundleIds", attributes: {identifier: $b, name: ($b | gsub("\\."; " ")), platform: "IOS"}}}')
    rid=$(api bundleIds -X POST -d "$body" | jq -r '.data.id')
    echo "registered bundle id $id"
  fi
  for capability in "$@"; do
    if ! api "bundleIds/$rid/bundleIdCapabilities" | jq -e --arg c "$capability" '.data | any(.attributes.capabilityType == $c)' > /dev/null; then
      body=$(jq -n --arg r "$rid" --arg c "$capability" '{data: {type: "bundleIdCapabilities", attributes: {capabilityType: $c}, relationships: {bundleId: {data: {type: "bundleIds", id: $r}}}}}')
      api bundleIdCapabilities -X POST -d "$body" > /dev/null
      echo "enabled $capability on $id"
    fi
  done
}
enable "$bundle" APP_GROUPS PUSH_NOTIFICATIONS
enable "$bundle.widgets" APP_GROUPS

app=$(api "apps?filter[bundleId]=$bundle&fields[apps]=bundleId" | jq -r --arg b "$bundle" '.data | map(select(.attributes.bundleId == $b))[0].id // empty')
if [ -z "$app" ]; then
  echo "error: No App Store Connect app for $bundle. Create it once in App Store Connect (Apps -> + -> New App) with bundle id $bundle, then rerun this workflow." >&2
  exit 1
fi

if [ -n "${BUILD_NUMBER:-}" ]; then
  build="$BUILD_NUMBER"
else
  latest=$(api "builds?filter[app]=$app&filter[preReleaseVersion.platform]=IOS&sort=-uploadedDate&limit=1&fields[builds]=version" | jq -r '.data[0].attributes.version // "0"')
  if [[ "$latest" =~ ^[0-9]+$ ]]; then
    build=$((10#$latest + 1))
  elif [[ "$latest" =~ ^([0-9]+(\.[0-9]+)*)\.([0-9]+)$ ]]; then
    build="${BASH_REMATCH[1]}.$((10#${BASH_REMATCH[3]} + 1))"
  else
    echo "error: unexpected latest TestFlight build version '$latest' (expected integer or dot-separated integers); set BUILD_NUMBER explicitly" >&2
    exit 1
  fi
fi

if [ -n "$kc" ]; then
  list_certificates > "$certs_before" || rm -f "$certs_before"
fi
archiving=true
(
  cd apple/App
  xcodebuild archive -skipMacroValidation -project Drover.xcodeproj -scheme Drover \
    -destination 'generic/platform=iOS' \
    -archivePath "$tmp/Drover.xcarchive" \
    -allowProvisioningUpdates \
    -authenticationKeyPath "$ASC_KEY_PATH" \
    -authenticationKeyID "$ASC_KEY_ID" \
    -authenticationKeyIssuerID "$ASC_ISSUER_ID" \
    DEVELOPMENT_TEAM="$team" \
    CODE_SIGN_STYLE=Automatic \
    CURRENT_PROJECT_VERSION="$build" \
    INFOPLIST_KEY_ITSAppUsesNonExemptEncryption=NO 2>&1 | tee -a "$LOG"
)

dest="export"
if [ "$upload" = true ]; then
  dest="upload"
fi

cat > "$tmp/export.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>$dest</string>
  <key>signingStyle</key><string>automatic</string>
  <key>teamID</key><string>$team</string>
  <key>manageAppVersionAndBuildNumber</key><false/>
</dict></plist>
EOF

xcodebuild -exportArchive \
  -archivePath "$tmp/Drover.xcarchive" \
  -exportOptionsPlist "$tmp/export.plist" \
  -exportPath "$tmp/export" \
  -allowProvisioningUpdates \
  -authenticationKeyPath "$ASC_KEY_PATH" \
  -authenticationKeyID "$ASC_KEY_ID" \
  -authenticationKeyIssuerID "$ASC_ISSUER_ID" 2>&1 | tee -a "$LOG"

if [ "$upload" = true ]; then
  echo "drover $version ($build) uploaded to TestFlight: https://appstoreconnect.apple.com/apps/$app/testflight/ios"
else
  export_dir="${EXPORT_DIR:-target/testflight-export}"
  while [ "${#export_dir}" -gt 1 ] && [ "${export_dir%/}" != "$export_dir" ]; do
    export_dir="${export_dir%/}"
  done
  if [ -z "$export_dir" ] || [ "$export_dir" = "/" ]; then
    echo "error: invalid EXPORT_DIR '$export_dir'" >&2
    exit 2
  fi
  case "$export_dir" in
    -*) export_dir="./$export_dir" ;;
  esac
  if [ -e "$export_dir" ] && [ ! -d "$export_dir" ]; then
    echo "error: EXPORT_DIR '$export_dir' exists and is not a directory" >&2
    exit 2
  fi
  mkdir -p -- "$export_dir"
  export_stage=$(mktemp -d "$export_dir/.drover-testflight-stage.XXXXXX")
  cp -R "$tmp/export/." "$export_stage/"
  shopt -s dotglob nullglob
  staged_items=("$export_stage"/*)
  shopt -u dotglob nullglob
  if [ "${#staged_items[@]}" -eq 0 ]; then
    echo "error: xcodebuild -exportArchive produced no artifacts in $tmp/export" >&2
    exit 1
  fi
  for staged in "${staged_items[@]}"; do
    name=$(basename -- "$staged")
    case "$name" in
      "" | "." | "..") continue ;;
    esac
    rm -rf -- "$export_dir/$name"
    mv -- "$staged" "$export_dir/$name"
  done
  rmdir -- "$export_stage"
  export_stage=""
  echo "drover $version ($build) built and exported to $export_dir, not uploaded"
fi
