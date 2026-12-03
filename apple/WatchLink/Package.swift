// swift-tools-version:6.2
// What the watch app and the iPhone app say to each other over WatchConnectivity, and the plain
// logic both sides share: which sessions the watch lists, and an agent's reply as prose a wrist
// can read. No Herder dependency: the watch links no Rust (it has no watchOS target), and this
// package is all of herder it shares with the iPhone.

import PackageDescription

let package = Package(
    name: "WatchLink",
    platforms: [.iOS(.v26), .macOS(.v26), .watchOS(.v26)],
    products: [
        .library(name: "WatchLink", targets: ["WatchLink"]),
    ],
    targets: [
        .target(name: "WatchLink"),
        .testTarget(name: "WatchLinkTests", dependencies: ["WatchLink"]),
    ]
)
