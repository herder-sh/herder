#if os(macOS)
import AppKit
import Foundation
import Herder
@testable import HerderKit
import SwiftUI
import Testing

/// Draws the Hub area on `HubScreenshotTests`' machines and people, in light and dark: each
/// section in the Mac window beside the sidebar, Overview and Machines in a narrow window, and
/// each section at the iPhone's width under its tabs. Attaches each; with
/// `HERDER_SCREENSHOT_DIR` set, also writes them there as `hub-area-<section>-<width>-<appearance>.png`.
@MainActor @Suite(.serialized) struct HubAreaScreenshotTests {
    @Test(arguments: HubSection.allCases, ["light", "dark"])
    func drawsEachSectionBesideTheSidebar(section: HubSection, appearance: String) async throws {
        let (fleet, people) = try await HubScreenshotTests().setup(owner: "Robin")
        try await shoot(window(fleet, people, section), collapsed: false, size: CGSize(width: 1440, height: 900),
                        appearance: appearance, named: "hub-area-\(section.key)-mac")
    }

    @Test(arguments: [HubSection.overview, .machines], ["light", "dark"])
    func drawsASectionInANarrowWindow(section: HubSection, appearance: String) async throws {
        let (fleet, people) = try await HubScreenshotTests().setup(owner: "Robin")
        try await shoot(window(fleet, people, section), collapsed: true, size: CGSize(width: 760, height: 900),
                        appearance: appearance, named: "hub-area-\(section.key)-narrow")
    }

    @Test(arguments: HubSection.allCases, ["light", "dark"])
    func drawsEachSectionAtTheIPhonesWidth(section: HubSection, appearance: String) async throws {
        let (fleet, people) = try await HubScreenshotTests().setup(owner: "Robin")
        let tab = NavigationStack {
            HubArea(fleet: fleet, people: people, sheet: .constant(nil), section: .constant(section))
        }
        try await shoot(tab, collapsed: true, size: CGSize(width: 393, height: 1300), appearance: appearance,
                        named: "hub-area-\(section.key)-iphone")
    }

    private func window(_ fleet: Fleet, _ people: FleetPeople, _ section: HubSection) -> some View {
        DesktopShell(fleet: fleet, sheet: .constant(nil), item: .constant(.hub(section)), pages: .constant(PageStack()),
                     session: .constant(nil), draft: .constant(nil), people: people, opened: { _ in },
                     perform: { _ in })
    }

    private func shoot(_ view: some View, collapsed: Bool, size: CGSize, appearance: String,
                       named name: String) async throws {
        // A store of its own: other suites set the sidebar's key in the standard one as they run.
        let suite = "hub-area-screenshots-\(UUID().uuidString)"
        let store = try #require(UserDefaults(suiteName: suite))
        defer { store.removePersistentDomain(forName: suite) }
        store.set(collapsed, forKey: "sidebarCollapsed")
        let dark = appearance == "dark"
        let host = NSHostingView(rootView: view
            .frame(width: size.width, height: size.height, alignment: .topLeading)
            .layer(.canvas)
            .defaultAppStorage(store)
            .environment(\.colorScheme, dark ? .dark : .light))
        host.appearance = NSAppearance(named: dark ? .darkAqua : .aqua)
        host.frame = NSRect(origin: .zero, size: size)
        let window = NSWindow(contentRect: host.frame, styleMask: [.borderless], backing: .buffered, defer: false)
        window.contentView = host
        for _ in 0..<8 {
            host.layoutSubtreeIfNeeded()
            try await Task.sleep(for: .milliseconds(100))
        }
        let rep = try #require(host.bitmapImageRepForCachingDisplay(in: host.bounds))
        host.cacheDisplay(in: host.bounds, to: rep)
        let png = try #require(rep.representation(using: .png, properties: [:]))
        let file = "\(name)-\(appearance).png"
        Attachment.record(png, named: file)
        if let dir = ProcessInfo.processInfo.environment["HERDER_SCREENSHOT_DIR"] {
            try png.write(to: URL(fileURLWithPath: dir).appendingPathComponent(file))
        }
    }
}

private extension HubSection {
    var key: String { title.lowercased() }
}
#endif
