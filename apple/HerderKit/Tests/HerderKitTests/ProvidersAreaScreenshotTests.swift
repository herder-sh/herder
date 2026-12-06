#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the Providers area in both appearances, at the Mac's width and an iPhone's: the
/// Providers page over the fleet where one email is both a hub login and a machine login, the
/// page with CLIs behind and a login signed out, a machine login's account page, a hub login's
/// account page, and the Set Up sheet. Attaches each; with `HERDER_SCREENSHOT_DIR` set, also
/// writes them there as `area-<screen>-<device>-<appearance>.png`.
@MainActor struct ProvidersAreaScreenshotTests {
    enum Appearance: String, CaseIterable { case light, dark }

    private static let devices: [(name: String, width: CGFloat)] = [("mac", 1040), ("iphone", 393)]

    @Test(arguments: Appearance.allCases)
    func drawsTheProvidersPage(appearance: Appearance) async throws {
        for device in Self.devices {
            try await shoot(ProvidersAreaPreview(overview: ProvidersFixture.tidyOverview(), report: nil),
                            width: device.width, height: nil, appearance: appearance,
                            named: "area-providers-\(device.name)-\(appearance).png")
            try await shoot(ProvidersAreaPreview(overview: ProvidersFixture.overview(), report: ProvidersFixture.report),
                            width: device.width, height: nil, appearance: appearance,
                            named: "area-providers-problems-\(device.name)-\(appearance).png")
        }
    }

    @Test(arguments: Appearance.allCases)
    func drawsTheAccountPages(appearance: Appearance) async throws {
        let fleet = try tidyFleet()
        let pages: [(String, String, String)] = [
            ("account-machine", "claude/sam@example.com", "sam@example.com"),
            ("account-hub", ProviderAccounts.hubKey(provider: "claude", name: "claude-sam@example.com.json"),
             "sam@example.com"),
        ]
        for (name, loginId, crumb) in pages {
            for device in Self.devices {
                let page = VStack(spacing: 0) {
                    PageTrail(crumbs: ["Providers", crumb]) { _ in }
                    AccountPage(fleet: fleet, loginId: loginId)
                }
                try await shoot(page, width: device.width, height: device.width > 500 ? 1300 : 1500,
                                appearance: appearance, named: "area-\(name)-\(device.name)-\(appearance).png")
            }
        }
    }

    @Test(arguments: Appearance.allCases)
    func drawsTheSetUpSheet(appearance: Appearance) async throws {
        let fleet = try tidyFleet()
        try await shoot(SetUpSheet(fleet: fleet) { _ in }, width: 560, height: 640, appearance: appearance,
                        named: "area-set-up-mac-\(appearance).png")
    }

    private func tidyFleet() throws -> Fleet {
        guard case .opened(let fleet) = Profile.open(at: temporaryProfile(), client: "test") else {
            throw CancellationError()
        }
        fleet.setMachinesForTesting(ProvidersFixture.tidyMachines())
        return fleet
    }

    /// Draws `content` in a borderless window, as text fields are the platform's, which
    /// `ImageRenderer` leaves out; as tall as it fits when `height` is nil.
    private func shoot(_ content: some View, width: CGFloat, height: CGFloat?, appearance: Appearance,
                       named name: String) async throws {
        let scheme: ColorScheme = appearance == .dark ? .dark : .light
        let root = content
            .frame(width: width, alignment: .topLeading)
            .fixedSize(horizontal: false, vertical: height == nil)
            .background(Theme.canvas)
            .environment(\.colorScheme, scheme)
        let host = NSHostingView(rootView: root)
        host.appearance = NSAppearance(named: appearance == .dark ? .darkAqua : .aqua)
        host.frame = NSRect(x: 0, y: 0, width: width, height: height ?? 800)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<5 {
            host.layoutSubtreeIfNeeded()
            if height == nil { host.frame = NSRect(origin: .zero, size: host.fittingSize) }
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        Attachment.record(png, named: name)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(name))
        }
    }
}

/// The Providers page with its header, as the Mac's detail pane shows it.
private struct ProvidersAreaPreview: View {
    let overview: ProvidersOverview
    let report: UsageReport?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            PageHeader(title: "Providers", status: overview.status) {
                PaneButton(title: "Update All (\(overview.updatable.count))", symbol: "arrow.down.circle") {}
                PaneButton(title: "Add Account", symbol: "plus", prominent: true) {}
            }
            VStack(alignment: .leading, spacing: 0) {
                ProvidersPage(overview: overview, report: report, actions: ProvidersPage.Actions(
                    open: { _ in }, signIn: { _ in }, retry: { _ in }, fix: { _ in }, install: { _ in }, setUp: {},
                    addAccount: {}))
            }
            .pageColumn()
            .padding(.bottom, 24)
        }
    }
}
#endif
