// swift-tools-version:6.2
// The Live Activity of talking to your agent from outside herder: what it shows, which the app
// decides, and the view that shows it, in the extension with the controls (apple/Controls). No
// other dependency: this is all of herder the extension links, and it holds no key and makes no
// connection.

import PackageDescription

let package = Package(
    name: "AgentActivity",
    platforms: [.iOS(.v26), .macOS(.v26)],
    products: [
        .library(name: "AgentActivity", targets: ["AgentActivity"]),
    ],
    targets: [
        .target(name: "AgentActivity"),
    ]
)
