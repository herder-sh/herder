#!/usr/bin/env bash
# Runs the Mac UI tests (apple/MacUITests) against the demo fleet and a long session:
#
#   apple/scripts/test-mac-ui.sh [-only-testing:herder-macOS-UITests/<Class>/<test> ...]
#
# Builds the app as a copy with its own bundle id (the installed app keeps running and keeps its
# pairings), starts `fake_daemon --long` (the demo fleet and a long, idle session) and runs the
# tests on the copy; extra arguments go to `xcodebuild test-without-building`. Keeps the result
# bundle and the app's transcript log in target/mac-ui-tests/.
#
# The tests drive the app with the keyboard and mouse, and use the pasteboard: leave them alone
# while they run. Needs what build-ffi.sh builds, XcodeGen, and Xcode with its Metal toolchain.
# HERDER_FAKE_DAEMON names a fake daemon built already, as CI's cache holds one; otherwise the
# script builds it.
# The first run asks to let Xcode's test runner control the computer (Accessibility).
set -euo pipefail

cd "$(dirname "$0")/../.."
out=$PWD/target/mac-ui-tests
derived=$out/DerivedData
app=$out/herder-ui-tests.app
mkdir -p "$out"
entitlements=$(apple/scripts/adhoc-entitlements.sh)

daemon=${HERDER_FAKE_DAEMON:-}
if [ -z "$daemon" ]; then
  cargo build -q -p herder-ffi --example fake_daemon
  daemon=target/debug/examples/fake_daemon
fi
xcodegen generate --quiet --spec apple/project.yml
xcodebuild build -quiet -skipPackagePluginValidation -project apple/herder.xcodeproj \
  -scheme herder-macOS -configuration Debug -destination "platform=macOS" \
  -derivedDataPath "$derived" COMPILER_INDEX_STORE_ENABLE=NO CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY=- \
  DEVELOPMENT_TEAM= CODE_SIGN_INJECT_BASE_ENTITLEMENTS=NO HERDER_MAC_ENTITLEMENTS="$entitlements"
xcodebuild build-for-testing -quiet -skipPackagePluginValidation -project apple/herder.xcodeproj \
  -scheme herder-macOS-UITests -destination "platform=macOS" -derivedDataPath "$derived" \
  COMPILER_INDEX_STORE_ENABLE=NO

rm -rf "$app"
cp -R "$derived/Build/Products/Debug/herder.app" "$app"
/usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier sh.herder.Herder.UITestsApp" "$app/Contents/Info.plist"
codesign --force --deep --sign - --entitlements "$entitlements" "$app"

# A fresh demo session for each case: the freeze needs the long turn near the end.
fresh() {
  exec 3>&- || true
  sleep 1
  : > "$out/fake_daemon.out"
  exec 3> >(env -u GIT_CONFIG_COUNT -u HERDER_SESSION_ID "$daemon" --long > "$out/fake_daemon.out")
  for _ in $(seq 180); do [ "$(wc -l < "$out/fake_daemon.out")" -ge 2 ] && return; sleep 1; done
  echo "the fake daemons did not start" >&2; exit 1
}

# One launch per case, the variants taking turns, so a slow spell of the runner hits all alike.
run() { # <suspect switched off>
  rm -rf "$out/tests.xcresult"
  TEST_RUNNER_HERDER_APP=$app TEST_RUNNER_HERDER_REPRO=$1 \
  TEST_RUNNER_HERDER_PAIR_LINK=$(head -1 "$out/fake_daemon.out") \
  TEST_RUNNER_HERDER_PASSKEY=$(sed -n 2p "$out/fake_daemon.out") \
    perl -e 'alarm shift; exec @ARGV' 480 xcodebuild test-without-building -quiet -project apple/herder.xcodeproj \
    -scheme herder-macOS-UITests -destination "platform=macOS" -derivedDataPath "$derived" \
    -resultBundlePath "$out/tests.xcresult" -only-testing:herder-macOS-UITests/LongTranscriptUITests/testReproAStream \
    -only-testing:herder-macOS-UITests/LongTranscriptUITests/testReproFreeze > "$out/run.log" 2>&1
}
# While the app says it is stuck, what its main thread does.
rm -f /tmp/herder-repro-stuck; mkdir -p "$out/samples"
( while sleep 2; do pid=$(cat /tmp/herder-repro-stuck 2>/dev/null) || continue
    sample "$pid" 3 -mayDie -file "$out/samples/$(date +%H%M%S).txt" > /dev/null 2>&1 || true; sleep 6
  done ) & monitor=$!
trap 'kill $monitor 2>/dev/null || true' EXIT
began=$SECONDS; froze=0
for round in $(seq "${ROUNDS:-40}"); do
  for off in ${VARIANTS:-raw,old old new}; do
    started=$(date "+%Y-%m-%d %H:%M:%S"); status=0
    fresh; t=$SECONDS; run "$off" || status=$?
    log show --start "$started" --style compact --predicate 'subsystem == "sh.herder.Herder" AND category == "transcript"' > "$out/case.log" 2>&1 || true
    if grep -q "REPRO froze" "$out/case.log"; then r=FROZE; elif [ $status = 0 ]; then r=passed; else r="failed($status)"; fi
    rm -f /tmp/herder-repro-stuck
    echo "RESULT round=$round off=$off $r $((SECONDS - t))s blanks=$({ grep -oE "drawn after=[0-9]+ms" "$out/case.log" || true; } | tr -dc "0-9\n" | awk '$1>=200{n++;s+=$1} END{print n+0 "/" s+0 "ms"}')"
    if [ "$r" != passed ]; then
      cp "$out/case.log" "$out/case-$round-$off.log"
      grep -vE "phase=" "$out/case.log" | grep -v "REPRO count\|REPRO seq" | tail -3 | cut -c1-330
      grep "REPRO count" "$out/case.log" | head -60 | sed "s/.*REPRO/REPRO/" | cut -c1-200 || true
      [ "$r" = FROZE ] && froze=$((froze + 1)); [ "$froze" -lt 100 ] || { echo "enough freezes"; exit 0; }
      [ "$r" = FROZE ] || xcrun xcresulttool get test-results summary --path "$out/tests.xcresult" 2>/dev/null | jq -r '.testFailures[]?.failureText' | head -5 || tail -5 "$out/run.log"
    fi
    [ $((SECONDS - began)) -lt "${LIMIT:-5400}" ] || { echo "out of time"; exit 0; }
  done
done
