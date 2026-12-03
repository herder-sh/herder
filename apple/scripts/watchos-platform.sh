#!/usr/bin/env bash
# Makes sure Xcode has the watchOS platform. The iOS app embeds the watch app, so every build of
# herder-iOS, for a simulator, a device or TestFlight, builds the watch app too; a hosted runner's
# Xcode can come without the platform, and then fails that build as "watchOS is not installed".
set -euo pipefail

if xcrun simctl list runtimes watchOS 2>/dev/null | grep -q "^watchOS"; then
  xcrun simctl list runtimes watchOS | grep "^watchOS"
  exit 0
fi
xcodebuild -downloadPlatform watchOS
