#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws what a fresh install shows around Welcome, which `WelcomeScreenshotTests` draws: the
/// splash, Welcome's pasted-link problem, the Mac window with one machine and no sessions yet,
/// the demo's banner, and AWS sign-in with no machine to sign in on and with one that fails to
/// list its profiles. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also writes them there as
/// `first-run-<name>.png`.
@MainActor @Suite(.serialized) struct FirstRunScreenshotTests {
    @Test func drawsTheSplash() async throws {
        // The splash once its wordmark is etched in: `Splash` hides itself on an empty fleet.
        let splash = ZStack {
            Theme.canvas
            VStack(spacing: 22) {
                Wordmark()
                    .frame(maxWidth: 260)
                    .aspectRatio(Wordmark.size.width / Wordmark.size.height, contentMode: .fit)
                Text("Every coding agent. Every account. Every machine.")
                    .font(Theme.monoSmall)
                    .foregroundStyle(Theme.tertiary)
            }
            .padding(32)
        }
        try await shoot(splash, width: 402, height: 874, named: "splash-iphone")
        try await shoot(splash, width: 960, height: 680, named: "splash-mac")
    }

    @Test func drawsAPastedLinkProblem() async throws {
        let flow = WelcomeFlow(name: "Tomas")
        flow.step = .machine
        flow.take("https://example.com/not-a-link")
        let screen = WelcomeScreen(flow: flow, existing: {}, scan: nil, paste: {}, approve: {}, finish: { _ in })
            .environment(\.welcomeCompact, false)
            .environment(\.welcomeDevice, "Mac")
        try await shoot(screen, width: 960, height: 680, named: "welcome-problem-mac")
    }

    @Test func drawsTheEmptyBoard() async throws {
        let fleet = try emptyFleet()
        fleet.setMachinesForTesting([machine("studio", name: "studio", sessions: [])])
        try await Task.sleep(for: .milliseconds(300))
        for item in [SidebarItem.board, .chats] {
            let view = DesktopShell(fleet: fleet, sheet: .constant(nil), item: .constant(item), pages: .constant(PageStack()),
                                    session: .constant(nil), draft: .constant(nil), people: FleetPeople(fleet: fleet),
                                    opened: { _ in }, perform: { _ in })
            try await shoot(view, width: 1100, height: 700, named: "empty-\(item == .board ? "board" : "chats")-mac")
        }
    }

    @Test func drawsTheDemoBanner() async throws {
        let banner = VStack(spacing: 0) {
            DemoBanner {}
            Theme.canvas
        }
        try await shoot(banner, width: 960, height: 120, named: "demo-banner-mac")
    }

    @Test func drawsAwsSignInWithNoMachine() async throws {
        let sheet = AwsSignInSheet(fleet: try emptyFleet())
        try await shoot(sheet, width: 560, height: 600, named: "aws-none-mac")
    }

    @Test func drawsAwsSignInWhenListingFails() async throws {
        let fleet = try emptyFleet()
        fleet.setMachinesForTesting([machine("studio", name: "studio", sessions: [])])
        let sheet = AwsSignInSheet(fleet: fleet)
        try await shoot(sheet, width: 560, height: 600, named: "aws-failed-mac")
    }

    private func emptyFleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        return fleet
    }

    private func shoot(_ content: some View, width: CGFloat, height: CGFloat, named name: String) async throws {
        let host = NSHostingView(rootView: content.environment(\.colorScheme, .dark).frame(width: width, height: height))
        host.appearance = NSAppearance(named: .darkAqua)
        host.frame = NSRect(x: 0, y: 0, width: width, height: height)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "first-run-\(name).png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
}
#endif
