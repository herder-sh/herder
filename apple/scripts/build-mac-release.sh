#!/usr/bin/env bash
# Builds the direct-download macOS app (herder-macOS-direct) for release and zips it into
# dist/herder-app-<version>-macos-arm64.zip, with a .sha256 beside it. The version is the herder
# crate's, as for the CLI release, and the build number too, which Sparkle compares.
#
# The app bundles the herder binary in Contents/Helpers, HERDER_BINARY (release.yml's
# aarch64-apple-darwin build) or else built here, and the LaunchAgent that runs it as the
# daemon (apple/LaunchAgent), and Sparkle's own command-line updater, sparkle-cli, built from the
# Sparkle the app resolves, which `herder update` runs to update the app (crates/herder/src/
# update/app.rs). With SPARKLE_PRIVATE_KEY set, the zip is signed for Sparkle and
# dist/appcast.xml offers it, at its GitHub Release asset, to the apps that check herder.sh.
#
# With APPLE_TEAM_ID, ASC_KEY_ID, ASC_ISSUER_ID and ASC_KEY_PATH (the App Store Connect key's
# .p8 file) set, and the team's Developer ID Application certificate in a keychain
# (import-mac-cert.sh), as in the release workflow, the app is signed with that certificate and
# a Developer ID provisioning profile, which developer-id-profile.py finds or creates through
# the key (Xcode's automatic signing asks for cloud signing, which this team may not use) and
# which grants the herder.sh associated domains passkeys need, then notarized and stapled. The
# build fails unless the app carries the team, its application identifier and associated domains,
# and Gatekeeper accepts it as notarized. Without APPLE_TEAM_ID, as from a fork, the app is
# ad-hoc signed, without associated domains, and cannot use a passkey (see apple/README.md).
# Needs what build-ffi.sh builds, XcodeGen, and Xcode with its Metal toolchain.
set -euo pipefail

cd "$(dirname "$0")/../.."
version=$(cargo metadata --no-deps --format-version 1 |
  jq -r '.packages[] | select(.name == "herder") | .version')
name="herder-app-$version-macos-arm64"
work=$(mktemp -d)
entitlements=apple/App/herder-direct.entitlements
build=(-quiet -skipPackagePluginValidation -project apple/herder.xcodeproj -scheme herder-macOS-direct
  -configuration Release -destination "generic/platform=macOS" COMPILER_INDEX_STORE_ENABLE=NO
  -clonedSourcePackagesDirPath "$work/packages"
  MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$version" CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY=-
  CODE_SIGN_INJECT_BASE_ENTITLEMENTS=NO
  # The write-only keys the app shares diagnostics with once its person turns them on.
  HERDER_SENTRY_DSN="${SENTRY_DSN_MACOS:-}" HERDER_POSTHOG_TOKEN="${POSTHOG_PROJECT_TOKEN:-}")

binary=${HERDER_BINARY:-}
if [ -z "$binary" ]; then
  cargo build --release --locked --target aarch64-apple-darwin -p herder
  binary=target/aarch64-apple-darwin/release/herder
fi
test "$("$binary" --version)" = "herder $version"

# Puts the daemon, its LaunchAgent and sparkle-cli in the app at $1, each signed by $2 (- for
# ad hoc) with the hardened runtime, as notarization wants; the app is signed again after.
bundle_helpers() {
  local app=$1 identity=$2 timestamp= runtime= cli framework code
  # Ad hoc, the hardened runtime's library validation would refuse sparkle-cli its own
  # framework: ad-hoc code has no team for the two to share.
  [ "$identity" = - ] || { timestamp=--timestamp; runtime=--options=runtime; }
  install -d "$app/Contents/Helpers" "$app/Contents/Library/LaunchAgents"
  install -m 755 "$binary" "$app/Contents/Helpers/herder"
  install -m 644 apple/LaunchAgent/sh.herder.daemon.plist "$app/Contents/Library/LaunchAgents/"
  codesign --force --sign "$identity" --options runtime $timestamp "$app/Contents/Helpers/herder"

  # The Sparkle checkout the app's build resolved, so sparkle-cli is the Sparkle the app runs.
  xcodebuild build -quiet -project "$work/packages/checkouts/Sparkle/Sparkle.xcodeproj" \
    -scheme sparkle-cli -configuration Release -destination "generic/platform=macOS" \
    -derivedDataPath "$work/sparkle" ARCHS=arm64 CODE_SIGN_IDENTITY=- COMPILER_INDEX_STORE_ENABLE=NO
  cli="$app/Contents/Helpers/sparkle.app"
  rm -rf "$cli"
  ditto "$work/sparkle/Build/Products/Release/sparkle.app" "$cli"
  framework="$cli/Contents/Frameworks/Sparkle.framework"
  # Only a sandboxed app installs through Sparkle's XPC services; sparkle-cli runs its installer.
  rm -rf "$framework/Versions/B/XPCServices" "$framework/XPCServices"
  # Inside out, as nested code must be signed before what holds it.
  for code in "$framework/Versions/B/Autoupdate" "$framework/Versions/B/Updater.app" \
    "$framework" "$cli"; do
    codesign --force --sign "$identity" $runtime $timestamp "$code"
  done
}

