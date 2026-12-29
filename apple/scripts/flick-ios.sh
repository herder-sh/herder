#!/usr/bin/env bash
# Throwaway, for #1514: flings up a long session on an iPhone simulator, each way in turn.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$PWD/target/ios-flick; derived=$out/DerivedData; mkdir -p "$out"
device=$(xcrun simctl list devices available -j | jq -r '[.devices[][] | select(.name | startswith("iPhone"))][0].udid')
xcrun simctl boot "$device" || true
daemon=target/debug/examples/fake_daemon
xcodegen generate --quiet --spec apple/project.yml
xcodebuild build-for-testing -quiet -skipPackagePluginValidation -project apple/herder.xcodeproj -scheme herder-iOS \
  -destination "platform=iOS Simulator,id=$device" -derivedDataPath "$derived" COMPILER_INDEX_STORE_ENABLE=NO
xcrun simctl bootstatus "$device"
runfile=$(ls "$derived"/Build/Products/*.xctestrun | head -1)
fresh() {
  exec 3>&- || true
  sleep 1; : > "$out/daemon.out"
  exec 3> >(env -u HERDER_SESSION_ID "$daemon" --long > "$out/daemon.out")
  for _ in $(seq 180); do [ "$(wc -l < "$out/daemon.out")" -ge 2 ] && return; sleep 1; done
  echo "the fake daemons did not start" >&2; exit 1
}
run() { # <way> <speed> <copy>
  local started status=0 log=$out/case-$1-$2-$3.log
  started=$(date "+%Y-%m-%d %H:%M:%S"); fresh; rm -rf "$out/tests.xcresult"
  TEST_RUNNER_HERDER_REPRO=$1 TEST_RUNNER_HERDER_SPEED=$2 TEST_RUNNER_HERDER_LONG_LINK=$(head -1 "$out/daemon.out") \
  TEST_RUNNER_HERDER_LONG_PASSKEY=$(sed -n 2p "$out/daemon.out") \
    perl -e 'alarm shift; exec @ARGV' 300 xcodebuild test-without-building -xctestrun "$runfile" \
    -destination "platform=iOS Simulator,id=$device" -resultBundlePath "$out/tests.xcresult" \
    -only-testing:herder-iOS-UITests/$4 > "$out/run-$1-$2-$3.log" 2>&1 || status=$?
  xcrun simctl spawn "$device" log show --start "$started" --style compact \
    --predicate 'subsystem == "sh.herder.Herder" AND category == "transcript"' > "$log" 2>&1 || true
  echo "RESULT way=$1 speed=$2 copy=$3 exit=$status readings=$(grep -c "FLICK at" "$log" || true)"
  grep -E "RESULT fling|error:|Test Case .*(passed|failed)" "$out/run-$1-$2-$3.log" | head -12 || true
  grep "FLICK phase\|FLICK extend" "$log" | sed 's/.*FLICK/  FLICK/' | head -80 || true
}
T=TranscriptScrollUITests/testAHardFlingUpALongSessionGoesAsFarAsItWasFlung
for copy in 1 2 3; do for way in full off; do run $way test $copy $T; done; done
run full 3000 1 FlickReproUITests; run full 8000 1 FlickReproUITests
