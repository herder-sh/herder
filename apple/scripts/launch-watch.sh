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

# The app's own crash reports newer than $1, not its widgets' or another process's.
crashes() { find "$reports" -newer "$1" -name 'herder-[0-9]*.ips' 2>/dev/null || true; }

# Prints why the app with PID $1 may have ended: what the system logged on it, and the crash reports
# newer than $2. The app's own can take a while to land, so waits for that one.
explain() {
  local pid=$1 since=$2 found
  echo "--- the system's log on the app"
  xcrun simctl spawn "$watch" log show --last 3m --style compact \
    --predicate "process != \"herder\" AND (eventMessage CONTAINS \"$bundle\" OR eventMessage CONTAINS \"$pid\")" |
    grep -iE 'terminat|exit|kill|crash|jetsam|watchdog|suspend|uninstall' | tail -60 || true
  for _ in 1 2 3 4 5 6; do
    [ -z "$(crashes "$since")" ] || break
    sleep 5
  done
  found=$(find "$reports" -newer "$since" -name '*.ips' 2>/dev/null || true)
  [ -n "$found" ] || { echo "no crash report within 30 seconds"; return 0; }
  while read -r report; do
    echo "--- $report"
    cat "$report"
  done <<<"$found"
}

# Launches the app and fails if it is gone after ten seconds. $2 counts the times the simulator
# uninstalled it meanwhile.
launch() {
  local label=$1 removals=${2:-0} since result attempt pid alive=""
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
  # Looked at before the log is printed, which takes up to half a minute on a busy runner.
  if kill -0 "$pid" 2>/dev/null; then alive=1; fi
  echo "--- the app's log ($label)"
  xcrun simctl spawn "$watch" log show --last 1m --style compact --predicate 'process == "herder"' | tail -40 || true
  if [ -z "$alive" ]; then
    explain "$pid" "$since"
    # Paired, the simulator can uninstall the app minutes after it booted, which ends it. An app
    # that died by itself is still installed.
    if [[ $removals -lt 2 && -z $(crashes "$since") ]] &&
      ! xcrun simctl get_app_container "$watch" "$bundle" >/dev/null 2>&1; then
      echo "::warning::the simulator uninstalled the watch app while it ran ($label)"
      launch "$label" $((removals + 1))
      return
    fi
    echo "::error::the watch app died at launch ($label)"
    return 1
  fi
  echo "the watch app runs ($label)"
  if kill -0 "$pid" 2>/dev/null; then
    xcrun simctl terminate "$watch" "$bundle" 2>/dev/null || true
  else
    echo "::warning::the watch app ran for ten seconds, then ended while its log was printed ($label)"
    explain "$pid" "$since"
    if [ -n "$(crashes "$since")" ]; then
      echo "::error::the watch app crashed ($label)"
      return 1
    fi
  fi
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
