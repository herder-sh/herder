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

# Launches the app and fails if it is gone after ten seconds.
launch() {
  local label=$1 since result attempt pid
  since=$(mktemp)
  xcrun simctl bootstatus "$watch" -b >/dev/null || return 1
  for attempt in 1 2 3; do
    xcrun simctl install "$watch" "$app" || return 1
    if result=$(xcrun simctl launch --terminate-running-process "$watch" "$bundle" 2>&1); then
      break
    fi
    # After pairing, the simulator can refuse to start the app before it gives us a PID.
    if [[ $attempt == 3 || $result != *"domain=FBSOpenApplicationServiceErrorDomain, code=4"* ]]; then
      echo "::error::the simulator could not launch the watch app ($label)"
      printf '%s\n' "$result"
      return 1
    fi
    echo "::warning::the simulator refused the watch launch ($label, attempt $attempt)"
    sleep 5
  done
  pid=${result##*: }
  if [[ ! $pid =~ ^[1-9][0-9]*$ ]]; then
    echo "::error::the simulator did not report the watch app's PID ($label)"
    printf '%s\n' "$result"
    return 1
  fi
  sleep 10
  echo "--- the app's log ($label)"
  xcrun simctl spawn "$watch" log show --last 1m --style compact --predicate 'process == "herder"' | tail -40 || true
  if kill -0 "$pid" 2>/dev/null; then
    xcrun simctl terminate "$watch" "$bundle" 2>/dev/null || true
    echo "the watch app runs ($label)"
    return 0
  fi
  echo "::error::the watch app died at launch ($label)"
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
