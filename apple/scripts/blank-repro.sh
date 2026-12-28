#!/usr/bin/env bash
# Throwaway: main's app and #1534's, in turn, on the same Mac. Usage: blank-repro.sh <other tree>
set -euo pipefail
cd "$(dirname "$0")/../.."
other=$1; out=$PWD/target/blank; mkdir -p "$out"
daemon=$PWD/target/debug/examples/fake_daemon
build() { # <tree> <label>
  ( cd "$1"
    entitlements=$(apple/scripts/adhoc-entitlements.sh)
    xcodegen generate --quiet --spec apple/project.yml
    xcodebuild build -quiet -skipPackagePluginValidation -project apple/herder.xcodeproj -scheme herder-macOS \
      -configuration Debug -destination "platform=macOS" -derivedDataPath "$out/dd-$2" COMPILER_INDEX_STORE_ENABLE=NO \
      CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY=- DEVELOPMENT_TEAM= CODE_SIGN_INJECT_BASE_ENTITLEMENTS=NO \
      HERDER_MAC_ENTITLEMENTS="$entitlements"
    cp -R "$out/dd-$2/Build/Products/Debug/herder.app" "$out/$2.app"
    /usr/libexec/PlistBuddy -c "Set :CFBundleIdentifier sh.herder.Herder.UITestsApp" "$out/$2.app/Contents/Info.plist"
    codesign --force --deep --sign - --entitlements "$entitlements" "$out/$2.app" )
}
build "$PWD" main
build "$other" pr1534
xcodebuild build-for-testing -quiet -skipPackagePluginValidation -project apple/herder.xcodeproj \
  -scheme herder-macOS-UITests -destination "platform=macOS" -derivedDataPath "$out/dd-main" COMPILER_INDEX_STORE_ENABLE=NO
began=$SECONDS
for round in 1 2 3; do
  for label in main pr1534; do
    [ $((SECONDS - began)) -lt 4800 ] || { echo "out of time"; exit 0; }
    exec 3>&- || true; sleep 1; : > "$out/daemon.out"
    exec 3> >(env -u GIT_CONFIG_COUNT -u HERDER_SESSION_ID "$daemon" --long > "$out/daemon.out")
    for _ in $(seq 180); do [ "$(wc -l < "$out/daemon.out")" -ge 2 ] && break; sleep 1; done
    started=$(date "+%Y-%m-%d %H:%M:%S"); case=$round-$label
    keep=0; [ $round = 1 ] && keep=1
    TEST_RUNNER_HERDER_APP=$out/$label.app TEST_RUNNER_HERDER_LABEL=$label TEST_RUNNER_HERDER_KEEP=$keep \
    TEST_RUNNER_HERDER_PAIR_LINK=$(head -1 "$out/daemon.out") TEST_RUNNER_HERDER_PASSKEY=$(sed -n 2p "$out/daemon.out") \
      perl -e 'alarm shift; exec @ARGV' 1800 xcodebuild test-without-building -project apple/herder.xcodeproj \
      -scheme herder-macOS-UITests -destination "platform=macOS" -derivedDataPath "$out/dd-main" \
      -resultBundlePath "$out/$case.xcresult" -only-testing:herder-macOS-UITests/BlankReproUITests > "$out/$case.run.log" 2>&1 || true
    log show --start "$started" --style compact --predicate 'subsystem == "sh.herder.Herder" AND category == "transcript"' \
      > "$out/$case.transcript.log" 2>&1 || true
    echo "RESULT $case"; grep -E "REPRO .*(HOLE|WALK|SUMMARY)" "$out/$case.run.log" | cut -c1-240 || tail -20 "$out/$case.run.log"
    echo "RESULT $case log blanks: $(grep -c ' blank session' "$out/$case.transcript.log") long: $(grep -oE 'drawn after=[0-9]{4,}ms' "$out/$case.transcript.log" | tr '\n' ' ')"
    xcrun xcresulttool export attachments --path "$out/$case.xcresult" --output-path "$out/$case-attachments" > /dev/null 2>&1 || true
  done
done
