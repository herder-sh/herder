#!/usr/bin/env bash
# Throwaway, for #1514: as freeze-repro.sh, on an iPhone simulator.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$PWD/target/ios-repro; derived=$out/DerivedData; mkdir -p "$out"
device=$(xcrun simctl list devices available -j | jq -r '[.devices[][] | select(.name | startswith("iPhone"))][0].udid')
xcrun simctl boot "$device" || true
cargo build -q -p herder-ffi --example fake_daemon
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
# While the app says it is stuck, what its main thread does.
rm -f /tmp/herder-repro-stuck; mkdir -p "$out/samples"
( while sleep 2; do pid=$(cat /tmp/herder-repro-stuck 2>/dev/null) || continue
    sample "$pid" 2 -mayDie -file "$out/samples/$(date +%H%M%S).txt" >> "$out/samples/sample-log.txt" 2>&1 || true; sleep 4
  done ) & monitor=$!
trap 'kill $monitor 2>/dev/null || true' EXIT
started=$(date "+%Y-%m-%d %H:%M:%S"); fresh
TEST_RUNNER_HERDER_LONG_LINK=$(head -1 "$out/daemon.out") TEST_RUNNER_HERDER_LONG_PASSKEY=$(sed -n 2p "$out/daemon.out") \
  perl -e 'alarm shift; exec @ARGV' 300 xcodebuild test-without-building -quiet -xctestrun "$runfile" \
  -destination "platform=iOS Simulator,id=$device" -only-testing:herder-iOS-UITests/FreezeReproUITests/testEnd \
  > "$out/run.log" 2>&1 && echo "RESULT end test ran" || echo "RESULT end test failed"
xcrun simctl spawn "$device" log show --start "$started" --style compact \
  --predicate 'subsystem == "sh.herder.Herder" AND category == "transcript"' 2>/dev/null | grep -oE "REPRO end .*" | sed "s/^/RESULT /" || true
began=$SECONDS
for round in $(seq 60); do
  for off in $([ $round = 1 ] && echo old) new; do
    started=$(date "+%Y-%m-%d %H:%M:%S"); status=0; fresh; t=$SECONDS
    rm -rf "$out/tests.xcresult"
    TEST_RUNNER_HERDER_REPRO=$off TEST_RUNNER_HERDER_LONG_LINK=$(head -1 "$out/daemon.out") \
    TEST_RUNNER_HERDER_LONG_PASSKEY=$(sed -n 2p "$out/daemon.out") \
      perl -e 'alarm shift; exec @ARGV' 600 xcodebuild test-without-building -quiet -xctestrun "$runfile" \
      -destination "platform=iOS Simulator,id=$device" -resultBundlePath "$out/tests.xcresult" \
      -only-testing:herder-iOS-UITests/FreezeReproUITests/testFreeze > "$out/run.log" 2>&1 || status=$?
    xcrun simctl spawn "$device" log show --start "$started" --style compact \
      --predicate 'subsystem == "sh.herder.Herder" AND category == "transcript"' > "$out/case.log" 2>&1 || true
    if grep -q "REPRO froze" "$out/case.log"; then r=FROZE; elif [ $status = 0 ]; then r=passed; else r="failed($status)"; fi
    rm -f /tmp/herder-repro-stuck
    grep -oE "REPRO (recovered|stuck).*" "$out/case.log" | sed "s/^/RESULT $off /" || true
    echo "RESULT round=$round off=$off $r $((SECONDS - t))s paused=$(grep -c "REPRO paused" "$out/case.log" || true) blanks=$({ grep -oE "drawn after=[0-9]+ms" "$out/case.log" || true; } | tr -dc "0-9\n" | awk '$1>=200{n++;s+=$1} END{print n+0 "/" s+0 "ms"}')"
    grep -oE "REPRO busy.*" "$out/case.log" | awk -v v="$off" '{gsub("%","");n++;s+=$3;t+=$7} END{if(n)print "RESULT " v " busy avg " int(s/n) "% turns avg " int(t/n)}' || true
    if [ "$r" != passed ]; then
      cp "$out/case.log" "$out/case-$round-$off.log"
      grep -v "phase=\|REPRO count\|REPRO seq" "$out/case.log" | tail -3 | cut -c1-330 || true
      grep "REPRO count" "$out/case.log" | head -30 | sed "s/.*REPRO/REPRO/" | cut -c1-200 || true
      [ "$r" = FROZE ] || xcrun xcresulttool get test-results summary --path "$out/tests.xcresult" 2>/dev/null | jq -r '.testFailures[]?.failureText' | head -5 || true
    fi
    [ $((SECONDS - began)) -lt 2700 ] || { echo "out of time"; exit 0; }
  done
done
