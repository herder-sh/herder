#!/usr/bin/env bash
# Archives the iOS app in Release and uploads it to TestFlight, signed through the
# App Store Connect API key with Xcode's cloud-managed certificates, so no certificate is kept
# anywhere. The version is the herder crate's, as for the CLI release.
#
#   apple/scripts/upload-testflight.sh
#
# Needs what build-ffi.sh builds for aarch64-apple-ios, XcodeGen, Xcode with its Metal toolchain,
# and in the environment: APPLE_TEAM_ID, ASC_KEY_ID, ASC_ISSUER_ID, ASC_KEY_PATH (the key's .p8
# file) and BUILD_NUMBER, which must be higher than that of every earlier upload of the same
# version. The write-only keys the app shares diagnostics with once its person turns them on,
# SENTRY_DSN_IOS and POSTHOG_PROJECT_TOKEN, go into its Info.plist when set;
# with SENTRY_AUTH_TOKEN and SENTRY_ORG, its dSYMs go to Sentry.
set -euo pipefail

cd "$(dirname "$0")/../.."
version=$(cargo metadata --no-deps --format-version 1 |
  jq -r '.packages[] | select(.name == "herder") | .version')
work=$(mktemp -d)
auth=(-allowProvisioningUpdates -authenticationKeyPath "$ASC_KEY_PATH"
  -authenticationKeyID "$ASC_KEY_ID" -authenticationKeyIssuerID "$ASC_ISSUER_ID")

xcodegen generate --spec apple/project.yml
# Archived unsigned: signing the archive needs a development certificate, which a fresh runner
# lacks, so Xcode made a new one on every run until the account hit Apple's limit. The export
# below signs for distribution with a cloud-managed certificate.
xcodebuild archive -quiet -skipPackagePluginValidation -project apple/herder.xcodeproj \
  -scheme herder-iOS -configuration Release -destination "generic/platform=iOS" \
  -archivePath "$work/herder.xcarchive" COMPILER_INDEX_STORE_ENABLE=NO \
  MARKETING_VERSION="$version" CURRENT_PROJECT_VERSION="$BUILD_NUMBER" \
  CODE_SIGNING_ALLOWED=NO DEVELOPMENT_TEAM="$APPLE_TEAM_ID" \
  HERDER_SENTRY_DSN="${SENTRY_DSN_IOS:-}" HERDER_POSTHOG_TOKEN="${POSTHOG_PROJECT_TOKEN:-}"
app="$work/herder.xcarchive/Products/Applications/herder.app"
apple/scripts/check-privacy-manifest.sh "$app"
# The iOS app's watch app, and its widget, are signed first, inside out: codesign refuses to
# sign a bundle with unsigned code in it. They are signed without their App Group for now: the
# group is not registered in the developer account yet, and the App Store Connect key cannot
# register it, so the export found no profiles for them. Until it is, the widget shows no
# sessions; once it is registered, sign them with apple/Watch/herder-watchOS.entitlements and
# apple/WatchWidgets/herder-watchOS-Widgets.entitlements again.
for watch in "$app"/Watch/*.app; do
  if [ ! -d "$watch" ]; then continue; fi
  for extension in "$watch"/PlugIns/*.appex; do
    if [ -d "$extension" ]; then
      codesign --force --sign - "$extension"
    fi
  done
  codesign --force --sign - "$watch"
done
# Its extensions too: the controls, which need no entitlements.
for extension in "$app"/PlugIns/*.appex; do
  if [ -d "$extension" ]; then
    codesign --force --sign - "$extension"
  fi
done
# The export signs with the entitlements it finds in the archived app's signature, and an
# unsigned app has none: without this ad-hoc signature carrying them, the app lacks
# webcredentials:herder.sh and every passkey approval fails as "not associated with domain".
codesign --force --sign - --entitlements apple/App/herder-iOS.entitlements "$app"

cat > "$work/ExportOptions.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>method</key><string>app-store-connect</string>
  <key>destination</key><string>upload</string>
  <key>teamID</key><string>$APPLE_TEAM_ID</string>
  <key>signingStyle</key><string>automatic</string>
  <key>manageAppVersionAndBuildNumber</key><false/>
</dict>
</plist>
PLIST
xcodebuild -exportArchive -archivePath "$work/herder.xcarchive" \
  -exportOptionsPlist "$work/ExportOptions.plist" -exportPath "$work/export" "${auth[@]}"
echo "uploaded herder $version ($BUILD_NUMBER) for iOS to App Store Connect"
apple/scripts/upload-dsyms.sh "${SENTRY_DSN_IOS:-}" "$work/herder.xcarchive" herder-ios
