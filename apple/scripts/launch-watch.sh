#!/usr/bin/env bash
# Builds the watch app in Release and launches the real app, not the demo, on a watch simulator:
# first with no iPhone paired, then paired with an iPhone that lacks the herder app, so its
# WatchConnectivity calls fail at once as on a wrist away from the phone. Fails when the app dies
# within the first seconds, and prints its crash report. The screenshots run the demo, which
# never touches WatchConnectivity.
#
# usage: launch-watch.sh <watch simulator udid> <derived data dir>
set -euo pipefail

watch=$1
derived=$2
bundle=sh.herder.Herder.watchkitapp
reports=~/Library/Logs/DiagnosticReports

# A runner's simulators can come paired; paired, the build would take the iPhone for its
# destination.
xcrun simctl list pairs -j | jq -r --arg watch "$watch" '.pairs | to_entries[]
  | select(.value.watch.udid == $watch) | .key' | while read -r pair; do
  xcrun simctl unpair "$pair"
done

xcodebuild build -quiet -skipPackagePluginValidation -project apple/herder.xcodeproj -scheme herder-watchOS \
  -configuration Release -destination "platform=watchOS Simulator,id=$watch" -derivedDataPath "$derived" \
  COMPILER_INDEX_STORE_ENABLE=NO
app=$(find "$derived/Build/Products/Release-watchsimulator" -maxdepth 1 -name '*.app' | head -1)
[ -d "$app" ] || { echo "no watch app built"; exit 1; }

# Whether the app's process is alive: launchd lists it with a pid, not "-".
running() {
  xcrun simctl spawn "$watch" launchctl list 2>/dev/null |
    awk -v bundle="UIKitApplication:$bundle" 'index($3, bundle) == 1 && $1 ~ /^[0-9]+$/ { found = 1 } END { exit !found }'
}

# Launches the app and fails if it is gone after ten seconds.
launch() {
  local label=$1 since log
  since=$(mktemp)
  log=$(mktemp)
  xcrun simctl bootstatus "$watch" -b >/dev/null
  xcrun simctl install "$watch" "$app"
  xcrun simctl launch --console-pty --terminate-running-process "$watch" "$bundle" >"$log" 2>&1 &
  local console=$!
  sleep 10
  echo "--- the app's log ($label)"
  xcrun simctl spawn "$watch" log show --last 1m --style compact --predicate 'process == "herder"' | tail -40 || true
  # The console can end while the app runs on: after pairing with an iPhone it did, with no
  # crash report and the app's log going on. The app runs if launchd lists it with a pid.
  if kill -0 "$console" 2>/dev/null || running; then
    kill "$console" 2>/dev/null || true
    xcrun simctl terminate "$watch" "$bundle" 2>/dev/null || true
    echo "the watch app runs ($label)"
    return 0
  fi
  echo "::error::the watch app died at launch ($label)"
  echo "--- its console"
  cat "$log"
  sleep 5 # the crash report lands moments later
  find "$reports" -newer "$since" -name '*.ips' 2>/dev/null | while read -r report; do
    echo "--- $report"
    cat "$report"
  done
  return 1
}

status=0
launch "no iPhone" || status=1

# An iPhone without herder: the watch's session activates, its messages fail.
phone=$(xcrun simctl list devices available -j |
  jq -r '[.devices | to_entries[] | select(.key | contains("iOS")) | .value[]
    | select(.name | startswith("iPhone"))] | last | .udid')
[ -n "$phone" ] && [ "$phone" != null ] || { echo "no iPhone simulator"; exit 1; }
xcrun simctl shutdown "$watch" 2>/dev/null || true
pair=$(xcrun simctl pair "$watch" "$phone")
xcrun simctl boot "$phone"
xcrun simctl boot "$watch"
xcrun simctl pair_activate "$pair" || true
xcrun simctl bootstatus "$phone" -b >/dev/null
launch "an iPhone without herder" || status=1
exit $status