xcodegen generate --spec apple/project.yml

if [ -z "${APPLE_TEAM_ID:-}" ]; then
  # Xcode refuses to sign associated domains ad hoc, and macOS to launch an app that claims them.
  adhoc=$(apple/scripts/adhoc-entitlements.sh herder-direct.entitlements)
  xcodebuild build "${build[@]}" -derivedDataPath "$work/derived" DEVELOPMENT_TEAM= \
    HERDER_MAC_ENTITLEMENTS="$adhoc"
  app="$work/derived/Build/Products/Release/herder.app"
  bundle_helpers "$app" -
  codesign --force --sign - --options runtime --entitlements "$adhoc" "$app"
  codesign --verify --strict --deep "$app"
else
  : "${ASC_KEY_ID:?}" "${ASC_ISSUER_ID:?}" "${ASC_KEY_PATH:?}"
  app_id="$APPLE_TEAM_ID.sh.herder.Herder"
  grep -q "\"$app_id\"" site/.well-known/apple-app-site-association || {
    echo "site/.well-known/apple-app-site-association does not list $app_id" >&2
    exit 1
  }
  identity=$(security find-identity -v -p codesigning |
    awk '/"Developer ID Application: .*\('"$APPLE_TEAM_ID"'\)"/ { print $2; exit }')
  [ -n "$identity" ] || {
    echo "no keychain holds the team's Developer ID Application certificate" >&2
    exit 1
  }

  # Archived with the ad-hoc entitlements, which Xcode accepts without a profile, then signed
  # ad hoc again with the full set, so the export, which keeps the archive's entitlements,
  # signs the associated domains in with the Developer ID profile.
  xcodebuild archive "${build[@]}" -archivePath "$work/herder.xcarchive" \
    DEVELOPMENT_TEAM="$APPLE_TEAM_ID" \
    HERDER_MAC_ENTITLEMENTS="$(apple/scripts/adhoc-entitlements.sh herder-direct.entitlements)"
  bundle_helpers "$work/herder.xcarchive/Products/Applications/herder.app" "$identity"
  codesign --force --sign - --options runtime --entitlements "$entitlements" \
    "$work/herder.xcarchive/Products/Applications/herder.app"
  apple/scripts/upload-dsyms.sh "${SENTRY_DSN_MACOS:-}" "$work/herder.xcarchive" herder-macos
  serial=$(security find-certificate -a -Z -p |
    awk -v id="$identity" '/^SHA-1 hash:/ { take = $3 == id; next }
      take && /BEGIN CERTIFICATE/ { pem = 1 } pem { print } pem && /END CERTIFICATE/ { exit }' |
    openssl x509 -noout -serial | cut -d= -f2)
  profile=$(apple/scripts/developer-id-profile.py sh.herder.Herder "$serial")

  cat > "$work/ExportOptions.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>developer-id</string>
  <key>teamID</key><string>$APPLE_TEAM_ID</string>
  <key>signingStyle</key><string>manual</string>
  <key>signingCertificate</key><string>$identity</string>
  <key>provisioningProfiles</key>
  <dict><key>sh.herder.Herder</key><string>$profile</string></dict>
