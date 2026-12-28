# apple

The herder app for iOS and macOS: one SwiftUI codebase on the client core's Swift bindings
(`crates/herder-ffi`). Its profile, with the paired machines and the offline cache, lives in
the app's Application Support directory.

- `HerderKit/`: the app itself, a Swift package with the models and the views.
- `App/`: the thin iOS and macOS app targets over it.
- `UITests/`: the iOS UI tests.
- `Watch/`: the watch app, embedded in the iOS app. It links no Rust: it asks the iPhone app for
  everything over WatchConnectivity (HerderKit's `WatchBridge`).
- `WatchLink/`: the messages the watch and iPhone apps exchange, and the logic they share; no
  Herder dependency. `swift test --package-path apple/WatchLink` runs anywhere Swift does.
- `WatchScreenshotTests/`: the watch screens on demo sessions (`-demo -screen read`), which the
  `apple` workflow's watch job uploads as `watch-screenshots`.
- `project.yml`: the Xcode project, generated with [XcodeGen](https://github.com/yonaskolb/XcodeGen).

## Build

Needs Xcode with its Metal toolchain (`xcodebuild -downloadComponent MetalToolchain`, for SwiftTerm), rustup and XcodeGen (`brew install xcodegen`).

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin
apple/scripts/build-ffi.sh          # bindings and HerderFFI.xcframework, into crates/herder-ffi/swift/build
xcodegen generate --spec apple/project.yml
open apple/herder.xcodeproj         # schemes herder-iOS and herder-macOS
```

Run `build-ffi.sh` again whenever the Rust side changes. The xcframework has arm64 slices
only, so the apps run on Apple silicon Macs and simulators. Working on the Mac app or HerderKit
alone, `apple/scripts/build-ffi.sh aarch64-apple-darwin` builds just the Mac slice, which is
much faster.

## Release

`apple/scripts/build-mac-release.sh` (after `build-ffi.sh`) builds the macOS app in Release
and zips it into `dist/herder-app-<version>-macos-arm64.zip`, with its `.sha256`. The `release`
workflow attaches it to the GitHub Release of each `v*` tag, next to the CLI, and the `apple`
workflow uploads it on each push to main as the `herder-app-macos-arm64` artifact. Both sign it
with the team's Developer ID Application certificate, which `apple/scripts/import-mac-cert.sh`
puts in a temporary keychain, and a Developer ID provisioning profile, which
`apple/scripts/developer-id-profile.py` finds or creates through the App Store Connect key and
which grants the herder.sh associated domains passkeys need. The script then notarizes and staples the app, and fails the build unless it
carries the team, its application identifier and associated domains, and Gatekeeper accepts
it as notarized. Download the zip, unzip it and move `herder.app` to `/Applications`.

Without the secrets, as on a PR from a fork, the script signs the app ad hoc, without
associated domains: such a copy opens only through **System Settings › Privacy & Security ›
Open Anyway** and cannot use your passkey. On a Mac the team's development profile lists,
`apple/scripts/install-mac.sh` builds and installs a team-signed copy.

The iPhone app goes out through TestFlight; the Mac app does not. The `release` workflow's
`testflight` job runs `apple/scripts/upload-testflight.sh` on each `v*` tag, and on
workflow_dispatch: it archives the app in Release with the herder version and the run number as
its build, and uploads it to App Store Connect. Xcode signs it with a cloud-managed certificate
through an App Store Connect API key. The release needs these secrets:

- `APPLE_TEAM_ID`: the Apple Developer team the app belongs to.
- `ASC_KEY_ID`, `ASC_ISSUER_ID`: the App Store Connect API key (Users and Access › Integrations),
  with the Admin role, which cloud signing needs. It also makes the Mac app's Developer ID profile and notarizes the app.
- `ASC_KEY`: the contents of the key's `.p8` file.
- `MAC_P12_BASE64`, `MAC_P12_PASSWORD`: the Mac app's Developer ID Application certificate with
  its private key, as a base64 `.p12`, and its password. Cloud-managed signing cannot make a
  Developer ID certificate for this team.

Every bundle in the app needs its App ID in the developer account. Register a new one before the
first upload that has it: the export stopped with "No profiles found" at the watch app's (#842).
They are `sh.herder.Herder`, `sh.herder.Herder.controls` (the iPhone's controls, no
capability), `sh.herder.Herder.watchkitapp` and `sh.herder.Herder.watchkitapp.widgets`.

App Store Connect needs an app record for `sh.herder.Herder`, with the iOS platform, before the
first upload. Once a build has processed, the testers in the app's internal TestFlight group get
it in the TestFlight app on the iPhone.

### App Store

The iPhone app ships to the App Store. The Mac app stays on its Developer ID (GitHub Releases),
not the Mac App Store: its sandbox reads and writes `~/.config/herder`, the
machines it shares with the CLI, through a `temporary-exception` entitlement, which Mac App
Store review does not accept.

Both apps carry `App/PrivacyInfo.xcprivacy`, and HerderKit its own in its resource bundle; the
`apple` workflow's `ios-build` and `mac-ui` jobs, and `upload-testflight.sh` after the archive,
fail through `scripts/check-privacy-manifest.sh` when a built app lacks one. Its SwiftPM
dependencies ship none (Sentry has one only in its prebuilt framework, so `App/`'s declares the
APIs Sentry uses).

`scripts/app-store-listing.py` sets the listing in `listing/listing.toml` and submits it for
review. Left to do once, by hand; the first three in App Store Connect, as the API cannot set them:

1. App Privacy: Data Collected, as `listing/listing.toml`'s header and the privacy manifest list
   it: Crash Data, Performance Data, Other Diagnostic Data and Product Interaction, all not
   linked to the person and not used for tracking, and only while sharing diagnostics is on.
2. Pricing and Availability: Free, in every country or region.
3. The EU Digital Services Act trader status (App Store Connect › Business).
4. The App Review contact: in `listing.toml`'s `[review]`, or `REVIEW_CONTACT_*` in the
   environment, so it stays out of the repository, or in App Store Connect on the version.

Then, for each release, once its iOS build has processed on TestFlight and the app has an
editable iOS App Store version (App Store Connect › the app › iOS App › +):

```sh
apple/scripts/listing-screenshots.py <shots> <frames>   # frame the iPhone and 13" iPad screenshots
apple/scripts/app-store-listing.py upload <frames>      # copy, categories, copyright, rights, age rating, review notes, screenshots
apple/scripts/app-store-listing.py submit               # newest valid build, to App Review
```

Both run under `herder secret run` with the App Store Connect key, as the script's docstring
shows. The `screenshots` workflow shoots the listing's screens on an iPhone and on a 13" iPad, as
App Review needs both (the app runs on the iPad). `submit` first checks the version has a review
contact, a copyright, the content rights declaration and both screenshot sets, and changes
nothing if not. It takes the editable iOS version `upload` sets, renames it to match the newest valid
iOS build's version (builds carry the herder release, such as 0.27.2), attaches that build, and
submits it for review; it is the only command that submits.

## Test

The HerderKit tests pair with the fake daemon `build-ffi.sh` builds:

```sh
HERDER_FAKE_DAEMON=$PWD/target/debug/examples/fake_daemon swift test --package-path apple/HerderKit
```

The iOS UI tests sign the app in on a simulator to two running fake daemons, from the link a
device signed in to both shares and with the passkey of their owner, which the fake daemons
print, then open the session waiting on an approval on the first from its card on Home:

```sh
cargo run -p herder-ffi --example fake_daemon -- --share   # the link and passkey first, the waiting session last
cargo run -p herder-ffi --example fake_daemon -- --hub   # a hub that keeps secrets
cargo run -p herder-ffi --example fake_daemon -- --own     # a machine to approve as its owner
TEST_RUNNER_HERDER_PAIR_LINK='<link>' TEST_RUNNER_HERDER_PASSKEY='<passkey>' \
TEST_RUNNER_HERDER_WAITING_SESSION='<session id>' \
TEST_RUNNER_HERDER_HUB_LINK='<hub link>' TEST_RUNNER_HERDER_OWN_LINK='<own link>' xcodebuild test -skipPackagePluginValidation -project apple/herder.xcodeproj \
  -scheme herder-iOS -destination 'platform=iOS Simulator,name=iPhone 18 Pro'
```

Erase the app from the simulator (`xcrun simctl uninstall booted sh.herder.Herder`) so it
starts with no machines.

To try the app against it, launch the app with `HERDER_FAKE_FLEET` set to the link
`fake_daemon` prints and `HERDER_FAKE_PASSKEY` to the passkey after it: it signs in to those
machines at launch. For a real machine, open **Add machine** and run the command it shows
there (`herder claim` on a machine that has herder already): on iOS, scan the QR code it
prints with **Scan the code**; the Mac picks the link up as soon as you copy it. Then approve
with your passkey. To add another device of yours to every machine one already has, open
**People › You › Add a device…** (or **Fleet › Add a device…**) on that one, then on the new
device choose **I already use herder** (or **Add machine**) and scan or copy the
link it shows.

To measure how the app opens and resumes against a fleet of a real one's size, run machines
with a used journal, `fake_daemon --load NAME SESSIONS EVENTS` (`SESSIONS` sessions, five in six
archived, the longest of `EVENTS` events), and launch the app with their links, separated by
spaces, in `HERDER_FAKE_FLEET`; it logs when its first frame and the Board showed (`log show
--predicate 'subsystem == "sh.herder" AND category == "launch"'`). What the client core does on
such a launch, `launch_load` measures without the app:

```sh
cargo run --release -p herder-ffi --example fake_daemon -- --load big 335 16000
LOAD_SESSIONS=335 LOAD_EVENTS=16000 cargo test --release -p herder-ffi --test launch_load -- --ignored --nocapture
```

The `apple` workflow runs the tests and builds both apps on every change to `apple/` or to what
it builds on.

## Profile

When the Mac app feels slow, measure it under a load that repeats:

```sh
apple/scripts/profile-mac.sh            # the streaming session; `board` for the Board
apple/scripts/profile-mac.sh board 20   # and how many seconds to record
apple/scripts/profile-mac.sh switch     # back and forth between it and a finished session
```

It builds a release copy of the app with its own bundle id and profile, so the installed app
keeps running with its machines, and signs it in to `fake_daemon --busy`: the demo fleet plus a
session with a long transcript whose turn keeps streaming. The `herder-macOS-Profile` UI test
opens the scene and holds it while Instruments records it with the SwiftUI template. Then the
script prints the hitches, how long the main thread was busy, the SwiftUI updates that took
longest and herder's heaviest frames, and keeps the trace in `target/profile/` to open in
Instruments.

Read the main thread's busy time first: hitches count every late frame on the machine, so
other apps loading the window server inflate them. Keep away from the keyboard and mouse
until the recording starts, as the test drives them.

## A blank transcript

The Mac and iOS apps log the transcript's scroll state: content height, offset, the view's
rect, insets, whether it is at the end, and the ids of the first and last blocks in view. They
log numbers and block ids only, never the transcript's text. `blank` lines (no block in view
though the session has blocks) and `outside-content` lines (the view scrolled off its content)
are errors. When a transcript goes blank, leave it blank and read the last ten minutes:

```sh
/usr/bin/log show --last 10m --info --style compact \
  --predicate 'subsystem == "sh.herder.Herder" AND category == "transcript"' > transcript.log
```

Or watch it live before it happens:

```sh
/usr/bin/log stream --level info --style compact \
  --predicate 'subsystem == "sh.herder.Herder" AND category == "transcript"'
```

## A hang

The apps log every turn of the main thread of 100 ms or longer, during which nothing on screen
moves or answers: `herder-hang ms=<how long it took> cpu=<how long of it the thread ran>`. One
that ran for most of its time computed too much on the main thread; one that mostly waited was
held up by a lock, the disk or another thread. A launch logs when its first frame and the Board
showed. When the app hangs, read what it logged, on the Mac it ran on:

```sh
/usr/bin/log show --last 10m --style compact \
  --predicate 'subsystem == "sh.herder" AND category IN {"hang", "launch"}'
```

An iPhone's lines show in Console.app on a Mac it is connected to, as they come.

## Launch, resume and scrolling

`perf.sh` measures how the app launches, resumes, opens a long session and scrolls:

```sh
apple/scripts/perf.sh                 # this Mac
apple/scripts/perf.sh simulator       # the iOS app's launches and resume, on an iPhone simulator
apple/scripts/perf.sh mac iphone      # and the scrolling on the iPhone whose UDID is in HERDER_PERF_DEVICE
```

The `herder-macOS-Perf` and `herder-iOS-Perf` UI tests (apple/PerfTests) drive a Release build
of the app, signed in to `fake_daemon --busy` and, for the launches, to a machine with a used
journal too, `fake_daemon --load big 335 16000`:

- each long screen, flung to its end and back five times while XCTest measures the scroll's
  hitches. It has to scroll with a hitch time ratio under 5 ms/s, Apple's "good";
- the app's second launch on that fleet, from what the first left on disk; the same launch with
  the fake daemons stopped, so that no machine answers; opening the session of 16,000 events;
  and on iOS, coming back after half a minute in the background.

The script writes the table to `target/perf/perf.md`: per test, the hitch time ratio, when the
launch showed the Board, and the main thread's hangs while the test measured, which it reads
from the app's log. It fails when a screen is over the budget or a test failed. The iPhone build
is `sh.herder.Herder.Perf`, beside the installed app; signing it needs the App Store Connect key
(`herder secret run apple-herder/ASC_KEY_ID apple-herder/ASC_ISSUER_ID
apple-herder/ASC_PRIVATE_KEY -- apple/scripts/perf.sh iphone`).

The `apple` workflow's `perf` jobs run the Mac's and the simulator's on every change. Their
runner is a virtual machine, where XCTest measures no frames: the table says so there, and the
launches and the hangs are what it has to tell.

Measure on a quiet machine: other apps' load, and other UI tests taking the screen, show up as
hitches and as hangs.