</dict>
</plist>
PLIST
  xcodebuild -exportArchive -archivePath "$work/herder.xcarchive" \
    -exportOptionsPlist "$work/ExportOptions.plist" -exportPath "$work/export"
  app="$work/export/herder.app"

  codesign --verify --strict --deep "$app"
  codesign -dv "$app" 2>&1 | tee "$work/signature"
  grep -qx "TeamIdentifier=$APPLE_TEAM_ID" "$work/signature" || {
    echo "the app is not signed by the team" >&2
    exit 1
  }
  codesign -d --entitlements - --xml "$app" > "$work/entitlements.plist"
  plutil -p "$work/entitlements.plist"
  [ "$(/usr/libexec/PlistBuddy -c "Print :com.apple.application-identifier" \
    "$work/entitlements.plist")" = "$app_id" ] || {
    echo "the app's application identifier is not $app_id" >&2
    exit 1
  }
  /usr/libexec/PlistBuddy -c "Print :com.apple.developer.associated-domains" \
    "$work/entitlements.plist" | grep -q "webcredentials:herder.sh" || {
    echo "the app has no herder.sh associated domains, so passkeys would fail" >&2
    exit 1
  }
  if /usr/libexec/PlistBuddy -c "Print :com.apple.security.app-sandbox" "$work/entitlements.plist" 2>/dev/null; then
    echo "the direct-download app is sandboxed, so it cannot run herder's daemon" >&2
    exit 1
  fi
  sparkle="$app/Contents/Helpers/sparkle.app/Contents/Frameworks/Sparkle.framework/Versions/B"
  for code in "$app/Contents/Helpers/herder" "$app/Contents/Helpers/sparkle.app" \
    "$sparkle/Autoupdate" "$sparkle/Updater.app" "$sparkle/../.."; do
    codesign -dv "$code" 2>&1 | tee "$work/helper-signature"
    if ! grep -qx "TeamIdentifier=$APPLE_TEAM_ID" "$work/helper-signature" ||
      ! grep -q "flags=.*runtime" "$work/helper-signature"; then
      echo "$code is not signed by the team with the hardened runtime" >&2
      exit 1
    fi
  done

  ditto -c -k --keepParent "$app" "$work/notarize.zip"
  xcrun notarytool submit "$work/notarize.zip" --key "$ASC_KEY_PATH" --key-id "$ASC_KEY_ID" \
    --issuer "$ASC_ISSUER_ID" --wait --output-format json | tee "$work/notarization.json"
  echo
  if [ "$(jq -r .status "$work/notarization.json")" != Accepted ]; then
    xcrun notarytool log "$(jq -r .id "$work/notarization.json")" --key "$ASC_KEY_PATH" \
      --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" || true
    echo "notarization failed" >&2
    exit 1
  fi
  xcrun stapler staple "$app"
  xcrun stapler validate "$app"
  spctl -a -vv -t exec "$app" 2>&1 | tee "$work/gatekeeper"
  grep -q "source=Notarized Developer ID" "$work/gatekeeper" || {
    echo "Gatekeeper does not accept the app as notarized" >&2
    exit 1
  }
fi

mkdir -p dist
rm -f "dist/$name.zip" "dist/$name.zip.sha256"
ditto -c -k --keepParent "$app" "dist/$name.zip"
cd dist
shasum -a 256 "$name.zip" > "$name.zip.sha256"
cat "$name.zip.sha256"

if [ -n "${SPARKLE_PRIVATE_KEY:-}" ]; then
  sign_update=$(find "$work/packages/artifacts" -path '*/bin/sign_update' -type f | head -n 1)
  [ -n "$sign_update" ] || {
    echo "Sparkle's sign_update is not among the resolved packages" >&2
    exit 1
  }
  # Prints sparkle:edSignature="..." length="...", the enclosure's attributes.
  signed=$(printf '%s' "$SPARKLE_PRIVATE_KEY" | "$sign_update" --ed-key-file - "$name.zip")
  grep -q 'sparkle:edSignature="' <<<"$signed" || {
    echo "sign_update did not sign $name.zip" >&2
    exit 1
  }
  repo=${GITHUB_REPOSITORY:-herder-sh/herder}
  # What's new, for the update window: the "- " lines of the release tag's message, written
  # for people who use the app. Without any, Sparkle shows its compact window.
  git fetch -q --depth=1 origin "refs/tags/v$version:refs/tags/v$version" 2>/dev/null || true
  items=$(git for-each-ref "refs/tags/v$version" --format='%(contents:body)' \
    | sed -n 's/^- \(.*\)/\1/p' \
    | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' -e 's|.*|<li>&</li>|')
  description=""
  if [ -n "$items" ]; then
    description="<description><![CDATA[<style>:root{color-scheme:light dark}body{font:13px -apple-system;margin:8px 4px}ul{margin:0;padding-left:18px}li{margin:4px 0}</style><ul>$(tr -d '\n' <<<"$items")</ul>]]></description>"
  fi
  cat > appcast.xml <<XML
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>herder</title>
    <link>https://herder.sh/appcast.xml</link>
    <item>
      <title>herder $version</title>
      <pubDate>$(LC_ALL=C date -u '+%a, %d %b %Y %H:%M:%S +0000')</pubDate>
      <sparkle:version>$version</sparkle:version>
      <sparkle:shortVersionString>$version</sparkle:shortVersionString>
      <sparkle:minimumSystemVersion>26.0</sparkle:minimumSystemVersion>
      $description
      <enclosure url="https://github.com/$repo/releases/download/v$version/$name.zip"
        type="application/octet-stream" $signed/>
    </item>
  </channel>
</rss>
XML
  cat appcast.xml
fi
